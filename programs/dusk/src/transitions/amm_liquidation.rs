use anchor_lang::prelude::*;

use crate::{
    errors::ErrorCode,
    math::mul_div_u128,
    state::*,
    transitions::{
        amm::{PreparedSwap, SwapRequest},
        flash_liquidation::{LiquidationPositionRef, LiquidationReads},
        flash_settlement::{LiquidationDebtAllocation, LiquidationPositionMut},
        liquidity::SwapCashPolicy,
        LeverageCollateralFee, LeverageSwapFeeCredit,
    },
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct EmergencyLiquidationQuote {
    /// Symmetric collateral-price EMA (debt per collateral, at `PRICE_SCALE`), not live spot.
    pub reference_price_e18: u128,
    /// Total active curve depth used only for settlement sizing: the depth
    /// EMA, but never more than the live depth.
    pub reference_depth_nad: u128,
    pub full: bool,
    pub collateral_debit: u64,
    pub collateral_credit: u64,
    pub swap_output: u64,
    pub repayment: u64,
    pub shares_to_burn: u128,
    pub reward_credit: u64,
    pub reward_debit: u64,
    pub fee: u64,
    pub owner_debit: u64,
    pub owner_credit: u64,
    pub loss: LiquidationLossAllocation,
    pub health_before: LiquidationHealth,
    pub health_after: LiquidationHealth,
    pub rates: LiquidationRates,
}

pub(crate) struct PreparedEmergencyLiquidation {
    pub quote: EmergencyLiquidationQuote,
    pub swap: Option<Box<PreparedSwap>>,
    pub allocation: LiquidationDebtAllocation,
    pub policy: SwapCashPolicy,
}

impl Market {
    // Freeze an EMA-priced inventory settlement and bind its credited output
    // to debt repayment. Only real payouts need cash; virtual reference reserves
    // must never replace the real reserve or hLP accounting.
    pub(crate) fn prepare_emergency_liquidation(
        &mut self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        collateral_debit: u64,
        full: bool,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
        debt_fee: LeverageCollateralFee,
        now: i64,
        slot: u64,
        protocol_fee_bps: u16,
    ) -> Result<PreparedEmergencyLiquidation> {
        // Advance the clock, any due concentration-ramp step and any earlier
        // center target first, so the quote reads the curve it executes on.
        // Swap preparation repeats these idempotently at the same slot.
        self.prepare_amm_for_swap(slot)?;
        self.advance_one_amm_controller_target(slot)?;
        // Copying the entire market for a reference read exhausted SBF heap,
        // so the quote keeps one reference copy and shares every repeated
        // read: risk and the EMA curve.
        let mut scratch = None;
        let mut reads = LiquidationReads::default();
        let prepared = self.prepare_emergency_candidate(
            position,
            asset,
            collateral_debit,
            full,
            collateral_fee,
            eligibility_fee,
            debt_fee,
            now,
            slot,
            protocol_fee_bps,
            &mut scratch,
            &mut reads,
        )?;
        Ok(prepared)
    }

    // Keep the prepared swap and candidate calculation out of the outer
    // instruction frame on SBF.
    #[inline(never)]
    pub(crate) fn prepare_emergency_candidate(
        &mut self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        collateral_debit: u64,
        full: bool,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
        debt_fee: LeverageCollateralFee,
        now: i64,
        slot: u64,
        protocol_fee_bps: u16,
        scratch: &mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
    ) -> Result<PreparedEmergencyLiquidation> {
        position.require_idle()?;
        let health_before =
            self.flash_liquidation_health_with(position, asset, eligibility_fee, || reads.current_risk(self))?;
        // Emergency settlement writes off a position the EMA prices as
        // insolvent, whole. It needs no outside liquidity, so bad debt always
        // has a path; solvent positions liquidate through flash routes at the
        // EMA price (Nemesis R2-LEV-01).
        require!(
            health_before.debt > 0 && health_before.debt >= health_before.collateral_value,
            ErrorCode::PositionNotLiquidatable
        );
        require!(full, ErrorCode::InvalidArgument);
        let available = position.collateral(asset);
        require!(
            collateral_debit > 0 && collateral_debit <= available,
            ErrorCode::InsufficientAmount
        );
        // The argument is the amount the caller priced and only a floor, so
        // collateral credited to the position first cannot make the write-off
        // revert; min_swap_output and min_reward_credit bound the outcome.
        let collateral_debit = available;
        let rates = health_before.rates()?;
        let collateral_credit = collateral_fee.unwind_credit(collateral_debit)?;
        let mut swap = if collateral_credit == 0 {
            None
        } else {
            Some(
                SwapRequest {
                    current_slot: slot,
                    current_unix_timestamp: now,
                    asset_in: asset.opposite(),
                    reserve_credit: collateral_credit,
                    protocol_fee_bps,
                }
                .prepare_ema_liquidation(self, scratch, reads)?,
            )
        };
        let output = swap.as_ref().map_or(0, |s| s.quote.amount_out);
        let reward_credit = u64::try_from(mul_div_u128(
            u128::from(debt_fee.unwind_credit(output)?),
            u128::from(rates.emergency_reward_bps),
            10_000,
        )?)
        .map_err(|_| ErrorCode::MarketMathOverflow)?;
        let reward_debit = debt_fee.effective_gross_for_credit(reward_credit)?;
        let budget = output.checked_sub(reward_debit).ok_or(ErrorCode::InsufficientAmount)?;
        let allocation = self.liquidation_debt_allocation(position, asset, position.shares(asset))?;
        let repayment = allocation.debt.min(budget);
        // The fee stays in the reserve vault, so its debit from the sale
        // output equals its credit and the surplus caps it directly.
        let fee = liquidation_fee(repayment, budget - repayment);
        // Junior absorbs first only what the collateral leaves unpaid at the
        // EMA price, with the caller reward. The collateral enters the pool at
        // that value, so the part of the write-off the reference curve's
        // impact adds is matched by the pool's inventory and shared pro rata.
        // Settlement deducts the protocol's share of the written-off interest
        // from this cap (Nemesis R3-LEV-01).
        let collateral_value = self.liquidation_value_at(asset, collateral_credit, &reads.current_risk(self)?)?;
        let junior_loss_cap = allocation
            .debt
            .saturating_add(reward_debit)
            .saturating_sub(collateral_value);
        let health_after = LiquidationHealth {
            collateral_value: self.liquidation_value_at(asset, 0, &reads.current_risk(self)?)?,
            debt: allocation.remaining_debt,
            maintenance_bps: position.maintenance(asset, 1)?,
        };
        let loss =
            LiquidationLossAllocation::quote(allocation.principal.min(allocation.debt), allocation.debt, repayment)?;
        let owner_debit = budget
            .checked_sub(repayment)
            .and_then(|v| v.checked_sub(fee))
            .ok_or(ErrorCode::BrokenInvariant)?;
        let policy = SwapCashPolicy::SettleLiquidation {
            debt_asset: asset,
            isolated: matches!(position, LiquidationPositionRef::Leverage(_)),
            full,
            shares: allocation.shares,
            principal_removed: allocation.principal,
            debt_reduced: allocation.debt,
            repayment,
            junior_loss_cap: Some(junior_loss_cap),
        };
        if let Some(swap) = &mut swap {
            swap.bind_liquidation(self, policy)?;
        }
        let reference = reads.current_risk(self)?;
        let quote = EmergencyLiquidationQuote {
            reference_price_e18: self.pessimistic_collateral_price_e18(asset.opposite(), &reference, false),
            reference_depth_nad: reference.settlement_depth_nad(),
            full,
            collateral_debit,
            collateral_credit,
            swap_output: output,
            repayment,
            shares_to_burn: allocation.shares,
            reward_credit,
            reward_debit,
            fee,
            owner_debit,
            owner_credit: debt_fee.unwind_credit(owner_debit)?,
            loss,
            health_before,
            health_after,
            rates,
        };
        Ok(PreparedEmergencyLiquidation {
            quote,
            swap,
            allocation,
            policy,
        })
    }

    pub(crate) fn apply_emergency_liquidation(
        &mut self,
        position: &mut LiquidationPositionMut<'_>,
        asset: MarketAsset,
        prepared: &mut PreparedEmergencyLiquidation,
        slot: u64,
        protocol_fee_bps: u16,
        split: ProtocolAuctionSplit,
    ) -> Result<(Option<crate::transitions::amm::FinalizedSwapState>, u64)> {
        let q = prepared.quote;
        require!(
            self.liquidation_debt_allocation(&position.as_ref(), asset, prepared.allocation.shares)?
                == prepared.allocation,
            ErrorCode::InvalidLiquidationSession
        );
        if let Some(swap) = &mut prepared.swap {
            let fee_credit = LeverageSwapFeeCredit::from_total_actual_credit(
                &swap.leverage_quote(),
                swap.quote.fee.claimable_fee_debit,
            )?;
            let state = swap.apply(self, prepared.policy, fee_credit, slot, protocol_fee_bps, split, None)?;
            self.apply_liquidation_position(
                position,
                asset,
                prepared.allocation,
                q.collateral_debit,
                q.full,
                q.loss.principal_repaid,
            )?;
            self.reconcile_liquidation_position(position, asset, prepared.allocation.remaining_debt)?;
            let protocol_paid = state.lifecycle.protocol_paid;
            Ok((Some(state), protocol_paid))
        } else {
            require!(q.full && q.swap_output == 0, ErrorCode::BrokenInvariant);
            let (loss, protocol_paid) =
                self.settle_flash_recovery(position, asset, prepared.allocation, q.collateral_debit, 0, true, slot)?;
            require!(loss == q.loss, ErrorCode::BrokenInvariant);
            Ok((None, protocol_paid))
        }
    }
}
