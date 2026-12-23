// Losses never move the price (2026-12-16). Every write-off keeps the priced
// point it found and shrinks it only as far as the inventory left requires.
// Before, a write-off took the loss off the debt side's curve reserve alone
// and rebuilt the curve through the new point, so the price jumped and a
// caller could drain the debt side's cash, write off and back-run the jump in
// one transaction, as the Omnipair v1 exploit did.
use super::*;
use crate::transitions::{
    amm::ConcentratedCurvePoint, flash_liquidation::LiquidationPositionRef, flash_settlement::LiquidationPositionMut,
    LeverageSwapFeeCredit,
};

const SLOT: u64 = 1;

fn spot_e18(m: &Market) -> u128 {
    m.current_concentrated_spot_price_e18().unwrap().unwrap()
}

/// Priced ordinary point in raw atoms.
fn priced(m: &Market) -> (u128, u128) {
    let p = m.ordinary_curve_point_nad().unwrap();
    (
        p.base_reserve / m.normalize_amount(1, m.base_side.asset_decimals).unwrap(),
        p.quote_reserve / m.normalize_amount(1, m.quote_side.asset_decimals).unwrap(),
    )
}

/// LP value at the EMA price 1.0: both curve reserves, loans included.
fn lp_value(m: &Market) -> i128 {
    i128::from(m.curve_reserve(MarketAsset::Base).unwrap()) + i128::from(m.curve_reserve(MarketAsset::Quote).unwrap())
}

fn quote_out(m: &Market, asset_in: MarketAsset, amount: u64) -> Option<u64> {
    let mut scratch = m.clone();
    try_swap(&mut scratch, asset_in, amount)
}

fn try_swap(m: &mut Market, asset_in: MarketAsset, amount: u64) -> Option<u64> {
    let mut trial = m.clone();
    let mut prepared = SwapRequest {
        current_slot: SLOT,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    }
    .prepare(&mut trial)
    .ok()?;
    let out = prepared.quote.amount_out;
    prepared.finalize_state(&mut trial, SLOT, 0, ProtocolAuctionSplit::default()).ok()?;
    *m = trial;
    Some(out)
}

/// The best one-trade profit at the EMA price 1.0, either direction.
fn best_arbitrage(m: &Market) -> Option<(MarketAsset, u64, i128)> {
    let mut best: Option<(MarketAsset, u64, i128)> = None;
    for asset_in in [MarketAsset::Quote, MarketAsset::Base] {
        let profit = |a: u64| quote_out(m, asset_in, a.max(1)).map_or(i128::MIN, |out| i128::from(out) - i128::from(a.max(1)));
        let cap = match asset_in {
            MarketAsset::Quote => m.base_side.reserves.cash_reserve,
            MarketAsset::Base => m.quote_side.reserves.cash_reserve,
        }
        .max(3);
        let (mut lo, mut hi) = (1_u64, cap);
        while hi - lo > 2 {
            let a = lo + (hi - lo) / 3;
            let b = hi - (hi - lo) / 3;
            if profit(a) < profit(b) {
                lo = a;
            } else {
                hi = b;
            }
        }
        let a = (lo..=hi).max_by_key(|a| profit(*a)).unwrap();
        let p = profit(a);
        if p > 0 && best.is_none_or(|(_, _, bp)| p > bp) {
            best = Some((asset_in, a, p));
        }
    }
    best
}

fn base_in_for(m: &Market, target: u64) -> u64 {
    let (mut lo, mut hi) = (1_000_u64, 1_000_u64);
    while quote_out(m, MarketAsset::Base, hi).is_some_and(|out| out < target) {
        lo = hi;
        hi = hi.checked_mul(2).unwrap();
    }
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if quote_out(m, MarketAsset::Base, mid).is_some_and(|out| out < target) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

fn fee() -> LeverageCollateralFee {
    LeverageCollateralFee::default()
}

/// Emergency write-off of a whole leverage position: the caller's reward.
fn emergency(m: &mut Market, position: &mut LeveragePosition, debt_asset: MarketAsset) -> Result<u64> {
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
        SLOT,
        0,
    )?;
    let reward = prepared.quote.reward_credit;
    m.apply_emergency_liquidation(
        &mut LiquidationPositionMut::Leverage(position),
        debt_asset,
        &mut prepared,
        SLOT,
        0,
        ProtocolAuctionSplit::default(),
    )?;
    Ok(reward)
}

/// External flash full close: the keeper pays the quote's payment and takes
/// the collateral. The keeper's net at the EMA price 1.0.
fn flash_external(m: &mut Market, position: &mut LeveragePosition, debt_asset: MarketAsset) -> Result<i128> {
    let q = m.quote_flash_liquidation(&LiquidationPositionRef::Leverage(position), debt_asset, 0, true, fee(), fee(), fee())?;
    let allocation =
        m.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(position), debt_asset, q.debt_shares_to_burn)?;
    m.settle_flash_recovery(
        &mut LiquidationPositionMut::Leverage(position),
        debt_asset,
        allocation,
        q.collateral_debit,
        q.repayment,
        true,
        SLOT,
    )?;
    Ok(i128::from(q.collateral_debit) - i128::from(q.payment))
}

#[derive(Clone, Copy, Debug)]
enum Pool {
    /// CPMM, 30 bps plus divergence and volatility surcharges (20% caps).
    CpmmFees,
    /// Peak 4x, 100 bps core, 400 bps fade, with the same fees.
    FourXFees,
    /// The SDK's `defaultMarketLaunchConfig`: CPMM, 30 bps, dynamic fees off.
    SdkDefault,
    /// CPMM, no fees.
    CpmmFree,
    /// CpmmFees, oracle-guided at this weight.
    Guided(u16),
}

fn pool(kind: Pool) -> Market {
    let mut m = test_market(1_000_000, 1_000_000);
    let (fees, amplification) = match kind {
        Pool::SdkDefault => {
            m.config.swap_fee_bps = 30;
            return m;
        }
        Pool::CpmmFree => return m,
        Pool::CpmmFees | Pool::Guided(_) => (true, 1),
        Pool::FourXFees => (true, 4),
    };
    m.config.swap_fee_bps = 30;
    m.config.divergence_fee_share_cap_bps = 2_000;
    m.config.volatility_fee_share_cap_bps = 2_000;
    m.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: if amplification > 1 { 100 } else { 0 },
        fade_width_bps: if amplification > 1 { 400 } else { 0 },
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        divergence_fee_coefficient_nad: if fees { 10 * NAD } else { 0 },
        volatility_fee_coefficient_nad: if fees { NAD / 10 } else { 0 },
        ..AmmConfig::default()
    };
    *m.amm = AmmState::default();
    m.risk = Risk::default();
    m.prepare_amm_for_swap(0).unwrap();
    m.refresh_risk().unwrap();
    if let Pool::Guided(lambda_bps) = kind {
        let price = spot_e18(&m);
        m.oracle.policy = OraclePolicy { lambda_bps, adjustment_cap_nad: 2 * NAD, ..OraclePolicy::default() };
        m.oracle.runtime =
            RuntimePricing::bind(m.oracle.policy, OracleObservation { price_e18: price, ..OracleObservation::default() });
        m.checkpoint_oracle_risk_depth(false).unwrap();
        m.refresh_risk().unwrap();
    }
    m
}

/// What a taker ends with, at the EMA price 1.0, after an optional drain of
/// the quote cash to 1% (`drain`) or a push (`push`), an emergency write-off
/// of a quote-debt position (it collects the caller reward), and the best
/// trade after. Also the spot right before and right after the write-off.
struct WriteOff {
    taker: i128,
    spot_before: u128,
    spot_after: u128,
    lp_loss: i128,
}

fn write_off_round(kind: Pool, debt: u64, collateral: u64, drain: bool, push: Option<(MarketAsset, u64)>) -> Option<WriteOff> {
    let mut m = pool(kind);
    let mut position = seeded_position(&mut m, MarketAsset::Quote, debt, collateral);
    m.refresh_risk_at_slot(SLOT).unwrap();
    let v0 = lp_value(&m);
    let mut taker = 0_i128;
    if drain {
        let quote_cash = m.quote_side.reserves.cash_reserve;
        let base_in = base_in_for(&m, quote_cash - quote_cash / 100);
        taker += i128::from(try_swap(&mut m, MarketAsset::Base, base_in)?) - i128::from(base_in);
    }
    if let Some((asset_in, amount)) = push {
        taker += i128::from(try_swap(&mut m, asset_in, amount)?) - i128::from(amount);
    }
    let spot_before = spot_e18(&m);
    taker += i128::from(emergency(&mut m, &mut position, MarketAsset::Quote).ok()?);
    let spot_after = spot_e18(&m);
    if let Some((asset_in, amount, _)) = best_arbitrage(&m) {
        taker += i128::from(try_swap(&mut m, asset_in, amount)?) - i128::from(amount);
    }
    m.assert_market_invariants().unwrap();
    Some(WriteOff { taker, spot_before, spot_after, lp_loss: v0 - lp_value(&m) })
}

/// Spot kept to 1e-7. Rebuilding a concentrated cache at the very point a
/// swap left reads spot up to about 1e-8 away from the swap's own cache (the
/// 4x drain below: 8e-9 with no loss at all), so a checkpoint can show that
/// much on its own.
fn same_spot(a: u128, b: u128) -> bool {
    a.abs_diff(b) <= a / 10_000_000
}

/// Omnipair v1 case B: drain the quote cash to 1% with a swap, write off a
/// 600k insolvent position (60% of the side) and back-run. The write-off used
/// to send spot from 0.36 to 0.0004 and the taker netted +1.6M to +1.9M of a
/// 2M pool. It now keeps the drained price; the curve shrinks to the cash
/// left and the drainer cannot buy back what it sold below the EMA price.
#[test]
fn v1_drain_write_off_and_back_run_does_not_pay() {
    for kind in [Pool::CpmmFees, Pool::FourXFees, Pool::SdkDefault, Pool::Guided(9_990)] {
        let round = write_off_round(kind, 600_000, 580_000, true, None).expect("write-off");
        assert!(same_spot(round.spot_before, round.spot_after), "{kind:?}: {} -> {}", round.spot_before, round.spot_after);
        assert!(round.taker < 0, "{kind:?}: the taker netted {}", round.taker);
    }
}

/// Omnipair v1 case D: the same with a 100k position (10% of the side) on the
/// SDK default, which used to net +1.42M with about 8x the pool in drain
/// capital.
#[test]
fn v1_small_position_drain_does_not_pay_on_the_sdk_default() {
    let round = write_off_round(Pool::SdkDefault, 100_000, 95_000, true, None).expect("write-off");
    assert!(same_spot(round.spot_before, round.spot_after), "{} -> {}", round.spot_before, round.spot_after);
    assert!(round.taker < 0, "the taker netted {}", round.taker);
}

/// Omnipair v1 case A: an honest write-off of a 600k position used to move
/// spot to 0.25 and hand the first arbitrageur 397k (20% of LP capital). It
/// now keeps spot, leaves no arbitrage, and LPs lose exactly the EMA
/// shortfall plus the caller reward, booked junior first as before.
#[test]
fn an_honest_write_off_keeps_spot_and_costs_only_the_ema_shortfall() {
    let (debt, collateral) = (600_000_i128, 580_000_i128);
    let mut m = pool(Pool::CpmmFree);
    let mut position = seeded_position(&mut m, MarketAsset::Quote, debt as u64, collateral as u64);
    m.refresh_risk_at_slot(SLOT).unwrap();
    let (v0, s0) = (lp_value(&m), spot_e18(&m));
    let reward = i128::from(emergency(&mut m, &mut position, MarketAsset::Quote).unwrap());
    assert!(same_spot(s0, spot_e18(&m)), "{s0} -> {}", spot_e18(&m));
    assert!(best_arbitrage(&m).is_none(), "an arbitrage remains: {:?}", best_arbitrage(&m));
    assert_eq!(v0 - lp_value(&m), debt - collateral + reward);
    m.assert_market_invariants().unwrap();
}

/// A push either way before an emergency write-off, then the best trade
/// back: on every curve the taker ends below the honest caller's reward. The
/// write-off used to move the price from wherever the push left it, and a
/// 400k sale before it netted up to +1.04M on the SDK default.
#[test]
fn a_push_before_a_write_off_never_pays() {
    for kind in [Pool::CpmmFees, Pool::FourXFees, Pool::SdkDefault, Pool::Guided(5_000), Pool::Guided(9_990)] {
        let honest = write_off_round(kind, 600_000, 580_000, false, None).expect("honest write-off");
        assert!(same_spot(honest.spot_before, honest.spot_after), "{kind:?}");
        for push in [
            (MarketAsset::Quote, 100_000_u64),
            (MarketAsset::Quote, 400_000),
            (MarketAsset::Base, 100_000),
            (MarketAsset::Base, 400_000),
        ] {
            let round = write_off_round(kind, 600_000, 580_000, false, Some(push)).expect("pushed write-off");
            assert!(same_spot(round.spot_before, round.spot_after), "{kind:?} {push:?}");
            assert!(round.taker < honest.taker, "{kind:?} {push:?}: {} >= honest {}", round.taker, honest.taker);
        }
    }
}

/// hLP pool for the write-off paths: `base_hlp` and `quote_hlp` of native
/// single-sided entry on a 1M-a-side pool with 30 bps fees.
fn hlp_pool(amplification: u64, base_hlp: u64, quote_hlp: u64) -> Market {
    let mut m = test_market(1_000_000, 1_000_000);
    m.config.swap_fee_bps = 30;
    m.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: if amplification > 1 { 100 } else { 0 },
        fade_width_bps: if amplification > 1 { 400 } else { 0 },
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
    m.synchronize_tranche_income();
    m.config.target_hlp_leverage_bps = 20_000;
    m.config.settlement_divergence_bps = 10_000;
    for (asset, amount) in [(MarketAsset::Base, base_hlp), (MarketAsset::Quote, quote_hlp)] {
        if amount > 0 {
            m.deposit_hlp_backing(asset, amount).unwrap();
            m.finalize_amm_transition_and_observe_risk(0).unwrap();
        }
    }
    m.assert_market_invariants().unwrap();
    m
}

/// Emergency and external-flash write-offs of a 300k position keep
/// spot with hLP vaults active on either side, and leave no arbitrage; the
/// next swap's hLP rebuild hides no jump either. Spot used to move to
/// 0.51-0.61 and hand arbitrage 59k-107k.
#[test]
fn write_offs_keep_spot_with_hlp_vaults_active() {
    for (base_hlp, quote_hlp) in [(0_u64, 0_u64), (100_000, 100_000), (300_000, 0), (0, 300_000), (300_000, 300_000)] {
        for amplification in [1_u64, 4] {
            for external in [false, true] {
                let mut m = hlp_pool(amplification, base_hlp, quote_hlp);
                let mut position = seeded_position(&mut m, MarketAsset::Quote, 300_000, 290_000);
                m.refresh_risk_at_slot(SLOT).unwrap();
                let s0 = spot_e18(&m);
                if external {
                    flash_external(&mut m, &mut position, MarketAsset::Quote).unwrap();
                } else {
                    emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
                }
                let label = format!("hlp ({base_hlp},{quote_hlp}) amp {amplification} external {external}");
                assert!(same_spot(s0, spot_e18(&m)), "{label}: {s0} -> {}", spot_e18(&m));
                // Fees make a no-jump pool unprofitable to arbitrage.
                assert!(best_arbitrage(&m).is_none(), "{label}: {:?}", best_arbitrage(&m));
                m.assert_market_invariants().unwrap();
            }
        }
    }
}

/// Honest write-offs of 30% of either side keep spot on every
/// shape and decimal pair, and swaps both ways and LP exits still run after.
#[test]
fn write_offs_keep_spot_on_every_shape_and_decimal_pair() {
    // (base decimals, quote decimals, base tokens, quote tokens, peak amplification, oracle weight)
    for (bd, qd, bt, qt, amplification, lambda) in [
        (6_u8, 6_u8, 1_000_000_u64, 1_000_000_u64, 1_u64, 0_u16),
        (6, 6, 1_000_000, 1_000_000, 500, 0),
        (6, 6, 1_000_000, 1_000_000, 1, 9_990),
        (6, 6, 1_000_000, 1_000_000, 10, 9_990),
        (9, 6, 20_000, 1_000_000, 1, 0),
        (6, 9, 1_000_000, 20_000, 1, 0),
        (9, 6, 20_000, 1_000_000, 500, 0),
        (5, 6, 1_000_000_000, 10_000, 1, 0),
    ] {
        let mut base = test_market(bt * 10_u64.pow(u32::from(bd)), qt * 10_u64.pow(u32::from(qd)));
        base.base_side.asset_decimals = bd;
        base.quote_side.asset_decimals = qd;
        base.config.swap_fee_bps = 30;
        base.config.amm = AmmConfig {
            peak_amplification_nad: amplification * NAD,
            core_half_width_bps: if amplification >= 100 { 10 } else if amplification > 1 { 100 } else { 0 },
            fade_width_bps: if amplification >= 100 { 40 } else if amplification > 1 { 400 } else { 0 },
            center_ema_half_life_ms: MIN_HALF_LIFE_MS,
            volatility_half_life_ms: MIN_HALF_LIFE_MS,
            volatility_shock_cap_nad: NAD / 10,
            volatility_cap_nad: NAD,
            ..AmmConfig::default()
        };
        *base.amm = AmmState::default();
        base.risk = Risk::default();
        base.prepare_amm_for_swap(0).unwrap();
        base.refresh_risk().unwrap();
        base.synchronize_tranche_income();
        if lambda > 0 {
            let price = spot_e18(&base);
            base.oracle.policy = OraclePolicy { lambda_bps: lambda, adjustment_cap_nad: 2 * NAD, ..OraclePolicy::default() };
            base.oracle.runtime =
                RuntimePricing::bind(base.oracle.policy, OracleObservation { price_e18: price, ..OracleObservation::default() });
            base.checkpoint_oracle_risk_depth(false).unwrap();
            base.refresh_risk().unwrap();
        }
        let price = spot_e18(&base) as f64 / PRICE_SCALE as f64;
        let atoms = |asset: MarketAsset| base.normalize_amount(1, base.side(asset).asset_decimals).unwrap() as f64;
        for debt_asset in [MarketAsset::Quote, MarketAsset::Base] {
            let label = format!("{bd}/{qd} amp {amplification} lambda {lambda} {debt_asset:?}-debt");
            let side = base.curve_reserve(debt_asset).unwrap();
            let debt = side * 3 / 10;
            // Collateral worth 96% of the debt at the EMA price.
            let collateral = match debt_asset {
                MarketAsset::Quote => (debt as f64 * 0.96 / price * atoms(MarketAsset::Quote) / atoms(MarketAsset::Base)) as u64,
                MarketAsset::Base => (debt as f64 * 0.96 * price * atoms(MarketAsset::Base) / atoms(MarketAsset::Quote)) as u64,
            };
            let mut m = base.clone();
            let mut position = seeded_position(&mut m, debt_asset, debt, collateral);
            m.refresh_risk_at_slot(SLOT).unwrap();
            let s0 = spot_e18(&m);
            emergency(&mut m, &mut position, debt_asset).unwrap_or_else(|e| panic!("{label}: {e:?}"));
            let s1 = spot_e18(&m);
            assert!(s1.abs_diff(s0) <= s0 / 1_000_000_000 + 4, "{label}: {s0} -> {s1}");
            let mut t = m.clone();
            assert!(try_swap(&mut t, MarketAsset::Quote, (m.curve_reserve(MarketAsset::Quote).unwrap() / 1_000).max(1)).is_some(), "{label}: quote in");
            let mut t = m.clone();
            assert!(try_swap(&mut t, MarketAsset::Base, (m.curve_reserve(MarketAsset::Base).unwrap() / 1_000).max(1)).is_some(), "{label}: base in");
            let ordinary = m.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY;
            let mut t = m.clone();
            t.remove_liquidity(ordinary / 2).unwrap_or_else(|e| panic!("{label}: LP exit {e:?}"));
            t.finalize_amm_transition_and_observe_risk(SLOT).unwrap_or_else(|e| panic!("{label}: LP exit {e:?}"));
        }
    }
}

/// Record each side's principal as the next slot's start, so a write-off's
/// principal no longer counts as repaid within the slot.
fn next_slot_principal(m: &mut Market) {
    m.debt.slot_base_principal = m.debt.principal(MarketAsset::Base);
    m.debt.slot_quote_principal = m.debt.principal(MarketAsset::Quote);
}

/// Unpriced remainder on `asset`, in raw atoms rounded up.
fn remainder_atoms(m: &Market, asset: MarketAsset) -> u128 {
    let offset = match asset {
        MarketAsset::Base => m.amm.hlp_funding_base_pricing_offset_nad,
        MarketAsset::Quote => m.amm.hlp_funding_quote_pricing_offset_nad,
    };
    let atom = m.normalize_amount(1, m.side(asset).asset_decimals).unwrap();
    offset.unsigned_abs().div_ceil(atom)
}

/// After write-offs on both sides the leverage
/// reference, which sets maintenance tiers and crowding, stays within the
/// priced depth. The seized collateral sits in cash but the curve does not
/// price it, so it is not depth the admitted curve stands behind. Counting it
/// made the reference 2.2x the priced depth here. A base-debt position
/// borrows from the side that holds the remainder before its own write-off,
/// so the remainder is taken from lent principal first.
#[test]
fn leverage_reference_stays_within_the_priced_depth_after_write_offs() {
    for amplification in [1_u64, 4] {
        let mut m = hlp_pool(amplification, 0, 0);
        let mut position = seeded_position(&mut m, MarketAsset::Quote, 600_000, 580_000);
        m.refresh_risk_at_slot(SLOT).unwrap();
        emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
        // The next slot's principal record, then a base-debt write-off whose
        // quote collateral lands unpriced: remainders on both axes.
        next_slot_principal(&mut m);
        let debt = (m.base_side.reserves.cash_reserve / 2).min(500_000);
        let mut position = seeded_position(&mut m, MarketAsset::Base, debt, debt * 96 / 100);
        m.refresh_risk_at_slot(SLOT).unwrap();
        emergency(&mut m, &mut position, MarketAsset::Base).unwrap();
        m.refresh_risk_at_slot(SLOT).unwrap();
        next_slot_principal(&mut m);
        let (priced_base, priced_quote) = priced(&m);
        let reference_base = u128::from(m.leverage_reference_depth(MarketAsset::Base).unwrap());
        let reference_quote = u128::from(m.leverage_reference_depth(MarketAsset::Quote).unwrap());
        assert!(reference_base <= priced_base, "amp {amplification}: base reference {reference_base} > priced {priced_base}");
        assert!(reference_quote <= priced_quote, "amp {amplification}: quote reference {reference_quote} > priced {priced_quote}");
    }
}

/// The same with hLP vaults. Their borrowed legs sit in the
/// curve reserve and not in cash, but outside the ordinary point, so they
/// hold none of the remainder. Reading every non-cash reserve as loans let
/// a leg hide the remainder: the reference was 1.12x to 1.41x what cash
/// less the remainder allows. Cash also holds the vaults' own deposits, which
/// the reference has always counted, so the bound here is cash less the
/// remainder; without vaults that is the priced depth. A loan from the
/// remainder's side after the write-offs takes the remainder first.
#[test]
fn leverage_reference_excludes_the_remainder_with_hlp_vaults() {
    for amplification in [1_u64, 4] {
        for (base_hlp, quote_hlp) in [(0_u64, 0_u64), (0, 300_000), (100_000, 100_000), (300_000, 300_000)] {
            let label = format!("amp {amplification} hlp ({base_hlp},{quote_hlp})");
            // Two opposite 30% write-offs: remainders on both axes.
            let mut m = hlp_pool(amplification, base_hlp, quote_hlp);
            let mut position = seeded_position(&mut m, MarketAsset::Quote, 300_000, 290_000);
            m.refresh_risk_at_slot(SLOT).unwrap();
            emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
            next_slot_principal(&mut m);
            let debt = (m.base_side.reserves.cash_reserve / 3).min(300_000);
            let mut position = seeded_position(&mut m, MarketAsset::Base, debt, debt * 96 / 100);
            m.refresh_risk_at_slot(SLOT).unwrap();
            emergency(&mut m, &mut position, MarketAsset::Base).unwrap();
            m.refresh_risk_at_slot(SLOT).unwrap();
            next_slot_principal(&mut m);
            for loan in [0_u64, 100_000, 250_000] {
                let mut m = m.clone();
                if loan > 0 {
                    // A base-debt position open on the remainder's side.
                    seeded_position(&mut m, MarketAsset::Base, loan, loan * 2);
                    next_slot_principal(&mut m);
                }
                for asset in [MarketAsset::Base, MarketAsset::Quote] {
                    let remainder = remainder_atoms(&m, asset);
                    assert!(remainder > 0, "{label}: no {asset:?} remainder");
                    // Only the ordinary LPs' share of the loans can hold the
                    // remainder.
                    let supply = u128::from(m.base_side.shares.srlp_supply);
                    let ordinary = supply
                        - u128::from(m.base_hlp_vault.srlp_shares)
                        - u128::from(m.quote_hlp_vault.srlp_shares);
                    let lent = u128::from(m.debt.principal(asset)) * ordinary / supply;
                    let bound = u128::from(m.side(asset).reserves.cash_reserve) - remainder.saturating_sub(lent);
                    let reference = u128::from(m.leverage_reference_depth(asset).unwrap());
                    assert!(reference <= bound, "{label} loan {loan}: {asset:?} reference {reference} > cash less remainder {bound}");
                    if base_hlp == 0 && quote_hlp == 0 {
                        let (priced_base, priced_quote) = priced(&m);
                        let priced = if asset == MarketAsset::Base { priced_base } else { priced_quote };
                        assert!(reference <= priced, "{label} loan {loan}: {asset:?} reference {reference} > priced {priced}");
                    }
                }
            }
        }
    }
}

/// The keep functions take a `PricingPoint`,
/// which only `pricing_point_before_loss` or a liquidation trade's endpoint
/// makes. Passing the inventory, as the old API took, re-priced the whole
/// remainder: after a 600k write-off it sent spot 1.0 -> 0.25. That call no
/// longer compiles; the point it must take keeps spot and depth exactly.
#[test]
fn a_loss_checkpoint_keeps_the_point_it_is_given() {
    let mut m = hlp_pool(1, 0, 0);
    let mut position = seeded_position(&mut m, MarketAsset::Quote, 600_000, 580_000);
    m.refresh_risk_at_slot(SLOT).unwrap();
    emergency(&mut m, &mut position, MarketAsset::Quote).unwrap();
    let (s0, p0) = (spot_e18(&m), m.ordinary_curve_point_nad().unwrap());
    let inventory = m.ordinary_inventory_point_nad().unwrap();
    assert!(p0.base_reserve < inventory.base_reserve, "the write-off left a remainder");
    let point = m.pricing_point_before_loss().unwrap();
    m.finalize_amm_socialized_loss_and_observe_risk(SLOT, point).unwrap();
    assert_eq!(m.ordinary_curve_point_nad().unwrap(), p0);
    assert_eq!(spot_e18(&m), s0);
}

/// External flash full close with a shortfall (`settle_flash_recovery`): the
/// debt side loses the shortfall and the price stays. A drain before it,
/// with a back-run after, ends below the honest keeper's discount.
#[test]
fn an_external_flash_close_with_a_shortfall_keeps_spot() {
    for kind in [Pool::CpmmFees, Pool::SdkDefault] {
        let run = |drain: bool| -> (i128, u128, u128) {
            let mut m = pool(kind);
            let mut position = seeded_position(&mut m, MarketAsset::Quote, 600_000, 580_000);
            m.refresh_risk_at_slot(SLOT).unwrap();
            let mut taker = 0_i128;
            if drain {
                let quote_cash = m.quote_side.reserves.cash_reserve;
                let base_in = base_in_for(&m, quote_cash - quote_cash / 100);
                taker += i128::from(try_swap(&mut m, MarketAsset::Base, base_in).unwrap()) - i128::from(base_in);
            }
            let s0 = spot_e18(&m);
            taker += flash_external(&mut m, &mut position, MarketAsset::Quote).unwrap();
            let s1 = spot_e18(&m);
            if let Some((asset_in, amount, _)) = best_arbitrage(&m) {
                taker += i128::from(try_swap(&mut m, asset_in, amount).unwrap()) - i128::from(amount);
            }
            m.assert_market_invariants().unwrap();
            (taker, s0, s1)
        };
        let (honest, s0, s1) = run(false);
        assert!(same_spot(s0, s1), "{kind:?}: {s0} -> {s1}");
        let (drained, s0, s1) = run(true);
        assert!(same_spot(s0, s1), "{kind:?} drained: {s0} -> {s1}");
        assert!(drained < honest, "{kind:?}: drain {drained} >= honest {honest}");
    }
}

/// A flash full close sold through the curve (`flash_amm_settlement`): the
/// keeper's collateral is sold into the pool by the settlement swap. Returns
/// the trade's own end price and the principal written off.
fn curve_sold_close(m: &mut Market, position: &LeveragePosition, debt_asset: MarketAsset) -> Result<(u128, u64)> {
    let q = m.quote_flash_liquidation(&LiquidationPositionRef::Leverage(position), debt_asset, 0, true, fee(), fee(), fee())?;
    let terms = m.flash_amm_settlement_terms(&LiquidationPositionRef::Leverage(position), debt_asset, q, fee())?;
    let mut swap = SwapRequest {
        current_slot: SLOT,
        current_unix_timestamp: 0,
        asset_in: debt_asset.opposite(),
        reserve_credit: q.collateral_credit,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(m, SwapCashPolicy::LiquidationQuote)?;
    assert!(swap.quote.amount_out >= terms.obligation);
    let trade_end = swap.quote.reserve_end_price_e18;
    let policy = SwapCashPolicy::SettleLiquidation {
        debt_asset,
        isolated: true,
        full: q.full,
        shares: terms.allocation.shares,
        principal_removed: terms.allocation.principal,
        debt_reduced: terms.allocation.debt,
        repayment: terms.repayment,
        junior_loss_cap: None,
    };
    swap.bind_liquidation(m, policy)?;
    let fee_credit = LeverageSwapFeeCredit::from_total_actual_credit(&swap.leverage_quote(), swap.quote.fee.claimable_fee_debit)?;
    let state = swap.apply(m, policy, fee_credit, SLOT, 0, ProtocolAuctionSplit::default(), None)?;
    Ok((trade_end, state.lifecycle.socialized_principal_loss))
}

/// The collateral sale moves the price as any swap does, and the write-off
/// after it does not. The final spot is the trade's own endpoint.
#[test]
fn a_flash_close_sold_through_the_curve_ends_at_the_trade_endpoint() {
    for kind in [Pool::CpmmFees, Pool::FourXFees, Pool::SdkDefault] {
        let mut m = pool(kind);
        let position = seeded_position(&mut m, MarketAsset::Quote, 30_000, 29_000);
        m.refresh_risk_at_slot(SLOT).unwrap();
        let (trade_end, loss) = curve_sold_close(&mut m, &position, MarketAsset::Quote).unwrap();
        assert!(loss > 0, "{kind:?}: the fixture needs a write-off");
        let end = spot_e18(&m);
        assert!(end.abs_diff(trade_end) <= trade_end / 10_000, "{kind:?}: trade end {trade_end}, final {end}");
    }
}

/// With fee compounding on, the kept trade endpoint already
/// holds the compounded fee, and the hLP rebuild after the write-off priced
/// it again: with 100% compounding the close ended 3.9e-4 below the same
/// sale as a plain swap (4.2e-5 at the least, the SDK default at 50%). The
/// close now lands where the plain sale lands at any compounding share, to
/// within 1e-8: the close rebuilds its curve cache, the plain sale keeps the
/// quote's, and on the 4x curve the two read spot 5.8e-9 apart with no
/// compounding at all (exact on the CPMM pools).
#[test]
fn a_curve_sold_close_prices_the_compounded_fee_once() {
    for kind in [Pool::CpmmFees, Pool::FourXFees, Pool::SdkDefault] {
        for compounding in [0_u16, 5_000, 10_000] {
            let mut m = pool(kind);
            m.config.amm.compounding_fee_bps = compounding;
            let position = seeded_position(&mut m, MarketAsset::Quote, 30_000, 29_000);
            m.refresh_risk_at_slot(SLOT).unwrap();
            let q = m
                .quote_flash_liquidation(&LiquidationPositionRef::Leverage(&position), MarketAsset::Quote, 0, true, fee(), fee(), fee())
                .unwrap();
            let mut plain = m.clone();
            try_swap(&mut plain, MarketAsset::Base, q.collateral_credit).expect("plain sale");
            let (_, loss) = curve_sold_close(&mut m, &position, MarketAsset::Quote).unwrap();
            assert!(loss > 0, "{kind:?} {compounding}: the fixture needs a write-off");
            let (close, sale) = (spot_e18(&m), spot_e18(&plain));
            assert!(close.abs_diff(sale) <= sale / 100_000_000, "{kind:?} compounding {compounding}: close {close}, sale {sale}");
        }
    }
}

/// `within_inventory` keeps a point the inventory backs and scales one it
/// cannot back down its ray; it never scales up. Re-pricing an unpriced
/// remainder at a point a caller chose added depth a round trip could collect.
#[test]
fn within_inventory_never_scales_up() {
    let point = ConcentratedCurvePoint { base_reserve: 400_000, quote_reserve: 300_000 };
    let roomy = ConcentratedCurvePoint { base_reserve: 900_000, quote_reserve: 700_000 };
    assert_eq!(point.within_inventory(roomy).unwrap(), point);
    let short = ConcentratedCurvePoint { base_reserve: 200_000, quote_reserve: 700_000 };
    assert_eq!(
        point.within_inventory(short).unwrap(),
        ConcentratedCurvePoint { base_reserve: 200_000, quote_reserve: 150_000 }
    );
}

/// The slot of a dip and the write-off after it.
const DIP_SLOT: u64 = 2;

/// The pool of the 3x-dip liveness report: 5,000M a side with 30 bps fees,
/// oracle-guided at `lambda` (0: native), compounding `compounding` of the
/// LP fee, and 500M single-sided hLP entries on the vaults in `vaults` (1
/// base, 2 quote, 3 both).
fn dip_pool(lambda: u16, compounding: u16, vaults: u8) -> Market {
    let mut m = test_market(5_000_000_000, 5_000_000_000);
    m.config.swap_fee_bps = 30;
    m.config.curve_depth_ema_half_life_ms = 600_000;
    m.config.settlement_divergence_bps = 10_000;
    m.config.amm.compounding_fee_bps = compounding;
    if lambda > 0 {
        let price = spot_e18(&m);
        m.oracle.policy = OraclePolicy { lambda_bps: lambda, adjustment_cap_nad: 2 * NAD, ..OraclePolicy::default() };
        m.oracle.runtime =
            RuntimePricing::bind(m.oracle.policy, OracleObservation { price_e18: price, ..OracleObservation::default() });
        m.checkpoint_oracle_risk_depth(false).unwrap();
    }
    m.observe_current_risk(SLOT).unwrap();
    for (mask, target) in [(1_u8, MarketAsset::Base), (2, MarketAsset::Quote)] {
        if vaults & mask != 0 {
            m.deposit_single_sided(target, 500_000_000, 1).unwrap();
            m.finalize_amm_transition_and_observe_risk(SLOT).unwrap();
        }
    }
    m
}

/// A spot swap at `DIP_SLOT`; `None`, with `m` unchanged, if it is refused.
fn dip_swap(m: &mut Market, asset_in: MarketAsset, amount: u64) -> Option<u64> {
    let mut trial = m.clone();
    let mut prepared = SwapRequest {
        current_slot: DIP_SLOT,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    }
    .prepare(&mut trial)
    .ok()?;
    let out = prepared.quote.amount_out;
    prepared.finalize_state(&mut trial, DIP_SLOT, 0, ProtocolAuctionSplit::default()).ok()?;
    *m = trial;
    Some(out)
}

#[derive(Clone, Copy, Debug)]
enum DipRoute {
    /// `settle_with_amm`: the collateral is sold through the curve and the
    /// shortfall written off in the same swap.
    Amm,
    /// The EMA inventory settlement.
    Emergency,
    /// An external flash full close with a shortfall; the vaults rebuild at
    /// the next swap.
    External,
}

/// Write off a whole leverage position at `DIP_SLOT`. Returns the spot the
/// route keeps (the sale's own endpoint, or the spot before it), or `None`
/// when the route's quote refuses before anything changes, as for a sale
/// the debt side's cash cannot pay.
fn dip_write_off(
    m: &mut Market,
    position: &mut LeveragePosition,
    debt_asset: MarketAsset,
    route: DipRoute,
) -> Result<Option<u128>> {
    let before = spot_e18(m);
    let collateral = position.collateral_amount;
    match route {
        DipRoute::Amm => {
            let allocation =
                m.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(position), debt_asset, position.debt_shares)?;
            let Ok(mut swap) = SwapRequest {
                current_slot: DIP_SLOT,
                current_unix_timestamp: 0,
                asset_in: debt_asset.opposite(),
                reserve_credit: collateral,
                protocol_fee_bps: 0,
            }
            .prepare_with_cash_policy(m, SwapCashPolicy::LiquidationQuote) else {
                return Ok(None);
            };
            let trade_end = swap.quote.reserve_end_price_e18;
            let policy = SwapCashPolicy::SettleLiquidation {
                debt_asset,
                isolated: true,
                full: true,
                shares: allocation.shares,
                principal_removed: allocation.principal,
                debt_reduced: allocation.debt,
                repayment: swap.quote.amount_out.min(allocation.debt),
                junior_loss_cap: None,
            };
            if swap.bind_liquidation(m, policy).is_err() {
                return Ok(None);
            }
            let credit =
                LeverageSwapFeeCredit::from_total_actual_credit(&swap.leverage_quote(), swap.quote.fee.claimable_fee_debit)?;
            let state = swap.apply(m, policy, credit, DIP_SLOT, 0, ProtocolAuctionSplit::default(), None)?;
            assert!(state.lifecycle.socialized_principal_loss > 0, "the fixture needs a write-off");
            Ok(Some(trade_end))
        }
        DipRoute::Emergency => {
            let Ok(mut prepared) = m.prepare_emergency_liquidation(
                &LiquidationPositionRef::Leverage(position),
                debt_asset,
                collateral,
                true,
                fee(),
                fee(),
                fee(),
                0,
                DIP_SLOT,
                0,
            ) else {
                return Ok(None);
            };
            assert!(prepared.quote.loss.principal_written_off > 0, "the fixture needs a write-off");
            m.apply_emergency_liquidation(
                &mut LiquidationPositionMut::Leverage(position),
                debt_asset,
                &mut prepared,
                DIP_SLOT,
                0,
                ProtocolAuctionSplit::default(),
            )?;
            Ok(Some(before))
        }
        DipRoute::External => {
            let Ok(q) =
                m.quote_flash_liquidation(&LiquidationPositionRef::Leverage(position), debt_asset, 0, true, fee(), fee(), fee())
            else {
                return Ok(None);
            };
            let allocation =
                m.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(position), debt_asset, q.debt_shares_to_burn)?;
            let (loss, _) = m.settle_flash_recovery(
                &mut LiquidationPositionMut::Leverage(position),
                debt_asset,
                allocation,
                q.collateral_debit,
                q.repayment,
                true,
                DIP_SLOT,
            )?;
            assert!(loss.principal_written_off > 0, "the fixture needs a write-off");
            Ok(Some(before))
        }
    }
}

/// A write-off at a deep dip with hLP vaults settles on every route, keeps
/// spot, and leaves the pool tradable and exitable. The write-off fits its
/// unpriced remainder to the inventory before the vaults' rebuild, and the
/// rebuild then moves inventory between the vaults and the ordinary LPs. The
/// rebuild's plan priced its point through its own inventory plus that old
/// remainder, which can be negative although the plan's point is not: a
/// 900M/500M close at a 3x dip on the lambda-0.5 pool with both vaults
/// reverted with `BrokenInvariant` (base inventory 20.70e21 nad, remainder
/// -28.55e21), and so did the emergency settlement there, both routes at 4x
/// on the native pool with the vault opposite the debt, at 2x and 3x with a
/// 777.8M debt, and with fee compounding. Fitting the plan's point went
/// through its own unfitted remainder the same way, so once such a write-off
/// settled, the first swap the other way could revert (lambda 0.5, both
/// vaults, compounding, emergency). Both now read the plan's inventory
/// directly. A refused dip or quote skips a case; the witnesses must run.
#[test]
fn a_write_off_at_a_deep_dip_with_hlp_vaults_stays_live() {
    let mut settled = Vec::new();
    let mut failures = Vec::new();
    for lambda in [0_u16, 5_000, 9_999] {
        for compounding in [0_u16, 5_000] {
            for vaults in [1_u8, 2, 3] {
                for debt_asset in [MarketAsset::Quote, MarketAsset::Base] {
                    for (debt, collateral) in [(900_000_000_u64, 500_000_000_u64), (777_777_777, 700_000_001)] {
                        // The native curve reaches the case only at 4x.
                        for dip in if lambda == 0 { &[2_u64, 3, 4][..] } else { &[2, 3][..] } {
                            let dip = *dip;
                            let mut dipped = dip_pool(lambda, compounding, vaults);
                            let position = seeded_position(&mut dipped, debt_asset, debt, collateral);
                            // The guided curve refuses some of these dips.
                            if dip_swap(&mut dipped, debt_asset.opposite(), dip * 5_000_000_000).is_none() {
                                continue;
                            }
                            for route in [DipRoute::Amm, DipRoute::Emergency, DipRoute::External] {
                                let label = format!(
                                    "lambda {lambda} compounding {compounding} vaults {vaults} {debt_asset:?}-debt {debt} {dip}x {route:?}"
                                );
                                let mut m = dipped.clone();
                                let mut position = position.clone();
                                let kept = match dip_write_off(&mut m, &mut position, debt_asset, route) {
                                    Ok(Some(kept)) => kept,
                                    Ok(None) => continue,
                                    Err(e) => {
                                        failures.push(format!("{label}: {e:?}"));
                                        continue;
                                    }
                                };
                                assert!(same_spot(kept, spot_e18(&m)), "{label}: kept {kept}, spot {}", spot_e18(&m));
                                assert!(
                                    m.amm.hlp_funding_base_pricing_offset_nad <= 0 && m.amm.hlp_funding_quote_pricing_offset_nad <= 0,
                                    "{label}: a positive remainder"
                                );
                                let (point, inventory) = (m.ordinary_curve_point_nad().unwrap(), m.ordinary_inventory_point_nad().unwrap());
                                assert!(
                                    point.base_reserve <= inventory.base_reserve && point.quote_reserve <= inventory.quote_reserve,
                                    "{label}: {point:?} beyond {inventory:?}"
                                );
                                m.assert_market_invariants().unwrap_or_else(|e| panic!("{label}: {e:?}"));
                                // Swaps both ways (a hundredth of the priced
                                // input coordinate; an external write-off's
                                // first swap rebuilds the vaults), an LP exit
                                // and each vault's exit.
                                let (priced_base, priced_quote) = priced(&m);
                                for (asset_in, coordinate) in [(MarketAsset::Base, priced_base), (MarketAsset::Quote, priced_quote)] {
                                    let mut t = m.clone();
                                    let amount = u64::try_from(coordinate / 100).unwrap().max(1);
                                    if dip_swap(&mut t, asset_in, amount).is_none() {
                                        failures.push(format!("{label}: {asset_in:?} in"));
                                    }
                                }
                                let ordinary = m.base_side.shares.srlp_supply
                                    - crate::constants::MIN_LIQUIDITY
                                    - m.base_hlp_vault.srlp_shares
                                    - m.quote_hlp_vault.srlp_shares;
                                let mut t = m.clone();
                                t.remove_liquidity(ordinary / 2).unwrap_or_else(|e| panic!("{label}: LP exit {e:?}"));
                                t.finalize_amm_transition_and_observe_risk(DIP_SLOT).unwrap_or_else(|e| panic!("{label}: LP exit {e:?}"));
                                for (target, supply) in [(MarketAsset::Base, m.base_hlp_vault.hlp_supply), (MarketAsset::Quote, m.quote_hlp_vault.hlp_supply)] {
                                    if supply > 0 {
                                        let mut t = m.clone();
                                        t.withdraw_single_sided(target, supply / 2).unwrap_or_else(|e| panic!("{label}: {target:?} hLP exit {e:?}"));
                                        t.finalize_amm_transition_and_observe_risk(DIP_SLOT)
                                            .unwrap_or_else(|e| panic!("{label}: {target:?} hLP exit {e:?}"));
                                    }
                                }
                                settled.push(label);
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // The cases that reverted run here; a refused dip must not skip them.
    for witness in [
        "lambda 5000 compounding 0 vaults 3 Quote-debt 900000000 3x Amm",
        "lambda 5000 compounding 0 vaults 3 Base-debt 900000000 3x Amm",
        "lambda 5000 compounding 0 vaults 3 Quote-debt 900000000 3x Emergency",
        "lambda 5000 compounding 5000 vaults 3 Quote-debt 900000000 3x Amm",
        "lambda 5000 compounding 5000 vaults 3 Quote-debt 900000000 3x Emergency",
        "lambda 5000 compounding 5000 vaults 3 Base-debt 900000000 3x Emergency",
        "lambda 0 compounding 0 vaults 1 Quote-debt 900000000 4x Amm",
        "lambda 0 compounding 0 vaults 2 Base-debt 900000000 4x Emergency",
        "lambda 9999 compounding 0 vaults 3 Quote-debt 777777777 3x Emergency",
    ] {
        assert!(settled.iter().any(|label| label == witness), "{witness} did not run");
    }
}


/// After a loss the priced point can be a small part of the inventory. An LP
/// that leaves or joins then takes or adds its part of both, whatever its size:
/// the price stays and the checkpoint accepts the curve.
#[test]
fn an_lp_exit_or_deposit_keeps_the_price_after_a_loss() {
    let mut states = 0;
    for lambda in [0, 5_000, 9_000, 9_999] {
        for (dip, debt) in [(10, 900_000_000), (15, 900_000_000), (15, 850_000_001), (17, 777_777_777)] {
            let mut m = dip_pool(lambda, 5_000, 3);
            let mut position = seeded_position(&mut m, MarketAsset::Quote, debt, 500_000_000);
            // The guided curve refuses some of these dips.
            if dip_swap(&mut m, MarketAsset::Base, dip * 1_000_000_000).is_none()
                || !matches!(dip_write_off(&mut m, &mut position, MarketAsset::Quote, DipRoute::Emergency), Ok(Some(_)))
            {
                continue;
            }
            states += 1;
            let price = spot_e18(&m) as f64;
            let label = format!("lambda {lambda} dip {dip} debt {debt}");
            let mut settle = |mut t: Market, what: String| {
                t.finalize_amm_transition_and_observe_risk(DIP_SLOT)
                    .unwrap_or_else(|e| panic!("{label}: {what} refused {e:?}"));
                t.assert_market_invariants().unwrap();
                let moved = (spot_e18(&t) as f64 / price - 1.0).abs();
                assert!(moved < 1e-6, "{label}: {what} moved the price by {moved}");
            };
            let ordinary = m.base_side.shares.srlp_supply
                - crate::constants::MIN_LIQUIDITY
                - m.base_hlp_vault.srlp_shares
                - m.quote_hlp_vault.srlp_shares;
            for percent in [1, 10, 33, 50, 67, 90, 99] {
                let mut t = m.clone();
                t.remove_liquidity(ordinary / 100 * percent).unwrap();
                settle(t, format!("an exit of {percent}%"));
            }
            for divisor in [1_000_000, 10_000, 100] {
                let mut t = m.clone();
                let part = |asset| u64::try_from(m.curve_reserve(asset).unwrap()).unwrap() / divisor + 2;
                t.add_liquidity(part(MarketAsset::Base), part(MarketAsset::Quote)).unwrap();
                settle(t, format!("a deposit of 1/{divisor}"));
            }
        }
    }
    assert!(states >= 10, "only {states} dips settled");
}

mod depth_refill {
    include!("depth_refill.rs");
}

mod amm_depth_per_share {
    include!("amm_depth_per_share.rs");
}
