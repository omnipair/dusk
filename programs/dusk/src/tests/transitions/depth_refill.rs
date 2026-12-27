// Depth refill. A write-off keeps the price and leaves the inventory its
// kept point cannot hold unpriced. A settled spot swap returns that remainder
// to the priced point from its fee: at most half its base fee, never more
// than the LPs' share of it, from the remainder of the asset the fee was paid
// in (the input), at the swap's endpoint. A leverage trade takes its step at the end of
// its instruction, after the position's checks; liquidations fund nothing.
// `#[ignore]`d `depth_refill_measure_*` tests print the design tables (run
// them with `--ignored --nocapture`).
use super::*;
use crate::constants::{BPS_DENOMINATOR, MAX_PROTOCOL_SWAP_SHARE_BPS};
use crate::transitions::leverage::PreparedLeverageSwap;

thread_local! {
    /// While set, swaps these tests prepare fund no depth refill step
    /// (`PreparedSwap::funds_depth_refill`): the same trade with the refill off.
    static REFILL_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` with the program's refill switched off (`off`) or as it is,
/// restoring the switch after. It never switches the refill on inside a
/// caller that switched it off, so the toggle proof reaches every run.
fn refill_off<T>(off: bool, f: impl FnOnce() -> T) -> T {
    let before = REFILL_OFF.with(|o| o.get());
    REFILL_OFF.with(|o| o.set(off || before));
    let result = f();
    REFILL_OFF.with(|o| o.set(before));
    result
}

/// A leverage trade's swap, funding its step unless the refill is off.
fn prepare_leverage(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64, policy: SwapCashPolicy) -> PreparedLeverageSwap {
    let mut prepared = prepare_leverage_swap_with_policy(m, asset_in, amount, slot, policy);
    prepared.funds_depth_refill = !REFILL_OFF.with(|o| o.get());
    prepared
}

/// Spot swap at `slot` with a protocol share; the state changes only when
/// the swap settles. Returns the output and the fee breakdown.
fn swap_with(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64, protocol_bps: u16) -> Option<(u64, SwapFeeBreakdown)> {
    let mut trial = m.clone();
    let mut prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: protocol_bps,
    }
    .prepare(&mut trial)
    .ok()?;
    prepared.funds_depth_refill = !REFILL_OFF.with(|o| o.get());
    let (out, fee) = (prepared.quote.amount_out, prepared.quote.fee);
    prepared.finalize_state(&mut trial, slot, protocol_bps, ProtocolAuctionSplit::default()).ok()?;
    *m = trial;
    Some((out, fee))
}

fn swap_at(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64) -> Option<u64> {
    swap_with(m, asset_in, amount, slot, 0).map(|(out, _)| out)
}

/// The slot's first operation, without a trade.
fn touch(m: &mut Market, slot: u64) {
    m.prepare_amm_for_swap(slot).unwrap();
    m.advance_one_amm_controller_target(slot).unwrap();
}

fn offsets(m: &Market) -> (i128, i128) {
    (m.amm.hlp_funding_base_pricing_offset_nad, m.amm.hlp_funding_quote_pricing_offset_nad)
}

/// Unpriced remainder on both sides, in raw atoms (both worth 1.0).
fn remainder_value(m: &Market) -> u128 {
    remainder_atoms(m, MarketAsset::Base) + remainder_atoms(m, MarketAsset::Quote)
}

fn depth(m: &Market) -> u128 {
    m.amm.concentrated_curve_cache.tail_liquidity + m.amm.concentrated_curve_cache.concentrated_liquidity
}

fn atom(m: &Market, asset: MarketAsset) -> i128 {
    m.normalize_amount(1, m.side(asset).asset_decimals).unwrap() as i128
}

/// The best one-trade profit against an outside price of 1.0, taken in the
/// direction the curve is off. Returns the profit.
fn arbitrage(m: &mut Market, slot: u64) -> i128 {
    let spot = spot_e18(m);
    let deviation = spot.abs_diff(PRICE_SCALE) as f64 / PRICE_SCALE as f64;
    // Inside the base fee no trade at 1.0 pays.
    if deviation * 10_000.0 <= f64::from(m.config.swap_fee_bps) {
        return 0;
    }
    let asset_in = if spot < PRICE_SCALE { MarketAsset::Quote } else { MarketAsset::Base };
    let cap = m.side(asset_in.opposite()).reserves.cash_reserve;
    let input_reserve = match asset_in {
        MarketAsset::Base => priced(m).0,
        MarketAsset::Quote => priced(m).1,
    } as f64;
    let profit = |a: u64| -> i128 {
        let mut t = m.clone();
        swap_at(&mut t, asset_in, a, slot).map_or(i128::MIN, |out| i128::from(out) - i128::from(a))
    };
    // A CPMM's best input is about half the deviation of the input reserve;
    // deeper curves take more.
    let mut hi = ((input_reserve * deviation / 2.0) as u64).clamp(1, cap);
    while hi < cap && profit(hi.saturating_mul(2).min(cap)) > profit(hi) {
        hi = hi.saturating_mul(2).min(cap);
    }
    let (mut lo, mut hi) = (hi / 4, hi.saturating_mul(2).min(cap));
    while hi - lo > 2.max(lo / 4_000) {
        let a = lo + (hi - lo) / 3;
        let b = hi - (hi - lo) / 3;
        if profit(a) < profit(b) {
            lo = a;
        } else {
            hi = b;
        }
    }
    let best = (lo..=hi).step_by(((hi - lo) / 8).max(1) as usize).max_by_key(|a| profit(*a)).unwrap();
    if profit(best) <= 0 {
        return 0;
    }
    swap_at(m, asset_in, best, slot).map_or(0, |out| i128::from(out) - i128::from(best))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Regime {
    /// CPMM, no swap fee: nothing funds a step.
    Cpmm0,
    /// CPMM, 1 bps: the slowest refill a fee allows.
    Cpmm1,
    /// CPMM, 30 bps plus dynamic surcharges.
    CpmmFees,
    /// The SDK default: CPMM, 30 bps, dynamic fees off.
    Sdk,
    /// 4x, 100 bps core, 400 bps fade, 30 bps plus dynamic surcharges.
    FourX,
    /// 500x, 10 bps core, 40 bps fade, 30 bps.
    X500,
    /// CpmmFees, oracle-guided at 0.999.
    Guided,
    /// 30 bps CPMM with hLP vaults of 100k on each side.
    Hlp1,
    /// 30 bps 4x with hLP vaults of 100k on each side.
    Hlp4,
}

fn regime_pool(r: Regime) -> Market {
    match r {
        Regime::Cpmm0 => pool(Pool::CpmmFree),
        Regime::Cpmm1 => {
            let mut m = pool(Pool::SdkDefault);
            m.config.swap_fee_bps = 1;
            m
        }
        Regime::CpmmFees => pool(Pool::CpmmFees),
        Regime::Sdk => pool(Pool::SdkDefault),
        Regime::FourX => pool(Pool::FourXFees),
        Regime::Guided => pool(Pool::Guided(9_990)),
        Regime::Hlp1 => hlp_pool(1, 100_000, 100_000),
        Regime::Hlp4 => hlp_pool(4, 100_000, 100_000),
        Regime::X500 => {
            let mut m = test_market(1_000_000, 1_000_000);
            m.config.swap_fee_bps = 30;
            m.config.amm = AmmConfig {
                peak_amplification_nad: 500 * NAD,
                core_half_width_bps: 10,
                fade_width_bps: 40,
                center_ema_half_life_ms: MIN_HALF_LIFE_MS,
                volatility_half_life_ms: MIN_HALF_LIFE_MS,
                volatility_shock_cap_nad: NAD / 10,
                volatility_cap_nad: NAD,
                ..AmmConfig::default()
            };
            *m.amm = AmmState::default();
            m.risk = Risk::default();
            m.prepare_amm_for_swap(0).unwrap();
            m.refresh_risk().unwrap();
            m
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    /// Honest 600k quote-debt write-off: about 1.18M base idle, curve x0.40.
    OneSide,
    /// Two honest opposite 300k write-offs: both sides idle.
    BothSides,
}

/// The pool right after the loss (slot `SLOT`), and its depth before it.
fn after_loss(r: Regime, s: Scenario) -> Option<(Market, u128)> {
    let mut m = regime_pool(r);
    let depth0 = depth(&m);
    match s {
        Scenario::OneSide => {
            let mut position = seeded_position(&mut m, MarketAsset::Quote, 600_000, 580_000);
            m.refresh_risk_at_slot(SLOT).unwrap();
            emergency(&mut m, &mut position, MarketAsset::Quote).ok()?;
        }
        Scenario::BothSides => {
            let mut position = seeded_position(&mut m, MarketAsset::Quote, 300_000, 290_000);
            m.refresh_risk_at_slot(SLOT).unwrap();
            emergency(&mut m, &mut position, MarketAsset::Quote).ok()?;
            next_slot_principal(&mut m);
            let debt = (m.base_side.reserves.cash_reserve / 3).min(300_000);
            let mut position = seeded_position(&mut m, MarketAsset::Base, debt, debt * 96 / 100);
            m.refresh_risk_at_slot(SLOT).unwrap();
            emergency(&mut m, &mut position, MarketAsset::Base).ok()?;
        }
    }
    Some((m, depth0))
}

/// One slot of two-way flow: a seller of `sell` base, then the best trade
/// back to 1.0. Returns the arbitrage profit.
fn flow_slot(m: &mut Market, sell: u64, slot: u64) -> i128 {
    swap_at(m, MarketAsset::Base, sell, slot);
    arbitrage(m, slot)
}

/// The pool mid-refill: after the loss, 20 slots of flow and arbitrage.
fn mid(r: Regime, s: Scenario) -> Option<(Market, u64)> {
    let (mut m, _) = after_loss(r, s)?;
    for k in 1..=20 {
        flow_slot(&mut m, 2_000, SLOT + k);
    }
    Some((m, SLOT + 20))
}

/// `emergency` at a given slot.
fn emergency_at(m: &mut Market, position: &mut LeveragePosition, debt_asset: MarketAsset, slot: u64) -> Result<u64> {
    let collateral = position.collateral_amount;
    let mut prepared = m.prepare_emergency_liquidation(
        &LiquidationPositionRef::Leverage(position),
        debt_asset,
        collateral,
        true,
        fee(),
        fee(),
        fee(),
        120,
        slot,
        0,
    )?;
    let reward = prepared.quote.reward_credit;
    m.apply_emergency_liquidation(
        &mut LiquidationPositionMut::Leverage(position),
        debt_asset,
        &mut prepared,
        slot,
        0,
        ProtocolAuctionSplit::default(),
    )?;
    Ok(reward)
}

/// A pool after a loss on a market with a higher base fee, so regression
/// refills finish in a few hundred trades: a 100k write-off (about 196k base
/// idle).
fn small_loss_pool(fee_bps: u16) -> Market {
    let mut m = pool(Pool::SdkDefault);
    m.config.swap_fee_bps = fee_bps;
    let mut position = seeded_position(&mut m, MarketAsset::Quote, 100_000, 95_000);
    m.refresh_risk_at_slot(SLOT).unwrap();
    emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
    m
}

/// The LP fee a step may draw on, in atoms: the LPs' share of the base fee,
/// all of it kept as claimable fees.
fn kept_lp_fee(base_fee: u64, protocol_bps: u16) -> u64 {
    let lp = u128::from(base_fee) - u128::from(base_fee) * u128::from(protocol_bps) / u128::from(BPS_DENOMINATOR);
    u64::try_from(lp).unwrap()
}

/// The step a trade's fee funds before the remainder caps it, in nad of the
/// fee token: half the base fee, at most the LP fee kept as claimable fees.
fn funded_step(m: &Market, fee: &SwapFeeBreakdown) -> i128 {
    let decimals = m.side(MarketAsset::try_from_code(fee.fee_asset).unwrap()).asset_decimals;
    let kept = kept_lp_fee(fee.base_fee_debit, fee.protocol_fee_bps);
    let half = m.normalize_amount(u128::from(fee.base_fee_debit), decimals).unwrap() / 2;
    i128::try_from(half.min(m.normalize_amount(u128::from(kept), decimals).unwrap())).unwrap()
}

// ---------------------------------------------------------------------------
// The step and what funds it.
// ---------------------------------------------------------------------------

/// A base-in swap moves exactly half its base fee from the base remainder
/// into the priced point; a quote-in swap (fee in quote, no quote
/// remainder), a non-trade operation and a quiet million slots move none.
#[test]
fn depth_refill_is_half_the_swap_base_fee() {
    let (m, _) = after_loss(Regime::Sdk, Scenario::OneSide).unwrap();
    let a = atom(&m, MarketAsset::Base);
    let mut t = m.clone();
    let (b0, _) = offsets(&t);
    let (_, fee) = swap_with(&mut t, MarketAsset::Base, 10_000, SLOT + 1, 0).unwrap();
    assert!(fee.base_fee_debit > 0);
    let expected = i128::from(fee.base_fee_debit) * a / 2;
    // The swap also refits the remainder to its endpoint, under an atom.
    assert!((offsets(&t).0 - b0 - expected).abs() < a, "moved {} vs half the fee {expected}", offsets(&t).0 - b0);
    let (b1, q1) = offsets(&t);
    swap_with(&mut t, MarketAsset::Quote, 10_000, SLOT + 1, 0).unwrap();
    // It may clear a sub-atom quote remainder an earlier refit left.
    assert!((offsets(&t).0 - b1).abs() < a && (offsets(&t).1 - q1).abs() < a, "a quote-in swap took a base step: {:?} -> {:?}", (b1, q1), offsets(&t));
    let before = offsets(&t);
    touch(&mut t, SLOT + 1_000_000);
    t.refresh_risk_at_slot(SLOT + 1_000_000).unwrap();
    assert_eq!(offsets(&t), before, "time or a non-trade operation took a step");
}

/// Dynamic surcharges fund nothing: on the surcharge CPMM a base sale of the
/// whole priced base pays a surcharge many times its base fee, and the step
/// is still half the base fee, so it moves spot by less than one base fee.
#[test]
fn dynamic_surcharges_fund_no_step() {
    let (m, slot) = mid(Regime::CpmmFees, Scenario::OneSide).unwrap();
    let a = atom(&m, MarketAsset::Base);
    let amount = u64::try_from(priced(&m).0).unwrap();
    let mut off = m.clone();
    let (_, fee) = refill_off(true, || swap_with(&mut off, MarketAsset::Base, amount, slot, 0)).unwrap();
    assert!(fee.distributed_surcharge_debit > 10 * fee.base_fee_debit, "surcharge {} vs base fee {}", fee.distributed_surcharge_debit, fee.base_fee_debit);
    let mut on = m.clone();
    swap_with(&mut on, MarketAsset::Base, amount, slot, 0).unwrap();
    let moved = offsets(&on).0 - offsets(&off).0;
    let half = i128::from(fee.base_fee_debit) * a / 2;
    assert!((moved - half).abs() < a, "moved {moved} vs half the base fee {half}");
    let nudge_bps = spot_e18(&off).abs_diff(spot_e18(&on)) as f64 / spot_e18(&off) as f64 * 10_000.0;
    assert!(nudge_bps < f64::from(m.config.swap_fee_bps), "the step moved spot {nudge_bps:.1} bps");
}

/// A launch schedule's premium funds no step: at a 20% launch fee over a
/// 300 bps base rate, a base sale moves half its base fee at the 300 bps
/// rate, not half the launch fee it paid.
#[test]
fn a_launch_premium_funds_no_step() {
    let (mut m, _) = after_loss(Regime::Sdk, Scenario::OneSide).unwrap();
    m.config.swap_fee_bps = 300;
    m.config.start_time = 0;
    m.config.amm.launch_fee_start_bps = 2_000;
    m.config.amm.launch_fee_duration_seconds = 86_400;
    m.config.amm.launch_fee_decay_mode = crate::state::LAUNCH_FEE_DECAY_LINEAR;
    // Room under the total fee cap for the launch fee.
    m.config.divergence_fee_share_cap_bps = 0;
    m.config.volatility_fee_share_cap_bps = 0;
    let a = atom(&m, MarketAsset::Base);
    let amount = 10_000_u64;
    let mut t = m.clone();
    let (b0, _) = offsets(&t);
    let (_, fee) = swap_with(&mut t, MarketAsset::Base, amount, SLOT + 1, 0).unwrap();
    let at_base_rate = (amount * 300).div_ceil(u64::from(BPS_DENOMINATOR));
    assert!(fee.base_fee_debit > 6 * at_base_rate, "launch fee {} vs the base rate's {at_base_rate}", fee.base_fee_debit);
    let moved = offsets(&t).0 - b0;
    let expected = i128::from(at_base_rate) * a / 2;
    assert!((moved - expected).abs() < a, "moved {moved} vs half the base-rate fee {expected} (half the launch fee: {})", i128::from(fee.base_fee_debit) * a / 2);
}

/// The step never costs LPs more than the fee they keep. A sale of three
/// times the priced base mid-refill, then the best trade back at 1.0: what
/// the step hands the back-runner stays within the LPs' share of the sale's
/// base fee at every protocol share, and a protocol that keeps the whole fee
/// funds no step.
#[test]
fn a_step_never_costs_lps_more_than_their_fee() {
    let (m, slot) = mid(Regime::Sdk, Scenario::OneSide).unwrap();
    let a = atom(&m, MarketAsset::Base) as u128;
    let amount = u64::try_from(priced(&m).0 * 3).unwrap();
    for protocol_bps in [0_u16, 2_000, 5_000, 8_000, 10_000] {
        let run = |off: bool| {
            refill_off(off, || {
                let mut t = m.clone();
                let (out, fee) = swap_with(&mut t, MarketAsset::Base, amount, slot, protocol_bps).unwrap();
                assert_eq!(MarketAsset::try_from_code(fee.fee_asset).unwrap(), MarketAsset::Base);
                let deployed = m.amm.hlp_funding_base_pricing_offset_nad.unsigned_abs().saturating_sub(t.amm.hlp_funding_base_pricing_offset_nad.unsigned_abs());
                let arb = arbitrage(&mut t, slot);
                (out, fee.base_fee_debit, deployed, arb)
            })
        };
        let ((out_on, base_fee, deployed_on, arb_on), (out_off, _, deployed_off, arb_off)) = (run(false), run(true));
        assert_eq!(out_on, out_off, "the step changed the swap's own output");
        let lp_fee = u128::from(base_fee) - u128::from(base_fee) * u128::from(protocol_bps) / u128::from(BPS_DENOMINATOR);
        let stepped = deployed_on.saturating_sub(deployed_off);
        assert!(stepped <= lp_fee.min(u128::from(base_fee) / 2) * a + a, "protocol {protocol_bps}: step {stepped} above the LP fee {lp_fee}");
        let cost = arb_on - arb_off;
        assert!(cost <= lp_fee as i128 + 4, "protocol {protocol_bps}: the step cost LPs {cost}, more than their fee {lp_fee}");
        if protocol_bps == 0 {
            assert!(stepped + a > u128::from(base_fee) / 2 * a, "protocol 0: step {stepped} below half the fee {base_fee}");
        }
        if protocol_bps == BPS_DENOMINATOR {
            assert!(stepped < a, "a protocol taking the whole fee funded a step of {stepped}");
        }
    }
}

/// What a step adds to the next trader's best trade at the outside price
/// never exceeds the slice it deployed: one swap by anyone, then the best
/// trade back at 1.0, with the step and without, on every curve, both
/// scenarios, both directions, 0.1% to 1,000% of the pushed side's priced
/// reserve.
#[test]
fn a_step_never_adds_more_than_its_slice() {
    let mut stepped = 0;
    for r in [Regime::Sdk, Regime::CpmmFees, Regime::FourX, Regime::X500, Regime::Guided, Regime::Hlp1, Regime::Hlp4] {
        for s in [Scenario::OneSide, Scenario::BothSides] {
            let Some((m, slot)) = mid(r, s) else { continue };
            let (pb, pq) = priced(&m);
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let reserve = u64::try_from(if asset_in == MarketAsset::Base { pb } else { pq }).unwrap();
                for per_mille in [1_u64, 30, 300, 1_000, 3_000, 10_000] {
                    let amount = reserve.saturating_mul(per_mille) / 1_000;
                    let run = |off: bool| {
                        refill_off(off, || {
                            let mut t = m.clone();
                            let out = swap_at(&mut t, asset_in, amount, slot)?;
                            let left = remainder_value(&t);
                            let arb = arbitrage(&mut t.clone(), slot);
                            Some((out, left, arb))
                        })
                    };
                    let (Some((out_on, left_on, arb_on)), Some((out_off, left_off, arb_off))) = (run(false), run(true)) else { continue };
                    assert_eq!(out_on, out_off, "the step changed the swap's own output");
                    let slice = left_off.saturating_sub(left_on) as i128;
                    stepped += u32::from(slice > 0);
                    // The arbitrage search is a ternary search to a few
                    // atoms; allow 4 atoms of search noise.
                    assert!(arb_on - arb_off <= slice + 4, "{r:?} {s:?} {asset_in:?} {per_mille}‰: slice {slice}, extra {}", arb_on - arb_off);
                }
            }
        }
    }
    assert!(stepped > 100, "only {stepped} cases took a step");
}

/// Random sequences of up to 12 trades by one trader, both directions, any
/// size, ending with the best trade back at 1.0: P&L with the refill less
/// without never exceeds what the refill deployed over the sequence.
#[test]
fn random_trade_sequences_never_beat_the_deployed_total() {
    let mut total_deployed = 0;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for r in [Regime::Sdk, Regime::CpmmFees, Regime::FourX, Regime::X500, Regime::Guided, Regime::Hlp1] {
        for s in [Scenario::OneSide, Scenario::BothSides] {
            let Some((m, slot)) = mid(r, s) else { continue };
            let (pb, pq) = priced(&m);
            for _ in 0..12 {
                let n = 2 + next() % 11;
                let plan: Vec<(MarketAsset, u64, u64)> = (0..n)
                    .map(|i| {
                        let asset_in = if next() % 2 == 0 { MarketAsset::Base } else { MarketAsset::Quote };
                        let reserve = if asset_in == MarketAsset::Base { pb } else { pq } as u64;
                        let amount = reserve / 1_000 * (1 + next() % 2_000);
                        (asset_in, amount.max(1), slot + i / 3)
                    })
                    .collect();
                let run = |off: bool| {
                    refill_off(off, || {
                        let mut t = m.clone();
                        let start = remainder_value(&t);
                        let mut pnl = 0_i128;
                        let mut last = slot;
                        for &(asset_in, amount, at) in &plan {
                            if let Some(out) = swap_at(&mut t, asset_in, amount, at) {
                                pnl += i128::from(out) - i128::from(amount);
                            }
                            last = at;
                        }
                        pnl += arbitrage(&mut t, last);
                        (pnl, start.saturating_sub(remainder_value(&t)) as i128)
                    })
                };
                let ((on, deployed), (off, refit)) = (run(false), run(true));
                // Swaps refit the remainder by under an atom either way; the
                // steps are the difference.
                total_deployed += deployed - refit;
                assert!((on - off) - deployed <= 4 + n as i128, "{r:?} {s:?}: P&L on {on} off {off} deployed {deployed} plan {plan:?}");
            }
        }
    }
    assert!(total_deployed > 1_000, "the sequences deployed only {total_deployed}");
}

/// Round trips at a held push never pay. In one transaction: sell `k` times
/// the priced base, then `trips` round trips at the pushed point, then the
/// best trade back at 1.0. A step at the pushed point costs the LPs nearly
/// its full size, so a step draws only on the LP fee kept as claimable fees.
/// Across protocol shares 0, 20 and 49.99%, and the SDK default, 1 bps and
/// surcharge CPMMs, 4x and 500x curves, an hLP pool and an oracle-guided one
/// (each with and without dynamic surcharges where it has them): the attack
/// never ends in profit, nor above the same attack with the refill off, and
/// steps still run.
#[test]
fn a_held_push_with_round_trips_never_pays() {
    let mut paid = Vec::new();
    let mut stepped = false;
    // (regime, surcharges switched off)
    let configs = [
        (Regime::Sdk, false),
        (Regime::Cpmm1, false),
        (Regime::CpmmFees, false),
        (Regime::CpmmFees, true),
        (Regime::FourX, false),
        (Regime::FourX, true),
        (Regime::X500, false),
        (Regime::Hlp1, false),
        (Regime::Hlp1, true),
        (Regime::Guided, false),
        (Regime::Guided, true),
    ];
    for (r, surcharges_off) in configs {
        let (m0, _) = after_loss(r, Scenario::OneSide).unwrap();
        for protocol_bps in [0_u16, 2_000, MAX_PROTOCOL_SWAP_SHARE_BPS] {
            let mut m = m0.clone();
            if surcharges_off {
                m.config.amm.divergence_fee_coefficient_nad = 0;
                m.config.amm.volatility_fee_coefficient_nad = 0;
            }
            for (k, trips) in [(10_u64, 0_u32), (10, 3), (50, 10)] {
                let Some(on) = refill_off(false, || round_trips_at_a_push(&m, k, trips, protocol_bps)) else { continue };
                let off = refill_off(true, || round_trips_at_a_push(&m, k, trips, protocol_bps));
                let label = format!("{r:?}{} protocol {protocol_bps} push {k}x, {trips} round trips", if surcharges_off { " (surcharges off)" } else { "" });
                if on > off.unwrap_or(0).max(0) + 4 {
                    paid.push(format!("{label}: P&L {on} (refill off {off:?})"));
                }
                stepped |= Some(on) != off;
            }
        }
    }
    assert!(stepped, "no attack met a step");
    assert!(paid.is_empty(), "{} attacks paid:\n{}", paid.len(), paid.join("\n"));
}

/// One transaction at a held push: sell `k` times the priced base, then
/// `trips` round trips at the pushed point (sell three times the priced
/// base, buy it back with all the quote received), then the best trade back
/// at 1.0. Returns the pusher's P&L in atoms, both tokens worth 1.0.
fn round_trips_at_a_push(m: &Market, k: u64, trips: u32, protocol_bps: u16) -> Option<i128> {
    let mut t = m.clone();
    let slot = SLOT + 1;
    let push = u64::try_from(priced(&t).0).ok()?.checked_mul(k)?;
    let (out, _) = swap_with(&mut t, MarketAsset::Base, push, slot, protocol_bps)?;
    let mut pnl = i128::from(out) - i128::from(push);
    for _ in 0..trips {
        let sell = u64::try_from(priced(&t).0).ok()?.checked_mul(3)?;
        let (quote, _) = swap_with(&mut t, MarketAsset::Base, sell, slot, protocol_bps)?;
        let (base, _) = swap_with(&mut t, MarketAsset::Quote, quote, slot, protocol_bps)?;
        pnl += i128::from(base) - i128::from(sell);
    }
    // The protocol share splits the fee, not the trader's output, so the
    // unwind's search runs at share 0.
    Some(pnl + arbitrage(&mut t, slot))
}

/// A push held for any number of slots (1 to 512), with or without wash
/// volume sold into the pushed point each slot, never beats the honest
/// arbitrage of the same slots, on every curve.
#[test]
fn a_push_held_any_number_of_slots_never_pays() {
    let paid = held_pushes_paying(&[1, 2, 3, 4, 8, 32, 128, 512], false);
    assert!(paid.is_empty(), "{}", paid.join("\n"));
    let paid = held_pushes_paying(&[1, 3, 16, 64], true);
    assert!(paid.is_empty(), "{}", paid.join("\n"));
}

/// The pusher's P&L at 1.0: push `amount` of `asset_in` in `slot`, hold for
/// `k` slots in which only the pusher acts (selling `wash` more of the push
/// asset each slot when nonzero), then take the best trade back at 1.0. Also
/// the pricing offsets it leaves, which only a refill step moves on its own.
fn hold(m: &Market, asset_in: MarketAsset, amount: u64, wash: u64, slot: u64, k: u64, refill: bool) -> Option<(i128, (i128, i128))> {
    refill_off(!refill, || {
        let mut t = m.clone();
        let mut pnl = i128::from(swap_at(&mut t, asset_in, amount, slot)?) - i128::from(amount);
        for j in 1..=k {
            touch(&mut t, slot + j);
            if wash > 0 && j < k {
                pnl += i128::from(swap_at(&mut t, asset_in, wash, slot + j)?) - i128::from(wash);
            }
        }
        pnl += arbitrage(&mut t, slot + k);
        Some((pnl, offsets(&t)))
    })
}

/// Best push P&L over directions and sizes for a hold of `k` slots, the same
/// round trip with the refill off, and whether any push met a refill step.
fn best_hold(m: &Market, slot: u64, k: u64, wash: bool) -> Option<(i128, i128, MarketAsset, u64, bool)> {
    let (pb, pq) = priced(m);
    let mut best: Option<(i128, i128, MarketAsset, u64)> = None;
    let mut stepped = false;
    for asset_in in [MarketAsset::Quote, MarketAsset::Base] {
        let reserve = u64::try_from(if asset_in == MarketAsset::Base { pb } else { pq }).unwrap();
        for share in [10_u64, 100, 1_000, 10_000] {
            let amount = reserve.saturating_mul(share) / 100;
            let w = if wash { amount / 10 } else { 0 };
            let Some((on, on_offsets)) = hold(m, asset_in, amount, w, slot, k, true) else { continue };
            let Some((off, off_offsets)) = hold(m, asset_in, amount, w, slot, k, false) else { continue };
            stepped |= on_offsets != off_offsets;
            if best.is_none_or(|b| on > b.0) {
                best = Some((on, off, asset_in, share));
            }
        }
    }
    best.map(|(on, off, asset_in, share)| (on, off, asset_in, share, stepped))
}

/// Honest arbitrage over `k` slots, no push.
fn honest_over(m: &Market, k: u64, slot: u64) -> i128 {
    let mut t = m.clone();
    (1..=k)
        .map(|j| {
            touch(&mut t, slot + j);
            arbitrage(&mut t, slot + j)
        })
        .sum()
}

fn held_pushes_paying(ks: &[u64], wash: bool) -> Vec<String> {
    let mut paid = Vec::new();
    let mut stepped = false;
    for r in [Regime::Sdk, Regime::Cpmm1, Regime::CpmmFees, Regime::FourX, Regime::X500, Regime::Hlp1] {
        let (m, slot) = mid(r, Scenario::OneSide).unwrap();
        for &k in ks {
            let (on, off, asset_in, share, met) = best_hold(&m, slot, k, wash).unwrap_or_else(|| panic!("{r:?} k={k}: no push ran"));
            stepped |= met;
            let honest = honest_over(&m, k, slot);
            if on > honest + 4 {
                paid.push(format!("{r:?} k={k} wash={wash}: {asset_in:?} {share}%: P&L {on} (refill off {off}, honest {honest})"));
            }
        }
    }
    assert!(stepped, "no held push met a step");
    paid
}

// ---------------------------------------------------------------------------
// Where the step lands, and what does not fund it.
// ---------------------------------------------------------------------------

/// The step lands before the swap is recorded: after a stepping base sale
/// the recorded trade end (the AMM EMA's input), the risk snapshot's spot
/// and the curve's spot are the same price, and the step's move is charged
/// as volatility.
#[test]
fn a_stepping_swap_records_the_curve_the_step_left() {
    for r in [Regime::Sdk, Regime::FourX] {
        let (m, slot) = mid(r, Scenario::OneSide).unwrap();
        let amount = u64::try_from(priced(&m).0).unwrap();
        let mut t = m.clone();
        swap_at(&mut t, MarketAsset::Base, amount, slot).unwrap();
        let mut off = m.clone();
        refill_off(true, || swap_at(&mut off, MarketAsset::Base, amount, slot)).unwrap();
        assert!(spot_e18(&t) < spot_e18(&off), "{r:?}: the base step did not lower spot");
        assert_eq!(t.amm.last_trade_price_e18, spot_e18(&t), "{r:?}: recorded end");
        assert_eq!(t.risk.cached_spot_base_price_e18, spot_e18(&t), "{r:?}: risk spot");
        assert!(t.amm.volatility_accumulator_nad >= off.amm.volatility_accumulator_nad, "{r:?}: volatility");
    }
}

/// A leverage trade's outcome with the refill on and off: the market after
/// it, the number its own check or receipt reports, and its base fee.
struct LeverageRun {
    market: Market,
    reported: u64,
    base_fee: u64,
}

/// Leverage trades fund their step at the end of their instruction, after
/// the position's checks. Mid-refill after a quote-debt write-off (base
/// idle), every leverage trade that pays its fee in base reports exactly what
/// it reports with the refill off, the largest debt a decrease's maintenance
/// check accepts is the same either way, and each then deploys half its base
/// fee from the base remainder, recorded as a trade from its own end: a
/// base-debt open, a margin-only increase, a quote-debt decrease at the
/// maintenance edge, a partial close and a full close.
#[test]
fn leverage_trades_step_after_their_checks() {
    let (m, slot) = mid(Regime::Sdk, Scenario::OneSide).unwrap();
    let a = atom(&m, MarketAsset::Base);
    let check = |label: &str, on: LeverageRun, off: LeverageRun| {
        assert_eq!(on.reported, off.reported, "{label}: the step reached the position's checks or receipt");
        let moved = on.market.amm.hlp_funding_base_pricing_offset_nad - off.market.amm.hlp_funding_base_pricing_offset_nad;
        let half = i128::from(on.base_fee) * a / 2;
        assert!(on.base_fee > 0 && (moved - half).abs() < a, "{label}: step {moved} vs half the base fee {half}");
        assert_eq!(on.market.amm.last_trade_price_e18, spot_e18(&on.market), "{label}: recorded end");
        assert_eq!(on.market.risk.cached_spot_base_price_e18, spot_e18(&on.market), "{label}: risk spot");
        on.market.assert_market_invariants().unwrap();
    };
    // Open: base debt, quote collateral.
    let open = |off: bool| {
        refill_off(off, || {
            let mut t = m.clone();
            let mut position = empty_position();
            let margin = 40_000_u64;
            let prepared = prepare_leverage(&mut t, MarketAsset::Base, 2 * margin, slot, SwapCashPolicy::Borrow { asset: MarketAsset::Base, amount: margin });
            let quote = prepared.leverage_quote();
            let receipt = t
                .open_leverage(&mut position, Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::default(), 0, MarketAsset::Base, margin, 20_000, quote.amount_out, prepared, full_fee_credit(&quote), 0, slot, 255, 0, ProtocolAuctionSplit::default(), LeverageCollateralFee::default())
                .unwrap();
            LeverageRun { market: t, reported: receipt.closeout_value, base_fee: quote.fee_breakdown.base_fee_debit }
        })
    };
    check("open", open(false), open(true));
    // Margin-only increase: the spot cash policy, still a leverage trade.
    let increase = |off: bool| {
        refill_off(off, || {
            let mut t = m.clone();
            let mut position = seeded_position(&mut t, MarketAsset::Base, 20_000, 60_000);
            next_slot_principal(&mut t);
            t.refresh_risk_at_slot(slot).unwrap();
            let prepared = prepare_leverage(&mut t, MarketAsset::Base, 10_000, slot, SwapCashPolicy::Spot);
            let quote = prepared.leverage_quote();
            let receipt = t
                .increase_leverage(&mut position, 0, 10_000, quote.amount_out, prepared, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
                .unwrap();
            LeverageRun { market: t, reported: receipt.closeout_value, base_fee: quote.fee_breakdown.base_fee_debit }
        })
    };
    check("margin-only increase", increase(false), increase(true));
    // Decrease: quote debt, base collateral. The largest debt the
    // maintenance check accepts with the refill off is accepted with it on.
    let collateral = 200_000_u64;
    let debit = 40_000_u64;
    let decrease = |debt: u64, off: bool| -> std::result::Result<LeverageRun, String> {
        refill_off(off, || {
            let mut t = m.clone();
            let mut position = seeded_position(&mut t, MarketAsset::Quote, debt, collateral);
            next_slot_principal(&mut t);
            t.refresh_risk_at_slot(slot).unwrap();
            let mut prepared = prepare_leverage(
                &mut t,
                MarketAsset::Base,
                debit,
                slot,
                SwapCashPolicy::Decrease { debt_asset: MarketAsset::Quote, debt_shares: position.debt_shares, debt_principal: position.debt_principal },
            );
            let quote = prepared.leverage_quote();
            let receipt = t
                .decrease_leverage(&mut position, debit, 0, u64::MAX, &mut prepared, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
                .map_err(|e| format!("{e:?}"))?;
            Ok(LeverageRun { market: t, reported: receipt.closeout_value, base_fee: quote.fee_breakdown.base_fee_debit })
        })
    };
    let edge = |off: bool| {
        let (mut lo, mut hi) = (10_000_u64, collateral);
        assert!(decrease(lo, off).is_ok());
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if decrease(mid, off).is_ok() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };
    let edge_off = edge(true);
    assert_eq!(edge(false), edge_off, "the step moved the maintenance edge");
    check("decrease at the maintenance edge", decrease(edge_off, false).unwrap(), decrease(edge_off, true).unwrap());
    // Partial and full close: quote debt, base collateral sold for quote.
    let close = |close_bps: u16, off: bool| {
        refill_off(off, || {
            let mut t = m.clone();
            let mut position = seeded_position(&mut t, MarketAsset::Quote, 50_000, 120_000);
            next_slot_principal(&mut t);
            t.refresh_risk_at_slot(slot).unwrap();
            let slice = t.leverage_close_slice(&position, close_bps).unwrap();
            let prepared = prepare_leverage(
                &mut t,
                MarketAsset::Base,
                slice.collateral_amount,
                slot,
                SwapCashPolicy::Close {
                    debt_asset: MarketAsset::Quote,
                    debt_shares: position.debt_shares,
                    debt_principal: position.debt_principal,
                    shares_to_burn: slice.debt_shares,
                    full: slice.collateral_amount == position.collateral_amount,
                },
            );
            let quote = prepared.leverage_quote();
            let receipt = if close_bps == BPS_DENOMINATOR {
                t.close_leverage(&mut position, 0, prepared, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), slot, LeverageCollateralFee::default())
            } else {
                t.partial_close_leverage(&mut position, close_bps, 0, prepared, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
            }
            .unwrap();
            LeverageRun { market: t, reported: receipt.residual.max(receipt.remaining_closeout_value), base_fee: quote.fee_breakdown.base_fee_debit }
        })
    };
    check("partial close", close(5_000, false), close(5_000, true));
    check("full close", close(BPS_DENOMINATOR, false), close(BPS_DENOMINATOR, true));
}

/// With a remainder on both sides, both trade directions and a leverage
/// trade, each paying its fee in its input with a 20% protocol share: the
/// step is half the base fee, capped at the LPs' share of it; inventory is
/// the same with the step and without (the step only prices it), and the
/// priced point differs from the refill-off one by exactly the step on the
/// fee asset's axis, with the curve fitted at that point; what the next
/// trader gains stays within the step's slice; and the step never costs LPs
/// more than the LP fee they keep as claimable fees.
#[test]
fn the_step_never_double_counts_a_fee() {
    let (m, slot) = mid(Regime::Sdk, Scenario::BothSides).unwrap();
    let (pb, pq) = priced(&m);
    for (asset_in, amount) in [(MarketAsset::Base, pb / 2), (MarketAsset::Quote, pq / 2)] {
        let label = format!("{asset_in:?}");
        let amount = u64::try_from(amount).unwrap();
        let run = |off: bool| {
            refill_off(off, || {
                let mut t = m.clone();
                let (out, fee) = swap_with(&mut t, asset_in, amount, slot, 2_000).unwrap();
                (t, out, fee)
            })
        };
        let ((on, out_on, fee), (off, out_off, _)) = (run(false), run(true));
        assert_eq!(out_on, out_off, "{label}: the step changed the swap's own output");
        let fee_asset = MarketAsset::try_from_code(fee.fee_asset).unwrap();
        let a = atom(&m, fee_asset);
        reconcile(&label, &on, &off, fee_asset, funded_step(&m, &fee), a);
        let slice = remainder_value(&off).saturating_sub(remainder_value(&on)) as i128;
        let cost = arbitrage(&mut on.clone(), slot) - arbitrage(&mut off.clone(), slot);
        assert!(cost <= slice + 4, "{label}: next trader gained {cost} over the slice {slice}");
        let kept = i128::from(kept_lp_fee(fee.base_fee_debit, fee.protocol_fee_bps));
        assert!(cost <= kept + 4, "{label}: the step cost LPs {cost}, more than the fee they keep {kept}");
    }
    // A leverage open paying its fee in base.
    let open = |off: bool| {
        refill_off(off, || {
            let mut t = m.clone();
            let mut position = empty_position();
            let margin = 40_000_u64;
            let prepared = prepare_leverage(&mut t, MarketAsset::Base, 2 * margin, slot, SwapCashPolicy::Borrow { asset: MarketAsset::Base, amount: margin });
            let quote = prepared.leverage_quote();
            t.open_leverage(&mut position, Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::default(), 0, MarketAsset::Base, margin, 20_000, quote.amount_out, prepared, full_fee_credit(&quote), 0, slot, 255, 0, ProtocolAuctionSplit::default(), LeverageCollateralFee::default())
                .unwrap();
            (t, quote.fee_breakdown)
        })
    };
    let ((on, fee), (off, _)) = (open(false), open(true));
    let fee_asset = MarketAsset::try_from_code(fee.fee_asset).unwrap();
    let a = atom(&m, fee_asset);
    reconcile("open", &on, &off, fee_asset, funded_step(&m, &fee), a);
}

/// The step moved exactly `expected` (within an atom) of `fee_asset` from
/// its remainder into the priced point and nothing else: inventory equal,
/// the priced point larger by the step on that axis only, the other axis'
/// remainder untouched, and the stored curve the one fitted at the point.
/// An `expected` of zero means no step: nothing moved.
fn reconcile(label: &str, on: &Market, off: &Market, fee_asset: MarketAsset, expected: i128, a: i128) {
    let (inv_on, inv_off) = (on.ordinary_inventory_point_nad().unwrap(), off.ordinary_inventory_point_nad().unwrap());
    assert_eq!(inv_on, inv_off, "{label}: the step changed inventory");
    let (p_on, p_off) = (on.ordinary_curve_point_nad().unwrap(), off.ordinary_curve_point_nad().unwrap());
    if expected == 0 {
        assert_eq!((p_on, offsets(on), on.amm.concentrated_curve_cache), (p_off, offsets(off), off.amm.concentrated_curve_cache), "{label}: no step was funded, yet one moved");
        return;
    }
    let (axis_on, axis_off, other_on, other_off, rem_on, rem_off) = match fee_asset {
        MarketAsset::Base => (p_on.base_reserve, p_off.base_reserve, p_on.quote_reserve, p_off.quote_reserve, on.amm.hlp_funding_quote_pricing_offset_nad, off.amm.hlp_funding_quote_pricing_offset_nad),
        MarketAsset::Quote => (p_on.quote_reserve, p_off.quote_reserve, p_on.base_reserve, p_off.base_reserve, on.amm.hlp_funding_base_pricing_offset_nad, off.amm.hlp_funding_base_pricing_offset_nad),
    };
    let moved = axis_on as i128 - axis_off as i128;
    assert!(expected > 0 && (moved - expected).abs() < a, "{label}: priced point grew {moved} vs the step {expected}");
    assert_eq!(other_on, other_off, "{label}: the other axis moved");
    assert_eq!(rem_on, rem_off, "{label}: the other remainder moved");
    let fitted = crate::transitions::amm::prepare_concentrated_cache_at_point(
        p_on.base_reserve,
        p_on.quote_reserve,
        on.current_curve_center_price_e18().unwrap(),
        on.config.amm.concentrated_curve_parameters().unwrap(),
    )
    .unwrap();
    assert_eq!(on.amm.concentrated_curve_cache, fitted, "{label}: the curve is not the one fitted at the priced point");
    on.assert_market_invariants().unwrap();
}

// ---------------------------------------------------------------------------
// The refill completes, and only with trading.
// ---------------------------------------------------------------------------

/// With trading the whole remainder returns: 196k base on a 100 bps pool,
/// base sellers and arbitrage back to 1.0 each slot. The refill's own cost to
/// LPs (arbitrage with it less without it, same flow) is a small share of
/// what was idle.
#[test]
fn depth_refill_returns_the_remainder_with_trading() {
    let m = small_loss_pool(100);
    let idle = remainder_value(&m);
    assert!(idle > 150_000, "remainder {idle}");
    let (on, taken_on, slots) = refill_off(false, || {
        let mut t = m.clone();
        let mut taken = 0_i128;
        let mut slots = 0;
        for k in 1..=2_000_u64 {
            taken += flow_slot(&mut t, 200_000, SLOT + k);
            slots = k;
            if remainder_value(&t) <= 2 {
                break;
            }
        }
        (t, taken, slots)
    });
    // Swaps refit the remainder to their endpoints under an atom, so up to
    // an atom per side can be left.
    assert!(remainder_value(&on) <= 2, "remainder {} left after {slots} slots", remainder_value(&on));
    let taken_off = refill_off(true, || {
        let mut t = m.clone();
        (1..=slots).map(|k| flow_slot(&mut t, 200_000, SLOT + k)).sum::<i128>()
    });
    let cost = taken_on - taken_off;
    assert!(cost * 100 < idle as i128, "refill cost {cost} of {idle}");
    on.assert_market_invariants().unwrap();
}

/// Without trades the refill takes no step, so spot, the risk EMA and the
/// liquidation value of collateral do not move, however many slots anyone
/// makes active.
#[test]
fn the_refill_moves_nothing_without_trading() {
    let (m, _) = after_loss(Regime::Sdk, Scenario::OneSide).unwrap();
    let mut t = m.clone();
    t.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    t.refresh_risk_at_slot(SLOT).unwrap();
    let (o0, s0) = (offsets(&t), spot_e18(&t));
    let v0 = t.linear_liquidation_collateral_value_nad(MarketAsset::Base, 1_000_000, &t.risk).unwrap();
    for k in 1..=1_500 {
        touch(&mut t, SLOT + k);
        t.refresh_risk_at_slot(SLOT + k).unwrap();
    }
    assert_eq!(offsets(&t), o0);
    assert_eq!(spot_e18(&t), s0);
    assert_eq!(t.linear_liquidation_collateral_value_nad(MarketAsset::Base, 1_000_000, &t.risk).unwrap(), v0);
}

/// Binding a moving oracle report before every operation (which observes the
/// slot) does not stop the refill: it is funded by swaps, not by slots.
#[test]
fn a_moving_oracle_report_does_not_stop_the_refill() {
    let (m, mut feed, mut report) = oracle_market_after_loss();
    let mut t = m.clone();
    let start = remainder_value(&t);
    let mut steps = 0;
    for k in 0..200_u64 {
        let slot = SLOT + 2 + k;
        let price = if k % 2 == 0 { NAD + NAD / 1_000_000 } else { NAD };
        bind_report(&mut t, &mut feed, &mut report, price, slot);
        let before = offsets(&t);
        swap_at(&mut t, MarketAsset::Base, 2_000, slot).unwrap();
        steps += u64::from(offsets(&t).0 > before.0 + atom(&t, MarketAsset::Base));
        arbitrage(&mut t, slot);
    }
    assert_eq!(steps, 200, "steps {steps} of 200");
    assert!(remainder_value(&t) < start);
}

/// A market with no swap fee keeps its remainder idle: no fee, no step.
#[test]
fn a_market_without_a_swap_fee_keeps_its_remainder() {
    let (mut m, _) = after_loss(Regime::Cpmm0, Scenario::OneSide).unwrap();
    let start = offsets(&m);
    for k in 1..=20 {
        flow_slot(&mut m, 10_000, SLOT + k);
    }
    assert!((offsets(&m).0 - start.0).abs() < 20 * atom(&m, MarketAsset::Base), "{start:?} -> {:?}", offsets(&m));
}

/// A frozen vault's carve-out is not inventory the refill may price: with
/// trading the point ends exactly at the frozen-adjusted inventory.
#[test]
fn depth_refill_never_prices_a_frozen_carve_out() {
    let mut m = hlp_pool(1, 100_000, 100_000);
    m.config.swap_fee_bps = 300;
    let mut position = seeded_position(&mut m, MarketAsset::Quote, 100_000, 95_000);
    m.refresh_risk_at_slot(SLOT).unwrap();
    emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
    for k in 1..=2_000 {
        if swap_at(&mut m, MarketAsset::Base, 100_000, SLOT + k).is_none() {
            break;
        }
        let (point, inventory) = (m.ordinary_curve_point_nad().unwrap(), m.ordinary_inventory_point_nad().unwrap());
        assert!(point.base_reserve <= inventory.base_reserve && point.quote_reserve <= inventory.quote_reserve);
        // Judged on the trade that refills: the one back can leave an atom of
        // its own output rounding.
        if remainder_atoms(&m, MarketAsset::Base) == 0 {
            return;
        }
        arbitrage(&mut m, SLOT + k);
    }
    panic!("{} atoms never refilled", remainder_atoms(&m, MarketAsset::Base));
}

/// Settle resumes a rescued vault with the equity judged at its quote, so a
/// loss booked while its session is open would leave the vault's part to the
/// other LPs. The write-off is refused until the session is settled, and the
/// session cannot outlive its transaction.
#[test]
fn a_write_off_waits_for_an_open_flash_rescue() {
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = hlp_pool(1, 100_000, 100_000);
        let mut position = seeded_position(&mut m, MarketAsset::Quote, 100_000, 95_000);
        m.refresh_risk_at_slot(SLOT).unwrap();
        let fee = LeverageCollateralFee::default();
        // The funding a rescue needs: a gap past what rounding leaves.
        assert!(m.price_hlp_flash_recovery(target, fee, fee).is_err());
        let borrowed = target.opposite();
        let index = match borrowed {
            MarketAsset::Base => &mut m.debt.base_borrow_index_nad,
            MarketAsset::Quote => &mut m.debt.quote_borrow_index_nad,
        };
        *index += *index / 1_000;
        m.recognize_accrued_interest(borrowed).unwrap();
        let (quote, resumed) = m.price_hlp_flash_recovery(target, fee, fee).unwrap();
        m.begin_hlp_flash_recovery(quote).unwrap();
        let refused = error!(ErrorCode::LiquidationSessionActive);
        assert_eq!(emergency(&mut m.clone(), &mut position.clone(), MarketAsset::Quote).unwrap_err(), refused);
        assert_eq!(m.clone().settle_public_debt(MarketAsset::Quote, 0, 0, 10).unwrap_err(), refused);
        // A trade in the session, which can round interest by an atom, runs.
        swap_at(&mut m, MarketAsset::Base, 1_000, SLOT).unwrap();
        m.settle_hlp_flash_recovery(quote, resumed, SLOT).unwrap();
        emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
        m.assert_market_invariants().unwrap();
    }
}

/// With hLP vaults on either side the refill completes with trading, the
/// invariants hold after every trade, and swaps and LP and vault exits run
/// after it.
#[test]
fn depth_refill_with_hlp_vaults() {
    for amplification in [1_u64, 4] {
        for (base_hlp, quote_hlp) in [(100_000_u64, 100_000_u64), (0, 300_000), (300_000, 0)] {
            let label = format!("amp {amplification} hlp ({base_hlp},{quote_hlp})");
            let mut m = hlp_pool(amplification, base_hlp, quote_hlp);
            m.config.swap_fee_bps = 300;
            let mut position = seeded_position(&mut m, MarketAsset::Quote, 100_000, 95_000);
            m.refresh_risk_at_slot(SLOT).unwrap();
            emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
            assert!(remainder_value(&m) > 0, "{label}");
            let mut slot = SLOT;
            for _ in 0..2_000 {
                slot += 1;
                flow_slot(&mut m, 100_000, slot);
                m.assert_market_invariants().unwrap_or_else(|e| panic!("{label} slot {slot}: {e:?}"));
                if remainder_value(&m) <= 2 {
                    break;
                }
            }
            assert!(remainder_value(&m) <= 2, "{label}: remainder {} left", remainder_value(&m));
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let mut t = m.clone();
                assert!(swap_at(&mut t, asset_in, 10_000, slot + 1).is_some(), "{label}: {asset_in:?} in");
            }
            let ordinary = m.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY - m.base_hlp_vault.srlp_shares - m.quote_hlp_vault.srlp_shares;
            let mut t = m.clone();
            t.remove_liquidity(ordinary / 2).unwrap_or_else(|e| panic!("{label}: LP exit {e:?}"));
            t.finalize_amm_transition_and_observe_risk(slot).unwrap();
            for (target, supply) in [(MarketAsset::Base, m.base_hlp_vault.hlp_supply), (MarketAsset::Quote, m.quote_hlp_vault.hlp_supply)] {
                if supply > 0 {
                    let mut t = m.clone();
                    t.withdraw_single_sided(target, supply / 2).unwrap_or_else(|e| panic!("{label}: {target:?} hLP exit {e:?}"));
                    t.finalize_amm_transition_and_observe_risk(slot).unwrap();
                }
            }
        }
    }
}

/// New write-offs mid-refill and LP flows need no refill state: a second
/// write-off combines with what is left, a deposit and an exit scale the
/// remainder with the priced point, and trading then finishes the refill.
#[test]
fn depth_refill_survives_write_offs_and_lp_flows_mid_refill() {
    let mut m = small_loss_pool(300);
    let idle0 = remainder_value(&m);
    let mut slot = SLOT;
    for _ in 0..20 {
        slot += 1;
        flow_slot(&mut m, 50_000, slot);
    }
    assert!(remainder_value(&m) < idle0 && remainder_value(&m) > 0);
    next_slot_principal(&mut m);
    let mut position = seeded_position(&mut m, MarketAsset::Base, 50_000, 48_000);
    m.refresh_risk_at_slot(slot).unwrap();
    let s0 = spot_e18(&m);
    emergency_at(&mut m, &mut position, MarketAsset::Base, slot).unwrap();
    assert!(same_spot(s0, spot_e18(&m)), "the write-off moved spot");
    assert!(remainder_atoms(&m, MarketAsset::Quote) > 40_000, "quote remainder {}", remainder_atoms(&m, MarketAsset::Quote));
    let ratio = |m: &Market| remainder_atoms(m, MarketAsset::Quote) as f64 / priced(m).1 as f64;
    let r0 = ratio(&m);
    m.add_liquidity(200_000, 200_000).unwrap();
    m.finalize_amm_transition_and_observe_risk(slot).unwrap();
    assert!((ratio(&m) - r0).abs() < 1e-5, "deposit: {r0} -> {}", ratio(&m));
    let shares = (m.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY) / 4;
    m.remove_liquidity(shares).unwrap();
    m.finalize_amm_transition_and_observe_risk(slot).unwrap();
    assert!((ratio(&m) - r0).abs() < 1e-5, "exit: {r0} -> {}", ratio(&m));
    // Both remainders refill from flow both ways.
    for _ in 0..5_000 {
        slot += 1;
        swap_at(&mut m, MarketAsset::Base, 100_000, slot);
        swap_at(&mut m, MarketAsset::Quote, 100_000, slot);
        arbitrage(&mut m, slot);
        if remainder_value(&m) <= 2 {
            break;
        }
    }
    assert!(remainder_value(&m) <= 2, "remainder {}", remainder_value(&m));
    m.assert_market_invariants().unwrap();
}

/// Toggle proof: with the program's step switched off every regression that
/// needs it fails. The two absence tests (no trade, no fee) pass either way:
/// they assert that no step is taken; so does the oracle-ceiling bound, which
/// asserts that steps never lift the ceiling past its level before the loss
/// (proven by raising without the record).
#[test]
fn depth_refill_toggle_proofs() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let tests: [(&str, fn()); 17] = [
        ("oracle ceiling given back", an_oracle_market_refill_gives_back_what_the_loss_took_from_its_ceiling),
        ("half the swap fee", depth_refill_is_half_the_swap_base_fee),
        ("slice bound", a_step_never_adds_more_than_its_slice),
        ("random sequences", random_trade_sequences_never_beat_the_deployed_total),
        ("held pushes", a_push_held_any_number_of_slots_never_pays),
        ("round trips at a held push", a_held_push_with_round_trips_never_pays),
        ("LP fee cover", a_step_never_costs_lps_more_than_their_fee),
        ("surcharges fund nothing", dynamic_surcharges_fund_no_step),
        ("launch premium funds nothing", a_launch_premium_funds_no_step),
        ("records the stepped curve", a_stepping_swap_records_the_curve_the_step_left),
        ("leverage steps after its checks", leverage_trades_step_after_their_checks),
        ("no double count", the_step_never_double_counts_a_fee),
        ("returns the remainder", depth_refill_returns_the_remainder_with_trading),
        ("moving oracle report", a_moving_oracle_report_does_not_stop_the_refill),
        ("frozen carve-out", depth_refill_never_prices_a_frozen_carve_out),
        ("hLP vaults", depth_refill_with_hlp_vaults),
        ("write-offs and flows", depth_refill_survives_write_offs_and_lp_flows_mid_refill),
    ];
    let mut passed_off = Vec::new();
    for (name, test) in tests {
        if refill_off(true, || std::panic::catch_unwind(test)).is_ok() {
            passed_off.push(name);
        }
    }
    std::panic::set_hook(hook);
    assert!(passed_off.is_empty(), "passed with the refill off: {passed_off:?}");
}

// ---------------------------------------------------------------------------
// Oracle markets: the refill restores executable depth, and risk depth up to
// what losses took.
// ---------------------------------------------------------------------------

/// Guided at 0.999, 300 bps, no dynamic fees, a production-valid (shortest)
/// depth EMA half-life, after a 100k quote-debt write-off: the market, its
/// native depth before the loss and right after it.
fn guided_after_loss() -> (Market, u128, u128) {
    let mut m = guided_pool();
    let native0 = depth(&m);
    let mut position = seeded_position(&mut m, MarketAsset::Quote, 100_000, 95_000);
    m.refresh_risk_at_slot(SLOT).unwrap();
    emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
    let native_loss = depth(&m);
    (m, native0, native_loss)
}

fn guided_pool() -> Market {
    let mut m = pool(Pool::Guided(9_990));
    m.config.swap_fee_bps = 300;
    m.config.curve_depth_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    m.config.amm.divergence_fee_coefficient_nad = 0;
    m.config.amm.volatility_fee_coefficient_nad = 0;
    m
}

/// Balanced two-way flow (a base and a quote seller of 50k each slot) from
/// the slot after `from` until the remainder is gone or 5,000 slots pass.
/// Returns the last slot.
fn balanced_flow(m: &mut Market, from: u64) -> u64 {
    let mut slot = from;
    for _ in 0..5_000 {
        slot += 1;
        swap_at(m, MarketAsset::Base, 50_000, slot).unwrap();
        swap_at(m, MarketAsset::Quote, 50_000, slot).unwrap();
        if remainder_value(m) <= 2 {
            break;
        }
    }
    slot
}

/// The oracle's recognized-depth ceiling and the supply it is held at.
fn ceiling(m: &Market) -> (u128, u64) {
    (m.oracle.recognized_tail_liquidity, m.oracle.recognized_ordinary_supply)
}

/// After a write-off on an oracle-guided market the loss record holds what
/// the loss took from the ceiling. Trading refills the remainder, executable
/// depth comes back (native depth from 0.899 to about 0.991 of the start),
/// and each step gives the ceiling back the tail it returned out of that
/// record: the ceiling rises toward its level before the loss and never past
/// it, and the depth risk reads take rises with it. With the refill off the
/// ceiling and the record stay where the loss left them.
#[test]
fn an_oracle_market_refill_gives_back_what_the_loss_took_from_its_ceiling() {
    let before = ceiling(&guided_pool());
    let (m, native0, native_loss) = guided_after_loss();
    let after_loss = ceiling(&m);
    assert_eq!(after_loss.1, before.1);
    assert!(after_loss.0 < before.0, "the loss kept the ceiling at {}", after_loss.0);
    assert_eq!(m.oracle_ceiling_loss, before.0 - after_loss.0, "the loss record");
    let mut on = m.clone();
    balanced_flow(&mut on, SLOT);
    assert!(remainder_value(&on) <= 2, "remainder {} left", remainder_value(&on));
    let mut off = m.clone();
    refill_off(true, || balanced_flow(&mut off, SLOT));
    let (native_on, native_off) = (depth(&on), depth(&off));
    assert!(native_on - native_loss > (native0 - native_loss) / 2, "native depth {native_loss} -> {native_on} of {native0}");
    assert!(native_on > native_off, "native depth {native_on} vs {native_off} without the refill");
    let raised = ceiling(&on);
    assert_eq!(raised.1, before.1);
    assert!(raised.0 > after_loss.0 && raised.0 <= before.0, "ceiling {} -> {} of {}", after_loss.0, raised.0, before.0);
    assert_eq!(raised.0 + on.oracle_ceiling_loss, before.0, "every raise came out of the record");
    assert_eq!(ceiling(&off), after_loss, "flow moved the ceiling");
    assert_eq!(off.oracle_ceiling_loss, m.oracle_ceiling_loss);
    let (recognized_on, recognized_off) = (on.recognized_oracle_depth(native_on).unwrap(), off.recognized_oracle_depth(native_off).unwrap());
    assert!(recognized_on > recognized_off, "risk depth with the refill {recognized_on} vs without {recognized_off}");
    assert!(recognized_on <= native_on);
}

/// Refill steps never lift the ceiling past its level before the loss,
/// wherever they land: pushes both ways, each funding a step at its pushed
/// point and then unwound to the oracle price; then a 30% push held while
/// balanced flow lands every step at the displaced point (where a unit of
/// base adds the most native tail), unwound at the end. After every trade
/// the ceiling plus the loss record is the ceiling before the loss, and no
/// read passes the live depth; with the refill off the ceiling stays where
/// the loss left it.
#[test]
fn refill_steps_never_lift_the_oracle_ceiling_past_its_level_before_the_loss() {
    let before = ceiling(&guided_pool());
    let run = |off: bool| {
        refill_off(off, || {
            let (mut m, _, _) = guided_after_loss();
            let after_loss = ceiling(&m);
            let remainder = remainder_value(&m);
            let check = |m: &Market| {
                let now = ceiling(m);
                if off {
                    assert_eq!(now, after_loss, "refill off: the ceiling moved");
                } else {
                    assert_eq!(now.1, before.1);
                    assert!(now.0 <= before.0, "ceiling {} past {}", now.0, before.0);
                    assert_eq!(now.0 + m.oracle_ceiling_loss, before.0, "a raise outside the record");
                }
                assert!(m.recognized_oracle_depth(depth(m)).unwrap() <= depth(m));
            };
            let mut slot = SLOT;
            for push in [10_u64, 100, 300, 1_000] {
                for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                    slot += 1;
                    let reserve = u64::try_from(if asset_in == MarketAsset::Base { priced(&m).0 } else { priced(&m).1 }).unwrap();
                    if swap_at(&mut m, asset_in, reserve * push / 100, slot).is_some() {
                        check(&m);
                        arbitrage(&mut m, slot);
                    }
                    check(&m);
                }
            }
            slot += 1;
            let held = u64::try_from(priced(&m).0 * 30 / 100).unwrap();
            let bought = swap_at(&mut m, MarketAsset::Quote, held, slot).unwrap();
            check(&m);
            for _ in 0..5_000 {
                slot += 1;
                let _ = swap_at(&mut m, MarketAsset::Base, 50_000, slot);
                let _ = swap_at(&mut m, MarketAsset::Quote, 50_000, slot);
                check(&m);
                if remainder_value(&m) <= 2 {
                    break;
                }
            }
            swap_at(&mut m, MarketAsset::Base, bought, slot + 1).unwrap();
            check(&m);
            (remainder, remainder_value(&m))
        })
    };
    let ((remainder, left), _) = (run(false), run(true));
    assert!(left <= 2, "remainder {remainder} -> {left}");
}

/// The loss record scales with the ordinary supply, as the ceiling does: a
/// deposit after a loss grows both by its shares.
#[test]
fn the_ceiling_loss_record_scales_with_the_supply() {
    let (mut m, _, _) = guided_after_loss();
    let (record, (tail, supply)) = (m.oracle_ceiling_loss, ceiling(&m));
    assert!(record > 0);
    m.add_liquidity(200_000, 200_000).unwrap();
    m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
    let (scaled_tail, scaled_supply) = ceiling(&m);
    assert!(scaled_supply > supply);
    let scale = |v: u128| crate::math::mul_div_u128(v, scaled_supply as u128, supply as u128).unwrap();
    assert_eq!(scaled_tail, scale(tail));
    assert_eq!(m.oracle_ceiling_loss, scale(record));
}

/// Borrow and leverage capacity on an oracle market comes back with the
/// refill, as far as the loss took it: the curve depth the risk snapshot
/// holds, which borrowing and leverage admission read, ends higher with the
/// refill on than off; the depth EMA follows each run's depth and settles on
/// it. A deposit raises both, in either run (by its own shares: the two
/// runs' different trade histories mint slightly different amounts).
#[test]
fn oracle_capacity_recovers_through_the_refill_and_deposits() {
    let (m, _, _) = guided_after_loss();
    let run = |off: bool| {
        refill_off(off, || {
            let mut t = m.clone();
            t.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
            let ema_start = t.risk.curve_depth_ema_nad;
            let slot = balanced_flow(&mut t, SLOT);
            // Let the depth EMA settle.
            let later = slot + 1_000_000;
            touch(&mut t, later);
            t.refresh_risk_at_slot(later).unwrap();
            next_slot_principal(&mut t);
            let settled = (t.risk.observed_curve_depth_nad, ema_start, t.risk.curve_depth_ema_nad);
            t.add_liquidity(200_000, 200_000).unwrap();
            t.finalize_amm_transition_and_observe_risk(later).unwrap();
            let deposited = later + 1_000_000;
            touch(&mut t, deposited);
            t.refresh_risk_at_slot(deposited).unwrap();
            (settled, (t.risk.observed_curve_depth_nad, t.risk.curve_depth_ema_nad))
        })
    };
    let ((on, on_deposit), (off, off_deposit)) = (run(false), run(true));
    let close = |a: u128, b: u128| a.abs_diff(b) * 10_000 <= b;
    assert!(on.0 > off.0, "observed depth with the refill {} vs without {}", on.0, off.0);
    assert!(on.1 > on.0 && close(on.2, on.0) && close(off.2, off.0), "depth EMA {on:?} / {off:?}");
    assert!(on_deposit.0 > on.0 && on_deposit.1 > on.2, "a deposit {on_deposit:?} vs {on:?}");
    assert!(off_deposit.0 > off.0 && off_deposit.1 > off.2, "a deposit without the refill {off_deposit:?} vs {off:?}");
}

// ---------------------------------------------------------------------------
// Regime matrix: one table of markets and trades, each row labelled.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Curve {
    Cpmm,
    FourX,
    X500,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Vaults {
    Off,
    On,
    /// Vaults on, the base vault frozen after the loss.
    Frozen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trade {
    /// A spot swap selling the remainder's token.
    SpotIn,
    /// A spot swap selling the other token.
    SpotOut,
    Open,
    /// Margin-only increase (spot cash policy, still a leverage trade).
    Increase,
    Decrease,
    PartialClose,
    FullClose,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    curve: Curve,
    dynamic_fees: bool,
    lambda_bps: u16,
    protocol_bps: u16,
    vaults: Vaults,
    /// The token left idle by the write-off.
    remainder: MarketAsset,
    decimals: (u8, u8),
    /// Tokens on each side.
    tokens: u64,
    trade: Trade,
}

impl Row {
    fn label(&self) -> String {
        format!(
            "{:?} dyn {} λ {} protocol {} vaults {:?} remainder {:?} decimals {}/{} tokens {} {:?}",
            self.curve,
            self.dynamic_fees,
            self.lambda_bps,
            self.protocol_bps,
            self.vaults,
            self.remainder,
            self.decimals.0,
            self.decimals.1,
            self.tokens,
            self.trade
        )
    }
}

/// The market a row describes, right after an honest write-off of 30% of the
/// debt side, which leaves `row.remainder` idle.
fn matrix_market(row: &Row) -> Option<Market> {
    let (bd, qd) = row.decimals;
    let mut m = test_market(row.tokens * 10_u64.pow(u32::from(bd)), row.tokens * 10_u64.pow(u32::from(qd)));
    m.base_side.asset_decimals = bd;
    m.quote_side.asset_decimals = qd;
    m.config.swap_fee_bps = 30;
    let amplification = match row.curve {
        Curve::Cpmm => 1,
        Curve::FourX => 4,
        Curve::X500 => 500,
    };
    if row.dynamic_fees {
        m.config.divergence_fee_share_cap_bps = 2_000;
        m.config.volatility_fee_share_cap_bps = 2_000;
    }
    m.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: if amplification >= 100 { 10 } else if amplification > 1 { 100 } else { 0 },
        fade_width_bps: if amplification >= 100 { 40 } else if amplification > 1 { 400 } else { 0 },
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        divergence_fee_coefficient_nad: if row.dynamic_fees { 10 * NAD } else { 0 },
        volatility_fee_coefficient_nad: if row.dynamic_fees { NAD / 10 } else { 0 },
        ..AmmConfig::default()
    };
    *m.amm = AmmState::default();
    m.risk = Risk::default();
    m.prepare_amm_for_swap(0).unwrap();
    m.refresh_risk().unwrap();
    m.synchronize_tranche_income();
    if row.lambda_bps > 0 {
        let price = spot_e18(&m);
        m.oracle.policy = OraclePolicy { lambda_bps: row.lambda_bps, adjustment_cap_nad: 2 * NAD, ..OraclePolicy::default() };
        m.oracle.runtime = RuntimePricing::bind(m.oracle.policy, OracleObservation { price_e18: price, ..OracleObservation::default() });
        m.checkpoint_oracle_risk_depth(false).unwrap();
        m.refresh_risk().unwrap();
    }
    if row.vaults != Vaults::Off {
        m.config.target_hlp_leverage_bps = 20_000;
        m.config.settlement_divergence_bps = 10_000;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let amount = m.curve_reserve(asset).unwrap() / 10;
            m.deposit_single_sided(asset, amount, 1).ok()?;
            m.finalize_amm_transition_and_observe_risk(0).ok()?;
        }
    }
    let debt_asset = row.remainder.opposite();
    let debt = m.curve_reserve(debt_asset).unwrap() * 3 / 10;
    let collateral = worth(&m, debt_asset, debt, row.remainder, 96);
    let mut position = seeded_position(&mut m, debt_asset, debt, collateral);
    m.refresh_risk_at_slot(SLOT).unwrap();
    emergency(&mut m, &mut position, debt_asset).ok()?;
    next_slot_principal(&mut m);
    if row.vaults == Vaults::Frozen {
        let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
        m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).ok()?;
    }
    m.refresh_risk_at_slot(SLOT + 1).unwrap();
    Some(m)
}

/// Atoms of `to` worth `percent`% of `amount` atoms of `from` at the market's
/// spot.
fn worth(m: &Market, from: MarketAsset, amount: u64, to: MarketAsset, percent: u128) -> u64 {
    let quote_nad = nad_value(m, from, u128::from(amount), spot_e18(m)) * percent / 100;
    let atom = m.normalize_amount(1, m.side(to).asset_decimals).unwrap();
    let to_nad = match to {
        MarketAsset::Quote => quote_nad,
        MarketAsset::Base => quote_nad * PRICE_SCALE / spot_e18(m),
    };
    u64::try_from(to_nad / atom).unwrap()
}

/// Value in quote nad of `atoms` of `asset` at a base price of `price_e18`
/// (quote nad per base nad).
fn nad_value(m: &Market, asset: MarketAsset, atoms: u128, price_e18: u128) -> u128 {
    let amount = m.normalize_amount(atoms, m.side(asset).asset_decimals).unwrap();
    match asset {
        MarketAsset::Quote => amount,
        MarketAsset::Base => amount * price_e18 / PRICE_SCALE,
    }
}

/// The best one-trade profit, in quote nad, against an outside price of
/// `price_e18`, taken in the direction the curve is off. Leaves `m` as it is.
fn best_trade_back(m: &Market, slot: u64, price_e18: u128) -> i128 {
    let spot = spot_e18(m);
    if spot == price_e18 {
        return 0;
    }
    let asset_in = if spot < price_e18 { MarketAsset::Quote } else { MarketAsset::Base };
    let cap = m.side(asset_in.opposite()).reserves.cash_reserve.max(1);
    let profit = |a: u64| -> i128 {
        let mut t = m.clone();
        refill_off(false, || swap_with(&mut t, asset_in, a, slot, 0)).map_or(i128::MIN, |(out, _)| {
            nad_value(m, asset_in.opposite(), u128::from(out), price_e18) as i128 - nad_value(m, asset_in, u128::from(a), price_e18) as i128
        })
    };
    let deviation = spot.abs_diff(price_e18) as f64 / price_e18 as f64;
    let input_reserve = match asset_in {
        MarketAsset::Base => priced(m).0,
        MarketAsset::Quote => priced(m).1,
    } as f64;
    let mut hi = ((input_reserve * deviation / 2.0) as u64).clamp(1, cap);
    while hi < cap && profit(hi.saturating_mul(2).min(cap)) > profit(hi) {
        hi = hi.saturating_mul(2).min(cap);
    }
    let (mut lo, mut hi) = (hi / 4, hi.saturating_mul(2).min(cap));
    while hi - lo > 2.max(lo / 4_000) {
        let a = lo + (hi - lo) / 3;
        let b = hi - (hi - lo) / 3;
        if profit(a) < profit(b) {
            lo = a;
        } else {
            hi = b;
        }
    }
    (lo..=hi).step_by(((hi - lo) / 8).max(1) as usize).map(profit).max().unwrap().max(0)
}

/// One row's trade on `m`: the market after it, what the trade itself
/// reports (output or the position's checked number) and its fee.
fn matrix_trade(m: &Market, row: &Row, slot: u64, off: bool) -> std::result::Result<(Market, u64, SwapFeeBreakdown), String> {
    refill_off(off, || {
        let mut t = m.clone();
        let pay = row.remainder;
        let reserve = |t: &Market, asset: MarketAsset| u64::try_from(t.curve_reserve(asset).unwrap()).unwrap();
        let fail = |e: anchor_lang::error::Error| format!("{e:?}");
        match row.trade {
            Trade::SpotIn | Trade::SpotOut => {
                let asset_in = if row.trade == Trade::SpotIn { pay } else { pay.opposite() };
                let (pb, pq) = priced(&t);
                let amount = (u64::try_from(if asset_in == MarketAsset::Base { pb } else { pq }).unwrap() / 5).max(1);
                let (out, fee) = swap_with(&mut t, asset_in, amount, slot, row.protocol_bps).ok_or("swap refused")?;
                Ok((t, out, fee))
            }
            Trade::Open => {
                let margin = (reserve(&t, pay) / 100).max(1);
                let mut position = empty_position();
                let prepared = prepare_leverage_with(&mut t, pay, 2 * margin, slot, SwapCashPolicy::Borrow { asset: pay, amount: margin }, row.protocol_bps);
                let quote = prepared.leverage_quote();
                let receipt = t
                    .open_leverage(&mut position, Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::default(), 0, pay, margin, 20_000, quote.amount_out, prepared, full_fee_credit(&quote), 0, slot, 255, row.protocol_bps, ProtocolAuctionSplit::default(), LeverageCollateralFee::default())
                    .map_err(fail)?;
                Ok((t, receipt.closeout_value, quote.fee_breakdown))
            }
            Trade::Increase => {
                let debt = (reserve(&t, pay) / 100).max(1);
                let collateral = worth(&t, pay, debt, pay.opposite(), 300);
                let mut position = seeded_position(&mut t, pay, debt, collateral);
                next_slot_principal(&mut t);
                t.refresh_risk_at_slot(slot).unwrap();
                let margin = (debt / 2).max(1);
                let prepared = prepare_leverage_with(&mut t, pay, margin, slot, SwapCashPolicy::Spot, row.protocol_bps);
                let quote = prepared.leverage_quote();
                let receipt = t
                    .increase_leverage(&mut position, 0, margin, quote.amount_out, prepared, full_fee_credit(&quote), row.protocol_bps, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
                    .map_err(fail)?;
                Ok((t, receipt.closeout_value, quote.fee_breakdown))
            }
            Trade::Decrease | Trade::PartialClose | Trade::FullClose => {
                let debt_asset = pay.opposite();
                let debt = (reserve(&t, debt_asset) / 100).max(1);
                let collateral = worth(&t, debt_asset, debt, pay, 300).max(5);
                let mut position = seeded_position(&mut t, debt_asset, debt, collateral);
                next_slot_principal(&mut t);
                t.refresh_risk_at_slot(slot).unwrap();
                if row.trade == Trade::Decrease {
                    let debit = (collateral / 5).max(1);
                    let mut prepared = prepare_leverage_with(&mut t, pay, debit, slot, SwapCashPolicy::Decrease { debt_asset, debt_shares: position.debt_shares, debt_principal: position.debt_principal }, row.protocol_bps);
                    let quote = prepared.leverage_quote();
                    let receipt = t
                        .decrease_leverage(&mut position, debit, 0, u64::MAX, &mut prepared, full_fee_credit(&quote), row.protocol_bps, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
                        .map_err(fail)?;
                    return Ok((t, receipt.closeout_value, quote.fee_breakdown));
                }
                let close_bps = if row.trade == Trade::PartialClose { 5_000 } else { BPS_DENOMINATOR };
                let slice = t.leverage_close_slice(&position, close_bps).map_err(fail)?;
                let prepared = prepare_leverage_with(&mut t, pay, slice.collateral_amount, slot, SwapCashPolicy::Close { debt_asset, debt_shares: position.debt_shares, debt_principal: position.debt_principal, shares_to_burn: slice.debt_shares, full: close_bps == BPS_DENOMINATOR }, row.protocol_bps);
                let quote = prepared.leverage_quote();
                let receipt = if close_bps == BPS_DENOMINATOR {
                    t.close_leverage(&mut position, 0, prepared, full_fee_credit(&quote), row.protocol_bps, ProtocolAuctionSplit::default(), slot, LeverageCollateralFee::default())
                } else {
                    t.partial_close_leverage(&mut position, close_bps, 0, prepared, full_fee_credit(&quote), row.protocol_bps, ProtocolAuctionSplit::default(), slot, 0, LeverageCollateralFee::default())
                }
                .map_err(fail)?;
                Ok((t, receipt.residual.max(receipt.remaining_closeout_value), quote.fee_breakdown))
            }
        }
    })
}

/// A leverage trade's swap at a protocol share, funding its step unless the
/// refill is off.
fn prepare_leverage_with(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64, policy: SwapCashPolicy, protocol_bps: u16) -> PreparedLeverageSwap {
    let mut prepared = SwapRequest { current_slot: slot, current_unix_timestamp: 0, asset_in, reserve_credit: amount, protocol_fee_bps: protocol_bps }
        .prepare_with_cash_policy(m, policy)
        .unwrap();
    prepared.funds_depth_refill = !REFILL_OFF.with(|o| o.get());
    prepared
}

/// What one row showed.
enum Outcome {
    /// The step it took (nad of the fee token) and what the next trader
    /// gained from it (quote nad).
    Ran { moved: i128, extra: i128 },
    /// The trade is refused with the refill off and on alike (the row's
    /// pool cannot carry it); the reason.
    Refused(String),
}

/// Run one row and check it: the trade reports the same with the refill on
/// and off; the step is exactly min(remainder, half the base fee, the LPs'
/// share) of the fee token's remainder, or nothing when the fee is paid in
/// the other token; inventory, the other remainder and the priced point
/// reconcile to the atom and the curve is the one fitted at the point; the
/// next trader gains no more than the step's slice, and no more than the
/// fee the LPs kept.
fn check_row(row: &Row) -> Outcome {
    let label = row.label();
    let Some(m) = matrix_market(row) else { return Outcome::Refused("loss setup refused".into()) };
    let slot = SLOT + 1;
    let price = spot_e18(&m);
    let (on, off) = (matrix_trade(&m, row, slot, false), matrix_trade(&m, row, slot, true));
    let ((on, reported_on, fee), (off, reported_off, _)) = match (on, off) {
        (Ok(on), Ok(off)) => (on, off),
        (Err(a), Err(b)) if a == b => return Outcome::Refused(a),
        (on, off) => panic!("{label}: the refill changed whether the trade runs: on {:?}, off {:?}", on.err(), off.err()),
    };
    assert_eq!(reported_on, reported_off, "{label}: the step reached the trade's own result");
    let fee_asset = MarketAsset::try_from_code(fee.fee_asset).unwrap();
    let offset = |m: &Market, asset: MarketAsset| match asset {
        MarketAsset::Base => m.amm.hlp_funding_base_pricing_offset_nad,
        MarketAsset::Quote => m.amm.hlp_funding_quote_pricing_offset_nad,
    };
    let decimals = m.side(fee_asset).asset_decimals;
    let lp_fee = kept_lp_fee(fee.base_fee_debit, row.protocol_bps);
    let funded = (m.normalize_amount(u128::from(fee.base_fee_debit), decimals).unwrap() / 2).min(m.normalize_amount(u128::from(lp_fee), decimals).unwrap());
    let expected = i128::try_from(offset(&off, fee_asset).unsigned_abs().min(funded)).unwrap();
    let moved = offset(&on, fee_asset) - offset(&off, fee_asset);
    assert_eq!(moved, expected, "{label}: step");
    if fee_asset != row.remainder {
        assert_eq!(offset(&on, row.remainder), offset(&off, row.remainder), "{label}: an unfunded remainder moved");
    }
    assert_eq!(offset(&on, fee_asset.opposite()), offset(&off, fee_asset.opposite()), "{label}: the other remainder moved");
    assert_eq!(on.ordinary_inventory_point_nad().unwrap(), off.ordinary_inventory_point_nad().unwrap(), "{label}: inventory");
    let (p_on, p_off) = (on.ordinary_curve_point_nad().unwrap(), off.ordinary_curve_point_nad().unwrap());
    let grew = match fee_asset {
        MarketAsset::Base => (p_on.base_reserve as i128 - p_off.base_reserve as i128, p_on.quote_reserve as i128 - p_off.quote_reserve as i128),
        MarketAsset::Quote => (p_on.quote_reserve as i128 - p_off.quote_reserve as i128, p_on.base_reserve as i128 - p_off.base_reserve as i128),
    };
    assert_eq!(grew, (moved, 0), "{label}: priced point");
    if moved > 0 {
        let fitted = crate::transitions::amm::prepare_concentrated_cache_at_point(p_on.base_reserve, p_on.quote_reserve, on.current_curve_center_price_e18().unwrap(), on.config.amm.concentrated_curve_parameters().unwrap()).unwrap();
        assert_eq!(on.amm.concentrated_curve_cache, fitted, "{label}: curve");
    } else {
        assert_eq!(on.amm.concentrated_curve_cache, off.amm.concentrated_curve_cache, "{label}: curve without a step");
    }
    // On an oracle market a step gives the ceiling back the tail it added,
    // at most the loss record, which it draws down; elsewhere nothing moves.
    let raise = if on.oracle.policy.lambda_bps > 0 && off.oracle.recognized_ordinary_supply > 0 {
        on.amm.concentrated_curve_cache.tail_liquidity
            .saturating_sub(off.amm.concentrated_curve_cache.tail_liquidity)
            .min(off.oracle_ceiling_loss)
    } else {
        0
    };
    assert_eq!(ceiling(&on), (ceiling(&off).0 + raise, ceiling(&off).1), "{label}: the step moved the risk ceiling by more than it may");
    assert_eq!(on.oracle_ceiling_loss + raise, off.oracle_ceiling_loss, "{label}: loss record");
    on.assert_market_invariants().unwrap_or_else(|e| panic!("{label}: invariants {e:?}"));
    let extra = best_trade_back(&on, slot, price) - best_trade_back(&off, slot, price);
    let slice = (moved as u128) * match fee_asset {
        MarketAsset::Quote => 1,
        MarketAsset::Base => price,
    } / match fee_asset {
        MarketAsset::Quote => 1,
        MarketAsset::Base => PRICE_SCALE,
    };
    // The best-trade search stops within a few atoms of either token.
    let noise = 8 * (nad_value(&m, MarketAsset::Base, 1, price) + nad_value(&m, MarketAsset::Quote, 1, price)) as i128;
    if moved == 0 {
        assert_eq!(extra, 0, "{label}: no step, yet the next trade changed");
    }
    assert!(extra <= slice as i128 + noise, "{label}: next trader gained {extra} over the slice {slice}");
    let lp_fee_value = nad_value(&m, fee_asset, u128::from(lp_fee), price) as i128;
    assert!(extra <= lp_fee_value + noise, "{label}: the step cost LPs {extra}, more than the fee they keep {lp_fee_value}");
    Outcome::Ran { moved, extra }
}

/// The matrix: every trade on both remainder sides on the SDK default, then
/// each other regime varied one at a time across every trade and both
/// remainder sides.
fn matrix_rows() -> Vec<Row> {
    let base = Row {
        curve: Curve::Cpmm,
        dynamic_fees: false,
        lambda_bps: 0,
        protocol_bps: 2_000,
        vaults: Vaults::Off,
        remainder: MarketAsset::Base,
        decimals: (6, 6),
        tokens: 1_000_000,
        trade: Trade::SpotIn,
    };
    let trades = [Trade::SpotIn, Trade::SpotOut, Trade::Open, Trade::Increase, Trade::Decrease, Trade::PartialClose, Trade::FullClose];
    let variants = [
        base,
        Row { curve: Curve::FourX, ..base },
        Row { curve: Curve::X500, ..base },
        Row { dynamic_fees: true, ..base },
        Row { curve: Curve::FourX, dynamic_fees: true, ..base },
        Row { lambda_bps: 9_990, dynamic_fees: true, ..base },
        Row { lambda_bps: 9_990, curve: Curve::FourX, ..base },
        Row { protocol_bps: 0, ..base },
        Row { protocol_bps: MAX_PROTOCOL_SWAP_SHARE_BPS, ..base },
        Row { vaults: Vaults::On, ..base },
        Row { vaults: Vaults::Frozen, ..base },
        Row { vaults: Vaults::On, curve: Curve::FourX, ..base },
        Row { decimals: (6, 9), ..base },
        Row { decimals: (9, 6), ..base },
        Row { tokens: 100, ..base },
        Row { tokens: 1_000_000_000, ..base },
    ];
    let mut rows = Vec::new();
    for variant in variants {
        for remainder in [MarketAsset::Base, MarketAsset::Quote] {
            for trade in trades {
                rows.push(Row { remainder, trade, ..variant });
            }
        }
    }
    rows
}

/// Every row of the regime matrix holds the step size, the reconciliation,
/// the slice bound and the LP-fee cover. Steps are taken across the matrix,
/// in every trade kind; a row a pool cannot carry is refused alike with the
/// refill on and off, and few are.
#[test]
fn depth_refill_regime_matrix() {
    let rows = matrix_rows();
    let mut ran = 0;
    let mut refused = Vec::new();
    let mut stepped = std::collections::BTreeMap::<String, u32>::new();
    for row in &rows {
        match check_row(row) {
            Outcome::Ran { moved, .. } => {
                ran += 1;
                if moved > 0 {
                    *stepped.entry(format!("{:?}", row.trade)).or_default() += 1;
                }
            }
            Outcome::Refused(reason) => refused.push(format!("{}: {reason}", row.label())),
        }
    }
    assert!(refused.len() * 10 <= rows.len(), "{} of {} rows refused:\n{}", refused.len(), rows.len(), refused.join("\n"));
    for trade in ["SpotIn", "SpotOut", "Open", "Increase", "Decrease", "PartialClose", "FullClose"] {
        assert!(stepped.get(trade).copied().unwrap_or(0) > 0, "no {trade} row took a step: {stepped:?}");
    }
    println!("{ran} of {} rows ran; steps by trade {stepped:?}; refused {}", rows.len(), refused.len());
}

/// The matrix, one line per row (ignored; run with --ignored --nocapture).
#[test]
#[ignore]
fn depth_refill_measure_regime_matrix() {
    println!("row | step (nad of the fee token) | next trader's extra (quote nad)");
    for row in matrix_rows() {
        match check_row(&row) {
            Outcome::Ran { moved, extra } => println!("{} | {moved} | {extra}", row.label()),
            Outcome::Refused(reason) => println!("{} | refused: {reason}", row.label()),
        }
    }
}

// ---------------------------------------------------------------------------
// Oracle fixture: bind a report the way every instruction does before
// `update`.
// ---------------------------------------------------------------------------

struct OracleFeed {
    key: Pubkey,
    provider: Pubkey,
    lamports: u64,
    data: Vec<u8>,
}

fn oracle_market_after_loss() -> (Market, OracleFeed, crate::state::NormalizedOracleV1) {
    let (mut m, _) = after_loss(Regime::Guided, Scenario::OneSide).unwrap();
    m.base_side.asset_mint = Pubkey::new_unique();
    m.quote_side.asset_mint = Pubkey::new_unique();
    let provider = Pubkey::new_unique();
    let key = Pubkey::new_unique();
    m.oracle.policy = OraclePolicy {
        format: crate::state::NORMALIZED_ORACLE_V1,
        provider,
        base_account: key,
        base_feed_id: [7; 32],
        lambda_bps: 9_990,
        adjustment_cap_nad: 2 * NAD,
        max_age_seconds: 1_000_000,
        max_age_slots: 1_000_000,
        max_confidence_bps: 100,
        ..OraclePolicy::default()
    };
    let report = crate::state::NormalizedOracleV1 {
        magic: crate::state::NORMALIZED_ORACLE_MAGIC,
        feed_id: [7; 32],
        base_mint: m.base_side.asset_mint,
        quote_mint: m.quote_side.asset_mint,
        price_nad: NAD,
        confidence_nad: 0,
        publish_time: 0,
        publish_slot: 0,
        sequence: 0,
        status: 1,
    };
    let mut feed = OracleFeed { key, provider, lamports: 1, data: Vec::new() };
    let mut r = report;
    bind_report(&mut m, &mut feed, &mut r, NAD, SLOT + 1);
    (m, feed, r)
}

fn bind_report(m: &mut Market, feed: &mut OracleFeed, report: &mut crate::state::NormalizedOracleV1, price_nad: u64, slot: u64) {
    report.price_nad = price_nad;
    report.sequence += 1;
    report.publish_slot = slot;
    report.publish_time = slot as i64;
    feed.data = report.try_to_vec().unwrap();
    let account = AccountInfo::new(&feed.key, false, false, &mut feed.lamports, &mut feed.data, &feed.provider, false, 0);
    m.bind_oracle(&[account], &Clock { slot, unix_timestamp: slot as i64, ..Clock::default() }).unwrap();
}

// ---------------------------------------------------------------------------
// Measurements (ignored; run with --ignored --nocapture).
// ---------------------------------------------------------------------------

/// The refill's rate and cost: over 300 slots of flow (a seller of 20k base,
/// then arbitrage at 1.0), base deployed per unit of base sold, the refill's
/// cost to LPs per unit deployed (arbitrage with the refill less without,
/// same flow), and days to refill the 600k and 100k write-offs' remainders
/// at a daily spot turnover of 1x, 10x and 50x the pool's value (half of it
/// base sold).
#[test]
#[ignore]
fn depth_refill_measure_rate() {
    println!("regime | base sold | deployed | deployed / sold | LP cost / deployed | days 600k (1x / 10x / 50x) | days 100k (1x / 10x / 50x)");
    for r in [Regime::Sdk, Regime::CpmmFees, Regime::FourX, Regime::X500, Regime::Hlp1, Regime::Guided] {
        let Some((m, _)) = after_loss(r, Scenario::OneSide) else { continue };
        let sell = 20_000_u64;
        let run = |off: bool| {
            refill_off(off, || {
                let mut t = m.clone();
                let taken: i128 = (1..=300).map(|k| flow_slot(&mut t, sell, SLOT + k)).sum();
                (t, taken)
            })
        };
        let ((on, taken_on), (_, taken_off)) = (run(false), run(true));
        let sold = 300 * u128::from(sell);
        let deployed = remainder_value(&m) - remainder_value(&on);
        let rate = deployed as f64 / sold as f64;
        let pool_value = (m.curve_reserve(MarketAsset::Base).unwrap() + m.curve_reserve(MarketAsset::Quote).unwrap()) as f64;
        let days = |idle: f64, turnover: f64| idle / (rate * turnover * pool_value / 2.0);
        println!(
            "{r:?} | {sold} | {deployed} | {rate:.5} | {:.4} | {:.0} / {:.0} / {:.1} | {:.0} / {:.1} / {:.1}",
            (taken_on - taken_off) as f64 / deployed.max(1) as f64,
            days(1_183_670.0, 1.0),
            days(1_183_670.0, 10.0),
            days(1_183_670.0, 50.0),
            days(195_867.0, 1.0),
            days(195_867.0, 10.0),
            days(195_867.0, 50.0),
        );
    }
}

/// Pushes in the remainder's asset (base): what the steps add to the pusher
/// (P&L with the refill less without) against the bound, half the base fees
/// the push and its wash paid.
#[test]
#[ignore]
fn depth_refill_measure_hold_lever() {
    println!("regime | k | push % of priced base | wash per slot | P&L on | P&L off | lever (on - off) | base fees paid | bound (half the fees)");
    for r in [Regime::Sdk, Regime::CpmmFees, Regime::X500, Regime::Guided] {
        let (m, slot) = mid(r, Scenario::OneSide).unwrap();
        let base = u64::try_from(priced(&m).0).unwrap();
        let fee_bps = u64::from(m.config.swap_fee_bps);
        let mut worst = (i128::MIN, String::new());
        for k in [1_u64, 3, 64, 512] {
            for pct in [10_u64, 100, 1_000, 10_000] {
                for wash in [false, true] {
                    if wash && k > 64 {
                        continue;
                    }
                    let amount = base.saturating_mul(pct) / 100;
                    let w = if wash { amount / 10 } else { 0 };
                    let (Some((on, _)), Some((off, _))) = (hold(&m, MarketAsset::Base, amount, w, slot, k, true), hold(&m, MarketAsset::Base, amount, w, slot, k, false)) else {
                        continue;
                    };
                    let fees = (amount + w * k.saturating_sub(1)) * fee_bps / 10_000;
                    let bound = fees / 2;
                    println!("{r:?} | {k} | {pct} | {w} | {on} | {off} | {} | {fees} | {bound}", on - off);
                    let excess = on - off - i128::from(bound);
                    if excess > worst.0 {
                        worst = (excess, format!("k {k} push {pct}% wash {w}"));
                    }
                }
            }
        }
        println!("{r:?} | worst lever - bound | {} at {}", worst.0, worst.1);
    }
}

/// The lending drift: the lowest liquidation value of 1M base collateral
/// (60 s risk EMA) over 1,500 slots of flow with arbitrage, relative to right
/// after the loss, with the refill and without.
#[test]
#[ignore]
fn depth_refill_measure_drift_with_flow() {
    println!("regime | flow per slot (base sold) | refill on | refill off | remainder left");
    for r in [Regime::Sdk, Regime::CpmmFees, Regime::FourX] {
        for sell in [0_u64, 2_000, 20_000] {
            let Some((m, _)) = after_loss(r, Scenario::OneSide) else { continue };
            let run = |off: bool| {
                refill_off(off, || {
                    let mut t = m.clone();
                    t.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
                    t.config.directional_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
                    t.refresh_risk_at_slot(SLOT).unwrap();
                    let value = |t: &Market| t.linear_liquidation_collateral_value_nad(MarketAsset::Base, 1_000_000, &t.risk).unwrap() as f64;
                    let v0 = value(&t);
                    let mut low = v0;
                    for k in 1..=1_500 {
                        touch(&mut t, SLOT + k);
                        if sell > 0 {
                            swap_at(&mut t, MarketAsset::Base, sell, SLOT + k);
                        }
                        arbitrage(&mut t, SLOT + k);
                        t.refresh_risk_at_slot(SLOT + k).unwrap();
                        low = low.min(value(&t));
                    }
                    (low / v0, remainder_value(&t))
                })
            };
            let ((on, left), (off, _)) = (run(false), run(true));
            println!("{r:?} | {sell} | {on:.4} | {off:.4} | {left}");
        }
    }
}

/// The daily hLP funding limit beside an unpriced remainder, left by paid
/// funding or by a kept loss: with the EMA at the spot price, a deposit into
/// either vault counts the funding the vault takes for it.
#[test]
fn the_hlp_limit_counts_what_a_vault_borrows_beside_an_unpriced_remainder() {
    let check = |label: &str, market: &Market| {
        let mut m = market.clone();
        let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
        (m.risk.base_price_ema_e18, m.risk.quote_price_ema_e18) = (spot.base_e18, spot.quote_e18);
        (m.risk.base_price_ema_remainder_nad, m.risk.quote_price_ema_remainder_nad) = (0, 0);
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let debt = |n: &Market| match target {
                MarketAsset::Base => n.base_hlp_vault.debt_principal,
                MarketAsset::Quote => n.quote_hlp_vault.debt_principal,
            };
            let mut n = m.clone();
            n.update_at_slot(SLOT).unwrap();
            let before = debt(&n);
            n.deposit_single_sided(target, 10_000, 1).unwrap();
            n.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
            let added = debt(&n) - before;
            let counted = n.hlp_funding_at_ema(target, 10_000).unwrap();
            assert!(
                added.abs_diff(counted) <= counted / 1_000 + 2,
                "{label}, {target:?} vault: counted {counted}, funding {added}"
            );
        }
    };
    let mut remainders = 0;
    for (amplification, base_hlp) in [(1, 300_000), (1, 1_000_000), (4, 1_000_000)] {
        for rise in [5_u128, 20, 50] {
            let mut m = hlp_pool(amplification, base_hlp, 0);
            m.debt.quote_borrow_index_nad = m.debt.quote_borrow_index_nad * (100 + rise) / 100;
            m.recognize_interest(MarketAsset::Quote).unwrap();
            if swap_at(&mut m, MarketAsset::Quote, 1_000, SLOT).is_none() {
                continue;
            }
            remainders += usize::from(offsets(&m) != (0, 0));
            check(&format!("{amplification}x, vault {base_hlp}, funding +{rise}%"), &m);
        }
    }
    assert!(remainders >= 6, "only {remainders} pools kept a remainder");
    for regime in [Regime::Hlp1, Regime::Hlp4] {
        let (m, _) = after_loss(regime, Scenario::OneSide).expect("a kept loss");
        assert!(offsets(&m) != (0, 0));
        check(&format!("{regime:?} after a kept loss"), &m);
    }
}

/// An oracle-guided pool, with both vaults open.
fn guided_vault_pool(lambda_bps: u16) -> Market {
    let mut m = pool(Pool::Guided(lambda_bps));
    m.synchronize_tranche_income();
    m.config.target_hlp_leverage_bps = 20_000;
    m.config.settlement_divergence_bps = 10_000;
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        m.deposit_hlp_backing(asset, 100_000).unwrap();
        m.finalize_amm_transition_and_observe_risk(0).unwrap();
    }
    m
}

/// On an oracle-guided market the daily hLP funding limit reads the guided
/// curve, so a swap in the same slot moves a deposit's count no more than on
/// a native one.
#[test]
fn a_push_moves_no_hlp_count_on_a_guided_market() {
    for lambda_bps in [5_000_u16, 9_990] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for (asset_in, push) in [(target, 300_000_u64), (target.opposite(), 300_000)] {
                let m = guided_vault_pool(lambda_bps);
                let honest = m.hlp_funding_at_ema(target, 50_000).unwrap();
                let mut pushed = m.clone();
                if swap_at(&mut pushed, asset_in, push, SLOT).is_none() {
                    continue;
                }
                let counted = pushed.hlp_funding_at_ema(target, 50_000).unwrap();
                assert!(
                    counted.abs_diff(honest) <= honest / 10_000 + 2,
                    "lambda {lambda_bps}, {target:?} vault, {push} {asset_in:?} in: {honest} -> {counted}"
                );
            }
        }
    }
}

/// An exit that settles the vaults' funding first, beside a frozen vault,
/// observes risk on the refitted curve: its directional EMAs stay where they
/// were, as a plain exit leaves them.
#[test]
fn an_exit_that_settles_first_keeps_the_risk_price_beside_a_frozen_vault() {
    for amplification in [4_u64, 20] {
        for rise in [30_u128, 90] {
            let mut m = hlp_pool(amplification, 500_000, 100_000);
            m.prepare_amm_for_swap(SLOT).unwrap();
            m.debt.quote_borrow_index_nad = 3 * NAD as u128;
            m.freeze_negative_hlp_vaults().unwrap();
            m.debt.base_borrow_index_nad = m.debt.base_borrow_index_nad * (100 + rise) / 100;
            m.recognize_interest(MarketAsset::Base).unwrap();
            m.recognize_interest(MarketAsset::Quote).unwrap();
            let before = (m.risk.directional_base_price_ema_e18, m.risk.directional_quote_price_ema_e18);
            let receipts = m.quote_hlp_vault.hlp_supply / 3;
            let mut n = m.clone();
            n.settle_hlp_funding().unwrap().expect("funding is owed");
            n.withdraw_single_sided(MarketAsset::Quote, receipts).unwrap();
            n.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
            let after = (n.risk.directional_base_price_ema_e18, n.risk.directional_quote_price_ema_e18);
            assert!(
                after.0 >= before.0 - before.0 / 1_000_000 && after.1 >= before.1 - before.1 / 1_000_000,
                "{amplification}x, +{rise}%: directional EMAs {before:?} -> {after:?}"
            );
        }
    }
}

/// On an oracle-guided market an oracle report moves the price without moving
/// reserves; the daily hLP funding limit counts a deposit at its value at the
/// symmetric EMA price there, which a report in the same slot does not move.
#[test]
fn an_oracle_report_moves_no_hlp_count_on_a_guided_market() {
    for lambda_bps in [5_000_u16, 9_990] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for permille in [997_u128, 1_003] {
                let m = guided_vault_pool(lambda_bps);
                let honest = m.hlp_funding_at_ema(target, 50_000).unwrap();
                let mut reported = m.clone();
                let price = spot_e18(&reported) * permille / 1_000;
                reported.oracle.runtime = RuntimePricing::bind(
                    reported.oracle.policy,
                    OracleObservation { price_e18: price, ..OracleObservation::default() },
                );
                reported.refresh_risk().unwrap();
                let counted = reported.hlp_funding_at_ema(target, 50_000).unwrap();
                assert!(
                    counted.abs_diff(honest) <= 1,
                    "lambda {lambda_bps}, {target:?} vault, report x{permille}/1000: {honest} -> {counted}"
                );
            }
        }
    }
}

/// The ceiling and its loss record are held in the tail units of the current
/// shape, so a shape change rescales both by the new tail over the old one,
/// rounding down. After a write-off, ceiling plus record then stays the same
/// pool's ceiling without the loss, whichever way the shape moves, and a refill
/// raise can never lift the ceiling past it: through an operator update and
/// through each step of a ramp.
#[test]
fn a_shape_change_rescales_the_ceiling_loss_record_with_the_ceiling() {
    let shape = |m: &mut Market, (peak, core, fade): (u64, u16, u16)| {
        m.config.amm.peak_amplification_nad = peak;
        m.config.amm.core_half_width_bps = core;
        m.config.amm.fade_width_bps = fade;
        m.config.amm.validate().unwrap();
        m.apply_concentrated_curve_parameter_update(SLOT).unwrap();
    };
    // Ceiling plus record against the clean pool's ceiling: never above it,
    // and below it only by the floors of each rescale.
    let holds = |m: &Market, clean: &Market| {
        let (sum, clean) = (ceiling(m).0 + m.oracle_ceiling_loss, ceiling(clean).0);
        assert!(sum <= clean && clean - sum < 1_000, "ceiling {} + record {} vs {clean}", ceiling(m).0, m.oracle_ceiling_loss);
    };
    let mut clean = guided_pool();
    let (mut m, _, _) = guided_after_loss();
    assert!(m.oracle_ceiling_loss > 0);
    holds(&m, &clean);
    for target in [(4 * NAD, 100, 400), (20 * NAD, 50, 200), (NAD, 0, 0)] {
        let tail = m.amm.concentrated_curve_cache.tail_liquidity;
        let record = m.oracle_ceiling_loss;
        shape(&mut clean, target);
        shape(&mut m, target);
        let scaled = crate::math::mul_div_u128(record, m.amm.concentrated_curve_cache.tail_liquidity, tail).unwrap();
        assert_eq!(m.oracle_ceiling_loss, scaled);
        holds(&m, &clean);
    }

    // The same through a ramp's steps.
    let mut clean = guided_pool();
    let (mut m, _, _) = guided_after_loss();
    let update = crate::state::MarketParameterUpdate::Concentration {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        ramp_duration_slots: crate::state::MIN_CONCENTRATION_RAMP_SLOTS,
    };
    let mut steps = 0;
    for t in [&mut m, &mut clean] {
        // A configuration the ramp step validates.
        t.config.amm.adjustment_step_nad = NAD / 1_000;
        t.config.target_hlp_leverage_bps = 20_000;
        t.config.settlement_divergence_bps = 10_000;
        t.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
        t.config.directional_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
        t.config.global_health_contribution_cap_bps = 15_000;
        t.config.validate().unwrap();
        t.execute_parameter_updates(&[update.clone()], SLOT).unwrap();
    }
    let mut slot = SLOT;
    while m.amm.concentration_ramp.active {
        slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS;
        assert!(m.advance_concentration_ramp(slot).unwrap());
        assert!(clean.advance_concentration_ramp(slot).unwrap());
        holds(&m, &clean);
        steps += 1;
    }
    assert!(steps > 1);
}

/// The ramp step that reaches CPMM releases a held recenter bucket into the
/// unpriced remainder, so the shape change refits the point the old shape
/// priced, and the records it rescales by the new tail over the old (the
/// ceiling and its loss record, the risk depths, the protected floor) end
/// exactly where the same schedule leaves them on the same pool without the
/// bucket. After a write-off, ceiling plus record stays the same pool's
/// ceiling without the loss whatever the bucket's size. Rescaled by a ratio
/// that included the bucket, ceiling plus record passed that ceiling by
/// 0.056% with a bucket of 1% of the quote reserve and by 1.29% at 30%.
#[test]
fn a_ramp_step_that_releases_a_bucket_rescales_depth_records_by_the_shape_alone() {
    let ramp_to = |t: &mut Market, (peak, core, fade): (u64, u16, u16), slot: u64| {
        let update = crate::state::MarketParameterUpdate::Concentration {
            peak_amplification_nad: peak,
            core_half_width_bps: core,
            fade_width_bps: fade,
            ramp_duration_slots: crate::state::MIN_CONCENTRATION_RAMP_SLOTS,
        };
        t.execute_parameter_updates(&[update], slot).unwrap();
    };
    let records = |t: &Market| {
        [
            t.oracle.recognized_tail_liquidity,
            t.oracle_ceiling_loss,
            t.risk.observed_curve_depth_nad,
            t.risk.curve_depth_ema_nad,
            t.risk.admission_curve_depth_nad,
            t.amm.protected_floor_per_share_nad,
            t.amm.curve_depth_per_share_nad,
        ]
    };
    let mut failures = Vec::new();
    for bucket_share_bps in [100_u64, 1_000, 3_000] {
        let clean = guided_pool();
        let (loss, _, _) = guided_after_loss();
        // Each pool with the bucket, and its twin without one.
        let mut pools = [clean.clone(), loss.clone(), clean, loss];
        for t in pools.iter_mut() {
            // A configuration the ramp step validates.
            t.config.amm.adjustment_step_nad = NAD / 1_000;
            t.config.target_hlp_leverage_bps = 20_000;
            t.config.settlement_divergence_bps = 10_000;
            t.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
            t.config.directional_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
            t.config.global_health_contribution_cap_bps = 15_000;
            t.config.validate().unwrap();
        }
        // CPMM to 4x by a ramp, with no bucket in play.
        let mut slot = SLOT;
        for t in pools.iter_mut() {
            ramp_to(t, (4 * NAD, 100, 400), slot);
        }
        while pools[0].amm.concentration_ramp.active {
            slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS;
            for t in pools.iter_mut() {
                assert!(t.advance_concentration_ramp(slot).unwrap());
            }
        }
        // The same bucket atoms in both bucket pools: retained surcharge is
        // paid by traders, not LPs.
        let bucket = u64::try_from(pools[0].quote_side.reserves.live_reserve).unwrap() / 10_000 * bucket_share_bps;
        for t in pools[..2].iter_mut() {
            assert_eq!(t.credit_protected_recenter_reserve(MarketAsset::Quote, bucket).unwrap(), 0);
        }
        // 4x back to CPMM by a ramp whose last step releases the bucket.
        slot += 1;
        for t in pools.iter_mut() {
            ramp_to(t, (NAD, 0, 0), slot);
        }
        while pools[0].amm.concentration_ramp.active {
            slot += crate::state::MAX_CONCENTRATION_RAMP_STEP_SLOTS;
            for t in pools.iter_mut() {
                assert!(t.advance_concentration_ramp(slot).unwrap());
            }
        }
        let [clean, loss, clean_twin, loss_twin] = &pools;
        let label = format!("bucket of {bucket_share_bps} bps ({bucket} atoms)");
        let (sum, ceiling_without_loss) = (ceiling(loss).0 + loss.oracle_ceiling_loss, ceiling(clean).0);
        println!(
            "{label}: loss pool ceiling {} + record {} = {sum} vs {ceiling_without_loss} without the loss",
            ceiling(loss).0,
            loss.oracle_ceiling_loss
        );
        if sum > ceiling_without_loss || ceiling_without_loss - sum >= 1_000 {
            failures.push(format!(
                "{label}: ceiling plus record {sum} vs {ceiling_without_loss} ({:+.4}%)",
                (sum as f64 / ceiling_without_loss as f64 - 1.0) * 100.0
            ));
        }
        for (pool, twin) in [(clean, clean_twin), (loss, loss_twin)] {
            assert_eq!(pool.quote_side.reserves.protected_recenter_reserve, 0, "{label}: not released");
            assert_eq!(
                pool.curve_reserve(MarketAsset::Quote).unwrap(),
                twin.curve_reserve(MarketAsset::Quote).unwrap() + bucket,
                "{label}: the bucket is not LP principal"
            );
            if pool.ordinary_curve_point_nad().unwrap() != twin.ordinary_curve_point_nad().unwrap() {
                failures.push(format!("{label}: the release changed the priced point"));
            }
            if pool.amm.concentrated_curve_cache != twin.amm.concentrated_curve_cache {
                failures.push(format!("{label}: not the twin's curve"));
            }
            if records(pool) != records(twin) {
                failures.push(format!("{label}: depth records {:?} vs {:?} without the bucket", records(pool), records(twin)));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
