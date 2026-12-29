use crate::{
    constants::BPS_DENOMINATOR,
    errors::ErrorCode,
    math::{
        borrow_controller::{coverage_signal_nad, RiskRateInput},
        mul_div_ceil_u128, mul_div_u128, Price, Rounding,
    },
    state::{Market, MarketAsset},
    transitions::lending::total_cash_backed_borrowed,
};
use anchor_lang::prelude::*;

impl Market {
    /// A frozen hLP vault with outstanding funding debt has a recorded loss
    /// that the terminal waterfall has not realized yet.
    fn frozen_hlp_debt_outstanding(&self) -> bool {
        (self.hlp_frozen(MarketAsset::Base) && self.base_hlp_vault.debt_shares > 0)
            || (self.hlp_frozen(MarketAsset::Quote) && self.quote_hlp_vault.debt_shares > 0)
    }

    /// Checkpoint the outstanding tickets' loss restriction at this transition.
    pub(crate) fn sync_junior_restriction(&mut self, slot: u64) -> Result<()> {
        // Use the last committed symmetric marks for the persistent clock.
        // Oracle-independent instructions may also realize or clear this loss.
        let active = if self.tranches.queued_receipts > 0 {
            self.junior_conversion_blocked(None)?
        } else {
            self.frozen_hlp_debt_outstanding()
        };
        let tranches = &mut self.tranches;
        match (active, tranches.restricted_since) {
            (true, 0) => tranches.restricted_since = slot.checked_add(1).ok_or(ErrorCode::MarketMathOverflow)?,
            (false, since) if since > 0 => {
                tranches.restricted_slots = tranches.restricted_slots_at(slot)?;
                tranches.restricted_since = 0;
            }
            _ => {}
        }
        Ok(())
    }

    /// Junior exit conversion would hand a holder senior receipts ahead of a
    /// loss: an open flash recovery, a frozen vault with funding debt, or a
    /// vault the terminal close would accept (EMA collateral no longer
    /// covering its debt).
    pub(crate) fn junior_conversion_blocked(&mut self, observation: Option<(u64, &[AccountInfo])>) -> Result<bool> {
        if self.base_side.reserves.flash_receivable > 0
            || self.quote_side.reserves.flash_receivable > 0
            || self.base_hlp_vault.flash_collateral_debit > 0
            || self.quote_hlp_vault.flash_collateral_debit > 0
            || self.frozen_hlp_debt_outstanding()
        {
            return Ok(true);
        }
        let mut slot = observation.map(|(slot, _)| slot);
        let mut oracle_accounts = observation.map(|(_, accounts)| accounts);
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let vault = match target {
                MarketAsset::Base => self.base_hlp_vault,
                MarketAsset::Quote => self.quote_hlp_vault,
            };
            if vault.hlp_supply > 0 && vault.srlp_shares > 0 && vault.debt_shares > 0 {
                // Both vaults use the same report. A wiped curve uses its last risk marks.
                // Without a usable report (an outage, a wide confidence
                // band) judge at the committed marks, as the recorded
                // restriction does, so an outage cannot lapse an exit window. A
                // failed bind writes nothing. A missing or unauthenticated
                // account is the caller's to correct, so it still reverts.
                if let Some(accounts) = oracle_accounts.take() {
                    if !self.curve_wiped() {
                        if let Err(error) = self.bind_current_oracle(accounts) {
                            let caller_error = matches!(&error, anchor_lang::error::Error::AnchorError(e)
                                if e.error_code_number == u32::from(ErrorCode::OracleAccountMissing)
                                    || e.error_code_number == u32::from(ErrorCode::OracleAuthenticationFailed));
                            if caller_error {
                                return Err(error);
                            }
                            slot = None;
                        }
                    }
                }
                let (_, _, value, debt) = self.hlp_terminal_marks(target, slot)?;
                if debt >= value {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Direct Token-2022 burns donate future ownership to the permanent seed.
    /// They cannot recreate the sender's abandoned, uncheckpointed interest.
    pub fn reconcile_junior_receipts(&mut self, live_mint_supply: u64) -> Result<()> {
        let expected = self
            .tranches
            .junior_receipt_supply
            .checked_sub(self.tranches.permanent_receipts)
            .and_then(|v| v.checked_sub(self.tranches.queued_receipts))
            .ok_or(ErrorCode::BrokenInvariant)?;
        require_gte!(expected, live_mint_supply, ErrorCode::InvalidArgument);
        if expected != live_mint_supply {
            self.checkpoint_junior_seed()?;
            self.tranches.permanent_receipts = self
                .tranches
                .permanent_receipts
                .checked_add(expected - live_mint_supply)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        }
        Ok(())
    }

    /// Redeem a hollow generation's residual common shares at the ordinary
    /// withdrawal price (see `TrancheCapital::archivable`). The old mint's
    /// final growth indexes preserve the asset claims.
    ///
    /// The residual leaves first-loss without the junior exit notice, so it is
    /// redeemed only when a queued junior exit could convert too (no pending
    /// hLP loss), and only while spot is within `settlement_divergence_bps` of
    /// the symmetric EMA: the payout takes the pool's current reserve mix, and
    /// anyone may call this. `prefix` as in `remove_liquidity_with`.
    pub fn settle_junior_archive_residual_with(
        &mut self,
        observation: Option<(u64, &[AccountInfo])>,
        prefix: bool,
    ) -> Result<u64> {
        require!(
            self.tranches.archivable(self.base_side.shares.srlp_supply)?,
            ErrorCode::InvalidArgument
        );
        let residual = self.tranches.junior_reserve_shares;
        let receipts = self.tranches.junior_receipt_supply;
        if residual == 0 {
            return Ok(0);
        }
        require!(
            !self.junior_conversion_blocked(observation)?,
            ErrorCode::HlpSettlementUnavailable
        );
        if !self.curve_wiped() {
            let spot = self
                .current_concentrated_spot_price_e18()?
                .ok_or(ErrorCode::BrokenInvariant)?;
            let ema = self.current_risk()?.base_price_ema_e18;
            // `|spot - ema| * 10_000 <= ema * bps`, exact without a wide product.
            require!(
                spot.abs_diff(ema)
                    <= mul_div_u128(
                        ema,
                        u128::from(self.config.settlement_divergence_bps),
                        u128::from(BPS_DENOMINATOR)
                    )?,
                ErrorCode::InvalidSettlementPrice
            );
        }
        self.checkpoint_junior_seed()?;
        self.base_side.carry_forward_swap_fees()?;
        self.quote_side.carry_forward_swap_fees()?;
        self.tranches.junior_reserve_shares = 0;
        self.tranches.overburned_loss_value = 0;
        let redemption = self.remove_liquidity_with(residual, prefix)?;
        for (side, amount) in [
            (&mut self.base_side, redemption.base_amount_out),
            (&mut self.quote_side, redemption.quote_amount_out),
        ] {
            let fees = &mut side.fees;
            let (growth, remainder) = crate::math::distribute_growth_q64(amount, receipts, fees.junior.swap_remainder)?;
            fees.junior.swap_growth_q64 = fees
                .junior
                .swap_growth_q64
                .checked_add(growth)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            fees.junior.swap_remainder = remainder;
            fees.swap_fee_liability = fees
                .swap_fee_liability
                .checked_add(amount)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            fees.swap_fee_custody_balance = fees
                .swap_fee_custody_balance
                .checked_add(amount)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            fees.assert_backed()?;
        }
        Ok(residual)
    }

    pub fn checkpoint_junior_seed(&mut self) -> Result<()> {
        self.base_side.fees.junior.checkpoint_seed(&self.tranches)?;
        self.quote_side.fees.junior.checkpoint_seed(&self.tranches)
    }

    pub fn synchronize_tranche_income(&mut self) {
        self.base_side.fees.junior.synchronize(&self.tranches);
        self.quote_side.fees.junior.synchronize(&self.tranches);
    }

    /// The reserve/debt settlement has already removed this funded loss.
    /// Burn junior's common reserve units to preserve senior units and value.
    /// Once junior is wiped, `TrancheIncome::allocate` routes junior-lane
    /// interest to the seed, so the wiped generation's index stops on its own.
    /// The part of `loss` beyond LP capital is first recorded as the asset's
    /// interest deficit, leaving `curve_reserve` at zero; capital absorbs
    /// the rest. Credited claims are untouched.
    pub fn absorb_funded_credit_loss(&mut self, asset: MarketAsset, loss: u64) -> Result<()> {
        let side = self.side_mut(asset);
        let unabsorbed = side.unrecorded_interest_deficit()?;
        side.fees.ledger.deficit = side
            .fees
            .ledger
            .deficit
            .checked_add(unabsorbed)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let loss = u128::from(loss).saturating_sub(unabsorbed) as u64;
        if loss == 0 || self.tranches.junior_reserve_shares == 0 {
            return Ok(());
        }
        self.checkpoint_junior_seed()?;
        let normalized = self.normalize_amount(loss as u128, self.side(asset).asset_decimals)?;
        // The loss and the funded pool it is absorbed from are valued at the
        // symmetric risk EMA, which also prices eligibility and the emergency
        // junior cap, then the center EMA, then the launch price. The center
        // EMA follows the operator's controller half-life (up to 12 hours),
        // so valuing a loss at it during a sharp move would let senior carry
        // part of a loss junior could cover.
        let mark = if self.risk.base_price_ema_e18 > 0 {
            self.risk.base_price_ema_e18
        } else if self.amm.price_ema_e18 > 0 {
            self.amm.price_ema_e18
        } else {
            self.amm.launch_reference_price_e18
        };
        let value = if asset == MarketAsset::Base {
            Price::value_at(normalized, mark, Rounding::Down)?
        } else {
            normalized
        };
        let before = self
            .funded_reserve_value_at(mark)?
            .checked_add(value)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let mut supply = self.base_side.shares.srlp_supply;
        self.tranches.absorb_loss(before, value, &mut supply)?;
        self.base_side.shares.srlp_supply = supply;
        self.quote_side.shares.srlp_supply = supply;
        self.synchronize_tranche_income();
        Ok(())
    }

    /// Maximum ordinary cash draw. Risk pricing is market-driven, so executable
    /// cash rather than a utilization admission cap bounds a new loan.
    pub fn borrow_cash_headroom(&self, asset: MarketAsset) -> Result<u64> {
        Ok(self.side(asset).reserves.cash_reserve)
    }

    /// Consolidated borrower exposure, including opposite-vault hLP funding.
    pub fn covered_debt(&self, asset: MarketAsset) -> Result<u128> {
        total_cash_backed_borrowed(self, asset, self.debt.borrow_index(asset))?
            .checked_add(self.hlp_funding_debt(asset)?)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    /// Quote-denominated LP principal backing (`curve_reserve` of both assets)
    /// at the center EMA mark. Credited interest belongs to holders and is
    /// excluded.
    pub fn funded_reserve_value(&self) -> Result<u128> {
        let mark = if self.amm.price_ema_e18 > 0 {
            self.amm.price_ema_e18
        } else {
            self.risk.base_price_ema_e18
        };
        let mark = if mark == 0 {
            self.amm.launch_reference_price_e18
        } else {
            mark
        };
        self.funded_reserve_value_at(mark)
    }

    fn funded_reserve_value_at(&self, mark: u128) -> Result<u128> {
        require!(mark > 0, ErrorCode::InvalidSettlementPrice);
        let mut values = [0_u128; 2];
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let side = self.side(asset);
            values[asset.code() as usize] =
                self.normalize_amount(u128::from(side.curve_reserve()?), side.asset_decimals)?;
        }
        Price::value_at(values[0], mark, Rounding::Down)?
            .checked_add(values[1])
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    /// Freeze both utilization inputs and the single junior/debt coverage factor
    /// before either debt index changes. No debt on an asset holds its APR.
    pub fn tranche_rate_inputs(&self) -> Result<[RiskRateInput; 2]> {
        let mut debts = [0; 2];
        let mut inputs = [RiskRateInput::default(); 2];
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let i = asset.code() as usize;
            debts[i] = self.covered_debt(asset)?;
            let public = debts[i]
                .checked_sub(self.hlp_funding_debt(asset)?)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            // Round only the controller input upward. Display and governance
            // keep their existing floor, including exact execution thresholds.
            if public > 0 {
                let supplied = public
                    .checked_add(u128::from(self.side(asset).reserves.cash_reserve))
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                inputs[i].utilization_bps = mul_div_ceil_u128(public, u128::from(BPS_DENOMINATOR), supplied)? as u64;
            }
        }
        if self.tranches.junior_reserve_shares == 0 {
            for i in 0..2 {
                inputs[i].signal_nad = if debts[i] == 0 { None } else { Some(0) };
            }
            return Ok(inputs);
        }
        if debts == [0, 0] {
            return Ok(inputs);
        }
        let mark = if self.amm.price_ema_e18 > 0 {
            self.amm.price_ema_e18
        } else {
            self.risk.base_price_ema_e18
        };
        let mark = if mark == 0 {
            self.amm.launch_reference_price_e18
        } else {
            mark
        };
        require!(mark > 0, ErrorCode::InvalidSettlementPrice);
        let base_debt = self.normalize_amount(debts[0], self.base_side.asset_decimals)?;
        let quote_debt = self.normalize_amount(debts[1], self.quote_side.asset_decimals)?;
        let total_debt_value = Price::value_at(base_debt, mark, Rounding::Up)?
            .checked_add(quote_debt)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let junior_value = self
            .tranches
            .junior_value(self.funded_reserve_value()?, self.base_side.shares.srlp_supply)?;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let i = asset.code() as usize;
            if debts[i] > 0 {
                inputs[i].signal_nad = coverage_signal_nad(junior_value, total_debt_value, inputs[i].utilization_bps)?;
            }
        }
        Ok(inputs)
    }
}

#[cfg(test)]
mod tests {
    include!("../../tests/transitions/tranches/market.rs");
}
