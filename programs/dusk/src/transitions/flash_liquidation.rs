use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, NAD, PRICE_SCALE},
    errors::ErrorCode,
    math::{mul_div_ceil_u128, mul_div_u128},
    state::*,
    transitions::{
        amm::{prepare_concentrated_cache_and_geometry_at_depth, ConcentratedCurveGeometry, ConcentratedCurvePoint},
        DebtRepaymentQuote, LeverageCollateralFee,
    },
};

pub(crate) enum LiquidationPositionRef<'a> {
    Borrow(&'a BorrowPosition),
    Leverage(&'a LeveragePosition),
}

impl LiquidationPositionRef<'_> {
    pub(crate) fn collateral(&self, asset: MarketAsset) -> u64 {
        match self {
            Self::Borrow(p) => p.collateral(asset.opposite()),
            Self::Leverage(p) => p.collateral_amount,
        }
    }

    pub(crate) fn shares(&self, asset: MarketAsset) -> u128 {
        match self {
            Self::Borrow(p) => p.debt_shares(asset),
            Self::Leverage(p) => p.debt_shares,
        }
    }

    pub(crate) fn maintenance(&self, asset: MarketAsset, collateral: u64) -> Result<u16> {
        match self {
            Self::Borrow(p) => Ok(BPS_DENOMINATOR
                .saturating_sub(p.liquidation_cf_bps(asset))
                .clamp(1, 9_999)),
            Self::Leverage(p) => p.margin_terms.maintenance_bps(collateral),
        }
    }

    pub(crate) fn require_idle(&self) -> Result<()> {
        match self {
            Self::Borrow(p) => p.require_idle(),
            Self::Leverage(p) => p.require_idle(),
        }
    }

    /// A flash quote fixes the burned shares. The cash bound rounds those
    /// shares up, so a different aggregate floor phase at settle cannot make
    /// another position's repayment invalidate the quote. Any unused atom
    /// belongs to the liquidated owner, not to the buyer or protocol.
    fn bounded_repayment(&self, market: &Market, asset: MarketAsset, max_amount: u64) -> Result<DebtRepaymentQuote> {
        let index = market.debt.borrow_index(asset);
        require_gte!(index, NAD as u128, ErrorCode::DebtShareDivisionOverflow);
        let shares = mul_div_u128(max_amount as u128, NAD as u128, index)?.min(self.shares(asset));
        self.bounded_share_repayment(market, asset, shares)
    }

    fn bounded_share_repayment(&self, market: &Market, asset: MarketAsset, shares: u128) -> Result<DebtRepaymentQuote> {
        require_gt!(shares, 0, ErrorCode::DebtShareDivisionOverflow);
        let remaining = self
            .shares(asset)
            .checked_sub(shares)
            .ok_or(ErrorCode::InsufficientDebt)?;
        let index = market.debt.borrow_index(asset);
        let remaining_debt = Debt::shares_to_debt(remaining, index)?;
        Ok(DebtRepaymentQuote {
            shares_to_burn: shares,
            cash_repaid: u64::try_from(mul_div_ceil_u128(shares, index, NAD as u128)?)
                .map_err(|_| ErrorCode::DebtMathOverflow)?,
            position_debt_reduced: u64::try_from(Debt::shares_to_debt(self.shares(asset), index)? - remaining_debt)
                .map_err(|_| ErrorCode::DebtMathOverflow)?,
            remaining_position_debt: u64::try_from(remaining_debt).map_err(|_| ErrorCode::DebtMathOverflow)?,
        })
    }
}

/// What one liquidation reads more than once from a market it has not
/// changed: a risk refresh and the EMA reference curve. Each equals a fresh
/// read. A market mutation clears the risk; the curve stays keyed by every
/// input that builds it.
#[derive(Default)]
pub(crate) struct LiquidationReads {
    risk: Option<(u64, Risk)>,
    ema_curve: Option<EmaReferenceCurve>,
}

/// The EMA reference curve and the price, depth and shape that determine it.
pub(crate) struct EmaReferenceCurve {
    price: u128,
    depth: u128,
    pub(crate) cache: ConcentratedCurveCache,
    pub(crate) geometry: ConcentratedCurveGeometry,
    pub(crate) center: ConcentratedCurvePoint,
}

impl LiquidationReads {
    /// `Market::current_risk_at_slot`.
    pub(crate) fn risk_at_slot(&mut self, market: &Market, slot: u64) -> Result<Risk> {
        if let Some((read_slot, risk)) = self.risk {
            if read_slot == slot {
                return Ok(risk);
            }
        }
        let risk = market.current_risk_at_slot(slot)?;
        self.risk = Some((slot, risk));
        Ok(risk)
    }

    /// `Market::current_risk`.
    pub(crate) fn current_risk(&mut self, market: &Market) -> Result<Risk> {
        self.risk_at_slot(market, market.current_risk_slot())
    }

    /// Accrual or an AMM advance may have moved what risk reads.
    pub(crate) fn market_changed(&mut self) {
        self.risk = None;
    }

    /// The EMA reference curve at this price, depth and shape. It is built
    /// again only when one of them changes.
    pub(crate) fn ema_curve(
        &mut self,
        price: u128,
        depth: u128,
        parameters: ConcentratedCurveParameters,
    ) -> Result<&EmaReferenceCurve> {
        let built = self.ema_curve.as_ref().is_some_and(|curve| {
            curve.price == price && curve.depth == depth && curve.cache.parameters() == parameters
        });
        if !built {
            let (cache, geometry) = prepare_concentrated_cache_and_geometry_at_depth(price, depth, parameters)?;
            let center = cache.center_point_with_geometry(price, geometry)?;
            self.ema_curve = Some(EmaReferenceCurve {
                price,
                depth,
                cache,
                geometry,
                center,
            });
        }
        self.ema_curve.as_ref().ok_or_else(|| ErrorCode::BrokenInvariant.into())
    }
}

impl Market {
    pub(crate) fn liquidation_value(&self, asset: MarketAsset, collateral_credit: u64) -> Result<u64> {
        self.liquidation_value_at(asset, collateral_credit, &self.current_risk()?)
    }

    pub(crate) fn liquidation_value_at(&self, asset: MarketAsset, collateral_credit: u64, risk: &Risk) -> Result<u64> {
        let value = self.linear_liquidation_collateral_value_nad(asset.opposite(), collateral_credit, risk)?;
        self.denormalize_amount_floor(value, self.side(asset).asset_decimals)
    }

    pub(crate) fn flash_liquidation_health(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        fee: LeverageCollateralFee,
    ) -> Result<LiquidationHealth> {
        self.flash_liquidation_health_with(position, asset, fee, || self.current_risk())
    }

    /// `risk` is read where the original health read it: once the position
    /// and its collateral credit are known.
    pub(crate) fn flash_liquidation_health_with(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        fee: LeverageCollateralFee,
        risk: impl FnOnce() -> Result<Risk>,
    ) -> Result<LiquidationHealth> {
        if let LiquidationPositionRef::Leverage(p) = position {
            require!(p.debt_asset()? == asset, ErrorCode::InvalidLeveragePosition);
        }
        let collateral = position.collateral(asset);
        let collateral_value = self.liquidation_value_at(asset, fee.unwind_credit(collateral)?, &risk()?)?;
        let debt = u64::try_from(Debt::shares_to_debt(
            position.shares(asset),
            self.debt.borrow_index(asset),
        )?)
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        Ok(LiquidationHealth {
            collateral_value,
            debt,
            maintenance_bps: position.maintenance(asset, collateral.max(1))?,
        })
    }

    /// Quote one flash liquidation.
    ///
    /// A partial burns at most `LIQUIDATION_CLOSE_FACTOR_BPS` of the position's
    /// debt shares (a larger `max_repayment` is clamped), at the ramp
    /// discount, and must improve health. A full close is allowed only when
    /// the position is insolvent or the largest partial the close factor
    /// allows cannot improve health. Neither path searches or proves anything
    /// over other fill sizes; see `docs/LIQUIDATION_CLOSE_FACTOR.md`.
    pub(crate) fn quote_flash_liquidation(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        max_repayment: u64,
        full: bool,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
        debt_fee: LeverageCollateralFee,
    ) -> Result<FlashLiquidationQuote> {
        position.require_idle()?;
        let health_before = self.flash_liquidation_health(position, asset, eligibility_fee)?;
        require!(health_before.eligible()?, ErrorCode::PositionNotLiquidatable);
        let rates = health_before.rates()?;
        let available = position.collateral(asset);
        let close_factor_shares = liquidation_close_factor_cap(position.shares(asset));
        let (collateral_debit, collateral_credit, repayment, fee, owner_surplus, debt_shares_to_burn, health_after) =
            if full {
                // The largest partial the close factor allows, at the ramp
                // discount a partial executes at. While it improves health,
                // liquidation proceeds in partials. An insolvent position
                // closes without quoting it, so no error in that quote can
                // block the close.
                let insolvent = health_before.debt >= health_before.collateral_value;
                let partial_improves = !insolvent && close_factor_shares > 0 && {
                    let repay = position.bounded_share_repayment(self, asset, close_factor_shares)?;
                    let fee = liquidation_fee(repay.cash_repaid, u64::MAX);
                    match self.partial_flash_fill(
                        position,
                        asset,
                        &repay,
                        fee,
                        rates.buyer_discount_bps,
                        collateral_fee,
                        eligibility_fee,
                    )? {
                        Some((_, after)) => health_before.improves(after)?,
                        None => false,
                    }
                };
                require!(insolvent || !partial_improves, ErrorCode::LiquidationRepayTooLarge);
                let full_debt = position.bounded_repayment(self, asset, u64::MAX)?;
                let credit = collateral_fee.unwind_credit(available)?;
                let value = self.liquidation_value(asset, credit)?;
                let purchase = u64::try_from(mul_div_ceil_u128(
                    value as u128,
                    (10_000 - rates.buyer_discount_bps) as u128,
                    10_000,
                )?)
                .map_err(|_| ErrorCode::MarketMathOverflow)?;
                let repayment = purchase.min(full_debt.cash_repaid);
                let surplus = purchase.saturating_sub(repayment);
                let fee = liquidation_fee(repayment, surplus);
                let health_after = LiquidationHealth {
                    collateral_value: self.liquidation_value(asset, eligibility_fee.unwind_credit(0)?)?,
                    debt: 0,
                    maintenance_bps: position.maintenance(asset, 1)?,
                };
                (
                    available,
                    credit,
                    repayment,
                    fee,
                    surplus - fee,
                    position.shares(asset),
                    health_after,
                )
            } else {
                // A partial keeps at least one share and has no economic
                // minimum for the debt it leaves.
                require_gt!(close_factor_shares, 0, ErrorCode::LiquidationRepayTooLarge);
                let requested = position.bounded_repayment(self, asset, max_repayment)?;
                let repay =
                    position.bounded_share_repayment(self, asset, requested.shares_to_burn.min(close_factor_shares))?;
                let fee = liquidation_fee(repay.cash_repaid, u64::MAX);
                let (debit, health_after) = self
                    .partial_flash_fill(
                        position,
                        asset,
                        &repay,
                        fee,
                        rates.buyer_discount_bps,
                        collateral_fee,
                        eligibility_fee,
                    )?
                    .ok_or(ErrorCode::LiquidationDoesNotImproveHealth)?;
                require!(
                    health_before.improves(health_after)?,
                    ErrorCode::LiquidationDoesNotImproveHealth
                );
                (
                    debit,
                    collateral_fee.unwind_credit(debit)?,
                    repay.cash_repaid,
                    fee,
                    0,
                    repay.shares_to_burn,
                    health_after,
                )
            };
        let mut payment = 0_u64;
        // Reserve two owner atoms for aggregate debt/fee rounding at settle.
        // Unused custody is refunded to the buyer. Grossing this reserve up
        // matters for capped transfer fees: splitting one transfer into two
        // may cost more than the reduction in the original transfer. The
        // repayment and the liquidation fee reach the reserve vault in one
        // transfer.
        let owner_bound = owner_surplus.checked_add(2).ok_or(ErrorCode::MarketMathOverflow)?;
        let reserve_credit = repayment.checked_add(fee).ok_or(ErrorCode::MarketMathOverflow)?;
        for net in [reserve_credit, owner_bound] {
            if net > 0 {
                payment = payment
                    .checked_add(debt_fee.effective_gross_for_credit(net)?)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
        }
        Ok(FlashLiquidationQuote {
            full,
            collateral_debit,
            collateral_credit,
            payment,
            repayment,
            owner_surplus,
            fee,
            debt_shares_to_burn,
            health_before,
            health_after,
            rates,
        })
    }

    /// A partial fill that burns `repay` and pays `fee` at `discount`: its
    /// collateral debit and the health it leaves. `None` when the debit would
    /// take all the collateral, since a partial keeps some.
    #[allow(clippy::too_many_arguments)]
    fn partial_flash_fill(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        repay: &DebtRepaymentQuote,
        fee: u64,
        discount: u16,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
    ) -> Result<Option<(u64, LiquidationHealth)>> {
        let available = position.collateral(asset);
        let risk = self.current_risk()?;
        let price = self.pessimistic_collateral_price_e18(asset.opposite(), &risk, false);
        let debit =
            self.flash_collateral_debit_at_price(asset, repay.cash_repaid, fee, discount, collateral_fee, price)?;
        if debit >= available {
            return Ok(None);
        }
        let remaining = available - debit;
        Ok(Some((
            debit,
            LiquidationHealth {
                collateral_value: self.liquidation_value_at(asset, eligibility_fee.unwind_credit(remaining)?, &risk)?,
                debt: repay.remaining_position_debt,
                maintenance_bps: position.maintenance(asset, remaining)?,
            },
        )))
    }

    /// Collateral released for `repayment + fee` at `price` and `discount`.
    ///
    /// Rounding policy: every step rounds up, so the debit is the smallest
    /// whole collateral credit (grossed up for any transfer fee) worth at
    /// least the discounted obligation. A fill therefore releases at most one
    /// collateral atom beyond its fractional quote, plus the transfer-fee
    /// gross-up rounding. That atom goes to the buyer, who already prices
    /// the discount; splitting into partial fills gains at most one atom per
    /// fill, and each fill pays its own transaction cost and must pass the
    /// position's health and recovery checks.
    pub(crate) fn flash_collateral_debit_at_price(
        &self,
        asset: MarketAsset,
        repayment: u64,
        fee: u64,
        discount: u16,
        collateral_fee: LeverageCollateralFee,
        price: u128,
    ) -> Result<u64> {
        let obligation = repayment.checked_add(fee).ok_or(ErrorCode::MarketMathOverflow)?;
        // Combine the discount and price before rounding. Converting the resulting
        // ceiling to raw atoms with another ceiling preserves the final integer quote.
        require!(discount < 10_000 && price > 0, ErrorCode::InvalidArgument);
        let normalized_obligation = self.normalize_amount(obligation as u128, self.side(asset).asset_decimals)?;
        // ceil(obligation * 10_000 * PRICE_SCALE / ((10_000 - discount) * price)):
        // the base amount worth the scaled obligation at the discounted price.
        // The product of the price and the discount factor overflows above a
        // price of about 3.4e34 (Nemesis P154-LEND-01); there nested ceilings
        // give the same integer, ceil(ceil(a / b) / c) = ceil(a / (b c)). Both
        // forms take the wide numerator through `mul_div_ceil_u128`, so neither
        // overflows where the debit fits (Nemesis R154-LEND-01).
        let numerator = 10_000 * PRICE_SCALE;
        let factor = u128::from(10_000 - discount);
        let normalized_collateral = match price.checked_mul(factor) {
            Some(denominator) => mul_div_ceil_u128(normalized_obligation, numerator, denominator)?,
            None => mul_div_ceil_u128(mul_div_ceil_u128(normalized_obligation, numerator, price)?, 1, factor)?,
        };
        let credit = self.denormalize_amount_ceil(normalized_collateral, self.side(asset.opposite()).asset_decimals)?;
        collateral_fee.effective_gross_for_credit(credit)
    }
}
