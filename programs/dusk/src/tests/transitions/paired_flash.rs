use super::*;
include!("../support/paired_flash.rs");

mod external_only {
    include!("external_only.rs");
}

#[test]
fn funded_pair_is_atomic() {
    for i in 0..2 {
        let mut p = Inventory::new(concentrated_config(), EVEN.map(|v| v * UNIT), None);
        let risk = observe(&p, Risk::default(), 100);
        assert!(matches!(p.begin_pair(risk, 500, 1, false), Err(Skip::Ineligible)));
        p.historical_order(
            Order {
                slot: 100,
                ms: 0,
                side: i,
                gross: CHUNK,
            },
            0,
            &mut Metrics::default(),
        )
        .unwrap();
        let risk = observe(&p, risk, 100);
        let risk = observe(&p, risk, 30100);
        let before = p.clone();
        let first = p.begin_pair(risk, 500, 1, false).unwrap();
        let q = first.terms;
        assert_eq!(first.settle(q.due() - 1), Err(Skip::Payment));
        let mut cancelled = p.begin_pair(risk, 500, 1, false).unwrap();
        cancelled.staged.market.side_mut(ASSETS[i]).reserves.flash_receivable -= 1;
        assert_eq!(cancelled.settle(q.due()), Err(Skip::Receipt));
        assert!(matches!(p.begin_pair(risk, 500, 501, false), Err(Skip::NoBuyer)));
        assert_eq!(p.position, before.position);
        assert_eq!(p.held, before.held);
        assert!(!p.market.hlp_flash_open());
        let session = p.begin_pair(risk, 500, 1, false).unwrap();
        let r = session.settle(q.due()).unwrap();
        assert_eq!(r.i, i);
        assert_eq!(p.skew(i), 0);
        assert!((before.position[i][i] - i128::from(q.cost)).abs_diff(p.position[i][i]) <= 8);
        assert!((before.position[1 - i][1 - i] + i128::from(q.proceeds)).abs_diff(p.position[1 - i][1 - i]) <= 8);
        println!("PAID,{r:?}");
    }
}

// One buyer opportunity before a later recorded order. The caller
// cannot trade against the historical order before paying the market.
fn paired_replay(prefix: &str, spot_only: bool, pair: [u64; 2], trigger: u64, wait: u64, cap: u64, retry: bool) {
    let orders = orders(prefix, spot_only, 1);
    let mut p = Inventory::new(concentrated_config(), pair.map(|x| x * UNIT), None);
    let initial = p.curve().scale;
    let mut risk = Risk::default();
    let mut t = Metrics::default();
    let mut since = None;
    let mut rejected = [0; 3];
    let mut discount = 0;
    let mut collateral = [0u64; 2];
    let mut payment = [0u64; 2];
    let mut peak = 0;
    let mut shortfall = 0;
    let mut retried = 0;
    let mut adjusted = 0;
    let [b, q] = pair;
    let key = format!("{prefix},{spot_only},{b},{q},{trigger},{wait},{cap}");
    for order in &orders {
        risk = observe(&p, risk, order.slot);
        if let Some(start) = since {
            if order.ms >= start + wait * 1000 {
                // Simulate the quote before submission. A buyer can offer
                // one more payment atom and take one less collateral atom
                // once if the projected srLP redemption would round down.
                let mut fill = |round_up| {
                    p.begin_pair(risk, cap, 1, round_up).and_then(|session| {
                        let due = session.terms.due();
                        session.settle(due)
                    })
                };
                let mut attempt = fill(false);
                if let Err(Skip::Ordinary(n)) = attempt {
                    shortfall = shortfall.max(n);
                    if retry {
                        retried += 1;
                        attempt = fill(true);
                        if attempt.is_ok() {
                            adjusted += 1;
                        }
                    }
                }
                match attempt {
                    Ok(v) => {
                        t.buys += 1;
                        discount += v.discount;
                        collateral[v.i] += v.delivered();
                        payment[1 - v.i] += v.due();
                        assert_eq!(p.skew(0), 0);
                        since = None;
                    }
                    Err(Skip::Ineligible) => rejected[0] += 1,
                    Err(Skip::NoBuyer) => rejected[1] += 1,
                    Err(Skip::Ordinary(n)) => {
                        shortfall = shortfall.max(n);
                        rejected[2] += 1;
                    }
                    Err(e) => panic!("{key} unexpected settlement failure {e:?}"),
                }
            }
        }
        let old = p.skew(0).signum();
        p.historical_order(*order, trigger, &mut t)
            .unwrap_or_else(|why| panic!("{key} {} {why}", order.slot));
        let new = p.skew(0).signum();
        if new == 0 {
            since = None;
        } else if new != old || since.is_none() {
            since = Some(order.ms);
        }
        risk = observe(&p, risk, order.slot);
        assert!(p.curve().scale + 16 * ATOM >= initial);
        p.realized(&mut t);
        peak = peak.max(p.skew(0).unsigned_abs());
    }
    let (principal, loss) = p.realized(&mut t);
    let mut probe = Metrics::default();
    let side = p.open_side();
    p.clone()
        .historical_order(
            Order {
                side,
                ms: 0,
                slot: SLOT,
                gross: 1000 * UNIT,
            },
            trigger,
            &mut probe,
        )
        .unwrap();
    assert_eq!(probe.matched, 0);
    let extra = 100. * (t.unmatched / t.actual - 1.);
    let crossed = 100. * (t.plain / t.actual - 1.);
    let next = 100. * (probe.plain / probe.actual - 1.);
    let [ineligible, no_bid, guard] = rejected;
    let [bp, qp] = principal;
    let [bl, ql] = loss;
    let [bw, qw] = t.worst;
    let [bx, qx] = collateral;
    let [by, qy] = payment;
    let [sf0, sf1] = [0, 1].map(|j| ordinary_fees(&p, j));
    let [bg, qg] = t.gross;
    println!("PAIR,{key},{},{},{ineligible},{no_bid},{guard},{discount},{bx},{qx},{by},{qy},{bg},{qg},{sf0},{sf1},{},{},{},{peak},{extra:.6},{crossed:.6},{side},{next:.6},{bp},{qp},{bl:.6},{ql:.6},{bw:.6},{qw:.6},{},{retry},{retried},{adjusted},{shortfall}",orders.len(),t.buys,t.net,t.matched,t.premium,t.max_order_diff);
}

#[test]
fn recorded_paired_rescues() {
    for prefix in ["GWrm", "Bruf", "HyDX"] {
        for trigger in [50, 200, 0, 10, 25, 100, 500] {
            paired_replay(prefix, false, EVEN, trigger, 0, 0, false);
            for cap in [5, 500] {
                if prefix != "HyDX" && trigger == 50 {
                    paired_replay(prefix, false, EVEN, trigger, 0, cap, false);
                }
                paired_replay(prefix, false, EVEN, trigger, 0, cap, true);
                if prefix == "HyDX" {
                    continue;
                }
                for wait in [300, 3600] {
                    paired_replay(prefix, false, EVEN, trigger, wait, cap, true);
                }
                if [50, 200, 0].contains(&trigger) {
                    paired_replay(prefix, true, EVEN, trigger, 0, cap, true);
                    for pair in [[499_500, 500], [500, 499_500]] {
                        paired_replay(prefix, false, pair, trigger, 0, cap, true);
                    }
                }
            }
        }
    }
}
