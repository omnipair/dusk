use super::{DepthRefillFunding, SpotPrices};
use crate::transitions::lending::InternalLiquidationReceipt;
use crate::transitions::liquidity::{
    consume_hlp_tracking_unrealized_interest, prepare_concentrated_hlp_transition_at_current_state,
    rebase_hlp_tracking_for_socialized_loss,
};
use crate::transitions::{FeesReceipt, LeverageLifecycleTransition, LeverageSwapFeeCredit, LeverageSwapQuote};
use crate::{
    errors::ErrorCode,
    state::{ConcentratedCurveCache, Debt, Market, MarketAsset, ProtocolAuctionSplit},
    transitions::{
        liquidity::{
            prepare_concentrated_hlp_transition, ConcentratedHlpTransition, SettlementRounding, SwapCashPolicy,
        },
        AmmSwapQuote, HlpRebalanceReceipt, HlpYieldEligibility, SwapFeeBreakdown,
    },
};
use anchor_lang::prelude::*;

/// All state-derived inputs frozen for one swap quote. Execution and preview
/// construct the same context after validating their instruction accounts and
/// reading `Clock` once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SwapRequest {
    pub current_slot: u64,
    pub current_unix_timestamp: i64,
    pub asset_in: MarketAsset,
    pub reserve_credit: u64,
    /// Protocol share of the base fee, frozen for the quote.
    pub protocol_fee_bps: u16,
}

// Bind oracle-priced inventory settlement to the real preparation state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InventorySettlement {
    pub curve_revision: u64,
    pub actual_start_price_e18: u128,
}

/// State-only preparation shared by preview and execution. `finalize_state`
/// commits the matching state transition; token settlement remains an
/// instruction concern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedSwap {
    pub(crate) inventory_settlement: Option<InventorySettlement>,
    pub(crate) quoted_slot: u64,
    pub quote: AmmSwapQuote,
    pub base_pre_rebalance: HlpRebalanceReceipt,
    pub quote_pre_rebalance: HlpRebalanceReceipt,
    pub fee_eligible_srlp_supply: u64,
    pub interest_eligibility: HlpYieldEligibility,
    pub(crate) cash_policy: SwapCashPolicy,
    /// Whether this swap's base fee funds a depth refill step: spot and
    /// leverage trades do, liquidations do not. A spot swap takes the step in
    /// `finalize_state`; a leverage trade's instruction takes it last.
    pub(crate) funds_depth_refill: bool,
    pub(crate) post_fee_curve_cache: Option<Box<ConcentratedCurveCache>>,
    pub(crate) concentrated_transition: Option<Box<ConcentratedHlpTransition>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FinalizedSwapState {
    pub base_rebalance: HlpRebalanceReceipt,
    pub quote_rebalance: HlpRebalanceReceipt,
    pub fees: FeesReceipt,
    pub lifecycle: LeverageLifecycleTransition,
    pub liquidation: Option<InternalLiquidationReceipt>,
    /// The fee a leverage trade's depth refill step draws on, taken by its
    /// instruction after the position's checks; none for a spot swap (its
    /// step is already taken) and for liquidations (they fund none).
    pub depth_refill: Option<DepthRefillFunding>,
}

/// Fixed-debt settlement composed with the AMM leg of a floor liquidation.
pub(crate) struct LendingSwapSettlement<'a> {
    pub position: &'a mut crate::state::BorrowPosition,
    pub debt_asset: MarketAsset,
    pub collateral_consumed: u64,
    pub caller_bounty: u64,
}

impl PreparedSwap {
    pub(crate) fn bind_liquidation(&mut self, market: &Market, policy: SwapCashPolicy) -> Result<()> {
        require!(
            self.cash_policy == SwapCashPolicy::LiquidationQuote,
            ErrorCode::InvalidLiquidationSession
        );
        let SwapCashPolicy::SettleLiquidation { debt_asset, shares, .. } = policy else {
            return err!(ErrorCode::InvalidLiquidationSession);
        };
        require!(
            shares > 0 && debt_asset == self.quote.asset_in.opposite(),
            ErrorCode::InvalidLiquidationSession
        );
        let (cash_out, public) =
            settlement_cash_out(market, policy, self.quote.amount_out, self.quote.gross_amount_out)?;
        require!(
            self.concentrated_transition
                .as_ref()
                .ok_or(ErrorCode::BrokenInvariant)?
                .interest_cash_floors(market, self.quote.asset_in, cash_out, public)?
                .available(market),
            ErrorCode::InsufficientLiquidity
        );
        self.cash_policy = policy;
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn leverage_quote(&self) -> LeverageSwapQuote {
        LeverageSwapQuote::from_amm(self.quote, self.quoted_slot)
    }

    /// Executes the same complete market transition for spot and scratch previews.
    pub(crate) fn finalize_state(
        &mut self,
        market: &mut Market,
        current_slot: u64,
        protocol_fee_bps: u16,
        protocol_auction_split: ProtocolAuctionSplit,
    ) -> Result<FinalizedSwapState> {
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
            &self.leverage_quote(),
            self.quote.fee.claimable_fee_debit,
        )?;
        self.apply_with_depth_refill(
            market,
            SwapCashPolicy::Spot,
            credit,
            current_slot,
            protocol_fee_bps,
            protocol_auction_split,
            None,
            true,
        )
    }

    /// Owns every market mutation of one swap. The cash policy selects the debt
    /// lifecycle; callers cannot independently commit fees, hLP, or observations.
    /// Consuming the prepared hLP plan prevents a second application. Account
    /// validation, custody CPIs, and position-specific health checks stay outside.
    /// A leverage trade returns the funding of its depth refill step
    /// (`FinalizedSwapState::depth_refill`) for its instruction to take last.
    #[inline(always)]
    pub(crate) fn apply(
        &mut self,
        market: &mut Market,
        cash_policy: SwapCashPolicy,
        fee_credit: LeverageSwapFeeCredit,
        current_slot: u64,
        protocol_fee_bps: u16,
        protocol_auction_split: ProtocolAuctionSplit,
        lending: Option<LendingSwapSettlement<'_>>,
    ) -> Result<FinalizedSwapState> {
        self.apply_with_depth_refill(
            market,
            cash_policy,
            fee_credit,
            current_slot,
            protocol_fee_bps,
            protocol_auction_split,
            lending,
            false,
        )
    }

    /// `apply`, and for a spot swap (`finalize_state`, `inline_depth_refill`)
    /// the depth refill step its base fee funds, taken before the trade is
    /// recorded.
    #[inline(never)]
    fn apply_with_depth_refill(
        &mut self,
        market: &mut Market,
        cash_policy: SwapCashPolicy,
        fee_credit: LeverageSwapFeeCredit,
        current_slot: u64,
        protocol_fee_bps: u16,
        protocol_auction_split: ProtocolAuctionSplit,
        lending: Option<LendingSwapSettlement<'_>>,
        inline_depth_refill: bool,
    ) -> Result<FinalizedSwapState> {
        require!(self.cash_policy == cash_policy, ErrorCode::BrokenInvariant);
        require!(
            !inline_depth_refill || (cash_policy == SwapCashPolicy::Spot && lending.is_none()),
            ErrorCode::BrokenInvariant
        );
        let quote = self.quote;
        let swap = self.leverage_quote();
        market.validate_leverage_swap_quote(swap, quote.asset_in, current_slot)?;
        require_eq!(quote.fee.protocol_fee_bps, protocol_fee_bps, ErrorCode::BrokenInvariant);
        require!(
            fee_credit == LeverageSwapFeeCredit::from_total_actual_credit(&swap, quote.fee.claimable_fee_debit,)?,
            ErrorCode::BrokenInvariant
        );
        if let Some(settlement) = &lending {
            require!(
                cash_policy
                    == SwapCashPolicy::Liquidate {
                        debt_asset: settlement.debt_asset,
                        debt_shares: 0,
                        debt_principal: 0,
                    },
                ErrorCode::BrokenInvariant
            );
        }
        let inventory = self.inventory_settlement;
        if let Some(reference) = inventory {
            require!(
                matches!(cash_policy, SwapCashPolicy::SettleLiquidation { .. }) && lending.is_none(),
                ErrorCode::InvalidLiquidationSession
            );
            require_eq!(
                reference.curve_revision,
                market.curve_revision,
                ErrorCode::InvalidLiquidationSession
            );
        }
        let prepared_transition = self.concentrated_transition.take().ok_or(ErrorCode::BrokenInvariant)?;
        self.inventory_settlement = None;
        let prepared_cache = self.post_fee_curve_cache.take();
        // No write-off moves the price. An EMA inventory settlement keeps the
        // priced point from before the whole settlement: its reference trade
        // and write-off change inventory, not the price. A liquidation sold
        // through the curve keeps its trade's own endpoint, so only the trade
        // moves the price and the write-off after it does not.
        let pricing_before = if inventory.is_some() {
            Some(market.pricing_point_before_loss()?)
        } else if matches!(
            cash_policy,
            SwapCashPolicy::Liquidate { .. } | SwapCashPolicy::SettleLiquidation { full: true, .. }
        ) {
            Some(super::PricingPoint(
                prepared_transition.final_ordinary_point_nad(market)?,
            ))
        } else {
            None
        };
        // Every fee is paid in the input asset.
        let fee_asset = quote.asset_in;
        let lifecycle = if cash_policy == SwapCashPolicy::Spot || lending.is_some() {
            let fills = quote.fee.spot_fills;
            if quote.fee.resume_next_slot {
                market.hlp_funding_limit.record_funding_rescue(current_slot)?;
            }
            let (side_in, side_out) = market.swap_sides_mut(quote.asset_in);
            require_gte!(
                side_out.reserves.cash_reserve,
                quote.gross_amount_out,
                ErrorCode::InsufficientLiquidity
            );
            if fills.total_input() == 0 && fills.carry() == 0 {
                side_in.credit_reserve(quote.fee.amount_in_for_quote, true)?;
                side_out.debit_reserve(quote.gross_amount_out, true)?;
            } else {
                require!(cash_policy == SwapCashPolicy::Spot, ErrorCode::BrokenInvariant);
                let ordinary_in = quote
                    .fee
                    .reserve_input_credit
                    .checked_sub(quote.fee.retained_surcharge)
                    .and_then(|v| v.checked_sub(fills.total_input()))
                    .ok_or(ErrorCode::BrokenInvariant)?;
                let ordinary_out = quote
                    .gross_amount_out
                    .checked_sub(fills.total_output()?)
                    .and_then(|v| v.checked_add(fills.carry()))
                    .ok_or(ErrorCode::BrokenInvariant)?;
                side_in.credit_reserve(ordinary_in, true)?;
                side_out.debit_reserve(ordinary_out, false)?;
                // Only the composite output leaves custody. A carry award
                // never needs temporary cash to transfer out and back.
                side_out.reserves.cash_reserve -= quote.gross_amount_out;
                market.record_spot_fills(quote.asset_in, fills)?;
                market.apply_spot_cash(quote.asset_in, fills.total_input().into())?;
            }
            LeverageLifecycleTransition::default()
        } else {
            market.apply_leverage_lifecycle_transition(
                cash_policy,
                quote.asset_in,
                quote.fee.amount_in_for_quote,
                quote.amount_out,
                quote.gross_amount_out,
            )?
        };
        // Ownership is frozen before the hLP share/debt reconstruction.
        if cash_policy == SwapCashPolicy::Spot {
            market.commit_spot_flow(fee_asset, current_slot, &quote.fee)?;
        }
        let mut fees = market.side_mut(fee_asset).record_swap_fee_allocation(
            quote.fee.base_fee_debit,
            quote.fee.distributed_surcharge_debit,
            protocol_fee_bps,
            protocol_auction_split,
            self.fee_eligible_srlp_supply,
        )?;
        market.base_side.assert_share_backing()?;
        market.quote_side.assert_share_backing()?;
        market.side(fee_asset).fees.assert_backed()?;
        // The fee index belongs to the shares held at the start of this swap,
        // each vault's counted as `swap_fee_eligibility` set them. Settle
        // that interval before the hLP transition replaces ownership.
        market.checkpoint_hlp_yield_from_srlp_shares(
            MarketAsset::Base,
            self.interest_eligibility.base_hlp_srlp_shares,
            current_slot,
        )?;
        market.checkpoint_hlp_yield_from_srlp_shares(
            MarketAsset::Quote,
            self.interest_eligibility.quote_hlp_srlp_shares,
            current_slot,
        )?;
        if quote.settlement_rounding != SettlementRounding::default() {
            market.pay_settlement_rounding(quote.asset_in, quote.settlement_rounding)?;
            fees = FeesReceipt::from_side(market.side(fee_asset))?;
        }
        let debt_asset = quote.asset_in.opposite();
        consume_hlp_tracking_unrealized_interest(
            &mut self.base_pre_rebalance,
            debt_asset,
            lifecycle.removed_unrealized_interest,
        )?;
        consume_hlp_tracking_unrealized_interest(
            &mut self.quote_pre_rebalance,
            debt_asset,
            lifecycle.removed_unrealized_interest,
        )?;
        market.lock_protected_recenter_reserve(fee_asset, quote.fee.retained_surcharge)?;
        let socialized_loss = lifecycle.socialized_principal_loss > 0 || lifecycle.interest_written_off > 0;
        // Only the plan prepared with the trade knows its price move. Rebuilt
        // from the reserves the trade leaves, an hLP vault would pay for that
        // move, so a trade that also writes off debt settles its plan first
        // and shares the loss from there.
        let traded = if socialized_loss && inventory.is_none() {
            Some(settle_trade_before_write_off(
                market,
                &prepared_transition,
                current_slot,
            )?)
        } else {
            None
        };
        let rebase = market.apply_leverage_socialized_loss(
            debt_asset,
            lifecycle,
            inventory.map(|settlement| settlement.actual_start_price_e18),
            pricing_before,
        )?;
        if socialized_loss {
            rebase_hlp_tracking_for_socialized_loss(&mut self.base_pre_rebalance, 0, rebase.base_nav_delta_nad)?;
            rebase_hlp_tracking_for_socialized_loss(&mut self.quote_pre_rebalance, 0, rebase.quote_nav_delta_nad)?;
        }
        let fresh_transition;
        let transition = if socialized_loss || inventory.is_some() {
            observe_loss!(begin_book());
            fresh_transition = prepare_concentrated_hlp_transition_at_current_state(market)?;
            &fresh_transition
        } else {
            prepared_transition.as_ref()
        };
        // Paid funding can scale the priced point down to the inventory. A
        // book-hedge quote prepared its cache at that point; any other path
        // rebuilds the curve there (same spot, lower depth).
        // A prepared cache predates the cash-dependent payment for burned receipts.
        let rebuild_for_payment = transition.has_forfeiture()
            || (transition.pays_funding() && inventory.is_none() && prepared_cache.is_none());
        // A swap never fails on a funding payment's protocol share: cash pays
        // what it can and the rest stays in LP principal.
        let (mut base_rebalance, mut quote_rebalance) =
            transition.consume(market, crate::transitions::ProtocolCash::IfCashAllows)?;
        if let Some(earlier) = traded {
            base_rebalance.absorb_earlier(&earlier.0)?;
            quote_rebalance.absorb_earlier(&earlier.1)?;
        }
        // The transition rebuilt every unfrozen vault, closing any gap a prior
        // external write-off left.
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            if !market.hlp_frozen(target) {
                match target {
                    MarketAsset::Base => market.base_hlp_vault.write_off_recovery_exempt = 0,
                    MarketAsset::Quote => market.quote_hlp_vault.write_off_recovery_exempt = 0,
                }
            }
        }
        market.amm.bucket_price_anchor = false;
        if inventory.is_some() {
            require!(prepared_cache.is_none(), ErrorCode::BrokenInvariant);
            // Reference pricing can change real invariant depth even without
            // a recorded write-off. Consume protection on loss; an apparent
            // gain cannot manufacture a spendable recenter buffer.
            market
                .checkpoint_amm_socialized_loss_raw(current_slot, pricing_before.ok_or(ErrorCode::BrokenInvariant)?)?;
        } else if prepared_cache.is_some() {
            let cache = if socialized_loss || transition.has_forfeiture() {
                None
            } else {
                Some(*prepared_cache.ok_or(ErrorCode::BrokenInvariant)?)
            };
            market.checkpoint_amm_neutral_inventory_raw(current_slot, cache)?;
        } else {
            // A write-off rebuilt the vaults after the loss rebased the
            // curve, so the curve is refit to what they left.
            if rebuild_for_payment || socialized_loss {
                market.checkpoint_amm_neutral_inventory_raw(current_slot, None)?;
            }
        }
        // A spot swap takes its depth refill step here, before the trade is
        // recorded, so the trade end, the AMM EMA, volatility and the risk
        // snapshot all see the curve the step left. A leverage open,
        // increase, decrease or close checks the position against the curve
        // after this transition, so its step waits for the end of its
        // instruction (`depth_refill` below). Liquidations fund no step:
        // their compute is the tightest, and skipping a step only slows the
        // refill.
        // Only the base fee at the configured rate funds a step: a launch
        // schedule's premium above it funds none, so a launch market takes
        // ordinary-sized steps. The configured fee uses the quote's own basis
        // and rounding, so without a premium it is the base fee itself.
        let refill_base_fee = if self.funds_depth_refill {
            super::fees::base_fee_amount_ceil(quote.fee.reserve_credit, market.config.swap_fee_bps)?
                .min(quote.fee.base_fee_debit)
        } else {
            0
        };
        let refilled = if inline_depth_refill && self.funds_depth_refill {
            market.refill_depth_from_fee(fee_asset, refill_base_fee, protocol_fee_bps)?
        } else {
            None
        };
        // Use the actual spot after any fee-funded refill. Even an inward
        // fit can move the integer mark across a conversion boundary.
        observe_loss!(before_match(market, transition));
        let rematched =
            market.complete_installed_hedge(current_slot, refilled, &mut base_rebalance, &mut quote_rebalance)?;
        observe_loss!(after_match(market));
        // The hLP rebuild above completes a write-off: record the loss at the
        // final tail too. Only a liquidation swap writes off, and its size is
        // the position's.
        if socialized_loss && inventory.is_none() && !market.curve_wiped() {
            market.checkpoint_oracle_risk_depth(true)?;
        }
        // Fixed-debt clearance can still change reserves after the AMM/hLP leg.
        // Observe the complete operation once, including that final change.
        let before_liquidation = lending
            .is_some()
            .then(|| market.pricing_point_before_loss())
            .transpose()?;
        let liquidation = lending
            .map(|settlement| {
                market.settle_internal_liquidation(
                    settlement.position,
                    settlement.debt_asset,
                    quote.amount_out,
                    settlement.collateral_consumed,
                    settlement.caller_bounty,
                )
            })
            .transpose()?;
        let final_spot = if let Some(receipt) = liquidation {
            if receipt.liquidation.socialized_loss > 0 {
                market
                    .checkpoint_amm_socialized_loss_raw(
                        current_slot,
                        before_liquidation.ok_or(ErrorCode::BrokenInvariant)?,
                    )?
                    .0
            } else {
                market.checkpoint_amm_neutral_inventory_raw(current_slot, None)?;
                market
                    .current_concentrated_spot_prices_e18()?
                    .ok_or(ErrorCode::BrokenInvariant)?
            }
        } else if let Some(stepped) = rematched.or(refilled) {
            // Both prices come from the last fitted point.
            stepped
        } else if socialized_loss || inventory.is_some() || rebuild_for_payment {
            market
                .current_concentrated_spot_prices_e18()?
                .ok_or(ErrorCode::BrokenInvariant)?
        } else {
            SpotPrices {
                base_e18: quote.reserve_end_price_e18,
                quote_e18: quote.reserve_end_quote_price_e18,
            }
        };
        require!(final_spot.base_e18 > 0, ErrorCode::InvalidSettlementPrice);
        let trade_start_price_e18 =
            inventory.map_or(quote.start_price_e18, |reference| reference.actual_start_price_e18);
        market.finalize_amm_trade_after_inventory_checkpoint(
            trade_start_price_e18,
            final_spot.base_e18,
            current_slot,
        )?;
        let depth = market
            .amm
            .concentrated_curve_cache
            .tail_liquidity
            .checked_add(market.amm.concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        market.observe_risk_from_concentrated_curve(final_spot, depth, current_slot)?;
        // The observation caps the directional EMAs at the final mark; the
        // market also held the trade start.
        market
            .risk
            .cap_at_trade_start(trade_start_price_e18, final_spot.base_e18)?;
        // Swaps preserve the lazy risk-refresh revision. A fixed-debt close
        // also completes the lending refresh, as its previous adapter did.
        if liquidation.is_some() {
            market.risk_revision = market.curve_revision;
        }
        market.assert_market_invariants()?;
        // A leverage trade's step waits for the end of its instruction, after
        // the position's own checks (`Market::refill_depth_after_trade`).
        let depth_refill = (!inline_depth_refill && self.funds_depth_refill).then_some(DepthRefillFunding {
            fee_asset,
            base_fee: refill_base_fee,
            protocol_fee_bps,
        });
        Ok(FinalizedSwapState {
            base_rebalance,
            quote_rebalance,
            fees,
            lifecycle,
            liquidation,
            depth_refill,
        })
    }
}

#[cfg(feature = "benchmark")]
include!("../../../benchmark/analysis/backstop_swap.rs");

impl SwapRequest {
    pub(crate) fn prepare(self, market: &mut Market) -> Result<Box<PreparedSwap>> {
        self.prepare_with_cash_policy(market, SwapCashPolicy::Spot)
    }

    /// hLP funding payments need only their protocol share in cash. A spot
    /// swap whose output that share would consume carries the funding;
    /// leverage refuses.
    pub(crate) fn prepare_with_cash_policy(
        self,
        market: &mut Market,
        cash_policy: SwapCashPolicy,
    ) -> Result<Box<PreparedSwap>> {
        self.prepare_book(market, cash_policy, cash_policy == SwapCashPolicy::Spot)
    }

    fn prepare_book(
        self,
        market: &mut Market,
        cash_policy: SwapCashPolicy,
        include_spot_depth: bool,
    ) -> Result<Box<PreparedSwap>> {
        market.accrue_interest_to_slot(self.current_slot)?;
        require_eq!(
            market.base_side.shares.srlp_supply,
            market.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );
        // A deficit leaves its asset with no LP capital, so the curve has an
        // empty side: any input would buy the other side's whole reserve.
        require!(
            market.base_side.fees.ledger.deficit == 0 && market.quote_side.fees.ledger.deficit == 0,
            ErrorCode::InsufficientLiquidity
        );
        let (interest_eligibility, fee_left_out_srlp) = market.swap_fee_eligibility(self.current_slot)?;
        // One trade reads the same few curves many times over.
        if !market.curve_parameters()?.is_cpmm() {
            market.oracle.runtime.memoize_native_geometry();
        }
        if market.base_side.reserves.live_reserve > 0 && market.quote_side.reserves.live_reserve > 0 {
            market.prepare_amm_for_swap(self.current_slot)?;
        }
        let funds_depth_refill = matches!(
            cash_policy,
            SwapCashPolicy::Spot
                | SwapCashPolicy::Borrow { .. }
                | SwapCashPolicy::Decrease { .. }
                | SwapCashPolicy::Close { .. }
        );
        // The step this trade's fee funds refits the curve with the solver
        // its quote builds.
        market.oracle.runtime.keeps_quote_solver |= funds_depth_refill;

        // Concentrated tail+band markets freeze one curve/ownership settlement.
        // Apply at most one center target derived from an earlier observation
        // before freezing this swap's fee/curve state. The observation made by
        // this swap can only schedule a target for a later operation.
        market.curve_parameters()?;
        market.advance_one_amm_controller_target(self.current_slot)?;
        let pre_state = market.dynamic_fee_pre_state(self.current_slot)?;
        let start_price_e18 = market
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        // The trade rebuilds the vaults, so it pays for the rounding first and
        // trades what is left.
        let settlement_rounding = market.trade_rounding(
            self.asset_in,
            self.reserve_credit,
            cash_policy.settlements_paid(),
            self.protocol_fee_bps,
            start_price_e18,
            interest_eligibility,
        )?;
        let rounding_paid = settlement_rounding.total();
        require!(
            rounding_paid == 0 || self.reserve_credit > rounding_paid,
            ErrorCode::InsufficientOutputAmount
        );
        let reserve_credit = self.reserve_credit - rounding_paid;
        let mut preliminary = market.preliminary_swap_inputs_at_reference_price(
            self.asset_in,
            reserve_credit,
            self.current_slot,
            self.current_unix_timestamp,
            pre_state,
            start_price_e18,
        )?;
        if include_spot_depth {
            preliminary.spot_slot = Some(self.current_slot);
        }
        let frozen_before = market.amm.frozen_hlp_mask;
        let (integrated_start, mut concentrated) = market.prepare_current_hlp_quote_with_distress_freeze(
            self.asset_in,
            reserve_credit,
            preliminary,
            self.protocol_fee_bps,
        )?;
        if cash_policy == SwapCashPolicy::Spot
            && (market.base_hlp_vault.debt_shares > 0 || market.quote_hlp_vault.debt_shares > 0)
        {
            crate::transitions::liquidity::apply_concentrated_hlp_recovery(
                market,
                self.asset_in,
                integrated_start,
                // The market has not changed since this price was read, unless
                // the quote froze a vault.
                (market.amm.frozen_hlp_mask == frozen_before).then_some(start_price_e18),
                &mut concentrated,
            )?;
        }
        if concentrated.recovery.bonus_output > 0 {
            market.finalize_concentrated_book_curve(
                integrated_start,
                &mut concentrated,
                self.asset_in,
                true,
                None,
                &mut None,
            )?;
        }
        let transition = prepare_concentrated_hlp_transition(market, &integrated_start, &concentrated, self.asset_in)?;
        concentrated.include_spot_fills()?;
        let cash_available = match cash_policy {
            SwapCashPolicy::LiquidationQuote => true,
            // The vaults settle their funding in every swap. Only the
            // protocol's share of it leaves cash, and a spot swap pays that as
            // far as cash allows (`ProtocolCash::IfCashAllows`). Funding left
            // owing would be valued at whatever price this trade reaches.
            SwapCashPolicy::Spot => {
                market.side(self.asset_in.opposite()).reserves.cash_reserve >= concentrated.gross_amount_out
            }
            SwapCashPolicy::Decrease { debt_asset, .. }
            | SwapCashPolicy::Close { debt_asset, .. }
            | SwapCashPolicy::SettleLiquidation { debt_asset, .. } => {
                require!(debt_asset == self.asset_in.opposite(), ErrorCode::BrokenInvariant);
                let (cash_out, public) = settlement_cash_out(
                    market,
                    cash_policy,
                    concentrated.amount_out,
                    concentrated.gross_amount_out,
                )?;
                transition
                    .interest_cash_floors(market, self.asset_in, cash_out, public)?
                    .available(market)
            }
            _ => transition
                .interest_cash_floors(market, self.asset_in, concentrated.gross_amount_out, None)?
                .available(market),
        };
        require!(cash_available, ErrorCode::InsufficientLiquidity);
        let post_fee_curve_cache = concentrated.post_fee_curve_cache.map(Box::new);
        let quote = AmmSwapQuote {
            settlement_rounding,
            ..concentrated.as_swap_quote(self.asset_in)
        };
        Ok(Box::new(PreparedSwap {
            inventory_settlement: None,
            quoted_slot: self.current_slot,
            quote,
            base_pre_rebalance: HlpRebalanceReceipt {
                target_asset: MarketAsset::Base,
                ..HlpRebalanceReceipt::default()
            },
            quote_pre_rebalance: HlpRebalanceReceipt {
                target_asset: MarketAsset::Quote,
                ..HlpRebalanceReceipt::default()
            },
            fee_eligible_srlp_supply: market
                .yield_eligible_srlp_supply()?
                .checked_sub(fee_left_out_srlp)
                .ok_or(ErrorCode::SupplyUnderflow)?,
            interest_eligibility,
            cash_policy,
            funds_depth_refill,
            post_fee_curve_cache,
            concentrated_transition: Some(Box::new(transition)),
        }))
    }
}

/// Settles a trade's own plan before the same operation writes off debt.
/// Kept out of `apply`'s frame.
#[inline(never)]
fn settle_trade_before_write_off(
    market: &mut Market,
    plan: &ConcentratedHlpTransition,
    current_slot: u64,
) -> Result<Box<(HlpRebalanceReceipt, HlpRebalanceReceipt)>> {
    let receipts = plan.consume_before_write_off(market, crate::transitions::ProtocolCash::IfCashAllows)?;
    // Paid funding can scale the priced point down; the loss reads the
    // curve, so it is refit there first.
    if plan.pays_funding() || plan.has_forfeiture() {
        market.checkpoint_concentrated_curve_cache(current_slot, false)?;
    }
    // Boxed: `PreparedSwap::apply` is at the SBF frame limit.
    Ok(Box::new(receipts))
}

/// Output-asset cash a debt-clearing swap removes, and its public interest
/// settlement `(paid, removed)`: the gross output less the repayment that
/// stays in cash, plus the protocol share of the interest paid, rounded up
/// so the reserved cash never falls short of what the settlement takes
/// after the swap's own funding payments. Liquidation settlement pays
/// principal first.
fn settlement_cash_out(
    market: &Market,
    policy: SwapCashPolicy,
    amount_out: u64,
    gross_amount_out: u64,
) -> Result<(u64, Option<(u64, u128)>)> {
    let (debt_asset, cash_repaid, interest_paid, removed) = match policy {
        SwapCashPolicy::Decrease {
            debt_asset,
            debt_shares,
            debt_principal,
        } => {
            let clearance =
                market
                    .debt
                    .isolated_clearance_for_max(debt_asset, debt_shares, debt_principal, amount_out)?;
            (
                debt_asset,
                clearance.cash_repaid,
                clearance.interest_paid,
                u128::from(clearance.interest_paid),
            )
        }
        SwapCashPolicy::Close {
            debt_asset,
            debt_shares,
            debt_principal,
            shares_to_burn,
            ..
        } => {
            require_gte!(debt_shares, shares_to_burn, ErrorCode::DebtShareMathOverflow);
            if shares_to_burn == 0 {
                require_eq!(debt_shares, 0, ErrorCode::BrokenInvariant);
                require_eq!(debt_principal, 0, ErrorCode::BrokenInvariant);
                (debt_asset, 0, 0, 0)
            } else {
                let aggregate_shares = match debt_asset {
                    MarketAsset::Base => market.debt.isolated_base_shares,
                    MarketAsset::Quote => market.debt.isolated_quote_shares,
                };
                let cash_repaid = Debt::aggregate_debt_reduction_for_shares(
                    aggregate_shares,
                    shares_to_burn,
                    market.debt.borrow_index(debt_asset),
                )?;
                require_gte!(amount_out, cash_repaid, ErrorCode::InsufficientAmount);
                let clearance =
                    market
                        .debt
                        .isolated_clearance_for_max(debt_asset, debt_shares, debt_principal, cash_repaid)?;
                require_eq!(clearance.shares_burned, shares_to_burn, ErrorCode::BrokenInvariant);
                (
                    debt_asset,
                    clearance.cash_repaid,
                    clearance.interest_paid,
                    u128::from(clearance.interest_paid),
                )
            }
        }
        SwapCashPolicy::SettleLiquidation {
            debt_asset,
            principal_removed,
            debt_reduced,
            repayment,
            ..
        } => {
            let interest_paid = repayment.saturating_sub(principal_removed);
            let removed = u128::from(debt_reduced.saturating_sub(principal_removed)).max(u128::from(interest_paid));
            (debt_asset, repayment, interest_paid, removed)
        }
        _ => return err!(ErrorCode::BrokenInvariant),
    };
    let protocol = market
        .side(debt_asset)
        .fees
        .ledger
        .protocol_share_bound(interest_paid)?;
    let cash_out = gross_amount_out
        .checked_sub(cash_repaid)
        .and_then(|value| value.checked_add(protocol))
        .ok_or(ErrorCode::InsufficientAmount)?;
    Ok((cash_out, Some((interest_paid, removed))))
}

pub(crate) fn split_claimable_fee_credit(fee: &SwapFeeBreakdown, total_credit: u64) -> Result<(u64, u64)> {
    let claimable_base_fee = fee.base_fee_debit;
    require_eq!(
        claimable_base_fee
            .checked_add(fee.distributed_surcharge_debit)
            .ok_or(ErrorCode::FeeMathOverflow)?,
        fee.claimable_fee_debit,
        ErrorCode::BrokenInvariant
    );
    require_gte!(fee.claimable_fee_debit, total_credit, ErrorCode::BrokenInvariant);
    if fee.claimable_fee_debit == 0 {
        require_eq!(total_credit, 0, ErrorCode::BrokenInvariant);
        return Ok((0, 0));
    }
    let base_credit = u64::try_from(
        (total_credit as u128)
            .checked_mul(claimable_base_fee as u128)
            .and_then(|value| value.checked_div(fee.claimable_fee_debit as u128))
            .ok_or(ErrorCode::FeeMathOverflow)?,
    )
    .map_err(|_| ErrorCode::FeeMathOverflow)?;
    Ok((
        base_credit,
        total_credit
            .checked_sub(base_credit)
            .ok_or(ErrorCode::FeeMathOverflow)?,
    ))
}

#[cfg(kani)]
mod kani_proofs {
    include!("../../tests/kani/swap.rs");
}

#[cfg(test)]
include!("../../tests/support/ordinary_execution.rs");
