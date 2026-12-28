//! Publication of interest credited to an hLP vault at accrual.
use super::*;

impl HlpVault {
    // A first deposit has no receipts yet. Its whole credit waits for mint.
    // With burned receipts, round the live entitlement down once. The
    // complement is due to the protocol, including that division's remainder.
    pub(super) fn split_hlp_leftover(&self, gross: u64) -> Result<(u64, u64)> {
        let principal = self.principal_supply()?;
        if gross == 0 || self.hlp_supply == principal {
            return Ok((gross, 0));
        }
        let holders = u64::try_from(mul_div_u128(gross.into(), self.hlp_supply.into(), principal.into())?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?;
        Ok((holders, gross.checked_sub(holders).ok_or(ErrorCode::BrokenInvariant)?))
    }

    /// Credit interest to this vault's holder index, or hold it as
    /// unallocated while the vault has no hLP supply.
    pub(crate) fn publish_new_interest(&mut self, asset: MarketAsset, amount: u64) -> Result<()> {
        let (unallocated, index, carry) = match asset {
            MarketAsset::Base => (
                &mut self.unallocated_base_interest_amount,
                &mut self.base_interest_growth_index_q64,
                &mut self.base_interest_growth_remainder_scaled,
            ),
            MarketAsset::Quote => (
                &mut self.unallocated_quote_interest_amount,
                &mut self.quote_interest_growth_index_q64,
                &mut self.quote_interest_growth_remainder_scaled,
            ),
        };
        credit_hlp_growth(self.hlp_supply, unallocated, index, carry, amount)
    }

    /// Interest held while frozen, as `(target asset, borrowed asset)`.
    pub(crate) fn held_interest(&self, target: MarketAsset) -> (u64, u64) {
        match target {
            MarketAsset::Base => (self.held_base_interest, self.held_quote_interest),
            MarketAsset::Quote => (self.held_quote_interest, self.held_base_interest),
        }
    }

    /// A vault that resumes owes nothing beyond its debt: the interest it
    /// held for its creditors goes to its holders. Both amounts are already
    /// in `credited`, so nothing moves the curve.
    pub(crate) fn release_held_interest(&mut self) -> Result<()> {
        let base = core::mem::take(&mut self.held_base_interest);
        let quote = core::mem::take(&mut self.held_quote_interest);
        self.publish_new_interest(MarketAsset::Base, base)?;
        self.publish_new_interest(MarketAsset::Quote, quote)
    }
}

impl MarketSide {
    pub(super) fn pay_hlp_forfeiture(&mut self, due: u64) -> Result<()> {
        self.book_hlp_forfeiture(due.min(self.reserves.cash_reserve))
    }

    // Only funded atoms enter protocol_pending. The existing instruction
    // booking step turns them into protocol revenue with its configured split.
    pub(super) fn book_hlp_forfeiture(&mut self, funded: u64) -> Result<()> {
        if funded == 0 {
            return Ok(());
        }
        let pending = self
            .fees
            .ledger
            .protocol_pending
            .checked_add(funded)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(self.reserves.cash_reserve, funded, ErrorCode::CashReserveUnderflow);
        self.debit_reserve(funded, true)?;
        self.fees.ledger.protocol_pending = pending;
        Ok(())
    }
}

impl Market {
    /// Moves a leftover from the curve to the interest the vault is owed. No
    /// cash moves, so a rebuild never fails on it.
    pub(super) fn hold_hlp_leftover(&mut self, target: MarketAsset, leftover: u64) -> Result<()> {
        if leftover == 0 {
            return Ok(());
        }
        let ledger = &mut self.side_mut(target).fees.ledger;
        ledger.credited = ledger
            .credited
            .checked_add(u128::from(leftover))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let held = match target {
            MarketAsset::Base => &mut self.base_hlp_vault.unallocated_base_interest_amount,
            MarketAsset::Quote => &mut self.quote_hlp_vault.unallocated_quote_interest_amount,
        };
        *held = held.checked_add(leftover).ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
    }

    /// Hands the leftovers their vaults hold to the receipts live now.
    pub(super) fn publish_hlp_leftovers(&mut self) -> Result<()> {
        if self.base_hlp_vault.unallocated_base_interest_amount > 0 {
            self.base_hlp_vault.publish_new_interest(MarketAsset::Base, 0)?;
        }
        if self.quote_hlp_vault.unallocated_quote_interest_amount > 0 {
            self.quote_hlp_vault.publish_new_interest(MarketAsset::Quote, 0)?;
        }
        Ok(())
    }

    // A terminal settlement returns remaining principal through the yield
    // index. Only the live holders' fraction can be published there. As with
    // terminal funding fees, any forfeiture in excess of cash stays in the
    // pool, so an illiquid backstop can still close the cohort.
    pub(super) fn credit_hlp_terminal_surplus(
        &mut self,
        target: MarketAsset,
        asset: MarketAsset,
        amount: u64,
    ) -> Result<u64> {
        if amount == 0 {
            return Ok(0);
        }
        let vault = match target {
            MarketAsset::Base => &mut self.base_hlp_vault,
            MarketAsset::Quote => &mut self.quote_hlp_vault,
        };
        let holders = u64::try_from(mul_div_u128(
            amount.into(),
            vault.hlp_supply.into(),
            vault.principal_supply()?.into(),
        )?)
        .map_err(|_| ErrorCode::MarketMathOverflow)?;
        vault.publish_new_interest(asset, holders)?;
        let side = self.side_mut(asset);
        let forfeited_cash = (amount - holders).min(side.reserves.cash_reserve);
        side.book_hlp_forfeiture(forfeited_cash)?;
        let ledger = &mut side.fees.ledger;
        ledger.credited = ledger
            .credited
            .checked_add(holders.into())
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(holders)
    }
}

#[cfg(test)]
mod revenue_tests {
    include!("../../../tests/transitions/hlp_revenue.rs");
}
