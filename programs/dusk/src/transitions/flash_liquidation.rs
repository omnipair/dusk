use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, NAD},
    errors::ErrorCode,
    math::{mul_div_ceil_u128, mul_div_u128},
    state::*,
    transitions::{
        amm::{prepare_concentrated_cache_and_geometry_at_depth, ConcentratedCurveGeometry, ConcentratedCurvePoint},
        DebtRepaymentQuote, LeverageCollateralFee,
    },
};

/// One burn quoted at the ramp discount, kept for the intervals that share it.
#[derive(Clone, Copy)]
struct RecoveryProofPoint {
    repayment: DebtRepaymentQuote,
    fee: u64,
    health: LiquidationHealth,
    debit: u64,
}

/// Integer burns `lo..=hi` awaiting the first-recovery proof. `at_ramp`
/// records that every burn in it is quoted at the ramp discount.
struct RecoveryProofInterval {
    lo: u128,
    hi: u128,
    low: Option<RecoveryProofPoint>,
    high: Option<RecoveryProofPoint>,
    at_ramp: bool,
}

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
/// changed: the position's health, a risk refresh and the EMA reference
/// curve. Each equals a fresh read. A market mutation clears the health and
/// risk; the curve stays keyed by every input that builds it.
#[derive(Default)]
pub(crate) struct LiquidationReads {
    health: Option<LiquidationHealth>,
    risk: Option<(u64, Risk)>,
    ema_curve: Option<EmaReferenceCurve>,
}

/// The EMA reference curve and the price, depth and shape that determine it.
pub(crate) struct EmaReferenceCurve {
    price: u64,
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

    /// `Market::flash_liquidation_health` of the one position being liquidated.
    pub(crate) fn health(
        &mut self,
        market: &Market,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        fee: LeverageCollateralFee,
    ) -> Result<LiquidationHealth> {
        if let Some(health) = self.health {
            return Ok(health);
        }
        let health = market.flash_liquidation_health_with(position, asset, fee, || self.current_risk(market))?;
        self.health = Some(health);
        Ok(health)
    }

    /// Accrual or an AMM advance may have moved what health and risk read.
    pub(crate) fn market_changed(&mut self) {
        self.health = None;
        self.risk = None;
    }

    /// The EMA reference curve at this price, depth and shape. It is built
    /// again only when one of them changes.
    pub(crate) fn ema_curve(
        &mut self,
        price: u64,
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

    pub(crate) fn quote_flash_liquidation(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        max_repayment: u64,
        full: bool,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
        debt_fee: LeverageCollateralFee,
        now: i64,
        slot: u64,
    ) -> Result<FlashLiquidationQuote> {
        position.require_idle()?;
        let health_before = self.flash_liquidation_health(position, asset, eligibility_fee)?;
        require!(health_before.eligible()?, ErrorCode::PositionNotLiquidatable);
        let mut rates = health_before.rates()?;
        let ramp_discount = rates.buyer_discount_bps;
        let available = position.collateral(asset);
        let full_debt = position.bounded_repayment(self, asset, u64::MAX)?;
        let (collateral_debit, collateral_credit, repayment, fee, owner_surplus, debt_shares_to_burn, remaining_debt) =
            if full {
                require!(health_before.emergency_allowed()?, ErrorCode::PositionNotLiquidatable);
                require!(
                    health_before.debt >= health_before.collateral_value
                        || self.proves_partial_bound(
                            position,
                            asset,
                            collateral_fee,
                            eligibility_fee,
                            debt_fee,
                            now,
                            slot,
                            None,
                            &mut None,
                            &mut LiquidationReads::default(),
                        )?,
                    ErrorCode::LiquidationRepayTooLarge
                );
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
                (
                    available,
                    credit,
                    repayment,
                    fee,
                    surplus - fee,
                    position.shares(asset),
                    0,
                )
            } else {
                let requested = position.bounded_repayment(self, asset, max_repayment)?;
                // A partial retains at least one share. Its remaining debt
                // has no configurable economic minimum; health and recovery
                // checks determine whether the fill is permitted.
                let maximum_burn = position
                    .shares(asset)
                    .checked_sub(1)
                    .ok_or(ErrorCode::InsufficientDebt)?;
                let repay =
                    position.bounded_share_repayment(self, asset, requested.shares_to_burn.min(maximum_burn))?;
                let fee = liquidation_fee(repay.cash_repaid, u64::MAX);
                let affordable = self.partial_flash_discount(
                    position,
                    asset,
                    &repay,
                    fee,
                    ramp_discount,
                    health_before,
                    collateral_fee,
                    eligibility_fee,
                )?;
                let (debit, discount) = affordable.ok_or(ErrorCode::LiquidationDoesNotImproveHealth)?;
                rates.buyer_discount_bps = discount;
                (
                    debit,
                    collateral_fee.unwind_credit(debit)?,
                    repay.cash_repaid,
                    fee,
                    0,
                    repay.shares_to_burn,
                    repay.remaining_position_debt,
                )
            };
        let remaining_collateral = available - collateral_debit;
        let health_after = LiquidationHealth {
            collateral_value: self.liquidation_value(asset, eligibility_fee.unwind_credit(remaining_collateral)?)?,
            debt: remaining_debt,
            maintenance_bps: position.maintenance(asset, remaining_collateral.max(1))?,
        };
        if !full {
            require!(
                health_before.improves(health_after)?,
                ErrorCode::LiquidationDoesNotImproveHealth
            );
            if debt_shares_to_burn > 1 {
                self.require_first_flash_recovery(
                    position,
                    asset,
                    debt_shares_to_burn,
                    ramp_discount,
                    health_before,
                    collateral_fee,
                    eligibility_fee,
                )?;
            }
        }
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

    /// Highest buyer discount, at most `ramp_discount`, at which burning
    /// `repay` improves health; the partial quote executes at exactly this
    /// discount. Returns its collateral debit, or `None` when no discount
    /// improves health and the burn cannot be quoted.
    ///
    /// Search the finite discount domain from high to low. Each interval
    /// combines its best remaining value and lowest MM; if even that state
    /// cannot improve, every discount in it fails. This prunes flat-tier
    /// ranges without assuming monotone health across rounded
    /// maintenance-tier boundaries.
    #[allow(clippy::too_many_arguments)]
    fn partial_flash_discount(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        repay: &DebtRepaymentQuote,
        fee: u64,
        ramp_discount: u16,
        health_before: LiquidationHealth,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
    ) -> Result<Option<(u64, u16)>> {
        let available = position.collateral(asset);
        let risk = self.current_risk()?;
        let price = self.pessimistic_collateral_price_nad(asset.opposite(), &risk, false);
        let debit_at = |discount| {
            self.flash_collateral_debit_at_price(asset, repay.cash_repaid, fee, discount, collateral_fee, price)
        };
        let mut pending = Vec::with_capacity(10);
        // Preserve the cheap common case: the ramp maximum already
        // works. Only search lower intervals when that exact rate fails.
        if ramp_discount > LIQUIDATION_MINIMUM_DISCOUNT_BPS {
            pending.push((LIQUIDATION_MINIMUM_DISCOUNT_BPS, ramp_discount - 1, None, None));
        }
        pending.push((ramp_discount, ramp_discount, None, None));
        while let Some((low, high, low_debit, high_debit)) = pending.pop() {
            let low_debit = match low_debit {
                Some(value) => value,
                None => debit_at(low)?,
            };
            if low_debit >= available {
                continue;
            }
            let high_debit = match high_debit {
                Some(value) => value,
                None => debit_at(high)?,
            };
            let optimistic = LiquidationHealth {
                collateral_value: self.denormalize_amount_floor(
                    self.linear_liquidation_collateral_value_nad(
                        asset.opposite(),
                        eligibility_fee.unwind_credit(available - low_debit)?,
                        &risk,
                    )?,
                    self.side(asset).asset_decimals,
                )?,
                debt: repay.remaining_position_debt,
                maintenance_bps: position.maintenance(asset, available.saturating_sub(high_debit).max(1))?,
            };
            if !health_before.improves(optimistic)? {
                continue;
            }
            if low == high {
                return Ok(Some((low_debit, low)));
            }
            let middle = low + (high - low) / 2;
            pending.push((low, middle, Some(low_debit), None));
            pending.push((middle + 1, high, None, Some(high_debit)));
        }
        Ok(None)
    }

    /// Certify the first recovery crossing over all smaller integer share
    /// burns. A local predecessor check is insufficient: atom rounding can
    /// cross, dip below the target, and cross again at a larger sale.
    ///
    /// Each smaller burn is judged at the discount its own partial quote
    /// would select, which can be lower than the requested burn's: a lower
    /// discount sells less collateral, so a smaller burn may already recover
    /// where the requested burn's discount says it does not.
    ///
    /// Most intervals are bounded at the ramp. `partial_flash_discount` tries
    /// the ramp first, so a burn whose ramp debit fits the collateral and
    /// improves health is quoted at exactly the ramp. When the interval's
    /// least favourable ramp state still improves health, every burn in it
    /// is quoted at the ramp, and only the ramp can recover it. That state
    /// combines the largest burn's collateral value with the smallest
    /// burn's debt and maintenance; `improves` rises with value and falls
    /// with debt and maintenance. Other intervals keep the bound that holds
    /// at every admissible discount, which leaves the most collateral at the
    /// 0.5% minimum. Without collateral transfer fees, equity at the ramp
    /// rises with the burn only by a few atoms of rounding, which bounds both
    /// tests far more tightly over wide intervals. Each endpoint's ramp quote
    /// is computed once and passed to the halves that share it.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn require_first_flash_recovery(
        &self,
        position: &LiquidationPositionRef<'_>,
        asset: MarketAsset,
        shares: u128,
        ramp_discount: u16,
        health_before: LiquidationHealth,
        collateral_fee: LeverageCollateralFee,
        eligibility_fee: LeverageCollateralFee,
    ) -> Result<()> {
        let available = position.collateral(asset);
        let risk = self.current_risk()?;
        let price = self.pessimistic_collateral_price_nad(asset.opposite(), &risk, false);
        let health_at = |repayment: &DebtRepaymentQuote, fee: u64, discount| -> Result<(LiquidationHealth, u64)> {
            let debit = self.flash_collateral_debit_at_price(
                asset,
                repayment.cash_repaid,
                fee,
                discount,
                collateral_fee,
                price,
            )?;
            let remaining = available.saturating_sub(debit);
            let health = LiquidationHealth {
                collateral_value: self.denormalize_amount_floor(
                    self.linear_liquidation_collateral_value_nad(
                        asset.opposite(),
                        eligibility_fee.unwind_credit(remaining)?,
                        &risk,
                    )?,
                    self.side(asset).asset_decimals,
                )?,
                debt: repayment.remaining_position_debt,
                maintenance_bps: position.maintenance(asset, remaining.max(1))?,
            };
            Ok((health, debit))
        };
        // Without collateral transfer fees, equity at the ramp rises with the
        // burn only by rounding: each extra share takes at least its debt in
        // collateral value, since the repayment, the fee and the discount are
        // all paid in collateral. For burns b <= b', equity after b' is below
        // equity after b plus this slack: three debt atoms (debt and
        // repayment rounding and the value floor) and the value of two
        // collateral atoms (the debit ceiling).
        let equity_slack = if collateral_fee.haircut_bps() == 0 && eligibility_fee.haircut_bps() == 0 {
            let two_atoms = self.denormalize_amount_ceil(
                mul_div_ceil_u128(
                    self.normalize_amount(2, self.side(asset.opposite()).asset_decimals)?,
                    u128::from(price),
                    u128::from(NAD),
                )?,
                self.side(asset).asset_decimals,
            )?;
            Some(i128::from(two_atoms) + 3)
        } else {
            None
        };
        let equity = |health: &LiquidationHealth| i128::from(health.collateral_value) - i128::from(health.debt);
        // A burn's repayment and fee, with its health and collateral debit
        // at the ramp.
        let at_ramp = |burn| -> Result<RecoveryProofPoint> {
            let repayment = position.bounded_share_repayment(self, asset, burn)?;
            let fee = liquidation_fee(repayment.cash_repaid, u64::MAX);
            let (health, debit) = health_at(&repayment, fee, ramp_discount)?;
            Ok(RecoveryProofPoint {
                repayment,
                fee,
                health,
                debit,
            })
        };
        let mut pending = vec![RecoveryProofInterval {
            lo: 1,
            hi: shares - 1,
            low: None,
            high: None,
            at_ramp: false,
        }];
        for _ in 0..2048 {
            let Some(interval) = pending.pop() else {
                return Ok(());
            };
            let (lo, hi) = (interval.lo, interval.hi);
            let low = match interval.low {
                Some(point) => point,
                None => at_ramp(lo)?,
            };
            let high = match interval.high {
                Some(point) => point,
                None if lo == hi => low,
                None => at_ramp(hi)?,
            };
            // Debit grows with the burn, so the largest burn's ramp debit
            // bounds every burn's in the interval. Without transfer fees,
            // every burn here also keeps more than the largest burn's equity
            // less the slack, against at most the smallest burn's collateral
            // value and maintenance.
            let least_equity = equity_slack
                .map(|slack| equity(&high.health) - slack)
                .filter(|least| *least >= 0 && high.health.collateral_value > 0);
            let quoted_at_ramp = interval.at_ramp
                || (high.debit < available
                    && (health_before.improves(LiquidationHealth {
                        collateral_value: high.health.collateral_value,
                        debt: low.health.debt,
                        maintenance_bps: low.health.maintenance_bps,
                    })? || match least_equity {
                        Some(least) => health_before.improves(LiquidationHealth {
                            collateral_value: low.health.collateral_value,
                            debt: low.health.collateral_value - least as u64,
                            maintenance_bps: low.health.maintenance_bps,
                        })?,
                        None => false,
                    }));
            // Optimistic over the interval: the most collateral value (the
            // smallest burn at the lowest discount any burn here can be
            // quoted at) and the least debt and maintenance (the largest burn
            // at the ramp, which sells the most collateral).
            let collateral_value = if quoted_at_ramp {
                low.health.collateral_value
            } else {
                health_at(&low.repayment, low.fee, LIQUIDATION_MINIMUM_DISCOUNT_BPS)?
                    .0
                    .collateral_value
            };
            let optimistic = LiquidationHealth {
                collateral_value,
                debt: high.health.debt,
                maintenance_bps: high.health.maintenance_bps,
            };
            // Without transfer fees, a ramp-quoted burn here keeps less than
            // the smallest burn's equity plus the slack, against at least the
            // largest burn's collateral value and maintenance.
            let below_target = quoted_at_ramp
                && high.health.debt > 0
                && equity_slack.is_some_and(|slack| {
                    (equity(&low.health) + slack) * i128::from(BPS_DENOMINATOR)
                        < i128::from(high.health.collateral_value)
                            * i128::from(high.health.maintenance_bps + LIQUIDATION_RECOVERY_BUFFER_BPS)
                });
            if below_target || !optimistic.recovered()? {
                continue;
            }
            if lo == hi {
                // Quoted at the ramp, the optimistic state is this burn's
                // own quote, and it recovers.
                require!(!quoted_at_ramp, ErrorCode::LiquidationRepayTooLarge);
                // The burn's own quote: no improving discount means it is not
                // executable and cannot be an earlier recovery.
                let selected = self.partial_flash_discount(
                    position,
                    asset,
                    &low.repayment,
                    low.fee,
                    ramp_discount,
                    health_before,
                    collateral_fee,
                    eligibility_fee,
                )?;
                if let Some((_, discount)) = selected {
                    require!(
                        !health_at(&low.repayment, low.fee, discount)?.0.recovered()?,
                        ErrorCode::LiquidationRepayTooLarge
                    );
                }
                continue;
            }
            let mid = lo + (hi - lo) / 2;
            pending.push(RecoveryProofInterval {
                lo: mid + 1,
                hi,
                low: None,
                high: Some(high),
                at_ramp: quoted_at_ramp,
            });
            pending.push(RecoveryProofInterval {
                lo,
                hi: mid,
                low: Some(low),
                high: None,
                at_ramp: quoted_at_ramp,
            });
        }
        err!(ErrorCode::LiquidationRepayTooLarge)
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
        price: u64,
    ) -> Result<u64> {
        let obligation = repayment.checked_add(fee).ok_or(ErrorCode::MarketMathOverflow)?;
        // Combine the discount and price before rounding. Converting the resulting
        // ceiling to raw atoms with another ceiling preserves the final integer quote.
        require!(discount < 10_000 && price > 0, ErrorCode::InvalidArgument);
        let normalized_obligation = self.normalize_amount(obligation as u128, self.side(asset).asset_decimals)?;
        let normalized_collateral = mul_div_ceil_u128(
            normalized_obligation,
            10_000 * u128::from(NAD),
            u128::from(10_000 - discount) * u128::from(price),
        )?;
        let credit = self.denormalize_amount_ceil(normalized_collateral, self.side(asset.opposite()).asset_decimals)?;
        collateral_fee.effective_gross_for_credit(credit)
    }
}
