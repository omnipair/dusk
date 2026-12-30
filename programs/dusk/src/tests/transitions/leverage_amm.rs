use super::*;
include!("../support/leverage_amm.rs");

const MODEL: Venue = Venue {
    outside_bps: BPS,
    leverage_fee_bps: 5,
    premium_bps: 100,
    step: CHUNK,
};

fn exercise(name: &str, config: AmmConfig, pair: [u64; 2], v: Venue, target_bps: u64) {
    let [b, q] = pair;
    let key = format!(
        "{name},{b},{q},{},{},{},{}",
        v.outside_bps,
        v.leverage_fee_bps,
        v.premium_bps,
        v.step / UNIT
    );
    let mut path = Inventory::new(config, pair.map(|x| x * UNIT), None);
    let initial = path.curve();
    let initial_held = path.held;
    let mut totals = Execution::default();
    let target = PRICE_SCALE * u128::from(target_bps) / u128::from(BPS);
    let opening_fees = path.market.side(Base).fees.swap_fee_custody_balance;
    for n in 1..=80u64 {
        // For equal-price comparisons, shorten the final order only.
        let mut amount = LOT;
        if target > 0 {
            let crosses = |a| {
                let mut probe = path.clone();
                probe.execute_lev(a, v).unwrap();
                probe.curve().mark() <= target
            };
            if crosses(LOT) {
                let mut low = 0;
                while amount - low > 1 {
                    let mid = low + (amount - low) / 2;
                    if crosses(mid) {
                        amount = mid;
                    } else {
                        low = mid;
                    }
                }
            }
        }
        let e = path
            .execute_lev(amount, v)
            .unwrap_or_else(|why| panic!("{key} at {n}: {why}"));
        totals.net += e.net;
        totals.output += e.output;
        totals.premium += e.premium;
        totals.external_base += e.external_base;
        totals.external_quote += e.external_quote;
        totals.recycled += e.recycled;
        totals.required_quote += e.required_quote;
        totals.profit += e.profit;
        totals.max_deviation = totals.max_deviation.max(e.max_deviation);
        totals.max_dust = totals.max_dust.max(e.max_dust);
        for j in 0..2 {
            totals.lp_volume[j] += e.lp_volume[j];
            totals.debt_volume[j] += e.debt_volume[j];
        }
        let gross = (n - 1) * LOT + amount;
        assert_eq!(
            path.held,
            [
                initial_held[0] + gross - totals.external_base,
                initial_held[1] + totals.external_quote - totals.output
            ]
        );
        assert_eq!(
            path.market.side(Base).fees.swap_fee_custody_balance - opening_fees,
            gross - totals.net
        );
        if v.outside_bps == 0 {
            assert_eq!((totals.external_base, totals.external_quote, totals.profit), (0, 0, 0));
        }
        if v.outside_bps == BPS {
            assert_eq!((totals.recycled, totals.required_quote), (0, 0));
        }
        if v.premium_bps == 0 {
            assert_eq!(totals.premium, 0);
        }
        assert!(ordinary_fees(&path, 0) + 1 >= share(gross, 30, BPS));
        if target > 0 {
            if path.curve().mark() > target {
                continue;
            }
            assert!(path.curve().mark().abs_diff(target) < PRICE_SCALE / 1_000_000_000);
        } else if ![1, 4, 10, 20, 40, 80].contains(&n) {
            continue;
        }
        let r = recover(&path, 0, 0);
        let other = recover(&path, 0, 1);
        assert_eq!(r.fees, other.fees);
        let delta = (0..2)
            .map(|j| r.principal[j].abs_diff(other.principal[j]))
            .max()
            .unwrap();
        assert!(delta <= 16);
        assert!(r.converted.abs_diff(other.converted) <= 2);
        let p = path.curve().mark();
        let probe = |amount| {
            let mut next = path.clone();
            let small = next.execute_lev(amount, v).unwrap();
            let end = next.curve().mark();
            let ordinary = reference(path.curve(), 0, small.net, 0).1;
            assert!(end < p && ordinary < p);
            (end, ordinary)
        };
        let (small, small_sr) = probe(1000 * UNIT);
        let (large, large_sr) = probe(LOT);
        let (_, ordinary) = reference(initial, 0, totals.net, 0);
        let (_, full) = reference(initial, 0, totals.net, 500_000 * UNIT);
        let [bp, qp] = r.principal;
        let [bf, qf] = r.fees;
        let [bl, ql] = path.units();
        let [bt, qt] = totals.lp_volume;
        let [bd, qd] = totals.debt_volume;
        println!("LEV,{key},{target_bps},{n},{gross},{},{},{},{},{},{},{},{},{},{},{bp},{qp},{bf},{qf},{},{},{p},{ordinary},{full},{small},{small_sr},{large},{large_sr},{bl},{ql},{bt},{qt},{bd},{qd},{},{},{},{},{delta}",
            totals.net,totals.output,totals.premium,totals.external_base,totals.external_quote,
            totals.recycled,totals.required_quote,totals.profit,totals.max_deviation,totals.max_dust,
            r.converted,r.ordinary_fee,path.position[0][1],path.position[1][0],path.nav(0),path.nav(1));
        if target > 0 {
            return;
        }
    }
    assert_eq!(target, 0, "did not reach {target_bps}");
}

#[test]
fn directional_leverage_market() {
    for (name, config) in [("bands", concentrated_config()), ("cp", AmmConfig::default())] {
        for pair in SPLITS {
            for outside_bps in [BPS, 5000, 0] {
                for premium_bps in [100, 0] {
                    let venue = Venue {
                        outside_bps,
                        premium_bps,
                        ..MODEL
                    };
                    exercise(name, config, pair, venue, 0);
                    if name == "bands" && pair == [250_000; 2] && premium_bps == 100 {
                        for target in [9800, 9000, 5000, 2500] {
                            exercise(name, config, pair, venue, target);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn variation() {
    for outside_bps in [BPS, 0] {
        let common = Venue { outside_bps, ..MODEL };
        for v in [
            Venue { step: LOT, ..common },
            Venue {
                step: 1000 * UNIT,
                ..common
            },
            Venue {
                leverage_fee_bps: 1,
                ..common
            },
            Venue {
                leverage_fee_bps: 20,
                ..common
            },
        ] {
            exercise("bands", concentrated_config(), [250_000; 2], v, 0);
        }
    }
}

#[test]
fn leverage_par_and_both_directions() {
    let lp = 250_000 * UNIT;
    assert_eq!(anchor(2 * lp, lp), Some(3 * lp));
    assert!(anchor(lp, lp).is_none());
    for j in 0..2 {
        let flat = ticket(j, [RESERVE; 2], PRICE_SCALE, lp, lp, 5).unwrap();
        assert_eq!(
            (flat.cash, flat.lp_delta, flat.debt_delta, flat.ratio_ppm),
            ([0; 2], 0, 0, 500_000)
        );
        let t = ticket(j, [RESERVE; 2], PRICE_SCALE * 99 / 100, lp, lp, 5).unwrap();
        assert!(t.edge > 0 && t.cash[0] < 0 && t.cash[1] > 0);
        assert_eq!(t.lp_delta.signum(), if j == 0 { -1 } else { 1 });
        assert_eq!(t.debt_delta.signum(), t.lp_delta.signum());
    }
}
