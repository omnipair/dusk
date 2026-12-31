// Verification observes inputs only in the test build. The normal build
// expands every checkpoint to an empty statement, including its arguments.
#[cfg(not(test))]
macro_rules! observe_loss {
    ($name:ident($($arg:expr),*)) => {};
}

mod liquidation;
mod maturity;
mod spot_inventory;
pub(crate) use spot_inventory::SpotFills;
#[cfg(test)]
#[macro_use]
pub(crate) mod loss_inputs {
    include!("../../tests/formal/loss_inputs.rs");
}
mod oracle;
mod swap;
pub use swap::PreparedSwap;
pub(crate) use swap::{split_claimable_fee_credit, FinalizedSwapState, SwapRequest};

pub(crate) mod curve;
pub(crate) mod fees;

pub(crate) use curve::*;
pub(crate) use fees::*;

use anchor_lang::prelude::*;

use crate::{constants::*, errors::ErrorCode, math::*, state::*};

use super::liquidity::{
    quote_integrated_exact_in_with_frozen_fee, IntegratedCurveState, IntegratedFrozenFeeQuote, IntegratedSwapDirection,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AmmPreviewMetrics {
    pub executable_base_reserve: u64,
    pub executable_quote_reserve: u64,
    pub curve_depth_nad: u128,
    pub lower_range_price_e18: u128,
    pub upper_range_price_e18: u128,
    pub concentrated_curve_branch: u8,
    pub ordinary_base_reserve_nad: u128,
    pub ordinary_quote_reserve_nad: u128,
    pub final_spot_price_e18: u128,
}

impl Market {
    pub(crate) fn amm_preview_metrics(&self, fallback_final_spot_price_e18: u128) -> Result<AmmPreviewMetrics> {
        if !self.amm.initialized {
            return Ok(AmmPreviewMetrics {
                final_spot_price_e18: fallback_final_spot_price_e18,
                ..Default::default()
            });
        }
        let geometry = self.oracle.runtime.geometry(self.amm.concentrated_curve_cache)?;
        let ordinary = self.ordinary_curve_point_nad()?;
        let (lower, upper) = geometry.range_prices_e18()?.unwrap_or((0, 0));
        Ok(AmmPreviewMetrics {
            executable_base_reserve: self.curve_reserve(MarketAsset::Base)?,
            executable_quote_reserve: self.curve_reserve(MarketAsset::Quote)?,
            curve_depth_nad: self
                .amm
                .concentrated_curve_cache
                .tail_liquidity
                .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
                .ok_or(ErrorCode::InvariantOverflow)?,
            lower_range_price_e18: lower,
            upper_range_price_e18: upper,
            concentrated_curve_branch: geometry
                .branch(ConcentratedCurvePoint {
                    base_reserve: ordinary.base_reserve,
                    quote_reserve: ordinary.quote_reserve,
                })
                .code(),
            ordinary_base_reserve_nad: ordinary.base_reserve,
            ordinary_quote_reserve_nad: ordinary.quote_reserve,
            final_spot_price_e18: self.execution_spot_at(&geometry, ordinary)?,
        })
    }
}

impl Market {
    /// The configured curve parameters, checked, with what the check derives.
    /// Stored settings are checked on every read; one invocation checks each
    /// setting once.
    pub(crate) fn curve_policy(&self) -> Result<ConcentratedCurvePolicy> {
        self.oracle
            .runtime
            .curve_policy(self.config.amm.stored_curve_parameters()?)
    }

    pub(crate) fn curve_parameters(&self) -> Result<ConcentratedCurveParameters> {
        Ok(self.curve_policy()?.parameters)
    }

    /// The configured curve through `point` at `center_price_e18`. Its
    /// geometry is remembered: the curve just fitted is the next one read.
    #[inline(never)]
    pub(crate) fn fit_curve_with(
        &self,
        solver: &mut Option<ConcentratedCurveSolver>,
        point: ConcentratedCurvePoint,
        center_price_e18: u128,
    ) -> Result<(ConcentratedCurveCache, ConcentratedCurveGeometry)> {
        let (cache, geometry) = fit_concentrated_curve(
            solver,
            point.base_reserve,
            point.quote_reserve,
            center_price_e18,
            self.curve_policy()?,
        )?;
        self.oracle.runtime.remember_geometry(cache, geometry);
        // On an oracle-guided market, the curve already built in this
        // invocation keeps the fit for its own book reads. None is built here:
        // a fit never needs the oracle. A native-priced copy (a liquidation's
        // reference curve) shares the runtime but leaves the memo alone.
        if self.oracle.policy.lambda_bps > 0 {
            if let Some(curve) = self.oracle.runtime.built_curve() {
                curve.remember_native_geometry(point, center_price_e18, self.curve_policy()?, cache, geometry);
            }
        }
        Ok((cache, geometry))
    }

    pub(crate) fn fit_curve(
        &self,
        point: ConcentratedCurvePoint,
        center_price_e18: u128,
    ) -> Result<ConcentratedCurveCache> {
        self.fit_curve_with(&mut None, point, center_price_e18)
            .map(|(cache, _)| cache)
    }

    /// Locks retained surcharge, or an entry's bucket premium, outside
    /// executable and srLP inventory. The reserve vault already holds the
    /// atoms; this ledger is their exclusive claim until a funded recenter
    /// deploys the bucket.
    pub(crate) fn lock_protected_recenter_reserve(&mut self, asset: MarketAsset, amount: u64) -> Result<()> {
        if amount == 0 {
            return Ok(());
        }
        let side = self.side_mut(asset);
        side.reserves.protected_recenter_reserve = side
            .reserves
            .protected_recenter_reserve
            .checked_add(amount)
            .ok_or(ErrorCode::ReserveOverflow)?;
        self.amm.bucket_price_anchor = true;
        self.amm.mark_retention_target_stale();
        Ok(())
    }

    /// Splits a swap's dynamic surcharge into the part the recenter bucket
    /// keeps and the part LPs are paid. While a center move is pending the
    /// bucket keeps what fits beside the live reserve the trade leaves; what
    /// does not fit is paid like any surcharge outside retention. Splitting at
    /// the quote leaves nothing to add to reserves after it.
    pub(crate) fn split_dynamic_surcharge(
        &self,
        asset_in: MarketAsset,
        surcharge: u64,
        amount_in_for_quote: u64,
    ) -> Result<(u64, u64)> {
        if surcharge == 0 || !self.amm.retain_dynamic_surcharge {
            return Ok((0, surcharge));
        }
        let live = self
            .side(asset_in)
            .reserves
            .live_reserve
            .checked_add(u128::from(amount_in_for_quote))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let room = u64::try_from(live)
            .unwrap_or(u64::MAX)
            .saturating_sub(self.side(asset_in).reserves.protected_recenter_reserve);
        let retained = surcharge.min(room);
        Ok((retained, surcharge - retained))
    }

    /// Release unused recenter custody when the operator removes its
    /// controller or a ramp step reaches CPMM. Entrants pay for the bucket as
    /// reserve principal held pro rata by srLP share, so it is released the
    /// same way: into cash, owned by every srLP share, not through the
    /// swap-fee lanes.
    ///
    /// Retained surcharge becomes priced depth only in the center move it
    /// funds, so the release keeps the priced point: the bucket joins the
    /// unpriced remainder (`hlp_funding_*_pricing_offset_nad`), and the depth
    /// refill returns it with trading fees. Priced at once, a one-sided bucket
    /// would move the price by its imbalance at a scheduled slot, and
    /// arbitrage would collect the jump from the LPs. The point is scaled down
    /// its price ray only where the hLP split leaves less ordinary inventory
    /// (a one-sided release revalues the vaults' opposite claims), so a shape
    /// change that follows the release reshapes the point the old shape
    /// priced, never one grown by the bucket.
    pub(crate) fn release_protected_recenter_reserves(&mut self) -> Result<()> {
        require!(!self.hlp_flash_open(), ErrorCode::LiquidationSessionActive);
        let held = self.base_side.reserves.protected_recenter_reserve > 0
            || self.quote_side.reserves.protected_recenter_reserve > 0;
        // Without a curve there is no price to keep; a pool of only the
        // locked minimum is reset by its checkpoint.
        let priced =
            if held && self.amm.initialized && !self.curve_wiped() && self.base_side.shares.srlp_supply > MIN_LIQUIDITY
            {
                Some(self.ordinary_curve_point_nad()?)
            } else {
                None
            };
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let side = self.side_mut(asset);
            let amount = side.reserves.protected_recenter_reserve;
            if amount == 0 {
                continue;
            }
            side.reserves.protected_recenter_reserve = 0;
            side.credit_reserve(amount, true)?;
            self.amm.bucket_price_anchor = true;
        }
        if let Some(point) = priced {
            self.preserve_hlp_pricing_point(point)?;
        }
        Ok(())
    }

    /// A recorded interest deficit leaves its asset with no LP capital, so
    /// the market has no curve. It never regains one (deposits refuse) and
    /// never trades again (swaps refuse). Every curve reader treats it like
    /// an empty market, which keeps the price-free exits open: claims,
    /// repayment, collateral moves, srLP exits and flash liquidation.
    pub(crate) fn curve_wiped(&self) -> bool {
        self.base_side.fees.ledger.deficit > 0 || self.quote_side.fees.ledger.deficit > 0
    }

    /// The checkpoint of a wiped market. No curve remains to observe, so
    /// risk keeps its last prices, depth and valuation curve: positions are
    /// valued, and liquidated, at the last observation. Vaults the terminal
    /// close would accept are frozen at their EMA marks.
    pub(crate) fn observe_wiped_curve(&mut self, current_slot: u64) -> Result<()> {
        self.risk.last_snapshot_slot = current_slot;
        self.risk_revision = self.curve_revision;
        self.last_update_slot = current_slot;
        self.freeze_ema_insolvent_hlp_vaults(current_slot)
    }

    /// `observe_wiped_curve` after a transition that changed reserves.
    fn finalize_wiped_curve(&mut self, current_slot: u64) -> Result<()> {
        self.advance_curve_revision()?;
        self.observe_wiped_curve(current_slot)
    }

    pub(crate) fn advance_curve_revision(&mut self) -> Result<()> {
        self.curve_revision = self
            .curve_revision
            .checked_add(1)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
    }

    /// Reserve mutations invalidate a previously projected center/ramp cost.
    /// Keep the last evaluated target sticky and retain dynamic surcharge until
    /// the next genuine user operation values the actual move; the controller
    /// releases retention when that valuation finds no move pending.
    /// CPMM and controller-disabled pools have no concentration impairment, so
    /// their surcharge remains immediately claimable.
    pub(crate) fn defer_amm_retention_target(&mut self) -> Result<()> {
        if !self.amm.initialized {
            return Ok(());
        }
        self.defer_amm_retention_target_for(self.curve_parameters()?)
    }

    /// `defer_amm_retention_target` on an initialized AMM whose validated
    /// curve parameters the caller already holds.
    #[inline(always)]
    fn defer_amm_retention_target_for(&mut self, parameters: ConcentratedCurveParameters) -> Result<()> {
        if !parameters.is_cpmm() && self.config.amm.adjustment_step_nad > 0 {
            self.amm.mark_retention_target_stale();
        } else {
            self.amm
                .refresh_retention_target(self.amm.curve_depth_per_share_nad, 0)?;
        }
        Ok(())
    }

    /// Lazily initializes the oracle-less AMM from the first complete
    /// two-sided liquidity state. No external price is consulted.
    pub(crate) fn ensure_amm_initialized(&mut self, current_slot: u64) -> Result<bool> {
        if self.amm.initialized || self.curve_wiped() {
            return Ok(false);
        }
        let reserves = self.curve_reserves_nad()?;
        if reserves.base == 0 && reserves.quote == 0 {
            return Ok(false);
        }
        require!(
            reserves.base > 0 && reserves.quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        require!(self.base_side.shares.srlp_supply > 0, ErrorCode::SupplyUnderflow);

        let center_price_e18 = self.current_curve_center_price_e18()?;
        let concentrated_curve_cache = self.fit_curve(self.ordinary_curve_point_nad()?, center_price_e18)?;
        let curve_depth_nad = concentrated_curve_cache
            .tail_liquidity
            .checked_add(concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        let curve_depth_per_share_nad = self.curve_depth_per_share_nad(curve_depth_nad)?;
        let launch_reference_price_e18 = self.amm.launch_reference_price_e18;
        let launch_fee_progress_offset = self.amm.launch_fee_progress_offset;
        let concentration_ramp = self.amm.concentration_ramp;
        let base_pricing_offset = self.amm.hlp_funding_base_pricing_offset_nad;
        let quote_pricing_offset = self.amm.hlp_funding_quote_pricing_offset_nad;
        let mut state = AmmState::initialize(
            &self.config.amm,
            center_price_e18,
            curve_depth_per_share_nad,
            current_slot,
        )?;
        state.launch_reference_price_e18 = launch_reference_price_e18;
        state.launch_fee_progress_offset = launch_fee_progress_offset;
        state.concentration_ramp = concentration_ramp;
        state.hlp_funding_base_pricing_offset_nad = base_pricing_offset;
        state.hlp_funding_quote_pricing_offset_nad = quote_pricing_offset;
        state.concentrated_curve_cache = concentrated_curve_cache;
        state.refresh_retention_target(curve_depth_per_share_nad, 0)?;
        *self.amm = state;
        self.checkpoint_oracle_risk_depth(true)?;
        Ok(true)
    }

    fn refresh_concentrated_curve_cache(&mut self, current_slot: u64, loss: bool) -> Result<(SpotPrices, u128)> {
        let curve_depth_nad = self.checkpoint_concentrated_curve_cache(current_slot, loss)?;
        let spot = self
            .current_concentrated_spot_prices_e18()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        Ok((spot, curve_depth_nad))
    }

    fn checkpoint_concentrated_curve_cache(&mut self, current_slot: u64, loss: bool) -> Result<u128> {
        self.ensure_amm_initialized(current_slot)?;
        require!(self.amm.initialized, ErrorCode::BrokenInvariant);
        if loss {
            self.bound_unpriced_funding_inventory()?;
        }
        let cache = self.fit_curve(self.ordinary_curve_point_nad()?, self.current_curve_center_price_e18()?)?;
        let curve_depth_nad = cache
            .tail_liquidity
            .checked_add(cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        let curve_depth_per_share_nad = self.curve_depth_per_share_nad(curve_depth_nad)?;
        self.amm.concentrated_curve_cache = cache;
        if loss {
            self.amm.checkpoint_recenter_or_loss(curve_depth_per_share_nad);
        } else {
            self.amm.checkpoint_neutral_liquidity(curve_depth_per_share_nad);
        }
        self.checkpoint_oracle_risk_depth(loss)?;
        Ok(curve_depth_nad)
    }

    /// Records the stored curve's depth per share at the current srLP supply. A
    /// hedge that mints or burns srLP changes depth per share without changing
    /// the curve, so it neither funds a recenter nor charges one.
    pub(crate) fn checkpoint_curve_depth_per_share(&mut self) -> Result<()> {
        if self.amm.initialized {
            let cache = self.amm.concentrated_curve_cache;
            let depth = cache
                .tail_liquidity
                .checked_add(cache.concentrated_liquidity)
                .ok_or(ErrorCode::InvariantOverflow)?;
            self.amm
                .checkpoint_neutral_liquidity(self.curve_depth_per_share_nad(depth)?);
        }
        Ok(())
    }

    /// Same accounting checkpoint without recomputing the forward protection
    /// target. Composite transitions use this between internal legs and
    /// refresh once after their final reserve state is known. A swap may pass
    /// the exact cache already prepared at its final endpoint.
    pub(crate) fn checkpoint_amm_neutral_inventory_raw(
        &mut self,
        current_slot: u64,
        prepared_cache: Option<ConcentratedCurveCache>,
    ) -> Result<()> {
        self.ensure_amm_initialized(current_slot)?;
        if !self.amm.initialized {
            require!(prepared_cache.is_none(), ErrorCode::BrokenInvariant);
            return Ok(());
        }
        if let Some(cache) = prepared_cache {
            require!(
                cache.parameters() == self.curve_parameters()?,
                ErrorCode::BrokenInvariant
            );
            require_eq!(
                cache.math_revision,
                CONCENTRATED_CURVE_MATH_REVISION,
                ErrorCode::BrokenInvariant
            );
            let curve_depth_nad = cache
                .tail_liquidity
                .checked_add(cache.concentrated_liquidity)
                .ok_or(ErrorCode::InvariantOverflow)?;
            let curve_depth_per_share_nad = self.curve_depth_per_share_nad(curve_depth_nad)?;
            self.amm.concentrated_curve_cache = cache;
            self.amm.checkpoint_neutral_liquidity(curve_depth_per_share_nad);
        } else {
            self.checkpoint_concentrated_curve_cache(current_slot, false)?;
        }
        self.checkpoint_oracle_risk_depth(false)?;
        Ok(())
    }

    /// Socialized-loss checkpoint for concentrated curve state. Accrued unpaid interest has already
    /// been removed from curve reserves, so only actual executable-liquidity
    /// loss consumes protected profit.
    /// `before` is the priced point before the loss; the curve keeps it,
    /// shrunk to the inventory left (`keep_pricing_point_after_loss`).
    pub(crate) fn checkpoint_amm_socialized_loss_raw(
        &mut self,
        current_slot: u64,
        before: PricingPoint,
    ) -> Result<(SpotPrices, u128)> {
        self.keep_pricing_point_after_loss(before)?;
        self.refresh_concentrated_curve_cache(current_slot, true)
    }

    /// Finalize an atomic share/reserve haircut. Unlike the raw checkpoint
    /// used inside multi-leg leverage settlement, this is a complete public
    /// transition: retention state, revision, empty-market state, and risk all
    /// advance together.
    pub(crate) fn finalize_amm_socialized_loss_and_observe_risk(
        &mut self,
        current_slot: u64,
        before: PricingPoint,
    ) -> Result<()> {
        if self.base_side.shares.srlp_supply == MIN_LIQUIDITY {
            return self.finalize_amm_transition_and_observe_risk(current_slot);
        }
        if self.curve_wiped() {
            return self.finalize_wiped_curve(current_slot);
        }
        let (spot, curve_depth_nad) = self.checkpoint_amm_socialized_loss_raw(current_slot, before)?;
        self.defer_amm_retention_target()?;
        self.advance_curve_revision()?;
        self.observe_risk_from_concentrated_curve(spot, curve_depth_nad, current_slot)?;
        self.risk_revision = self.curve_revision;
        Ok(())
    }

    /// The base mark a non-trade operation starts from, zero when the market
    /// has none (no curve, a wiped one, or no usable report).
    pub(crate) fn operation_start_mark_e18(&self) -> Result<u128> {
        if !self.amm.initialized || self.curve_wiped() || self.oracle_price_unavailable() {
            return Ok(0);
        }
        Ok(self
            .current_concentrated_spot_prices_e18()?
            .map_or(0, |spot| spot.base_e18))
    }

    /// After a non-trade operation that moved the mark has observed its end
    /// (cached as the spot), cap the directional EMAs at the mark it started
    /// from, as a trade does: a report bound before it and never observed
    /// must not be hidden behind the move.
    pub(crate) fn cap_risk_at_operation_start(&mut self, start_base_e18: u128) -> Result<()> {
        if !self.amm.initialized || self.curve_wiped() || self.oracle_price_unavailable() {
            return Ok(());
        }
        let end_base_e18 = self.risk.cached_spot_base_price_e18;
        self.risk.cap_at_trade_start(start_base_e18, end_base_e18)
    }

    /// Reuse a current risk price only when repayment leaves both the executable
    /// reserves and refreshed curve geometry unchanged. Always checkpoint depth
    /// and the protected floor, including changes from accrued hLP funding.
    pub(crate) fn finalize_debt_repayment(&mut self, current_slot: u64, before: CurveReservesNad) -> Result<()> {
        if self.curve_wiped() {
            return self.finalize_wiped_curve(current_slot);
        }
        if self.oracle_price_unavailable() {
            // Rebuild cash/debt geometry, but do not turn a stale report into
            // a new risk observation. Revision invalidation forces a fresh
            // price before any later price-sensitive operation.
            return self.finalize_amm_transition(current_slot);
        }
        if self.amm.initialized
            && self.base_side.shares.srlp_supply > MIN_LIQUIDITY
            && before == self.curve_reserves_nad()?
        {
            let risk_current =
                self.risk_revision == self.curve_revision && self.risk.last_snapshot_slot == current_slot;
            let prior_cache = self.amm.concentrated_curve_cache;
            let curve_depth_nad = self.checkpoint_concentrated_curve_cache(current_slot, false)?;
            self.defer_amm_retention_target()?;
            self.advance_curve_revision()?;
            if risk_current && prior_cache == self.amm.concentrated_curve_cache {
                self.observe_risk_from_concentrated_curve(
                    SpotPrices {
                        base_e18: self.risk.cached_spot_base_price_e18,
                        quote_e18: self.risk.cached_spot_quote_price_e18,
                    },
                    curve_depth_nad,
                    current_slot,
                )?;
                self.risk_revision = self.curve_revision;
            } else {
                self.refresh_risk_at_slot(current_slot)?;
            }
            Ok(())
        } else {
            self.finalize_amm_transition_and_observe_risk(current_slot)
        }
    }

    /// Finalizes a complete non-trade transition. First liquidity is already fully
    /// checkpointed by initialization and has no stale forward target.
    pub(crate) fn finalize_amm_transition(&mut self, current_slot: u64) -> Result<()> {
        if self.curve_wiped() {
            return self.finalize_wiped_curve(current_slot);
        }
        if self.ensure_amm_initialized(current_slot)? {
            self.advance_curve_revision()?;
            return Ok(());
        }
        if !self.amm.initialized {
            return Ok(());
        }
        self.checkpoint_amm_neutral_inventory_raw(current_slot, None)?;
        self.defer_amm_retention_target()?;
        self.advance_curve_revision()
    }

    /// Finalizes a non-trade reserve/share mutation and records the exact
    /// applied curve from one evaluation, sharing one canonical result between
    /// transition accounting and risk observation.
    pub(crate) fn finalize_amm_transition_and_observe_risk(&mut self, current_slot: u64) -> Result<()> {
        if self.base_side.shares.srlp_supply == MIN_LIQUIDITY {
            require_eq!(
                self.base_side.shares.srlp_supply,
                self.quote_side.shares.srlp_supply,
                ErrorCode::BrokenInvariant
            );
            require!(
                self.debt.fixed_base_shares == 0
                    && self.debt.fixed_quote_shares == 0
                    && self.debt.isolated_base_shares == 0
                    && self.debt.isolated_quote_shares == 0
                    && self.debt.fixed_base_principal == 0
                    && self.debt.fixed_quote_principal == 0
                    && self.debt.isolated_base_principal == 0
                    && self.debt.isolated_quote_principal == 0
                    && self.base_side.reserves.live_reserve == u128::from(self.base_side.reserves.cash_reserve)
                    && self.quote_side.reserves.live_reserve == u128::from(self.quote_side.reserves.cash_reserve)
                    // Only an hLP position blocks the reset. Unlike
                    // `has_active_hlp`, which also chooses the swap account
                    // layout, dust receipts of a vault that holds nothing do
                    // not, or they would block the last LP's exit.
                    && self.base_hlp_vault.holds_nothing()
                    && self.quote_hlp_vault.holds_nothing()
                    && self.amm.frozen_hlp_mask == 0,
                ErrorCode::InsufficientLiquidity
            );
            // No LP ownership survives the reset. Cash first pays what holders
            // are owed (credited interest and the protocol's unpaid share),
            // the retained bucket included; the rest has no owner and goes to
            // the protocol fee lane. The pool is left empty, so the next
            // deposit is a first deposit and nothing the departed LPs left
            // prices it.
            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                let side = self.side_mut(asset);
                let bucket = side.reserves.protected_recenter_reserve;
                side.reserves.protected_recenter_reserve = 0;
                side.credit_reserve(bucket, true)?;
                let owed = side
                    .fees
                    .ledger
                    .credited
                    .checked_add(side.fees.ledger.protocol_unpaid)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                let ownerless = u64::try_from(u128::from(side.reserves.cash_reserve).saturating_sub(owed))
                    .map_err(|_| ErrorCode::MarketMathOverflow)?;
                side.debit_reserve(ownerless, true)?;
                side.fees.interest_protocol_fee_liability = side
                    .fees
                    .interest_protocol_fee_liability
                    .checked_add(ownerless)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
            // A relaunch is priced like a launch: a guided market at its
            // oracle, any other at its first deposit's own price.
            self.amm.launch_reference_price_e18 = 0;
            self.amm.concentrated_curve_cache = Default::default();
            self.amm.initialized = false;
            self.amm.bucket_price_anchor = false;
            self.amm.hlp_funding_base_pricing_offset_nad = 0;
            self.amm.hlp_funding_quote_pricing_offset_nad = 0;
            self.amm.curve_depth_per_share_nad = 0;
            self.amm.protected_floor_per_share_nad = 0;
            self.amm.retention_required_nad = 0;
            self.amm.retention_stop_nad = 0;
            self.amm.retention_hard_cap_nad = 0;
            self.amm.retain_dynamic_surcharge = false;
            self.amm.retention_target_saturated = false;
            self.amm.retention_target_stale = false;
            self.amm.deferred_controller_target.clear();
            self.risk = Default::default();
            // The oracle ceiling belongs to the LPs who left; a relaunch starts
            // at its own live tail.
            self.oracle.recognized_tail_liquidity = 0;
            self.oracle.recognized_ordinary_supply = 0;
            self.oracle_ceiling_loss = 0;
            self.advance_curve_revision()?;
            self.risk_revision = self.curve_revision;
            self.last_update_slot = current_slot;
            return Ok(());
        }
        if self.curve_wiped() {
            return self.finalize_wiped_curve(current_slot);
        }
        let reserves = self.curve_reserves_nad()?;
        if reserves.base == 0 && reserves.quote == 0 {
            return Ok(());
        }
        require!(
            reserves.base > 0 && reserves.quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        require!(self.base_side.shares.srlp_supply > 0, ErrorCode::SupplyUnderflow);

        if !self.amm.initialized {
            self.ensure_amm_initialized(current_slot)?;
        } else {
            self.refresh_concentrated_curve_cache(current_slot, false)?;
            self.defer_amm_retention_target()?;
        }
        self.advance_curve_revision()?;
        let curve_depth_nad = self
            .amm
            .concentrated_curve_cache
            .tail_liquidity
            .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        let spot = self
            .current_concentrated_spot_prices_e18()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        self.observe_risk_from_concentrated_curve(spot, curve_depth_nad, current_slot)?;
        self.risk_revision = self.curve_revision;
        Ok(())
    }

    /// Initializes slot-driven AMM state. Deferred center moves are evaluated
    /// lazily by genuine user operations.
    #[inline(always)]
    pub(crate) fn advance_amm_clock(&mut self, current_slot: u64) -> Result<()> {
        if self.amm.initialized && self.amm.last_observation_slot == current_slot {
            return Ok(());
        }
        self.ensure_amm_initialized(current_slot)?;
        if self.amm.initialized {
            self.amm
                .observe_slot_from_validated_config(&self.config.amm, current_slot)?;
        }
        Ok(())
    }

    /// Depth refill. A write-off, close or rescue keeps the price, so the
    /// inventory its kept point can no longer hold stays an unpriced
    /// remainder (`hlp_funding_*_pricing_offset_nad`): LP-owned and paid on
    /// exit, but no depth. A settled spot swap returns part of it to the
    /// priced point, at the swap's endpoint, from the remainder of the asset
    /// its fee was paid in: at most half the swap's base fee, and never more
    /// than the LPs' share of it. It reads no price and no clock.
    ///
    /// A step hands everyone else at most its own size in value, and the
    /// trade that funded it already paid twice that in fees, so no sequence
    /// of trades, held for any number of slots, earns more from the steps
    /// than half the fees it paid, and LPs never give away more than the
    /// claimable fee they keep. A market that does not trade does not refill; a market with
    /// no swap fee, or whose LPs keep none of it, keeps its remainder idle.
    /// Dynamic surcharges fund nothing: they are largest exactly when a trade
    /// moved furthest, so they would deploy the largest steps at the most
    /// pushed prices.
    ///
    /// This is the one rule that grows the priced point toward the
    /// inventory, and it never passes it. A step the curve cannot be fitted
    /// at is skipped; only a broken invariant fails the swap. Returns the
    /// spot prices the committed step left, none when it took no step.
    ///
    /// The fit reuses the curve solver the trade's quote kept for the same
    /// center and policy, and the spot is read off the fitted geometry at the
    /// fitted point: both are what the market's own curve reads would
    /// rebuild after the step.
    #[inline(never)]
    pub(crate) fn refill_depth_from_fee(
        &mut self,
        fee_asset: MarketAsset,
        base_fee: u64,
        protocol_fee_bps: u16,
    ) -> Result<Option<SpotPrices>> {
        let (base_offset, quote_offset) = (
            self.amm.hlp_funding_base_pricing_offset_nad,
            self.amm.hlp_funding_quote_pricing_offset_nad,
        );
        let offset = match fee_asset {
            MarketAsset::Base => base_offset,
            MarketAsset::Quote => quote_offset,
        };
        if offset == 0
            || base_fee == 0
            || !self.amm.initialized
            || self.curve_wiped()
            || self.base_side.shares.srlp_supply <= MIN_LIQUIDITY
        {
            return Ok(None);
        }
        // Fit the step before anything is written.
        let fitted = (|| {
            // Only the LP fee kept at face funds a step.
            let kept_lp_fee = self.kept_lp_fee(base_fee, protocol_fee_bps)?;
            let decimals = self.side(fee_asset).asset_decimals;
            let funded = (self.normalize_amount(u128::from(base_fee), decimals)? / 2)
                .min(self.normalize_amount(u128::from(kept_lp_fee), decimals)?);
            let moved = i128::try_from(offset.unsigned_abs().min(funded)).map_err(|_| ErrorCode::MarketMathOverflow)?;
            if moved == 0 {
                return Ok(None);
            }
            // The offset moves toward zero and never past it, so the priced
            // point never passes the inventory.
            let next = offset.checked_add(moved).ok_or(ErrorCode::MarketMathOverflow)?;
            require!(next <= 0, ErrorCode::BrokenInvariant);
            let (base, quote) = match fee_asset {
                MarketAsset::Base => (next, quote_offset),
                MarketAsset::Quote => (base_offset, next),
            };
            let point = self.ordinary_inventory_point_nad()?.shifted(base, quote)?;
            let center_price_e18 = self.current_curve_center_price_e18()?;
            let parameters = self.curve_parameters()?;
            let mut built = None;
            let mut kept = self.oracle.runtime.solver_slot(false);
            let (cache, geometry) =
                self.fit_curve_with(kept.as_deref_mut().unwrap_or(&mut built), point, center_price_e18)?;
            let curve_depth_per_share_nad = self.curve_depth_per_share_nad(
                cache
                    .tail_liquidity
                    .checked_add(cache.concentrated_liquidity)
                    .ok_or(ErrorCode::InvariantOverflow)?,
            )?;
            Ok(Some((
                point,
                base,
                quote,
                center_price_e18,
                parameters,
                cache,
                geometry,
                curve_depth_per_share_nad,
            )))
        })();
        let (point, base, quote, center_price_e18, parameters, cache, geometry, curve_depth_per_share_nad) =
            match fitted {
                Ok(Some(step)) => step,
                Ok(None) => return Ok(None),
                Err(error) if error == anchor_lang::error::Error::from(ErrorCode::BrokenInvariant) => {
                    return Err(error)
                }
                Err(_) => return Ok(None),
            };
        // The depth a step returns is LP inventory the pool already held, so
        // the protected floor moves with it (neutral): it funds no recenter.
        let tail_before = self.amm.concentrated_curve_cache.tail_liquidity;
        self.amm.hlp_funding_base_pricing_offset_nad = base;
        self.amm.hlp_funding_quote_pricing_offset_nad = quote;
        self.amm.concentrated_curve_cache = cache;
        self.amm.checkpoint_neutral_liquidity(curve_depth_per_share_nad);
        self.checkpoint_oracle_risk_depth(false)?;
        // On an oracle market a step gives the recognized-depth ceiling back
        // the tail it returned, at most what losses took from it. The tail a
        // step adds depends on where the native point sits, which an
        // oracle-priced trade moves at no cost, so only that stored record
        // keeps the ceiling at or below its level before the losses.
        if self.oracle.policy.lambda_bps > 0 && self.oracle.recognized_ordinary_supply > 0 {
            let raise = cache
                .tail_liquidity
                .saturating_sub(tail_before)
                .min(self.oracle_ceiling_loss);
            self.oracle.recognized_tail_liquidity = self.oracle.recognized_tail_liquidity.saturating_add(raise);
            self.oracle_ceiling_loss -= raise;
        }
        self.defer_amm_retention_target_for(parameters)?;
        self.advance_curve_revision()?;
        // `current_concentrated_spot_prices_e18` at the state just written:
        // its priced point is `point` and its cache's geometry is `geometry`.
        let spot = if self.oracle.policy.lambda_bps > 0 {
            let curve = self
                .oracle
                .runtime
                .curve(parameters, center_price_e18, self.oracle.policy)?;
            SpotPrices::from_base_mark(curve.spot_price_e18(point)?)?
        } else if parameters.is_cpmm() {
            SpotPrices::from_reserves(point.base_reserve, point.quote_reserve)?
        } else {
            geometry.spot_prices_e18_prevalidated(point)?
        };
        Ok(Some(spot))
    }

    /// The depth refill step a leverage trade's fee funds, taken at the end
    /// of its instruction, after the position's health checks and receipt,
    /// so they never see it. The step is fitted afresh on the final
    /// inventory. Its move is then recorded as a trade from the leverage
    /// trade's recorded end, as a second trade in the same slot would be: the
    /// AMM EMA input, volatility, the risk snapshot and the directional caps
    /// all match the curve the step left. Kept out of the leverage
    /// transitions' frames.
    #[inline(never)]
    pub(crate) fn refill_depth_after_trade(
        &mut self,
        funding: Option<DepthRefillFunding>,
        current_slot: u64,
    ) -> Result<()> {
        let Some(funding) = funding else {
            return Ok(());
        };
        let start_price_e18 = self.amm.last_trade_price_e18;
        let Some(end) = self.refill_depth_from_fee(funding.fee_asset, funding.base_fee, funding.protocol_fee_bps)?
        else {
            return Ok(());
        };
        self.finalize_amm_trade_after_inventory_checkpoint(start_price_e18, end.base_e18, current_slot)?;
        let depth = self
            .amm
            .concentrated_curve_cache
            .tail_liquidity
            .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.observe_risk_from_concentrated_curve(end, depth, current_slot)?;
        self.risk.cap_at_trade_start(start_price_e18, end.base_e18)
    }

    /// Advances slot-derived signals before a swap-like operation. The caller
    /// invokes `advance_one_amm_controller_target` before hLP pre-positioning;
    /// hLP residual safety therefore covers the complete controller-plus-trade
    /// path and positioning observes the applied curve.
    #[inline(always)]
    pub(crate) fn prepare_amm_for_swap(&mut self, current_slot: u64) -> Result<()> {
        self.advance_amm_clock(current_slot)?;
        self.advance_concentration_ramp(current_slot)?;
        Ok(())
    }

    /// Lazily advances at most one already-authorized center target. No
    /// transition depends on a keeper or auxiliary instruction.
    pub(crate) fn advance_one_amm_controller_target(&mut self, current_slot: u64) -> Result<bool> {
        if !self.amm.initialized {
            return Ok(false);
        }
        let parameters = self.curve_parameters()?;
        self.advance_one_concentrated_controller_target(current_slot, parameters)
    }

    /// Applies at most one sticky-center move for the concentrated curve. The
    /// candidate geometry is reconstructed from unchanged ordinary reserves
    /// by a closed-form branch quadratic, then admitted through the existing
    /// protected-profit budget. It affects only later swaps.
    fn advance_one_concentrated_controller_target(
        &mut self,
        current_slot: u64,
        parameters: ConcentratedCurveParameters,
    ) -> Result<bool> {
        if parameters.is_cpmm() || self.config.amm.adjustment_step_nad == 0 {
            self.amm.deferred_controller_target.clear();
            self.amm
                .refresh_retention_target(self.amm.curve_depth_per_share_nad, 0)?;
            return Ok(false);
        }

        // One move decision per slot. The slot's first
        // operation decides before its own swap moves the price, and records
        // the slot whether or not it moves; a committed move records it in
        // `commit_concentrated_recenter`. A later operation in the same slot
        // may still value the retention target, but cannot commit or defer a
        // move against a spot pushed within the slot, so a push cannot buy a
        // recenter from the bucket and trade back against the deeper curve.
        let repeated_slot = current_slot <= self.amm.last_adjustment_slot;
        let ordinary = self.ordinary_curve_point_nad()?;
        let mut candidate_center = 0_u128;
        let mut pending = self.amm.deferred_controller_target;
        if pending.is_active() {
            require_eq!(
                pending.kind,
                DeferredControllerTarget::RECENTER,
                ErrorCode::BrokenInvariant
            );
            if pending.created_slot >= current_slot {
                self.amm.last_adjustment_slot = current_slot;
                return Ok(false);
            }
            // The slot has decided. Clearing the target here would decide
            // "no move" against a spot pushed within the slot and switch
            // retention off; the next slot reads it.
            if repeated_slot {
                return Ok(false);
            }
            let center = self.amm.center_price_e18;
            let target = self.concentrated_recenter_target_e18(ordinary)?;
            let distance = mul_div_u128(center.abs_diff(target), NAD as u128, center)?;
            let reachable = if pending.center_price_e18 > center {
                target >= pending.center_price_e18
            } else {
                target <= pending.center_price_e18
            };
            if distance <= self.config.amm.adjustment_step_nad as u128 || !reachable {
                self.amm.deferred_controller_target.clear();
                self.amm
                    .refresh_retention_target(self.amm.curve_depth_per_share_nad, 0)?;
                pending.clear();
            } else if pending.saturated
                && self.base_side.reserves.protected_recenter_reserve == 0
                && self.quote_side.reserves.protected_recenter_reserve == 0
            {
                self.amm.last_adjustment_slot = current_slot;
                return Ok(false);
            } else {
                candidate_center = pending.center_price_e18;
            }
        }

        if candidate_center == 0 {
            let center = self.amm.center_price_e18;
            let target = self.concentrated_recenter_target_e18(ordinary)?;
            let distance = mul_div_u128(center.abs_diff(target), NAD as u128, center)?;
            let step = (self.config.amm.adjustment_step_nad as u128).max(distance / 5);
            // No move is pending. Value the target now so the dynamic
            // surcharge is distributed instead of retained for a recenter
            // that will not happen.
            if distance <= step {
                self.amm
                    .refresh_retention_target(self.amm.curve_depth_per_share_nad, 0)?;
                self.amm.last_adjustment_slot = current_slot;
                return Ok(false);
            }
            // A move is wanted but this slot has already decided; leave the
            // target stale so retention continues until the next slot values it.
            if repeated_slot {
                return Ok(false);
            }
            // Curve-style adaptive step toward the EMA. Existing funded-profit
            // admission remains mandatory for the complete candidate move.
            // floor((center * (distance - step) + target * step) / distance),
            // written as a move from the center so no price is multiplied by
            // a NAD-scaled distance.
            candidate_center = if target >= center {
                center
                    .checked_add(mul_div_u128(target - center, step, distance)?)
                    .ok_or(ErrorCode::MarketMathOverflow)?
            } else {
                center - mul_div_ceil_u128(center - target, step, distance)?
            };
            if candidate_center == center {
                self.amm
                    .refresh_retention_target(self.amm.curve_depth_per_share_nad, 0)?;
                self.amm.last_adjustment_slot = current_slot;
                return Ok(false);
            }
        }

        let protected_base = self.base_side.reserves.protected_recenter_reserve;
        let protected_quote = self.quote_side.reserves.protected_recenter_reserve;
        // A bucket the hLP split cannot place cannot fund this move: when the
        // ordinary inventory is too thin to carry the vaults' pro-rata share
        // of it, the re-split fails. The controller then values the move
        // without the bucket instead of reverting every operation that runs
        // it.
        let bucket_cache = if protected_base > 0 || protected_quote > 0 {
            (|| -> Result<_> {
                let mut reserves = self.curve_reserves_nad()?;
                reserves.base = reserves
                    .base
                    .checked_add(self.normalize_amount(protected_base as u128, self.base_side.asset_decimals)?)
                    .ok_or(ErrorCode::ReserveOverflow)?;
                reserves.quote = reserves
                    .quote
                    .checked_add(self.normalize_amount(protected_quote as u128, self.quote_side.asset_decimals)?)
                    .ok_or(ErrorCode::ReserveOverflow)?;
                // Quotes evaluate the frozen-adjusted point; admit and cache
                // the deployed inventory at that same point.
                let point = self.frozen_adjusted_ordinary(&self.hlp_curve_basis_from_reserves_nad(reserves)?)?;
                Ok((point, self.fit_curve(point, candidate_center)?))
            })()
            .ok()
        } else {
            None
        };
        let depth = |cache: ConcentratedCurveCache| {
            self.curve_depth_per_share_nad(
                cache
                    .tail_liquidity
                    .checked_add(cache.concentrated_liquidity)
                    .ok_or(ErrorCode::InvariantOverflow)?,
            )
        };
        let deploying_protected = bucket_cache.is_some();
        let mut candidate_cache = match bucket_cache {
            Some((_, cache)) => cache,
            None => self.fit_curve(ordinary, candidate_center)?,
        };
        let mut candidate_curve_depth_per_share = depth(candidate_cache)?;
        // A protected bucket is sufficient only when deploying every locked
        // atom leaves srLP curve principal no lower than before the center
        // move. This avoids assigning a fungible token-value conversion to
        // the curve-depth metric and makes the funding proof exact.
        let mut protected_funds_move =
            deploying_protected && candidate_curve_depth_per_share >= self.amm.curve_depth_per_share_nad;
        if protected_funds_move {
            // The bucket pays for impairment only. A move that keeps depth
            // per share at the ordinary inventory commits there unfunded and
            // leaves the bucket locked for a move that needs it.
            let ordinary_cache = self.fit_curve(ordinary, candidate_center)?;
            let ordinary_curve_depth_per_share = depth(ordinary_cache)?;
            if ordinary_curve_depth_per_share >= self.amm.curve_depth_per_share_nad {
                candidate_cache = ordinary_cache;
                candidate_curve_depth_per_share = ordinary_curve_depth_per_share;
                protected_funds_move = false;
            }
        }
        let impairment = self
            .amm
            .curve_depth_per_share_nad
            .saturating_sub(candidate_curve_depth_per_share);
        let covered = if impairment == 0 {
            0
        } else {
            mul_bps_ceil(impairment, PROTECTED_LIQUIDITY_COVERAGE_BPS)?
                .checked_add(mul_bps_ceil(
                    self.amm.curve_depth_per_share_nad,
                    PROTECTED_LIQUIDITY_GUARD_BPS,
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?
        };
        if protected_funds_move || self.amm.recenter_is_funded(covered) {
            // Validate the fallible commit domain before making the physical
            // bucket executable. On-chain rollback is still the outer atomic
            // boundary; these checks also keep native callers disciplined.
            // Fitting the candidate already validated its geometry.
            self.config.amm.validate()?;
            require!(current_slot > self.amm.last_adjustment_slot, ErrorCode::InvalidArgument);
            if protected_funds_move {
                let new_base_live = self
                    .base_side
                    .reserves
                    .live_reserve
                    .checked_add(u128::from(protected_base))
                    .ok_or(ErrorCode::ReserveOverflow)?;
                let new_base_cash = self
                    .base_side
                    .reserves
                    .cash_reserve
                    .checked_add(protected_base)
                    .ok_or(ErrorCode::ReserveOverflow)?;
                let new_quote_live = self
                    .quote_side
                    .reserves
                    .live_reserve
                    .checked_add(u128::from(protected_quote))
                    .ok_or(ErrorCode::ReserveOverflow)?;
                let new_quote_cash = self
                    .quote_side
                    .reserves
                    .cash_reserve
                    .checked_add(protected_quote)
                    .ok_or(ErrorCode::ReserveOverflow)?;
                self.base_side.reserves.live_reserve = new_base_live;
                self.base_side.reserves.cash_reserve = new_base_cash;
                self.quote_side.reserves.live_reserve = new_quote_live;
                self.quote_side.reserves.cash_reserve = new_quote_cash;
                self.amm.bucket_price_anchor |= protected_base > 0 || protected_quote > 0;
                self.base_side.reserves.protected_recenter_reserve = 0;
                self.quote_side.reserves.protected_recenter_reserve = 0;
            }
            self.amm.deferred_controller_target.clear();
            self.amm.commit_concentrated_recenter(
                &self.config.amm,
                candidate_center,
                candidate_cache,
                candidate_curve_depth_per_share,
                if protected_funds_move { 0 } else { covered },
                current_slot,
            )?;
            self.checkpoint_oracle_risk_depth(false)?;
            self.defer_amm_retention_target()?;
            return Ok(true);
        }

        // A displaced native market can wait indefinitely for the entire
        // adaptive step. After a funded bucket still falls short on retry,
        // schedule half the distance (no smaller than the configured step).
        // Value retention at that exact fit. Only a later slot may deploy it,
        // after rechecking spot, EMA, the inventory split and srLP depth.
        let mut next_impairment = impairment;
        if let Some((point, _)) = bucket_cache {
            if pending.is_active() && self.oracle.policy.lambda_bps == 0 {
                let center = self.amm.center_price_e18;
                let delta = center.abs_diff(candidate_center);
                let minimum = mul_div_ceil_u128(center, self.config.amm.adjustment_step_nad.into(), NAD.into())?;
                let step = minimum.max(delta / 2);
                if step < delta {
                    let retry = if candidate_center > center {
                        center + step
                    } else {
                        center - step
                    };
                    if let Ok(smaller_depth) = self.fit_curve(point, retry).and_then(depth) {
                        if smaller_depth > candidate_curve_depth_per_share {
                            candidate_center = retry;
                            next_impairment = self.amm.curve_depth_per_share_nad.saturating_sub(smaller_depth);
                        }
                    }
                }
            }
        }
        let target = self
            .amm
            .refresh_retention_target(self.amm.curve_depth_per_share_nad, next_impairment)?;
        self.amm.deferred_controller_target = DeferredControllerTarget {
            kind: DeferredControllerTarget::RECENTER,
            center_price_e18: candidate_center,
            required_nad: target.required_nad,
            evaluated_base_reserve_nad: ordinary.base_reserve,
            evaluated_quote_reserve_nad: ordinary.quote_reserve,
            created_slot: current_slot,
            saturated: target.saturated,
        };
        self.amm.last_adjustment_slot = current_slot;
        Ok(false)
    }

    /// The center follows the price EMA only as far as executable spot: the
    /// target is the EMA clamped to the interval between the center and spot.
    /// A center moved past spot, or away from it, raises curve depth per
    /// share, so the funding check would admit it at no cost while it
    /// reprices unchanged inventory for arbitrage. Clamping only shortens a
    /// move, so spot is not priced while the EMA is within one step.
    fn concentrated_recenter_target_e18(&self, ordinary: ConcentratedCurvePoint) -> Result<u128> {
        let center = self.amm.center_price_e18;
        let ema = self.amm.price_ema_e18;
        if mul_div_u128(center.abs_diff(ema), NAD as u128, center)? <= self.config.amm.adjustment_step_nad as u128 {
            return Ok(ema);
        }
        // Same mark as `current_concentrated_spot_price_e18`, at the point the
        // caller already reconstructed.
        let spot = match self.bounded_curve()? {
            Some(curve) => curve.spot_price_e18(ordinary)?,
            None => self
                .current_concentrated_curve_geometry()?
                .ok_or(ErrorCode::BrokenInvariant)?
                .spot_price_e18_prevalidated(ordinary)?,
        };
        Ok(ema.clamp(center.min(spot), center.max(spot)))
    }

    /// Reconstruct an operator-selected shape at unchanged inventory. The
    /// caller checks common-price LP backing. An announced shape ramp may
    /// reprice unchanged inventory; the center controller remains independent.
    /// Depth is a shape-dependent coordinate: rebase its protection floor at
    /// the same ratio, rounding toward less spendable profit.
    pub(crate) fn apply_concentrated_curve_parameter_update(&mut self, current_slot: u64) -> Result<()> {
        let prior_cache = self.amm.concentrated_curve_cache;
        let prior_depth_nad = prior_cache
            .tail_liquidity
            .checked_add(prior_cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        let prior_recognized_depth = if prior_depth_nad == 0 {
            0
        } else {
            self.recognized_oracle_depth(prior_depth_nad)?
        };
        let cache = self.fit_curve(self.ordinary_curve_point_nad()?, self.amm.center_price_e18)?;
        self.amm.concentrated_curve_cache = cache;
        let spot = self
            .current_concentrated_spot_prices_e18()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let curve_depth_nad = cache
            .tail_liquidity
            .checked_add(cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        let curve_depth_per_share_nad = self.curve_depth_per_share_nad(curve_depth_nad)?;
        let prior_depth = self.amm.curve_depth_per_share_nad;
        require!(prior_depth > 0, ErrorCode::BrokenInvariant);
        let (floor, remainder) = mul_div_rem_u128(
            self.amm.protected_floor_per_share_nad,
            curve_depth_per_share_nad,
            prior_depth,
        )?;
        let floor = floor
            .checked_add(u128::from(remainder != 0))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.amm.concentrated_curve_cache = cache;
        // The oracle's recognized tail moves with the shape too, or a shallower
        // shape (a larger tail) would read as unrecognized depth until shares
        // arrive. Its loss record is held in the same tail units, so it moves
        // with it, or a refill could lift the ceiling past its level before the
        // losses. Rounding down keeps both conservative.
        if self.oracle.policy.lambda_bps > 0
            && self.oracle.recognized_ordinary_supply > 0
            && prior_cache.tail_liquidity > 0
        {
            for value in [
                &mut self.oracle.recognized_tail_liquidity,
                &mut self.oracle_ceiling_loss,
            ] {
                *value = mul_div_u128(*value, cache.tail_liquidity, prior_cache.tail_liquidity)?;
            }
        }
        self.checkpoint_oracle_risk_depth(false)?;
        // The shape changed at unchanged reserves, so no money arrived. Rescale
        // the recorded risk depths by the same ratio, rounding down, so the
        // lagging depth EMA and admission depth do not read the new shape's
        // extra depth as unadmitted liquidity. A shallower
        // shape lowers them at once. Zero (unset) values stay zero.
        if prior_recognized_depth > 0 {
            let recognized_depth = self.recognized_oracle_depth(curve_depth_nad)?;
            for depth in [
                &mut self.risk.observed_curve_depth_nad,
                &mut self.risk.curve_depth_ema_nad,
                &mut self.risk.admission_curve_depth_nad,
            ] {
                *depth = mul_div_u128(*depth, recognized_depth, prior_recognized_depth)?;
            }
        }
        self.amm.curve_depth_per_share_nad = curve_depth_per_share_nad;
        self.amm.protected_floor_per_share_nad = floor;
        self.amm.mark_retention_target_stale();
        self.amm.deferred_controller_target.clear();
        self.defer_amm_retention_target()?;
        self.advance_curve_revision()?;
        self.observe_risk_from_concentrated_curve(spot, curve_depth_nad, current_slot)?;
        self.risk_revision = self.curve_revision;
        Ok(())
    }

    /// Finalizes a trade whose complete post-trade executable inventory was
    /// already checkpointed by the immediately preceding reserve mutation.
    ///
    /// Observations use the final executable price after hLP settlement,
    /// shared with risk and the next quote. The caller reuses
    /// its prepared price unless a subsequent loss changed the reserve point.
    pub(crate) fn finalize_amm_trade_after_inventory_checkpoint(
        &mut self,
        trade_start_price_e18: u128,
        final_price_e18: u128,
        current_slot: u64,
    ) -> Result<()> {
        if !self.amm.initialized {
            return Ok(());
        }
        self.amm
            .checkpoint_trade(&self.config.amm, trade_start_price_e18, final_price_e18, current_slot)?;
        self.defer_amm_retention_target()?;
        self.advance_curve_revision()
    }
}

fn mul_bps_ceil(value: u128, bps: u16) -> Result<u128> {
    ceil_div(
        value.checked_mul(bps as u128).ok_or(ErrorCode::MarketMathOverflow)?,
        BPS_DENOMINATOR as u128,
    )
    .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

#[cfg(test)]
mod amm_engine_tests {
    include!("../../tests/transitions/amm.rs");
}

/// Executable AMM inventory. Unlike `live_reserve`, these coordinates exclude
/// accrued-but-unpaid lending interest because interest is claimable yield,
/// not swap principal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CurveReservesNad {
    pub base: u128,
    pub quote: u128,
}

// Curve extraction must not value hLP receivables at the marginal price:
// that price is itself derived from these coordinates. Full book valuation
// is added only when constructing an integrated settlement state.
pub(crate) type IntegratedCurveMark = Option<(ConcentratedCurveGeometry, u128)>;

pub(crate) struct HlpCurveBasis {
    // Pricing decomposes recorded reserve backing, not indexed liabilities.
    // Unpaid funding is valued separately when constructing the full-NAV
    // settlement state; it never changes this point merely as time passes.
    pub(crate) ordinary: ConcentratedCurvePoint,
    base_hlp_base_claim: u128,
    quote_hlp_quote_claim: u128,
    base_opposite_net: i128,
    quote_opposite_net: i128,
    base_hlp_equity: i128,
    quote_hlp_equity: i128,
    base_hlp_quote_backing: u128,
    quote_hlp_base_backing: u128,
}

impl HlpCurveBasis {
    pub(crate) fn from_inventory(
        reserves: CurveReservesNad,
        supply: u64,
        base_srlp_shares: u64,
        quote_srlp_shares: u64,
        base_hlp_quote_backing: u128,
        quote_hlp_base_backing: u128,
    ) -> Result<Self> {
        require!(supply > 0, ErrorCode::SupplyUnderflow);
        if base_srlp_shares == 0 && quote_srlp_shares == 0 && base_hlp_quote_backing == 0 && quote_hlp_base_backing == 0
        {
            // With no hLP claims or debt, all executable inventory is ordinary.
            // Retain the signed-domain and nonzero checks of the general path.
            i128::try_from(reserves.base).map_err(|_| ErrorCode::MarketMathOverflow)?;
            i128::try_from(reserves.quote).map_err(|_| ErrorCode::MarketMathOverflow)?;
            require!(
                reserves.base > 0 && reserves.quote > 0,
                ErrorCode::InsufficientLiquidity
            );
            return Ok(Self {
                ordinary: ConcentratedCurvePoint {
                    base_reserve: reserves.base,
                    quote_reserve: reserves.quote,
                },
                base_hlp_base_claim: 0,
                quote_hlp_quote_claim: 0,
                base_opposite_net: 0,
                quote_opposite_net: 0,
                base_hlp_equity: 0,
                quote_hlp_equity: 0,
                base_hlp_quote_backing: 0,
                quote_hlp_base_backing: 0,
            });
        }
        let base_hlp_base_claim = mul_div_u128(reserves.base, base_srlp_shares as u128, supply as u128)?;
        let base_hlp_quote_claim = mul_div_u128(reserves.quote, base_srlp_shares as u128, supply as u128)?;
        let quote_hlp_base_claim = mul_div_u128(reserves.base, quote_srlp_shares as u128, supply as u128)?;
        let quote_hlp_quote_claim = mul_div_u128(reserves.quote, quote_srlp_shares as u128, supply as u128)?;
        // Reconstruct the funded ownership allocation from current claims and
        // the recorded synthetic reserve legs. Indexed funding interest is
        // a separate liability, not inventory added to either curve axis.
        let base_opposite_net = if base_hlp_quote_claim >= base_hlp_quote_backing {
            i128::try_from(base_hlp_quote_claim - base_hlp_quote_backing).map_err(|_| ErrorCode::MarketMathOverflow)?
        } else {
            -i128::try_from(base_hlp_quote_backing - base_hlp_quote_claim).map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        let quote_opposite_net = if quote_hlp_base_claim >= quote_hlp_base_backing {
            i128::try_from(quote_hlp_base_claim - quote_hlp_base_backing).map_err(|_| ErrorCode::MarketMathOverflow)?
        } else {
            -i128::try_from(quote_hlp_base_backing - quote_hlp_base_claim).map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        let base_opposite_value = if base_opposite_net >= 0 {
            i128::try_from(mul_div_u128(base_opposite_net as u128, reserves.base, reserves.quote)?)
                .map_err(|_| ErrorCode::MarketMathOverflow)?
        } else {
            -i128::try_from(mul_div_u128(
                base_opposite_net.unsigned_abs(),
                reserves.base,
                reserves.quote,
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        let quote_opposite_value = if quote_opposite_net >= 0 {
            i128::try_from(mul_div_u128(quote_opposite_net as u128, reserves.quote, reserves.base)?)
                .map_err(|_| ErrorCode::MarketMathOverflow)?
        } else {
            -i128::try_from(mul_div_u128(
                quote_opposite_net.unsigned_abs(),
                reserves.quote,
                reserves.base,
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        let base_hlp_equity = i128::try_from(base_hlp_base_claim)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
            .checked_add(base_opposite_value)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let quote_hlp_equity = i128::try_from(quote_hlp_quote_claim)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
            .checked_add(quote_opposite_value)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let as_signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
        let ordinary_base = as_signed(reserves.base)?
            .checked_sub(base_hlp_equity)
            .and_then(|value| value.checked_sub(as_signed(quote_hlp_base_backing).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let ordinary_quote = as_signed(reserves.quote)?
            .checked_sub(quote_hlp_equity)
            .and_then(|value| value.checked_sub(as_signed(base_hlp_quote_backing).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require!(
            ordinary_base > 0 && ordinary_quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        Ok(HlpCurveBasis {
            ordinary: ConcentratedCurvePoint {
                base_reserve: ordinary_base as u128,
                quote_reserve: ordinary_quote as u128,
            },
            base_hlp_base_claim,
            quote_hlp_quote_claim,
            base_opposite_net,
            quote_opposite_net,
            base_hlp_equity,
            quote_hlp_equity,
            base_hlp_quote_backing,
            quote_hlp_base_backing,
        })
    }
}

impl Market {
    pub(crate) fn frozen_curve_offsets(&self) -> Result<(i128, i128)> {
        Ok((
            self.amm
                .frozen_base_vault_base_offset_nad
                .checked_add(self.amm.frozen_quote_vault_base_offset_nad)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            self.amm
                .frozen_base_vault_quote_offset_nad
                .checked_add(self.amm.frozen_quote_vault_quote_offset_nad)
                .ok_or(ErrorCode::MarketMathOverflow)?,
        ))
    }

    /// Unfreezing releases the interest the vault held for its creditors to
    /// its holders; a terminal close spends that interest first.
    pub(crate) fn clear_frozen_hlp(&mut self, target: MarketAsset) -> Result<()> {
        match target {
            MarketAsset::Base => {
                self.amm.frozen_hlp_mask &= !1;
                self.amm.frozen_base_vault_base_offset_nad = 0;
                self.amm.frozen_base_vault_quote_offset_nad = 0;
                self.base_hlp_vault.release_held_interest()
            }
            MarketAsset::Quote => {
                self.amm.frozen_hlp_mask &= !2;
                self.amm.frozen_quote_vault_base_offset_nad = 0;
                self.amm.frozen_quote_vault_quote_offset_nad = 0;
                self.quote_hlp_vault.release_held_interest()
            }
        }
    }

    /// A frozen vault is priced as a carve-out fixed at freeze, while its
    /// pro-rata srLP claim keeps following reserves. The gap
    /// `claim - carve-out` is a translation of the priced point that belongs
    /// to ordinary srLP, like the funding pricing offsets. A pro-rata srLP
    /// add or remove leaves the vault's claim unchanged and scales ordinary
    /// inventory by `after / before` ordinary units, so the gap is scaled by
    /// the same ratio; the priced point then scales as a whole and spot is
    /// unchanged. Called after the reserve and supply mutation.
    pub(crate) fn scale_frozen_hlp_carve_out(&mut self, supply_before: u64) -> Result<()> {
        if self.amm.frozen_hlp_mask == 0 {
            return Ok(());
        }
        let hlp = self
            .base_hlp_vault
            .srlp_shares
            .checked_add(self.quote_hlp_vault.srlp_shares)
            .ok_or(ErrorCode::SupplyOverflow)?;
        let supply = self.base_side.shares.srlp_supply;
        let before = supply_before.checked_sub(hlp).ok_or(ErrorCode::SupplyUnderflow)?;
        let after = supply.checked_sub(hlp).ok_or(ErrorCode::SupplyUnderflow)?;
        require!(before > 0 && supply > 0, ErrorCode::SupplyUnderflow);
        if after == before {
            return Ok(());
        }
        let signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
        // offset += gap * (after - before) / before, rounding the magnitude down.
        let shift = |offset: i128, claim: u128, live: u128| -> Result<i128> {
            let gap = signed(claim)?
                .checked_add(offset)
                .and_then(|value| value.checked_sub(signed(live).ok()?))
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let delta = signed(mul_div_u128(
                gap.unsigned_abs(),
                u128::from(after.abs_diff(before)),
                u128::from(before),
            )?)?;
            let delta = if (gap < 0) == (after < before) { delta } else { -delta };
            offset
                .checked_add(delta)
                .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
        };
        let reserves = self.curve_reserves_nad()?;
        if self.hlp_frozen(MarketAsset::Base) {
            let shares = u128::from(self.base_hlp_vault.srlp_shares);
            let live = self.normalize_amount(
                u128::from(self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)),
                self.quote_side.asset_decimals,
            )?;
            self.amm.frozen_base_vault_base_offset_nad = shift(
                self.amm.frozen_base_vault_base_offset_nad,
                mul_div_u128(reserves.base, shares, u128::from(supply))?,
                0,
            )?;
            self.amm.frozen_base_vault_quote_offset_nad = shift(
                self.amm.frozen_base_vault_quote_offset_nad,
                mul_div_u128(reserves.quote, shares, u128::from(supply))?,
                live,
            )?;
        }
        if self.hlp_frozen(MarketAsset::Quote) {
            let shares = u128::from(self.quote_hlp_vault.srlp_shares);
            let live = self.normalize_amount(
                u128::from(self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)),
                self.base_side.asset_decimals,
            )?;
            self.amm.frozen_quote_vault_base_offset_nad = shift(
                self.amm.frozen_quote_vault_base_offset_nad,
                mul_div_u128(reserves.base, shares, u128::from(supply))?,
                live,
            )?;
            self.amm.frozen_quote_vault_quote_offset_nad = shift(
                self.amm.frozen_quote_vault_quote_offset_nad,
                mul_div_u128(reserves.quote, shares, u128::from(supply))?,
                0,
            )?;
        }
        Ok(())
    }

    pub(crate) fn hlp_frozen(&self, target: MarketAsset) -> bool {
        self.amm.frozen_hlp_mask & if target == MarketAsset::Base { 1 } else { 2 } != 0
    }

    pub(crate) fn freeze_hlp_vault_from_basis(&mut self, target: MarketAsset, basis: &HlpCurveBasis) -> Result<()> {
        if self.hlp_frozen(target) {
            return Ok(());
        }
        match target {
            MarketAsset::Base => {
                let base_live = self.normalize_amount(
                    u128::from(self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)),
                    self.quote_side.asset_decimals,
                )?;
                self.amm.frozen_base_vault_base_offset_nad = self
                    .amm
                    .frozen_base_vault_base_offset_nad
                    .checked_sub(basis.base_hlp_equity)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.amm.frozen_base_vault_quote_offset_nad = self
                    .amm
                    .frozen_base_vault_quote_offset_nad
                    .checked_sub(
                        i128::try_from(basis.base_hlp_quote_backing)
                            .map_err(|_| ErrorCode::MarketMathOverflow)?
                            .checked_sub(i128::try_from(base_live).map_err(|_| ErrorCode::MarketMathOverflow)?)
                            .ok_or(ErrorCode::MarketMathOverflow)?,
                    )
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.amm.frozen_hlp_mask |= 1;
            }
            MarketAsset::Quote => {
                let quote_live = self.normalize_amount(
                    u128::from(self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)),
                    self.base_side.asset_decimals,
                )?;
                self.amm.frozen_quote_vault_quote_offset_nad = self
                    .amm
                    .frozen_quote_vault_quote_offset_nad
                    .checked_sub(basis.quote_hlp_equity)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.amm.frozen_quote_vault_base_offset_nad = self
                    .amm
                    .frozen_quote_vault_base_offset_nad
                    .checked_sub(
                        i128::try_from(basis.quote_hlp_base_backing)
                            .map_err(|_| ErrorCode::MarketMathOverflow)?
                            .checked_sub(i128::try_from(quote_live).map_err(|_| ErrorCode::MarketMathOverflow)?)
                            .ok_or(ErrorCode::MarketMathOverflow)?,
                    )
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.amm.frozen_hlp_mask |= 2;
            }
        }
        Ok(())
    }

    pub(crate) fn frozen_adjusted_ordinary(&self, basis: &HlpCurveBasis) -> Result<ConcentratedCurvePoint> {
        self.frozen_adjusted_inventory(basis)?.shifted(
            self.amm.hlp_funding_base_pricing_offset_nad,
            self.amm.hlp_funding_quote_pricing_offset_nad,
        )
    }

    /// Ordinary inventory before the funding pricing offsets. The offsets are
    /// never positive, so the priced point never exceeds this inventory.
    pub(crate) fn frozen_adjusted_inventory(&self, basis: &HlpCurveBasis) -> Result<ConcentratedCurvePoint> {
        if self.amm.frozen_hlp_mask == 0 {
            return Ok(basis.ordinary);
        }
        let signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
        let (frozen_base_offset, frozen_quote_offset) = self.frozen_curve_offsets()?;
        let base_live = self.normalize_amount(
            u128::from(self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)),
            self.quote_side.asset_decimals,
        )?;
        let quote_live = self.normalize_amount(
            u128::from(self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)),
            self.base_side.asset_decimals,
        )?;
        let base_adjustment = frozen_base_offset
            .checked_add(if self.hlp_frozen(MarketAsset::Base) {
                basis.base_hlp_equity
            } else {
                0
            })
            .and_then(|value| {
                value.checked_add(if self.hlp_frozen(MarketAsset::Quote) {
                    signed(basis.quote_hlp_base_backing)
                        .ok()?
                        .checked_sub(signed(quote_live).ok()?)?
                } else {
                    0
                })
            })
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let quote_adjustment = frozen_quote_offset
            .checked_add(if self.hlp_frozen(MarketAsset::Quote) {
                basis.quote_hlp_equity
            } else {
                0
            })
            .and_then(|value| {
                value.checked_add(if self.hlp_frozen(MarketAsset::Base) {
                    signed(basis.base_hlp_quote_backing)
                        .ok()?
                        .checked_sub(signed(base_live).ok()?)?
                } else {
                    0
                })
            })
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let base = signed(basis.ordinary.base_reserve)?
            .checked_add(base_adjustment)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let quote = signed(basis.ordinary.quote_reserve)?
            .checked_add(quote_adjustment)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require!(base > 0 && quote > 0, ErrorCode::InsufficientLiquidity);
        Ok(ConcentratedCurvePoint {
            base_reserve: base as u128,
            quote_reserve: quote as u128,
        })
    }

    /// Freeze a negative-value vault's hedge without changing the current
    /// executable price. The other vault remains in the integrated solver.
    pub(crate) fn freeze_negative_hlp_vaults(&mut self) -> Result<()> {
        if !self.has_active_hlp() || self.amm.frozen_hlp_mask == 3 {
            return Ok(());
        }
        let prices = super::liquidity::current_hlp_curve_prices(self)?;
        let (base_nav, quote_nav) = super::liquidity::current_hlp_signed_navs_with_prices(self, prices)?;
        if (base_nav >= 0 || self.hlp_frozen(MarketAsset::Base))
            && (quote_nav >= 0 || self.hlp_frozen(MarketAsset::Quote))
        {
            return Ok(());
        }
        let basis = self.hlp_curve_basis_from_reserves_nad(self.curve_reserves_nad()?)?;
        if base_nav < 0 && !self.hlp_frozen(MarketAsset::Base) {
            self.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis)?;
        }
        if quote_nav < 0 && !self.hlp_frozen(MarketAsset::Quote) {
            self.freeze_hlp_vault_from_basis(MarketAsset::Quote, &basis)?;
        }
        Ok(())
    }

    /// Aggregate public fixed and isolated interest outstanding. hLP funding
    /// interest is a separate source (`funding_unpaid_interest`). Debt-share
    /// rounding can momentarily put tracked principal above computed debt, so
    /// principal is clamped first.
    pub(crate) fn public_unpaid_interest(&self, asset: MarketAsset) -> Result<u128> {
        // Both canonical debt conversions are exactly zero with no public
        // shares; avoid their repeated dispatch on debt-free swap paths.
        let no_public_debt = match asset {
            MarketAsset::Base => self.debt.fixed_base_shares == 0 && self.debt.isolated_base_shares == 0,
            MarketAsset::Quote => self.debt.fixed_quote_shares == 0 && self.debt.isolated_quote_shares == 0,
        };
        if no_public_debt {
            return Ok(0);
        }
        let (fixed_debt, fixed_principal, isolated_debt, isolated_principal) = match asset {
            MarketAsset::Base => (
                self.debt.fixed_base_debt()?,
                u128::from(self.debt.fixed_base_principal),
                self.debt.isolated_debt(MarketAsset::Base)?,
                u128::from(self.debt.isolated_base_principal),
            ),
            MarketAsset::Quote => (
                self.debt.fixed_quote_debt()?,
                u128::from(self.debt.fixed_quote_principal),
                self.debt.isolated_debt(MarketAsset::Quote)?,
                u128::from(self.debt.isolated_quote_principal),
            ),
        };
        fixed_debt
            .checked_sub(fixed_principal.min(fixed_debt))
            .and_then(|fixed_interest| {
                isolated_debt
                    .checked_sub(isolated_principal.min(isolated_debt))
                    .and_then(|isolated_interest| fixed_interest.checked_add(isolated_interest))
            })
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    /// LP principal backing: `live_reserve + funding_recognized − credited −
    /// protocol_unpaid`. Interest credited at accrual offsets the receivable
    /// it creates, so accrual never moves this reserve or the price.
    pub(crate) fn curve_reserve(&self, asset: MarketAsset) -> Result<u64> {
        self.side(asset).curve_reserve()
    }

    pub(crate) fn curve_reserves_nad(&self) -> Result<CurveReservesNad> {
        Ok(CurveReservesNad {
            base: self.normalize_amount(
                self.curve_reserve(MarketAsset::Base)? as u128,
                self.base_side.asset_decimals,
            )?,
            quote: self.normalize_amount(
                self.curve_reserve(MarketAsset::Quote)? as u128,
                self.quote_side.asset_decimals,
            )?,
        })
    }

    pub(crate) fn integrated_curve_state_nad(&self) -> Result<IntegratedCurveState> {
        self.integrated_curve_state_with_mark_nad().map(|(state, _)| state)
    }

    #[inline(never)]
    pub(crate) fn integrated_curve_state_with_mark_nad(&self) -> Result<(IntegratedCurveState, IntegratedCurveMark)> {
        let reserves = self.curve_reserves_nad()?;
        if !self.has_active_hlp()
            && self.base_hlp_vault.srlp_shares == 0
            && self.quote_hlp_vault.srlp_shares == 0
            && self.base_hlp_vault.debt_shares == 0
            && self.quote_hlp_vault.debt_shares == 0
            && self.amm.frozen_hlp_mask == 0
        {
            return self.integrated_curve_state_without_hlp(reserves);
        }
        self.integrated_hlp_curve_state_with_mark_nad(reserves)
    }

    #[inline(never)]
    fn integrated_curve_state_without_hlp(
        &self,
        reserves: CurveReservesNad,
    ) -> Result<(IntegratedCurveState, IntegratedCurveMark)> {
        require_eq!(
            self.base_side.shares.srlp_supply,
            self.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );
        require!(self.base_side.shares.srlp_supply > 0, ErrorCode::SupplyUnderflow);
        require!(
            reserves.base > 0 && reserves.quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        let ordinary = ConcentratedCurvePoint {
            base_reserve: reserves.base,
            quote_reserve: reserves.quote,
        }
        .shifted(
            self.amm.hlp_funding_base_pricing_offset_nad,
            self.amm.hlp_funding_quote_pricing_offset_nad,
        )?;
        let state = IntegratedCurveState {
            ordinary_base: ordinary.base_reserve,
            ordinary_quote: ordinary.quote_reserve,
            ordinary_base_book_offset: self
                .amm
                .hlp_funding_base_pricing_offset_nad
                .checked_neg()
                .ok_or(ErrorCode::MarketMathOverflow)?,
            ordinary_quote_book_offset: self
                .amm
                .hlp_funding_quote_pricing_offset_nad
                .checked_neg()
                .ok_or(ErrorCode::MarketMathOverflow)?,
            base_pricing_offset_nad: self.amm.hlp_funding_base_pricing_offset_nad,
            quote_pricing_offset_nad: self.amm.hlp_funding_quote_pricing_offset_nad,
            base_atom_nad: self.normalize_amount(1, self.base_side.asset_decimals)?,
            quote_atom_nad: self.normalize_amount(1, self.quote_side.asset_decimals)?,
            ..IntegratedCurveState::default()
        };
        Ok((state, None))
    }

    #[inline(never)]
    fn integrated_hlp_curve_state_with_mark_nad(
        &self,
        reserves: CurveReservesNad,
    ) -> Result<(IntegratedCurveState, IntegratedCurveMark)> {
        let basis = self.hlp_curve_basis_from_reserves_nad(reserves)?;
        let ordinary = self.frozen_adjusted_ordinary(&basis)?;
        let HlpCurveBasis {
            base_hlp_base_claim,
            quote_hlp_quote_claim,
            base_opposite_net,
            quote_opposite_net,
            base_hlp_quote_backing,
            quote_hlp_base_backing,
            ..
        } = basis;
        let as_signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
        let base_hlp_quote_debt = self.normalize_amount(
            Debt::shares_to_debt(self.base_hlp_vault.debt_shares, self.debt.quote_borrow_index_nad)?,
            self.quote_side.asset_decimals,
        )?;
        let quote_hlp_base_debt = self.normalize_amount(
            Debt::shares_to_debt(self.quote_hlp_vault.debt_shares, self.debt.base_borrow_index_nad)?,
            self.base_side.asset_decimals,
        )?;
        let signed_value = |amount: i128, numerator: u128, denominator: u128| -> Result<i128> {
            let value = as_signed(mul_div_u128(amount.unsigned_abs(), numerator, denominator)?)?;
            Ok(if amount < 0 { -value } else { value })
        };
        let base_book_claim = base_hlp_base_claim;
        let base_opposite_book_net = base_opposite_net
            .checked_add(as_signed(base_hlp_quote_backing)?)
            .and_then(|value| value.checked_sub(as_signed(base_hlp_quote_debt).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let quote_book_claim = quote_hlp_quote_claim;
        let quote_opposite_book_net = quote_opposite_net
            .checked_add(as_signed(quote_hlp_base_backing)?)
            .and_then(|value| value.checked_sub(as_signed(quote_hlp_base_debt).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let needs_mark = base_opposite_book_net != 0 || quote_opposite_book_net != 0;
        let mark = if needs_mark {
            // Value an existing opposite-asset residual at the actual curve mark,
            // including concentration. The reserve ratio is not that price.
            let geometry = if self.amm.initialized {
                self.oracle.runtime.geometry(self.amm.concentrated_curve_cache)?
            } else {
                self.fit_curve_with(&mut None, ordinary, self.current_curve_center_price_e18()?)?
                    .1
            };
            Some((geometry, self.execution_spot_at(&geometry, ordinary)?))
        } else {
            None
        };
        // Without an opposite residual the mark is unused; one unit is a placeholder.
        let price = mark.map(|(_, price)| price).unwrap_or(PRICE_SCALE);
        observe_loss!(book(self, price));
        let full_base_equity = as_signed(base_book_claim)?
            .checked_add(signed_value(base_opposite_book_net, PRICE_SCALE, price)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let full_quote_equity = as_signed(quote_book_claim)?
            .checked_add(signed_value(quote_opposite_book_net, price, PRICE_SCALE)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require!(
            (full_base_equity >= 0 || self.hlp_frozen(MarketAsset::Base))
                && (full_quote_equity >= 0 || self.hlp_frozen(MarketAsset::Quote)),
            ErrorCode::HlpSettlementUnavailable
        );
        let active_base_equity = if self.hlp_frozen(MarketAsset::Base) {
            0
        } else {
            full_base_equity as u128
        };
        let active_quote_equity = if self.hlp_frozen(MarketAsset::Quote) {
            0
        } else {
            full_quote_equity as u128
        };
        let base_book_offset = {
            as_signed(reserves.base)?
                .checked_sub(as_signed(ordinary.base_reserve)?)
                .and_then(|value| value.checked_sub(as_signed(active_base_equity).ok()?))
                .and_then(|value| {
                    value.checked_sub(
                        as_signed(if self.hlp_frozen(MarketAsset::Quote) {
                            self.normalize_amount(
                                u128::from(self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)),
                                self.base_side.asset_decimals,
                            )
                            .ok()?
                        } else {
                            quote_hlp_base_debt
                        })
                        .ok()?,
                    )
                })
                .ok_or(ErrorCode::MarketMathOverflow)?
        };
        let quote_book_offset = {
            as_signed(reserves.quote)?
                .checked_sub(as_signed(ordinary.quote_reserve)?)
                .and_then(|value| value.checked_sub(as_signed(active_quote_equity).ok()?))
                .and_then(|value| {
                    value.checked_sub(
                        as_signed(if self.hlp_frozen(MarketAsset::Base) {
                            self.normalize_amount(
                                u128::from(self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)),
                                self.quote_side.asset_decimals,
                            )
                            .ok()?
                        } else {
                            base_hlp_quote_debt
                        })
                        .ok()?,
                    )
                })
                .ok_or(ErrorCode::MarketMathOverflow)?
        };
        let mut state = IntegratedCurveState {
            base_pricing_offset_nad: self.amm.hlp_funding_base_pricing_offset_nad,
            quote_pricing_offset_nad: self.amm.hlp_funding_quote_pricing_offset_nad,
            ordinary_base: ordinary.base_reserve,
            ordinary_quote: ordinary.quote_reserve,
            base_hlp_equity: active_base_equity,
            quote_hlp_equity: active_quote_equity,
            // Indexed interest remains on the frozen vault's debt account;
            // the integrated swap carries only its funded reserve leg.
            base_hlp_quote_debt: if self.hlp_frozen(MarketAsset::Base) {
                self.normalize_amount(
                    u128::from(self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)),
                    self.quote_side.asset_decimals,
                )?
            } else {
                base_hlp_quote_debt
            },
            quote_hlp_base_debt: if self.hlp_frozen(MarketAsset::Quote) {
                self.normalize_amount(
                    u128::from(self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)),
                    self.base_side.asset_decimals,
                )?
            } else {
                quote_hlp_base_debt
            },
            ordinary_base_book_offset: base_book_offset,
            ordinary_quote_book_offset: quote_book_offset,
            base_atom_nad: self.normalize_amount(1, self.base_side.asset_decimals)?,
            quote_atom_nad: self.normalize_amount(1, self.quote_side.asset_decimals)?,
            frozen_hlp_mask: self.amm.frozen_hlp_mask,
            frozen_base_curve_offset_nad: self.frozen_curve_offsets()?.0,
            frozen_quote_curve_offset_nad: self.frozen_curve_offsets()?.1,
        };
        state.book_ordinary()?;
        let has_funding = (!self.hlp_frozen(MarketAsset::Base)
            && base_hlp_quote_debt
                > self.normalize_amount(
                    u128::from(self.base_hlp_vault.debt_principal),
                    self.quote_side.asset_decimals,
                )?)
            || (!self.hlp_frozen(MarketAsset::Quote)
                && quote_hlp_base_debt
                    > self.normalize_amount(
                        u128::from(self.quote_hlp_vault.debt_principal),
                        self.base_side.asset_decimals,
                    )?);
        // An external write-off that did not rebuild the hLP vaults also
        // separates the book point from the published one until the next
        // rebuild; quote from the published point then too.
        let write_off_pending =
            self.base_hlp_vault.write_off_recovery_exempt > 0 || self.quote_hlp_vault.write_off_recovery_exempt > 0;
        if has_funding
            || write_off_pending
            || self.amm.bucket_price_anchor
            || state.base_pricing_offset_nad != 0
            || state.quote_pricing_offset_nad != 0
        {
            state.anchor_pricing_point()?;
        }
        Ok((state, mark))
    }

    pub(crate) fn hlp_curve_basis_from_reserves_nad(&self, reserves: CurveReservesNad) -> Result<HlpCurveBasis> {
        require_eq!(
            self.base_side.shares.srlp_supply,
            self.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );
        let base_hlp_quote_backing = self.normalize_amount(
            u128::from(self.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote)),
            self.quote_side.asset_decimals,
        )?;
        let quote_hlp_base_backing = self.normalize_amount(
            u128::from(self.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base)),
            self.base_side.asset_decimals,
        )?;

        HlpCurveBasis::from_inventory(
            reserves,
            self.base_side.shares.srlp_supply,
            self.base_hlp_vault.srlp_shares,
            self.quote_hlp_vault.srlp_shares,
            base_hlp_quote_backing,
            quote_hlp_base_backing,
        )
    }

    pub(crate) fn ordinary_curve_point_nad(&self) -> Result<ConcentratedCurvePoint> {
        self.frozen_adjusted_ordinary(&self.hlp_curve_basis_from_reserves_nad(self.curve_reserves_nad()?)?)
    }

    /// An unfrozen hLP vault owes funding beyond its principal, which a
    /// transition will pay and may translate the pricing point for.
    pub(crate) fn hlp_funding_accrued(&self) -> Result<bool> {
        for (target, vault, index) in [
            (
                MarketAsset::Base,
                &self.base_hlp_vault,
                self.debt.quote_borrow_index_nad,
            ),
            (
                MarketAsset::Quote,
                &self.quote_hlp_vault,
                self.debt.base_borrow_index_nad,
            ),
        ] {
            if !self.hlp_frozen(target)
                && Debt::shares_to_debt(vault.debt_shares, index)? > u128::from(vault.debt_principal)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// A wiped market has no inventory point; its socialized-loss and
    /// terminal checkpoints never read the returned empty point.
    pub(crate) fn ordinary_inventory_point_nad(&self) -> Result<ConcentratedCurvePoint> {
        if self.curve_wiped() {
            return Ok(ConcentratedCurvePoint::default());
        }
        self.frozen_adjusted_inventory(&self.hlp_curve_basis_from_reserves_nad(self.curve_reserves_nad()?)?)
    }

    /// Keep the executable spot price at `point` after paid funding left the
    /// pool, without pricing reserve the pool no longer holds: the point is
    /// scaled down its price ray to fit the inventory. The unpriced remainder
    /// stays LP inventory (it is paid out on withdrawal) but provides no depth.
    pub(crate) fn preserve_hlp_pricing_point(&mut self, point: ConcentratedCurvePoint) -> Result<()> {
        let inventory = self.ordinary_inventory_point_nad()?;
        let point = point.within_inventory(inventory)?;
        let (base, quote) = pricing_offsets_within(point, inventory)?;
        self.amm.hlp_funding_base_pricing_offset_nad = base;
        self.amm.hlp_funding_quote_pricing_offset_nad = quote;
        Ok(())
    }

    /// A loss that leaves less inventory on an axis than its unpriced
    /// remainder would make that priced coordinate zero or negative, and the
    /// curve could not be rebuilt. Only then is the remainder cut to half the
    /// remaining inventory. Any other remainder, however large, is left as it
    /// is: changing it would move spot by more than the loss.
    pub(crate) fn bound_unpriced_funding_inventory(&mut self) -> Result<()> {
        if self.amm.hlp_funding_base_pricing_offset_nad == 0 && self.amm.hlp_funding_quote_pricing_offset_nad == 0 {
            return Ok(());
        }
        let inventory = self.ordinary_inventory_point_nad()?;
        let bound = |offset: i128, reserve: u128| -> Result<i128> {
            let reserve_signed = i128::try_from(reserve).map_err(|_| ErrorCode::MarketMathOverflow)?;
            if reserve_signed.checked_add(offset).is_some_and(|priced| priced > 0) {
                return Ok(offset);
            }
            let floor = i128::try_from(reserve / 2).map_err(|_| ErrorCode::MarketMathOverflow)?;
            Ok(-floor)
        };
        self.amm.hlp_funding_base_pricing_offset_nad =
            bound(self.amm.hlp_funding_base_pricing_offset_nad, inventory.base_reserve)?;
        self.amm.hlp_funding_quote_pricing_offset_nad =
            bound(self.amm.hlp_funding_quote_pricing_offset_nad, inventory.quote_reserve)?;
        Ok(())
    }

    /// The priced point a write-off, close or rescue keeps: the ordinary
    /// priced point before it (none on a wiped market).
    pub(crate) fn pricing_point_before_loss(&self) -> Result<PricingPoint> {
        if self.curve_wiped() {
            return Ok(PricingPoint(ConcentratedCurvePoint::default()));
        }
        self.ordinary_curve_point_nad().map(PricingPoint)
    }

    /// No write-off, close or rescue moves the executable price or adds
    /// depth: after its reserve and loss accounting the priced point is
    /// `before`, scaled down its price ray only as far as the inventory left
    /// requires. Recovered collateral, written-off debt, paid funding and
    /// principal losses change what LPs own, not the price; inventory the
    /// point no longer covers stays an unpriced remainder. A loss that moved
    /// the price could be traded around in the same transaction (Omnipair v1).
    pub(crate) fn keep_pricing_point_after_loss(&mut self, before: PricingPoint) -> Result<()> {
        if self.curve_wiped() {
            return Ok(());
        }
        observe_loss!(inventory(self));
        self.preserve_hlp_pricing_point(before.0)
    }

    pub(crate) fn current_concentrated_curve_geometry(&self) -> Result<Option<ConcentratedCurveGeometry>> {
        let parameters = self.curve_parameters()?;
        if !self.amm.initialized {
            let ordinary = self.ordinary_curve_point_nad()?;
            let (_, geometry) = self.fit_curve_with(&mut None, ordinary, self.current_curve_center_price_e18()?)?;
            return Ok(Some(geometry));
        }
        require!(
            self.amm.concentrated_curve_cache.parameters() == parameters,
            ErrorCode::BrokenInvariant
        );
        Ok(Some(self.oracle.runtime.geometry(self.amm.concentrated_curve_cache)?))
    }

    pub(crate) fn current_concentrated_spot_price_e18(&self) -> Result<Option<u128>> {
        // The bounded family derives its mark from the inventory ratio and
        // fixed shape. Building the native reserve cache cannot affect it.
        if let Some(curve) = self.bounded_curve()? {
            return curve.spot_price_e18(self.ordinary_curve_point_nad()?).map(Some);
        }
        let parameters = self.curve_parameters()?;
        if self.amm.initialized && parameters.is_cpmm() {
            let cache = &self.amm.concentrated_curve_cache;
            require!(
                cache.parameters() == parameters && cache.math_revision == curve::CONCENTRATED_CURVE_MATH_REVISION,
                ErrorCode::BrokenInvariant
            );
            require!(cache.tail_liquidity > 0, ErrorCode::InsufficientLiquidity);
            let ordinary = self.ordinary_curve_point_nad()?;
            return Price::from_reserves(ordinary.quote_reserve, ordinary.base_reserve, Rounding::Down).map(Some);
        }
        let Some(geometry) = self.current_concentrated_curve_geometry()? else {
            return Ok(None);
        };
        let ordinary = self.ordinary_curve_point_nad()?;
        geometry.spot_price_e18_prevalidated(ordinary).map(Some)
    }

    /// `current_concentrated_spot_price_e18` with the quote price from the
    /// same reserves, for the risk observation and the side snapshots.
    pub(crate) fn current_concentrated_spot_prices_e18(&self) -> Result<Option<SpotPrices>> {
        if let Some(curve) = self.bounded_curve()? {
            return SpotPrices::from_base_mark(curve.spot_price_e18(self.ordinary_curve_point_nad()?)?).map(Some);
        }
        let parameters = self.curve_parameters()?;
        if self.amm.initialized && parameters.is_cpmm() {
            let cache = &self.amm.concentrated_curve_cache;
            require!(
                cache.parameters() == parameters && cache.math_revision == curve::CONCENTRATED_CURVE_MATH_REVISION,
                ErrorCode::BrokenInvariant
            );
            require!(cache.tail_liquidity > 0, ErrorCode::InsufficientLiquidity);
            let ordinary = self.ordinary_curve_point_nad()?;
            return SpotPrices::from_reserves(ordinary.base_reserve, ordinary.quote_reserve).map(Some);
        }
        let Some(geometry) = self.current_concentrated_curve_geometry()? else {
            return Ok(None);
        };
        let ordinary = self.ordinary_curve_point_nad()?;
        geometry.spot_prices_e18_prevalidated(ordinary).map(Some)
    }

    pub(crate) fn evaluate_concentrated_swap(
        &self,
        asset_in: MarketAsset,
        reserve_credit: u64,
        preliminary: PreliminarySwapInputs,
        state: IntegratedCurveState,
        protocol_fee_bps: u16,
        materialize_transition: bool,
    ) -> Result<(u64, Option<ConcentratedIntegratedAmmQuote>)> {
        self.evaluate_concentrated_swap_with_mark(
            asset_in,
            reserve_credit,
            preliminary,
            &state,
            protocol_fee_bps,
            materialize_transition,
            None,
        )
        .map(|(amount, quote)| (amount, quote.map(|quote| *quote)))
    }

    #[inline(never)]
    pub(crate) fn prepare_current_hlp_quote(
        &self,
        asset_in: MarketAsset,
        reserve_credit: u64,
        preliminary: PreliminarySwapInputs,
        protocol_fee_bps: u16,
    ) -> Result<(IntegratedCurveState, Box<ConcentratedIntegratedAmmQuote>)> {
        let (state, mark) = self.integrated_curve_state_with_mark_nad()?;
        let quote = self
            .evaluate_concentrated_swap_with_mark(
                asset_in,
                reserve_credit,
                preliminary,
                &state,
                protocol_fee_bps,
                true,
                mark,
            )?
            .1
            .ok_or(ErrorCode::BrokenInvariant)?;
        Ok((state, quote))
    }

    /// A healthy swap needs no second valuation pass. If its integrated quote
    /// cannot be built, isolate any newly distressed hLP vault and retry once.
    /// Keep this outside the swap preparation stack frame for SBF.
    #[inline(never)]
    pub(crate) fn prepare_current_hlp_quote_with_distress_freeze(
        &mut self,
        asset_in: MarketAsset,
        reserve_credit: u64,
        preliminary: PreliminarySwapInputs,
        protocol_fee_bps: u16,
    ) -> Result<(IntegratedCurveState, Box<ConcentratedIntegratedAmmQuote>)> {
        match self.prepare_current_hlp_quote(asset_in, reserve_credit, preliminary, protocol_fee_bps) {
            Ok(quote) => Ok(quote),
            Err(original_error) => {
                let before = self.amm.frozen_hlp_mask;
                self.freeze_negative_hlp_vaults()?;
                if self.amm.frozen_hlp_mask == before {
                    return Err(original_error);
                }
                self.prepare_current_hlp_quote(asset_in, reserve_credit, preliminary, protocol_fee_bps)
            }
        }
    }

    // Keep temporary geometry in its own SBF stack frame. The caller reuses
    // its existing mark slot instead of retaining another complete geometry.
    #[inline(never)]
    fn prepare_book_curve_mark(
        &self,
        state: &IntegratedCurveState,
        mark: &mut IntegratedCurveMark,
        solver: &mut Option<ConcentratedCurveSolver>,
    ) -> Result<(ConcentratedCurvePoint, ConcentratedCurvePoint)> {
        let point = state
            .reconstructed_curve_point()?
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        let (cache, geometry) = if self.amm.initialized
            && self.oracle.policy.lambda_bps == 0
            && point == self.ordinary_curve_point_nad()?
        {
            (
                self.amm.concentrated_curve_cache,
                self.current_concentrated_curve_geometry()?
                    .ok_or(ErrorCode::InsufficientLiquidity)?,
            )
        } else {
            match self.bounded_curve()? {
                Some(curve) => curve.native_geometry_at(point, solver)?,
                None => self.fit_curve_with(solver, point, self.current_curve_center_price_e18()?)?,
            }
        };
        let center = cache.center_point_with_geometry(self.current_curve_center_price_e18()?, geometry)?;
        *mark = Some((geometry, self.execution_spot_at(&geometry, point)?));
        Ok((center, point))
    }

    // A supplied mark is produced with this exact state in the same immutable
    // quote operation. Hypothetical endpoints use the uncached entry point.
    #[inline(never)]
    fn evaluate_concentrated_swap_with_mark(
        &self,
        asset_in: MarketAsset,
        reserve_credit: u64,
        preliminary: PreliminarySwapInputs,
        state: &IntegratedCurveState,
        protocol_fee_bps: u16,
        materialize_transition: bool,
        mut start_mark: IntegratedCurveMark,
    ) -> Result<(u64, Option<Box<ConcentratedIntegratedAmmQuote>>)> {
        let config = self.dynamic_fee_config()?;
        let needs_native_center = config.divergence_coefficient_nad > 0 && config.divergence_fee_share_cap_bps > 0;
        // The mark and the finalized endpoint rebuild the curve at one center
        // and policy. The second reconstruction reuses the first's shape.
        let mut solver = None;
        // The OP price is independent of native curve scale. With divergence
        // disabled, rebuilding a book-scaled native center has no consumer.
        // Native quotes still need that geometry for execution itself.
        let book_points = if state.uses_book_hedge() && (self.oracle.policy.lambda_bps == 0 || needs_native_center) {
            Some(self.prepare_book_curve_mark(state, &mut start_mark, &mut solver)?)
        } else {
            None
        };
        let geometry = match start_mark {
            Some((geometry, _)) => geometry,
            None => match self.current_concentrated_curve_geometry()? {
                Some(geometry) => geometry,
                None => return Ok((0, None)),
            },
        };
        let input_decimals = self.side(asset_in).asset_decimals;
        let curve_input_raw = preliminary.amount_in_for_quote;
        let center = match book_points {
            _ if self.oracle.policy.lambda_bps > 0 && !needs_native_center => ConcentratedCurvePoint {
                base_reserve: state.ordinary_base,
                quote_reserve: state.ordinary_quote,
            },
            Some((center, _)) => center,
            None => self
                .amm
                .concentrated_curve_cache
                .center_point_with_geometry(self.current_curve_center_price_e18()?, geometry)?,
        };
        let (start_input_nad, center_input_nad) = match asset_in {
            MarketAsset::Base => (state.ordinary_base, center.base_reserve),
            MarketAsset::Quote => (state.ordinary_quote, center.quote_reserve),
        };
        let start_input_raw = self.denormalize_amount_floor(start_input_nad, input_decimals)?;
        let center_input_raw = self.denormalize_amount_floor(center_input_nad, input_decimals)?;
        require!(center_input_raw > 0, ErrorCode::InvalidMarketConfig);
        let gross_end_input_raw = start_input_raw
            .checked_add(curve_input_raw)
            .ok_or(ErrorCode::ReserveOverflow)?;
        let (uncapped_divergence, saturated) = gross_path_divergence_fee_raw(
            center_input_raw,
            start_input_raw,
            gross_end_input_raw,
            config.divergence_coefficient_nad,
            config.divergence_fee_share_cap_bps,
        )?;
        let component_budget = gross_fee_budget_floor(reserve_credit, config.divergence_fee_share_cap_bps)?;
        let remaining_total_budget = hard_total_fee_budget_floor(reserve_credit)
            .checked_sub(preliminary.fee.total_fee_amount)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        let divergence_surcharge = if saturated {
            component_budget.min(remaining_total_budget)
        } else {
            u64::try_from(uncapped_divergence.min(u64::MAX as u128))
                .map_err(|_| ErrorCode::FeeMathOverflow)?
                .min(component_budget)
                .min(remaining_total_budget)
        };
        // Sub-atom legs cannot provide meaningful depth. Keep dust on
        // one book so the output is only rounded once.
        let route_spot = preliminary
            .spot_slot
            .is_some_and(|slot| !self.hlp_funding_limit.resumed_this_slot(slot))
            // The ordinary leg can be as small as 1/16. Keep at least
            // sixteen input atoms on it even when matching counterflow.
            && curve_input_raw - divergence_surcharge >= 16 * 16
            && !self.hlp_flash_open()
            && state.frozen_hlp_mask == 0
            && (self.base_hlp_vault.srlp_shares > 0 || self.quote_hlp_vault.srlp_shares > 0)
            // With only the permanently locked dust left, a partial leg
            // can round one ordinary coordinate to zero on reconstruction.
            // The full sale can still settle on the existing curve.
            && self.ordinary_spot_shares() > crate::constants::MIN_LIQUIDITY;
        let mut start_price = start_mark.map(|(_, price)| price);
        let mut route = if route_spot {
            let price = match start_price {
                Some(price) => price,
                None => self.execution_spot_at(
                    &geometry,
                    ConcentratedCurvePoint {
                        base_reserve: state.ordinary_base,
                        quote_reserve: state.ordinary_quote,
                    },
                )?,
            };
            start_price = Some(price);
            let point = book_points.map(|(_, point)| point).unwrap_or(ConcentratedCurvePoint {
                base_reserve: state.ordinary_base,
                quote_reserve: state.ordinary_quote,
            });
            self.spot_route(
                asset_in,
                price,
                state,
                &geometry,
                point,
                curve_input_raw - divergence_surcharge,
            )?
        } else {
            Default::default()
        };
        let maturity = match preliminary.spot_slot {
            Some(slot) => self.maturity_charge(
                asset_in,
                slot,
                curve_input_raw
                    .checked_sub(divergence_surcharge)
                    .ok_or(ErrorCode::InvalidSwapFeeBps)?,
                remaining_total_budget - divergence_surcharge,
                route.shares,
                state,
                &geometry,
            )?,
            None => 0,
        };
        // The wire format reports both path-dependent charges in the
        // divergence field. Only the ordinary component uses its profile cap.
        let divergence_surcharge = divergence_surcharge + maturity;
        require!(
            divergence_surcharge < preliminary.amount_in_for_quote,
            ErrorCode::InvalidSwapFeeBps
        );
        let net = curve_input_raw - divergence_surcharge;
        let mut ordinary_input = if route_spot && !route.resume_next_slot {
            route.partition(
                net,
                self.ordinary_spot_shares(),
                remaining_total_budget - divergence_surcharge,
            )?
        } else {
            net
        };
        let mut oracle_reference: Option<Box<IntegratedFrozenFeeQuote>> = None;
        // At most two attempts. If rounding or a refit makes the split
        // worse, settle the original order entirely on the ordinary book.
        loop {
            let gross_curve_input_nad =
                self.normalize_amount((ordinary_input + divergence_surcharge).into(), input_decimals)?;
            let divergence_nad = self.normalize_amount(divergence_surcharge as u128, input_decimals)?;
            let direction = match asset_in {
                MarketAsset::Base => IntegratedSwapDirection::BaseToQuote,
                MarketAsset::Quote => IntegratedSwapDirection::QuoteToBase,
            };
            // A native valuation returns before finishing the swap, so its quote is
            // never boxed: SBF's bump heap never reclaims a dropped block, and a
            // liquidation proof values one candidate after another.
            let valuation_only = !materialize_transition && self.oracle.policy.lambda_bps == 0;
            let integrated = if valuation_only {
                None
            } else if let Some(full) = oracle_reference.take() {
                // The failed split already certified the exact ordinary order.
                Some(full)
            } else {
                Some(Box::new(if let Some(curve) = self.bounded_curve()? {
                    self.quote_oracle_integrated(
                        &curve,
                        *state,
                        &geometry,
                        gross_curve_input_nad,
                        divergence_nad,
                        asset_in,
                        if ordinary_input == net {
                            None
                        } else {
                            Some((
                                self.normalize_amount(net.into(), input_decimals)?,
                                &mut oracle_reference,
                            ))
                        },
                    )?
                } else {
                    quote_integrated_exact_in_with_frozen_fee(
                        *state,
                        geometry,
                        gross_curve_input_nad,
                        divergence_nad,
                        direction,
                    )?
                }))
            };
            let curve_amount_out_nad = match &integrated {
                Some(integrated) => integrated.executable.amount_out,
                None => {
                    native_valuation_amount_out_nad(state, &geometry, gross_curve_input_nad, divergence_nad, direction)?
                }
            };
            let gross_amount_out =
                self.denormalize_amount_floor(curve_amount_out_nad, self.side(asset_in.opposite()).asset_decimals)?;
            require!(gross_amount_out > 0, ErrorCode::InsufficientOutputAmount);
            // Every fee is paid in the input asset, so the output is the curve's.
            let mut dynamic = preliminary.fee;
            dynamic.divergence_surcharge_amount = divergence_surcharge;
            dynamic.dynamic_surcharge_amount = dynamic
                .volatility_surcharge_amount
                .checked_add(divergence_surcharge)
                .ok_or(ErrorCode::FeeMathOverflow)?;
            dynamic.total_fee_amount = dynamic
                .base_fee_amount
                .checked_add(dynamic.dynamic_surcharge_amount)
                .ok_or(ErrorCode::FeeMathOverflow)?;
            dynamic.divergence_rate_nad = effective_rate_floor_nad(divergence_surcharge, reserve_credit)?;
            dynamic.total_rate_nad = dynamic
                .base_rate_nad
                .checked_add(dynamic.volatility_rate_nad)
                .and_then(|value| value.checked_add(dynamic.divergence_rate_nad))
                .ok_or(ErrorCode::FeeMathOverflow)?;
            let amount_out = gross_amount_out;
            let Some(integrated) = integrated else {
                return Ok((amount_out, None));
            };
            let mut quote = self.finish_concentrated_swap(
                state,
                &geometry,
                integrated,
                asset_in,
                reserve_credit,
                preliminary,
                protocol_fee_bps,
                start_price,
                divergence_surcharge,
                maturity,
                dynamic,
                materialize_transition && oracle_reference.is_none(),
                &mut solver,
            )?;
            if route.resume_next_slot {
                quote.fee.resume_next_slot = true;
            } else if ordinary_input != net {
                let reference = if let Some(full) = &oracle_reference {
                    self.denormalize_amount_floor(
                        full.executable.amount_out,
                        self.side(asset_in.opposite()).asset_decimals,
                    )?
                } else {
                    self.ordinary_spot_output(state, &geometry, asset_in, net)?
                };
                // OP prices depend on the settled point, independently of the
                // native fit. Price the split at that exact point, including any
                // funding translation, before fitting a cache we might discard.
                let deferred = if materialize_transition && oracle_reference.is_some() {
                    let certified = quote.integrated.executable.pricing_end;
                    let (point, translated) = self.settlement_book_point(state, &quote, asset_in, Some(certified))?;
                    if point != certified {
                        quote.reserve_end_price_e18 = self.execution_spot_at(&geometry, point)?;
                    }
                    Some((point, translated))
                } else {
                    None
                };
                if !route.price(self, asset_in, ordinary_input, &mut quote, reference)? {
                    ordinary_input = net;
                    continue;
                }
                if let Some((point, translated)) = deferred {
                    self.cache_book_endpoint(&mut quote, point, translated, &mut solver)?;
                }
            }
            return Ok((amount_out, materialize_transition.then_some(quote)));
        }
    }

    // Use the exact same gross-path fees, maturity, geometry and starting
    // coordinates. Native markets need only the price traversal. The oracle
    // path must also certify its ownership endpoint to price whole atoms.
    #[inline(never)]
    fn ordinary_spot_output(
        &self,
        state: &IntegratedCurveState,
        geometry: &ConcentratedCurveGeometry,
        input: MarketAsset,
        net: u64,
    ) -> Result<u64> {
        let amount = self.normalize_amount(net.into(), self.side(input).asset_decimals)?;
        let out = {
            let start = if state.uses_book_hedge() {
                state
                    .reconstructed_curve_point()?
                    .ok_or(ErrorCode::InsufficientLiquidity)?
            } else {
                ConcentratedCurvePoint {
                    base_reserve: state.ordinary_base,
                    quote_reserve: state.ordinary_quote,
                }
            };
            let direction = match input {
                MarketAsset::Base => ConcentratedCurveDirection::BaseToQuote,
                MarketAsset::Quote => ConcentratedCurveDirection::QuoteToBase,
            };
            geometry
                .quote_exact_in_prevalidated(start, amount, direction)?
                .amount_out
        };
        self.denormalize_amount_floor(out, self.side(input.opposite()).asset_decimals)
    }

    #[inline(never)]
    fn finish_concentrated_swap(
        &self,
        state: &IntegratedCurveState,
        geometry: &ConcentratedCurveGeometry,
        integrated: Box<IntegratedFrozenFeeQuote>,
        asset_in: MarketAsset,
        reserve_credit: u64,
        preliminary: PreliminarySwapInputs,
        protocol_fee_bps: u16,
        start_mark: Option<u128>,
        divergence_surcharge: u64,
        maturity: u64,
        dynamic: DynamicFeeQuote,
        materialize_transition: bool,
        solver: &mut Option<ConcentratedCurveSolver>,
    ) -> Result<Box<ConcentratedIntegratedAmmQuote>> {
        let gross_amount_out = self.denormalize_amount_floor(
            integrated.executable.amount_out,
            self.side(asset_in.opposite()).asset_decimals,
        )?;
        let amount_out = gross_amount_out;
        let start_price_e18 = match start_mark {
            Some(price) => price,
            None => self.execution_spot_at(
                geometry,
                ConcentratedCurvePoint {
                    base_reserve: state.ordinary_base,
                    quote_reserve: state.ordinary_quote,
                },
            )?,
        };
        let end_prices = self.execution_spot_prices_at(geometry, integrated.executable.pricing_end)?;
        let end_price_e18 = end_prices.base_e18;
        require!(
            start_price_e18 > 0 && end_price_e18 > 0,
            ErrorCode::InvalidSettlementPrice
        );
        let amount_in_for_quote = preliminary
            .amount_in_for_quote
            .checked_sub(divergence_surcharge)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        let (retained_surcharge, distributed_surcharge_debit) = self.split_dynamic_surcharge(
            asset_in,
            dynamic.dynamic_surcharge_amount - maturity,
            amount_in_for_quote,
        )?;
        let distributed_surcharge_debit = distributed_surcharge_debit
            .checked_add(maturity)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        // The whole base fee and distributed surcharge are claimable fees:
        // the protocol's share and the LPs'. None becomes reserve principal.
        let claimable_fee_debit = dynamic
            .base_fee_amount
            .checked_add(distributed_surcharge_debit)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        let reserve_input_credit = amount_in_for_quote
            .checked_add(retained_surcharge)
            .ok_or(ErrorCode::ReserveOverflow)?;
        require_eq!(
            reserve_input_credit
                .checked_add(claimable_fee_debit)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            reserve_credit,
            ErrorCode::BrokenInvariant
        );
        // Retained surcharge and claimable fees stay outside executable
        // reserves, so the trade's endpoint is the reserve endpoint. Book
        // ownership and oracle settlement reconstruct the final rounded
        // endpoint below.
        let reserve_end_prices = end_prices;
        let post_success_volatility_nad = volatility_after_success_nad(
            dynamic.decayed_volatility_nad,
            start_price_e18,
            reserve_end_prices.base_e18,
            self.config.amm.volatility_shock_cap_nad,
            self.config.amm.volatility_cap_nad,
        )?;
        let mut quote = Box::new(ConcentratedIntegratedAmmQuote {
            integrated,
            amount_out,
            gross_amount_out,
            start_price_e18,
            end_price_e18,
            reserve_end_price_e18: reserve_end_prices.base_e18,
            reserve_end_quote_price_e18: reserve_end_prices.quote_e18,
            post_fee_curve_cache: None,
            decayed_volatility_nad: dynamic.decayed_volatility_nad,
            post_success_volatility_nad,
            fee: SwapFeeBreakdown {
                maturity_debit: maturity,
                spot_fills: SpotFills::default(),
                resume_next_slot: false,
                fee_asset: asset_in.code(),
                reserve_credit,
                gross_amount_out,
                base_fee_debit: dynamic.base_fee_amount,
                divergence_surcharge_debit: dynamic.divergence_surcharge_amount,
                volatility_surcharge_debit: dynamic.volatility_surcharge_amount,
                dynamic_surcharge_debit: dynamic.dynamic_surcharge_amount,
                total_fee_debit: dynamic.total_fee_amount,
                retained_surcharge,
                distributed_surcharge_debit,
                amount_in_for_quote,
                reserve_input_credit,
                claimable_fee_debit,
                protocol_fee_bps,
                base_fee_rate_nad: dynamic.base_rate_nad,
                divergence_fee_rate_nad: dynamic.divergence_rate_nad,
                volatility_fee_rate_nad: dynamic.volatility_rate_nad,
                total_fee_rate_nad: dynamic.total_rate_nad,
            },
            recovery: HlpRecoveryBreakdown {
                target_asset: 0,
                funding_gap: 0,
                matched_input: 0,
                bonus_output: 0,
                discount_bps: 0,
                critical: false,
            },
        });
        // Execution builds its final cache on the certified endpoint, the
        // oracle solver's own. A valuation keeps only its output, so it needs
        // none. Claimable/retained fees are not curve cash.
        if materialize_transition {
            let certified_point =
                (self.oracle.policy.lambda_bps > 0).then_some(quote.integrated.executable.pricing_end);
            self.finalize_concentrated_book_curve(
                *state,
                &mut quote,
                asset_in,
                materialize_transition,
                certified_point,
                solver,
            )?;
        }
        Ok(quote)
    }

    // Keep the endpoint reconstruction in its own SBF frame. It runs after
    // both the trade and any recovery bonus have fixed the new hLP equities.
    #[inline(never)]
    pub(crate) fn finalize_concentrated_book_curve(
        &self,
        state: IntegratedCurveState,
        quote: &mut ConcentratedIntegratedAmmQuote,
        asset_in: MarketAsset,
        materialize_transition: bool,
        certified_point: Option<ConcentratedCurvePoint>,
        solver: &mut Option<ConcentratedCurveSolver>,
    ) -> Result<()> {
        if certified_point.is_none() {
            if let Some(curve) = self.bounded_curve()? {
                let Some((end, _)) = self.oracle_endpoint_within_certificate(
                    &curve,
                    &quote.integrated.executable,
                    quote.integrated.executable.end,
                    quote.end_price_e18,
                )?
                else {
                    return err!(ErrorCode::BrokenInvariant);
                };
                let hlp = super::liquidity::materialized_hlp_endpoint(end)?;
                quote.integrated.executable.end = end;
                quote.integrated.executable.hlp = hlp;
                let signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
                quote.integrated.executable.base_hlp_quote_debt_delta = signed(hlp.base_hlp_quote_debt)?
                    .checked_sub(signed(state.base_hlp_quote_debt)?)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                quote.integrated.executable.quote_hlp_base_debt_delta = signed(hlp.quote_hlp_base_debt)?
                    .checked_sub(signed(state.quote_hlp_base_debt)?)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
        }
        // Valuation needs the same post-fee invariant and rounded ownership
        // certificate above, but never commits a reserve cache or volatility.
        if !materialize_transition {
            return Ok(());
        }
        if state.uses_book_hedge() || self.oracle.policy.lambda_bps > 0 {
            let (point, translated) = self.settlement_book_point(&state, quote, asset_in, certified_point)?;
            self.cache_book_endpoint(quote, point, translated, solver)?;
        }
        Ok(())
    }

    #[inline(never)]
    fn settlement_book_point(
        &self,
        state: &IntegratedCurveState,
        quote: &ConcentratedIntegratedAmmQuote,
        asset_in: MarketAsset,
        certified_point: Option<ConcentratedCurvePoint>,
    ) -> Result<(ConcentratedCurvePoint, bool)> {
        // The oracle solver certifies the spot-preserving endpoint. When a
        // funding translation is present, consume may scale that point into
        // inventory, so the cache is built at the plan's persisted point.
        let translated = state.base_pricing_offset_nad != 0
            || state.quote_pricing_offset_nad != 0
            || self.amm.hlp_funding_base_pricing_offset_nad != 0
            || self.amm.hlp_funding_quote_pricing_offset_nad != 0
            || self.hlp_funding_accrued()?;
        let point = match certified_point {
            Some(point) if !translated => point,
            _ => super::liquidity::prepare_concentrated_hlp_transition(self, state, quote, asset_in)?
                .final_ordinary_point_nad(self)?,
        };
        Ok((point, translated))
    }

    #[inline(never)]
    fn cache_book_endpoint(
        &self,
        quote: &mut ConcentratedIntegratedAmmQuote,
        point: ConcentratedCurvePoint,
        translated: bool,
        solver: &mut Option<ConcentratedCurveSolver>,
    ) -> Result<()> {
        let (cache, geometry) = self.fit_curve_with(solver, point, self.current_curve_center_price_e18()?)?;
        let reserve_end_prices = self.execution_spot_prices_at(&geometry, point)?;
        quote.reserve_end_price_e18 = reserve_end_prices.base_e18;
        quote.reserve_end_quote_price_e18 = reserve_end_prices.quote_e18;
        // A remainder, or funding this trade pays, can fund a depth
        // refill step, which refits the curve at this center and policy.
        // Swapped in place: this frame never holds a second solver, and
        // the caller no longer reads its slot.
        if translated && solver.is_some() {
            if let Some(mut kept) = self.oracle.runtime.solver_slot(true) {
                std::mem::swap(&mut *kept, solver);
            }
        }
        quote.post_fee_curve_cache = Some(cache);
        quote.post_success_volatility_nad = volatility_after_success_nad(
            quote.decayed_volatility_nad,
            quote.start_price_e18,
            quote.reserve_end_price_e18,
            self.config.amm.volatility_shock_cap_nad,
            self.config.amm.volatility_cap_nad,
        )?;
        Ok(())
    }

    /// Until first liquidity initializes AMM state, the reserve ratio is the
    /// only meaningful center. This makes a configured concentrated pool begin
    /// balanced without any external price input.
    pub(crate) fn current_curve_center_price_e18(&self) -> Result<u128> {
        if self.amm.initialized {
            require!(self.amm.center_price_e18 > 0, ErrorCode::BrokenInvariant);
            return Ok(self.amm.center_price_e18);
        }
        let reserves = self.curve_reserves_nad()?;
        require!(
            reserves.base > 0 && reserves.quote > 0,
            ErrorCode::InsufficientLiquidity
        );
        Price::from_reserves(reserves.quote, reserves.base, Rounding::Down)
    }

    /// The LPs' part of a base fee, which they keep at face as claimable fees.
    pub(crate) fn kept_lp_fee(&self, base_fee: u64, protocol_fee_bps: u16) -> Result<u64> {
        require_gte!(BPS_DENOMINATOR, protocol_fee_bps, ErrorCode::InvalidMarketConfig);
        let protocol_fee = u64::try_from(
            checked_mul_div(
                u128::from(base_fee),
                u128::from(protocol_fee_bps),
                u128::from(BPS_DENOMINATOR),
            )
            .ok_or(ErrorCode::FeeMathOverflow)?,
        )
        .map_err(|_| ErrorCode::FeeMathOverflow)?;
        base_fee
            .checked_sub(protocol_fee)
            .ok_or_else(|| ErrorCode::FeeMathOverflow.into())
    }

    pub(crate) fn curve_depth_per_share_nad(&self, curve_depth_nad: u128) -> Result<u128> {
        let supply = self.base_side.shares.srlp_supply;
        require_eq!(supply, self.quote_side.shares.srlp_supply, ErrorCode::BrokenInvariant);
        require!(supply > 0, ErrorCode::SupplyUnderflow);
        let supply_nad = self.normalize_amount(supply as u128, self.base_side.asset_decimals)?;
        mul_div_u128(curve_depth_nad, NAD as u128, supply_nad)
    }
}

#[cfg(any(test, feature = "benchmark"))]
include!("../../../benchmark/analysis/concentrated_quote.rs");

// The 696-byte valuation quote lives in this frame. Placed in the swap
// evaluation's frame, it reached the slots that frame's calls use for stack
// arguments.
#[inline(never)]
fn native_valuation_amount_out_nad(
    state: &IntegratedCurveState,
    geometry: &ConcentratedCurveGeometry,
    gross_curve_input_nad: u128,
    divergence_nad: u128,
    direction: IntegratedSwapDirection,
) -> Result<u128> {
    Ok(
        quote_integrated_exact_in_with_frozen_fee(*state, *geometry, gross_curve_input_nad, divergence_nad, direction)?
            .executable
            .amount_out,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwapFeeBreakdown {
    pub(crate) maturity_debit: u64,
    pub(crate) spot_fills: SpotFills,
    pub(crate) resume_next_slot: bool,
    pub fee_asset: u8,
    pub reserve_credit: u64,
    pub gross_amount_out: u64,
    pub base_fee_debit: u64,
    pub divergence_surcharge_debit: u64,
    pub volatility_surcharge_debit: u64,
    pub dynamic_surcharge_debit: u64,
    pub total_fee_debit: u64,
    pub retained_surcharge: u64,
    pub distributed_surcharge_debit: u64,
    pub amount_in_for_quote: u64,
    pub reserve_input_credit: u64,
    pub claimable_fee_debit: u64,
    /// Global protocol share frozen into this quote.
    pub protocol_fee_bps: u16,
    pub base_fee_rate_nad: u64,
    pub divergence_fee_rate_nad: u64,
    pub volatility_fee_rate_nad: u64,
    pub total_fee_rate_nad: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HlpRecoveryBreakdown {
    pub target_asset: u8,
    pub funding_gap: u64,
    pub matched_input: u64,
    pub bonus_output: u64,
    pub discount_bps: u16,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmmSwapQuote {
    pub asset_in: MarketAsset,
    /// Net output transferred or credited to the trader/position.
    pub amount_out: u64,
    /// Curve output. Fees are paid in the input, so this equals `amount_out`.
    pub gross_amount_out: u64,
    pub start_price_e18: u128,
    /// Marginal price at the invariant-preserving trader endpoint.
    pub end_price_e18: u128,
    /// Final executable marginal price after hLP settlement. This endpoint
    /// drives trade observations, risk, and the next quote. Protected retained
    /// surcharge remains outside executable inventory.
    pub reserve_end_price_e18: u128,
    /// Base per quote at the same endpoint, from the same reserves.
    pub reserve_end_quote_price_e18: u128,
    pub decayed_volatility_nad: u64,
    pub post_success_volatility_nad: u64,
    /// Priced on the input left after `settlement_rounding`.
    pub fee: SwapFeeBreakdown,
    pub recovery: HlpRecoveryBreakdown,
    /// Input atoms taken before the quote to pay for settlement rounding.
    pub settlement_rounding: super::liquidity::SettlementRounding,
}

impl AmmSwapQuote {
    /// The whole input: what the quote was priced on and the rounding paid.
    pub(crate) fn amount_in(&self) -> u64 {
        self.fee.reserve_credit.saturating_add(self.settlement_rounding.total())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConcentratedIntegratedAmmQuote {
    // Retain the already allocated result rather than allocating and copying
    // its 704-byte body a second time on the SBF bump heap.
    pub integrated: Box<IntegratedFrozenFeeQuote>,
    pub amount_out: u64,
    pub gross_amount_out: u64,
    pub start_price_e18: u128,
    pub end_price_e18: u128,
    pub reserve_end_price_e18: u128,
    pub reserve_end_quote_price_e18: u128,
    /// Exact cache at the final endpoint, built by book or oracle settlement.
    /// Preparation carries this to finalization so the same root is never
    /// solved twice.
    pub post_fee_curve_cache: Option<ConcentratedCurveCache>,
    pub decayed_volatility_nad: u64,
    pub post_success_volatility_nad: u64,
    pub fee: SwapFeeBreakdown,
    pub recovery: HlpRecoveryBreakdown,
}

impl ConcentratedIntegratedAmmQuote {
    pub(crate) fn as_swap_quote(&self, asset_in: MarketAsset) -> AmmSwapQuote {
        AmmSwapQuote {
            asset_in,
            amount_out: self.amount_out,
            gross_amount_out: self.gross_amount_out,
            start_price_e18: self.start_price_e18,
            end_price_e18: self.end_price_e18,
            reserve_end_price_e18: self.reserve_end_price_e18,
            reserve_end_quote_price_e18: self.reserve_end_quote_price_e18,
            decayed_volatility_nad: self.decayed_volatility_nad,
            post_success_volatility_nad: self.post_success_volatility_nad,
            fee: self.fee,
            recovery: self.recovery,
            settlement_rounding: Default::default(),
        }
    }
}

/// Conservative first-pass coordinates for hLP pre-positioning.
///
/// The quote coordinate excludes every fee. The reserve coordinate adds back
/// dynamic surcharge that will remain as AMM principal. Divergence is omitted
/// from the first pass, so both coordinates are at least as outward as the
/// final executable path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreliminarySwapInputs {
    pub amount_in_for_quote: u64,
    pub reserve_input_credit: u64,
    base_fee_bps: u16,
    fee: DynamicFeeQuote,
    spot_slot: Option<u64>,
}

impl Market {
    pub(crate) fn preliminary_swap_inputs_for_state_at_time(
        &self,
        asset_in: MarketAsset,
        reserve_credit: u64,
        current_slot: u64,
        current_unix_timestamp: i64,
        pre_state: DynamicFeePreState,
    ) -> Result<PreliminarySwapInputs> {
        let price = self
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        self.preliminary_swap_inputs_at_reference_price(
            asset_in,
            reserve_credit,
            current_slot,
            current_unix_timestamp,
            pre_state,
            price,
        )
    }

    pub(crate) fn preliminary_swap_inputs_at_reference_price(
        &self,
        asset_in: MarketAsset,
        reserve_credit: u64,
        current_slot: u64,
        current_unix_timestamp: i64,
        pre_state: DynamicFeePreState,
        current_base_price_e18: u128,
    ) -> Result<PreliminarySwapInputs> {
        require!(reserve_credit > 0, ErrorCode::AmountZero);
        let mut config = self.dynamic_fee_config()?;
        // The launch size reference is configured in fixed nine-decimal
        // token units, independently of the market's internal amount scale.
        // Ceil preserves the exact fee bucket, including an atom above it:
        // ceil(ceil(raw / scale) / reference) = ceil(raw / (scale * reference)).
        let gross_input_nad = rescale_amount(
            reserve_credit as u128,
            self.side(asset_in).asset_decimals,
            NAD_DECIMALS,
            true,
        )?;
        config.base_fee_bps = self.config.effective_base_fee_bps_for_swap_at(
            asset_in,
            gross_input_nad,
            current_unix_timestamp,
            current_base_price_e18,
            self.amm.launch_reference_price_e18,
            self.amm.launch_fee_progress_offset,
        )?;
        validate_fee_share_caps(
            config.base_fee_bps,
            config.divergence_fee_share_cap_bps,
            config.volatility_fee_share_cap_bps,
        )?;
        require!(
            config.volatility_shock_cap_nad <= config.volatility_accumulator_cap_nad,
            ErrorCode::InvalidArgument
        );
        require!(
            config.volatility_coefficient_nad == 0 || config.volatility_half_life_ms > 0,
            ErrorCode::InvalidHalfLife
        );
        let decayed_volatility_nad = decay_volatility_nad(
            pre_state
                .volatility_accumulator_nad
                .min(config.volatility_accumulator_cap_nad),
            pre_state.volatility_last_update_slot,
            current_slot,
            config.volatility_half_life_ms,
        )?;
        let hard_total_budget = hard_total_fee_budget_floor(reserve_credit);
        let base_fee_amount = base_fee_amount_ceil(reserve_credit, config.base_fee_bps)?;
        let after_base = reserve_credit
            .checked_sub(base_fee_amount)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        require!(after_base > 0, ErrorCode::InsufficientOutputAmount);

        let signal_nad = decayed_volatility_nad as u128;
        let coefficient_nad = config.volatility_coefficient_nad;
        let volatility_rate_nad = asymptotic_scaled_rate_nad(signal_nad, coefficient_nad)?;
        require!(volatility_rate_nad < NAD, ErrorCode::InvalidSwapFeeBps);
        let uncapped_volatility_surcharge = u64::try_from(
            (after_base as u128)
                .checked_mul(volatility_rate_nad as u128)
                .ok_or(ErrorCode::MarketMathOverflow)?
                .div_ceil(NAD as u128),
        )
        .map_err(|_| ErrorCode::MarketMathOverflow)?;
        let volatility_component_budget = gross_fee_budget_floor(reserve_credit, config.volatility_fee_share_cap_bps)?;
        let remaining_total_budget = hard_total_budget
            .checked_sub(base_fee_amount)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        let volatility_surcharge_amount = uncapped_volatility_surcharge
            .min(volatility_component_budget)
            .min(remaining_total_budget);
        require!(volatility_surcharge_amount < after_base, ErrorCode::BrokenInvariant);
        let amount_in_for_quote = after_base
            .checked_sub(volatility_surcharge_amount)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        require!(amount_in_for_quote > 0, ErrorCode::InsufficientOutputAmount);
        let total_fee_amount = base_fee_amount
            .checked_add(volatility_surcharge_amount)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        require!(total_fee_amount <= hard_total_budget, ErrorCode::BrokenInvariant);
        let base_rate_nad = effective_rate_floor_nad(base_fee_amount, reserve_credit)?;
        let volatility_rate_nad = effective_rate_floor_nad(volatility_surcharge_amount, reserve_credit)?;
        let total_rate_nad = base_rate_nad
            .checked_add(volatility_rate_nad)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        require!(total_rate_nad < NAD, ErrorCode::BrokenInvariant);
        let preliminary = DynamicFeeQuote {
            base_rate_nad,
            divergence_rate_nad: 0,
            volatility_rate_nad,
            total_rate_nad,
            base_fee_amount,
            divergence_surcharge_amount: 0,
            volatility_surcharge_amount,
            dynamic_surcharge_amount: volatility_surcharge_amount,
            total_fee_amount,
            decayed_volatility_nad,
            post_success_volatility_nad: decayed_volatility_nad,
        };
        let amount = reserve_credit
            .checked_sub(preliminary.total_fee_amount)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        require!(amount > 0, ErrorCode::InsufficientOutputAmount);
        require_gte!(
            amount,
            reserve_credit - hard_total_fee_budget_floor(reserve_credit),
            ErrorCode::BrokenInvariant
        );
        let reserve_input_credit = if self.amm.retain_dynamic_surcharge {
            // Every dynamic surcharge, including the divergence omitted from
            // this first pass, remains in the reserve. Therefore only the base
            // fee leaves the reserve coordinate.
            reserve_credit
                .checked_sub(preliminary.base_fee_amount)
                .ok_or(ErrorCode::FeeMathOverflow)?
        } else {
            // Without retention, omitted divergence can only lower the final
            // quote and reserve inputs, so the no-divergence amount is the
            // conservative outward endpoint.
            amount
        };
        require_gte!(reserve_input_credit, amount, ErrorCode::BrokenInvariant);
        Ok(PreliminarySwapInputs {
            amount_in_for_quote: amount,
            reserve_input_credit,
            base_fee_bps: config.base_fee_bps,
            fee: preliminary,
            spot_slot: None,
        })
    }

    pub(super) fn dynamic_fee_config(&self) -> Result<DynamicFeeConfig> {
        let profile = self.config.fee_profile();
        Ok(DynamicFeeConfig {
            base_fee_bps: profile.base_fee_bps,
            divergence_fee_share_cap_bps: profile.divergence_fee_share_cap_bps,
            volatility_fee_share_cap_bps: profile.volatility_fee_share_cap_bps,
            divergence_coefficient_nad: profile.divergence_fee_coefficient_nad,
            volatility_coefficient_nad: profile.volatility_fee_coefficient_nad,
            volatility_half_life_ms: profile.volatility_half_life_ms,
            volatility_shock_cap_nad: profile.volatility_shock_cap_nad,
            volatility_accumulator_cap_nad: profile.volatility_accumulator_cap_nad,
        })
    }

    #[inline(always)]
    pub(crate) fn dynamic_fee_pre_state(&self, current_slot: u64) -> Result<DynamicFeePreState> {
        Ok(DynamicFeePreState {
            center_price_e18: self.current_curve_center_price_e18()?,
            volatility_accumulator_nad: if self.amm.initialized {
                self.amm.volatility_accumulator_nad
            } else {
                0
            },
            volatility_last_update_slot: if self.amm.initialized {
                self.amm.last_observation_slot
            } else {
                current_slot
            },
        })
    }
}

impl AmmConfig {
    pub const fn is_cpmm(&self) -> bool {
        self.peak_amplification_nad == NAD
    }

    /// Typed view of the one production curve configuration. CPMM is the
    /// concentrated curve at one-times peak amplification with zero widths.
    pub fn concentrated_curve_parameters(&self) -> Result<ConcentratedCurveParameters> {
        let parameters = self.stored_curve_parameters()?;
        parameters.validate(MAX_AMM_AMPLIFICATION_NAD)?;
        Ok(parameters)
    }

    /// The curve parameters as stored, not yet checked against the limits.
    /// `reserved` is not read: a market created before the removed settings
    /// still holds their values there.
    fn stored_curve_parameters(&self) -> Result<ConcentratedCurveParameters> {
        Ok(ConcentratedCurveParameters {
            peak_amplification_nad: self.peak_amplification_nad,
            core_half_width_bps: self.core_half_width_bps,
            fade_width_bps: self.fade_width_bps,
        })
    }

    pub fn set_concentrated_curve_parameters(&mut self, parameters: ConcentratedCurveParameters) -> Result<()> {
        parameters.validate(MAX_AMM_AMPLIFICATION_NAD)?;
        self.peak_amplification_nad = parameters.peak_amplification_nad;
        self.core_half_width_bps = parameters.core_half_width_bps;
        self.fade_width_bps = parameters.fade_width_bps;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        self.concentrated_curve_parameters()?;
        require!(
            (MIN_HALF_LIFE_MS..=MAX_PRICE_EMA_HALF_LIFE_MS).contains(&self.center_ema_half_life_ms)
                && (MIN_HALF_LIFE_MS..=MAX_HALF_LIFE_MS).contains(&self.volatility_half_life_ms),
            ErrorCode::InvalidHalfLife
        );

        require!(
            (self.is_cpmm() && self.adjustment_step_nad == 0)
                || (MIN_AMM_ADJUSTMENT_NAD..=MAX_AMM_ADJUSTMENT_NAD).contains(&self.adjustment_step_nad),
            ErrorCode::InvalidMarketConfig
        );

        let volatility_signal_disabled = self.volatility_shock_cap_nad == 0 && self.volatility_cap_nad == 0;
        let volatility_signal_valid = self.volatility_shock_cap_nad > 0
            && self.volatility_shock_cap_nad <= self.volatility_cap_nad
            && self.volatility_cap_nad <= MAX_AMM_VOLATILITY_NAD;
        require!(
            volatility_signal_disabled || volatility_signal_valid,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            self.volatility_fee_coefficient_nad == 0 || volatility_signal_valid,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            self.divergence_fee_coefficient_nad <= MAX_AMM_FEE_COEFFICIENT_NAD
                && self.volatility_fee_coefficient_nad <= MAX_AMM_FEE_COEFFICIENT_NAD,
            ErrorCode::InvalidMarketConfig
        );
        Ok(())
    }
}

impl DeferredControllerTarget {
    pub const NONE: u8 = 0;
    pub const RECENTER: u8 = 2;

    pub const fn is_active(self) -> bool {
        self.kind != Self::NONE
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

impl AmmState {
    pub fn initialize(
        config: &AmmConfig,
        initial_price_e18: u128,
        initial_curve_depth_per_share_nad: u128,
        current_slot: u64,
    ) -> Result<Self> {
        config.validate()?;
        require!(initial_price_e18 > 0, ErrorCode::InvalidSettlementPrice);
        Ok(Self {
            bucket_price_anchor: false,
            initialized: true,
            concentration_ramp: Default::default(),
            concentrated_curve_cache: ConcentratedCurveCache::default(),
            hlp_funding_base_pricing_offset_nad: 0,
            hlp_funding_quote_pricing_offset_nad: 0,
            center_price_e18: initial_price_e18,
            price_ema_e18: initial_price_e18,
            price_ema_remainder_nad: 0,
            last_trade_price_e18: initial_price_e18,
            last_observation_slot: current_slot,
            last_adjustment_slot: current_slot,
            launch_reference_price_e18: 0,
            launch_fee_progress_offset: 0,
            volatility_accumulator_nad: 0,
            curve_depth_per_share_nad: initial_curve_depth_per_share_nad,
            protected_floor_per_share_nad: initial_curve_depth_per_share_nad,
            retention_required_nad: 0,
            retention_stop_nad: 0,
            retention_hard_cap_nad: 0,
            retain_dynamic_surcharge: false,
            retention_target_saturated: false,
            retention_target_stale: false,
            deferred_controller_target: DeferredControllerTarget::default(),
            frozen_hlp_mask: 0,
            frozen_base_vault_base_offset_nad: 0,
            frozen_base_vault_quote_offset_nad: 0,
            frozen_quote_vault_base_offset_nad: 0,
            frozen_quote_vault_quote_offset_nad: 0,
            _reserved: [0; AMM_STATE_RESERVED_BYTES],
        })
    }

    /// The operator changed the controller request, so a cost cached for the
    /// preceding request is no longer admissible. The next genuine operation
    /// evaluates one fresh target against current reserves.
    pub(crate) fn invalidate_deferred_controller_target(&mut self) {
        self.deferred_controller_target.clear();
        self.retention_target_saturated = false;
        self.mark_retention_target_stale();
    }

    /// Market config is validated on admission and initialization. Hot paths
    /// use this entry point to avoid repeating the full config validation both
    /// before and after one swap.
    #[inline(always)]
    pub(crate) fn observe_slot_from_validated_config(&mut self, config: &AmmConfig, current_slot: u64) -> Result<()> {
        require!(self.initialized, ErrorCode::InvalidMarketConfig);
        require_gte!(current_slot, self.last_observation_slot, ErrorCode::InvalidArgument);

        if current_slot == self.last_observation_slot {
            return Ok(());
        }

        let alpha = ema_decay_nad(self.last_observation_slot, current_slot, config.center_ema_half_life_ms);
        let (price_ema_e18, price_ema_remainder_nad) = price_ema(
            (self.price_ema_e18, self.price_ema_remainder_nad),
            self.last_trade_price_e18,
            alpha,
        );
        let volatility_accumulator_nad = decay_volatility_nad(
            self.volatility_accumulator_nad,
            self.last_observation_slot,
            current_slot,
            config.volatility_half_life_ms,
        )?;
        self.price_ema_e18 = price_ema_e18;
        self.price_ema_remainder_nad = price_ema_remainder_nad;
        self.volatility_accumulator_nad = volatility_accumulator_nad;
        self.last_observation_slot = current_slot;
        Ok(())
    }

    /// Commits the price movement of one fully settled AMM swap.
    ///
    /// `end_price_e18` is the final executable price after hLP settlement.
    /// Volatility and the EMA anchor use that same endpoint
    /// as risk and the next quote. The start price is frozen after any earlier
    /// controller move, so that prior move is not charged again as swap movement.
    ///
    /// On a new slot, the EMA observes the prior slot's last settled price.
    /// Same-slot swaps leave the EMA unchanged but still add their own bounded
    /// path movement.
    pub fn checkpoint_trade(
        &mut self,
        config: &AmmConfig,
        start_price_e18: u128,
        end_price_e18: u128,
        current_slot: u64,
    ) -> Result<()> {
        config.validate()?;
        require!(
            self.initialized && start_price_e18 > 0 && end_price_e18 > 0,
            ErrorCode::InvalidSettlementPrice
        );
        self.observe_slot_from_validated_config(config, current_slot)?;

        self.volatility_accumulator_nad = volatility_after_success_nad(
            self.volatility_accumulator_nad,
            start_price_e18,
            end_price_e18,
            config.volatility_shock_cap_nad,
            config.volatility_cap_nad,
        )?;
        self.last_trade_price_e18 = end_price_e18;
        Ok(())
    }

    pub fn decayed_volatility(&self, config: &AmmConfig, current_slot: u64) -> Result<u64> {
        require_gte!(current_slot, self.last_observation_slot, ErrorCode::InvalidArgument);
        decay_volatility_nad(
            self.volatility_accumulator_nad,
            self.last_observation_slot,
            current_slot,
            config.volatility_half_life_ms,
        )
    }

    pub fn spendable_protected_profit_nad(&self) -> u128 {
        self.curve_depth_per_share_nad
            .saturating_sub(self.protected_floor_per_share_nad)
    }

    pub(crate) fn mark_retention_target_stale(&mut self) {
        self.retention_target_stale = true;
        self.sync_stale_retention_cap();
        self.refresh_retention_gate();
    }

    /// Neutral mutations move the floor so the existing spendable budget is
    /// preserved. This includes deposits, withdrawals, interest, and hLP depth.
    pub fn checkpoint_neutral_liquidity(&mut self, new_curve_depth_per_share_nad: u128) {
        let prior_buffer = self.spendable_protected_profit_nad();
        self.curve_depth_per_share_nad = new_curve_depth_per_share_nad;
        self.protected_floor_per_share_nad = new_curve_depth_per_share_nad.saturating_sub(prior_buffer);
        self.sync_stale_retention_cap();
        self.refresh_retention_gate();
    }

    /// Recenter cost or socialized principal loss consumes buffer on a decrease.
    /// An improvement raises the floor equally and cannot manufacture buffer.
    pub fn checkpoint_recenter_or_loss(&mut self, new_curve_depth_per_share_nad: u128) {
        if new_curve_depth_per_share_nad > self.curve_depth_per_share_nad {
            self.protected_floor_per_share_nad = self
                .protected_floor_per_share_nad
                .saturating_add(new_curve_depth_per_share_nad - self.curve_depth_per_share_nad);
        }
        self.curve_depth_per_share_nad = new_curve_depth_per_share_nad;
        self.sync_stale_retention_cap();
        self.refresh_retention_gate();
    }

    pub fn refresh_retention_target(
        &mut self,
        curve_depth_per_share_nad: u128,
        worst_next_step_impairment_nad: u128,
    ) -> Result<RetentionTarget> {
        let target = retention_target(curve_depth_per_share_nad, worst_next_step_impairment_nad)?;
        self.retention_required_nad = target.required_nad;
        self.retention_stop_nad = target.stop_nad;
        self.retention_hard_cap_nad = target.hard_cap_nad;
        self.retention_target_saturated = target.saturated;
        self.retention_target_stale = false;
        self.refresh_retention_gate();
        Ok(target)
    }

    pub fn recenter_is_funded(&self, covered_actual_impairment_nad: u128) -> bool {
        covered_actual_impairment_nad <= self.retention_hard_cap_nad
            && covered_actual_impairment_nad <= self.spendable_protected_profit_nad()
    }

    fn sync_stale_retention_cap(&mut self) {
        if !self.retention_target_stale {
            return;
        }
        let denominator = BPS_DENOMINATOR as u128;
        let cap_bps = PROTECTED_LIQUIDITY_CAP_BPS as u128;
        let (whole, rest) = div_rem_native(self.curve_depth_per_share_nad, denominator);
        let hard_cap_nad = whole * cap_bps + (rest * cap_bps).div_ceil(denominator);
        if self.retention_required_nad > hard_cap_nad {
            self.retention_required_nad = hard_cap_nad;
            self.retention_target_saturated = true;
        }
        self.retention_stop_nad = self.retention_stop_nad.min(hard_cap_nad);
        self.retention_hard_cap_nad = hard_cap_nad;
    }

    /// `new_cache` comes from a curve fit, which validated its geometry.
    pub(crate) fn commit_concentrated_recenter(
        &mut self,
        config: &AmmConfig,
        new_center_price_e18: u128,
        new_cache: ConcentratedCurveCache,
        new_curve_depth_per_share_nad: u128,
        covered_actual_impairment_nad: u128,
        current_slot: u64,
    ) -> Result<()> {
        config.validate()?;
        require!(new_center_price_e18 > 0, ErrorCode::InvalidSettlementPrice);
        require!(
            self.recenter_is_funded(covered_actual_impairment_nad),
            ErrorCode::BrokenInvariant
        );
        let actual_impairment_nad = self
            .curve_depth_per_share_nad
            .saturating_sub(new_curve_depth_per_share_nad);
        require_gte!(
            covered_actual_impairment_nad,
            actual_impairment_nad,
            ErrorCode::BrokenInvariant
        );
        require!(current_slot > self.last_adjustment_slot, ErrorCode::InvalidArgument);
        self.center_price_e18 = new_center_price_e18;
        self.concentrated_curve_cache = new_cache;
        self.last_adjustment_slot = current_slot;
        self.checkpoint_recenter_or_loss(new_curve_depth_per_share_nad);
        Ok(())
    }

    /// Retain while the target is stale (not yet valued against current
    /// reserves) or names an impairing move. The recenter bucket is the only
    /// recenter budget: retained surcharge no longer raises curve depth above
    /// the protected floor, so the spendable buffer stays zero and a release
    /// keyed on it could never fire. Retention ends when the controller finds
    /// no pending move, or when the bucket funds the move and the next
    /// valuation finds none.
    fn refresh_retention_gate(&mut self) {
        self.retain_dynamic_surcharge = self.retention_target_stale || self.retention_required_nad > 0;
    }
}

pub fn retention_target(
    curve_depth_per_share_nad: u128,
    worst_next_step_impairment_nad: u128,
) -> Result<RetentionTarget> {
    let hard_cap_nad = mul_bps_ceil(curve_depth_per_share_nad, PROTECTED_LIQUIDITY_CAP_BPS)?;
    if curve_depth_per_share_nad == 0 || worst_next_step_impairment_nad == 0 {
        return Ok(RetentionTarget {
            hard_cap_nad,
            ..RetentionTarget::default()
        });
    }

    let covered_impairment = mul_bps_ceil(worst_next_step_impairment_nad, PROTECTED_LIQUIDITY_COVERAGE_BPS)?;
    let guard_nad = mul_bps_ceil(curve_depth_per_share_nad, PROTECTED_LIQUIDITY_GUARD_BPS)?;
    let raw_required_nad = covered_impairment
        .checked_add(guard_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let required_nad = raw_required_nad.min(hard_cap_nad);
    let hysteresis_nad = mul_bps_ceil(required_nad, PROTECTED_LIQUIDITY_HYSTERESIS_BPS)?.max(guard_nad);
    let stop_nad = required_nad.saturating_add(hysteresis_nad).min(hard_cap_nad);

    Ok(RetentionTarget {
        required_nad,
        stop_nad,
        hard_cap_nad,
        saturated: raw_required_nad > hard_cap_nad,
    })
}

impl Risk {
    /// Depth that prices emergency settlement: the depth EMA, but never more
    /// than the observed depth, ignoring an unset (zero) value. Depth that
    /// leaves stops counting at once; depth that arrives counts only as the
    /// EMA follows it, so a deposit in the same transaction adds nothing.
    pub const fn settlement_depth_nad(&self) -> u128 {
        if self.curve_depth_ema_nad == 0 {
            self.observed_curve_depth_nad
        } else if self.observed_curve_depth_nad == 0 {
            self.curve_depth_ema_nad
        } else if self.observed_curve_depth_nad < self.curve_depth_ema_nad {
            self.observed_curve_depth_nad
        } else {
            self.curve_depth_ema_nad
        }
    }

    /// Depth that underwrites new debt: the lowest of the observed depth, its
    /// EMA and the one-way admission depth, ignoring an unset (zero) value.
    pub const fn pessimistic_depth_nad(&self) -> u128 {
        let depth = self.settlement_depth_nad();
        if self.admission_curve_depth_nad != 0 && self.admission_curve_depth_nad < depth {
            self.admission_curve_depth_nad
        } else {
            depth
        }
    }

    #[inline(always)]
    pub fn refreshed(
        &self,
        current_base_price_e18: u128,
        current_quote_price_e18: u128,
        current_curve_depth_nad: u128,
        config: &MarketConfig,
        current_slot: u64,
    ) -> Result<Self> {
        require!(
            current_base_price_e18 > 0 && current_quote_price_e18 > 0 && current_curve_depth_nad > 0,
            ErrorCode::InsufficientLiquidity
        );

        let cached_spot_base_price_e18 = observed_or_current(self.cached_spot_base_price_e18, current_base_price_e18);
        let cached_spot_quote_price_e18 =
            observed_or_current(self.cached_spot_quote_price_e18, current_quote_price_e18);
        let observed_curve_depth_nad = if self.observed_curve_depth_nad == 0 {
            current_curve_depth_nad
        } else {
            self.observed_curve_depth_nad
        };

        let alpha = ema_decay_nad(self.last_snapshot_slot, current_slot, config.ema_half_life_ms);
        let directional_alpha = ema_decay_nad(
            self.last_snapshot_slot,
            current_slot,
            config.directional_ema_half_life_ms,
        );
        let (base_price_ema_e18, base_price_ema_remainder_nad) = price_ema(
            (self.base_price_ema_e18, self.base_price_ema_remainder_nad),
            cached_spot_base_price_e18,
            alpha,
        );
        let (quote_price_ema_e18, quote_price_ema_remainder_nad) = price_ema(
            (self.quote_price_ema_e18, self.quote_price_ema_remainder_nad),
            cached_spot_quote_price_e18,
            alpha,
        );
        // Integrate the price observed during the elapsed interval. A fresh adverse
        // observation caps admission immediately, remainder included: the
        // pairs compare as the EMA they carry.
        let (directional_base_price_ema_e18, directional_base_price_ema_remainder_nad) = price_ema(
            (
                self.directional_base_price_ema_e18,
                self.directional_base_price_ema_remainder_nad,
            ),
            cached_spot_base_price_e18,
            directional_alpha,
        )
        .min((current_base_price_e18, 0));
        let (directional_quote_price_ema_e18, directional_quote_price_ema_remainder_nad) = price_ema(
            (
                self.directional_quote_price_ema_e18,
                self.directional_quote_price_ema_remainder_nad,
            ),
            cached_spot_quote_price_e18,
            directional_alpha,
        )
        .min((current_quote_price_e18, 0));
        let curve_depth_ema_nad = if self.curve_depth_ema_nad == 0 {
            observed_curve_depth_nad
        } else {
            ema_u128(
                self.curve_depth_ema_nad,
                observed_curve_depth_nad,
                self.last_snapshot_slot,
                current_slot,
                config.curve_depth_ema_half_life_ms,
            )
        };
        // Admission depth never exceeds the cached or the current observation
        // and climbs back toward observations with the longer of the depth
        // EMA's half-life and six hours: depth that has left stops underwriting
        // debt at once, and depth added for a transaction, a slot or a few
        // minutes does not underwrite it yet.
        let admission_curve_depth_nad = if self.admission_curve_depth_nad == 0 {
            observed_curve_depth_nad
        } else {
            ema_u128(
                self.admission_curve_depth_nad,
                observed_curve_depth_nad,
                self.last_snapshot_slot,
                current_slot,
                config
                    .curve_depth_ema_half_life_ms
                    .max(ADMISSION_DEPTH_MIN_RECOVERY_HALF_LIFE_MS),
            )
        }
        .min(observed_curve_depth_nad)
        .min(current_curve_depth_nad);

        Ok(Self {
            base_price_ema_e18,
            quote_price_ema_e18,
            directional_base_price_ema_e18,
            directional_quote_price_ema_e18,
            base_price_ema_remainder_nad,
            quote_price_ema_remainder_nad,
            directional_base_price_ema_remainder_nad,
            directional_quote_price_ema_remainder_nad,
            cached_spot_base_price_e18: current_base_price_e18,
            cached_spot_quote_price_e18: current_quote_price_e18,
            observed_curve_depth_nad: current_curve_depth_nad,
            curve_depth_ema_nad,
            admission_curve_depth_nad,
            last_snapshot_slot: current_slot,
        })
    }

    /// Caps the directional EMAs at the mark a trade started from, for the
    /// asset whose price the trade raised (the other asset's start is above
    /// its final mark, already observed). An oracle report, accrual or a
    /// recenter may have moved the mark since the last observation; the
    /// trade's own push must not hide that mark. Applied
    /// after the trade's observation integrated the interval, in place and in
    /// its own frame, off the swap's. A zero start is no mark: earlier checks
    /// refuse it, and capping at it would write the uninitialised sentinel.
    #[inline(never)]
    pub(crate) fn cap_at_trade_start(&mut self, start_base_e18: u128, final_base_e18: u128) -> Result<()> {
        if start_base_e18 == 0 || start_base_e18 == final_base_e18 {
            return Ok(());
        }
        if start_base_e18 < final_base_e18 {
            (
                self.directional_base_price_ema_e18,
                self.directional_base_price_ema_remainder_nad,
            ) = (
                self.directional_base_price_ema_e18,
                self.directional_base_price_ema_remainder_nad,
            )
                .min((start_base_e18, 0));
        } else {
            let start_quote_e18 = Price::invert(start_base_e18, Rounding::Down)?;
            (
                self.directional_quote_price_ema_e18,
                self.directional_quote_price_ema_remainder_nad,
            ) = (
                self.directional_quote_price_ema_e18,
                self.directional_quote_price_ema_remainder_nad,
            )
                .min((start_quote_e18, 0));
        }
        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct RetentionTarget {
    pub required_nad: u128,
    pub stop_nad: u128,
    pub hard_cap_nad: u128,
    pub saturated: bool,
}

#[cfg(feature = "benchmark")]
pub(crate) use swap::LendingSwapSettlement;

/// The priced point a write-off, close or rescue keeps. Only
/// `Market::pricing_point_before_loss` and a liquidation trade's own endpoint
/// (in `PreparedSwap::finalize_state`) make one, so an inventory point cannot
/// be kept by mistake: keeping the inventory would re-price the whole unpriced
/// remainder at the current point and move the price as Omnipair v1 did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PricingPoint(ConcentratedCurvePoint);

/// The fee a leverage trade paid, carried to the depth refill step its
/// instruction takes after the position's own checks
/// (`Market::refill_depth_after_trade`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DepthRefillFunding {
    pub fee_asset: MarketAsset,
    pub base_fee: u64,
    pub protocol_fee_bps: u16,
}

#[cfg(test)]
include!("../../tests/support/amm.rs");

/// Signed offsets from `inventory` to a priced point inside it; both are at
/// most zero.
pub(crate) fn pricing_offsets_within(
    point: ConcentratedCurvePoint,
    inventory: ConcentratedCurvePoint,
) -> Result<(i128, i128)> {
    require!(
        point.base_reserve <= inventory.base_reserve && point.quote_reserve <= inventory.quote_reserve,
        ErrorCode::BrokenInvariant
    );
    let signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
    Ok((
        signed(point.base_reserve)? - signed(inventory.base_reserve)?,
        signed(point.quote_reserve)? - signed(inventory.quote_reserve)?,
    ))
}
