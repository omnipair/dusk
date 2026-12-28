//! Finalize an existing hedge at the actual post-payment balances. The
//! synthetic reserve and its debt change together. Entry, its funding caps
//! and its issuance calculation are separate. See Dusk.InstalledHedge.
use super::*;
use crate::transitions::amm::{pricing_offsets_within, CurveReservesNad, HlpCurveBasis};

const ASSETS: [MarketAsset; 2] = [MarketAsset::Base, MarketAsset::Quote];

#[derive(Clone, Copy, Default)]
struct Leg {
    held: u64,
    principal: u64,
    debt_shares: u128,
    credit: u64,
}

#[derive(Clone, Copy, Default)]
struct Basis {
    // Normalized in the target leg. Bounds on the whole pool at one mark.
    inventory: u128,
    book_lo: u128,
    book_hi: u128,
    equity: u128,
    outside: u128,
}

#[derive(Clone, Copy)]
struct Installed {
    supply: u64,
    price: HlpCurvePrices,
    prior: [Leg; 2],
    basis: [Basis; 2],
    pending: [bool; 2],
}

fn vault(market: &Market, target: MarketAsset) -> &HlpVault {
    match target {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    }
}

fn norm(m: &Market, asset: MarketAsset, atoms: u64) -> Result<u128> {
    m.normalize_amount(atoms.into(), m.side(asset).asset_decimals)
}

fn plus(x: u128, y: u128) -> Result<u128> {
    x.checked_add(y).ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

fn minus(x: u128, y: u128) -> Result<u128> {
    x.checked_sub(y).ok_or_else(|| ErrorCode::InsufficientLiquidity.into())
}

fn narrow(x: u128) -> Result<u64> {
    x.try_into().map_err(|_| ErrorCode::MarketMathOverflow.into())
}

impl Installed {
    #[inline(never)]
    fn from_ledger(m: &Market, price: HlpCurvePrices, pending: [bool; 2]) -> Result<Self> {
        let supply = m.base_side.shares.srlp_supply;
        require!(
            supply > 0 && supply == m.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );
        let mut prior = [Leg::default(); 2];
        let mut basis = [Basis::default(); 2];
        for (i, t) in ASSETS.into_iter().enumerate() {
            let old = vault(m, t);
            basis[i].inventory = norm(m, t, m.curve_reserve(t)?)?;
            // Frozen holders stay with the static shareholders. Neither their
            // shares nor their funded leg participates in this exchange.
            if m.hlp_frozen(t) {
                continue;
            }
            require_eq!(
                old.debt_principal,
                old.hlp_live_reserve(t.opposite()),
                ErrorCode::BrokenInvariant
            );
            require_eq!(
                u128::from(old.debt_principal),
                Debt::shares_to_debt(old.debt_shares, m.debt.borrow_index(t.opposite()))?,
                ErrorCode::BrokenInvariant
            );
            prior[i] = Leg {
                held: old.srlp_shares,
                principal: old.debt_principal,
                debt_shares: old.debt_shares,
                credit: 0,
            };
        }
        for (i, t) in ASSETS.into_iter().enumerate() {
            let j = 1 - i;
            let b = t.opposite();
            let own = basis[i].inventory;
            let other = basis[j].inventory;
            let book_lo = plus(own, price.convert(other, b, t, Rounding::Down)?)?;
            let book_hi = plus(own, price.convert(other, b, t, Rounding::Up)?)?;
            let liability = price.convert(norm(m, b, prior[i].principal)?, b, t, Rounding::Up)?;
            let equity = minus(mul_div_u128(book_lo, prior[i].held.into(), supply.into())?, liability)?;
            let outside = minus(minus(own, norm(m, t, prior[j].principal)?)?, equity)?;
            basis[i] = Basis {
                inventory: own,
                book_lo,
                book_hi,
                equity,
                outside,
            };
        }
        Ok(Self {
            supply,
            price,
            prior,
            basis,
            pending,
        })
    }

    // Choose the nearest *attainable* indexed debt. Use the lower one on a tie.
    fn nearest(m: &Market, asset: MarketAsset, value: u128) -> Result<(u128, u64)> {
        let (lo, debt) = hlp_debt_within(m, asset, value)?;
        let next = plus(lo, 1)?;
        let next_debt = Debt::shares_to_debt(next, m.debt.borrow_index(asset))?;
        let lower = norm(m, asset, debt)?;
        if let Ok(upper) = u64::try_from(next_debt) {
            let high = norm(m, asset, upper)?;
            if minus(high, value)? < minus(value, lower)? {
                return Ok((next, upper));
            }
        }
        Ok((lo, debt))
    }

    #[inline(never)]
    fn leg(&self, m: &Market, i: usize, joint: bool) -> Result<Leg> {
        let t = ASSETS[i];
        let b = t.opposite();
        let prior = self.prior[i];
        if prior.held == 0 || (!joint && !self.pending[i]) {
            return Ok(prior);
        }
        let own = self.basis[i];
        let other = self.basis[1 - i];
        let (x, y) = if joint {
            (own.outside, other.outside)
        } else {
            (
                minus(own.inventory, own.equity)?,
                minus(other.inventory, norm(m, b, prior.principal)?)?,
            )
        };
        require!(x > 0 && y > 0, ErrorCode::InsufficientLiquidity);
        self.exchange(m, i, mul_div_u128(own.equity, y, x)?)
    }

    #[inline(never)]
    fn exchange(&self, m: &Market, i: usize, target: u128) -> Result<Leg> {
        let t = ASSETS[i];
        let b = t.opposite();
        let prior = self.prior[i];
        let own = self.basis[i];
        let (debt_shares, principal) = Self::nearest(m, b, target)?;
        if principal == prior.principal {
            return Ok(prior);
        }
        let change = norm(m, b, principal.abs_diff(prior.principal))?;
        let supply = u128::from(self.supply);
        // Preserve the old marked value per static share. Round the change
        // in shares against the adjusting vault and return its whole surplus.
        let (held, remainder, upper) = if principal > prior.principal {
            let value = self.price.convert(change, b, t, Rounding::Down)?;
            let mint = mul_div_u128(value, supply, own.book_hi)?;
            let cost = mul_div_ceil_u128(mint, own.book_hi, supply)?;
            let max_cost = self.price.convert(change, b, t, Rounding::Up)?;
            let min_minted = mul_div_u128(mint, own.book_lo, supply)?;
            (
                plus(prior.held.into(), mint)?,
                minus(value, cost)?,
                minus(max_cost, min_minted)?,
            )
        } else {
            let value = self.price.convert(change, b, t, Rounding::Up)?;
            let burn = mul_div_ceil_u128(value, supply, own.book_lo)?;
            let released = mul_div_u128(burn, own.book_lo, supply)?;
            let min_cost = self.price.convert(change, b, t, Rounding::Down)?;
            let max_burned = mul_div_ceil_u128(burn, own.book_hi, supply)?;
            (
                minus(prior.held.into(), burn)?,
                minus(released, value)?,
                minus(max_burned, min_cost)?,
            )
        };
        require!(held > 0, ErrorCode::InsufficientLiquidity);
        let credit = m.denormalize_amount_floor(remainder, m.side(t).asset_decimals)?;
        // Refuse a proposal if even the upper estimate of its uncredited
        // fraction cannot be certified within one target atom.
        require!(
            minus(upper, norm(m, t, credit)?)? <= norm(m, t, 1)?,
            ErrorCode::InsufficientLiquidity
        );
        Ok(Leg {
            held: narrow(held)?,
            principal,
            debt_shares,
            credit,
        })
    }

    // Hold the peer's chosen shares fixed. With A the other reserve before
    // this loan and B the other shares, a matched leg has h*A = d*B.
    // Substitute h = (equity + value(d))/cost_per_share, then round once.
    fn conditional(&self, m: &Market, i: usize, pair: [Leg; 2], fixed_shares: bool) -> Result<Leg> {
        let t = ASSETS[i];
        let b = t.opposite();
        let peer = pair[1 - i];
        let a = minus(
            minus(self.basis[1 - i].inventory, norm(m, b, self.prior[i].principal)?)?,
            norm(m, b, peer.credit)?,
        )?;
        let others = minus(
            minus(self.supply.into(), self.prior[i].held.into())?,
            self.prior[1 - i].held.into(),
        )?;
        let count = plus(others, peer.held.into())?;
        let (numerator, denominator) = if fixed_shares {
            (pair[i].held.into(), count)
        } else {
            let book = mul_div_u128(self.basis[i].book_lo, count, self.supply.into())?;
            (
                self.basis[i].equity,
                minus(book, self.price.convert(a, b, t, Rounding::Down)?)?,
            )
        };
        require!(denominator > 0, ErrorCode::InsufficientLiquidity);
        self.exchange(m, i, mul_div_u128(numerator, a, denominator)?)
    }

    #[inline(never)]
    fn project(&self, m: &Market, legs: [Leg; 2]) -> Result<Projection> {
        let mut total = u128::from(self.supply);
        let mut reserves = [0; 2];
        for (i, t) in ASSETS.into_iter().enumerate() {
            let j = 1 - i;
            total = plus(minus(total, self.prior[i].held.into())?, legs[i].held.into())?;
            let (live, due) = vault(m, t).split_hlp_leftover(legs[i].credit)?;
            let removed = plus(live.into(), due.min(m.side(t).reserves.cash_reserve).into())?;
            let outside = minus(m.curve_reserve(t)?.into(), self.prior[j].principal.into())?;
            reserves[i] = narrow(minus(plus(outside, legs[j].principal.into())?, removed)?)?;
            require!(reserves[i] > 0, ErrorCode::InsufficientLiquidity);
        }
        Ok(Projection {
            legs,
            total: narrow(total)?,
            reserves,
        })
    }

    // Each trial is read-only. Prefer clearing both tests. A normalized
    // srLP prefix can be unavoidable at a coarse debt index, in which case
    // the value-settled result keeps the normal extra-accounts requirement.
    #[inline(never)]
    fn choose(&self, m: &Market) -> Option<Projection> {
        let mut fallback = None;
        let mut consider = |pair| {
            let p = self.project(m, pair).ok()?;
            let prefix = p.acceptable(m, self.price).ok()??;
            if !prefix {
                return Some(p);
            }
            fallback.get_or_insert(p);
            None
        };
        let both = |joint| -> Option<[Leg; 2]> { Some([self.leg(m, 0, joint).ok()?, self.leg(m, 1, joint).ok()?]) };
        let joint = both(true);
        if let Some(p) = joint.and_then(&mut consider) {
            return Some(p);
        }
        if self.pending[0] != self.pending[1] && self.prior.iter().all(|v| v.held > 0) {
            if let Some(p) = both(false).and_then(&mut consider) {
                return Some(p);
            }
            if let Some(pair) = joint {
                for i in 0..2 {
                    let mut next = pair;
                    // At most one conditional solve and two fixed-share
                    // projections per leg. Never search an index interval.
                    for fixed in [false, true, true] {
                        let Ok(leg) = self.conditional(m, i, next, fixed) else {
                            break;
                        };
                        if fixed && next[i].principal == leg.principal {
                            break;
                        }
                        next[i] = leg;
                        if let Some(p) = consider(next) {
                            return Some(p);
                        }
                    }
                }
            }
        }
        fallback
    }
}

#[derive(Clone, Copy)]
struct Projection {
    legs: [Leg; 2],
    total: u64,
    reserves: [u64; 2],
}

impl Projection {
    // None means the value limit failed. A true flag means the srLP book
    // still needs its vault accounts. The two checks use different units.
    fn acceptable(&self, m: &Market, price: HlpCurvePrices) -> Result<Option<bool>> {
        let mut prefix = false;
        for (i, t) in ASSETS.into_iter().enumerate() {
            let leg = self.legs[i];
            if leg.held == 0 {
                continue;
            }
            let b = t.opposite();
            let reserve = self.reserves[1 - i];
            let count = u128::from(self.total);
            let amount = mul_div_u128(reserve.into(), leg.held.into(), count)?;
            let value = |atoms| price.convert(norm(m, b, atoms)?, b, t, Rounding::Down);
            let step = plus(
                reserve.div_ceil(self.total).into(),
                m.debt.borrow_index(b).div_ceil(NAD.into()),
            )?;
            let bound = plus(plus(value(narrow(step)?)?, value(1)?.max(norm(m, t, 1)?))?, 1)?;
            let debt = value(leg.principal)?;
            let claim = value(narrow(amount)?)?;
            let own = mul_div_u128(self.reserves[i].into(), leg.held.into(), count)?;
            if claim.abs_diff(debt) > bound || plus(norm(m, t, narrow(own)?)?, claim)? < debt {
                return Ok(None);
            }
            let normalized = norm(m, b, reserve)?;
            let difference = mul_div_u128(normalized, leg.held.into(), count)?.abs_diff(norm(m, b, leg.principal)?);
            prefix |= difference > plus(normalized.div_ceil(count), norm(m, b, 1)?)?;
        }
        Ok(Some(prefix))
    }

    fn inventory(&self, m: &Market) -> Result<crate::transitions::amm::ConcentratedCurvePoint> {
        let mut positions = self.legs;
        for (i, t) in ASSETS.into_iter().enumerate() {
            if m.hlp_frozen(t) {
                positions[i].held = vault(m, t).srlp_shares;
                positions[i].principal = vault(m, t).hlp_live_reserve(t.opposite());
            }
        }
        let basis = HlpCurveBasis::from_inventory(
            CurveReservesNad {
                base: norm(m, ASSETS[0], self.reserves[0])?,
                quote: norm(m, ASSETS[1], self.reserves[1])?,
            },
            self.total,
            positions[0].held,
            positions[1].held,
            norm(m, ASSETS[1], positions[0].principal)?,
            norm(m, ASSETS[0], positions[1].principal)?,
        )?;
        m.frozen_adjusted_inventory(&basis)
    }

    fn write_leg(&self, m: &mut Market, i: usize, earlier: &mut HlpRebalanceReceipt) -> Result<()> {
        let t = ASSETS[i];
        if m.hlp_frozen(t) {
            return Ok(());
        }
        let old = vault(m, t);
        let new = self.legs[i];
        if old.srlp_shares == new.held && old.debt_shares == new.debt_shares && new.credit == 0 {
            return Ok(());
        }
        let mut receipt = concentrated_hlp_receipt(
            t,
            old.srlp_shares,
            new.held,
            old.debt_principal,
            new.principal,
            0,
            earlier.nav_nad,
            m.base_side.shares.srlp_supply,
        )?;
        receipt.absorb_earlier(earlier)?;
        let (live, due) = old.split_hlp_leftover(new.credit)?;
        let amount = minus(m.side(t.opposite()).reserves.live_reserve, old.debt_principal.into())?;
        m.side_mut(t.opposite()).reserves.live_reserve = plus(amount, new.principal.into())?;
        let position = match t {
            MarketAsset::Base => &mut m.base_hlp_vault,
            MarketAsset::Quote => &mut m.quote_hlp_vault,
        };
        position.srlp_shares = new.held;
        position.debt_principal = new.principal;
        position.debt_shares = new.debt_shares;
        match t {
            MarketAsset::Base => position.quote_hlp_live_reserve = new.principal,
            MarketAsset::Quote => position.base_hlp_live_reserve = new.principal,
        }
        m.hold_hlp_leftover(t, live)?;
        m.side_mut(t).pay_hlp_forfeiture(due)?;
        *earlier = receipt;
        Ok(())
    }
}

fn residual(m: &Market, t: MarketAsset, prices: HlpCurvePrices) -> Result<bool> {
    if m.hlp_frozen(t) || vault(m, t).srlp_shares == 0 {
        return Ok(false);
    }
    Ok(recognized_hlp_residual_exposure(m, t, current_hlp_valuation_with_prices(m, t, prices)?)? != 0)
}

impl Market {
    /// Existing funding only. Run once the original plan has fully settled,
    /// before observing the final mark or issuing the caller's srLP receipts.
    /// A proposal that does not fit leaves the original settlement in place.
    #[cfg(not(test))]
    #[inline(never)]
    pub(crate) fn complete_installed_hedge(
        &mut self,
        slot: u64,
        refill: Option<SpotPrices>,
        base: &mut HlpRebalanceReceipt,
        quote: &mut HlpRebalanceReceipt,
    ) -> Result<Option<SpotPrices>> {
        self.match_settled_book(slot, refill, base, quote)
    }

    #[inline(never)]
    fn match_settled_book(
        &mut self,
        slot: u64,
        refill: Option<SpotPrices>,
        base: &mut HlpRebalanceReceipt,
        quote: &mut HlpRebalanceReceipt,
    ) -> Result<Option<SpotPrices>> {
        if !self.amm.initialized
            || self.curve_wiped()
            || (self.base_hlp_vault.srlp_shares == 0 && self.quote_hlp_vault.srlp_shares == 0)
            || !self.hlp_residual_pending()?
        {
            return Ok(None);
        }
        // Reuse the mark from this instruction's refill. A receipt-only
        // exchange with an unchanged point needs no second curve evaluation.
        let mut spot = match refill {
            Some(spot) => spot,
            None => self
                .current_concentrated_spot_prices_e18()?
                .ok_or(ErrorCode::BrokenInvariant)?,
        };
        let price = hlp_curve_prices_from_base_price_e18(spot.base_e18)?;
        let pending = [residual(self, ASSETS[0], price)?, residual(self, ASSETS[1], price)?];
        if !pending[0] && !pending[1] {
            return Ok(None);
        }
        // The installed market may have no positive outside component or
        // the conservative bounds may not be representable. No ledger writes
        // occur until an entire candidate clears both vaults.
        let Ok(model) = Installed::from_ledger(self, price, pending) else {
            return Ok(None);
        };
        let Some(plan) = model.choose(self) else {
            return Ok(None);
        };
        let Ok(inventory) = plan.inventory(self) else {
            return Ok(None);
        };
        let before = self.ordinary_curve_point_nad()?;
        let Ok(point) = before.within_inventory(inventory) else {
            return Ok(None);
        };
        let Ok(offset) = pricing_offsets_within(point, inventory) else {
            return Ok(None);
        };
        let cache = if point != before {
            let center = self.current_curve_center_price_e18()?;
            let Ok((cache, geometry)) = self.fit_curve_with(&mut None, point, center) else {
                return Ok(None);
            };
            spot = if let Some(bounded) = self.bounded_curve()? {
                SpotPrices::from_base_mark(bounded.spot_price_e18(point)?)?
            } else if cache.parameters().is_cpmm() {
                SpotPrices::from_reserves(point.base_reserve, point.quote_reserve)?
            } else {
                geometry.spot_prices_e18_prevalidated(point)?
            };
            if spot.base_e18 == 0
                || plan
                    .acceptable(self, hlp_curve_prices_from_base_price_e18(spot.base_e18)?)?
                    .is_none()
            {
                return Ok(None);
            }
            Some(cache)
        } else {
            None
        };
        plan.write_leg(self, 0, base)?;
        plan.write_leg(self, 1, quote)?;
        self.base_side.shares.srlp_supply = plan.total;
        self.quote_side.shares.srlp_supply = plan.total;
        self.amm.hlp_funding_base_pricing_offset_nad = offset.0;
        self.amm.hlp_funding_quote_pricing_offset_nad = offset.1;
        self.publish_hlp_leftovers()?;
        if let Some(cache) = cache {
            self.checkpoint_amm_neutral_inventory_raw(slot, Some(cache))?;
        } else {
            self.checkpoint_curve_depth_per_share()?;
        }
        for (i, t) in ASSETS.into_iter().enumerate() {
            require_eq!(self.curve_reserve(t)?, plan.reserves[i], ErrorCode::BrokenInvariant);
            self.assert_virtual_reserve_invariant(t)?;
        }
        Ok(Some(spot))
    }
}

#[cfg(test)]
include!("../../../tests/support/installed_hedge.rs");
