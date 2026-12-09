use crate::{
    errors::ErrorCode,
    state::{ConcentratedCurveParameters, Market, MAX_CONCENTRATION_RAMP_STEP_SLOTS},
};
use anchor_lang::prelude::*;

impl Market {
    /// Swaps lazily attempt the announced ramp. An unfunded or unhealthy
    /// candidate remains unapplied; the existing market stays usable.
    /// Withdrawals and repayments never depend on successfully advancing it.
    ///
    /// `start` and `start_slot` hold the shape last applied and its position
    /// on the schedule. An attempt advances that position by at most
    /// `MAX_CONCENTRATION_RAMP_STEP_SLOTS`, so a ramp that was not attempted,
    /// or was held back by a guard, catches up in bounded steps that
    /// arbitrage can follow rather than repricing unchanged inventory in one
    /// jump. A ramp that falls behind completes after `end_slot`.
    pub(crate) fn advance_concentration_ramp(&mut self, slot: u64) -> Result<bool> {
        let ramp = self.amm.concentration_ramp;
        if !ramp.active || !self.amm.initialized || slot <= ramp.last_attempt_slot {
            return Ok(false);
        }
        // `last_attempt_slot >= start_slot`, so every step makes progress.
        let step_slot = slot.min(ramp.start_slot.saturating_add(MAX_CONCENTRATION_RAMP_STEP_SLOTS));
        let config = self.config;
        let amm = self.amm.clone();
        let oracle = self.oracle.clone();
        let base_side = self.base_side.clone();
        let quote_side = self.quote_side.clone();
        let risk = self.risk;
        let curve_revision = self.curve_revision;
        let risk_revision = self.risk_revision;
        let observation = self.last_marginal_observation_nad;
        let last_update_slot = self.last_update_slot;
        // A live mint pair supplies current admission fees. Other instructions
        // use a bound that remains valid even if a mutable fee changes.
        let bound_haircuts = self.oracle.runtime.ramp_fee_haircuts;
        let [base_bps, quote_bps] = bound_haircuts.unwrap_or(ramp.collateral_fee_haircut_bps);
        let mut refused_at_fallback_haircut = false;
        let attempt: Result<ConcentratedCurveParameters> = (|| {
            self.assert_parameter_execution_utilization()?;
            let funded_before = self.funded_reserve_value()?;
            let candidate = ramp.candidate(step_slot)?;
            self.config.amm.set_concentrated_curve_parameters(candidate)?;
            self.config.validate()?;
            if self.config.amm.is_cpmm() {
                self.release_protected_recenter_reserves()?;
            }
            self.apply_concentrated_curve_parameter_update(slot)?;
            require!(
                self.funded_reserve_value()? >= funded_before,
                ErrorCode::OperatorPolicyExceeded
            );
            let health = self.assert_market_health_with_fees(crate::transitions::LendingCollateralFees {
                base: crate::transitions::LeverageCollateralFee::from_haircut_bps(base_bps),
                quote: crate::transitions::LeverageCollateralFee::from_haircut_bps(quote_bps),
            });
            refused_at_fallback_haircut = health.is_err() && bound_haircuts.is_none();
            health?;
            Ok(candidate)
        })();
        let Ok(candidate) = attempt else {
            self.config = config;
            self.amm = amm;
            self.oracle = oracle;
            self.base_side = base_side;
            self.quote_side = quote_side;
            self.risk = risk;
            self.curve_revision = curve_revision;
            self.risk_revision = risk_revision;
            self.last_marginal_observation_nad = observation;
            self.last_update_slot = last_update_slot;
            // A later quote in this slot sees the same scheduled candidate.
            // Do not repeat its full guard work inside a composed operation.
            // A health refusal at the fallback haircut leaves the slot to an
            // operation with the live mint fees, or ramps would advance only
            // in slots a swap opens (Nemesis R2-AMM-04).
            if !refused_at_fallback_haircut {
                self.amm.concentration_ramp.last_attempt_slot = slot;
            }
            return Ok(false);
        };
        let applied = &mut self.amm.concentration_ramp;
        applied.last_attempt_slot = slot;
        if step_slot >= ramp.end_slot {
            applied.active = false;
        } else {
            // Continue from the applied shape over the remaining schedule.
            applied.start = candidate;
            applied.start_slot = step_slot;
        }
        Ok(true)
    }
}
