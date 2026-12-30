use super::*;
include!("../support/trader_hedge.rs");

const SPLITS: [[u64; 2]; 7] = [
    [250_000, 250_000],
    [495_000, 5_000],
    [499_500, 500],
    [500, 499_500],
    [500_000, 0],
    [0, 500_000],
    [0, 0],
];
const SIZES: [u64; 6] = [1_000, 10_000, 100_000, 167_000, 300_000, 500_000];
const EPS: u128 = PRICE_SCALE / 1_000_000_000;

fn fee_claim(m: &Market, a: MarketAsset) -> u64 {
    accrue_fee_liability_with_remainder(RESERVE, m.side(a).fees.swap_fee_growth_index_q64, 0, 0)
        .unwrap()
        .0
}

fn run_control(m: &mut Market, req: SwapRequest) -> u64 {
    let mut trade = req.prepare_ordinary_reference(m).unwrap();
    trade.finalize_state(m, SLOT, 0, Default::default()).unwrap();
    trade.quote.amount_out
}

// Compare actual burn receipts for the same number of ordinary shares.
// Pool-scale checks alone could hide a redistribution between assets.
fn principal_gap(m: &Market, plain: &Market) -> u64 {
    let mut gap = 0;
    for burn in [RESERVE / 10, RESERVE / 2, RESERVE - 1_000_000] {
        let a = m.clone().remove_liquidity(burn).unwrap();
        let b = plain.clone().remove_liquidity(burn).unwrap();
        for (actual, expected) in [
            (a.base_amount_out, b.base_amount_out),
            (a.quote_amount_out, b.quote_amount_out),
        ] {
            gap = gap.max(expected.saturating_sub(actual));
        }
    }
    gap
}

fn execute(m: &mut Market, held: &mut [u64; 2], req: SwapRequest) -> HedgeQuote {
    let mut reference = m.clone();
    let reference_out = run_control(&mut reference, req);
    let mut h = trader_hedge(m, req).unwrap();
    let idx = usize::from(req.asset_in == Quote);
    let out = h.swap.quote.amount_out;
    let before = book_scale(m);
    assert!(out.abs_diff(h.simultaneous_out) <= 2);
    assert!(h.swap.quote.end_price_e18.abs_diff(h.simultaneous_price) < EPS);
    let cost = h.cost[0] + h.cost[1];
    let charged = m.normalize_amount((h.passive_out - out).into(), 6).unwrap();
    assert!(charged.abs_diff(cost) < m.normalize_amount(u128::from(1 + h.rounding), 6).unwrap());
    for (j, v) in [&m.base_hlp_vault, &m.quote_hlp_vault].iter().enumerate() {
        assert_eq!(h.returned[j] == 0, v.srlp_shares == 0);
        assert_eq!(h.cost[j] == 0, v.srlp_shares == 0);
    }
    held[idx] += req.reserve_credit;
    held[1 - idx] -= out;
    h.swap.finalize_state(m, SLOT, 0, Default::default()).unwrap();
    check(m, *held);
    // Strict incremental subsidy check against the existing settlement
    // from the identical starting market, including both hLP balances.
    assert_eq!(principal_gap(m, &reference), 0);
    assert_eq!(out, reference_out);
    assert_eq!(
        m.ordinary_inventory_point_nad().unwrap(),
        reference.ordinary_inventory_point_nad().unwrap()
    );
    assert_eq!(fee_claim(m, req.asset_in), fee_claim(&reference, req.asset_in));
    assert_eq!(
        m.ordinary_inventory_point_nad().unwrap(),
        m.ordinary_curve_point_nad().unwrap()
    );
    assert!(book_scale(m) + 8 * u128::from(UNIT) >= before);
    // The persisted trade observation and the next live inventory fit
    // use different integer rounding. Compare both to simultaneous clearing.
    assert!(spot(m).abs_diff(m.amm.last_trade_price_e18) < EPS);
    assert!(m.amm.last_trade_price_e18.abs_diff(h.simultaneous_price) < EPS);
    assert!(spot(m).abs_diff(h.simultaneous_price) < EPS);
    h
}

#[test]
fn exact_in_with_both_hedges() {
    for (name, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
        for [b, q] in SPLITS {
            let deposits = [b * UNIT, q * UNIT];
            for input in [Base, Quote] {
                for size in SIZES {
                    let mut m = seeded(config, deposits[0], deposits[1]);
                    let mut held = deposits.map(|x| RESERVE + x);
                    let req = request(input, size * UNIT);
                    let mut plain = seeded(config, 0, 0);
                    let baseline = run_control(&mut plain, req);
                    let h = execute(&mut m, &mut held, req);
                    let out = h.swap.quote.amount_out;
                    let actual = spot(&m);
                    let control = spot(&plain);
                    assert!(out.abs_diff(baseline) <= 2);
                    assert!(actual.abs_diff(control) < EPS);
                    assert!(h.simultaneous_out.abs_diff(baseline) <= 2);
                    let gap = principal_gap(&m, &plain);
                    assert!(gap <= 1);
                    if b + q > 0 {
                        assert!(fee_claim(&m, input) < fee_claim(&plain, input));
                    }
                    let [bl, ql] = exit_dust(&m, held, deposits, 1);
                    let small = request(input, 1000 * UNIT);
                    let probe = trader_hedge(&mut m.clone(), small).unwrap();
                    let next = run_control(&mut plain.clone(), small);
                    let next_gap = probe.swap.quote.amount_out.abs_diff(next);
                    assert_eq!(next_gap, 0);
                    assert!(probe.swap.quote.start_price_e18.abs_diff(actual) < EPS);
                    let [x, y] = h.cost;
                    let [br, qr] = h.returned;
                    println!(
                        "JOINT,{name},{b},{q},{input:?},{size},{baseline},{control},{},{},{out},{actual},{br},{qr},{x},{y},{},{},{},{},{},{},{},{gap},{bl},{ql},{next_gap},{}",
                        h.passive_out,h.passive_price,h.trader_crossings,h.hedge_crossings,h.rounding,
                        fee_claim(&m,input),fee_claim(&plain,input),h.simultaneous_out,h.simultaneous_price,h.native_rounding
                    );
                }
            }
        }
    }
}

// Worst principal shortfall in deposit-token atoms across the two exit orders.
fn exit_dust(m: &Market, held: [u64; 2], deposits: [u64; 2], trades: u128) -> [u64; 2] {
    let order = check_exits(m, held, deposits, [0; 2], trades);
    std::array::from_fn(|i| deposits[i].saturating_sub(order[0][i].min(order[1][i])))
}

fn protected_rate(m: &Market) -> u16 {
    let total = m.swap_fee_eligibility(SLOT).unwrap().0.srlp_supply;
    u16::try_from(mul_div_ceil_u128(30, total.into(), RESERVE.into()).unwrap()).unwrap()
}

// Same gross input. Preserve ordinary fee income with an explicitly higher
// test fee. Compare against a separate ordinary market at the same higher
// rate so reduced net input cannot be credited as additional depth.
#[test]
fn pay_for_fee_dilution_too() {
    for (name, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
        for [b, q] in SPLITS {
            for input in [Base, Quote] {
                for size in SIZES {
                    let deposits = [b * UNIT, q * UNIT];
                    let mut held = deposits.map(|x| RESERVE + x);
                    let req = request(input, size * UNIT);
                    let mut m = seeded(config, deposits[0], deposits[1]);
                    let mut plain = seeded(config, 0, 0);
                    run_control(&mut plain, req);
                    let rate = protected_rate(&m);
                    m.config.swap_fee_bps = rate;
                    let h = execute(&mut m, &mut held, req);
                    let mut matched = seeded(config, 0, 0);
                    matched.config.swap_fee_bps = rate;
                    let out = run_control(&mut matched, req);
                    let gap = principal_gap(&m, &matched);
                    assert!(gap <= 1);
                    assert!(spot(&m).abs_diff(spot(&matched)) < EPS);
                    assert!(h.swap.quote.amount_out.abs_diff(out) <= 2);
                    let actual = fee_claim(&m, input);
                    let goal = fee_claim(&plain, input);
                    assert!(actual >= goal, "fee {actual} below {goal}, at {rate} bp");
                    let [bl, ql] = exit_dust(&m, held, deposits, 1);
                    println!(
                        "FEE,{name},{b},{q},{input:?},{size},{rate},{goal},{actual},{},{},{},{out},{},{gap},{bl},{ql},{}",
                        h.swap.quote.fee.base_fee_debit,
                        h.swap.quote.amount_out,
                        spot(&m),
                        spot(&matched),h.native_rounding
                    );
                }
            }
        }
    }
}

#[test]
fn continued_flow_and_reverse_crossing() {
    for protect in [false, true] {
        for (name, config) in [("cp", AmmConfig::default()), ("bands", concentrated_config())] {
            for [b, q] in SPLITS {
                for input in [Base, Quote] {
                    let deposits = [b * UNIT, q * UNIT];
                    let mut held = deposits.map(|x| RESERVE + x);
                    let mut m = seeded(config, deposits[0], deposits[1]);
                    let mut plain = seeded(config, 0, 0);
                    let mut fee_baseline = plain.clone();
                    let mut native_roundings = 0;
                    let mut max_rate = 30;
                    let mut max_gap = 0;
                    let mut max_price_diff = 0;
                    let mut max_out_diff = 0;
                    let mut crossings = 0;
                    for step in 0..=20 {
                        let req = if step == 20 {
                            request(input.opposite(), 700_000 * UNIT)
                        } else {
                            request(input, 25_000 * UNIT)
                        };
                        if protect {
                            let rate = protected_rate(&m);
                            max_rate = max_rate.max(rate);
                            m.config.swap_fee_bps = rate;
                            plain.config.swap_fee_bps = rate;
                            run_control(&mut fee_baseline, req);
                        }
                        let h = execute(&mut m, &mut held, req);
                        native_roundings += u64::from(h.native_rounding);
                        let out = run_control(&mut plain, req);
                        max_gap = max_gap.max(principal_gap(&m, &plain));
                        assert!(max_gap <= 8);
                        if protect {
                            assert!(fee_claim(&m, req.asset_in) >= fee_claim(&fee_baseline, req.asset_in));
                        }
                        max_out_diff = max_out_diff.max(h.swap.quote.amount_out.abs_diff(out));
                        max_price_diff = max_price_diff.max(spot(&m).abs_diff(spot(&plain)));
                        crossings = crossings.max(h.hedge_crossings + h.trader_crossings);
                        assert!(max_out_diff <= 8);
                        assert!(max_price_diff < EPS);
                        if step == 19 || step == 20 {
                            let [bl, ql] = exit_dust(&m, held, deposits, step + 1);
                            let trades = step + 1;
                            println!(
                                "PATH,{name},{b},{q},{input:?},{protect},{trades},{max_price_diff},{max_out_diff},\
                                 {crossings},{bl},{ql},{native_roundings},{max_rate},{},{},{},{},{max_gap}",
                                spot(&m),
                                spot(&plain),
                                fee_claim(&m, input),
                                fee_claim(&m, input.opposite())
                            );
                        }
                    }
                    if name == "bands" {
                        assert_eq!(crossings, 4);
                    }
                }
            }
        }
    }
}
