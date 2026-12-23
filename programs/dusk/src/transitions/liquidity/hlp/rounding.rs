//! Settlement rounding, paid by whoever makes the vaults rebuild.

use super::*;
use crate::{
    math::{div_rem_native, widening_mul_u64},
    transitions::amm::base_fee_amount_ceil,
};

/// What an operation pays for settlement rounding, in atoms of the asset it
/// pays with, by the class of LP that receives it.
///
/// Rebuilding the vaults rounds their srLP and their debt to whole atoms, so
/// each rebuild moves a fraction of an atom, and at most about one debt step of
/// each mint, between the holders of each vault and the srLP outside the
/// vaults, either way. That srLP belongs to senior holders and to junior, so
/// both carry it. Whoever owns the classes it lands on could make the market
/// rebuild again and again and collect it from the others. So an operation
/// anyone can repeat pays every class one debt step of each mint per rebuild,
/// less what that class alone is sure to earn from the operation's own fee: no
/// class ever loses, so no group of owners gains. For an ordinary trade that
/// leaves nothing to pay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettlementRounding {
    /// Senior srLP outside the vaults.
    pub ordinary: u64,
    pub junior: u64,
    pub base_vault: u64,
    pub quote_vault: u64,
}

impl SettlementRounding {
    const CLASSES: u64 = 4;

    /// Saturates on overflow, which no input covers.
    pub(crate) fn total(self) -> u64 {
        self.ordinary
            .saturating_add(self.junior)
            .saturating_add(self.base_vault)
            .saturating_add(self.quote_vault)
    }
}

impl Market {
    /// One class's payment for one rebuild, in atoms of `asset` rounded up: one
    /// debt step of each mint, which is one atom until a borrow index doubles.
    fn settlement_rounding_atoms(&self, asset: MarketAsset, prices: HlpCurvePrices) -> Result<u64> {
        let mut value = 0_u128;
        for borrowed in [MarketAsset::Base, MarketAsset::Quote] {
            let step = u64::try_from(hlp_debt_step_atoms(self.debt.borrow_index(borrowed)))
                .map_err(|_| ErrorCode::DebtMathOverflow)?;
            value = asset_value_in_target_nad_with_prices(self, prices, borrowed, step, asset)?
                .checked_add(value)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        }
        self.denormalize_amount_ceil(value, self.side(asset).asset_decimals)
    }

    fn hlp_vault(&self, target: MarketAsset) -> &HlpVault {
        match target {
            MarketAsset::Base => &self.base_hlp_vault,
            MarketAsset::Quote => &self.quote_hlp_vault,
        }
    }

    fn vault_rebuilds(&self, target: MarketAsset) -> bool {
        self.hlp_vault(target).srlp_shares > 0 && !self.hlp_frozen(target)
    }

    /// A vault whose rebuild can move value onto or off its holders.
    fn vault_carries_rounding(&self, target: MarketAsset) -> bool {
        self.vault_rebuilds(target) && self.hlp_vault(target).hlp_supply > 0
    }

    /// What an hLP entry pays, in atoms of `target`. The holders it joins need
    /// nothing: the entrant's receipts are priced on their exact value
    /// (`hlp_exact_nav_nad`), so no rounding falls on them.
    pub(crate) fn entry_rounding(&self, target: MarketAsset, prices: HlpCurvePrices) -> Result<SettlementRounding> {
        let owed = self.settlement_rounding_atoms(target, prices)?;
        let due = |carries: bool| if carries { owed } else { 0 };
        let vault = |asset: MarketAsset| due(asset != target && self.vault_carries_rounding(asset));
        Ok(SettlementRounding {
            ordinary: owed,
            junior: due(self.side(target).fees.junior.reserve_shares > 0),
            base_vault: vault(MarketAsset::Base),
            quote_vault: vault(MarketAsset::Quote),
        })
    }

    /// What a trade of `credit` pays for `settlements` rebuilds. `eligible` is
    /// the srLP its fee is shared over. Only the claimable part of the base fee
    /// at the configured rate counts, on the least the trade can be left with,
    /// and toward a class only the part that reaches it: junior takes its share
    /// first and the rest is spread over senior srLP. So the fee always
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
        if settlements == 0 || !(self.vault_rebuilds(MarketAsset::Base) || self.vault_rebuilds(MarketAsset::Quote)) {
            return Ok(SettlementRounding::default());
        }
        let prices = hlp_curve_prices_from_base_price_e18(price_e18)?;
        let owed = self
            .settlement_rounding_atoms(asset_in, prices)?
            .checked_mul(settlements)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let kept_fee = if self.config.swap_fee_asset(asset_in)? == asset_in && eligible.srlp_supply > 0 {
            let most = owed
                .checked_mul(SettlementRounding::CLASSES)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            self.kept_lp_fee(
                base_fee_amount_ceil(credit.saturating_sub(most), self.config.swap_fee_bps)?,
                protocol_fee_bps,
            )?
        } else {
            0
        };
        let junior = &self.side(asset_in).fees.junior;
        let (senior_fee, junior_fee) = junior.sure_swap_fee_parts(kept_fee)?;
        let senior_supply = junior.senior_supply(eligible.srlp_supply)?;
        let due = |shares: u64| {
            // `shares` is part of the supply, so this is at most the fee.
            let earned = div_rem_native(widening_mul_u64(senior_fee, shares), u128::from(senior_supply).max(1)).0;
            owed.saturating_sub(earned as u64)
        };
        let vault = |asset: MarketAsset, shares: u64| {
            if self.vault_carries_rounding(asset) {
                due(shares)
            } else {
                0
            }
        };
        let ordinary = senior_supply
            .checked_sub(eligible.base_hlp_srlp_shares)
            .and_then(|value| value.checked_sub(eligible.quote_hlp_srlp_shares))
            .ok_or(ErrorCode::SupplyUnderflow)?;
        Ok(SettlementRounding {
            ordinary: due(ordinary),
            junior: if junior.reserve_shares > 0 {
                owed.saturating_sub(junior_fee)
            } else {
                0
            },
            base_vault: vault(MarketAsset::Base, eligible.base_hlp_srlp_shares),
            quote_vault: vault(MarketAsset::Quote, eligible.quote_hlp_srlp_shares),
        })
    }

    /// Books each class's payment as swap fees of that class alone, outside the
    /// curve, so it moves neither the price nor a hedge. Call it with both vaults' srLP yield checkpointed
    /// and before their srLP changes.
    pub(crate) fn pay_settlement_rounding(
        &mut self,
        asset: MarketAsset,
        rounding: SettlementRounding,
        slot: u64,
    ) -> Result<()> {
        if rounding.ordinary > 0 {
            let ordinary_srlp = self
                .yield_eligible_srlp_supply()?
                .checked_sub(self.base_hlp_vault.srlp_shares)
                .and_then(|value| value.checked_sub(self.quote_hlp_vault.srlp_shares))
                .ok_or(ErrorCode::SupplyUnderflow)?;
            self.side_mut(asset)
                .fees
                .credit_senior_swap_fee(rounding.ordinary, ordinary_srlp)?;
            // The vaults skip this interval, which leaves it to ordinary srLP.
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                checkpoint_hlp_yield_from_srlp_shares(self, target, 0, slot)?;
            }
        }
        if rounding.junior > 0 {
            let fees = &mut self.side_mut(asset).fees;
            fees.junior.credit_swap_fee(rounding.junior)?;
            fees.credit_class_swap_fee(rounding.junior)?;
        }
        for (target, amount) in [
            (MarketAsset::Base, rounding.base_vault),
            (MarketAsset::Quote, rounding.quote_vault),
        ] {
            if amount == 0 {
                continue;
            }
            self.side_mut(asset).fees.credit_class_swap_fee(amount)?;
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
