mod accrual;
mod debt;
mod liquidation;
mod preview;

pub use debt::*;
pub use liquidation::*;

pub(crate) use preview::SidePrices;

use anchor_lang::prelude::*;

use crate::{
    constants::*,
    errors::ErrorCode,
    math::*,
    state::{
        BorrowPosition, CollateralReceipt, DailyBorrowBucket, Debt, HealthContribution, Market, MarketAsset, Risk,
    },
    transitions::{
        amm::{ConcentratedCurveDirection, ConcentratedCurveGeometry, ConcentratedCurvePoint},
        LeverageCollateralFee,
    },
};

/// Raw atoms of a normalized amount, saturating at `u64::MAX`. Each caller
/// bounds the result by a raw amount at once, which a saturated value never
/// undercuts, so a value too large for a token account yields that bound
/// instead of a revert.
fn saturating_raw_atoms(market: &Market, amount: u128, asset_decimals: u8) -> Result<u64> {
    match market.denormalize_amount_floor(amount, asset_decimals) {
        Err(anchor_lang::error::Error::AnchorError(detail))
            if detail.error_code_number == u32::from(ErrorCode::MarketMathOverflow) =>
        {
            Ok(u64::MAX)
        }
        result => result,
    }
}

/// Stored health contributions are gross collateral units. A mint fee turns
/// them into less exit value, so every read that underwrites debt discounts
/// the aggregate, and its recorded value, by the current (and any scheduled)
/// fee rate.
pub(crate) fn fee_discounted_contribution(
    contribution: HealthContribution,
    haircut_bps: u16,
) -> Result<HealthContribution> {
    let retained_bps = BPS_DENOMINATOR.saturating_sub(haircut_bps.min(BPS_DENOMINATOR)) as u128;
    Ok(HealthContribution {
        collateral: ((contribution.collateral as u128) * retained_bps / (BPS_DENOMINATOR as u128)) as u64,
        // Full width, since the value may exceed u128 / BPS.
        value_nad: mul_div_u128(contribution.value_nad, retained_bps, BPS_DENOMINATOR as u128)?,
    })
}

/// Mint fees are external to Market state and can change without a Dusk
/// instruction. Admission and liquidity exits must read both mints and apply
/// their current (and scheduled, for admission) fee schedules at the gate.
#[derive(Clone, Copy, Debug, Default)]
pub struct LendingCollateralFees {
    pub base: LeverageCollateralFee,
    pub quote: LeverageCollateralFee,
}

impl LendingCollateralFees {
    pub fn for_asset(self, asset: MarketAsset) -> LeverageCollateralFee {
        match asset {
            MarketAsset::Base => self.base,
            MarketAsset::Quote => self.quote,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DynamicBorrowTerms {
    pub max_debt: u64,
    pub max_cf_bps: u16,
    pub liquidation_cf_bps: u16,
    pub effective_existing_debt_nad: u128,
    pub projected_market_health_bps: u64,
    /// Effective external debt per unit of the pessimistic curve's debt
    /// reserve, in nad, saturating: the crowding these terms were issued at.
    pub crowding_nad: u64,
}

/// Effective external debt per unit of the shadow curve's debt reserve, in
/// nad, saturating at `u64::MAX` (an empty reserve is fully crowded).
pub(crate) fn liquidation_crowding_nad(external_debt_nad: u128, debt_reserve_nad: u128) -> Result<u64> {
    if external_debt_nad == 0 {
        return Ok(0);
    }
    if debt_reserve_nad == 0 {
        return Ok(u64::MAX);
    }
    Ok(u64::try_from(mul_div_u128(external_debt_nad, NAD as u128, debt_reserve_nad)?).unwrap_or(u64::MAX))
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PositionBorrowProjection {
    pub debt_shares: u128,
    pub aggregate_debt_increase: u64,
    pub projected_position_debt: u128,
    pub target_contribution: HealthContribution,
    pub terms: DynamicBorrowTerms,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PositionWithdrawalProjection {
    pub position_debt: u128,
    pub target_contribution: HealthContribution,
    pub liquidation_cf_bps: u16,
    pub max_debt: u64,
}

impl Market {
    pub(crate) fn position_withdrawal_projection(
        &self,
        borrow_position: &BorrowPosition,
        market_asset: MarketAsset,
        projected_collateral: u64,
        collateral_fee: LeverageCollateralFee,
    ) -> Result<PositionWithdrawalProjection> {
        let debt_asset = market_asset.opposite();
        let position_debt = match debt_asset {
            MarketAsset::Base => borrow_position.fixed_base_debt(&self.debt)?,
            MarketAsset::Quote => borrow_position.fixed_quote_debt(&self.debt)?,
        };
        let target_contribution =
            self.debt_capped_global_health_contribution(debt_asset, position_debt, projected_collateral, &self.risk)?;
        let collateral_exit_credit = collateral_fee.unwind_credit(projected_collateral)?;

        let (liquidation_cf_bps, max_debt) = if position_debt > 0 {
            let total_debt_nad = self.total_fixed_debt_nad(debt_asset)?;
            let external_debt_nad = self.external_fixed_debt_nad(borrow_position, debt_asset)?;
            let projected_aggregate = fee_discounted_contribution(
                self.projected_aggregate_global_health_contribution(borrow_position, debt_asset, target_contribution)?,
                collateral_fee.haircut_bps(),
            )?;
            let terms = self.dynamic_borrow_terms(
                debt_asset,
                collateral_exit_credit,
                external_debt_nad,
                total_debt_nad,
                projected_aggregate,
                &self.risk,
                Some(borrow_position.liquidation_crowding_nad[debt_asset.code() as usize]),
            )?;
            // A withdrawal re-issues the position's terms for the collateral
            // that remains. The CF grows with the position's own collateral,
            // so keeping one issued for larger, transient collateral would let
            // debt stay against collateral that never qualified for it
            // (DUSK-026). The re-issue judges crowding no worse than when the
            // CF was issued and never raises the stored CF, so other
            // borrowers' debt and LP exits cannot freeze the collateral; only
            // the position's own withdrawal lowers it (Nemesis R3-LEND-02).
            let liquidation_cf_bps = terms
                .liquidation_cf_bps
                .min(borrow_position.liquidation_cf_bps(debt_asset));
            let collateral_value_nad = self.collateral_value_nad(market_asset, collateral_exit_credit, &self.risk)?;
            let max_debt_nad = collateral_value_nad
                .checked_mul(max_cf_bps_from_liquidation_cf(liquidation_cf_bps) as u128)
                .and_then(|value| value.checked_div(BPS_DENOMINATOR as u128))
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let max_debt =
                self.denormalize_amount_floor(max_debt_nad, self.side(market_asset.opposite()).asset_decimals)?;
            (liquidation_cf_bps, max_debt)
        } else {
            (0, 0)
        };

        Ok(PositionWithdrawalProjection {
            position_debt,
            target_contribution,
            liquidation_cf_bps,
            max_debt,
        })
    }

    pub(crate) fn position_borrow_projection(
        &self,
        borrow_position: &BorrowPosition,
        borrow_asset: MarketAsset,
        borrow_amount: u64,
        collateral_amount: u64,
        collateral_fee: LeverageCollateralFee,
        risk: &Risk,
    ) -> Result<PositionBorrowProjection> {
        // The V1 curve prices debt already issued to other positions. Counting
        // this position's own debt here would make repeated draws worse than
        // opening equivalent split positions.
        let external_debt_nad = self.external_fixed_debt_nad(borrow_position, borrow_asset)?;
        let debt_shares = if borrow_amount == 0 {
            0
        } else {
            match borrow_asset {
                MarketAsset::Base => Debt::debt_to_shares(borrow_amount, self.debt.base_borrow_index_nad)?,
                MarketAsset::Quote => Debt::debt_to_shares(borrow_amount, self.debt.quote_borrow_index_nad)?,
            }
        };
        let aggregate_debt_increase = self.debt.fixed_debt_increase_for_shares(borrow_asset, debt_shares)?;
        let (projected_position_debt, projected_total_debt) = match borrow_asset {
            MarketAsset::Base => (
                Debt::shares_to_debt(
                    borrow_position
                        .fixed_base_shares
                        .checked_add(debt_shares)
                        .ok_or(ErrorCode::MarketMathOverflow)?,
                    self.debt.base_borrow_index_nad,
                )?,
                Debt::shares_to_debt(
                    self.debt
                        .fixed_base_shares
                        .checked_add(debt_shares)
                        .ok_or(ErrorCode::MarketMathOverflow)?,
                    self.debt.base_borrow_index_nad,
                )?,
            ),
            MarketAsset::Quote => (
                Debt::shares_to_debt(
                    borrow_position
                        .fixed_quote_shares
                        .checked_add(debt_shares)
                        .ok_or(ErrorCode::MarketMathOverflow)?,
                    self.debt.quote_borrow_index_nad,
                )?,
                Debt::shares_to_debt(
                    self.debt
                        .fixed_quote_shares
                        .checked_add(debt_shares)
                        .ok_or(ErrorCode::MarketMathOverflow)?,
                    self.debt.quote_borrow_index_nad,
                )?,
            ),
        };
        require_gte!(u64::MAX as u128, projected_total_debt, ErrorCode::DebtMathOverflow);
        let target_contribution = self.debt_capped_global_health_contribution(
            borrow_asset,
            projected_position_debt,
            collateral_amount,
            risk,
        )?;
        let projected_aggregate = fee_discounted_contribution(
            self.projected_aggregate_global_health_contribution(borrow_position, borrow_asset, target_contribution)?,
            collateral_fee.haircut_bps(),
        )?;
        let projected_total_debt_nad =
            self.normalize_amount(projected_total_debt, self.side(borrow_asset).asset_decimals)?;
        let terms = self.dynamic_borrow_terms(
            borrow_asset,
            collateral_fee.unwind_credit(collateral_amount)?,
            external_debt_nad,
            projected_total_debt_nad,
            projected_aggregate,
            risk,
            None,
        )?;

        Ok(PositionBorrowProjection {
            debt_shares,
            aggregate_debt_increase,
            projected_position_debt,
            target_contribution,
            terms,
        })
    }
    pub fn market_health(&self) -> Result<MarketHealth> {
        self.market_health_from_risk(&self.risk)
    }

    pub fn market_health_from_risk(&self, risk: &Risk) -> Result<MarketHealth> {
        self.market_health_from_risk_with_fees(risk, LendingCollateralFees::default())
    }

    pub fn market_health_from_risk_with_fees(&self, risk: &Risk, fees: LendingCollateralFees) -> Result<MarketHealth> {
        let total_base_debt_nad = self.total_fixed_debt_nad(MarketAsset::Base)?;
        let total_quote_debt_nad = self.total_fixed_debt_nad(MarketAsset::Quote)?;
        let quote_contribution = fee_discounted_contribution(
            self.debt.global_health_contribution(MarketAsset::Base),
            fees.quote.haircut_bps(),
        )?;
        let base_contribution = fee_discounted_contribution(
            self.debt.global_health_contribution(MarketAsset::Quote),
            fees.base.haircut_bps(),
        )?;
        let base_debt = self.global_side_health(
            MarketAsset::Base,
            total_base_debt_nad,
            total_base_debt_nad,
            quote_contribution,
            risk,
        )?;
        let quote_debt = self.global_side_health(
            MarketAsset::Quote,
            total_quote_debt_nad,
            total_quote_debt_nad,
            base_contribution,
            risk,
        )?;

        Ok(MarketHealth {
            global_health_base_contribution_for_quote_debt: base_contribution.collateral,
            global_health_quote_contribution_for_base_debt: quote_contribution.collateral,
            effective_base_debt_nad: base_debt.effective_existing_debt_nad,
            effective_quote_debt_nad: quote_debt.effective_existing_debt_nad,
            base_debt_health_bps: base_debt.health_bps,
            quote_debt_health_bps: quote_debt.health_bps,
            required_quote_collateral_for_base_debt_nad: base_debt.required_collateral_nad,
            required_base_collateral_for_quote_debt_nad: quote_debt.required_collateral_nad,
            counted_quote_collateral_for_base_debt_nad: base_debt.counted_collateral_nad,
            counted_base_collateral_for_quote_debt_nad: quote_debt.counted_collateral_nad,
        })
    }

    pub fn current_risk(&self) -> Result<Risk> {
        self.current_risk_at_slot(self.current_risk_slot())
    }

    /// The slot `current_risk` observes: the clock's, or the last update
    /// where no clock exists.
    pub(crate) fn current_risk_slot(&self) -> u64 {
        Clock::get().map(|clock| clock.slot).unwrap_or(self.last_update_slot)
    }

    pub(crate) fn current_risk_at_slot(&self, current_slot: u64) -> Result<Risk> {
        if self.curve_wiped() {
            // No curve remains to observe; risk keeps its last prices.
            return Ok(self.risk);
        }
        let price_nad = self
            .current_concentrated_spot_price_nad()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let curve_depth_nad = self
            .amm
            .concentrated_curve_cache
            .tail_liquidity
            .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        let curve_depth_nad = self.recognized_oracle_depth(curve_depth_nad)?;
        // NAD² fits u64, so the exact reciprocal avoids a costly wide divide.
        let quote_price_nad = quote_price_from_base_nad(price_nad)?;
        self.risk
            .refreshed(price_nad, quote_price_nad, curve_depth_nad, &self.config, current_slot)
    }

    /// O(1) risk observation for the concentrated tail+band curve. The quote has
    /// already evaluated the exact final marginal price; total concentrated
    /// liquidity replaces the legacy balanced-equivalent root.
    #[inline(always)]
    pub(crate) fn observe_risk_from_concentrated_curve(
        &mut self,
        current_base_price_nad: u64,
        current_curve_depth_nad: u128,
        current_slot: u64,
    ) -> Result<()> {
        let current_curve_depth_nad = self.recognized_oracle_depth(current_curve_depth_nad)?;
        require!(
            current_base_price_nad > 0 && current_curve_depth_nad > 0,
            ErrorCode::InsufficientLiquidity
        );
        // NAD² fits u64; keep this exact reciprocal on the swap hot path.
        let current_quote_price_nad = quote_price_from_base_nad(current_base_price_nad)?;
        self.risk = self.risk.refreshed(
            current_base_price_nad,
            current_quote_price_nad,
            current_curve_depth_nad,
            &self.config,
            current_slot,
        )?;
        self.last_marginal_observation_nad = current_base_price_nad;
        self.last_update_slot = current_slot;
        Ok(())
    }

    /// Observes exact current price and curve depth without persisting pessimistic
    /// reserve shapes. Risk consumers reconstruct the applied shape from this
    /// scalar snapshot and the current curve parameters.
    pub(crate) fn observe_current_risk(&mut self, current_slot: u64) -> Result<()> {
        let price_nad = self
            .current_concentrated_spot_price_nad()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let curve_depth_nad = self
            .amm
            .concentrated_curve_cache
            .tail_liquidity
            .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        self.observe_risk_from_concentrated_curve(price_nad, curve_depth_nad, current_slot)?;
        self.risk_revision = self.curve_revision;
        Ok(())
    }

    pub fn refresh_risk(&mut self) -> Result<()> {
        let current_slot = Clock::get().map(|clock| clock.slot).unwrap_or(self.last_update_slot);
        self.refresh_risk_at_slot(current_slot)
    }

    /// Materializes risk at an already-read slot. Operator execution uses this before
    /// changing time constants so the entire elapsed interval is integrated
    /// under the configuration that was active during that interval.
    pub(crate) fn refresh_risk_at_slot(&mut self, current_slot: u64) -> Result<()> {
        if self.curve_wiped() {
            return self.observe_wiped_curve(current_slot);
        }
        let curve_reserves = self.curve_reserves_nad()?;
        if curve_reserves.base == 0 || curve_reserves.quote == 0 {
            require!(
                curve_reserves.base == 0 && curve_reserves.quote == 0,
                ErrorCode::InsufficientLiquidity
            );
            self.risk.observed_curve_depth_nad = 0;
            self.risk.last_snapshot_slot = current_slot;
            self.amm.concentrated_curve_cache = Default::default();
            self.last_marginal_observation_nad = 0;
            self.risk_revision = self.curve_revision;
            self.last_update_slot = current_slot;
            return Ok(());
        }

        let price_nad = self
            .current_concentrated_spot_price_nad()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let curve_depth_nad = self
            .amm
            .concentrated_curve_cache
            .tail_liquidity
            .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
            .ok_or(ErrorCode::InvariantOverflow)?;
        self.observe_risk_from_concentrated_curve(price_nad, curve_depth_nad, current_slot)?;
        self.risk_revision = self.curve_revision;
        Ok(())
    }

    fn pessimistic_curve_price_and_direction(
        &self,
        collateral_asset: MarketAsset,
        risk: &Risk,
        include_directional_ema: bool,
    ) -> Result<(u128, ConcentratedCurveDirection)> {
        let collateral_price_nad =
            self.pessimistic_collateral_price_nad(collateral_asset, risk, include_directional_ema);
        require!(collateral_price_nad > 0, ErrorCode::InvalidSettlementPrice);
        let base_price_nad = collateral_curve_base_price_nad(collateral_asset, collateral_price_nad)?;
        let direction = match collateral_asset {
            MarketAsset::Base => ConcentratedCurveDirection::BaseToQuote,
            MarketAsset::Quote => ConcentratedCurveDirection::QuoteToBase,
        };
        Ok((base_price_nad, direction))
    }

    /// Rebuilds the full concentrated curve at the pessimistic price and
    /// depth. This supplies opening and live references for external bids.
    pub(crate) fn pessimistic_concentrated_curve(
        &self,
        collateral_asset: MarketAsset,
        risk: &Risk,
        include_directional_ema: bool,
    ) -> Result<
        Option<(
            ConcentratedCurveGeometry,
            ConcentratedCurvePoint,
            ConcentratedCurveDirection,
        )>,
    > {
        let (base_price_nad, direction) =
            self.pessimistic_curve_price_and_direction(collateral_asset, risk, include_directional_ema)?;
        let mut cache = self.amm.concentrated_curve_cache;
        let current_total_liquidity = cache
            .tail_liquidity
            .checked_add(cache.concentrated_liquidity)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require!(current_total_liquidity > 0, ErrorCode::InsufficientLiquidity);
        let pessimistic_depth_nad = risk.pessimistic_depth_nad();
        let target_total_liquidity = if pessimistic_depth_nad == 0 {
            current_total_liquidity
        } else {
            pessimistic_depth_nad.min(current_total_liquidity)
        };
        cache.tail_liquidity = mul_div_u128(cache.tail_liquidity, target_total_liquidity, current_total_liquidity)?;
        cache.concentrated_liquidity = mul_div_u128(
            cache.concentrated_liquidity,
            target_total_liquidity,
            current_total_liquidity,
        )?;
        require!(cache.tail_liquidity > 0, ErrorCode::InsufficientLiquidity);
        if self.amm.concentrated_curve_cache.concentrated_liquidity > 0 {
            require!(cache.concentrated_liquidity > 0, ErrorCode::InsufficientLiquidity);
        }
        if cache.fade_width_bps > 0 {
            require!(cache.concentrated_liquidity >= 2, ErrorCode::InsufficientLiquidity);
        }
        let geometry = cache.geometry()?;
        let point = geometry.point_at_price_nad(base_price_nad, cache.tail_liquidity)?;
        Ok(Some((geometry, point, direction)))
    }

    /// Pessimistic borrowing shadow curve. Only the full-range tail can
    /// underwrite debt; concentrated liquidity is excluded. Without the
    /// directional EMA (the withdrawal floor test) it also sizes the curve at
    /// the depth EMA, which neither a same-transaction swap nor an srLP exit
    /// can move, rather than the admission depth an exit lowers at once
    /// (Nemesis LEND-02, R3-LEND-01).
    fn pessimistic_borrow_cpmm(
        &self,
        collateral_asset: MarketAsset,
        risk: &Risk,
        include_directional_ema: bool,
    ) -> Result<
        Option<(
            ConcentratedCurveGeometry,
            ConcentratedCurvePoint,
            ConcentratedCurveDirection,
        )>,
    > {
        let (base_price_nad, direction) =
            self.pessimistic_curve_price_and_direction(collateral_asset, risk, include_directional_ema)?;
        let cache = self.amm.concentrated_curve_cache;
        let current_total_liquidity = cache
            .tail_liquidity
            .checked_add(cache.concentrated_liquidity)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require!(current_total_liquidity > 0, ErrorCode::InsufficientLiquidity);
        let pessimistic_depth_nad = risk.pessimistic_depth_nad();
        let target_total_liquidity = if !include_directional_ema && risk.curve_depth_ema_nad > 0 {
            risk.curve_depth_ema_nad
        } else if pessimistic_depth_nad == 0 {
            current_total_liquidity
        } else {
            pessimistic_depth_nad.min(current_total_liquidity)
        };
        let target_tail_liquidity =
            mul_div_u128(cache.tail_liquidity, target_total_liquidity, current_total_liquidity)?;
        require!(target_tail_liquidity > 0, ErrorCode::InsufficientLiquidity);
        let geometry = ConcentratedCurveGeometry::cpmm();
        let point = geometry.point_at_price_nad(base_price_nad, target_tail_liquidity)?;
        Ok(Some((geometry, point, direction)))
    }

    /// Borrow admission requires the market-health floor; withdrawing the
    /// collateral that satisfied it must not undo that. Only a move from
    /// at-or-above the floor to below it is refused, so surplus collateral is
    /// never trapped in a market that is already below the floor. Execution
    /// and the capacity preview share this check.
    ///
    /// Both sides of the crossing test price collateral at the symmetric EMA
    /// alone. The directional EMA is capped at the current price, so a small
    /// same-slot sale could read the market below the floor, turn the rule
    /// off, and let a withdrawal take it under for two swap fees (Nemesis
    /// LEND-02). The symmetric EMA lags a real drop: until it catches up, the
    /// rule judges the crossing at the higher, lagging price. Its shadow curve
    /// likewise uses the depth EMA, so an srLP exit in the same transaction
    /// cannot read the market under the floor either (Nemesis R3-LEND-01); a
    /// real exit lowers it as the EMA follows. The position's own admission
    /// still uses the pessimistic price and depth.
    pub(crate) fn withdrawal_keeps_health_floor(
        &self,
        position: &BorrowPosition,
        debt_asset: MarketAsset,
        target_contribution: HealthContribution,
        risk: &Risk,
        collateral_fee: LeverageCollateralFee,
    ) -> Result<bool> {
        let aggregate = self.debt.global_health_contribution(debt_asset);
        let projected =
            self.projected_aggregate_global_health_contribution(position, debt_asset, target_contribution)?;
        // Contributions are stored in gross collateral units. Judge the floor
        // on the fee-discounted value position admission uses, so a transfer
        // fee cannot hide a crossing below the adjusted floor.
        let haircut = collateral_fee.haircut_bps();
        let total_debt = self.total_fixed_debt_nad(debt_asset)?;
        let (collateral_reserve_nad, debt_reserve_nad) =
            self.pessimistic_virtual_reserves_nad(debt_asset.opposite(), risk, false)?;
        let before = self
            .global_side_health_with_virtual_reserves(
                debt_asset,
                total_debt,
                total_debt,
                fee_discounted_contribution(aggregate, haircut)?,
                risk,
                collateral_reserve_nad,
                debt_reserve_nad,
            )?
            .health_bps;
        let after = self
            .global_side_health_with_virtual_reserves(
                debt_asset,
                total_debt,
                total_debt,
                fee_discounted_contribution(projected, haircut)?,
                risk,
                collateral_reserve_nad,
                debt_reserve_nad,
            )?
            .health_bps;
        let floor = u64::from(self.config.borrow_market_health_floor_bps);
        Ok(before < floor || after >= floor)
    }

    pub(crate) fn total_fixed_debt_nad(&self, debt_asset: MarketAsset) -> Result<u128> {
        let (fixed_debt, debt_decimals) = match debt_asset {
            MarketAsset::Base => (self.debt.fixed_base_debt()?, self.base_side.asset_decimals),
            MarketAsset::Quote => (self.debt.fixed_quote_debt()?, self.quote_side.asset_decimals),
        };
        self.normalize_amount(fixed_debt, debt_decimals)
    }

    pub(crate) fn external_fixed_debt_nad(
        &self,
        borrow_position: &BorrowPosition,
        debt_asset: MarketAsset,
    ) -> Result<u128> {
        let (aggregate_shares, position_shares, borrow_index_nad, debt_decimals) = match debt_asset {
            MarketAsset::Base => (
                self.debt.fixed_base_shares,
                borrow_position.fixed_base_shares,
                self.debt.base_borrow_index_nad,
                self.base_side.asset_decimals,
            ),
            MarketAsset::Quote => (
                self.debt.fixed_quote_shares,
                borrow_position.fixed_quote_shares,
                self.debt.quote_borrow_index_nad,
                self.quote_side.asset_decimals,
            ),
        };
        let external_shares = aggregate_shares
            .checked_sub(position_shares)
            .ok_or(ErrorCode::DebtShareMathOverflow)?;
        self.normalize_amount(Debt::shares_to_debt(external_shares, borrow_index_nad)?, debt_decimals)
    }

    pub(crate) fn dynamic_borrow_terms(
        &self,
        debt_asset: MarketAsset,
        collateral_amount: u64,
        existing_total_debt_nad: u128,
        projected_total_debt_nad: u128,
        projected_aggregate_contribution: HealthContribution,
        risk: &Risk,
        crowding_cap_nad: Option<u64>,
    ) -> Result<DynamicBorrowTerms> {
        let collateral_asset = debt_asset.opposite();
        let GlobalSideHealth {
            effective_existing_debt_nad,
            health_bps: projected_market_health_bps,
            ..
        } = self.global_side_health(
            debt_asset,
            existing_total_debt_nad,
            projected_total_debt_nad,
            projected_aggregate_contribution,
            risk,
        )?;
        let collateral_amount_nad =
            self.normalize_amount(collateral_amount as u128, self.side(collateral_asset).asset_decimals)?;
        let (geometry, point, direction) = self
            .pessimistic_borrow_cpmm(collateral_asset, risk, true)?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let impact_value = geometry
            .quote_exact_in(point, collateral_amount_nad, direction)?
            .amount_out;
        let debt_reserve_nad = match debt_asset {
            MarketAsset::Base => point.base_reserve,
            MarketAsset::Quote => point.quote_reserve,
        };
        let crowding_nad = liquidation_crowding_nad(effective_existing_debt_nad, debt_reserve_nad)?;
        // A re-issue may judge crowding no worse than it was at issue (Nemesis
        // R3-LEND-02); a borrow judges it as it is.
        let effective_existing_debt_nad = match crowding_cap_nad {
            Some(cap) => effective_existing_debt_nad.min(mul_div_u128(cap as u128, debt_reserve_nad, NAD as u128)?),
            None => effective_existing_debt_nad,
        };
        let utilized = if effective_existing_debt_nad == 0 {
            0
        } else {
            match geometry.quote_exact_out(point, effective_existing_debt_nad, direction) {
                Ok(quote) => quote.amount_in,
                // The shadow curve cannot supply the external debt at all, so
                // no capacity is left for any collateral: report none rather
                // than a curve error (Nemesis R3-LEND-04).
                Err(_) => {
                    return Ok(DynamicBorrowTerms {
                        max_debt: 0,
                        max_cf_bps: 0,
                        liquidation_cf_bps: 0,
                        effective_existing_debt_nad,
                        projected_market_health_bps,
                        crowding_nad,
                    })
                }
            }
        };
        let total_value = geometry
            .quote_exact_in(
                point,
                utilized
                    .checked_add(collateral_amount_nad)
                    .ok_or(ErrorCode::MarketMathOverflow)?,
                direction,
            )?
            .amount_out;
        let user_max_debt = total_value.saturating_sub(effective_existing_debt_nad);
        let base_cf_bps = if impact_value == 0 {
            0
        } else {
            user_max_debt
                .saturating_mul(BPS_DENOMINATOR as u128)
                .checked_div(impact_value)
                .unwrap_or(0)
        };
        let liquidation_cf_bps = base_cf_bps.min(MAX_COLLATERAL_FACTOR_BPS as u128) as u16;
        let max_cf_bps = ((liquidation_cf_bps as u32).saturating_mul((BPS_DENOMINATOR - LTV_BUFFER_BPS) as u32)
            / BPS_DENOMINATOR as u32) as u16;
        let terms = DynamicCollateralTerms {
            max_debt_nad: impact_value
                .saturating_mul(max_cf_bps as u128)
                .checked_div(BPS_DENOMINATOR as u128)
                .unwrap_or(0),
            max_cf_bps,
            liquidation_cf_bps,
        };

        Ok(DynamicBorrowTerms {
            max_debt: self.denormalize_amount_floor(terms.max_debt_nad, self.side(debt_asset).asset_decimals)?,
            max_cf_bps: terms.max_cf_bps,
            liquidation_cf_bps: terms.liquidation_cf_bps,
            effective_existing_debt_nad,
            projected_market_health_bps,
            crowding_nad,
        })
    }

    /// Global health is an underwriting input, not collateral ownership. Each
    /// position contributes at most a linear collateral value equal to the
    /// configured multiple of its own debt. The contribution records that
    /// value with its collateral amount, so later reads can cap it again at
    /// the price of the day (DUSK-027). Both the record and the read use the
    /// symmetric EMA: the directional EMA follows a same-slot sale down, so a
    /// third-party write (a one-atom donation, a repayment) at a pushed price
    /// would record a value that undercounts the position after the price
    /// returns (Nemesis R2-LEND-01).
    pub(crate) fn debt_capped_global_health_contribution(
        &self,
        debt_asset: MarketAsset,
        projected_debt: u128,
        total_collateral: u64,
        risk: &Risk,
    ) -> Result<HealthContribution> {
        if projected_debt == 0 || total_collateral == 0 {
            return Ok(HealthContribution::default());
        }
        let collateral_asset = debt_asset.opposite();
        let debt_nad = self.normalize_amount(projected_debt, self.side(debt_asset).asset_decimals)?;
        let value_cap_nad = debt_nad
            .checked_mul(self.config.global_health_contribution_cap_bps as u128)
            .and_then(|value| value.checked_div(BPS_DENOMINATOR as u128))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let price_nad = self.pessimistic_collateral_price_nad(collateral_asset, risk, false) as u128;
        if price_nad == 0 {
            return Ok(HealthContribution::default());
        }
        let collateral_decimals = self.side(collateral_asset).asset_decimals;
        // A cap beyond u128 or beyond a token account cannot bind the
        // position's own collateral, so it saturates instead of reverting the
        // deposit, repayment or withdrawal that recomputes it.
        let collateral_cap_nad = mul_div_u128(value_cap_nad, NAD as u128, price_nad).unwrap_or(u128::MAX);
        let collateral = total_collateral.min(saturating_raw_atoms(self, collateral_cap_nad, collateral_decimals)?);
        // The floored value of floored collateral never exceeds the cap; the
        // bound also stands in for a product too wide for u128.
        let value_nad = mul_div_u128(
            self.normalize_amount(collateral as u128, collateral_decimals)?,
            price_nad,
            NAD as u128,
        )
        .unwrap_or(value_cap_nad)
        .min(value_cap_nad);
        Ok(HealthContribution { collateral, value_nad })
    }

    pub(crate) fn is_position_liquidatable_with_risk_and_credit(
        &self,
        borrow_position: &BorrowPosition,
        debt_asset: MarketAsset,
        collateral_exit_credit: u64,
        risk: &Risk,
    ) -> Result<bool> {
        require_gte!(
            borrow_position.collateral(debt_asset.opposite()),
            collateral_exit_credit,
            ErrorCode::BrokenInvariant
        );
        let debt_nad = self.normalize_amount(
            match debt_asset {
                MarketAsset::Base => borrow_position.fixed_base_debt(&self.debt)?,
                MarketAsset::Quote => borrow_position.fixed_quote_debt(&self.debt)?,
            },
            self.side(debt_asset).asset_decimals,
        )?;
        if debt_nad == 0 {
            return Ok(false);
        }
        let liquidation_cf_bps = borrow_position.liquidation_cf_bps(debt_asset);
        if liquidation_cf_bps == 0 {
            return Ok(true);
        }
        let collateral_asset = debt_asset.opposite();
        let collateral_value_nad =
            self.linear_liquidation_collateral_value_nad(collateral_asset, collateral_exit_credit, risk)?;
        Ok(debt_nad.saturating_mul(BPS_DENOMINATOR as u128)
            >= collateral_value_nad.saturating_mul(liquidation_cf_bps as u128))
    }

    /// Protection orders must value the amount a collateral transfer can
    /// actually deliver under the mint's current transfer-fee schedule.
    pub fn borrow_protection_health_bps_with_credit(
        &self,
        position: &BorrowPosition,
        asset: MarketAsset,
        collateral_exit_credit: u64,
    ) -> Result<u64> {
        let debt = match asset {
            MarketAsset::Base => position.fixed_base_debt(&self.debt)?,
            MarketAsset::Quote => position.fixed_quote_debt(&self.debt)?,
        };
        if debt == 0 {
            return Ok(u64::MAX);
        }
        let debt_nad = self.normalize_amount(debt, self.side(asset).asset_decimals)?;
        if debt_nad == 0 {
            return Ok(u64::MAX);
        }
        let value = self.linear_liquidation_collateral_value_nad(
            asset.opposite(),
            collateral_exit_credit,
            &self.current_risk()?,
        )?;
        let capacity = value
            .checked_mul(position.liquidation_cf_bps(asset) as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok((capacity / debt_nad).min(u64::MAX as u128) as u64)
    }

    pub fn is_position_liquidatable_with_credit(
        &self,
        borrow_position: &BorrowPosition,
        debt_asset: MarketAsset,
        collateral_exit_credit: u64,
    ) -> Result<bool> {
        self.is_position_liquidatable_with_risk_and_credit(
            borrow_position,
            debt_asset,
            collateral_exit_credit,
            &self.current_risk()?,
        )
    }

    pub fn reconcile_liquidation_auction(&self, borrow_position: &mut BorrowPosition) -> Result<()> {
        let Some(debt_asset) = borrow_position.active_liquidation_auction_asset()? else {
            return Ok(());
        };
        // Callers without the collateral mint cannot know its current transfer
        // fee. Preserve the auction until a settlement instruction can check
        // the actual exit credit. Zero debt is unconditionally recovered.
        let debt = match debt_asset {
            MarketAsset::Base => borrow_position.fixed_base_debt(&self.debt)?,
            MarketAsset::Quote => borrow_position.fixed_quote_debt(&self.debt)?,
        };
        if debt == 0 {
            borrow_position.clear_liquidation_auction();
        }
        Ok(())
    }

    pub fn reconcile_liquidation_auction_with_credit(
        &self,
        borrow_position: &mut BorrowPosition,
        collateral_exit_credit: u64,
    ) -> Result<()> {
        if self.oracle_price_unavailable() {
            return self.reconcile_liquidation_auction(borrow_position);
        }
        let Some(debt_asset) = borrow_position.active_liquidation_auction_asset()? else {
            return Ok(());
        };
        if !self.is_position_liquidatable_with_credit(borrow_position, debt_asset, collateral_exit_credit)? {
            borrow_position.clear_liquidation_auction();
        }
        Ok(())
    }

    pub fn assert_market_health_with_fees(&self, fees: LendingCollateralFees) -> Result<()> {
        self.assert_market_health_snapshot(&self.market_health_from_risk_with_fees(&self.risk, fees)?)
    }

    pub fn assert_market_health_snapshot(&self, health: &MarketHealth) -> Result<()> {
        if self.debt.fixed_base_shares > 0 {
            require_gte!(
                health.base_debt_health_bps,
                self.config.borrow_market_health_floor_bps as u64,
                ErrorCode::InsufficientMarketHealth
            );
        }
        if self.debt.fixed_quote_shares > 0 {
            require_gte!(
                health.quote_debt_health_bps,
                self.config.borrow_market_health_floor_bps as u64,
                ErrorCode::InsufficientMarketHealth
            );
        }
        Ok(())
    }

    pub(crate) fn collateral_value_nad(
        &self,
        collateral_asset: MarketAsset,
        collateral_amount: u64,
        risk: &Risk,
    ) -> Result<u128> {
        if collateral_amount == 0 {
            return Ok(0);
        }
        let collateral_amount_nad =
            self.normalize_amount(collateral_amount as u128, self.side(collateral_asset).asset_decimals)?;
        let (geometry, point, direction) = self
            .pessimistic_borrow_cpmm(collateral_asset, risk, true)?
            .ok_or(ErrorCode::BrokenInvariant)?;
        geometry
            .quote_exact_in(point, collateral_amount_nad, direction)
            .map(|quote| quote.amount_out)
    }

    /// Liquidatability is a linear collateral test at the symmetric EMA.
    /// Depth and trade slippage belong to execution pricing, not the trigger.
    pub(crate) fn linear_liquidation_collateral_value_nad(
        &self,
        collateral_asset: MarketAsset,
        collateral_amount: u64,
        risk: &Risk,
    ) -> Result<u128> {
        let collateral_amount_nad =
            self.normalize_amount(collateral_amount as u128, self.side(collateral_asset).asset_decimals)?;
        let price_nad = self.pessimistic_collateral_price_nad(collateral_asset, risk, false);
        require!(price_nad > 0, ErrorCode::InvalidSettlementPrice);
        mul_div_u128(collateral_amount_nad, price_nad as u128, NAD as u128)
    }

    fn global_side_health(
        &self,
        debt_asset: MarketAsset,
        existing_total_debt_nad: u128,
        projected_total_debt_nad: u128,
        aggregate_contribution: HealthContribution,
        risk: &Risk,
    ) -> Result<GlobalSideHealth> {
        if projected_total_debt_nad == 0 {
            return Ok(GlobalSideHealth::NO_DEBT);
        }
        let collateral_asset = debt_asset.opposite();
        let (collateral_reserve_nad, debt_reserve_nad) =
            self.pessimistic_virtual_reserves_nad(collateral_asset, risk, true)?;
        self.global_side_health_with_virtual_reserves(
            debt_asset,
            existing_total_debt_nad,
            projected_total_debt_nad,
            aggregate_contribution,
            risk,
            collateral_reserve_nad,
            debt_reserve_nad,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn global_side_health_with_virtual_reserves(
        &self,
        debt_asset: MarketAsset,
        existing_total_debt_nad: u128,
        projected_total_debt_nad: u128,
        aggregate_contribution: HealthContribution,
        risk: &Risk,
        collateral_reserve_nad: u128,
        debt_reserve_nad: u128,
    ) -> Result<GlobalSideHealth> {
        if projected_total_debt_nad == 0 {
            return Ok(GlobalSideHealth::NO_DEBT);
        }
        let collateral_asset = debt_asset.opposite();
        if projected_total_debt_nad >= debt_reserve_nad {
            return Ok(GlobalSideHealth::beyond_copy(existing_total_debt_nad));
        }
        let geometry = ConcentratedCurveGeometry::cpmm();
        let (point, direction) = match collateral_asset {
            MarketAsset::Base => (
                ConcentratedCurvePoint {
                    base_reserve: collateral_reserve_nad,
                    quote_reserve: debt_reserve_nad,
                },
                ConcentratedCurveDirection::BaseToQuote,
            ),
            MarketAsset::Quote => (
                ConcentratedCurvePoint {
                    base_reserve: debt_reserve_nad,
                    quote_reserve: collateral_reserve_nad,
                },
                ConcentratedCurveDirection::QuoteToBase,
            ),
        };
        let required_collateral_nad = match geometry.quote_exact_out(point, projected_total_debt_nad, direction) {
            Ok(quote) => quote.amount_in,
            // Within a sliver of the debt reserve the required collateral no
            // longer fits u128. Health there is zero, as at the reserve.
            Err(anchor_lang::error::Error::AnchorError(detail))
                if detail.error_code_number == u32::from(ErrorCode::OutputAmountOverflow)
                    || detail.error_code_number == u32::from(ErrorCode::MarketMathOverflow) =>
            {
                return Ok(GlobalSideHealth::beyond_copy(existing_total_debt_nad));
            }
            Err(error) => return Err(error),
        };
        let stored_contribution_nad = self.normalize_amount(
            aggregate_contribution.collateral as u128,
            self.side(collateral_asset).asset_decimals,
        )?;
        let contribution_value_cap_nad = projected_total_debt_nad
            .checked_mul(self.config.global_health_contribution_cap_bps as u128)
            .and_then(|value| value.checked_div(BPS_DENOMINATOR as u128))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        // A contribution is capped both when it is recorded and when it is
        // consumed, so collateral appreciation cannot stale the 150% bound.
        // At consumption the side counts no more collateral than its recorded
        // value buys at today's price. A position capped at a lower price is
        // then worth its cap, not its stored amount, and the unused room
        // under other positions' caps cannot absorb the excess (DUSK-027).
        // This undercounts a position recorded under its cap whose
        // collateral has since gained value, until the position is next
        // written. Today's price is the symmetric EMA, as at recording, so a
        // same-slot sale cannot move the cap (Nemesis R2-LEND-02).
        let counted_value_nad = aggregate_contribution.value_nad.min(contribution_value_cap_nad);
        let collateral_price_nad = self.pessimistic_collateral_price_nad(collateral_asset, risk, false) as u128;
        let current_contribution_cap_nad = if collateral_price_nad == 0 {
            0
        } else {
            // A cap beyond u128 cannot bind the stored contribution below.
            mul_div_u128(counted_value_nad, NAD as u128, collateral_price_nad).unwrap_or(u128::MAX)
        };
        let contribution_nad = stored_contribution_nad.min(current_contribution_cap_nad);
        if contribution_nad == 0 {
            return Ok(GlobalSideHealth {
                effective_existing_debt_nad: existing_total_debt_nad,
                health_bps: 0,
                required_collateral_nad,
                counted_collateral_nad: 0,
            });
        }
        let market_health_bps = u64::try_from(
            contribution_nad
                .checked_mul(BPS_DENOMINATOR as u128)
                .and_then(|value| value.checked_div(required_collateral_nad))
                .ok_or(ErrorCode::MarketMathOverflow)?,
        )
        .unwrap_or(u64::MAX);
        let effective_existing_debt_nad = if required_collateral_nad >= contribution_nad {
            existing_total_debt_nad
        } else {
            mul_div_ceil_u128(existing_total_debt_nad, required_collateral_nad, contribution_nad)?
        };
        Ok(GlobalSideHealth {
            effective_existing_debt_nad,
            health_bps: market_health_bps,
            required_collateral_nad,
            counted_collateral_nad: contribution_nad,
        })
    }

    pub(crate) fn pessimistic_virtual_reserves_nad(
        &self,
        collateral_asset: MarketAsset,
        risk: &Risk,
        include_directional_ema: bool,
    ) -> Result<(u128, u128)> {
        let (_, point, _) = self
            .pessimistic_borrow_cpmm(collateral_asset, risk, include_directional_ema)?
            .ok_or(ErrorCode::BrokenInvariant)?;
        Ok(match collateral_asset {
            MarketAsset::Base => (point.base_reserve, point.quote_reserve),
            MarketAsset::Quote => (point.quote_reserve, point.base_reserve),
        })
    }

    pub(crate) fn pessimistic_collateral_price_nad(
        &self,
        collateral_asset: MarketAsset,
        risk: &Risk,
        include_directional_ema: bool,
    ) -> u64 {
        let (symmetric, directional) = match collateral_asset {
            MarketAsset::Base => (risk.base_price_ema_nad, risk.directional_base_price_ema_nad),
            MarketAsset::Quote => (risk.quote_price_ema_nad, risk.directional_quote_price_ema_nad),
        };
        if include_directional_ema {
            symmetric.min(directional)
        } else {
            symmetric
        }
    }

    /// Daily-limit depth of each borrowable side. Each side is priced at its
    /// own borrow direction's pessimistic point, whose collateral is the
    /// opposite asset; `pessimistic_virtual_reserves_nad` returns
    /// `(collateral, debt)` reserves for that collateral.
    pub(crate) fn pessimistic_borrow_reserve_depths(&self, risk: &Risk) -> Result<(u64, u64)> {
        let (_, base_nad) = self.pessimistic_virtual_reserves_nad(MarketAsset::Quote, risk, true)?;
        let (_, quote_nad) = self.pessimistic_virtual_reserves_nad(MarketAsset::Base, risk, true)?;
        // A virtual reserve at a mark far from spot can exceed any token
        // account; the actual curve reserve bounds each depth.
        Ok((
            saturating_raw_atoms(self, base_nad, self.base_side.asset_decimals)?
                .min(self.curve_reserve(MarketAsset::Base)?),
            saturating_raw_atoms(self, quote_nad, self.quote_side.asset_decimals)?
                .min(self.curve_reserve(MarketAsset::Quote)?),
        ))
    }

    pub(crate) fn daily_limit_for_side(&self, market_asset: MarketAsset, limit_bps: u16) -> Result<u64> {
        let (base_depth, quote_depth) = self.pessimistic_borrow_reserve_depths(&self.risk)?;
        let depth = match market_asset {
            MarketAsset::Base => base_depth,
            MarketAsset::Quote => quote_depth,
        };
        u64::try_from(
            (depth as u128)
                .checked_mul(limit_bps as u128)
                .and_then(|value| value.checked_div(BPS_DENOMINATOR as u128))
                .ok_or(ErrorCode::MarketMathOverflow)?,
        )
        .map_err(|_| ErrorCode::MarketMathOverflow.into())
    }
}

impl DailyBorrowBucket {
    pub fn decay_to_slot(&mut self, limit: u64, current_slot: u64) -> Result<()> {
        let elapsed_ms = slots_to_ms(self.last_decay_slot, current_slot).ok_or(ErrorCode::InvalidArgument)?;
        if self.borrowed_bucket == 0 {
            self.decay_remainder_ms = 0;
        } else if elapsed_ms > 0 {
            let released_numerator = (limit as u128)
                .checked_mul(elapsed_ms as u128)
                .and_then(|value| value.checked_add(self.decay_remainder_ms as u128))
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let released = released_numerator / MS_PER_DAY as u128;
            if released >= self.borrowed_bucket as u128 {
                self.borrowed_bucket = 0;
                self.decay_remainder_ms = 0;
            } else {
                let released = u64::try_from(released).map_err(|_| ErrorCode::MarketMathOverflow)?;
                self.borrowed_bucket = self
                    .borrowed_bucket
                    .checked_sub(released)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.decay_remainder_ms = u64::try_from(released_numerator % MS_PER_DAY as u128)
                    .map_err(|_| ErrorCode::MarketMathOverflow)?;
            }
        }
        self.last_decay_slot = current_slot;
        Ok(())
    }

    pub fn record_borrow(&mut self, amount: u64, limit: u64, current_slot: u64) -> Result<()> {
        self.decay_to_slot(limit, current_slot)?;
        let next_bucket = self
            .borrowed_bucket
            .checked_add(amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(limit, next_bucket, ErrorCode::DailyLimitExceeded);
        self.borrowed_bucket = next_bucket;
        Ok(())
    }

    /// Repaid public principal frees today's capacity again, so the limiter
    /// bounds net cash released per day and same-slot borrow/repay loops
    /// cannot fill it. Subtracting before the next decay gives the same bucket
    /// as decaying first: both equal max(0, bucket - released - repaid).
    pub fn record_repayment(&mut self, principal: u64) {
        self.borrowed_bucket = self.borrowed_bucket.saturating_sub(principal);
    }

    pub fn remaining(&self, limit: u64, current_slot: u64) -> Result<u64> {
        let mut decayed = *self;
        decayed.decay_to_slot(limit, current_slot)?;
        Ok(limit.saturating_sub(decayed.borrowed_bucket))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InterestAccrualReceipt {
    pub credit: crate::transitions::InterestCredit,
    pub asset: MarketAsset,
    pub from_slot: u64,
    pub to_slot: u64,
    pub index_before: u128,
    pub index_after: u128,
    pub credit_interest: u128,
    pub margin_interest: u128,
    pub hlp_interest: u128,
}

pub(crate) fn accrue_side<const REPORT: bool>(
    market: &mut Market,
    asset: MarketAsset,
    current_slot: u64,
    rate_input: crate::math::borrow_controller::RiskRateInput,
) -> Result<Option<InterestAccrualReceipt>> {
    let (index, borrow_apr, last_accrual_slot, fixed_shares, isolated_shares) = match asset {
        MarketAsset::Base => (
            market.debt.base_borrow_index_nad,
            market.debt.base_borrow_apr_nad,
            market.debt.base_last_accrual_slot,
            market.debt.fixed_base_shares,
            market.debt.isolated_base_shares,
        ),
        MarketAsset::Quote => (
            market.debt.quote_borrow_index_nad,
            market.debt.quote_borrow_apr_nad,
            market.debt.quote_last_accrual_slot,
            market.debt.fixed_quote_shares,
            market.debt.isolated_quote_shares,
        ),
    };
    require_gte!(current_slot, last_accrual_slot, ErrorCode::InvalidArgument);
    // Interest and the adaptive rate advance with scheduled slot progress,
    // never with the leader-controlled Unix timestamp in the Clock sysvar.

    let hlp_shares = match asset {
        MarketAsset::Base => market.quote_hlp_vault.debt_shares,
        MarketAsset::Quote => market.base_hlp_vault.debt_shares,
    };
    if fixed_shares == 0 && isolated_shares == 0 && hlp_shares == 0 {
        let ledger = &mut market.side_mut(asset).fees.ledger;
        ledger.protocol_borrow_index_q64 = 0;
        ledger.protocol_index_fraction_q64 = 0;
        let next_borrow_apr = borrow_apr;
        match asset {
            MarketAsset::Base => {
                market.debt.base_borrow_apr_nad = next_borrow_apr;
                market.debt.base_last_accrual_slot = current_slot;
                market.debt.base_borrow_index_remainder = 0;
                market.debt.base_borrow_index_nad = NAD as u128;
            }
            MarketAsset::Quote => {
                market.debt.quote_borrow_apr_nad = next_borrow_apr;
                market.debt.quote_last_accrual_slot = current_slot;
                market.debt.quote_borrow_index_remainder = 0;
                market.debt.quote_borrow_index_nad = NAD as u128;
            }
        }
        let ledger = market.side(asset).fees.ledger;
        if ledger.public_recognized != 0 || ledger.funding_recognized != 0 {
            market.recognize_interest(asset)?;
        }
        return Ok(None);
    }
    if current_slot == last_accrual_slot {
        // Debt-share rounding and hLP plans can change outstanding interest
        // within a slot; recognize it without new time.
        market.recognize_interest(asset)?;
        return Ok(None);
    }
    let dt_ms = slots_to_ms(last_accrual_slot, current_slot).ok_or(ErrorCode::MarketMathOverflow)?;
    let (cash, live) = match asset {
        MarketAsset::Base => (
            market.base_side.reserves.cash_reserve as u128,
            market.base_side.reserves.live_reserve,
        ),
        MarketAsset::Quote => (
            market.quote_side.reserves.cash_reserve as u128,
            market.quote_side.reserves.live_reserve,
        ),
    };
    let hlp_live = market.hlp_live_reserve(asset)?;
    let cash_backed_before = live
        .checked_sub(cash)
        .and_then(|value| value.checked_sub(u128::from(market.side(asset).reserves.flash_receivable)))
        .and_then(|value| value.checked_sub(hlp_live))
        .ok_or(ErrorCode::BrokenInvariant)?;
    if fixed_shares == 0 && isolated_shares == 0 {
        require_eq!(cash_backed_before, 0, ErrorCode::BrokenInvariant);
    }
    let hlp_debt_before = if hlp_shares == 0 {
        0
    } else {
        Debt::shares_to_debt(hlp_shares, index)?
    };

    // Funding pays the same indexed rate. Only cash-backed debt accrual grows virtual reserves.
    let fraction = match asset {
        MarketAsset::Base => market.debt.base_borrow_apr_fraction_e18,
        MarketAsset::Quote => market.debt.quote_borrow_apr_fraction_e18,
    };
    let previous_e18 = borrow_apr
        .checked_mul(NAD as u128)
        .and_then(|value| value.checked_add(fraction as u128))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let accrue_for = |slots: u64| -> Result<_> {
        let dt_ms = slots_to_ms(last_accrual_slot, last_accrual_slot + slots).ok_or(ErrorCode::MarketMathOverflow)?;
        crate::math::borrow_controller::accrue_risk_rate(&market.config.irm, previous_e18, rate_input, dt_ms)
    };
    let mut accrual =
        crate::math::borrow_controller::accrue_risk_rate(&market.config.irm, previous_e18, rate_input, dt_ms)?;
    let mut accrued_to_slot = current_slot;
    let bounded = match market.bounded_accrual_index(asset, accrual.integrated_apr_nad_ms)? {
        Some(bounded) => bounded,
        None => {
            // Keep repayment within the transaction compute budget, even after
            // an arbitrarily long idle period. Commit only a verified prefix.
            let elapsed = current_slot - last_accrual_slot;
            let mut fits = 0;
            if elapsed > 1
                && market
                    .bounded_accrual_index(asset, accrue_for(1)?.integrated_apr_nad_ms)?
                    .is_some()
            {
                fits = 1;
                let mut overflows = elapsed;
                for _ in 0..6 {
                    if overflows - fits <= 1 {
                        break;
                    }
                    let middle = fits + (overflows - fits) / 2;
                    if market
                        .bounded_accrual_index(asset, accrue_for(middle)?.integrated_apr_nad_ms)?
                        .is_some()
                    {
                        fits = middle;
                    } else {
                        overflows = middle;
                    }
                }
            }
            accrued_to_slot = last_accrual_slot + fits;
            accrual = accrue_for(fits)?;
            market
                .bounded_accrual_index(asset, accrual.integrated_apr_nad_ms)?
                .ok_or(ErrorCode::BrokenInvariant)?
        }
    };
    let next_borrow_apr = accrual.end_apr_e18 / NAD as u128;
    let next_borrow_apr_fraction = (accrual.end_apr_e18 % NAD as u128) as u64;
    let rate = crate::math::mul_div_u128(
        next_borrow_apr,
        BPS_DENOMINATOR as u128 + market.protocol_interest_markup_bps as u128,
        BPS_DENOMINATOR as u128,
    )?;
    if hlp_shares > 0 {
        let vault = match asset {
            // Quote hLP borrows Base; Base hLP borrows Quote.
            MarketAsset::Base => &mut market.quote_hlp_vault,
            MarketAsset::Quote => &mut market.base_hlp_vault,
        };
        vault.funding_apr_ema_nad = crate::math::risk::ema_u128_including_zero(
            vault.funding_apr_ema_nad,
            rate,
            vault.funding_apr_ema_last_slot,
            current_slot,
            HLP_FUNDING_APR_EMA_HALF_LIFE_MS,
        );
        vault.funding_apr_ema_last_slot = current_slot;
    }
    let (next_index, next_remainder, debt_after) = bounded;
    let markup = u128::from(market.protocol_interest_markup_bps);
    if markup > 0 {
        let denominator = (u128::from(BPS_DENOMINATOR) + markup) * u128::from(NAD);
        let (whole, rem) = crate::math::mul_div_rem_u128(next_index - index, markup << 64, denominator)?;
        let ledger = &mut market.side_mut(asset).fees.ledger;
        let fraction = ((rem << 64) / denominator) + u128::from(ledger.protocol_index_fraction_q64);
        ledger.protocol_borrow_index_q64 = ledger
            .protocol_borrow_index_q64
            .checked_add(whole)
            .and_then(|v| v.checked_add(fraction >> 64))
            .ok_or(ErrorCode::DebtMathOverflow)?;
        ledger.protocol_index_fraction_q64 = fraction as u64;
    }
    // Fixed and isolated buckets remain separately floored. Combined
    // conversion would manufacture an atom at some index boundaries.
    let [fixed_after, isolated_after, hlp_after] = debt_after;
    let accrued_interest = fixed_after
        .checked_add(isolated_after)
        .and_then(|after| after.checked_sub(cash_backed_before))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    if accrued_interest > 0 {
        let side = market.side_mut(asset);
        side.reserves.live_reserve = side
            .reserves
            .live_reserve
            .checked_add(accrued_interest)
            .ok_or(ErrorCode::ReserveOverflow)?;
    }

    match asset {
        MarketAsset::Base => {
            market.debt.base_borrow_index_nad = next_index;
            market.debt.base_borrow_index_remainder = next_remainder;
            market.debt.base_borrow_apr_nad = next_borrow_apr;
            market.debt.base_borrow_apr_fraction_e18 = next_borrow_apr_fraction;
            market.debt.base_last_accrual_slot = accrued_to_slot;
        }
        MarketAsset::Quote => {
            market.debt.quote_borrow_index_nad = next_index;
            market.debt.quote_borrow_index_remainder = next_remainder;
            market.debt.quote_borrow_apr_nad = next_borrow_apr;
            market.debt.quote_borrow_apr_fraction_e18 = next_borrow_apr_fraction;
            market.debt.quote_last_accrual_slot = accrued_to_slot;
        }
    }
    let credit = market.recognize_accrued_interest(asset)?;
    if !REPORT {
        return Ok(None);
    }
    let receipt = InterestAccrualReceipt {
        credit,
        asset,
        from_slot: last_accrual_slot,
        to_slot: accrued_to_slot,
        index_before: index,
        index_after: next_index,
        credit_interest: fixed_after
            .checked_sub(Debt::shares_to_debt(fixed_shares, index)?)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        margin_interest: isolated_after
            .checked_sub(Debt::shares_to_debt(isolated_shares, index)?)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        hlp_interest: hlp_after
            .checked_sub(hlp_debt_before)
            .ok_or(ErrorCode::MarketMathOverflow)?,
    };
    Ok((receipt.credit_interest > 0 || receipt.margin_interest > 0 || receipt.hlp_interest > 0).then_some(receipt))
}

pub(crate) fn total_cash_backed_borrowed(market: &Market, asset: MarketAsset, index_nad: u128) -> Result<u128> {
    let (margin_fixed, isolated) = match asset {
        MarketAsset::Base => (market.debt.fixed_base_shares, market.debt.isolated_base_shares),
        MarketAsset::Quote => (market.debt.fixed_quote_shares, market.debt.isolated_quote_shares),
    };
    let margin_fixed_debt = Debt::shares_to_debt(margin_fixed, index_nad)?;
    let isolated_debt = Debt::shares_to_debt(isolated, index_nad)?;
    margin_fixed_debt
        .checked_add(isolated_debt)
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

impl Market {
    /// Accrue borrow interest up to the current slot. Should be called before any
    /// debt-dependent computation in an instruction (borrow/repay, hedge,
    /// liquidation, yield claims, swaps, and liquidity changes).
    pub fn accrue_interest(&mut self) -> Result<()> {
        let current_slot = Clock::get()?.slot;
        self.accrue_interest_to_slot(current_slot)
    }

    /// Refreshes position-risk inputs on a disposable market copy. Both borrow
    /// and leverage protection must read the current symmetric EMA after the
    /// AMM clock advances. The snapshot does not settle hLP NAV or yield.
    /// Never use this to settle persistent state.
    pub fn prepare_position_protection_snapshot(&mut self, current_slot: u64) -> Result<()> {
        self.assert_current_version()?;
        self.accrue_interest_to_slot(current_slot)?;
        if self.base_side.reserves.live_reserve > 0 && self.quote_side.reserves.live_reserve > 0 && !self.curve_wiped()
        {
            self.advance_amm_clock(current_slot)?;
            self.freeze_negative_hlp_vaults()?;
        }
        self.refresh_risk_at_slot(current_slot)?;
        Ok(())
    }

    /// LP deposits and exits first apply a due, funded recenter through the
    /// same one-per-slot controller path swaps use, so retained surcharge it
    /// deploys reaches the holders who earned it before ownership changes.
    /// A failed attempt schedules the target for a later slot, so no later
    /// operation in this slot can deploy a bucket an entrant did not pay for;
    /// entry pricing values any bucket that remains.
    pub fn update_for_liquidity_change(&mut self) -> Result<()> {
        self.assert_current_version()?;
        let current_slot = Clock::get()?.slot;
        if self.amm.initialized
            && self.base_side.reserves.live_reserve > 0
            && self.quote_side.reserves.live_reserve > 0
            && !self.curve_wiped()
        {
            self.accrue_interest_to_slot(current_slot)?;
            self.prepare_amm_for_swap(current_slot)?;
            self.advance_one_amm_controller_target(current_slot)?;
        }
        self.update()
    }

    pub fn update(&mut self) -> Result<()> {
        self.update_at_slot(Clock::get()?.slot)
    }

    pub(crate) fn update_at_slot(&mut self, current_slot: u64) -> Result<()> {
        self.assert_current_version()?;
        self.accrue_interest_to_slot(current_slot)?;
        // The last external srLP burn deliberately clears the AMM. Do not
        // rebuild a concentrated curve from locked dust before a reseeding
        // deposit can restore its depth. Reuse the terminal checkpoint's
        // debt, custody and hLP checks rather than treating dust as new risk.
        if !self.amm.initialized && self.base_side.shares.srlp_supply == crate::constants::MIN_LIQUIDITY {
            return self.finalize_amm_transition_and_observe_risk(current_slot);
        }
        if self.curve_wiped() {
            return self.observe_wiped_curve(current_slot);
        }
        if self.base_side.reserves.live_reserve > 0 && self.quote_side.reserves.live_reserve > 0 {
            // hLP exposure is checkpointed from actual state. New hLP entry
            // remains gated while a due concentrated controller target would
            // otherwise price the mint against a stale NAV basis.
            self.advance_amm_clock(current_slot)?;
            self.freeze_negative_hlp_vaults()?;
            let (_, _, price_nad) = self.checkpoint_hlp_vaults_with_price()?;
            let curve_depth_nad = self
                .amm
                .concentrated_curve_cache
                .tail_liquidity
                .checked_add(self.amm.concentrated_curve_cache.concentrated_liquidity)
                .ok_or(ErrorCode::InvariantOverflow)?;
            self.observe_risk_from_concentrated_curve(price_nad, curve_depth_nad, current_slot)?;
            self.risk_revision = self.curve_revision;
        }
        Ok(())
    }

    /// Record each side's principal at the slot's first accrual, before the
    /// slot's first instruction changes it (Nemesis R3-LEV-02).
    pub(crate) fn record_slot_principal(&mut self, current_slot: u64) {
        if self.debt.slot_principal_slot != current_slot {
            self.debt.slot_base_principal = self.debt.principal(MarketAsset::Base);
            self.debt.slot_quote_principal = self.debt.principal(MarketAsset::Quote);
            self.debt.slot_principal_slot = current_slot;
        }
    }

    #[inline(always)]
    pub(crate) fn accrue_interest_to_slot(&mut self, current_slot: u64) -> Result<()> {
        self.record_slot_principal(current_slot);
        self.sync_junior_restriction(current_slot)?;
        // Most scratch quotes share the already-closed slot. Avoid two full
        // debt-kernel calls while preserving their backward-slot checks.
        if self.debt.base_last_accrual_slot == current_slot && self.debt.quote_last_accrual_slot == current_slot {
            // Debt-share rounding and synthetic hedge changes can alter
            // outstanding interest within a slot, even though no new time has
            // elapsed. Recognition is a compare when nothing changed.
            if self.debt.fixed_base_shares != 0
                || self.debt.isolated_base_shares != 0
                || self.quote_hlp_vault.debt_shares != 0
                || self.base_side.fees.ledger.public_recognized != 0
                || self.base_side.fees.ledger.funding_recognized != 0
            {
                self.recognize_interest(MarketAsset::Base)?;
            }
            if self.debt.fixed_quote_shares != 0
                || self.debt.isolated_quote_shares != 0
                || self.base_hlp_vault.debt_shares != 0
                || self.quote_side.fees.ledger.public_recognized != 0
                || self.quote_side.fees.ledger.funding_recognized != 0
            {
                self.recognize_interest(MarketAsset::Quote)?;
            }
            return Ok(());
        }
        let inputs = self.tranche_rate_inputs()?;
        accrue_side::<false>(self, MarketAsset::Base, current_slot, inputs[0])?;
        accrue_side::<false>(self, MarketAsset::Quote, current_slot, inputs[1])?;
        Ok(())
    }

    pub fn deposit_collateral_with_fee(
        &mut self,
        borrow_position: &mut BorrowPosition,
        market_asset: MarketAsset,
        collateral_credit: u64,
        collateral_fee: LeverageCollateralFee,
    ) -> Result<CollateralReceipt> {
        borrow_position.require_idle()?;
        require!(collateral_credit > 0, ErrorCode::AmountZero);
        let projected_collateral = borrow_position
            .collateral(market_asset)
            .checked_add(collateral_credit)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let collateral_exit_credit = collateral_fee.unwind_credit(projected_collateral)?;
        let debt_asset = market_asset.opposite();
        let projected_debt = match debt_asset {
            MarketAsset::Base => borrow_position.fixed_base_debt(&self.debt)?,
            MarketAsset::Quote => borrow_position.fixed_quote_debt(&self.debt)?,
        };
        let target_contribution =
            self.debt_capped_global_health_contribution(debt_asset, projected_debt, projected_collateral, &self.risk)?;

        match market_asset {
            MarketAsset::Base => borrow_position.base_collateral = projected_collateral,
            MarketAsset::Quote => borrow_position.quote_collateral = projected_collateral,
        }
        self.reconcile_global_health_contribution(borrow_position, debt_asset, target_contribution)?;
        self.reconcile_liquidation_auction_with_credit(borrow_position, collateral_exit_credit)?;

        Ok(CollateralReceipt {
            collateral_credit,
            collateral_debit: 0,
            base_collateral: borrow_position.base_collateral,
            quote_collateral: borrow_position.quote_collateral,
            global_health_base_contribution_for_quote_debt: borrow_position
                .global_health_base_contribution_for_quote_debt,
            global_health_quote_contribution_for_base_debt: borrow_position
                .global_health_quote_contribution_for_base_debt,
            base_liquidation_cf_bps: borrow_position.base_liquidation_cf_bps,
            quote_liquidation_cf_bps: borrow_position.quote_liquidation_cf_bps,
        })
    }

    pub fn withdraw_collateral(
        &mut self,
        borrow_position: &mut BorrowPosition,
        market_asset: MarketAsset,
        collateral_debit: u64,
        min_liquidation_cf_bps: u16,
    ) -> Result<CollateralReceipt> {
        self.withdraw_collateral_with_fee(
            borrow_position,
            market_asset,
            collateral_debit,
            LeverageCollateralFee::default(),
            min_liquidation_cf_bps,
        )
    }

    pub fn withdraw_collateral_with_fee(
        &mut self,
        borrow_position: &mut BorrowPosition,
        market_asset: MarketAsset,
        collateral_debit: u64,
        collateral_fee: LeverageCollateralFee,
        min_liquidation_cf_bps: u16,
    ) -> Result<CollateralReceipt> {
        borrow_position.require_idle()?;
        require!(collateral_debit > 0, ErrorCode::AmountZero);
        // A wiped market's risk is frozen at its last observation: a position
        // that still owes either asset cannot raise its loan-to-value against
        // that price. Debt-free positions withdraw; repay first otherwise.
        require!(
            !self.curve_wiped() || (borrow_position.fixed_base_shares == 0 && borrow_position.fixed_quote_shares == 0),
            ErrorCode::InterestDeficit
        );
        let projected_collateral = borrow_position
            .collateral(market_asset)
            .checked_sub(collateral_debit)
            .ok_or(ErrorCode::InsufficientBalance)?;
        let collateral_exit_credit = collateral_fee.unwind_credit(projected_collateral)?;
        let debt_asset = market_asset.opposite();
        if collateral_exit_credit == 0 {
            let debt = match debt_asset {
                MarketAsset::Base => borrow_position.fixed_base_debt(&self.debt)?,
                MarketAsset::Quote => borrow_position.fixed_quote_debt(&self.debt)?,
            };
            require!(debt == 0, ErrorCode::InsufficientMarketHealth);
        }
        let PositionWithdrawalProjection {
            position_debt,
            target_contribution,
            liquidation_cf_bps,
            max_debt,
        } = self.position_withdrawal_projection(borrow_position, market_asset, projected_collateral, collateral_fee)?;
        if position_debt > 0 {
            require_gte!(max_debt as u128, position_debt, ErrorCode::InsufficientMarketHealth);
            require_gte!(liquidation_cf_bps, min_liquidation_cf_bps, ErrorCode::SlippageExceeded);
            require!(
                self.withdrawal_keeps_health_floor(
                    borrow_position,
                    debt_asset,
                    target_contribution,
                    &self.risk,
                    collateral_fee
                )?,
                ErrorCode::InsufficientMarketHealth
            );
        }
        borrow_position.set_liquidation_cf_bps(debt_asset, liquidation_cf_bps);

        match market_asset {
            MarketAsset::Base => borrow_position.base_collateral = projected_collateral,
            MarketAsset::Quote => borrow_position.quote_collateral = projected_collateral,
        }
        self.reconcile_global_health_contribution(borrow_position, debt_asset, target_contribution)?;

        Ok(CollateralReceipt {
            collateral_credit: 0,
            collateral_debit,
            base_collateral: borrow_position.base_collateral,
            quote_collateral: borrow_position.quote_collateral,
            global_health_base_contribution_for_quote_debt: borrow_position
                .global_health_base_contribution_for_quote_debt,
            global_health_quote_contribution_for_base_debt: borrow_position
                .global_health_quote_contribution_for_base_debt,
            base_liquidation_cf_bps: borrow_position.base_liquidation_cf_bps,
            quote_liquidation_cf_bps: borrow_position.quote_liquidation_cf_bps,
        })
    }

    pub fn borrow(
        &mut self,
        borrow_position: &mut BorrowPosition,
        borrow_asset: MarketAsset,
        borrow_amount: u64,
        min_liquidation_cf_bps: u16,
        current_slot: u64,
    ) -> Result<DebtReceipt> {
        self.borrow_with_collateral_fee(
            borrow_position,
            borrow_asset,
            borrow_amount,
            LeverageCollateralFee::default(),
            min_liquidation_cf_bps,
            current_slot,
        )
    }

    pub fn borrow_with_collateral_fee(
        &mut self,
        borrow_position: &mut BorrowPosition,
        borrow_asset: MarketAsset,
        borrow_amount: u64,
        collateral_fee: LeverageCollateralFee,
        min_liquidation_cf_bps: u16,
        current_slot: u64,
    ) -> Result<DebtReceipt> {
        let fees = match borrow_asset.opposite() {
            MarketAsset::Base => LendingCollateralFees {
                base: collateral_fee,
                ..Default::default()
            },
            MarketAsset::Quote => LendingCollateralFees {
                quote: collateral_fee,
                ..Default::default()
            },
        };
        self.borrow_with_market_fees(
            borrow_position,
            borrow_asset,
            borrow_amount,
            fees,
            min_liquidation_cf_bps,
            current_slot,
        )
    }

    pub fn borrow_with_market_fees(
        &mut self,
        borrow_position: &mut BorrowPosition,
        borrow_asset: MarketAsset,
        borrow_amount: u64,
        fees: LendingCollateralFees,
        min_liquidation_cf_bps: u16,
        current_slot: u64,
    ) -> Result<DebtReceipt> {
        // A wiped market's risk is frozen at its last observation; it
        // extends no new credit against that price.
        self.require_no_interest_deficit()?;
        if self.oracle.policy.lambda_bps > 0 {
            self.bounded_curve()?;
        }
        borrow_position.require_idle()?;
        let collateral_fee = fees.for_asset(borrow_asset.opposite());
        require!(borrow_amount > 0, ErrorCode::AmountZero);
        let collateral_amount = borrow_position.collateral(borrow_asset.opposite());
        require!(
            collateral_fee.unwind_credit(collateral_amount)? > 0,
            ErrorCode::InsufficientMarketHealth
        );
        let debt_delta = i128::from(borrow_amount);
        if self.risk.curve_depth_ema_nad == 0 {
            self.refresh_risk_at_slot(current_slot)?;
        }
        let risk = self.risk;
        let current_health = self.market_health_from_risk_with_fees(&risk, fees)?;
        self.assert_market_health_snapshot(&current_health)?;
        let PositionBorrowProjection {
            debt_shares,
            aggregate_debt_increase,
            projected_position_debt,
            target_contribution,
            terms,
        } = self.position_borrow_projection(
            borrow_position,
            borrow_asset,
            borrow_amount,
            collateral_amount,
            collateral_fee,
            &risk,
        )?;
        require_gte!(
            terms.max_debt as u128,
            projected_position_debt,
            ErrorCode::InsufficientMarketHealth
        );
        require_gte!(
            terms.liquidation_cf_bps,
            min_liquidation_cf_bps,
            ErrorCode::SlippageExceeded
        );
        require_gte!(
            terms.projected_market_health_bps,
            self.config.borrow_market_health_floor_bps as u64,
            ErrorCode::InsufficientMarketHealth
        );
        require_gte!(
            self.side(borrow_asset).reserves.cash_reserve,
            borrow_amount,
            ErrorCode::InsufficientBorrowHeadroom
        );
        let mut projected_debt = self.debt;
        match borrow_asset {
            MarketAsset::Base => {
                projected_debt.fixed_base_shares = projected_debt
                    .fixed_base_shares
                    .checked_add(debt_shares)
                    .ok_or(ErrorCode::DebtShareMathOverflow)?;
                projected_debt.fixed_base_principal = projected_debt
                    .fixed_base_principal
                    .checked_add(borrow_amount)
                    .ok_or(ErrorCode::DebtMathOverflow)?;
            }
            MarketAsset::Quote => {
                projected_debt.fixed_quote_shares = projected_debt
                    .fixed_quote_shares
                    .checked_add(debt_shares)
                    .ok_or(ErrorCode::DebtShareMathOverflow)?;
                projected_debt.fixed_quote_principal = projected_debt
                    .fixed_quote_principal
                    .checked_add(borrow_amount)
                    .ok_or(ErrorCode::DebtMathOverflow)?;
            }
        }
        self.check_borrow_debt_domain(borrow_asset, &projected_debt)?;
        let daily_borrow_limit = self.daily_limit_for_side(borrow_asset, self.config.max_daily_borrow_bps)?;
        self.side_mut(borrow_asset).daily_borrow_bucket.record_borrow(
            borrow_amount,
            daily_borrow_limit,
            current_slot,
        )?;
        let debt_side = self.side_mut(borrow_asset);
        debt_side.reserves.cash_reserve = debt_side
            .reserves
            .cash_reserve
            .checked_sub(borrow_amount)
            .ok_or(ErrorCode::CashReserveUnderflow)?;
        if aggregate_debt_increase > borrow_amount {
            debt_side.reserves.live_reserve = debt_side
                .reserves
                .live_reserve
                .checked_add(u128::from(aggregate_debt_increase - borrow_amount))
                .ok_or(ErrorCode::ReserveOverflow)?;
        } else if aggregate_debt_increase < borrow_amount {
            debt_side.reserves.live_reserve = debt_side
                .reserves
                .live_reserve
                .checked_sub(u128::from(borrow_amount - aggregate_debt_increase))
                .ok_or(ErrorCode::ReserveUnderflow)?;
        }

        let held = borrow_position.debt_shares(borrow_asset);
        borrow_position.referral_debt_basis[borrow_asset.code() as usize].issue(
            held,
            debt_shares,
            self.side(borrow_asset).fees.ledger.protocol_borrow_index_q64,
        )?;
        match borrow_asset {
            MarketAsset::Base => {
                borrow_position.fixed_base_shares = borrow_position
                    .fixed_base_shares
                    .checked_add(debt_shares)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.debt.fixed_base_shares = self
                    .debt
                    .fixed_base_shares
                    .checked_add(debt_shares)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
            MarketAsset::Quote => {
                borrow_position.fixed_quote_shares = borrow_position
                    .fixed_quote_shares
                    .checked_add(debt_shares)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.debt.fixed_quote_shares = self
                    .debt
                    .fixed_quote_shares
                    .checked_add(debt_shares)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
        }
        self.debt.add_margin_principal(borrow_asset, borrow_amount)?;
        *borrow_position.principal_mut(borrow_asset) = borrow_position
            .principal(borrow_asset)
            .checked_add(borrow_amount)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let i = borrow_asset.code() as usize;
        borrow_position.principal_basis[i] = borrow_position.principal(borrow_asset);
        borrow_position.share_basis[i] = borrow_position.debt_shares(borrow_asset);
        // Share rounding can put new debt an atom above its principal.
        self.recognize_interest(borrow_asset)?;
        self.reconcile_global_health_contribution(borrow_position, borrow_asset, target_contribution)?;
        borrow_position.set_liquidation_cf_bps(borrow_asset, terms.liquidation_cf_bps);
        borrow_position.liquidation_crowding_nad[borrow_asset.code() as usize] = terms.crowding_nad;
        let market_health = self.market_health()?;
        DebtReceipt::from_market(self, borrow_position, debt_delta, 0, 0, &market_health)
    }

    pub(crate) fn projected_aggregate_global_health_contribution(
        &self,
        borrow_position: &BorrowPosition,
        debt_asset: MarketAsset,
        target_contribution: HealthContribution,
    ) -> Result<HealthContribution> {
        self.debt.global_health_contribution(debt_asset).replacing(
            borrow_position.global_health_contribution(debt_asset),
            target_contribution,
        )
    }

    pub(crate) fn reconcile_global_health_contribution(
        &mut self,
        borrow_position: &mut BorrowPosition,
        debt_asset: MarketAsset,
        target_contribution: HealthContribution,
    ) -> Result<()> {
        let aggregate =
            self.projected_aggregate_global_health_contribution(borrow_position, debt_asset, target_contribution)?;
        let (position_collateral, position_value, aggregate_collateral, aggregate_value) = match debt_asset {
            MarketAsset::Base => (
                &mut borrow_position.global_health_quote_contribution_for_base_debt,
                &mut borrow_position.global_health_quote_value_for_base_debt_nad,
                &mut self.debt.global_health_quote_contribution_for_base_debt,
                &mut self.debt.global_health_quote_value_for_base_debt_nad,
            ),
            MarketAsset::Quote => (
                &mut borrow_position.global_health_base_contribution_for_quote_debt,
                &mut borrow_position.global_health_base_value_for_quote_debt_nad,
                &mut self.debt.global_health_base_contribution_for_quote_debt,
                &mut self.debt.global_health_base_value_for_quote_debt_nad,
            ),
        };
        *position_collateral = target_contribution.collateral;
        *position_value = target_contribution.value_nad;
        *aggregate_collateral = aggregate.collateral;
        *aggregate_value = aggregate.value_nad;
        Ok(())
    }

    /// Native repayment finalizes the curve once, before calculating its final
    /// health contribution. Interest stays in reserve cash; the protocol share
    /// moves to `protocol_pending` and needs no second curve/risk evaluation.
    pub(crate) fn repay_with_finalization_and_fee(
        &mut self,
        borrow_position: &mut BorrowPosition,
        repay_asset: MarketAsset,
        repay_credit: u64,
        collateral_fee: LeverageCollateralFee,
        finalize_at_slot: Option<u64>,
    ) -> Result<DebtReceipt> {
        let curve_reserves_before = self.curve_reserves_nad()?;
        let repayment = self.fixed_repayment_for_max(borrow_position, repay_asset, repay_credit)?;
        // Instruction handlers preview this amount before moving tokens. Keep
        // the state boundary exact so no transferred atom can become an
        // unaccounted donation if state changed unexpectedly.
        require_eq!(repayment.cash_repaid, repay_credit, ErrorCode::BrokenInvariant);
        borrow_position.require_idle()?;
        let aggregate_debt_reduction = self
            .debt
            .fixed_debt_reduction_for_shares(repay_asset, repayment.shares_to_burn)?;
        let (interest_paid, principal_credit) = self.clear_fixed_position_principal(
            borrow_position,
            repay_asset,
            repay_credit,
            repayment.shares_to_burn,
            aggregate_debt_reduction,
        )?;
        self.side_mut(repay_asset)
            .daily_borrow_bucket
            .record_repayment(principal_credit);
        match repay_asset {
            MarketAsset::Base => {
                borrow_position.fixed_base_shares = borrow_position
                    .fixed_base_shares
                    .checked_sub(repayment.shares_to_burn)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.debt.fixed_base_shares = self
                    .debt
                    .fixed_base_shares
                    .checked_sub(repayment.shares_to_burn)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
            MarketAsset::Quote => {
                borrow_position.fixed_quote_shares = borrow_position
                    .fixed_quote_shares
                    .checked_sub(repayment.shares_to_burn)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                self.debt.fixed_quote_shares = self
                    .debt
                    .fixed_quote_shares
                    .checked_sub(repayment.shares_to_burn)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
        }
        let (protocol_paid, _) =
            self.settle_public_debt(repay_asset, repay_credit, interest_paid, aggregate_debt_reduction)?;
        let debt_delta = -i128::from(repayment.position_debt_reduced);
        if let Some(slot) = finalize_at_slot {
            self.finalize_debt_repayment(slot, curve_reserves_before)?;
        } else if self.oracle_price_unavailable() {
            self.finalize_amm_transition(self.last_update_slot)?;
        } else {
            self.refresh_risk()?;
        }
        let debt_after = match repay_asset {
            MarketAsset::Base => borrow_position.fixed_base_debt(&self.debt)?,
            MarketAsset::Quote => borrow_position.fixed_quote_debt(&self.debt)?,
        };
        let collateral_amount = borrow_position.collateral(repay_asset.opposite());
        let target_contribution =
            self.debt_capped_global_health_contribution(repay_asset, debt_after, collateral_amount, &self.risk)?;
        self.reconcile_global_health_contribution(borrow_position, repay_asset, target_contribution)?;
        if debt_after == 0 {
            borrow_position.set_liquidation_cf_bps(repay_asset, 0);
            borrow_position.clear_referral_binding(repay_asset);
        }
        self.reconcile_liquidation_auction_with_credit(
            borrow_position,
            collateral_fee.unwind_credit(collateral_amount)?,
        )?;
        let market_health = self.market_health()?;
        let mut receipt = DebtReceipt::from_market(
            self,
            borrow_position,
            debt_delta,
            repayment.cash_repaid,
            interest_paid,
            &market_health,
        )?;
        receipt.protocol_paid = protocol_paid;
        Ok(receipt)
    }

    pub fn fixed_repayment_for_max(
        &self,
        borrow_position: &BorrowPosition,
        repay_asset: MarketAsset,
        max_repay_amount: u64,
    ) -> Result<DebtRepaymentQuote> {
        let (position_shares, aggregate_shares, borrow_index_nad) = match repay_asset {
            MarketAsset::Base => (
                borrow_position.fixed_base_shares,
                self.debt.fixed_base_shares,
                self.debt.base_borrow_index_nad,
            ),
            MarketAsset::Quote => (
                borrow_position.fixed_quote_shares,
                self.debt.fixed_quote_shares,
                self.debt.quote_borrow_index_nad,
            ),
        };
        Debt::repayment_for_max(position_shares, aggregate_shares, borrow_index_nad, max_repay_amount)
    }

    /// Realize a public borrower's own principal. Market shares and liquidity
    /// remain pooled; only the principal/interest classification is local.
    pub(crate) fn clear_fixed_position_principal(
        &mut self,
        position: &mut BorrowPosition,
        asset: MarketAsset,
        cash_repaid: u64,
        shares_to_burn: u128,
        aggregate_debt_reduction: u64,
    ) -> Result<(u64, u64)> {
        require_gte!(aggregate_debt_reduction, cash_repaid, ErrorCode::DebtMathOverflow);
        let removed = position.principal_for_share_burn(&self.debt, asset, shares_to_burn, aggregate_debt_reduction)?;
        *position.principal_mut(asset) = position
            .principal(asset)
            .checked_sub(removed)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let aggregate = match asset {
            MarketAsset::Base => &mut self.debt.fixed_base_principal,
            MarketAsset::Quote => &mut self.debt.fixed_quote_principal,
        };
        *aggregate = aggregate.checked_sub(removed).ok_or(ErrorCode::DebtMathOverflow)?;
        let principal_credit = removed.min(cash_repaid);
        Ok((cash_repaid - principal_credit, principal_credit))
    }

    /// Public utilization used by parameter execution and curve ramps.
    pub fn lending_utilization_bps(&self, asset: MarketAsset) -> Result<u64> {
        let public_debt = total_cash_backed_borrowed(self, asset, self.debt.borrow_index(asset))?;
        utilization_bps(public_debt, self.side(asset).reserves.cash_reserve as u128)
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct MarketHealth {
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub effective_base_debt_nad: u128,
    pub effective_quote_debt_nad: u128,
    pub base_debt_health_bps: u64,
    pub quote_debt_health_bps: u64,
    /// Quote collateral, at the market amount scale, that the pessimistic
    /// CPMM copy needs to buy all base borrow debt: the denominator of
    /// `base_debt_health_bps`. 0 with no base borrow debt; `u128::MAX` where
    /// no collateral covers the debt (it reaches the copy's base reserve),
    /// and health is 0.
    pub required_quote_collateral_for_base_debt_nad: u128,
    /// The same for quote borrow debt, in base collateral.
    pub required_base_collateral_for_quote_debt_nad: u128,
    /// Quote collateral, at the market amount scale, that health counts for
    /// base borrow debt: the recorded contribution after the read-time caps
    /// (DUSK-027), the numerator of `base_debt_health_bps`. 0 with no base
    /// borrow debt, and not measured (0) where required is `u128::MAX`. Before transfer-fee haircuts.
    pub counted_quote_collateral_for_base_debt_nad: u128,
    /// The same for quote borrow debt, in base collateral.
    pub counted_base_collateral_for_quote_debt_nad: u128,
}

/// One debt side's global health and the two collateral amounts it compares,
/// both at the market amount scale: `health_bps` is `counted * BPS /
/// required`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GlobalSideHealth {
    pub effective_existing_debt_nad: u128,
    pub health_bps: u64,
    pub required_collateral_nad: u128,
    pub counted_collateral_nad: u128,
}

impl GlobalSideHealth {
    const NO_DEBT: Self = Self {
        effective_existing_debt_nad: 0,
        health_bps: u64::MAX,
        required_collateral_nad: 0,
        counted_collateral_nad: 0,
    };

    /// The debt reaches the pessimistic copy's debt reserve, or needs more
    /// collateral than u128 holds: no collateral covers it.
    fn beyond_copy(existing_total_debt_nad: u128) -> Self {
        Self {
            effective_existing_debt_nad: existing_total_debt_nad,
            health_bps: 0,
            required_collateral_nad: u128::MAX,
            counted_collateral_nad: 0,
        }
    }
}

#[cfg(test)]
mod limits_tests {
    include!("../../tests/transitions/lending_limits.rs");
}

#[cfg(test)]
mod market_interest_tests {
    include!("../../tests/transitions/lending_interest.rs");
}

#[cfg(test)]
include!("../../tests/support/lending.rs");

/// Base-price curve coordinate of a collateral mark, both in NAD. Quote
/// collateral is executed quote-to-base, so its reciprocal is rounded up:
/// a higher base price values the quote collateral lower, never above the
/// mark health uses. Shared by lending admission and the EMA liquidation curve.
pub(crate) fn collateral_curve_base_price_nad(
    collateral_asset: MarketAsset,
    collateral_price_nad: u64,
) -> Result<u128> {
    match collateral_asset {
        MarketAsset::Base => Ok(u128::from(collateral_price_nad)),
        MarketAsset::Quote => ceil_div(
            u128::from(NAD)
                .checked_mul(u128::from(NAD))
                .ok_or(ErrorCode::MarketMathOverflow)?,
            u128::from(collateral_price_nad),
        )
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into()),
    }
}

/// Quote price as the reciprocal of a base price, both in NAD. A base mark
/// above NAD² is representable, but its floored reciprocal is zero, which
/// risk observation rejects and which would freeze the market. Such a quote
/// price is below one NAD unit, so it is clamped to the smallest unit.
#[inline(always)]
pub(crate) fn quote_price_from_base_nad(base_price_nad: u64) -> Result<u64> {
    NAD.checked_mul(NAD)
        .and_then(|value| value.checked_div(base_price_nad))
        .map(|value| value.max(1))
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}
