//! Settlement rounding, paid by whoever makes the vaults rebuild.

use super::*;
use crate::{
    math::{div_rem_native, widening_mul_u64},
    transitions::amm::base_fee_amount_ceil,
};

/// What an operation pays for settlement rounding, in atoms of the asset it
/// pays with, by the vault whose holders receive it.
///
/// A rebuild leaves a vault its equity in whole srLP shares, a whole debt and
/// whole atoms owed to its holders (`Market::settle_hlp_equity`). Only the part
/// of a target atom beyond them is lost, to the srLP outside the vault. Whoever
/// owns that srLP could make the market rebuild again and again and collect it.
/// So an operation anyone can repeat pays each vault one atom of its target per
/// rebuild, less what the vault is sure to earn from the operation's own fee.
/// Nothing ever rounds the other way, so no one else is owed anything. For an
/// ordinary trade that leaves nothing to pay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettlementRounding {
    pub base_vault: u64,
    pub quote_vault: u64,
}

/// Market units one rebuild can lose besides, while it values a vault: its
/// claim and its debt each round down to one. A unit is a trillionth of a
/// token, or an atom of the finer mint past twelve decimals.
const VALUATION_UNITS: u128 = 3;

impl SettlementRounding {
    /// Saturates on overflow, which no input covers.
    pub(crate) fn total(self) -> u64 {
        self.base_vault.saturating_add(self.quote_vault)
    }
}

impl Market {
    fn hlp_vault(&self, target: MarketAsset) -> &HlpVault {
        match target {
            MarketAsset::Base => &self.base_hlp_vault,
            MarketAsset::Quote => &self.quote_hlp_vault,
        }
    }

    /// What one rebuild owes `vault`, in atoms of `asset` rounded up. An atom of
    /// the other token is valued at `prices` or at its price EMA, whichever is
    /// higher: `prices` can be pushed within a transaction to where it looks
    /// cheap.
    fn settlement_rounding_atoms(&self, vault: MarketAsset, asset: MarketAsset, prices: HlpCurvePrices) -> Result<u64> {
        if self.hlp_vault(vault).srlp_shares == 0 || self.hlp_vault(vault).hlp_supply == 0 || self.hlp_frozen(vault) {
            return Ok(0);
        }
        let lost = self
            .normalize_amount(1, self.side(vault).asset_decimals)?
            .checked_add(VALUATION_UNITS)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let mut value = prices.convert(lost, vault, asset, Rounding::Up)?;
        if vault != asset {
            let ema = match vault {
                MarketAsset::Base => self.risk.base_price_ema_e18,
                MarketAsset::Quote => self.risk.quote_price_ema_e18,
            };
            value = value.max(Price::value_at(lost, ema, Rounding::Up)?);
        }
        self.denormalize_amount_ceil(value, self.side(asset).asset_decimals)
    }

    /// What an hLP entry pays, in atoms of `target`. The holders it joins need
    /// nothing: the entrant's receipts are priced on their exact value
    /// (`hlp_exact_nav`), so no rounding falls on them.
    pub(crate) fn entry_rounding(&self, target: MarketAsset, prices: HlpCurvePrices) -> Result<SettlementRounding> {
        let other = self.settlement_rounding_atoms(target.opposite(), target, prices)?;
        Ok(match target {
            MarketAsset::Base => SettlementRounding {
                quote_vault: other,
                ..SettlementRounding::default()
            },
            MarketAsset::Quote => SettlementRounding {
                base_vault: other,
                ..SettlementRounding::default()
            },
        })
    }

    /// What a trade of `credit` pays for `settlements` rebuilds. `eligible` is
    /// the srLP its fee is shared over. Only the claimable part of the base fee
    /// at the configured rate counts, on the least the trade can be left with,
    /// and only what reaches the vault after junior's share. So the fee always
    /// delivers at least what was counted.
    pub(crate) fn trade_rounding(
        &self,
        asset_in: MarketAsset,
        credit: u64,
        settlements: u64,
        protocol_fee_bps: u16,
        price_e18: u128,
        eligible: HlpYieldEligibility,
    ) -> Result<SettlementRounding> {
        if settlements == 0 {
            return Ok(SettlementRounding::default());
        }
        let prices = hlp_curve_prices_from_base_price_e18(price_e18)?;
        let owed = |vault: MarketAsset| -> Result<u64> {
            self.settlement_rounding_atoms(vault, asset_in, prices)?
                .checked_mul(settlements)
                .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
        };
        let owed = SettlementRounding {
            base_vault: owed(MarketAsset::Base)?,
            quote_vault: owed(MarketAsset::Quote)?,
        };
        if owed == SettlementRounding::default()
            || self.config.swap_fee_asset(asset_in)? != asset_in
            || eligible.srlp_supply == 0
        {
            return Ok(owed);
        }
        let kept_fee = self.kept_lp_fee(
            base_fee_amount_ceil(credit.saturating_sub(owed.total()), self.config.swap_fee_bps)?,
            protocol_fee_bps,
        )?;
        let junior = &self.side(asset_in).fees.junior;
        let senior_fee = junior.sure_senior_swap_fee(kept_fee)?;
        let senior_supply = u128::from(junior.senior_supply(eligible.srlp_supply)?).max(1);
        // `shares` is part of the supply, so this is at most the fee.
        let earned = |shares: u64| div_rem_native(widening_mul_u64(senior_fee, shares), senior_supply).0 as u64;
        Ok(SettlementRounding {
            base_vault: owed.base_vault.saturating_sub(earned(eligible.base_hlp_srlp_shares)),
            quote_vault: owed.quote_vault.saturating_sub(earned(eligible.quote_hlp_srlp_shares)),
        })
    }

    /// Books each vault's payment as swap fees of that vault alone, outside the
    /// curve, so it moves neither the price nor a hedge.
    pub(crate) fn pay_settlement_rounding(&mut self, asset: MarketAsset, rounding: SettlementRounding) -> Result<()> {
        for (target, amount) in [
            (MarketAsset::Base, rounding.base_vault),
            (MarketAsset::Quote, rounding.quote_vault),
        ] {
            if amount == 0 {
                continue;
            }
            self.side_mut(asset).fees.credit_vault_swap_fee(amount)?;
            // It waits with the vault's other fees of the slot, so receipts
            // minted and burned within it share none of it.
            let vault = match target {
                MarketAsset::Base => &mut self.base_hlp_vault,
                MarketAsset::Quote => &mut self.quote_hlp_vault,
            };
            let waiting = match asset {
                MarketAsset::Base => &mut vault.unallocated_base_swap_fee_amount,
                MarketAsset::Quote => &mut vault.unallocated_quote_swap_fee_amount,
            };
            *waiting = waiting.checked_add(amount).ok_or(ErrorCode::MarketMathOverflow)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    include!("../../../tests/transitions/settlement_rounding.rs");
}
