use anchor_lang::prelude::*;

use crate::{
    errors::ErrorCode,
    math::{mul_div_ceil_u128, mul_div_u128},
    state::{leverage_position::leverage_equity_potential, LeverageMarginTerms, LeveragePosition, Market, MarketAsset},
};

impl Market {
    pub fn leverage_collateral_exposure(&self, asset: MarketAsset) -> u64 {
        match asset {
            MarketAsset::Base => self.debt.leverage_base_collateral,
            MarketAsset::Quote => self.debt.leverage_quote_collateral,
        }
    }

    /// Curve depth that may underwrite leverage risk, and the current depth
    /// (re-audit H-1). Depth added within the admission depth's recovery
    /// window is not admitted yet; zero admitted depth rejects new risk.
    ///
    /// Current depth is measured on the basis the risk depths are recorded
    /// on, the oracle's recognized depth included, so the two compare like
    /// for like. A native current depth against a recognized risk depth read
    /// the gap on oracle markets as unadmitted money for good (Nemesis LEV-02).
    pub(crate) fn leverage_admitted_depth(&self) -> Result<(u128, u128)> {
        let cache = self.amm.concentrated_curve_cache;
        let current_depth = self.recognized_oracle_depth(
            cache
                .tail_liquidity
                .checked_add(cache.concentrated_liquidity)
                .ok_or(ErrorCode::MarketMathOverflow)?,
        )?;
        require_gt!(current_depth, 0, ErrorCode::InsufficientLiquidity);
        Ok((self.risk.pessimistic_depth_nad().min(current_depth), current_depth))
    }

    pub fn leverage_reference_depth(&self, collateral_asset: MarketAsset) -> Result<u64> {
        let (admitted_depth, current_depth) = self.leverage_admitted_depth()?;
        let cash = self.admitted_cash(collateral_asset, admitted_depth, current_depth)?;
        let collateral_value = self.linear_liquidation_collateral_value_nad(collateral_asset, cash, &self.risk)?;
        require_gt!(collateral_value, 0, ErrorCode::InsufficientLiquidity);
        let debt_asset = collateral_asset.opposite();
        let debt_cash = self.normalize_amount(
            u128::from(self.admitted_cash(debt_asset, admitted_depth, current_depth)?),
            self.side(debt_asset).asset_decimals,
        )?;
        let reference = mul_div_u128(u128::from(cash), debt_cash.min(collateral_value), collateral_value)?;
        require_gt!(reference, 0, ErrorCode::InsufficientLiquidity);
        u64::try_from(reference).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    /// Cash that the admitted depth stands behind (re-audit H-1). Cash
    /// excludes outstanding debt, so it is not proportional to curve depth:
    /// scaling it by admitted over current depth would let liquidity added in
    /// the same slot count in full against existing debt. Instead the curve
    /// reserves that are not admitted yet come off the cash, so an addition
    /// contributes nothing until it is admitted.
    ///
    /// Principal repaid within the slot also comes off the cash, so cash a
    /// transaction raises by repaying debt (then re-borrowing it after an
    /// opening) cannot raise the reference a position stores for its life
    /// (Nemesis R3-LEV-02). In-slot borrowing is added to the slot's starting
    /// principal, so it cannot cancel a repayment. Deposits are left to depth
    /// admission.
    ///
    /// The unpriced remainder (`hlp_funding_*_pricing_offset_nad`) comes off
    /// too. A write-off, close or rescue keeps the price and leaves inventory
    /// the curve does not price, mostly seized collateral sitting in cash. It
    /// backs no depth, so the admitted depth does not stand behind it
    /// (Nemesis LKP-02). The remainder is ordinary inventory, which holds
    /// cash and the principal lent from this side (fixed and isolated). The
    /// remainder is taken from that principal first and only the rest comes
    /// off cash. The hLP vaults' borrowed legs are also in the curve reserve
    /// and not in cash, but they are synthetic, outside the ordinary point,
    /// and hold none of the remainder; reading the whole `curve_reserve -
    /// cash` gap as loans let a vault's leg hide the remainder (Nemesis
    /// P162-01). Only the ordinary LPs' srLP share of that principal can hold
    /// the remainder: the vaults' srLP claims own their pro-rata share of the
    /// loans too (Nemesis P162B-01). The principal is the slot's (outstanding
    /// at its start plus in-slot borrows), so principal repaid or written off
    /// within the slot, which already comes off above, does not come off
    /// twice. With no remainder nothing changes.
    fn admitted_cash(&self, asset: MarketAsset, admitted_depth: u128, current_depth: u128) -> Result<u64> {
        let curve_reserve = self.curve_reserve(asset)?;
        let unadmitted_reserve =
            mul_div_ceil_u128(u128::from(curve_reserve), current_depth - admitted_depth, current_depth)?;
        let slot_principal = match asset {
            MarketAsset::Base => self.debt.slot_base_principal,
            MarketAsset::Quote => self.debt.slot_quote_principal,
        };
        let principal = self.debt.principal(asset);
        let repaid_in_slot = slot_principal.saturating_sub(principal);
        let unpriced = self.denormalize_amount_ceil(
            match asset {
                MarketAsset::Base => self.amm.hlp_funding_base_pricing_offset_nad,
                MarketAsset::Quote => self.amm.hlp_funding_quote_pricing_offset_nad,
            }
            .unsigned_abs(),
            self.side(asset).asset_decimals,
        )?;
        let cash_reserve = self.side(asset).reserves.cash_reserve;
        let supply = self.base_side.shares.srlp_supply;
        let ordinary_supply = supply
            .saturating_sub(self.base_hlp_vault.srlp_shares)
            .saturating_sub(self.quote_hlp_vault.srlp_shares);
        let ordinary_lent = if supply == 0 {
            0
        } else {
            u64::try_from(mul_div_u128(
                u128::from(slot_principal.max(principal)),
                u128::from(ordinary_supply),
                u128::from(supply),
            )?)
            .map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        let unpriced_cash = unpriced.saturating_sub(ordinary_lent);
        let cash = u128::from(
            cash_reserve
                .saturating_sub(repaid_in_slot)
                .saturating_sub(unpriced_cash),
        )
        .saturating_sub(unadmitted_reserve);
        u64::try_from(cash).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    pub(crate) fn leverage_admission_potential(&self, asset: MarketAsset) -> Result<u128> {
        leverage_equity_potential(
            self.leverage_collateral_exposure(asset),
            self.leverage_reference_depth(asset)?,
        )
    }

    pub(crate) fn retain_leverage_admission(
        &mut self,
        position: &mut LeveragePosition,
        added_collateral: u64,
        potential_before: u128,
        opening: bool,
    ) -> Result<()> {
        let asset = position.collateral_asset()?;
        let exposure = self
            .leverage_collateral_exposure(asset)
            .checked_add(added_collateral)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        match asset {
            MarketAsset::Base => self.debt.leverage_base_collateral = exposure,
            MarketAsset::Quote => self.debt.leverage_quote_collateral = exposure,
        }
        let reference = self.leverage_reference_depth(asset)?;
        if opening {
            position.margin_terms = LeverageMarginTerms::at_entry(reference)?;
        }
        let terms = &mut position.margin_terms;
        terms.reference_collateral = terms.reference_collateral.min(reference);
        let potential_after = leverage_equity_potential(exposure, reference)?;
        // A falling potential cannot become withdrawable credit.
        terms.admission_equity_collateral_nad = terms
            .admission_equity_collateral_nad
            .checked_add(potential_after.saturating_sub(potential_before))
            .ok_or(ErrorCode::MarketMathOverflow)?
            .max(terms.own_initial_equity_nad(position.collateral_amount)?);
        Ok(())
    }

    pub(crate) fn remove_leverage_exposure(&mut self, asset: MarketAsset, amount: u64) -> Result<()> {
        let exposure = self
            .leverage_collateral_exposure(asset)
            .checked_sub(amount)
            .ok_or(ErrorCode::BrokenInvariant)?;
        match asset {
            MarketAsset::Base => self.debt.leverage_base_collateral = exposure,
            MarketAsset::Quote => self.debt.leverage_quote_collateral = exposure,
        }
        Ok(())
    }

    pub(crate) fn reduce_leverage_collateral(&mut self, position: &mut LeveragePosition, amount: u64) -> Result<()> {
        let before = position.collateral_amount;
        let remaining = before.checked_sub(amount).ok_or(ErrorCode::InsufficientAmount)?;
        self.remove_leverage_exposure(position.collateral_asset()?, amount)?;
        position.margin_terms.admission_equity_collateral_nad = mul_div_ceil_u128(
            position.margin_terms.admission_equity_collateral_nad,
            u128::from(remaining),
            u128::from(before),
        )?;
        position.collateral_amount = remaining;
        position.release_opening_basis(before)
    }

    pub fn leverage_reference_protection_health(
        &self,
        position: &LeveragePosition,
        collateral_credit: u64,
    ) -> Result<u64> {
        let asset = position.collateral_asset()?;
        let debt = self.normalize_amount(
            u128::from(position.debt_amount(&self.debt)?),
            self.side(asset.opposite()).asset_decimals,
        )?;
        if debt == 0 {
            return Ok(u64::MAX);
        }
        let value = self.linear_liquidation_collateral_value_nad(asset, collateral_credit, &self.risk)?;
        let mm = position.margin_terms.maintenance_bps(position.collateral_amount)?;
        let health = mul_div_u128(value, u128::from(10_000 - mm - 1), debt)?;
        Ok(health.min(u128::from(u64::MAX)) as u64)
    }
}

#[cfg(any(test, feature = "benchmark"))]
include!("../../benchmark/analysis/leverage_reference.rs");
