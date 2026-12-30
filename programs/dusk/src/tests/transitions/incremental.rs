use super::*;
include!("../support/incremental.rs");
include!("../support/taper.rs");

mod taper {
    include!("taper.rs");
}

const NORMAL: Policy = Policy {
    horizon: 100_000 * UNIT,
    peak: 100,
    budget: Some(7500),
};

fn ordinary_fees(path: &Inventory, i: usize) -> u64 {
    let index = path.market.side(ASSETS[i]).fees.swap_fee_growth_index_q64;
    accrue_fee_liability_with_remainder(RESERVE, index, 0, 0).unwrap().0
}

fn pending(path: &Inventory, i: usize) -> [u64; 2] {
    [&path.market.base_hlp_vault, &path.market.quote_hlp_vault].map(|v| {
        let (index, _) = v.yield_growth_indexes(ASSETS[i]);
        let first = accrue_fee_liability_with_remainder(v.hlp_supply, index, 0, 0)
            .unwrap()
            .0;
        first
            + if i == 0 {
                v.unallocated_base_swap_fee_amount
            } else {
                v.unallocated_quote_swap_fee_amount
            }
    })
}

// A fixed-fee control receiving exactly the same NET input. Liquidity
// ranges from ordinary only to the full opening pool with no rehedges.
fn reference(curve: Curve, i: usize, net: u64, extra: u64) -> (u64, u128) {
    let x = share(net, RESERVE, RESERVE + extra);
    let quote = curve
        .geometry
        .quote_exact_in_prevalidated(curve.point, u128::from(x) * ATOM, direction(i))
        .unwrap();
    let y = share(
        u64::try_from(quote.amount_out / ATOM).unwrap(),
        RESERVE + extra,
        RESERVE,
    );
    let mark = curve.geometry.spot_price_e18_prevalidated(quote.end).unwrap();
    (y, mark)
}

fn execute_path(config: AmmConfig, name: &str, deposits: [u64; 2], i: usize, policy: Policy, max_trades: u64) {
    let [b, q] = deposits;
    let mut path = Inventory::new(config, deposits.map(|x| x * UNIT), None);
    let start = path.curve();
    let mut net = 0;
    let mut premium = 0;
    let mut received = 0;
    let mut sold = 0;
    let peak = policy.peak;
    let horizon = policy.horizon / UNIT;
    let cap = policy.budget.map_or_else(|| "none".to_owned(), |v| v.to_string());
    for n in 1..=max_trades {
        let before = path.held;
        let order = path.incremental(i, LOT, policy, CHUNK);
        let Ok(f) = order else {
            assert_eq!(path.held, before);
            let reason = order.err().unwrap();
            assert!(n > 20 && matches!(reason, "joint" | "last_exit"));
            let (covered, _) = path.joint_close(i).unwrap();
            let mut exit = path.clone();
            if exit.receipts[1 - i] > 0 {
                exit.redeem(1 - i, exit.receipts[1 - i]);
            }
            let last = exit.redeem(i, exit.receipts[i]);
            assert!(last <= covered[i] + 4);
            println!(
                "STOP,{name},{b},{q},{i},{horizon},{peak},{cap},{n},{reason},{},{},{last}",
                covered[i],
                path.nav(i)
            );
            break;
        };
        assert_eq!(f.matched, 0);
        assert_eq!(path.held[i], before[i] + LOT);
        assert_eq!(path.held[1 - i], before[1 - i] - f.out);
        net += f.net;
        premium += f.premium;
        sold += f.returned;
        received += f.out;
        let gross = n * LOT;
        let sfee = ordinary_fees(&path, i);
        let [bf, qf] = pending(&path, i);
        assert!(sfee + 1 >= share(gross, 30, BPS));
        assert!(
            (gross - net).abs_diff(sfee + bf + qf) <= 5,
            "charged {} allocated {} {} {}",
            gross - net,
            sfee,
            bf,
            qf
        );
        assert!(path.curve().scale + 64 * u128::from(n) * ATOM >= start.scale);
        if ![1, 4, 10, 20, 40, 80].contains(&n) {
            continue;
        }
        let (plain, control) = reference(start, i, net, 0);
        let (_, passive) = reference(start, i, net, (b + q) * UNIT);
        let (plain_gross, _) = reference(start, i, gross - share(gross, 30, BPS), 0);
        let p = path.curve().mark();
        let mut probe = path.clone();
        let r = probe.incremental(i, 1000 * UNIT, policy, CHUNK).unwrap();
        let (_, ordinary_next) = reference(path.curve(), i, r.net, 0);
        let (_, full_next) = reference(path.curve(), i, r.net, 500_000 * UNIT);
        let next = probe.curve().mark();
        let (joint, _) = path.joint_close(i).unwrap();
        if policy.budget.is_some() {
            assert!(next.abs_diff(p) <= ordinary_next.abs_diff(p) + PRICE_SCALE / 1_000_000_000);
        }
        let key = format!("{name},{b},{q},{i},{horizon},{peak},{cap},{n}");
        let signed = path.skew(i);
        println!("DYNAMIC,{key},{net},{premium},{received},{plain_gross},{plain},{control},{passive},{p},{ordinary_next},{full_next},{next},{signed},{sold},{sfee},{bf},{qf},{},{},{},{},{}",
          joint[0],joint[1],path.nav(0),path.nav(1),f.premium);
    }
}

#[test]
fn sustained_flow() {
    for (name, config) in [("bands", concentrated_config()), ("cp", AmmConfig::default())] {
        for deposits in SPLITS {
            for i in 0..2 {
                for (h, peak) in [
                    (50_000, 100),
                    (100_000, 0),
                    (100_000, 100),
                    (100_000, 300),
                    (200_000, 100),
                ] {
                    let policy = Policy {
                        horizon: h * UNIT,
                        peak,
                        budget: None,
                    };
                    execute_path(
                        config,
                        name,
                        deposits,
                        i,
                        policy,
                        if policy.horizon == NORMAL.horizon && peak == NORMAL.peak {
                            80
                        } else {
                            20
                        },
                    );
                }
                for (budget, peak) in [(7500, 0), (7500, 100), (7500, 300), (9000, 100), (10000, 100)] {
                    let policy = Policy {
                        budget: Some(budget),
                        peak,
                        ..NORMAL
                    };
                    execute_path(
                        config,
                        name,
                        deposits,
                        i,
                        policy,
                        if peak == NORMAL.peak { 80 } else { 20 },
                    );
                }
            }
        }
    }
}

// Compare early partial withdrawal, remaining holder and the other vault,
// with a separate common clearing of both vaults through native exits.
#[test]
fn withdrawals_during_unwind() {
    for (name, config) in [("bands", concentrated_config()), ("cp", AmmConfig::default())] {
        for [b, q] in SPLITS {
            for i in 0..2 {
                let mut path = Inventory::new(config, [b * UNIT, q * UNIT], None);
                for n in 1..=20 {
                    path.incremental(i, LOT, NORMAL, CHUNK).unwrap();
                    if ![4, 10, 20].contains(&n) {
                        continue;
                    }
                    let (joint, closed) = joint_payouts(&path, i);
                    for j in 0..2 {
                        let supply = path.receipts[j];
                        if supply == 0 {
                            continue;
                        }
                        let o = 1 - j;
                        let mark = atoms(path.nav(j));
                        let p = path.curve().mark();
                        let mut first = path.clone();
                        let solo = first.redeem(j, supply);
                        let mut other = path.clone();
                        if other.receipts[o] > 0 {
                            other.redeem(o, other.receipts[o]);
                        }
                        let last = other.redeem(j, supply);
                        assert!(solo >= last.saturating_sub(4));
                        assert!(joint[j] <= solo + 8 && joint[j] + 8 >= last);
                        let mut half = path.clone();
                        let paid = half.redeem(j, supply / 2);
                        let after = half.curve().mark();
                        let remaining = atoms(half.nav(j));
                        let ripple = path.nav(o) - half.nav(o);
                        let rest = half.clone().redeem(j, supply / 2);
                        assert!(paid + 3 >= rest && (paid + rest).abs_diff(solo) <= 12);
                        assert_eq!(half.position[o], path.position[o]);
                        assert!(half.curve().scale + 8 * ATOM >= path.curve().scale);
                        // Continue trading after the burn with the smaller actual LP balance.
                        half.incremental(i, LOT, NORMAL, CHUNK).unwrap();
                        let subsequent = half.joint_close(i).unwrap().0[j];
                        let mut matched = path.clone();
                        let eligibility = path.market.swap_fee_eligibility(SLOT).unwrap().0.srlp_supply;
                        let rate = (30 * eligibility).div_ceil(RESERVE);
                        let required = matched.matched_exit_at_fee(j, supply / 2, 0, rate).unwrap_err();
                        assert_eq!(
                            matched.matched_exit_at_fee(j, supply / 2, required - 1, rate),
                            Err(required)
                        );
                        assert_eq!(matched.held, path.held);
                        let funded = matched.matched_exit_at_fee(j, supply / 2, required, rate).unwrap();
                        assert_eq!(matched.ordinary, path.ordinary);
                        assert_eq!(matched.nav(o), path.nav(o));
                        assert!(funded.abs_diff(mark / 2) <= 4);
                        println!("EARLY,{name},{b},{q},{i},{n},{j},{p},{mark},{paid},{rest},{remaining},{ripple},{after},{solo},{last},{},{closed},{subsequent},{required},{funded}",joint[j]);
                    }
                }
            }
        }
    }
}

#[test]
fn real_counterflow_and_partitioning() {
    for (name, config) in [("bands", concentrated_config()), ("cp", AmmConfig::default())] {
        for [b, q] in SPLITS {
            for i in 0..2 {
                let mut a = Inventory::new(config, [b * UNIT, q * UNIT], None);
                let mut split = a.clone();
                let mut refined = a.clone();
                let one = a.incremental(i, 20 * LOT, NORMAL, CHUNK).unwrap();
                let mut out = 0;
                for _ in 0..20 {
                    out += split.incremental(i, LOT, NORMAL, CHUNK).unwrap().out;
                }
                assert_eq!(one.out, out);
                assert_eq!(a.position, split.position);
                assert_eq!(a.held, split.held);
                assert_eq!(a.ordinary, split.ordinary);
                let small = refined.incremental(i, 20 * LOT, NORMAL, 1_000 * UNIT).unwrap();
                let p = a.curve().mark();
                let old = a.skew(i);
                let ordinary = a.ordinary;
                let required = a.opposing_budget(1 - i);
                let first = a.incremental(1 - i, required / 2, NORMAL, CHUNK).unwrap();
                assert_eq!(first.premium, 0);
                assert_eq!(first.matched, first.net);
                assert_eq!(a.ordinary, ordinary);
                assert!(a.skew(i) > 0 && a.skew(i) < old);
                let remaining = a.skew(i);
                let second = a.incremental(1 - i, required, NORMAL, CHUNK).unwrap();
                assert!(a.skew(i) < 0 && second.premium > 0 && second.matched > 0);
                let crossed = a.curve().mark();
                assert!(if i == 0 { crossed > p } else { crossed < p });
                println!(
                    "REVERSE,{name},{b},{q},{i},{p},{old},{required},{},{remaining},{},{},{crossed},{},{},{},{}",
                    first.matched, second.matched, second.premium, one.out, small.out, one.premium, small.premium
                );
            }
        }
    }
}
