use super::*;
include!("../support/ownership_hedge.rs");

const EXTERNAL: Route = Route {
    order_bps: 0,
    arb_bps: BPS,
    edge_bps: 5,
    recycle: true,
    premium_bps: 100,
    step: CHUNK,
};
const INTERNAL: Route = Route { arb_bps: 0, ..EXTERNAL };

fn stress(name: &str, config: AmmConfig, pair: [u64; 2], mode: &str, r: Route) {
    run_path(name, config, pair, mode, r, 0);
    if name == "bands"
        && pair == [250_000; 2]
        && r.edge_bps == 5
        && r.step == CHUNK
        && r.premium_bps == 100
        && (r.order_bps == 0 || r.order_bps == 2500)
    {
        run_path(name, config, pair, mode, r, 5000);
    }
}

fn run_path(name: &str, config: AmmConfig, pair: [u64; 2], mode: &str, r: Route, stop_bps: u64) {
    let target = u128::from(stop_bps) * PRICE_SCALE / u128::from(BPS);
    let [b, q] = pair;
    let mut path = Inventory::new(config, pair.map(|v| v * UNIT), None);
    let initial = path.curve();
    let held = path.held;
    let mut t = Totals {
        min_scale: book_scale(&path.market),
        ..Default::default()
    };
    let start_scale = t.min_scale;
    let key = format!(
        "{name},{b},{q},{mode},{},{},{},{},{}",
        r.order_bps,
        r.arb_bps,
        r.edge_bps,
        r.premium_bps,
        r.step / UNIT
    );
    for n in 1..=80u64 {
        let mut amount = LOT;
        if target > 0 {
            let reaches = |a| {
                let mut p = path.clone();
                p.neutral_order(a, r, &mut Totals::default());
                spot(&p.market) <= target
            };
            if reaches(amount) {
                let mut lo = 0;
                while amount - lo > 1 {
                    let mid = lo + (amount - lo) / 2;
                    if reaches(mid) {
                        amount = mid;
                    } else {
                        lo = mid;
                    }
                }
            }
        }
        let gross = (n - 1) * LOT + amount;
        path.neutral_order(amount, r, &mut t);
        assert_eq!(
            path.held,
            [
                held[0] + gross - t.sold - t.matched,
                held[1] + t.received + t.spent - t.out
            ]
        );
        assert!(t.min_scale + 16 * ATOM >= start_scale);
        assert!(ordinary_fees(&path, 0) + 1 >= share(gross, 30, BPS));
        if r.arb_bps == 0 {
            assert_eq!((t.sold, t.received), (0, 0));
        }
        if r.order_bps == 0 {
            assert_eq!((t.matched, t.spent), (0, 0));
        }
        if r.premium_bps == 0 {
            assert_eq!(t.premium, 0);
        }
        if target > 0 {
            if spot(&path.market) > target {
                continue;
            }
            assert!(spot(&path.market).abs_diff(target) < PRICE_SCALE / 1_000_000_000);
        } else if ![1, 4, 10, 20, 40, 80].contains(&n) {
            continue;
        }
        let equity = [atoms(path.position[0][0]), atoms(path.position[1][1])];
        let pay = |first| recover_settled(&path, 0, first, path.market.clone(), equity);
        let a = pay(0);
        let other = pay(1);
        let diff = (0..2)
            .map(|j| a.principal[j].abs_diff(other.principal[j]))
            .max()
            .unwrap();
        assert!(diff <= 16);
        assert_eq!(a.fees, other.fees);
        assert!(a.converted.abs_diff(other.converted) <= 2);
        let p = spot(&path.market);
        let probe = |size| {
            let mut next = path.clone();
            let mut small = Totals::default();
            next.neutral_order(size, r, &mut small);
            let end = spot(&next.market);
            let sr = reference(path.curve(), 0, small.net, 0).1;
            // An ordinary venue can also directly cross the two customer
            // orders. Compare the same net physical amount left for it.
            let crossed = reference(path.curve(), 0, small.net - small.matched, 0).1;
            let all = reference(path.curve(), 0, small.net - small.matched - small.sold, 0).1;
            assert!(end < p && sr < p && crossed < p && all < p);
            // With identical transfers the only difference in ordinary
            // input is the amount supplied by the base vault to rehedge.
            let actual = small.net - small.matched - small.sold;
            let exact = reference(
                path.curve(),
                0,
                actual
                    .checked_add_signed(i64::try_from(small.losses[0]).unwrap())
                    .unwrap(),
                0,
            )
            .1;
            assert!(end.abs_diff(exact) < PRICE_SCALE / 1_000_000_000);
            (end, sr, crossed, all)
        };
        let (end, sr, crossed, all) = probe(1000 * UNIT);
        let (large, plain, matched, all_large) = probe(LOT);
        let (_, ordinary) = reference(initial, 0, t.net, 0);
        let (_, full) = reference(initial, 0, t.net, 500_000 * UNIT);
        let [x, y] = path.ordinary;
        let [bp, qp] = a.principal;
        let [bf, qf] = a.fees;
        let [bc, qc] = t.losses;
        println!("OWN,{key},{stop_bps},{n},{gross},{},{},{},{},{},{},{},{},{bc},{qc},{bp},{qp},{bf},{qf},{},{},{x},{y},{p},{ordinary},{full},{end},{sr},{crossed},{all},{large},{plain},{matched},{all_large},{},{},{diff}",
            t.net,t.out,t.premium,t.sold,t.received,t.matched,t.spent,t.recycled,a.converted,a.ordinary_fee,t.debt_error,t.dust);
        if target > 0 {
            return;
        }
    }
    assert_eq!(target, 0);
}

#[test]
fn one_way() {
    for (name, config) in [("bands", concentrated_config()), ("cp", AmmConfig::default())] {
        for pair in SPLITS {
            for (mode, r) in [
                ("external", EXTERNAL),
                (
                    "half",
                    Route {
                        arb_bps: 5000,
                        ..EXTERNAL
                    },
                ),
                ("internal", INTERNAL),
                (
                    "average",
                    Route {
                        recycle: false,
                        premium_bps: 0,
                        ..INTERNAL
                    },
                ),
            ] {
                stress(name, config, pair, mode, r);
            }
        }
    }
}

#[test]
fn orders() {
    for pair in [[250000; 2], [499500, 500], [500, 499500]] {
        for order_bps in [1000, 2500, 5000] {
            for (mode, r) in [("matched", INTERNAL), ("hybrid", EXTERNAL)] {
                stress("bands", concentrated_config(), pair, mode, Route { order_bps, ..r });
            }
        }
    }
}

#[test]
fn cadence() {
    for (mode, route) in [("external", EXTERNAL), ("internal", INTERNAL)] {
        for r in [
            Route {
                step: 1000 * UNIT,
                ..route
            },
            Route { step: LOT, ..route },
            Route {
                premium_bps: 0,
                ..route
            },
        ] {
            stress("bands", concentrated_config(), [250000; 2], mode, r);
        }
    }
    for edge_bps in [0, 20, 50] {
        stress(
            "bands",
            concentrated_config(),
            [250000; 2],
            "external",
            Route { edge_bps, ..EXTERNAL },
        );
    }
}
