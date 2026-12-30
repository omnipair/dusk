#[test]
fn replay_historical() {
    use MarketAsset::{Base, Quote};
    for line in include_str!("cases.txt").lines() {
        let nums: Vec<u64> = line.split(',').map(|n| n.parse().unwrap()).collect();
        let [id, side, size, base, quote, interest, fee] = nums[..] else {
            panic!()
        };
        let mut m = seeded_market();
        configure_market_depth(&mut m, 1_000_000_000_000, 10_000);
        m.base_side.asset_decimals = 6;
        m.quote_side.asset_decimals = 6;
        m.config.swap_fee_bps = fee as u16;
        let asset = if side == 0 { Base } else { Quote };
        for (target, amount) in [(Base, base), (Quote, quote)] {
            if amount > 0 {
                DepositSingleSided::new(target, amount, 1).apply(&mut m).unwrap();
            }
        }
        // Independent stress cases change only the index, with no elapsed
        // time at the actual trade. Principal and indexed debt stay separate.
        m.debt.base_borrow_index_nad += NAD as u128 * interest as u128 / 10_000;
        m.debt.quote_borrow_index_nad = m.debt.base_borrow_index_nad;
        m.debt.last_accrual_slot = 1;
        m.accrue_interest_to_slot(1).unwrap();
        // HISTORICAL_UPDATE
        m.refresh_risk().unwrap();
        m.assert_risk_circuit_breakers().unwrap();
        m.assert_market_invariants().unwrap();
        let initial = |a| hlp_nav_nad(&m, a).unwrap();
        let (before_b, before_q) = (initial(Base), initial(Quote));
        let initial_out = calculate_raw_amount_out(
            m.side(asset).unwrap().reserves.live_reserve,
            m.side(asset.opposite()).unwrap().reserves.live_reserve,
            size - (size * fee).div_ceil(10_000),
        )
        .unwrap();
        let (x, y, out, supply, eligible_b, eligible_q, paid_b, paid_q) =
            crate::instructions::replay_spot(&mut m, asset, size, 1).unwrap();
        m.assert_market_invariants().unwrap();
        let (b, q) = (&m.base_hlp_vault, &m.quote_hlp_vault);
        let xb = ylp_underlying_amount(&m.base_side, b.ylp_shares).unwrap();
        let yb = ylp_underlying_amount(&m.quote_side, b.ylp_shares).unwrap();
        let xq = ylp_underlying_amount(&m.base_side, q.ylp_shares).unwrap();
        let yq = ylp_underlying_amount(&m.quote_side, q.ylp_shares).unwrap();
        let db = Debt::shares_to_debt(b.debt_shares, m.debt.quote_borrow_index_nad).unwrap();
        let dq = Debt::shares_to_debt(q.debt_shares, m.debt.base_borrow_index_nad).unwrap();
        let mut cells = vec![
            id,
            x,
            y,
            out,
            initial_out,
            supply,
            eligible_b,
            eligible_q,
            paid_b,
            paid_q,
            m.base_side.reserves.live_reserve,
            m.quote_side.reserves.live_reserve,
            m.base_side.reserves.cash_reserve,
            m.quote_side.reserves.cash_reserve,
            m.base_side.shares.ylp_supply,
            b.ylp_shares,
            q.ylp_shares,
            xb,
            yb,
            xq,
            yq,
            db as u64,
            dq as u64,
            b.debt_principal as u64,
            q.debt_principal as u64,
            m.side(asset).unwrap().fees.swap_fee_vault_balance,
        ];
        for v in [
            before_b,
            before_q,
            hlp_nav_nad(&m, Base).unwrap(),
            hlp_nav_nad(&m, Quote).unwrap(),
        ] {
            cells.push(u64::try_from(v).unwrap());
        }
        // Close the old hLP positions using their real withdrawal math.
        // Preserve an unmodified copy for each possible exit order.
        for order in [[asset, asset.opposite()], [asset.opposite(), asset]] {
            let mut exit = m.clone();
            let mut payouts = [0_u64; 2];
            let mut ok = true;
            for a in order {
                let supply = if a == Base {
                    exit.base_hlp_vault.hlp_supply
                } else {
                    exit.quote_hlp_vault.hlp_supply
                };
                if supply == 0 {
                    continue;
                }
                exit.checkpoint_hlp_vaults(1).unwrap();
                exit.refresh_risk().unwrap();
                exit.checkpoint_hlp_yield_from_ylp(a).unwrap();
                match exit.withdraw_single_sided(a, supply) {
                    Ok(receipt) => {
                        payouts[usize::from(a == Quote)] = receipt.target_amount_out;
                        if receipt.interest_paid > 0 {
                            exit.side_mut(a.opposite())
                                .unwrap()
                                .record_interest_credit(receipt.interest_paid, 0, 0, Default::default())
                                .unwrap();
                        }
                    }
                    Err(e) => {
                        println!("EXIT_REFUSED,{id},{e:?}");
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                exit.assert_market_invariants().unwrap();
                assert_eq!(exit.base_side.shares.ylp_supply, 1_000_000_000_000);
                for side in [&exit.base_side, &exit.quote_side] {
                    assert_eq!(side.reserves.live_reserve, side.reserves.cash_reserve);
                }
                // With only ordinary shares left, measure their redemption
                // directly, excluding fees held in separate yield accounts.
                let (base_cash, quote_cash) = (
                    exit.base_side.reserves.cash_reserve,
                    exit.quote_side.reserves.cash_reserve,
                );
                let lp = exit.remove_liquidity(exit.base_side.shares.ylp_supply).unwrap();
                assert_eq!(lp.base_amount_out, base_cash);
                assert_eq!(lp.quote_amount_out, quote_cash);
                cells.extend([1, payouts[0], payouts[1], lp.base_amount_out, lp.quote_amount_out]);
            } else {
                cells.extend([0; 5]);
            }
        }
        println!(
            "HISTORICAL,{}",
            cells.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
        );
    }
}
