use super::*;
include!("../support/hlp_inventory.rs");

mod incremental {
    include!("incremental.rs");
}

const SPLITS: [[u64; 2]; 6] = [
    [250_000, 250_000],
    [495_000, 5_000],
    [499_500, 500],
    [500, 499_500],
    [500_000, 0],
    [0, 500_000],
];
const LIMITS: [Option<u64>; 5] = [Some(0), Some(500), Some(1_000), Some(2_000), None];

fn native_burn(m: &mut Market, held: &mut [u64; 2], j: usize, amount: u64) -> u64 {
    let before = spot(m);
    let quote = m.quote_hlp_withdrawal(ASSETS[j], amount).unwrap();
    let value = m.withdraw_single_sided(ASSETS[j], amount).unwrap().target_amount_out;
    assert_eq!(value, quote);
    held[j] -= value;
    m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
    check(m, *held);
    assert!(spot(m).abs_diff(before) < PRICE_SCALE / 1_000_000_000);
    value
}

// Sell both open positions at the common clearing price, then exercise the
// production withdrawal code. Compare whole burns with two equal burns.
fn joint_payouts(path: &Inventory, i: usize) -> ([u64; 2], u128) {
    let (settled, plan) = path.settled(i);
    let mut payments = [[0; 2]; 2];
    for first in 0..2 {
        let mut m = settled.clone();
        let mut held = path.held;
        for j in [first, 1 - first] {
            let amount = path.receipts[j];
            if amount == 0 {
                continue;
            }
            let part = if first == 0 { amount } else { amount / 2 };
            let mut paid = native_burn(&mut m, &mut held, j, part);
            if part < amount {
                paid += native_burn(&mut m, &mut held, j, amount - part);
            }
            assert!(paid.abs_diff(plan[j]) <= 8);
            payments[first][j] = paid;
        }
        let expected = settled.ordinary_inventory_point_nad().unwrap();
        let claim = m.remove_liquidity(RESERVE / 10).unwrap();
        for (out, reserve) in [
            (claim.base_amount_out, expected.base_reserve),
            (claim.quote_amount_out, expected.quote_reserve),
        ] {
            assert!(u128::from(out).abs_diff(reserve / ATOM / 10) <= 4);
        }
        held[0] -= claim.base_amount_out;
        held[1] -= claim.quote_amount_out;
        m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        check(&m, held);
    }
    for j in 0..2 {
        assert!(payments[0][j].abs_diff(payments[1][j]) <= 4);
    }
    (payments[0], spot(&settled))
}

fn inspect(path: &Inventory, i: usize, key: &str) {
    let (joint, closing) = joint_payouts(path, i);
    let start = path.curve().mark();
    for j in 0..2 {
        let principal = path.receipts[j];
        if principal == 0 {
            continue;
        }
        let other = 1 - j;
        let mark = atoms(path.nav(j));
        let mut solo = path.clone();
        let first = solo.redeem(j, principal);
        let first_price = solo.curve().mark();
        let mut last = path.clone();
        if path.receipts[other] > 0 {
            last.redeem(other, path.receipts[other]);
        }
        let second = last.redeem(j, principal);
        let mut half = path.clone();
        let half_paid = half.redeem(j, principal / 2);
        let half_price = half.curve().mark();
        let half_mark = half.nav(j);
        let rest_paid = half.redeem(j, principal / 2);
        assert!(first.abs_diff(half_paid + rest_paid) <= 12);
        let mut matched = path.clone();
        let (required, paid) = match matched.matched_exit(j, principal / 2, 0) {
            Ok(v) => (0, v),
            Err(required) => {
                assert_eq!(matched.matched_exit(j, principal / 2, required - 1), Err(required));
                assert_eq!(matched.position, path.position);
                assert_eq!(matched.held, path.held);
                (required, matched.matched_exit(j, principal / 2, required).unwrap())
            }
        };
        assert_eq!(matched.curve().mark(), start);
        assert_eq!(matched.ordinary, path.ordinary);
        assert_eq!(matched.nav(other), path.nav(other));
        assert!(paid.abs_diff(mark / 2) <= 4);
        assert!((i128::from(paid) + matched.nav(j)).abs_diff(i128::from(mark)) <= 2);
        assert!(first <= mark + 2 && second <= first + 4);
        assert!(joint[j] <= first + 8 && joint[j] + 8 >= second);
        let residual = path.position[j][other];
        let debt = [
            path.market.base_hlp_vault.debt_principal,
            path.market.quote_hlp_vault.debt_principal,
        ][j];
        println!(
            "EXIT,{key},{:?},{start},{residual},{debt},{mark},{first},{second},{first_price},{half_paid},{rest_paid},{half_mark},{half_price},{},{closing},{required},{paid}",
            ASSETS[j], joint[j]
        );
    }
}

#[test]
fn one_way_withdrawals() {
    for (name, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
        for [b, q] in SPLITS {
            for i in 0..2 {
                for cap in LIMITS {
                    let mut path = Inventory::new(config, [b * UNIT, q * UNIT], cap);
                    let mut received = 0;
                    let label = cap.map_or_else(|| "full".to_owned(), |v| v.to_string());
                    for n in 1..=20 {
                        received += path.trade(i, LOT);
                        for j in 0..2 {
                            if let Some(c) = cap {
                                let max = share(path.receipts[j], c, 10_000);
                                assert!(path.position[j][1 - j].unsigned_abs() <= u128::from(max + 64));
                            }
                        }
                        if [1, 4, 10, 20].contains(&n) {
                            let key = format!("{name},{b},{q},{:?},{label},{n},{received}", ASSETS[i]);
                            inspect(&path, i, &key);
                        }
                    }
                }
            }
        }
    }
}

// Report the first failed joint close even while the failing vault still
// has positive mark NAV. Do not allow an unfunded payout or roll the loss
// into the other vault. Debt compared to cash is a separate diagnostic.
#[test]
fn extended_one_way() {
    let mut gaps = 0;
    for (name, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
        for [b, q] in SPLITS {
            for i in 0..2 {
                for cap in LIMITS {
                    let mut path = Inventory::new(config, [b * UNIT, q * UNIT], cap);
                    let label = cap.map_or_else(|| "full".to_owned(), |v| v.to_string());
                    let mut cash_cross = 0;
                    for n in 1..=80 {
                        path.trade(i, LOT);
                        let vault = [&path.market.base_hlp_vault, &path.market.quote_hlp_vault][1 - i];
                        if cash_cross == 0 && vault.debt_principal > path.market.side(ASSETS[i]).reserves.cash_reserve {
                            cash_cross = n;
                        }
                        let failed = path.joint_close(i).is_none();
                        if failed || n == 80 {
                            let price = path.curve().mark();
                            let qty = atoms(path.position[i][i]);
                            let fixed = atoms(path.position[1 - i][i]);
                            let total = qty + fixed;
                            let available = if qty == 0 {
                                0
                            } else {
                                share(path.curve().sell(i, total), qty, total)
                            };
                            let short = atoms(-path.position[i][1 - i]).saturating_sub(available);
                            assert_eq!(short > 0, failed);
                            if failed {
                                assert!(n > 20);
                                if path.nav(i) > 0 {
                                    gaps += 1;
                                }
                            }
                            println!(
                                "LIMIT,{name},{b},{q},{:?},{label},{n},{price},{cash_cross},{short},{}",
                                ASSETS[i],
                                path.nav(i)
                            );
                            break;
                        }
                    }
                }
            }
        }
    }
    assert!(gaps > 0);
}

#[test]
fn split_orders_and_reversals() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for deposits in SPLITS {
            for i in 0..2 {
                for cap in LIMITS {
                    let mut one = Inventory::new(config, deposits.map(|x| x * UNIT), cap);
                    let mut sliced = one.clone();
                    let out = one.trade(i, 20 * LOT);
                    let total: u64 = (0..20).map(|_| sliced.trade(i, LOT)).sum();
                    assert!(out.abs_diff(total) <= 150);
                    assert!(sliced.curve().mark().abs_diff(one.curve().mark()) < PRICE_SCALE / 1_000_000_000);
                    let back = sliced.trade(1 - i, total);
                    assert!(back < 20 * LOT);
                    assert!(sliced.curve().mark().abs_diff(PRICE_SCALE) < PRICE_SCALE / 100);
                    for j in 0..2 {
                        let prior = one.position[j][1 - j].unsigned_abs();
                        assert!(sliced.position[j][1 - j].unsigned_abs() <= prior + 128);
                    }
                }
            }
        }
    }
}
