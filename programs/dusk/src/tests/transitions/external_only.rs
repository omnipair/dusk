use super::*;
include!("../support/external_only.rs");

mod loss_attribution {
    include!("loss_attribution.rs");
}

const NATIVE: Buyers = Buyers {
    cap: 500,
    wait: 0,
    edge: 1,
    periodic: false,
};
const CUSTOMERS: Buyers = Buyers { cap: 0, ..NATIVE };

fn replay_external(prefix: &str, spot_only: bool, pair: [u64; 2], route: ExposurePolicy, buyers: Buyers) {
    let records = orders(prefix, spot_only, 1);
    let mut p = Inventory::new(concentrated_config(), pair.map(|v| v * UNIT), None);
    let initial = p.curve().scale;
    let mut risk = Risk::default();
    let mut t = Metrics::default();
    let mut clearing = Clearing::default();
    let mut since = None;
    let mut peak = [0u64; 2];
    let mut crossed = 0;
    let mut probes = 0;
    let mut old_slot = 0;
    let mode = if route == MARK { "spot" } else { "close" };
    let [b, q] = pair;
    let key = format!(
        "{prefix},{spot_only},{b},{q},{mode},{},{},{},{}",
        buyers.cap, buyers.wait, buyers.edge, buyers.periodic
    );
    for (idx, row) in records.iter().enumerate() {
        if let Some(start) = since {
            if buyers.periodic {
                for (_, slot) in check_times(records[idx - 1], *row) {
                    let offer = observe(&p, risk, slot);
                    if clearing.attempt(&mut p, offer, buyers) {
                        since = None;
                        break;
                    }
                }
            }
            if since.is_some() && buyers.cap != 0 && row.ms >= start + buyers.wait * 1000 {
                let offer = observe(&p, risk, row.slot);
                if clearing.attempt(&mut p, offer, buyers) {
                    since = None;
                }
            }
        }
        risk = observe(&p, risk, row.slot);
        let old = p.skew(0).signum();
        p.measured_order(*row, 0, route, &mut t)
            .unwrap_or_else(|e| panic!("{key} {} {e}", row.slot));
        assert_eq!(t.returned, 0);
        let sign = p.skew(0).signum();
        if old != 0 && old != sign {
            crossed += 1;
        }
        if sign == 0 {
            since = None;
        } else if old != sign || since.is_none() {
            since = Some(row.ms);
        }
        risk = observe(&p, risk, row.slot);
        old_slot = row.slot;
        assert!(p.curve().scale + 16 * ATOM >= initial);
        let snap = p.snapshot(false);
        for j in 0..2 {
            t.worst[j] = t.worst[j].max(snap.loss[j]);
            peak[j] = peak[j].max(atoms(p.position[j][j]).abs_diff(snap.principal[j]));
        }
        // Demand test. Would a buyer arriving right now be able to
        // support exiting both vaults? Does not mutate the actual path.
        let (status, exit) = p.exit_probe(risk, buyers);
        if exit.is_some() {
            probes += 1;
        }
        if route == MARK && !spot_only && pair == EVEN && buyers.wait == 0 && buyers.edge == 1 && buyers.cap != 5 {
            let (kind, steps, elapsed, out) = if let Some(v) = exit {
                (status, 0, 0, Some(v))
            } else {
                queued_exit(p.clone(), &records[idx..], risk, buyers)
            };
            let loss = out.map_or(",".to_string(), |v| format!("{:.6},{:.6}", v.loss[0], v.loss[1]));
            println!(
                "WAITQ,{prefix},{},{},{},{kind},{steps},{elapsed},{loss}",
                buyers.cap, buyers.periodic, row.slot
            );
        }
    }
    let end = p.snapshot(false);
    let [bp, qp] = end.principal;
    let [bl, ql] = end.loss;
    let [[bb, bq], [qb, qq]] = end.fees;
    let [bw, qw] = t.worst;
    let [bx, qx] = [p.position[0][1], p.position[1][0]];
    let [bm, qm] = peak;
    let [ba, qa] = [0, 1].map(|j| route.fraction(p.receipts[j], p.risk_equity(p.open_side(), route).unwrap()[j]));
    let [bg, qg] = t.gross;
    let [sr0, sr1] = [0, 1].map(|j| ordinary_fees(&p, j));
    let d = p.open_side();
    let extra = 100. * (t.unmatched / t.actual - 1.);
    let all = 100. * (t.plain / t.actual - 1.);
    let next = price_probe(&p, route, d);
    let immediate = p.exit_probe(risk, buyers);
    let after = p.exit_probe(
        observe(&p, risk, old_slot + 3600000 / crate::constants::TARGET_MS_PER_SLOT),
        buyers,
    );
    let late = p.exit_probe(
        observe(&p, risk, old_slot + 21600000 / crate::constants::TARGET_MS_PER_SLOT),
        buyers,
    );
    let result = |(kind, s): (&str, Option<Snapshot>)| match s {
        Some(v) => format!("{kind},{:.6},{:.6}", v.loss[0], v.loss[1]),
        None => format!("{kind},,"),
    };
    let [px, py] = clearing.paid;
    assert_eq!(
        clearing.attempts,
        clearing.trades + clearing.no_bid + clearing.blocked + clearing.ineligible
    );
    println!("ONLY,{key},{},{bg},{qg},{sr0},{sr1},{},{},{},{crossed},{},{},{},{},{px},{py},{extra:.6},{all:.6},{d},{next:.6},{ba},{qa},{bp},{qp},{bx},{qx},{bb},{bq},{qb},{qq},{bl:.6},{ql:.6},{bw:.6},{qw:.6},{bm},{qm},{probes},{},{},{}",records.len(),t.net,t.matched,t.premium,clearing.trades,clearing.no_bid,clearing.blocked,clearing.ineligible,result(immediate),result(after),result(late));
}

#[test]
fn external_inventory_on_history() {
    for prefix in ["GWrm", "Bruf", "HyDX"] {
        for route in [EXAMPLE, MARK] {
            for buyers in [
                CUSTOMERS,
                NATIVE,
                Buyers { cap: 5, ..NATIVE },
                Buyers { wait: 300, ..NATIVE },
                Buyers { wait: 3600, ..NATIVE },
                Buyers { edge: 10, ..NATIVE },
                Buyers {
                    periodic: true,
                    ..NATIVE
                },
            ] {
                replay_external(prefix, false, EVEN, route, buyers);
                if prefix != "HyDX"
                    && matches!(
                        buyers,
                        Buyers {
                            wait: 0,
                            edge: 1,
                            periodic: false,
                            cap: 0 | 500
                        }
                    )
                {
                    replay_external(prefix, true, EVEN, route, buyers);
                    for pair in [[499_500, 500], [500, 499_500]] {
                        replay_external(prefix, false, pair, route, buyers);
                    }
                }
            }
        }
    }
}

#[test]
fn stale_inventory_never_pays_itself() {
    for side in 0..2 {
        let mut p = Inventory::new(concentrated_config(), EVEN.map(|v| v * UNIT), None);
        let mut t = Metrics::default();
        let trade = Order {
            ms: 0,
            slot: 100,
            side,
            gross: CHUNK,
        };
        let risk = observe(&p, Risk::default(), trade.slot);
        p.measured_order(trade, 0, MARK, &mut t).unwrap();
        let risk = observe(&p, risk, trade.slot);
        let later = observe(&p, risk, trade.slot + 100000);
        let before = p.clone();
        assert!(p.exit_probe(later, CUSTOMERS).1.is_none());
        assert!(p.exit_probe(later, NATIVE).1.is_some());
        assert_eq!(p.held, before.held);
        assert_eq!(p.position, before.position);
        p.measured_order(
            Order {
                side: 1 - side,
                gross: 100 * UNIT,
                ..trade
            },
            0,
            MARK,
            &mut t,
        )
        .unwrap();
        assert_eq!(p.ordinary, before.ordinary);
        assert!(p.skew(side) > 0 && p.skew(side) < before.skew(side));
        assert!(t.matched > 0 && t.returned == 0);
    }
}
