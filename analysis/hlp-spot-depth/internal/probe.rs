mod internal_study {
    use super::study_settlement::*;
    use super::*;
    use crate::transitions::amm::SwapRequest;
    use MarketAsset::{Base, Quote};

    fn order(side: u64, a: u64, b: u64) -> [u64; 2] {
        if side == 0 {
            [a, b]
        } else {
            [b, a]
        }
    }

    #[test]
    fn replay_internal_study() {
        for line in include_str!("internal.txt").lines() {
            let fields: Vec<u64> = line.split(',').map(|f| f.parse().unwrap()).collect();
            let [id, side, b, q, gross, net, out, di, do_, dli, dlo, li, lo, fixed] = fields[..] else {
                panic!()
            };
            let asset = if side == 0 { Base } else { Quote };
            let mut start = setup(b, q, 30, 0);
            let request = |asset_in, reserve_credit| SwapRequest {
                current_slot: SLOT,
                current_unix_timestamp: 0,
                asset_in,
                reserve_credit,
                protocol_fee_bps: 0,
            };
            let mut simple = start.clone();
            let swap = request(asset, gross).prepare(&mut start).unwrap();
            assert_eq!(swap.quote.fee.amount_in_for_quote, net);
            let state = start.integrated_curve_state_nad().unwrap();
            assert_eq!((state.ordinary_base, state.ordinary_quote), (R * ATOM, R * ATOM));
            let held = |received| {
                if side == 0 {
                    [R as u64 + b + gross, R as u64 + q - received]
                } else {
                    [R as u64 + b - received, R as u64 + q + gross]
                }
            };
            let mut control = start.clone();
            let regular = swap.quote.amount_out;
            swap.clone()
                .finalize_state(&mut control, SLOT, 0, ProtocolAuctionSplit::default())
                .unwrap();
            check(&control, held(regular)).unwrap();
            let p0 = control.current_concentrated_spot_price_e18().unwrap().unwrap();
            if fixed == 1 {
                // Second independent path. Let the real quote builder prepare
                // the curve, cache, price, debt and settlement from the bonus.
                let target = if asset == Base { q } else { b };
                crate::transitions::amm::STUDY_BUDGET.with(|v| v.set(Some(target * 9 / 10_000)));
                let mut quoted = request(asset, gross).prepare(&mut simple).unwrap();
                let improved = quoted.quote.amount_out;
                assert!(
                    improved.abs_diff(out) <= 1,
                    "bonus mismatch {id}: {improved} {out}"
                );
                assert!(improved >= regular && improved - regular <= target * 9 / 10_000);
                quoted
                    .finalize_state(&mut simple, SLOT, 0, ProtocolAuctionSplit::default())
                    .unwrap();
                check(&simple, held(improved)).unwrap();
                let p = simple.current_concentrated_spot_price_e18().unwrap().unwrap();
                assert!(p.abs_diff(p0) < 10_000_000, "bonus price drift {id}: {p} vs {p0}");
            }
            assert!(out >= regular, "case {id}: output worse than control");
            let endpoint = |i, o, loss_i, loss_o| {
                let ord = order(side, i, o).map(u128::from);
                let deltas = order(side, loss_i, loss_o).map(|d| -i128::from(d));
                settle(&start, &swap, held(out), out, ord, deltas)
            };
            // Ask whether keeping the price of the proposed deeper curve,
            // with each independent mark loss, is a valid current settlement.
            if di != 0 {
                let rejection = match endpoint(di, do_, dli, dlo) {
                    Err(err) => format!("{err:?}"),
                    Ok(_) => panic!("unexpected direct clearing in {id}"),
                };
                assert!(
                    rejection.contains("BrokenInvariant")
                        && rejection.contains("hlp/engine.rs")
                        && rejection.contains("line: 1705"),
                    "{id} {rejection}"
                );
            }
            // Resolve both sale orders at a common average price. Complete
            // settlement and redeem in both orders on independent clones.
            let left = R as u64 + net + li;
            let right = R as u64 - out + lo;
            assert!(u128::from(left) * u128::from(right) >= R * R);
            let (mut market, price, payouts) =
                endpoint(left, right, li, lo).unwrap_or_else(|e| panic!("settlement {id}: {e:?}"));
            let [lb, lq] = order(side, li, lo);
            let [ex, ey] = order(side, left, right);
            let point = market.ordinary_curve_point_nad().unwrap();
            assert!(point.base_reserve.abs_diff(ex as u128 * ATOM) <= 3 * ATOM);
            assert!(point.quote_reserve.abs_diff(ey as u128 * ATOM) <= 3 * ATOM);
            let mut slip = 0;
            let mut drift = 0;
            for (k, due) in [b - lb, q - lq].into_iter().enumerate() {
                for j in [k, k + 2] {
                    slip = slip.max(payouts[j].abs_diff(due));
                }
                drift = drift.max(payouts[k].abs_diff(payouts[k + 2]));
            }
            assert!(
                slip <= 6 && drift <= 4,
                "{id}: exit error {slip}, order delta {drift}"
            );

            // Diagnostic only. The second trade gets the unmodified ordinary
            // quote. No second use of either vault's budget or fee revenue.
            let mut reverse = request(asset.opposite(), out).prepare(&mut market).unwrap();
            let ret = reverse.quote.amount_out;
            reverse
                .finalize_state(&mut market, SLOT, 0, ProtocolAuctionSplit::default())
                .unwrap();
            let mut final_balances = held(0);
            final_balances[side as usize] -= ret;
            check(&market, final_balances).unwrap_or_else(|_| {
                panic!("reverse custody in {id}");
            });
            println!(
                "INTERNAL,{id},{regular},{p0},{price},{},{},{},{},{slip},{drift},{ret}",
                payouts[0], payouts[1], payouts[2], payouts[3]
            );
        }
    }
}
