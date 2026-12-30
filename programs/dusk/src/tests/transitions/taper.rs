use super::*;
use crate::state::{YieldAccount, YieldTokenKind};
use ExposurePolicy::{Directed, Fade, Shared};

mod leverage_amm {
    include!("leverage_amm.rs");
}

mod ownership_hedge {
    include!("ownership_hedge.rs");
}

mod hybrid_lag {
    include!("hybrid_lag.rs");
}

mod historical_hlp {
    include!("historical_hlp.rs");
}

struct Receipts {
    principal: [u64; 2],
    fees: [u64; 2],
    converted: u64,
    ordinary_fee: u64,
}

// One holder owns each entire vault for this fixed-cohort experiment.
// Harvest through the actual growth indexes, then sell wrong-token
// earnings on the ordinary book remaining after the two principal exits.
fn recover(path: &Inventory, i: usize, first: usize) -> Receipts {
    let (m, expected) = path.settled(i);
    recover_settled(path, i, first, m, expected)
}

fn recover_settled(path: &Inventory, i: usize, first: usize, mut m: Market, expected: [u64; 2]) -> Receipts {
    let mut held = path.held;
    let slot = SLOT + 1;
    m.last_update_slot = slot;
    let eligible = m.swap_fee_eligibility(slot).unwrap().0;
    for (j, shares) in [eligible.base_hlp_srlp_shares, eligible.quote_hlp_srlp_shares]
        .into_iter()
        .enumerate()
    {
        m.checkpoint_hlp_yield_from_srlp_shares(ASSETS[j], shares, slot)
            .unwrap();
    }
    let (fees, ordinary_fee) = harvest(path, &mut m, &mut held, i, first);
    let principal = redeem_both(path, &mut m, &mut held, expected, first);
    let converted = convert(&mut m, &mut held, i, fees[1 - i]);
    Receipts {
        principal,
        fees,
        converted,
        ordinary_fee,
    }
}

fn harvest(path: &Inventory, m: &mut Market, held: &mut [u64; 2], i: usize, first: usize) -> ([u64; 2], u64) {
    let mut fees = [0; 2];
    let mut ordinary_fee = 0;
    let start = m.side(ASSETS[i]).fees.swap_fee_custody_balance;
    for j in [first, 2, 1 - first] {
        let mut holder = YieldAccount::default();
        let (balance, (index, interest)) = if j == 2 {
            let f = &m.side(ASSETS[i]).fees;
            (RESERVE, (f.swap_fee_growth_index_q64, 0))
        } else {
            holder.token_kind = YieldTokenKind::Hlp.code();
            (path.receipts[j], m.hlp_yield_growth_indexes(ASSETS[j], ASSETS[i]))
        };
        holder.accrue(balance, index, interest).unwrap();
        if holder.accrued_swap_fee_amount == 0 {
            continue;
        }
        // Harvest only the swap-fee balance. Settlement can also produce
        // a small interest entitlement, which is a separate revenue stream.
        let limit = holder.accrued_swap_fee_amount;
        let paid = m.side_mut(ASSETS[i]).settle_yield_claim(&mut holder, limit).unwrap();
        assert_eq!(paid.interest_amount, 0);
        assert_eq!(holder.accrued_swap_fee_amount, 0);
        held[i] -= paid.claim_amount;
        if j == 2 {
            ordinary_fee = paid.claim_amount;
        } else {
            fees[j] = paid.claim_amount;
        }
        check(m, *held);
    }
    assert_eq!(ordinary_fee, ordinary_fees(path, i));
    assert!(start.checked_sub(ordinary_fee + fees[0] + fees[1]).unwrap() <= 5);
    (fees, ordinary_fee)
}

fn redeem_both(path: &Inventory, m: &mut Market, held: &mut [u64; 2], expected: [u64; 2], first: usize) -> [u64; 2] {
    let slot = SLOT + 1;
    let mut principal = [0; 2];
    for j in [first, 1 - first] {
        if path.receipts[j] == 0 {
            continue;
        }
        let a = ASSETS[j];
        let preview = m.quote_hlp_withdrawal(a, path.receipts[j]).unwrap();
        let value = m.withdraw_single_sided(a, path.receipts[j]).unwrap().target_amount_out;
        assert_eq!(value, preview);
        assert!(value.abs_diff(expected[j]) <= 24, "{value} expected {}", expected[j]);
        principal[j] = value;
        held[j] -= value;
        m.finalize_amm_transition_and_observe_risk(slot).unwrap();
        check(m, *held);
    }
    // The remaining ordinary position still owns its complete book.
    let ordinary = m.ordinary_inventory_point_nad().unwrap();
    let sr = m.clone().remove_liquidity(RESERVE / 10).unwrap();
    assert!(u128::from(sr.base_amount_out).abs_diff(ordinary.base_reserve / ATOM / 10) <= 4);
    assert!(u128::from(sr.quote_amount_out).abs_diff(ordinary.quote_reserve / ATOM / 10) <= 4);
    principal
}

fn convert(m: &mut Market, held: &mut [u64; 2], i: usize, sell: u64) -> u64 {
    let slot = SLOT + 1;
    if sell == 0 {
        0
    } else {
        let mut req = request(ASSETS[i], sell);
        req.current_slot = slot;
        let mut swap = req.prepare_ordinary_reference(m).unwrap();
        assert_eq!(swap.quote.fee.base_fee_debit, (sell * 30).div_ceil(BPS).min(sell / 2));
        swap.finalize_state(m, slot, 0, Default::default()).unwrap();
        held[i] += sell;
        held[1 - i] -= swap.quote.amount_out;
        check(m, *held);
        swap.quote.amount_out
    }
}

fn case(config: AmmConfig, name: &str, pair: [u64; 2], i: usize, route: ExposurePolicy) {
    let [b, q] = pair;
    let (mode, stop) = match route {
        Shared => ("shared", 0),
        Directed => ("direct", 0),
        ExposurePolicy::Marked { stop_bps } => ("marked", stop_bps),
        ExposurePolicy::Waiting => ("waiting", 0),
        Fade { stop_bps, runoff } => (if runoff { "runoff" } else { "fade" }, stop_bps),
    };
    let key = format!("{name},{b},{q},{i},{mode},{stop}");
    let mut path = Inventory::new(config, pair.map(|x| x * UNIT), None);
    let initial = path.curve();
    // Seeding can leave a couple of atoms of entry rounding in custody.
    let opening_fees = path.market.side(ASSETS[i]).fees.swap_fee_custody_balance;
    let mut net = 0;
    let mut premium = 0;
    let mut routed = [0; 2];
    for n in 1..=80u64 {
        let before = path.held;
        let order = path.with_exposure_policy(i, LOT, NORMAL, CHUNK, route);
        let Ok(f) = order else {
            let reason = order.err().unwrap();
            assert_eq!(before, path.held);
            assert!(matches!(reason, "last_exit" | "joint" | "partial"));
            assert!(matches!(route, Shared | Directed) && n == 80);
            let prior = path.joint_close(i).unwrap().0;
            println!("LIMITED,{key},{n},{reason},{},{}", prior[0], prior[1]);
            return;
        };
        assert_eq!(f.gross, LOT);
        assert_eq!(f.matched, 0);
        net += f.net;
        premium += f.premium;
        for j in 0..2 {
            routed[j] += f.directed[j];
            if pair[j] == 0 {
                assert_eq!(routed[j], 0);
            }
        }
        let gross = n * LOT;
        let sfee = ordinary_fees(&path, i);
        let floor = share(gross, 30, BPS);
        assert!(sfee + 1 >= floor);
        if route != Shared {
            assert_eq!(routed[0] + routed[1], premium);
            assert!(sfee.abs_diff(floor) <= 5 * n);
        }
        assert_eq!(
            path.market.side(ASSETS[i]).fees.swap_fee_custody_balance - opening_fees,
            gross - net
        );
        assert!(path.curve().scale + 64 * u128::from(n) * ATOM >= initial.scale);
        if ![1, 4, 10, 20, 40, 80].contains(&n) {
            continue;
        }
        let r = recover(&path, i, 0);
        let reverse = recover(&path, i, 1);
        assert_eq!(r.fees, reverse.fees);
        let mut order_diff = 0;
        for j in 0..2 {
            order_diff = order_diff.max(r.principal[j].abs_diff(reverse.principal[j]));
            assert!(order_diff <= 16);
            assert!(r.fees[j] + 2 >= routed[j]);
        }
        let conversion_diff = r.converted.abs_diff(reverse.converted);
        assert!(conversion_diff <= 2);
        let mut probe = path.clone();
        let small = probe
            .with_exposure_policy(i, 1_000 * UNIT, NORMAL, CHUNK, route)
            .unwrap();
        let p = path.curve().mark();
        let next = probe.curve().mark();
        let (_, ordinary_next) = reference(path.curve(), i, small.net, 0);
        if !route.runoff() {
            assert!(next.abs_diff(p) <= ordinary_next.abs_diff(p) + PRICE_SCALE / 1_000_000_000);
        }
        let (_, ordinary) = reference(initial, i, net, 0);
        let (_, full) = reference(initial, i, net, 500_000 * UNIT);
        let equity = path.joint_close(i).unwrap().0;
        let [aw, bw] = [0, 1].map(|j| route.fraction(path.receipts[j], equity[j]));
        let [bp, qp] = r.principal;
        let [bf, qf] = r.fees;
        let [br, qr] = routed;
        println!(
            "ROUTE,{key},{n},{net},{premium},{br},{qr},{bp},{qp},{bf},{qf},{},{},{p},{ordinary},{full},\
             {next},{ordinary_next},{aw},{bw},{order_diff},{conversion_diff}",
            r.converted, r.ordinary_fee
        );
    }
}

#[test]
fn depth_and_after_fee_recovery() {
    for (name, config) in [("bands", concentrated_config()), ("cp", AmmConfig::default())] {
        for pair in SPLITS {
            for i in 0..2 {
                for route in [
                    Shared,
                    Directed,
                    Fade {
                        stop_bps: 500,
                        runoff: false,
                    },
                    Fade {
                        stop_bps: 1000,
                        runoff: false,
                    },
                    Fade {
                        stop_bps: 2000,
                        runoff: false,
                    },
                    Fade {
                        stop_bps: 1000,
                        runoff: true,
                    },
                ] {
                    case(config, name, pair, i, route);
                }
            }
        }
    }
}

const EXAMPLE: ExposurePolicy = Fade {
    stop_bps: 1000,
    runoff: false,
};

#[test]
fn entitlement_and_reversal() {
    assert_eq!(EXAMPLE.fraction(10_000, 9900), BPS);
    assert_eq!(EXAMPLE.fraction(10_000, 9450), BPS / 2);
    assert_eq!(EXAMPLE.fraction(10_000, 9000), 0);
    assert_eq!(EXAMPLE.fraction(10_000, 8500), 0);
    for pair in SPLITS {
        for i in 0..2 {
            let mut path = Inventory::new(concentrated_config(), pair.map(|x| x * UNIT), None);
            let mut refined = path.clone();
            let mut ordinary_control = path.clone();
            let routed = path.with_exposure_policy(i, CHUNK, NORMAL, CHUNK, Directed).unwrap();
            let ordinary = ordinary_control.incremental(i, CHUNK, NORMAL, CHUNK).unwrap();
            assert_eq!(routed.out, ordinary.out);
            assert_eq!(path.ordinary, ordinary_control.ordinary);
            assert_eq!(path.position, ordinary_control.position);
            assert_eq!(path.held, ordinary_control.held);
            // A directed fee bypasses srLP growth entirely. The vault's
            // newly allocated premium waits until its next checkpoint.
            for (j, v) in [&path.market.base_hlp_vault, &path.market.quote_hlp_vault]
                .iter()
                .enumerate()
            {
                let waiting = if i == 0 {
                    v.unallocated_base_swap_fee_amount
                } else {
                    v.unallocated_quote_swap_fee_amount
                };
                assert!(waiting >= routed.directed[j]);
                assert_eq!(routed.directed[j] == 0, pair[j] == 0);
            }
            let continued = path
                .with_exposure_policy(i, 20 * LOT - CHUNK, NORMAL, CHUNK, EXAMPLE)
                .unwrap();
            let small = refined
                .with_exposure_policy(i, 20 * LOT, NORMAL, UNIT * 1_000, EXAMPLE)
                .unwrap();
            let original = recover(&path, i, 0);
            let finer = recover(&refined, i, 0);
            let depth = |x: &Inventory| {
                let mut probe = x.clone();
                let trade = probe
                    .with_exposure_policy(i, UNIT * 1_000, NORMAL, CHUNK, EXAMPLE)
                    .unwrap();
                let price = x.curve().mark();
                let (_, control) = reference(x.curve(), i, trade.net, 0);
                (control.abs_diff(price), probe.curve().mark().abs_diff(price))
            };
            let (u, v) = depth(&path);
            let (a, b) = depth(&refined);
            let other = 1 - i;
            let need = path.opposing_budget(other);
            let start = path.ordinary;
            let prev = path.skew(i);
            let matched = path
                .with_exposure_policy(other, need / 2, NORMAL, CHUNK, EXAMPLE)
                .unwrap();
            assert_eq!(matched.matched, matched.net);
            assert_eq!(matched.premium, 0);
            assert_eq!(matched.directed, [0; 2]);
            assert_eq!(path.ordinary, start);
            assert!(path.skew(i) > 0 && path.skew(i) < prev);
            let crossing = path.with_exposure_policy(other, need, NORMAL, CHUNK, EXAMPLE).unwrap();
            assert!(path.skew(other) > 0 && crossing.premium > 0);
            assert_eq!(crossing.directed.iter().sum::<u64>(), crossing.premium);
            assert!(crossing.matched > 0 && crossing.matched < crossing.net);
            for (j, size) in pair.into_iter().enumerate() {
                if size == 0 {
                    assert_eq!(crossing.directed[j], 0);
                }
            }
            let payouts = |r: Receipts| {
                let mut y = r.principal;
                y[i] += r.fees[i];
                y[other] += r.converted;
                y
            };
            let [p0, p1] = payouts(original);
            let [f0, f1] = payouts(finer);
            println!(
                "REFINE,{},{},{i},{u},{v},{a},{b},{p0},{p1},{f0},{f1},{},{},{},{},{},{}",
                pair[0],
                pair[1],
                routed.out + continued.out,
                small.out,
                routed.premium + continued.premium,
                small.premium,
                matched.net,
                crossing.premium
            );
        }
    }
}
