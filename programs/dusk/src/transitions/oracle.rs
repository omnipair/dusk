use crate::{
    errors::ErrorCode,
    math::op_gamm::BoundedOracleCurve,
    state::{Market, RuntimePricing},
};
use anchor_lang::prelude::*;

impl Market {
    /// Only a recorded loss (`at_loss`, also a relaunch) lowers the ceiling
    /// to the live tail. A neutral move (a swap, a recenter, a shape change,
    /// an LP or hLP share move) keeps it: an OP trade that dips the tail cuts
    /// recognized depth only while the dip lasts, since reads still take
    /// `min(ceiling, tail)`.
    pub(crate) fn checkpoint_oracle_risk_depth(&mut self, at_loss: bool) -> Result<()> {
        if self.oracle.policy.lambda_bps == 0 || !self.amm.initialized {
            return Ok(());
        }
        // A pool of only the locked minimum liquidity has no LPs to carry a
        // ceiling. Recording none lets the relaunch deposit's checkpoint take
        // the live tail, not one pumped on dust.
        if self.base_side.shares.srlp_supply <= crate::constants::MIN_LIQUIDITY {
            self.oracle.recognized_tail_liquidity = 0;
            self.oracle.recognized_ordinary_supply = 0;
            self.oracle_ceiling_loss = 0;
            return Ok(());
        }
        let ordinary = self
            .base_side
            .shares
            .srlp_supply
            .checked_sub(self.base_hlp_vault.srlp_shares)
            .and_then(|s| s.checked_sub(self.quote_hlp_vault.srlp_shares))
            .ok_or(ErrorCode::SupplyUnderflow)?;
        require!(ordinary > 0, ErrorCode::SupplyUnderflow);
        let current = self.amm.concentrated_curve_cache.tail_liquidity;
        let (recognized, loss_record) = if self.oracle.recognized_ordinary_supply == 0 {
            (current, 0)
        } else {
            // The ceiling and its loss record scale with the ordinary supply
            // they are held at; the denominator is nonzero here.
            let rescale = |value: u128| {
                if ordinary == self.oracle.recognized_ordinary_supply {
                    Ok(value)
                } else {
                    crate::math::mul_div_u128(value, ordinary as u128, self.oracle.recognized_ordinary_supply as u128)
                }
            };
            // A scaled tail too large for u128 falls back to `current`, and a
            // record too large to scale to zero: it then raises nothing.
            let scaled = rescale(self.oracle.recognized_tail_liquidity).unwrap_or(current);
            let record = rescale(self.oracle_ceiling_loss).unwrap_or(0);
            if at_loss {
                let kept = scaled.min(current);
                (kept, record.saturating_add(scaled - kept))
            } else {
                (scaled, record)
            }
        };
        self.oracle.recognized_tail_liquidity = recognized;
        self.oracle.recognized_ordinary_supply = ordinary;
        self.oracle_ceiling_loss = loss_record;
        Ok(())
    }

    pub(crate) fn recognized_oracle_depth(&self, native_total: u128) -> Result<u128> {
        if self.oracle.policy.lambda_bps == 0 || self.oracle.recognized_ordinary_supply == 0 {
            return Ok(native_total);
        }
        let tail = self.amm.concentrated_curve_cache.tail_liquidity;
        require!(tail > 0, ErrorCode::InsufficientLiquidity);
        crate::math::mul_div_u128(native_total, self.oracle.recognized_tail_liquidity.min(tail), tail)
    }

    /// Only debt-token repayment and collateral additions use this branch.
    /// It never authorizes a swap, collateral seizure or additional debt.
    pub(crate) fn oracle_price_unavailable(&self) -> bool {
        self.oracle.policy.lambda_bps > 0 && self.oracle.runtime.observation().is_err()
    }

    pub(crate) fn bind_optional_repayment_oracle(&mut self, accounts: &[AccountInfo], clock: &Clock) {
        if self.bind_oracle(accounts, clock).is_err() {
            self.oracle.runtime = RuntimePricing::default();
        }
    }

    pub(crate) fn update_for_debt_reduction(&mut self) -> Result<()> {
        if !self.oracle_price_unavailable() {
            return self.update();
        }
        self.assert_current_version()?;
        self.accrue_interest_to_slot(Clock::get()?.slot)
    }

    pub(crate) fn bind_hlp_recovery_oracle(&mut self, accounts: &[AccountInfo]) -> Result<()> {
        if self.curve_wiped() {
            self.bind_optional_repayment_oracle(accounts, &Clock::get()?);
            Ok(())
        } else {
            self.bind_current_oracle(accounts)
        }
    }

    pub(crate) fn bind_current_oracle(&mut self, accounts: &[AccountInfo]) -> Result<()> {
        if self.oracle.policy.lambda_bps == 0 {
            self.oracle.runtime = RuntimePricing::native();
            return Ok(());
        }
        self.bind_oracle(accounts, &Clock::get()?)
    }

    /// Authenticate a source observation for this invocation. A persisted
    /// observation is replay protection and event data, never authorization
    /// to execute a price-sensitive action without reading the feed again.
    pub fn bind_oracle(&mut self, accounts: &[AccountInfo], clock: &Clock) -> Result<()> {
        let policy = self.oracle.policy;
        if policy.lambda_bps == 0 {
            self.oracle.runtime = RuntimePricing::native();
            return Ok(());
        }
        policy.validate()?;
        let observation = policy.read(accounts, clock, self.base_side.asset_mint, self.quote_side.asset_mint)?;
        if self.awaits_first_liquidity() {
            // A reset retains locked receipts but needs a new launch price.
            policy.require_launch_resolution(accounts)?;
        }
        let previous = self.oracle.last_observation;
        observation.assert_not_before(previous, policy.format)?;
        let revision = if observation.price_e18 != previous.price_e18 {
            self.curve_revision
                .checked_add(1)
                .ok_or(ErrorCode::MarketMathOverflow)?
        } else {
            self.curve_revision
        };
        let runtime = RuntimePricing::bind(policy, observation);
        let mut amm = *self.amm;
        if revision != self.curve_revision && self.amm.initialized && !self.curve_wiped() {
            let curve = runtime.curve(self.curve_parameters()?, self.current_curve_center_price_e18()?, policy)?;
            let point = self.ordinary_curve_point_nad()?;
            let before = if previous.price_e18 > 0 {
                curve.historical_mark_nad(point, previous.price_e18)?
            } else {
                self.amm
                    .concentrated_curve_cache
                    .geometry()?
                    .spot_price_e18_prevalidated(point)?
            };
            let after = curve.spot_price_e18(point)?;
            // Attribute only the source move. Inventory, shares and debt do
            // not move; the same shape/coordinate serves both marks.
            amm.checkpoint_trade(&self.config.amm, before, after, clock.slot)?;
        }
        self.checkpoint_oracle_risk_depth(false)?;
        self.oracle.runtime = runtime;
        self.oracle.last_observation = observation;
        *self.amm = amm;
        if revision != self.curve_revision {
            self.amm.invalidate_deferred_controller_target();
            self.curve_revision = revision;
        }
        Ok(())
    }

    #[inline(always)]
    pub(crate) fn bounded_curve(&self) -> Result<Option<std::rc::Rc<BoundedOracleCurve>>> {
        if self.oracle.policy.lambda_bps == 0 {
            return Ok(None);
        }
        self.oracle
            .runtime
            .curve(
                self.curve_parameters()?,
                self.current_curve_center_price_e18()?,
                self.oracle.policy,
            )
            .map(Some)
    }
}
