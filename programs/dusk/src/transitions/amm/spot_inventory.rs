//! Customer fills stay separate from the neutral LP and its indexed funding.
//! Quantities below are signed changes in reserve custody in raw mint atoms.
//! Only the owning vault can realize a surplus or incur a shortfall.
use super::*;
use MarketAsset::{Base, Quote};

const INVENTORY_V1: u16 = 0x4851;
const VAULTS: [MarketAsset; 2] = [Base, Quote];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpotPosition {
    pub base: i128,
    pub quote: i128,
}

impl SpotPosition {
    pub(crate) fn amount(self, asset: MarketAsset) -> i128 {
        match asset {
            Base => self.base,
            Quote => self.quote,
        }
    }

    pub(crate) fn add(&mut self, asset: MarketAsset, delta: i128) -> Result<()> {
        let n = match asset {
            Base => &mut self.base,
            Quote => &mut self.quote,
        };
        *n = n.checked_add(delta).ok_or(ErrorCode::ReserveOverflow)?;
        require!(n.unsigned_abs() <= u128::from(u64::MAX), ErrorCode::ReserveOverflow);
        Ok(())
    }
}

impl HlpFundingLimit {
    pub(crate) fn has_spot_ledger(&self) -> bool {
        self._padding == INVENTORY_V1
    }

    // Keep the same execution book during a funding flash and for
    // the remainder of its slot. An inventory purchase never resumes a
    // frozen hedge, and does not set this checkpoint.
    pub(super) fn resumed_this_slot(&self, slot: u64) -> bool {
        self.has_spot_ledger() && self.base.decay_remainder_ms >> 2 == slot.saturating_add(1)
    }

    pub(crate) fn record_funding_rescue(&mut self, slot: u64) -> Result<()> {
        require!(slot < u64::MAX >> 2, ErrorCode::InvalidMarketConfig);
        if !self.has_spot_ledger() {
            self.set_spot_position(Base, SpotPosition::default())?;
        }
        self.base.decay_remainder_ms = ((slot + 1) << 2) | (self.base.decay_remainder_ms & 3);
        Ok(())
    }

    // Legacy counters have no economic value. The tag distinguishes them
    // from inventory even on a market with two nonempty legacy buckets.
    pub(crate) fn spot_position(&self, target: MarketAsset) -> SpotPosition {
        if !self.has_spot_ledger() {
            return SpotPosition::default();
        }
        let b = match target {
            Base => &self.base,
            Quote => &self.quote,
        };
        let signed = |n: u64, bit| {
            if b.decay_remainder_ms & bit == 0 {
                i128::from(n)
            } else {
                -i128::from(n)
            }
        };
        SpotPosition {
            base: signed(b.borrowed_bucket, 1u64),
            quote: signed(b.last_decay_slot, 2u64),
        }
    }

    pub(crate) fn set_spot_position(&mut self, target: MarketAsset, p: SpotPosition) -> Result<()> {
        if !self.has_spot_ledger() {
            require_eq!(self._padding, 0, ErrorCode::BrokenInvariant);
            self.base = Default::default();
            self.quote = Default::default();
            self._padding = INVENTORY_V1;
        }
        let b = self.bucket_mut(target);
        b.borrowed_bucket = p
            .base
            .unsigned_abs()
            .try_into()
            .map_err(|_| ErrorCode::ReserveOverflow)?;
        b.last_decay_slot = p
            .quote
            .unsigned_abs()
            .try_into()
            .map_err(|_| ErrorCode::ReserveOverflow)?;
        b.decay_remainder_ms = (b.decay_remainder_ms & !3) | u64::from(p.base < 0) | (u64::from(p.quote < 0) << 1);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpotFills {
    pub input: [u64; 2],
    pub output: [u64; 2],
    pub premium: [u64; 2],
    /// Output bought with the inventory carry charge at the exact rate of
    /// the ordinary leg. It belongs to the exposed vault, never the fee pool.
    pub carry_output: [u64; 2],
}

impl SpotFills {
    pub(super) fn total_input(self) -> u64 {
        // The route partitions one u64 input.
        self.input[0] + self.input[1]
    }

    pub(super) fn carry(self) -> u64 {
        // Bounded by the ordinary curve output during pricing.
        self.carry_output[0] + self.carry_output[1]
    }

    pub(super) fn total_output(self) -> Result<u64> {
        self.output[0]
            .checked_add(self.output[1])
            .ok_or_else(|| ErrorCode::ReserveOverflow.into())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SpotRoute {
    pub resume_next_slot: bool,
    pub shares: [u64; 2],
    // An opposing order pays spot, without a keeper incentive.
    matching: [u64; 2],
    opening: [u64; 2],
    room: [u64; 2],
}

fn fraction(amount: u64, n: u64, d: u64) -> u64 {
    debug_assert!(n <= d && d > 0);
    (u128::from(amount) * u128::from(n) / u128::from(d)) as u64
}

impl Market {
    pub(crate) fn spot_convert(&self, asset: MarketAsset, amount: u64, price: u128, round: Rounding) -> Result<u64> {
        if amount == 0 {
            return Ok(0);
        }
        let units = self.normalize_amount(amount.into(), self.side(asset).asset_decimals)?;
        let value = match asset {
            Base => Price::value_at(units, price, round)?,
            Quote => Price::amount_for(units, price, round)?,
        };
        let decimals = self.side(asset.opposite()).asset_decimals;
        match round {
            Rounding::Up => self.denormalize_amount_ceil(value, decimals),
            Rounding::Down => self.denormalize_amount_floor(value, decimals),
        }
    }

    #[inline(never)]
    pub(super) fn spot_route(
        &self,
        input: MarketAsset,
        price: u128,
        state: &IntegratedCurveState,
    ) -> Result<SpotRoute> {
        let mut route = SpotRoute::default();
        if state.frozen_hlp_mask != 0 || self.ordinary_spot_shares() == 0 {
            return Ok(route);
        }
        // Clear material indexed funding before adding new exposure. The
        // existing recovery threshold is measured against principal,
        // with one debt atom allowed for the initial share conversion.
        for (vault, debt, atom) in [
            (&self.base_hlp_vault, state.base_hlp_quote_debt, state.quote_atom_nad),
            (&self.quote_hlp_vault, state.quote_hlp_base_debt, state.base_atom_nad),
        ] {
            let principal = u128::from(vault.debt_principal) * atom;
            let threshold =
                principal / (u128::from(BPS_DENOMINATOR) / crate::transitions::liquidity::HLP_RECOVERY_MIN_STRESS_BPS);
            if debt.saturating_sub(principal) > threshold + atom {
                route.resume_next_slot = true;
                return Ok(route);
            }
        }
        for (i, target) in VAULTS.into_iter().enumerate() {
            let vault = self.funding_vault(target.opposite());
            if vault.hlp_supply == 0 || vault.srlp_shares == 0 || vault.debt_shares == 0 {
                continue;
            }
            let equity = if target == Base {
                state.base_hlp_equity
            } else {
                state.quote_hlp_equity
            };
            let equity = self.denormalize_amount_floor(equity, self.side(target).asset_decimals)?;
            if equity == 0 {
                continue;
            }
            let position = self.hlp_funding_limit.spot_position(target);
            let borrowed = target.opposite();
            let other = position.amount(borrowed);
            // Convert once. A surplus is also exactly the amount a
            // target-paying counterparty can clear at the current mark.
            let risk = self.spot_convert(borrowed, other.unsigned_abs() as u64, price, Rounding::Up)?;
            route.matching[i] = if borrowed == input {
                (-other).max(0) as u64
            } else if other > 0 {
                risk
            } else {
                0
            };
            // Bound open inventory to 1/8 of equity and reduce new flow
            // linearly as exposure builds or net loss reaches 10%.
            let limit = equity / 8;
            if limit == 0 {
                continue;
            }
            let pnl = position.amount(target) + other.signum() * i128::from(risk);
            let loss = (-pnl).max(0).min(i128::from(equity)) as u64;
            let room = limit.saturating_sub(risk);
            let weight = if room == limit {
                vault.srlp_shares
            } else {
                fraction(vault.srlp_shares, room, limit)
            };
            route.shares[i] = if loss == 0 {
                weight
            } else {
                fraction(weight, equity.saturating_sub(loss.saturating_mul(10)), equity)
            };
            route.room[i] = if input == target {
                room
            } else {
                self.spot_convert(target, room, price, Rounding::Down)?
            };
        }
        Ok(route)
    }

    /// All cash-backed debt calculations use this identity. The curve
    /// uses live_reserve alone, so a vault fill can never be counted twice.
    pub(crate) fn live_with_spot_inventory(&self, asset: MarketAsset) -> Result<u128> {
        let live = self.side(asset).reserves.live_reserve;
        if !self.hlp_funding_limit.has_spot_ledger() {
            return Ok(live);
        }
        let delta = self.hlp_funding_limit.spot_position(Base).amount(asset)
            + self.hlp_funding_limit.spot_position(Quote).amount(asset);
        if delta < 0 {
            live.checked_sub(delta.unsigned_abs())
                .ok_or_else(|| ErrorCode::BrokenInvariant.into())
        } else {
            live.checked_add(delta as u128)
                .ok_or_else(|| ErrorCode::ReserveOverflow.into())
        }
    }

    pub(crate) fn apply_spot_cash(&mut self, asset: MarketAsset, delta: i128) -> Result<()> {
        let cash = &mut self.side_mut(asset).reserves.cash_reserve;
        let next = i128::from(*cash).checked_add(delta).ok_or(ErrorCode::ReserveOverflow)?;
        require!(next >= 0, ErrorCode::CashReserveUnderflow);
        *cash = u64::try_from(next).map_err(|_| ErrorCode::ReserveOverflow)?;
        Ok(())
    }

    pub(crate) fn record_spot_fills(&mut self, input: MarketAsset, fills: SpotFills) -> Result<()> {
        for (i, target) in VAULTS.into_iter().enumerate() {
            if fills.input[i] == 0 && fills.output[i] == 0 && fills.carry_output[i] == 0 {
                continue;
            }
            let mut p = self.hlp_funding_limit.spot_position(target);
            p.add(input, i128::from(fills.input[i]))?;
            p.add(
                input.opposite(),
                i128::from(fills.carry_output[i]) - i128::from(fills.output[i]),
            )?;
            self.hlp_funding_limit.set_spot_position(target, p)?;
        }
        Ok(())
    }
}

impl SpotRoute {
    pub(super) fn partition(&mut self, amount: u64, ordinary: u64, opening_budget: u64) -> Result<u64> {
        if ordinary == 0 {
            return Ok(amount);
        }
        let wanted = u128::from(self.matching[0]) + u128::from(self.matching[1]);
        // Keep a positive ordinary curve leg for its price observation.
        let matched = wanted.min(u128::from(amount - amount.div_ceil(16))) as u64;
        if let Some(first) = (u128::from(matched) * u128::from(self.matching[0])).checked_div(wanted) {
            self.matching = [first as u64, matched - first as u64];
        }
        let rest = amount - matched;
        let supply = ordinary
            .checked_add(self.shares[0])
            .and_then(|v| v.checked_add(self.shares[1]))
            .ok_or(ErrorCode::SupplyOverflow)?;
        for i in 0..2 {
            if self.matching[i] == 0 {
                self.opening[i] = fraction(rest, self.shares[i], supply).min(self.room[i]);
            }
        }
        // Do not promise more risk on a large order than even its
        // worst-case fee can cover. A fully used budget leaves only
        // ordinary depth and opposing inventory available.
        let fresh = self.opening[0] + self.opening[1];
        if fresh > opening_budget {
            for dx in &mut self.opening {
                *dx = fraction(*dx, opening_budget, fresh);
            }
        }
        Ok(rest - self.opening[0] - self.opening[1])
    }
}

impl SpotRoute {
    /// Charge each opening leg for the difference between its average
    /// execution and the post-trade mark, and the adverse move on inventory
    /// already held. The small buffer pays for a later keeper. All amounts
    /// stay in the originating vault, outside the common fee index.
    #[inline(never)]
    pub(super) fn price(
        self,
        market: &Market,
        input: MarketAsset,
        ordinary_input: u64,
        quote: &mut ConcentratedIntegratedAmmQuote,
    ) -> Result<()> {
        let mut fills = SpotFills::default();
        let ordinary_out = quote.gross_amount_out;
        let start = quote.start_price_e18;
        let end = quote.reserve_end_price_e18;
        let fee = &mut quote.fee;
        let budget = hard_total_fee_budget_floor(fee.reserve_credit)
            .checked_sub(fee.total_fee_debit)
            .ok_or(ErrorCode::FeeMathOverflow)?;
        let opening = self.opening[0] + self.opening[1];
        for (i, target) in VAULTS.into_iter().enumerate() {
            let dx = self.opening[i];
            if self.matching[i] > 0 {
                let paid = self.matching[i];
                let mut out = market.spot_convert(input, paid, start, Rounding::Down)?;
                if input == target {
                    let surplus = market.hlp_funding_limit.spot_position(target).amount(input.opposite());
                    out = out.min(surplus.max(0) as u64);
                }
                fills.input[i] = paid;
                fills.output[i] = out;
            } else if dx > 0 {
                let at_end = market.spot_convert(input, dx, end, Rounding::Down)?;
                let fair = mul_div_u128(at_end.into(), ordinary_input.into(), ordinary_out.into())?;
                let mark_cost = dx - fair.min(dx.into()) as u64;
                // A large move can cost over half of this *leg*. The
                // market-wide fee cap applies to the entire order. Charge
                // the keeper buffer only on inventory actually delivered.
                let charge = mark_cost
                    .saturating_add((dx - mark_cost).div_ceil(2_000))
                    .min(fraction(budget, dx, opening));
                fills.input[i] = dx;
                fills.premium[i] = charge;
                fills.output[i] = u64::try_from(mul_div_u128(
                    (dx - charge).into(),
                    ordinary_out.into(),
                    ordinary_input.into(),
                )?)
                .map_err(|_| ErrorCode::ReserveOverflow)?;
            }
        }
        let available = (budget - fills.premium[0] - fills.premium[1]).min(ordinary_input / 2);
        if available > 0 && market.hlp_funding_limit.has_spot_ledger() {
            fills.price_carry(market, input, start, end, ordinary_input, ordinary_out, available)?;
        }
        fee.spot_fills = fills;
        // Only the ordinary input is eligible for legacy funding recovery.
        fee.amount_in_for_quote = ordinary_input;
        Ok(())
    }
}

impl ConcentratedIntegratedAmmQuote {
    /// The ordinary book has already validated its own rounding and
    /// reconstruction. Publish the composite execution without changing
    /// any coordinate, recovery entitlement or claimable fee.
    pub(super) fn include_spot_fills(&mut self) -> Result<()> {
        let fee = &mut self.fee;
        let fills = fee.spot_fills;
        if fills.total_input() == 0 && fills.carry() == 0 {
            return Ok(());
        }
        let premium = fills.premium[0] + fills.premium[1];
        let add = |old: u64| old.checked_add(premium).ok_or(ErrorCode::FeeMathOverflow);
        fee.total_fee_debit = add(fee.total_fee_debit)?;
        fee.divergence_surcharge_debit = add(fee.divergence_surcharge_debit)?;
        fee.dynamic_surcharge_debit = add(fee.dynamic_surcharge_debit)?;
        fee.divergence_fee_rate_nad = effective_rate_floor_nad(fee.divergence_surcharge_debit, fee.reserve_credit)?;
        fee.total_fee_rate_nad = fee
            .base_fee_rate_nad
            .checked_add(fee.volatility_fee_rate_nad)
            .and_then(|v| v.checked_add(fee.divergence_fee_rate_nad))
            .ok_or(ErrorCode::FeeMathOverflow)?;
        fee.amount_in_for_quote = fee
            .amount_in_for_quote
            .checked_add(fills.total_input())
            .and_then(|v| v.checked_sub(premium))
            .ok_or(ErrorCode::ReserveOverflow)?;
        self.gross_amount_out = self
            .gross_amount_out
            .checked_sub(fills.carry())
            .and_then(|v| v.checked_add(fills.total_output().ok()?))
            .ok_or(ErrorCode::ReserveOverflow)?;
        self.amount_out = self.gross_amount_out;
        fee.gross_amount_out = self.gross_amount_out;
        Ok(())
    }
}

impl SpotPosition {
    /// Positive assets round down, amounts owed round up. The last exit
    /// always takes the exact signed balances remaining in the ledger.
    pub(crate) fn portion(self, amount: u64, supply: u64) -> Result<Self> {
        require!(amount <= supply && supply > 0, ErrorCode::SupplyUnderflow);
        let scale = |n: i128| {
            let units = n.unsigned_abs() * u128::from(amount);
            if n < 0 {
                -(units.div_ceil(supply.into()) as i128)
            } else {
                (units / u128::from(supply)) as i128
            }
        };
        Ok(Self {
            base: scale(self.base),
            quote: scale(self.quote),
        })
    }
}

impl Market {
    pub(crate) fn spot_claim(&self, owner: MarketAsset, asset: MarketAsset, neutral: u64) -> Result<u64> {
        u64::try_from(i128::from(neutral) + self.hlp_funding_limit.spot_position(owner).amount(asset))
            .map_err(|_| ErrorCode::HlpSettlementUnavailable.into())
    }

    /// An exit removes actual tokens, never a virtual sale into the AMM.
    pub(crate) fn take_spot_position(&mut self, target: MarketAsset, amount: u64, supply: u64) -> Result<SpotPosition> {
        let mut p = self.hlp_funding_limit.spot_position(target);
        if p == SpotPosition::default() {
            return Ok(p);
        }
        self.require_hlp_flash_idle(target.opposite())?;
        let portion = p.portion(amount, supply)?;
        for asset in VAULTS {
            let delta = portion.amount(asset);
            self.apply_spot_cash(asset, -delta)?;
            p.add(asset, -delta)?;
        }
        self.hlp_funding_limit.set_spot_position(target, p)?;
        Ok(portion)
    }

    /// A terminal waterfall burns the whole cohort's underlying LP claim.
    /// Its inventory has already changed cash. Transfer the signed balances
    /// to the live reserves exactly once when consuming that combined claim.
    pub(crate) fn retire_spot_position(&mut self, target: MarketAsset) -> Result<()> {
        let p = self.hlp_funding_limit.spot_position(target);
        if p == SpotPosition::default() {
            return Ok(());
        }
        for asset in VAULTS {
            let delta = p.amount(asset);
            if delta > 0 {
                self.side_mut(asset).credit_reserve(delta as u64, false)?;
            } else {
                self.side_mut(asset).debit_reserve((-delta) as u64, false)?;
            }
        }
        self.hlp_funding_limit
            .set_spot_position(target, SpotPosition::default())
    }
}

impl SpotFills {
    /// Price the adverse move on *existing* inventory independently of
    /// participation. This part of the customer's input already trades on
    /// the ordinary leg. Assign its output to the exposed owner instead of
    /// accumulating more of the token it is long. No second trade, curve
    /// solve, revaluation at a reserve ratio or debit to ordinary principal.
    #[inline(never)]
    fn price_carry(
        &mut self,
        market: &Market,
        input: MarketAsset,
        start: u128,
        end: u128,
        ordinary_in: u64,
        ordinary_out: u64,
        available: u64,
    ) -> Result<()> {
        let mut cost = [0u64; 2];
        let mut required = [0u64; 2];
        let (from, to) = if input == Base { (start, end) } else { (end, start) };
        if from <= to {
            return Ok(());
        }
        for (i, target) in VAULTS.into_iter().enumerate() {
            let other = target.opposite();
            let balance = market.hlp_funding_limit.spot_position(target).amount(other);
            let adverse = if target == input && balance < 0 {
                // Preserve target equity by retiring the increment in the
                // borrowed-token liability at this trade's terminal price.
                // Apply the relative move before rounding. Converting twice
                // through a coarser input mint can overstate this by many atoms.
                mul_div_ceil_u128(balance.unsigned_abs(), from - to, from)? as u64
            } else if target != input && balance > 0 {
                let held = balance as u64;
                let prior = market.spot_convert(input, held, start, Rounding::Up)?;
                prior.saturating_sub(market.spot_convert(input, held, end, Rounding::Down)?)
            } else {
                0
            };
            required[i] = adverse;
            let charge = mul_div_ceil_u128(adverse.into(), ordinary_in.into(), ordinary_out.into())?;
            cost[i] = charge.min(u128::from(u64::MAX)) as u64;
        }
        let needed = u128::from(cost[0]) + u128::from(cost[1]);
        if needed == 0 {
            return Ok(());
        }
        for (i, amount) in cost.into_iter().enumerate() {
            let payment = if needed > u128::from(available) {
                (u128::from(available) * u128::from(amount) / needed) as u64
            } else {
                amount
            };
            let bought = (u128::from(payment) * u128::from(ordinary_out) / u128::from(ordinary_in)) as u64;
            if bought != 0 {
                self.premium[i] += payment;
                // Rounding the input up must never reverse a short. Any
                // extra output atom still goes to the trader.
                self.carry_output[i] = bought.min(required[i]);
            }
        }
        Ok(())
    }
}
