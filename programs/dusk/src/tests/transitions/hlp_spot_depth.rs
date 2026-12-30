mod execution { include!("spot_execution.rs"); }

mod hlp_depth {
    include!("../support/hlp_depth.rs");
}

mod inventory {
    include!("hlp_inventory.rs");
}

mod trader_hedge {
    include!("trader_hedge.rs");
}

use super::*;
use crate::instructions::require_reserve_custody;
use hlp_depth::DepthCohort;
use MarketAsset::{Base, Quote};

const SLOT: u64 = 12;
const UNIT: u64 = 1_000_000;
const RESERVE: u64 = 1_000_000 * UNIT;

fn seeded(config: AmmConfig, b: u64, q: u64) -> Market {
    let mut m = market_with_liquidity(config);
    m.config.swap_fee_bps = 30;
    for side in [&mut m.base_side, &mut m.quote_side] {
        side.asset_decimals = 6;
        side.reserves.live_reserve = RESERVE as u128;
        side.reserves.cash_reserve = RESERVE;
        side.shares.srlp_supply = RESERVE;
    }
    m.ensure_amm_initialized(SLOT - 1).unwrap();
    m.last_update_slot = SLOT - 1;
    m.debt.base_last_accrual_slot = SLOT;
    m.debt.quote_last_accrual_slot = SLOT;
    for (target, amount) in [(Base, b), (Quote, q)] {
        if amount > 0 {
            m.deposit_single_sided(target, amount, 1).unwrap();
        }
    }
    m.assert_market_invariants().unwrap();
    m
}

fn check(m: &Market, held: [u64; 2]) {
    m.assert_market_invariants().unwrap();
    for (asset, balance) in [(Base, held[0]), (Quote, held[1])] {
        require_reserve_custody(balance, m.side(asset)).unwrap();
        assert!(require_reserve_custody(balance - 1, m.side(asset)).is_err());
    }
    assert_eq!(m.base_hlp_vault.residual_exposure, 0);
    assert_eq!(m.quote_hlp_vault.residual_exposure, 0);
    let p = m.ordinary_curve_point_nad().unwrap();
    let inv = m.ordinary_inventory_point_nad().unwrap();
    assert!(p.base_reserve <= inv.base_reserve && p.quote_reserve <= inv.quote_reserve);
}

fn request(asset_in: MarketAsset, reserve_credit: u64) -> SwapRequest {
    SwapRequest {
        asset_in,
        reserve_credit,
        protocol_fee_bps: 0,
        current_slot: SLOT,
        current_unix_timestamp: 0,
    }
}

fn spot(m: &Market) -> u128 {
    m.current_concentrated_spot_price_e18().unwrap().unwrap()
}

// Refit through the complete redeemable ordinary inventory. Both curve
// families have a fixed shape, so a decrease in its fitted scale represents
// a loss to ordinary shares even if the quoted price improved.
fn book_scale(m: &Market) -> u128 {
    let inventory = m.ordinary_inventory_point_nad().unwrap();
    let cache = m
        .fit_curve(inventory, m.current_curve_center_price_e18().unwrap())
        .unwrap();
    cache.tail_liquidity + cache.concentrated_liquidity
}

fn check_exits(m: &Market, held: [u64; 2], deposits: [u64; 2], losses: [i128; 2], trades: u128) -> [[u64; 2]; 2] {
    let actual = spot(m);
    let mut payouts = [[0_u64; 2]; 2];
    let burn = RESERVE / 10;
    // An ordinary redemption must include the surplus kept outside pricing.
    let first = (*m).clone().remove_liquidity(burn).unwrap();
    let inv = m.ordinary_inventory_point_nad().unwrap();
    for (value, reserve) in [
        (first.base_amount_out, inv.base_reserve),
        (first.quote_amount_out, inv.quote_reserve),
    ] {
        let expected = m.denormalize_amount_floor(reserve / 10, 6).unwrap();
        assert!(value.abs_diff(expected) <= 2);
    }
    for (index, order) in [[Base, Quote], [Quote, Base]].iter().enumerate() {
        let mut exit = (*m).clone();
        let mut balances = held;
        for &a in order {
            let s = if a == Base {
                exit.base_hlp_vault.hlp_supply
            } else {
                exit.quote_hlp_vault.hlp_supply
            };
            if s == 0 {
                continue;
            }
            let value = exit.withdraw_single_sided(a, s).unwrap().target_amount_out;
            let j = usize::from(a == Quote);
            payouts[index][j] = value;
            balances[j] -= value;
            exit.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
            check(&exit, balances);
            assert!(spot(&exit).abs_diff(actual) < PRICE_SCALE / 1_000_000_000);
            assert!(i128::from(value).abs_diff(i128::from(deposits[j]) - losses[j]) <= 8 * trades);
        }
        let last = exit.remove_liquidity(burn).unwrap();
        assert!(first.base_amount_out.abs_diff(last.base_amount_out) <= 4);
        assert!(first.quote_amount_out.abs_diff(last.quote_amount_out) <= 4);
        balances[0] -= last.base_amount_out;
        balances[1] -= last.quote_amount_out;
        exit.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        check(&exit, balances);
    }
    for j in 0..2 {
        assert!(payouts[0][j].abs_diff(payouts[1][j]) <= 4);
    }
    payouts
}

#[test]
fn consecutive_trades_keep_ordinary_inventory_backed() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for deposits in [[250_000, 250_000], [499_500, 500], [500_000, 0]] {
            for asset in [Base, Quote] {
                let deposits = deposits.map(|amount| amount * UNIT);
                let mut market = seeded(config, deposits[0], deposits[1]);
                let mut vanilla = seeded(config, 0, 0);
                let mut held = deposits.map(|amount| amount + RESERVE);
                let mut total = [0; 2];
                let mut cohort = DepthCohort::new(&market).unwrap();
                let start = spot(&market);
                for _ in 0..4 {
                    let req = request(asset, 25_000 * UNIT);
                    let before = book_scale(&market);
                    let prev = spot(&market);
                    let route = cohort.execute(&mut market, req).unwrap();
                    assert!(route.prepared.quote.start_price_e18.abs_diff(prev) < PRICE_SCALE / 1_000_000_000);
                    let i = usize::from(asset == Quote);
                    held[i] += req.reserve_credit;
                    held[1 - i] -= route.prepared.quote.amount_out;
                    for (loss, debit) in total.iter_mut().zip(route.losses) {
                        *loss += debit;
                        assert!(*loss >= 0);
                    }

                    req.prepare_ordinary_reference(&mut vanilla)
                        .unwrap()
                        .finalize_state(&mut vanilla, SLOT, 0, Default::default())
                        .unwrap();
                    check(&market, held);
                    assert!(book_scale(&market) + 8 * u128::from(UNIT) >= before);
                    assert!(spot(&market).abs_diff(start) < spot(&vanilla).abs_diff(start));
                }
                check_exits(&market, held, deposits, total, 4);
            }
        }
    }
}

#[test]
fn no_hlp_uses_current_execution() {
    for config in [AmmConfig::default(), concentrated_config()] {
        let mut market = seeded(config, 0, 0);
        let req = request(Base, 100_000 * UNIT);
        let vanilla = req.prepare_ordinary_reference(&mut market.clone()).unwrap();
        let cohort = DepthCohort::new(&market).unwrap();
        let actual = req.prepare_with_hlp_depth(&mut market, &cohort).unwrap();
        assert_eq!(actual.losses, [0, 0]);
        assert_eq!(actual.prepared, vanilla);
    }
}

#[test]
fn reversals_cannot_claim_another_cohorts_loss() {
    let mut m = seeded(AmmConfig::default(), 250_000 * UNIT, 250_000 * UNIT);
    let mut cohort = DepthCohort::new(&m).unwrap();
    let sale = cohort.execute(&mut m, request(Base, 100_000 * UNIT)).unwrap();
    assert!(DepthCohort::new(&m).is_err());
    let reverse = request(Quote, sale.prepared.quote.amount_out);
    let mut changed = m.clone();
    changed.quote_hlp_vault.hlp_supply -= 1;
    assert!(reverse.prepare_with_hlp_depth(&mut changed, &cohort).is_err());
    let mut funded = m.clone();
    funded.debt.quote_borrow_index_nad += u128::from(NAD) / 100;
    assert!(funded.hlp_funding_accrued().unwrap());
    assert!(reverse.prepare_with_hlp_depth(&mut funded, &cohort).is_err());
    let recovered = cohort.execute(&mut m, reverse).unwrap();
    for (debit, credit) in sale.losses.into_iter().zip(recovered.losses) {
        assert!(debit > 0 && credit < 0 && debit + credit >= 0);
    }
}

#[test]
fn repeated_trades_reprice_from_installed_inventory() {
    for (shape, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
        for (base, quote) in [(250_000, 250_000), (499_500, 500), (500_000, 0)] {
            for first in [Base, Quote] {
                let mut m = seeded(config, base * UNIT, quote * UNIT);
                let mut held = [RESERVE + base * UNIT, RESERVE + quote * UNIT];
                let mut losses = [0i128; 2];
                let mut cohort = DepthCohort::new(&m).unwrap();
                let initial = spot(&m);
                for round in 1..=8 {
                    let mut amount = 100_000 * UNIT;
                    for asset in [first, first.opposite()] {
                        let start = spot(&m);
                        let before = book_scale(&m);
                        let route = cohort.execute(&mut m, request(asset, amount)).unwrap();
                        assert!(route.prepared.quote.start_price_e18.abs_diff(start) < PRICE_SCALE / 1_000_000_000);
                        let idx = usize::from(asset == Quote);
                        held[idx] += amount;
                        amount = route.prepared.quote.amount_out;
                        held[1 - idx] -= amount;

                        for (loss, debit) in losses.iter_mut().zip(route.losses) {
                            *loss += debit;
                            assert!(*loss >= 0);
                        }
                        check(&m, held);
                        assert!(book_scale(&m) + 8 * u128::from(UNIT) >= before);
                        assert!(spot(&m).abs_diff(start) < route.ordinary_end_price.abs_diff(start));
                        assert_eq!(spot(&m), m.amm.last_trade_price_e18);
                    }
                    let priced = m.ordinary_curve_point_nad().unwrap();
                    let inv = m.ordinary_inventory_point_nad().unwrap();
                    println!(
                        "FLOW,{shape},{base},{quote},{first:?},{round},{amount},{},{},{},{},{},{},{}",
                        spot(&m),
                        priced.base_reserve,
                        priced.quote_reserve,
                        inv.base_reserve,
                        inv.quote_reserve,
                        losses[0],
                        losses[1]
                    );
                    assert!(amount <= 100_000 * UNIT);
                }
                // Regression check on these fixtures, not a trading limit.
                assert!(spot(&m).abs_diff(initial) < initial / 200);
                check_exits(&m, held, [base * UNIT, quote * UNIT], losses, 16);
            }
        }
    }
}

#[test]
fn actual_depth_persists_across_hedges_and_exits() {
    for (shape, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
        for (base, quote) in [(250_000, 250_000), (495_000, 5_000), (499_500, 500), (500_000, 0)] {
            for asset in [Base, Quote] {
                for size in [10_000, 100_000, 167_000] {
                    let mut m = seeded(config, base * UNIT, quote * UNIT);
                    let mut held = [RESERVE + base * UNIT, RESERVE + quote * UNIT];
                    let start = spot(&m);
                    let before = book_scale(&m);
                    let mut cohort = DepthCohort::new(&m).unwrap();
                    let route = cohort.execute(&mut m, request(asset, size * UNIT)).unwrap();
                    assert!(book_scale(&m) + 8 * u128::from(UNIT) >= before);
                    let out = route.prepared.quote.amount_out;
                    let target = route.prepared.quote.end_price_e18;
                    let ordinary = route.ordinary_end_price;
                    let i = usize::from(asset == Quote);
                    held[i] += size * UNIT;
                    held[1 - i] -= out;

                    check(&m, held);
                    let actual = spot(&m);
                    let point = m.ordinary_curve_point_nad().unwrap();
                    let inventory = m.ordinary_inventory_point_nad().unwrap();
                    println!(
                        "DEPTH,{shape},{base},{quote},{asset:?},{size},{ordinary},{target},{actual},{out},{},{},{},{},{},{}",
                        route.ordinary_out,
                        route.losses[0],
                        route.losses[1],
                        inventory.base_reserve - point.base_reserve,
                        inventory.quote_reserve - point.quote_reserve,
                        route.crossings
                    );
                    assert!(actual.abs_diff(start) < ordinary.abs_diff(start));
                    // The normal fee-funded refill executes between the
                    // pricing endpoint and final risk observation.
                    assert!(route.prepared.quote.reserve_end_price_e18.abs_diff(target) < PRICE_SCALE / 1_000_000_000);
                    assert_eq!(actual, m.amm.last_trade_price_e18);
                    assert!(actual.abs_diff(target) < ordinary.abs_diff(target));
                    assert!(out > route.ordinary_out);
                    let probe = request(asset, 1_000 * UNIT);
                    let live = probe.prepare_ordinary_reference(&mut m.clone()).unwrap();
                    assert!(live.quote.start_price_e18.abs_diff(actual) < PRICE_SCALE / 1_000_000_000);
                    let next = probe.prepare_with_hlp_depth(&mut m.clone(), &cohort).unwrap().prepared;
                    assert!(next.quote.start_price_e18.abs_diff(actual) < PRICE_SCALE / 1_000_000_000);
                    assert!(next.quote.amount_out > live.quote.amount_out);
                    check_exits(&m, held, [base * UNIT, quote * UNIT], route.losses, 1);
                }
            }
        }
    }
}
