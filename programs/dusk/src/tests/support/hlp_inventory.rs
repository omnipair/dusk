// A native fixed-cohort experiment. All amounts are six-decimal atoms,
// all positions start at par, and each receipt starts with one target atom.
// The ordinary position always quotes its whole curve. A vault changes
// its LP shares and opposite debt together to take only the unhedged part
// of each trade. The stock price reader assumes a completed hedge and
// cannot be used to price an open position.
use crate::transitions::liquidity::{
    checkpoint_one_hlp_with_prices, hlp_curve_prices_from_base_price_e18, prepare_concentrated_hlp_transition_from_end,
};
use crate::transitions::ProtocolCash;

const ASSETS: [MarketAsset; 2] = [Base, Quote];
const ATOM: u128 = 1_000_000; // 12-decimal market amount / 6-decimal mint
const LOT: u64 = 25_000 * UNIT;

fn share(x: u64, n: u64, d: u64) -> u64 {
    u64::try_from(u128::from(x) * u128::from(n) / u128::from(d)).unwrap()
}

fn atoms(x: i128) -> u64 {
    u64::try_from(x).unwrap()
}

fn direction(i: usize) -> ConcentratedCurveDirection {
    [
        ConcentratedCurveDirection::BaseToQuote,
        ConcentratedCurveDirection::QuoteToBase,
    ][i]
}

#[derive(Clone, Copy)]
struct Curve {
    point: ConcentratedCurvePoint,
    geometry: ConcentratedCurveGeometry,
    scale: u128,
}

impl Curve {
    fn mark(self) -> u128 {
        self.geometry.spot_price_e18_prevalidated(self.point).unwrap()
    }

    fn sell(self, i: usize, amount: u64) -> u64 {
        if amount == 0 {
            return 0;
        }
        let q = self
            .geometry
            .quote_exact_in_prevalidated(self.point, u128::from(amount) * ATOM, direction(i))
            .unwrap();
        u64::try_from(q.amount_out / ATOM).unwrap()
    }

    fn buy(self, i: usize, amount: u64) -> u64 {
        if amount == 0 {
            return 0;
        }
        let q = self
            .geometry
            .quote_exact_out(self.point, u128::from(amount) * ATOM, direction(i))
            .unwrap();
        u64::try_from(q.amount_in.div_ceil(ATOM)).unwrap()
    }
}

#[derive(Clone)]
struct Inventory {
    market: Market,
    held: [u64; 2],
    ordinary: [u64; 2],
    // Row j is the net underlying claim of vault j after debt. The
    // off-diagonal is signed. It must never be treated as free cash.
    position: [[i128; 2]; 2],
    // Two equal slices, measured against ordinary reserves at par. 10%
    // means 5% and 15%. None is unrestricted passive participation.
    cap_bps: Option<u64>,
    receipts: [u64; 2],
}

impl Inventory {
    fn new(config: AmmConfig, receipts: [u64; 2], cap_bps: Option<u64>) -> Self {
        let market = seeded(config, receipts[0], receipts[1]);
        assert_eq!(market.normalize_amount(1, 6).unwrap(), ATOM);
        let held = receipts.map(|v| v + RESERVE);
        let mut position = [[0; 2]; 2];
        let mut ordinary = [0; 2];
        for j in 0..2 {
            let v = [&market.base_hlp_vault, &market.quote_hlp_vault][j];
            assert_eq!(v.hlp_supply, receipts[j]);
            let side = market.side(ASSETS[j]);
            ordinary[j] = share(
                u64::try_from(side.reserves.live_reserve).unwrap(),
                RESERVE,
                side.shares.srlp_supply,
            );
            assert!(ordinary[j].abs_diff(RESERVE) <= 2);
            position[j][j] = i128::from(side.reserves.cash_reserve - ordinary[j]);
        }
        let result = Self {
            market,
            held,
            ordinary,
            position,
            cap_bps,
            receipts,
        };
        result.check_books();
        result
    }

    fn curve(&self) -> Curve {
        self.curve_at(self.ordinary)
    }

    fn curve_at(&self, book: [u64; 2]) -> Curve {
        let point = ConcentratedCurvePoint {
            base_reserve: u128::from(book[0]) * ATOM,
            quote_reserve: u128::from(book[1]) * ATOM,
        };
        let (cache, geometry) = self.market.fit_curve_with(&mut None, point, PRICE_SCALE).unwrap();
        Curve {
            point,
            geometry,
            scale: cache.tail_liquidity + cache.concentrated_liquidity,
        }
    }

    fn nav(&self, j: usize) -> i128 {
        self.value(j, self.position[j])
    }

    fn value(&self, j: usize, leg: [i128; 2]) -> i128 {
        let p = i128::try_from(self.curve().mark()).unwrap();
        let scale = i128::try_from(PRICE_SCALE).unwrap();
        let (n, d) = if j == 0 { (scale, p) } else { (p, scale) };
        leg[j] + (leg[1 - j] * n).div_euclid(d)
    }

    fn check_books(&self) {
        let m = &self.market;
        m.assert_market_invariants().unwrap();
        assert!(!m.hlp_funding_accrued().unwrap());
        assert_eq!(m.amm.hlp_funding_base_pricing_offset_nad, 0);
        assert_eq!(m.amm.hlp_funding_quote_pricing_offset_nad, 0);
        let vaults = [&m.base_hlp_vault, &m.quote_hlp_vault];
        let supply = m.base_side.shares.srlp_supply;
        assert_eq!(supply, RESERVE + vaults[0].srlp_shares + vaults[1].srlp_shares);
        for i in 0..2 {
            let side = m.side(ASSETS[i]);
            require_reserve_custody(self.held[i], side).unwrap();
            assert!(require_reserve_custody(self.held[i] - 1, side).is_err());
            let owned = i128::from(self.ordinary[i]) + self.position[0][i] + self.position[1][i];
            // A prior completed hedge may have published sub-share
            // leftovers to interest. Those atoms remain in custody but
            // are no longer part of either vault's tradable position.
            let credited = u64::try_from(side.fees.ledger.credited).unwrap();
            assert_eq!(m.curve_exclusion(ASSETS[i]).unwrap(), i128::from(credited));
            assert_eq!(atoms(owned) + credited, side.reserves.cash_reserve);
            let gross = m.curve_reserve(ASSETS[i]).unwrap();
            assert_eq!(u128::from(gross + credited), side.reserves.live_reserve);
            assert!(share(gross, RESERVE, supply).abs_diff(self.ordinary[i]) <= 3);
            for (j, v) in vaults.iter().enumerate() {
                assert_eq!(v.hlp_supply, self.receipts[j]);
                let debt = if i == j { 0 } else { v.debt_principal };
                let claim = i128::from(share(gross, v.srlp_shares, supply)) - i128::from(debt);
                assert!(claim.abs_diff(self.position[j][i]) <= 3);
            }
        }
    }

    // Re-express net ownership as actual LP shares and indexed debt. Never
    // add synthetic principal to cash. The production transition sets both
    // residuals to zero, so only use that transition once the hedge clears.
    fn install(&mut self) {
        let prices = hlp_curve_prices_from_base_price_e18(self.curve().mark()).unwrap();
        let m = &mut self.market;
        let mut supply = RESERVE;
        for j in 0..2 {
            let s = self.ordinary[j];
            let units = u64::try_from(
                (u128::from(atoms(self.position[j][j])) * u128::from(RESERVE) + u128::from(s / 2)) / u128::from(s),
            )
            .unwrap();
            let opposite = share(self.ordinary[1 - j], units, RESERVE);
            let debt = atoms(i128::from(opposite) - self.position[j][1 - j]);
            let index = m.debt.borrow_index(ASSETS[1 - j]);
            assert_eq!(index, u128::from(NAD));
            let v = if j == 0 {
                &mut m.base_hlp_vault
            } else {
                &mut m.quote_hlp_vault
            };
            v.srlp_shares = units;
            supply += units;
            v.debt_principal = debt;
            v.debt_shares = if debt == 0 {
                0
            } else {
                Debt::debt_to_shares(debt, index).unwrap()
            };
            assert_eq!(Debt::shares_to_debt(v.debt_shares, index).unwrap(), u128::from(debt));
            v.base_hlp_live_reserve = if j == 1 { debt } else { 0 };
            v.quote_hlp_live_reserve = if j == 0 { debt } else { 0 };
            if self.receipts[j] < v.hlp_supply {
                v.burn_hlp(v.hlp_supply - self.receipts[j]).unwrap();
            }
        }
        for asset in ASSETS {
            let synthetic = m.hlp_live_reserve(asset).unwrap();
            let side = m.side_mut(asset);
            side.shares.srlp_supply = supply;
            side.reserves.live_reserve = u128::from(side.reserves.cash_reserve) + synthetic;
        }
        for asset in ASSETS {
            checkpoint_one_hlp_with_prices(m, asset, prices).unwrap();
        }
        self.check_books();
    }

    // Split a single net order at each crossed edge. Inside a slice the
    // vault accepts its pro-rata flow. Outside, roll its LP size and debt
    // so that further swaps add no net inventory. Re-entry is at the same
    // edge on the way back. No external hedge or price chosen by a timer.
    fn trade(&mut self, i: usize, gross: u64) -> u64 {
        let fee = (gross * 30).div_ceil(10_000);
        let net = gross - fee;
        let mut left = net;
        let mut out = 0;
        let before = self.curve().scale;
        for _ in 0..5 {
            if left == 0 {
                break;
            }
            let curve = self.curve();
            let mut weights = [0; 2];
            let mut step = left;
            for n in [1, 3] {
                let edge = self
                    .cap_bps
                    .map(|c| RESERVE + share(RESERVE, n * c, 20_000))
                    .unwrap_or(u64::MAX);
                if self.ordinary[i] >= edge {
                    continue;
                }
                if self.ordinary[1 - i] > edge {
                    let excess = self.ordinary[1 - i] - edge;
                    if curve.sell(i, left) >= excess {
                        step = step.min(curve.buy(i, excess));
                    }
                } else {
                    step = step.min(edge - self.ordinary[i]);
                    for (j, w) in weights.iter_mut().enumerate() {
                        *w += self.receipts[j] / 2;
                    }
                }
            }
            let basis = RESERVE + weights[0] + weights[1];
            let mut fills = weights.map(|w| share(left, w, basis));
            let mut ordinary_in = left - fills[0] - fills[1];
            if ordinary_in > step {
                fills = weights.map(|w| share(step, w, RESERVE));
                ordinary_in = step;
                // On a boundary the remaining atoms belong to the next segment.
                if ordinary_in + fills[0] + fills[1] > left {
                    let larger = usize::from(fills[1] > fills[0]);
                    fills[larger] -= ordinary_in + fills[0] + fills[1] - left;
                }
            }
            assert!(ordinary_in > 0);
            let ordinary_out = curve.sell(i, ordinary_in);
            self.ordinary[i] += ordinary_in;
            self.ordinary[1 - i] -= ordinary_out;
            left -= ordinary_in;
            out += ordinary_out;
            for (j, amt) in fills.into_iter().enumerate() {
                let received = share(ordinary_out, amt, ordinary_in);
                self.position[j][i] += i128::from(amt);
                self.position[j][1 - i] -= i128::from(received);
                left -= amt;
                out += received;
            }
        }
        assert_eq!(left, 0);
        assert!(self.curve().scale + 12 * ATOM >= before);
        self.post_cash(i, gross, fee, out);
        self.install();
        out
    }

    fn post_cash(&mut self, i: usize, gross: u64, fee: u64, out: u64) {
        self.post_with_premium(i, gross, fee, 0, out);
    }

    fn post_with_premium(&mut self, i: usize, gross: u64, base_fee: u64, premium: u64, out: u64) {
        let net = gross - base_fee - premium;
        let m = &mut self.market;
        let (eligibility, _) = m.swap_fee_eligibility(SLOT).unwrap();
        m.side_mut(ASSETS[i]).credit_reserve(net, true).unwrap();
        m.side_mut(ASSETS[1 - i]).debit_reserve(out, true).unwrap();
        m.side_mut(ASSETS[i])
            .record_swap_fee_allocation(base_fee, premium, 0, Default::default(), eligibility.srlp_supply)
            .unwrap();
        m.checkpoint_hlp_yield_from_srlp_shares(Base, eligibility.base_hlp_srlp_shares, SLOT)
            .unwrap();
        m.checkpoint_hlp_yield_from_srlp_shares(Quote, eligibility.quote_hlp_srlp_shares, SLOT)
            .unwrap();
        self.held[i] += gross;
        self.held[1 - i] -= out;
    }

    // A willing opposing trader funds exactly the departing position's
    // conversion at the shared spot. Never infer a fill from a price.
    // With insufficient counterflow the quote changes no ledger.
    fn matched_exit(&mut self, j: usize, burn: u64, available: u64) -> std::result::Result<u64, u64> {
        self.matched_exit_at_fee(j, burn, available, 30)
    }

    fn matched_exit_at_fee(&mut self, j: usize, burn: u64, available: u64, rate: u64) -> std::result::Result<u64, u64> {
        let part = self.slice(j, burn);
        let payout = atoms(self.value(j, part));
        let other = 1 - j;
        let (input, net, out) = if part[other] < 0 {
            (other, atoms(-part[other]), atoms(part[j]) - payout)
        } else {
            (j, payout - atoms(part[j]), atoms(part[other]))
        };
        let gross = (net * 10_000).div_ceil(10_000 - rate);
        if gross > available {
            return Err(gross);
        }
        if net > 0 {
            self.post_cash(input, gross, gross - net, out);
        } else {
            assert_eq!(out, 0);
        }
        self.pay(j, burn, part, payout);
        Ok(payout)
    }

    fn slice(&self, j: usize, burn: u64) -> [i128; 2] {
        let supply = self.receipts[j];
        assert!(burn > 0 && burn <= supply);
        self.position[j].map(|qty| (qty * i128::from(burn)).div_euclid(i128::from(supply)))
    }

    // A standalone exit burns a pro-rata claim and converts only its own
    // residual. A deficit requires exact output. Never pay an exit at a
    // marginal valuation by passing the execution loss to the other vault.
    fn redeem(&mut self, j: usize, burn: u64) -> u64 {
        let part = self.slice(j, burn);
        let mut payout = atoms(part[j]);
        let curve = self.curve();
        let other = 1 - j;
        let residual = part[other];
        if residual < 0 {
            let cost = curve.buy(j, atoms(-residual));
            payout = payout.checked_sub(cost).expect("exit cannot repay debt");
            self.ordinary[j] += cost;
        } else {
            let received = curve.sell(other, atoms(residual));
            payout += received;
            self.ordinary[j] -= received;
        }
        self.ordinary[other] = atoms(i128::from(self.ordinary[other]) + residual);
        self.pay(j, burn, part, payout);
        assert!(self.curve().scale + 8 * ATOM >= curve.scale);
        payout
    }

    fn pay(&mut self, j: usize, burn: u64, part: [i128; 2], payout: u64) {
        self.receipts[j] -= burn;
        self.position[j][0] -= part[0];
        self.position[j][1] -= part[1];
        self.held[j] -= payout;
        self.market.side_mut(ASSETS[j]).debit_reserve(payout, true).unwrap();
        self.install();
    }

    // Counterfactual: close both residuals together before any burn. After
    // a sale of i, vault i needs exact output in 1-i, while vault 1-i
    // sells an exact input in i. Find the least additional input at one
    // common execution rate. This bounded search is a native reference
    // for exits only. It is deliberately absent from the swap path.
    fn joint_close(&self, i: usize) -> Option<([u64; 2], [u64; 2])> {
        let other = 1 - i;
        let fixed = atoms(self.position[other][i]);
        let required = atoms(-self.position[i][other]);
        self.close_amounts(i, fixed, required)
    }

    // The same clearing equation applies to a partial return. The caller
    // retains any residual not included in fixed and required.
    fn close_amounts(&self, i: usize, fixed: u64, required: u64) -> Option<([u64; 2], [u64; 2])> {
        let other = 1 - i;
        let curve = self.curve();
        let mut equity = [atoms(self.position[0][0]), atoms(self.position[1][1])];
        let mut low = u64::from(required > 0);
        let mut high = equity[i];
        let maximum = fixed + high;
        if u128::from(curve.sell(i, maximum)) * u128::from(high) < u128::from(required) * u128::from(maximum) {
            return None;
        }
        while low < high {
            let cost = low + (high - low) / 2;
            let total = fixed + cost;
            if u128::from(curve.sell(i, total)) * u128::from(cost) >= u128::from(required) * u128::from(total) {
                high = cost;
            } else {
                low = cost + 1;
            }
        }
        let input = fixed + low;
        let output = curve.sell(i, input);
        assert!(u128::from(output) * u128::from(low) >= u128::from(required) * u128::from(input));
        equity[i] -= low;
        equity[other] += output - required;
        let mut book = self.ordinary;
        book[i] += input;
        book[other] -= output;
        Some((equity, book))
    }

    // Once residuals have been converted, cross the actual production
    // settlement boundary with all cash, debt and fee liabilities intact.
    fn settled(&self, i: usize) -> (Market, [u64; 2]) {
        let (equity, book) = self.joint_close(i).expect("combined sale cannot clear the debt");
        let mut m = self.market.clone();
        let norm = |v: u64| u128::from(v) * ATOM;
        let end = IntegratedCurveState {
            ordinary_base: norm(book[0]),
            ordinary_quote: norm(book[1]),
            base_hlp_equity: norm(equity[0]),
            quote_hlp_equity: norm(equity[1]),
            base_hlp_quote_debt: norm(m.base_hlp_vault.debt_principal),
            quote_hlp_base_debt: norm(m.quote_hlp_vault.debt_principal),
            base_atom_nad: ATOM,
            quote_atom_nad: ATOM,
            ..Default::default()
        };
        let point = ConcentratedCurvePoint {
            base_reserve: norm(book[0]),
            quote_reserve: norm(book[1]),
        };
        let (cache, g) = m.fit_curve_with(&mut None, point, PRICE_SCALE).unwrap();
        let mark = g.spot_price_e18_prevalidated(point).unwrap();
        assert!(cache.tail_liquidity + cache.concentrated_liquidity + 8 * ATOM >= self.curve().scale);
        let plan = prepare_concentrated_hlp_transition_from_end(&m, end, false, mark, 0, 0).unwrap();
        plan.consume(&mut m, ProtocolCash::Required).unwrap();
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        check(&m, self.held);
        assert_eq!(
            m.ordinary_curve_point_nad().unwrap(),
            m.ordinary_inventory_point_nad().unwrap()
        );
        assert!(spot(&m).abs_diff(mark) < PRICE_SCALE / 1_000_000_000);
        (m, equity)
    }
}
