use super::*;
use crate::{constants::*, math::*, state::*};

impl Debt {
    pub fn global_health_contribution(&self, debt_asset: MarketAsset) -> HealthContribution {
        match debt_asset {
            MarketAsset::Base => HealthContribution {
                collateral: self.global_health_quote_contribution_for_base_debt,
                value_nad: self.global_health_quote_value_for_base_debt_nad,
            },
            MarketAsset::Quote => HealthContribution {
                collateral: self.global_health_base_contribution_for_quote_debt,
                value_nad: self.global_health_base_value_for_quote_debt_nad,
            },
        }
    }

    pub fn debt_to_shares(amount: u64, borrow_index_nad: u128) -> Result<u128> {
        require!(amount > 0, ErrorCode::AmountZero);
        ceil_div(
            (amount as u128)
                .checked_mul(NAD as u128)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            borrow_index_nad,
        )
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    pub fn shares_to_debt(shares: u128, borrow_index_nad: u128) -> Result<u128> {
        if shares == 0 {
            return Ok(0);
        }
        shares
            .checked_mul(borrow_index_nad)
            .and_then(|value| value.checked_div(NAD as u128))
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    /// Returns the maximum share burn whose canonical aggregate debt delta is
    /// no greater than `max_repay_amount`.
    ///
    /// Debt is stored as one aggregate share bucket while positions own subsets
    /// of those shares. Therefore the only split-resistant cash charge is:
    ///
    /// `floor(aggregate_before * index) - floor(aggregate_after * index)`.
    ///
    /// Selecting shares with a ceil conversion and charging the caller's input
    /// can erase up to one indexed share of debt on every split repayment. The
    /// floor candidate below, plus the only possible adjacent candidate, makes
    /// the aggregate delta telescope exactly across any split sequence.
    pub fn repayment_for_max(
        position_shares: u128,
        aggregate_shares: u128,
        borrow_index_nad: u128,
        max_repay_amount: u64,
    ) -> Result<DebtRepaymentQuote> {
        require!(max_repay_amount > 0, ErrorCode::AmountZero);
        require!(borrow_index_nad >= NAD as u128, ErrorCode::DebtShareDivisionOverflow);
        require!(position_shares > 0, ErrorCode::InsufficientDebt);
        require_gte!(aggregate_shares, position_shares, ErrorCode::DebtShareMathOverflow);

        let aggregate_debt_before = Self::shares_to_debt(aggregate_shares, borrow_index_nad)?;
        let position_debt_before = Self::shares_to_debt(position_shares, borrow_index_nad)?;
        require!(position_debt_before > 0, ErrorCode::InsufficientDebt);

        let mut shares_to_burn = (max_repay_amount as u128)
            .checked_mul(NAD as u128)
            .and_then(|value| value.checked_div(borrow_index_nad))
            .ok_or(ErrorCode::DebtShareMathOverflow)?
            .min(position_shares);

        // Aggregate floor phases can make one additional share fit the same
        // raw-token maximum. Since index >= 1.0, no second adjacent share can
        // fit once the mathematical floor candidate has been tested.
        if shares_to_burn < position_shares {
            let adjacent = shares_to_burn.checked_add(1).ok_or(ErrorCode::DebtShareMathOverflow)?;
            let adjacent_delta = aggregate_debt_before
                .checked_sub(Self::shares_to_debt(
                    aggregate_shares
                        .checked_sub(adjacent)
                        .ok_or(ErrorCode::DebtShareMathOverflow)?,
                    borrow_index_nad,
                )?)
                .ok_or(ErrorCode::DebtMathOverflow)?;
            if adjacent_delta <= max_repay_amount as u128 {
                shares_to_burn = adjacent;
            }
        }
        require!(shares_to_burn > 0, ErrorCode::DebtShareDivisionOverflow);

        let aggregate_debt_after = Self::shares_to_debt(
            aggregate_shares
                .checked_sub(shares_to_burn)
                .ok_or(ErrorCode::DebtShareMathOverflow)?,
            borrow_index_nad,
        )?;
        let position_debt_after = Self::shares_to_debt(
            position_shares
                .checked_sub(shares_to_burn)
                .ok_or(ErrorCode::DebtShareMathOverflow)?,
            borrow_index_nad,
        )?;
        let cash_repaid = aggregate_debt_before
            .checked_sub(aggregate_debt_after)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        require!(
            cash_repaid > 0 && cash_repaid <= max_repay_amount as u128,
            ErrorCode::DebtMathOverflow
        );
        let position_debt_reduced = position_debt_before
            .checked_sub(position_debt_after)
            .ok_or(ErrorCode::DebtMathOverflow)?;

        Ok(DebtRepaymentQuote {
            shares_to_burn,
            cash_repaid: u64::try_from(cash_repaid).map_err(|_| ErrorCode::DebtMathOverflow)?,
            position_debt_reduced: u64::try_from(position_debt_reduced).map_err(|_| ErrorCode::DebtMathOverflow)?,
            remaining_position_debt: u64::try_from(position_debt_after).map_err(|_| ErrorCode::DebtMathOverflow)?,
        })
    }

    pub fn aggregate_debt_reduction_for_shares(
        aggregate_shares: u128,
        shares_to_burn: u128,
        borrow_index_nad: u128,
    ) -> Result<u64> {
        require!(shares_to_burn > 0, ErrorCode::DebtShareDivisionOverflow);
        require_gte!(aggregate_shares, shares_to_burn, ErrorCode::DebtShareMathOverflow);
        let debt_before = Self::shares_to_debt(aggregate_shares, borrow_index_nad)?;
        let debt_after = Self::shares_to_debt(
            aggregate_shares
                .checked_sub(shares_to_burn)
                .ok_or(ErrorCode::DebtShareMathOverflow)?,
            borrow_index_nad,
        )?;
        u64::try_from(debt_before.checked_sub(debt_after).ok_or(ErrorCode::DebtMathOverflow)?)
            .map_err(|_| ErrorCode::DebtMathOverflow.into())
    }

    pub fn isolated_repayment_for_max(
        &self,
        asset: MarketAsset,
        position_shares: u128,
        max_repay_amount: u64,
    ) -> Result<DebtRepaymentQuote> {
        let aggregate_shares = match asset {
            MarketAsset::Base => self.isolated_base_shares,
            MarketAsset::Quote => self.isolated_quote_shares,
        };
        Self::repayment_for_max(
            position_shares,
            aggregate_shares,
            self.borrow_index(asset),
            max_repay_amount,
        )
    }

    /// Outstanding fixed plus isolated principal on one side.
    pub(crate) fn principal(&self, asset: MarketAsset) -> u64 {
        match asset {
            MarketAsset::Base => self.fixed_base_principal.saturating_add(self.isolated_base_principal),
            MarketAsset::Quote => self.fixed_quote_principal.saturating_add(self.isolated_quote_principal),
        }
    }

    /// Move the slot's starting principal with a principal change that raises
    /// no cash from outside (a borrow, or a repayment from the position's own
    /// sale), so the leverage reference takes only external repayments off
    /// cash and an in-slot borrow cannot cancel one (Nemesis R3-LEV-02,
    /// R4-LEV-03).
    pub(crate) fn shift_slot_principal(&mut self, asset: MarketAsset, before: u64, after: u64) {
        let slot_principal = match asset {
            MarketAsset::Base => &mut self.slot_base_principal,
            MarketAsset::Quote => &mut self.slot_quote_principal,
        };
        *slot_principal = slot_principal
            .saturating_add(after.saturating_sub(before))
            .saturating_sub(before.saturating_sub(after));
    }

    /// Increase tracked margin principal when new fixed margin debt is taken on.
    pub fn add_margin_principal(&mut self, asset: MarketAsset, amount: u64) -> Result<()> {
        let principal = match asset {
            MarketAsset::Base => &mut self.fixed_base_principal,
            MarketAsset::Quote => &mut self.fixed_quote_principal,
        };
        *principal = principal.checked_add(amount).ok_or(ErrorCode::DebtMathOverflow)?;
        self.shift_slot_principal(asset, 0, amount);
        Ok(())
    }

    pub fn add_isolated_debt(&mut self, asset: MarketAsset, amount: u64) -> Result<u128> {
        let borrow_index_nad = self.borrow_index(asset);
        let shares = Self::debt_to_shares(amount, borrow_index_nad)?;
        let (aggregate_shares, principal) = match asset {
            MarketAsset::Base => (&mut self.isolated_base_shares, &mut self.isolated_base_principal),
            MarketAsset::Quote => (&mut self.isolated_quote_shares, &mut self.isolated_quote_principal),
        };
        let next_aggregate_shares = aggregate_shares
            .checked_add(shares)
            .ok_or(ErrorCode::DebtShareMathOverflow)?;
        let next_principal = principal.checked_add(amount).ok_or(ErrorCode::DebtMathOverflow)?;
        require_gte!(
            u64::MAX as u128,
            Self::shares_to_debt(next_aggregate_shares, borrow_index_nad)?,
            ErrorCode::DebtMathOverflow
        );
        *aggregate_shares = next_aggregate_shares;
        *principal = next_principal;
        Ok(shares)
    }

    pub fn isolated_debt(&self, asset: MarketAsset) -> Result<u128> {
        let (shares, index) = match asset {
            MarketAsset::Base => (self.isolated_base_shares, self.base_borrow_index_nad),
            MarketAsset::Quote => (self.isolated_quote_shares, self.quote_borrow_index_nad),
        };
        Self::shares_to_debt(shares, index)
    }

    pub fn borrow_index(&self, asset: MarketAsset) -> u128 {
        match asset {
            MarketAsset::Base => self.base_borrow_index_nad,
            MarketAsset::Quote => self.quote_borrow_index_nad,
        }
    }

    pub fn clear_isolated_debt(
        &mut self,
        asset: MarketAsset,
        position_shares: &mut u128,
        position_principal: &mut u128,
        max_repay_amount: u64,
    ) -> Result<DebtClearance> {
        let clearance =
            self.isolated_clearance_for_max(asset, *position_shares, *position_principal, max_repay_amount)?;
        let remaining_shares = position_shares
            .checked_sub(clearance.shares_burned)
            .ok_or(ErrorCode::DebtShareMathOverflow)?;
        let (aggregate_shares, aggregate_principal) = match asset {
            MarketAsset::Base => (&mut self.isolated_base_shares, &mut self.isolated_base_principal),
            MarketAsset::Quote => (&mut self.isolated_quote_shares, &mut self.isolated_quote_principal),
        };
        *position_shares = remaining_shares;
        *aggregate_shares = aggregate_shares
            .checked_sub(clearance.shares_burned)
            .ok_or(ErrorCode::DebtShareMathOverflow)?;
        *position_principal = position_principal
            .checked_sub(clearance.position_principal_reduced as u128)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        *aggregate_principal = aggregate_principal
            .checked_sub(clearance.position_principal_reduced)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        if *position_shares == 0 {
            require_eq!(*position_principal, 0, ErrorCode::BrokenInvariant);
            *position_principal = 0;
        }
        if *aggregate_shares == 0 {
            require_eq!(*aggregate_principal, 0, ErrorCode::BrokenInvariant);
            *aggregate_principal = 0;
        }
        Ok(clearance)
    }

    pub(crate) fn isolated_clearance_for_max(
        &self,
        asset: MarketAsset,
        position_shares: u128,
        position_principal: u128,
        max_repay_amount: u64,
    ) -> Result<DebtClearance> {
        let repayment = self.isolated_repayment_for_max(asset, position_shares, max_repay_amount)?;
        let borrow_index_nad = self.borrow_index(asset);
        let position_debt = Self::shares_to_debt(position_shares, borrow_index_nad)?;
        let aggregate_shares = match asset {
            MarketAsset::Base => self.isolated_base_shares,
            MarketAsset::Quote => self.isolated_quote_shares,
        };
        let aggregate_principal = match asset {
            MarketAsset::Base => self.isolated_base_principal,
            MarketAsset::Quote => self.isolated_quote_principal,
        };
        let position_principal_raw = u64::try_from(position_principal).map_err(|_| ErrorCode::DebtMathOverflow)?;
        require_gte!(aggregate_principal, position_principal_raw, ErrorCode::DebtMathOverflow);
        let (position_principal_reduced, _) = crate::math::realized_interest_split(
            repayment.position_debt_reduced,
            position_debt,
            position_principal.min(position_debt),
        )?;
        let aggregate_debt_before = Self::shares_to_debt(aggregate_shares, borrow_index_nad)?;
        let aggregate_debt_after = aggregate_debt_before
            .checked_sub(repayment.cash_repaid as u128)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let aggregate_principal_after = aggregate_principal
            .checked_sub(position_principal_reduced)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let aggregate_interest_before = aggregate_debt_before
            .checked_sub(u128::from(aggregate_principal).min(aggregate_debt_before))
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let aggregate_interest_after = aggregate_debt_after
            .checked_sub(u128::from(aggregate_principal_after).min(aggregate_debt_after))
            .ok_or(ErrorCode::DebtMathOverflow)?;
        // Only a positive reduction in the exact aggregate unrealized-interest
        // coordinate leaves executable principal unchanged. A one-atom floor
        // phase may instead increase that coordinate; classify that atom as
        // principal so split repayments keep the curve delta conservative.
        require!(
            aggregate_interest_after
                <= aggregate_interest_before
                    .checked_add(1)
                    .ok_or(ErrorCode::DebtMathOverflow)?,
            ErrorCode::BrokenInvariant
        );
        let interest_paid = u64::try_from(aggregate_interest_before.saturating_sub(aggregate_interest_after))
            .map_err(|_| ErrorCode::DebtMathOverflow)?;
        let principal_paid = repayment
            .cash_repaid
            .checked_sub(interest_paid)
            .ok_or(ErrorCode::DebtMathOverflow)?;

        Ok(DebtClearance {
            shares_burned: repayment.shares_to_burn,
            cash_repaid: repayment.cash_repaid,
            debt_reduced: repayment.position_debt_reduced,
            aggregate_debt_reduced: repayment.cash_repaid,
            principal_paid,
            interest_paid,
            remaining_debt: repayment.remaining_position_debt,
            position_principal_reduced,
        })
    }

    pub fn fixed_base_debt(&self) -> Result<u128> {
        Self::shares_to_debt(self.fixed_base_shares, self.base_borrow_index_nad)
    }

    pub fn fixed_quote_debt(&self) -> Result<u128> {
        Self::shares_to_debt(self.fixed_quote_shares, self.quote_borrow_index_nad)
    }

    pub fn fixed_debt_increase_for_shares(&self, asset: MarketAsset, shares_added: u128) -> Result<u64> {
        let (shares_before, index_nad) = match asset {
            MarketAsset::Base => (self.fixed_base_shares, self.base_borrow_index_nad),
            MarketAsset::Quote => (self.fixed_quote_shares, self.quote_borrow_index_nad),
        };
        let debt_before = Self::shares_to_debt(shares_before, index_nad)?;
        let debt_after = Self::shares_to_debt(
            shares_before
                .checked_add(shares_added)
                .ok_or(ErrorCode::DebtShareMathOverflow)?,
            index_nad,
        )?;
        u64::try_from(debt_after.checked_sub(debt_before).ok_or(ErrorCode::DebtMathOverflow)?)
            .map_err(|_| ErrorCode::DebtMathOverflow.into())
    }

    pub fn fixed_debt_reduction_for_shares(&self, asset: MarketAsset, shares_burned: u128) -> Result<u64> {
        let (shares_before, index_nad) = match asset {
            MarketAsset::Base => (self.fixed_base_shares, self.base_borrow_index_nad),
            MarketAsset::Quote => (self.fixed_quote_shares, self.quote_borrow_index_nad),
        };
        Self::aggregate_debt_reduction_for_shares(shares_before, shares_burned, index_nad)
    }
}

impl DebtReceipt {
    pub(crate) fn from_market(
        market: &Market,
        borrow_position: &BorrowPosition,
        debt_delta: i128,
        cash_repaid: u64,
        interest_paid: u64,
        health: &MarketHealth,
    ) -> Result<Self> {
        Ok(Self {
            debt_delta,
            cash_repaid,
            protocol_paid: 0,
            interest_paid,
            fixed_base_debt: market.debt.fixed_base_debt()?,
            fixed_quote_debt: market.debt.fixed_quote_debt()?,
            global_health_base_contribution_for_quote_debt: borrow_position
                .global_health_base_contribution_for_quote_debt,
            global_health_quote_contribution_for_base_debt: borrow_position
                .global_health_quote_contribution_for_base_debt,
            base_liquidation_cf_bps: borrow_position.base_liquidation_cf_bps,
            quote_liquidation_cf_bps: borrow_position.quote_liquidation_cf_bps,
            base_debt_health_bps: health.base_debt_health_bps,
            quote_debt_health_bps: health.quote_debt_health_bps,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebtClearance {
    pub shares_burned: u128,
    /// Cash actually accepted for this clearance. This is the canonical
    /// aggregate debt delta, not the caller's maximum input.
    pub cash_repaid: u64,
    pub debt_reduced: u64,
    pub aggregate_debt_reduced: u64,
    pub principal_paid: u64,
    pub interest_paid: u64,
    pub remaining_debt: u64,
    pub(crate) position_principal_reduced: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebtRepaymentQuote {
    pub shares_to_burn: u128,
    pub cash_repaid: u64,
    pub position_debt_reduced: u64,
    pub remaining_position_debt: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebtWriteoff {
    pub shares_written_off: u128,
    pub debt_written_off: u64,
    pub aggregate_debt_written_off: u64,
    pub principal_written_off: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DebtReceipt {
    pub debt_delta: i128,
    pub cash_repaid: u64,
    /// Protocol share of `interest_paid`, moved to `protocol_pending`.
    pub protocol_paid: u64,
    pub interest_paid: u64,
    pub fixed_base_debt: u128,
    pub fixed_quote_debt: u128,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub base_liquidation_cf_bps: u16,
    pub quote_liquidation_cf_bps: u16,
    pub base_debt_health_bps: u64,
    pub quote_debt_health_bps: u64,
}

#[cfg(test)]
include!("../../tests/support/lending_debt.rs");

#[cfg(test)]
mod tests {
    include!("../../tests/transitions/lending_debt.rs");
}
