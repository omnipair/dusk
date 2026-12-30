// Native test only. Sell base into the complete funded curve. Each vault
// converts its own opposing flow before the production ownership rebuild.
use crate::transitions::liquidity::reconstruct_hlp_endpoint;

#[derive(Clone, Copy)]
struct Route {
    // A separate quote buyer requests up to this fraction of the seller's
    // net base, with a quote budget at the opening mark. Match it first.
    order_bps: u64,
    // Fraction of each remaining ticket filled by outside arbitrageurs.
    arb_bps: u64,
    // Discount from the ending marginal price on the outside fill.
    edge_bps: u64,
    // The unfilled fraction either rolls back at the same swap VWAP or
    // the trader takes the end-mark hedge and resells it into this swap.
    recycle: bool,
    premium_bps: u64,
    step: u64,
}

#[derive(Default, Clone, Copy)]
struct Buyer {
    base: u64,
    quote: u64,
}

#[derive(Default)]
struct Funded {
    input: u64,
    output: u64,
    z: u64,
    dy: u64,
    matched: Buyer,
    outside: Buyer,
    recycled: Buyer,
    cost: [i128; 2],
    weights: [u64; 2],
}

// Each vault's proportional LP leg took x base for y quote. The base
// vault buys back y exactly. The quote vault sells x exactly. Each pays
// the difference between its own execution and the hedge.
fn convert(x: [u64; 2], y: [u64; 2], p: u128, q: &mut Funded) -> Buyer {
    let paid = u64::try_from((u128::from(y[0]) * PRICE_SCALE).div_ceil(p)).unwrap();
    let received = u64::try_from(u128::from(x[1]) * p / PRICE_SCALE).unwrap();
    q.cost[0] += i128::from(paid) - i128::from(x[0]);
    q.cost[1] += i128::from(y[1]) - i128::from(received);
    q.weights[0] += paid;
    q.weights[1] += x[1];
    Buyer {
        base: paid + x[1],
        quote: y[0] + received,
    }
}

fn offer(curve: Curve, units: [u64; 2], z: u64, cap: u64, r: Route) -> Funded {
    let dy = curve.sell(0, z);
    let p = curve
        .geometry
        .spot_price_e18_prevalidated(ConcentratedCurvePoint {
            base_reserve: curve.point.base_reserve + u128::from(z) * ATOM,
            quote_reserve: curve.point.quote_reserve - u128::from(dy) * ATOM,
        })
        .unwrap();
    let mut q = Funded {
        z,
        dy,
        input: z,
        output: dy,
        ..Default::default()
    };
    let mut x = units.map(|l| share(z, l, RESERVE));
    let mut y = units.map(|l| share(dy, l, RESERVE));
    let need = x[1] + u64::try_from((u128::from(y[0]) * PRICE_SCALE).div_ceil(p)).unwrap();
    // Split each vault's trade by the same fraction, even at 999:1.
    let mut split = |n: u64, d: u64, price: u128, q: &mut Funded| {
        let a = x.map(|v| share(v, n, d));
        let b = y.map(|v| share(v, n, d));
        for j in 0..2 {
            x[j] -= a[j];
            y[j] -= b[j];
            q.input += a[j];
            q.output += b[j];
        }
        convert(a, b, price, q)
    };
    if cap > 0 && need > 0 {
        q.matched = split(cap.min(need), need, p, &mut q);
        assert!(q.matched.base <= cap);
    }
    if r.arb_bps > 0 {
        q.outside = split(
            r.arb_bps,
            BPS,
            p * u128::from(BPS - r.edge_bps) / u128::from(BPS),
            &mut q,
        );
    }
    if r.recycle {
        q.recycled = split(1, 1, p, &mut q);
        q.input -= q.recycled.base;
        q.output -= q.recycled.quote;
    }
    // Any remainder offset at the common average price has precisely
    // zero net cash flow and zero cost, so omit both cancelling legs.
    q
}

#[derive(Default)]
pub(super) struct Totals {
    net: u64,
    out: u64,
    premium: u64,
    sold: u64,
    received: u64,
    matched: u64,
    spent: u64,
    recycled: u64,
    losses: [i128; 2],
    debt_error: u64,
    dust: u64,
    min_scale: u128,
}

impl Inventory {
    fn neutral_order(&mut self, gross: u64, r: Route, t: &mut Totals) {
        let mut left = gross;
        while left > 0 {
            let amount = left.min(r.step);
            left -= amount;
            let c = self.curve();
            let units = self.units();
            let pricing = Policy {
                peak: r.premium_bps,
                ..NORMAL
            };
            let (fee, premium) = self.charges(0, amount, pricing, units.iter().sum());
            let net = amount - fee - premium;
            let cap = share(net, r.order_bps, BPS);
            // Reference solve for the ordinary part of the swap. The
            // matched amount and hedge terms depend on the ending price.
            let candidate = |z| offer(c, units, z, cap, r);
            let q = if r.arb_bps == BPS {
                // With full execution the quantity is independent of the
                // hedge price. Two floor operations lose under two atoms.
                let mut z = share(net, RESERVE, RESERVE + units[0] + units[1]);
                let gross = |v| v + share(v, units[0], RESERVE) + share(v, units[1], RESERVE);
                for _ in 0..2 {
                    if gross(z + 1) > net {
                        break;
                    }
                    z += 1;
                }
                assert!(gross(z) <= net && gross(z + 1) > net);
                candidate(z)
            } else if !r.recycle && r.arb_bps == 0 && cap == 0 {
                candidate(net)
            } else {
                let mut low = 0;
                let mut high = 2 * net;
                assert!(candidate(high).input > net);
                while high - low > 1 {
                    let mid = low + (high - low) / 2;
                    if candidate(mid).input <= net {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                candidate(low)
            };
            let dust = net - q.input;
            assert!(dust <= 4);
            t.dust = t.dust.max(dust);
            assert!(u128::from(q.matched.quote) * PRICE_SCALE <= u128::from(cap) * c.mark());
            let released = q.outside.base + q.matched.base;
            let bought = q.outside.quote + q.matched.quote;
            assert_eq!(
                i128::from(net) - i128::from(released),
                i128::from(q.z + dust) - q.cost[0]
            );
            assert_eq!(i128::from(q.output) - i128::from(bought), i128::from(q.dy) + q.cost[1]);
            // Same-slot srLP and hLP fee growth are checkpointed on the
            // old supply. The directed premium is a separate liability.
            let held = self.held;
            // An outside fill is a real transfer, including its discount.
            // No exposure can be assigned to an absent vault.
            for j in 0..2 {
                if units[j] == 0 {
                    assert_eq!((q.weights[j], q.cost[j]), (0, 0));
                }
            }
            self.post_cash(0, amount - premium, fee, q.output);
            if premium > 0 {
                self.assign_premium(0, premium, q.weights);
            }
            if released > 0 {
                self.market.side_mut(Base).debit_reserve(released, true).unwrap();
                self.held[0] -= released;
            }
            if bought > 0 {
                self.market.side_mut(Quote).credit_reserve(bought, true).unwrap();
                self.held[1] += bought;
            }
            assert_eq!(self.held, [held[0] + amount - released, held[1] + bought - q.output]);
            self.ordinary[0] += q.z + dust;
            self.ordinary[1] -= q.dy;
            for j in 0..2 {
                self.position[j][j] -= q.cost[j];
                t.losses[j] += q.cost[j];
            }
            self.settle_target(t);
            t.net += net;
            t.out += q.output;
            t.premium += premium;
            t.sold += q.outside.base;
            t.received += q.outside.quote;
            t.matched += q.matched.base;
            t.spent += q.matched.quote;
            t.recycled += q.recycled.base;
        }
    }

    pub(super) fn settle_target(&mut self, t: &mut Totals) {
        let norm = |v: u64| u128::from(v) * ATOM;
        let end = IntegratedCurveState {
            ordinary_base: norm(self.ordinary[0]),
            ordinary_quote: norm(self.ordinary[1]),
            base_hlp_equity: norm(atoms(self.position[0][0])),
            quote_hlp_equity: norm(atoms(self.position[1][1])),
            base_atom_nad: ATOM,
            quote_atom_nad: ATOM,
            ..Default::default()
        };
        let ideal = reconstruct_hlp_endpoint(end).unwrap();
        let target = [ideal.base_hlp_quote_debt, ideal.quote_hlp_base_debt];
        let mark = self.curve().mark();
        let m = &mut self.market;
        let plan = prepare_concentrated_hlp_transition_from_end(m, end, false, mark, 0, 0).unwrap();
        plan.consume(m, ProtocolCash::Required).unwrap();
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        check(m, self.held);
        assert_eq!(
            m.ordinary_inventory_point_nad().unwrap(),
            m.ordinary_curve_point_nad().unwrap()
        );
        assert!(mark.abs_diff(spot(m)) <= PRICE_SCALE / 1_000_000_000);
        assert_eq!(
            m.base_side.shares.srlp_supply,
            RESERVE + m.base_hlp_vault.srlp_shares + m.quote_hlp_vault.srlp_shares
        );
        let scale = book_scale(m);
        t.min_scale = t.min_scale.min(scale);
        for (j, vault) in [&m.base_hlp_vault, &m.quote_hlp_vault].into_iter().enumerate() {
            assert_eq!(vault.hlp_supply, self.receipts[j]);
            assert_eq!(vault.debt_shares, u128::from(vault.debt_principal));
            let deviation = vault.debt_principal.abs_diff(u64::try_from(target[j] / ATOM).unwrap());
            t.debt_error = t.debt_error.max(deviation);
            assert!(deviation <= 16, "debt error {deviation}");
            // A sub-share remainder is removed from curve reserves and
            // published to the depositor. Do not spend it a second time.
            let live = u64::try_from(m.hlp_live_reserve(ASSETS[j]).unwrap()).unwrap();
            let remaining = m.curve_reserve(ASSETS[j]).unwrap() - live - self.ordinary[j];
            assert!(atoms(self.position[j][j]).abs_diff(remaining) <= 8);
            self.position[j][j] = i128::from(remaining);
        }
    }
}
