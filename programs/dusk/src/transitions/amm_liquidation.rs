use anchor_lang::prelude::*;

use crate::{
    constants::NAD,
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
    /// Symmetric collateral-price EMA (debt per collateral, NAD), not live spot.
    pub reference_price_nad: u64,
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
        // center target first, so the full-sale permission and the execution
        // quote read the same curve. Swap preparation repeats these
        // idempotently at the same slot.
        self.prepare_amm_for_swap(slot)?;
        self.advance_one_amm_controller_target(slot)?;
        // Copying the entire market for a reference read exhausted SBF heap,
        // so the permission quote and the execution quote share one reference
        // copy. They also share every repeated read: risk and the EMA curve.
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
        require!(health_before.emergency_allowed()?, ErrorCode::PositionNotLiquidatable);
        let available = position.collateral(asset);
        require!(
            collateral_debit > 0 && collateral_debit <= available,
            ErrorCode::InsufficientAmount
        );
        // A full sale clears the live collateral. The argument is the amount
        // the caller priced and only a floor, so collateral credited to the
        // position first cannot make the fallback revert; min_swap_output and
        // min_reward_credit bound the outcome.
        let collateral_debit = if full { available } else { collateral_debit };
        if full {
            // While the largest partial sale the close factor allows improves
            // health, the position is sold in partials.
            require!(
                health_before.debt >= health_before.collateral_value
                    || !self.emergency_close_factor_sale_improves(
                        position,
                        asset,
                        health_before,
                        collateral_fee,
                        eligibility_fee,
                        debt_fee,
                        now,
                        slot,
                        protocol_fee_bps,
                        scratch,
                        reads,
                    )?,
                ErrorCode::LiquidationRepayTooLarge
            );
        } else {
            require!(
                u128::from(collateral_debit) <= liquidation_close_factor_cap(u128::from(available)),
                ErrorCode::LiquidationRepayTooLarge
            );
        }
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
        let (allocation, repayment, fee) = if full {
            let allocation = self.liquidation_debt_allocation(position, asset, position.shares(asset))?;
            let repayment = allocation.debt.min(budget);
            // The fee stays in the reserve vault, so its debit from the sale
            // output equals its credit and the surplus caps it directly.
            (allocation, repayment, liquidation_fee(repayment, budget - repayment))
        } else {
            let (allocation, fee) = self.quote_emergency_partial_repayment(position, asset, budget)?;
            (allocation, allocation.debt, fee)
        };
        let remaining = available - collateral_debit;
        let health_after = LiquidationHealth {
            collateral_value: self.liquidation_value_at(
                asset,
                eligibility_fee.unwind_credit(remaining)?,
                &reads.current_risk(self)?,
            )?,
            debt: allocation.remaining_debt,
            maintenance_bps: position.maintenance(asset, remaining.max(1))?,
        };
        if !full {
            require!(
                health_before.improves(health_after)?,
                ErrorCode::LiquidationDoesNotImproveHealth
            );
        }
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
        };
        if let Some(swap) = &mut swap {
            swap.bind_liquidation(self, policy)?;
        }
        let reference = reads.current_risk(self)?;
        let quote = EmergencyLiquidationQuote {
            reference_price_nad: self.pessimistic_collateral_price_nad(asset.opposite(), &reference, false),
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

    /// Whether the largest partial sale the close factor allows improves
    /// health, priced as that partial would execute: the EMA reference curve's
    /// output with every swap fee, less the caller reward, repays the largest
    /// share burn it covers together with its fee. A sale too small to burn a
    /// share does not improve health. Its own SBF frame keeps this quote off
    /// the candidate's frame, which holds the prepared swap.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn emergency_close_factor_sale_improves(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        health_before: LiquidationHealth,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
        debt_fee: LeverageCollateralFee,
        now: i64,
        slot: u64,
        protocol_fee_bps: u16,
        scratch: &mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
    ) -> Result<bool> {
        let available = position.collateral(asset);
        let debit = u64::try_from(liquidation_close_factor_cap(u128::from(available)))
            .map_err(|_| ErrorCode::BrokenInvariant)?;
        let credit = collateral_fee.unwind_credit(debit)?;
        if credit == 0 {
            return Ok(false);
        }
        let rates = health_before.rates()?;
        let mut sale = || -> Result<LiquidationHealth> {
            let output = SwapRequest {
                current_slot: slot,
                current_unix_timestamp: now,
                asset_in: asset.opposite(),
                reserve_credit: credit,
                protocol_fee_bps,
            }
            .quote_ema_liquidation(self, scratch, reads)?
            .amount_out;
            let reward = u64::try_from(mul_div_u128(
                u128::from(debt_fee.unwind_credit(output)?),
                u128::from(rates.emergency_reward_bps),
                10_000,
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?;
            let budget = output
                .checked_sub(debt_fee.effective_gross_for_credit(reward)?)
                .ok_or(ErrorCode::InsufficientAmount)?;
            let (allocation, _) = self.quote_emergency_partial_repayment(position, asset, budget)?;
            let remaining = available - debit;
            Ok(LiquidationHealth {
                collateral_value: self.liquidation_value_at(
                    asset,
                    eligibility_fee.unwind_credit(remaining)?,
                    &reads.current_risk(self)?,
                )?,
                debt: allocation.remaining_debt,
                maintenance_bps: position.maintenance(asset, remaining)?,
            })
        };
        match sale() {
            Ok(after) => health_before.improves(after),
            Err(anchor_lang::error::Error::AnchorError(error))
                if [
                    ErrorCode::InsufficientAmount,
                    ErrorCode::InsufficientOutputAmount,
                    ErrorCode::AmountZero,
                ]
                .iter()
                .any(|code| error.error_code_number == u32::from(*code)) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    // The full-sale permission and actual AMM execution must use identical
    // integer share burns. This calculation does not materialize a swap,
    // allocate account clones, or mutate any state.
    pub(crate) fn quote_emergency_partial_repayment(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        budget: u64,
    ) -> Result<(LiquidationDebtAllocation, u64)> {
        let maximum = position
            .shares(asset)
            .checked_sub(1)
            .ok_or(ErrorCode::InsufficientDebt)?;
        // Unlike the canonical repayment routine, the search need not test
        // the share above this bound: it repays at least `budget` of
        // aggregate debt and its fee rounds up to at least one atom, so it
        // never fits (DUSK-103, closed by DUSK-053's fee rounding).
        let (mut low, mut high) = (
            0,
            maximum.min(mul_div_u128(
                u128::from(budget),
                u128::from(NAD),
                self.debt.borrow_index(asset),
            )?),
        );
        while low < high {
            let shares = low + (high - low).div_ceil(2);
            let allocation = self.liquidation_debt_allocation(position, asset, shares)?;
            let fee = liquidation_fee(allocation.debt, u64::MAX);
            if u128::from(allocation.debt) + u128::from(fee) <= u128::from(budget) {
                low = shares;
            } else {
                high = shares - 1;
            }
        }
        require_gt!(low, 0, ErrorCode::InsufficientAmount);
        let allocation = self.liquidation_debt_allocation(position, asset, low)?;
        Ok((allocation, liquidation_fee(allocation.debt, u64::MAX)))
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
            self.apply_liquidation_position(position, asset, prepared.allocation, q.collateral_debit, q.full)?;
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
