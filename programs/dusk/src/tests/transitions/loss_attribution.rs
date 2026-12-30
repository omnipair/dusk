use super::*;
include!("../support/loss_attribution.rs");

#[test]
fn reconcile_each_order_and_each_vault() {
    for market in ["GWrm", "Bruf", "HyDX"] {
        let frequent = Buyers {
            periodic: true,
            ..NATIVE
        };
        for (schedule, buyers, size_divisor) in [
            ("customers", CUSTOMERS, 1),
            ("once", NATIVE, 1),
            ("frequent", frequent, 1),
            ("cap5", Buyers { cap: 5, ..NATIVE }, 1),
            ("frequent5", Buyers { cap: 5, ..frequent }, 1),
            ("half", frequent, 2),
            ("fifth", frequent, 5),
        ] {
            let mut p = Inventory::new(concentrated_config(), EVEN.map(|v| v * UNIT), None);
            let mut t = Metrics::default();
            let mut clearing = Clearing::default();
            let mut risk = Risk::default();
            let tape = orders(market, false, size_divisor);
            let seed = [0, 1].map(|j| i128::from(p.receipts[j]) - p.nav(j));
            assert!(seed.iter().all(|v| v.abs() <= 2));
            let mut loss = seed;
            for (idx, &order) in tape.iter().enumerate() {
                risk = observe(&p, risk, order.slot);
                let opening = navs(&p);
                let start = p.curve().mark();
                let mut rows = attribute_order(&mut p, order, &mut t);
                risk = observe(&p, risk, order.slot);
                let traded = p.clone();
                let end = traded.curve().mark();
                let fill = gap_fill(&mut p, risk, buyers, order, tape.get(idx + 1).copied(), &mut clearing);
                if let Some(terms) = fill {
                    account_fill(&traded, &p, terms, &mut rows);
                }
                let settled = u8::from(fill.is_some());
                let discount = fill.map_or(0, |q| q.discount);
                // Effective concession relative to the open book, including
                // both legs, the reference-price floor and rounding.
                let edge = fill.map_or(0., |q| {
                    let fair = q.delivered() as f64 * in_opposite(end, q.i) as f64 / PRICE_SCALE as f64;
                    (1. - q.due() as f64 / fair) * BPS as f64
                });
                let slot = order.slot;
                let gross = order.gross;
                for j in 0..2 {
                    let row = rows[j];
                    assert_eq!(row.total(), opening[j] - p.nav(j));
                    loss[j] += row.total();
                    assert_eq!(loss[j], i128::from(p.receipts[j]) - p.nav(j));
                    let Attribution {
                        matched,
                        carried,
                        earlier,
                        fresh,
                        flash,
                        rebuild,
                    } = row;
                    let (before, after) = (gross_multiple(&traded, j), gross_multiple(&p, j));
                    let (d0, d1) = (debt(&traded, j), debt(&p, j));
                    let nav = p.nav(j);
                    println!(
                        "ATTR,{market},{schedule},{slot},{j},{gross},{start},{end},{matched},{carried},{earlier},{fresh},{flash},{rebuild},{settled},{discount},{before:.9},{after:.9},{d0},{d1},{nav},{edge:.6}"
                    );
                }
            }
            let end = p.snapshot(false);
            let fills = clearing.trades;
            let depth = 100. * (t.unmatched / t.actual - 1.);
            assert_eq!(t.premium, t.directed.iter().flatten().sum::<u64>());
            for j in 0..2 {
                let [base, quote] = end.fees[j];
                let [ib, iq] = t.directed[j];
                let fee = p.value(j, end.fees[j].map(i128::from));
                let premium = p.value(j, t.directed[j].map(i128::from));
                let standard = fee - premium;
                assert!(standard >= 0 && base >= ib && quote >= iq);
                let principal = loss[j];
                let net = principal - fee;
                let pct = end.loss[j];
                let deposit = p.receipts[j];
                assert!((net as f64 * 100. / deposit as f64 - pct).abs() < 1e-10);
                println!(
                    "BRIDGE,{market},{schedule},{j},{deposit},{principal},{standard},{premium},{net},{pct:.6},{base},{quote},{ib},{iq},{fills},{depth:.6},{}", seed[j]
                );
            }
        }
    }
}
