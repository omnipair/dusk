use super::*;
include!("../support/hybrid_lag.rs");

const OFF: Schedule = Schedule {
    every: 0,
    capacity: 0,
    orders_bps: 0,
    premium_bps: 100,
    stop_bps: 1000,
    inventory_bps: 0,
    trim_bps: 0,
};
const NOW: Schedule = Schedule {
    every: 1,
    capacity: u64::MAX,
    ..OFF
};
const SLOW: Schedule = Schedule { every: 20, ..NOW };
const CAPPED: Schedule = Schedule {
    capacity: 20_000 * UNIT,
    ..SLOW
};

fn report(key: &str, s: Schedule, path: &Inventory, t: History, initial: Curve, phase: &str) {
    let principal = path.joint_close(0).unwrap().0;
    let fraction = path.participation(s, principal);
    let pay = |first| {
        if path.skew(0) == 0 {
            recover_settled(path, 0, first, path.market.clone(), principal)
        } else {
            recover(path, 0, first)
        }
    };
    let a = pay(0);
    let b = pay(1);
    assert_eq!(a.fees, b.fees);
    let order = (0..2).map(|j| a.principal[j].abs_diff(b.principal[j])).max().unwrap();
    assert!(order <= 16 && a.converted.abs_diff(b.converted) <= 2);
    for j in 0..2 {
        assert!(a.fees[j] + 2 >= t.routed[j]);
    }
    let p = path.curve().mark();
    let probe = |amount| {
        let mut next = path.clone();
        let mut f = History::default();
        if next.delayed_slice(amount, s, s.every == 1, &mut f).is_err() {
            return (0, 0, 0);
        }
        let end = next.curve().mark();
        let plain = reference(path.curve(), 0, f.net, 0).1;
        let crossed = reference(path.curve(), 0, f.net - f.customer.base, 0).1;
        assert!(end < p && plain < p && crossed < p);
        (end, plain, crossed)
    };
    let (end, sr, crossed) = probe(1000 * UNIT);
    let (large, large_sr, large_crossed) = probe(CHUNK);
    let ordinary = reference(initial, 0, t.net, 0).1;
    let full = reference(initial, 0, t.net, 500_000 * UNIT).1;
    let [bp, qp] = a.principal;
    let [bf, qf] = a.fees;
    let [br, qr] = t.routed;
    let [bw, qw] = fraction;
    let [bd, qs] = [-path.position[0][1], path.position[1][0]];
    println!("LAG,{key},{phase},{},{},{},{},{br},{qr},{},{},{},{},{},{},{bd},{qs},{bw},{qw},{bp},{qp},{bf},{qf},{},{},{p},{ordinary},{full},{end},{sr},{crossed},{large},{large_sr},{large_crossed},{order},{},{}",
        t.gross,t.net,t.paid,t.premium,t.customer.base,t.customer.quote,t.arb.base,t.arb.quote,t.peak_open,t.max_fee,a.converted,a.ordinary_fee,t.returned,path.ordinary[0]-RESERVE);
}

fn run(pair: [u64; 2], s: Schedule) -> Option<(u64, &'static str)> {
    let [b, q] = pair;
    let cap = if s.capacity == u64::MAX {
        "full".to_string()
    } else {
        (s.capacity / UNIT).to_string()
    };
    let key = format!(
        "{b},{q},{},{},{cap},{},{},{},{}",
        s.orders_bps,
        s.every * CHUNK / UNIT,
        s.premium_bps,
        s.stop_bps,
        s.inventory_bps,
        s.trim_bps
    );
    let mut path = Inventory::new(concentrated_config(), pair.map(|v| v * UNIT), None);
    let initial = path.curve();
    let held = path.held;
    let mut t = History::default();
    for k in 1..=400u64 {
        let checkpoint = [5, 20, 50, 100, 200, 400].contains(&k);
        let arrive = s.every != 0 && k % s.every == 0;
        // At the identical customer trade, clone the path to measure a
        // depositor's recovery if the scheduled buyer has yet to arrive.
        if checkpoint && arrive && s.every > 1 {
            let mut waiting = path.clone();
            let mut log = t;
            if let Err(why) = waiting.delayed_slice(CHUNK, s, false, &mut log) {
                println!("BLOCKED,{key},before,{},{why}", k * CHUNK / UNIT);
            } else {
                report(&key, s, &waiting, log, initial, "before");
            }
        }
        let mut next = path.clone();
        let mut log = t;
        if let Err(why) = next.delayed_slice(CHUNK, s, arrive, &mut log) {
            println!("BLOCKED,{key},after,{},{why}", k * CHUNK / UNIT);
            report(&key, s, &path, t, initial, "last");
            return Some((k * CHUNK / UNIT, why));
        }
        path = next;
        t = log;
        assert!(path.curve().scale + 16 * ATOM >= initial.scale);
        assert!(ordinary_fees(&path, 0) + 1 >= share(t.gross, 30, BPS));
        assert_eq!(
            path.held,
            [
                held[0] + t.gross - t.customer.base - t.arb.base,
                held[1] + t.customer.quote + t.arb.quote - t.paid
            ]
        );
        if s.every == 0 {
            assert_eq!((t.arb.base, t.arb.quote), (0, 0));
        }
        if s.orders_bps == 0 {
            assert_eq!((t.customer.base, t.customer.quote), (0, 0));
        }
        if arrive && s.capacity == u64::MAX {
            assert_eq!(path.skew(0), 0);
        }
        if checkpoint {
            report(&key, s, &path, t, initial, "after");
        }
    }
    None
}

#[test]
fn latency_and_capacity() {
    for pair in [[250_000; 2], [499_500, 500], [500, 499_500]] {
        for orders_bps in [0, 2500] {
            for r in [
                NOW,
                Schedule { every: 5, ..NOW },
                SLOW,
                Schedule { every: 100, ..NOW },
                CAPPED,
                OFF,
            ] {
                let stopped = run(pair, Schedule { orders_bps, ..r });
                let expected = if orders_bps > 0 || r.every > 0 {
                    None
                } else {
                    Some(match pair[0] {
                        250000 => (1_545_000, "last_exit"),
                        499500 => (1_470_000, "joint"),
                        _ => (1_630_000, "last_exit"),
                    })
                };
                assert_eq!(stopped, expected);
            }
        }
    }
}

#[test]
fn fee_and_fade() {
    for orders_bps in [0, 2500] {
        for r in [SLOW, CAPPED, OFF] {
            for setting in [
                Schedule { premium_bps: 0, ..r },
                Schedule { stop_bps: 500, ..r },
                Schedule {
                    inventory_bps: 1000,
                    ..r
                },
            ] {
                let stopped = run([250_000; 2], Schedule { orders_bps, ..setting });
                let expected = if orders_bps > 0 || r.every > 0 || setting.inventory_bps > 0 {
                    None
                } else if setting.premium_bps == 0 {
                    Some((1_535_000, "last_exit"))
                } else {
                    Some((1_795_000, "last_exit"))
                };
                assert_eq!(stopped, expected);
            }
        }
    }
}

#[test]
fn bounded_inventory_sales() {
    for pair in [[250_000; 2], [499_500, 500], [500, 499_500]] {
        for orders_bps in [0, 2500] {
            for r in [SLOW, CAPPED, OFF] {
                for trim_bps in [50, 200, 500] {
                    let stopped = run(
                        pair,
                        Schedule {
                            orders_bps,
                            trim_bps,
                            ..r
                        },
                    );
                    assert_eq!(stopped, None);
                }
            }
        }
    }
}
