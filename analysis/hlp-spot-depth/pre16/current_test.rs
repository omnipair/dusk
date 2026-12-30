mod pre16_replay {
    use super::study_settlement::*;
    use super::*;
    use crate::transitions::amm::SwapRequest;
    use MarketAsset::{Base, Quote};
    #[test]
    fn replay_current() {
        for line in include_str!("cases.txt").lines() {
            let nums: Vec<u64> = line.split(',').map(|n| n.parse().unwrap()).collect();
            let [id, side, gross, b, q, interest, fee, old_out, old_x, old_y, old_supply, nav_b, nav_q] =
                nums[..]
            else {
                panic!()
            };
            let asset = if side == 0 { Base } else { Quote };
            let mut start = setup(b, q, fee, interest);
            let balances = |out: u64| {
                if side == 0 {
                    [R as u64 + b + gross, R as u64 + q - out]
                } else {
                    [R as u64 + b - out, R as u64 + q + gross]
                }
            };
            let prepared = SwapRequest {
                current_slot: SLOT,
                current_unix_timestamp: 0,
                asset_in: asset,
                reserve_credit: gross,
                protocol_fee_bps: 0,
            }
            .prepare(&mut start)
            .unwrap();
            let net = prepared.quote.fee.amount_in_for_quote;
            let mut base = start.clone();
            let mut vanilla = prepared.clone();
            let out = vanilla.quote.amount_out;
            let done = vanilla
                .finalize_state(&mut base, SLOT, 0, ProtocolAuctionSplit::default())
                .unwrap();
            check(&base, balances(out)).unwrap();
            let spot = base.current_concentrated_spot_price_e18().unwrap().unwrap();
            let mut row = vec![
                id as i128,
                net as i128,
                out as i128,
                spot as i128,
                done.base_rebalance.interest_paid as i128,
                done.quote_rebalance.interest_paid as i128,
            ];
            // Index-shock rows are controls for the separate funding ledger.
            // They do not attempt to trade against unpaid interest.
            if interest == 0 && b + q > 0 {
                let state = start.integrated_curve_state_nad().unwrap();
                assert_eq!(state.ordinary_base, R * ATOM);
                assert_eq!(state.ordinary_quote, R * ATOM);
                let (after_x, after_y) = if side == 0 {
                    (R + net as u128, R - old_out as u128)
                } else {
                    (R - old_out as u128, R + net as u128)
                };
                let historical_x = (R * old_x as u128).div_ceil(old_supply as u128);
                let historical_y = (R * old_y as u128).div_ceil(old_supply as u128);
                // Old ordinary share split (including its price), with the
                // input and output vaults each kept at their starting equity.
                let attempt = |x, y, db, dq| {
                    settle(&start, &prepared, balances(old_out), old_out, [x, y], [db, dq])
                        .map(|(_, price, payouts)| (price, payouts))
                };
                let strict = attempt(historical_x, historical_y, 0, 0);
                if let Err(err) = &strict {
                    println!("STRICT,{id},{err:?}");
                }
                let marked = attempt(
                    historical_x,
                    historical_y,
                    (nav_b / 1000) as i128 - b as i128,
                    (nav_q / 1000) as i128 - q as i128,
                );
                if let Err(err) = &marked {
                    println!("MARKED,{id},{err:?}");
                }
                // Preserve ordinary K. A single vault can pay in only one
                // asset, so its other coordinate follows the actual cash.
                // With both vaults, keep the old price ray as closely as
                // whole atoms permit and charge the actual inventory changes.
                let (x, y) = if q == 0 {
                    ((R * R).div_ceil(after_y), after_y)
                } else if b == 0 {
                    (after_x, (R * R).div_ceil(after_x))
                } else {
                    (historical_x, (R * R).div_ceil(historical_x))
                };
                assert!(x * y >= R * R);
                let db = after_x as i128 - x as i128;
                let dq = after_y as i128 - y as i128;
                if b == 0 {
                    assert_eq!(db, 0);
                }
                if q == 0 {
                    assert_eq!(dq, 0);
                }
                let (hybrid, payouts) = attempt(x, y, db, dq).unwrap();
                row.extend([
                    i128::from(strict.is_ok()),
                    i128::from(marked.is_ok()),
                    db,
                    dq,
                    hybrid as i128,
                    x as i128,
                    y as i128,
                ]);
                row.extend(payouts.map(i128::from));
            } else {
                row.extend([-1, -1, 0, 0, 0, 0, 0]);
                row.extend([0; 4]);
            }
            println!(
                "CURRENT,{}",
                row.iter().map(i128::to_string).collect::<Vec<_>>().join(",")
            );
        }
    }
}
