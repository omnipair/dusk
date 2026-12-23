// The recorded curve depth per share (`AmmState::curve_depth_per_share_nad`)
// is the baseline the recenter controller funds impairment against. A trade
// that re-hedges an hLP vault mints or burns srLP, which changes depth per
// share at an unchanged curve, so every such trade records it again.
use super::*;

fn live_depth(m: &Market) -> u128 {
    m.amm.concentrated_curve_cache.tail_liquidity + m.amm.concentrated_curve_cache.concentrated_liquidity
}

/// Depth per share from the live cache and the live srLP supply.
fn fresh_depth_per_share(m: &Market) -> u128 {
    m.curve_depth_per_share_nad(live_depth(m)).unwrap()
}

fn swap_slot(m: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64) -> Option<u64> {
    let mut trial = m.clone();
    let mut prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    }
    .prepare(&mut trial)
    .ok()?;
    let out = prepared.quote.amount_out;
    prepared
        .finalize_state(&mut trial, slot, 0, ProtocolAuctionSplit::default())
        .ok()?;
    *m = trial;
    Some(out)
}

/// The swap path's frames are deep in a debug build; run on a large stack.
fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

/// `hlp_pool` with both mints at `decimals` and a quote hLP vault of `vault`,
/// every amount multiplied by `scale`.
fn quote_vault_pool(amplification: u64, vault: u64, decimals: u8, scale: u64) -> Market {
    let mut m = test_market(1_000_000 * scale, 1_000_000 * scale);
    m.base_side.asset_decimals = decimals;
    m.quote_side.asset_decimals = decimals;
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
    m.deposit_single_sided(MarketAsset::Quote, vault * scale, 1).unwrap();
    m.finalize_amm_transition_and_observe_risk(0).unwrap();
    m.assert_market_invariants().unwrap();
    m
}

/// The best one-trade profit, valued in quote at `price_e18`, of trading the
/// curve back toward that price (both mints share one decimal count).
fn best_trade_at(m: &Market, price_e18: u128, slot: u64) -> i128 {
    let value = |base: u64| -> i128 { (u128::from(base) * price_e18 / PRICE_SCALE) as i128 };
    let profit = |asset_in: MarketAsset, amount: u64| -> i128 {
        let mut t = m.clone();
        match swap_slot(&mut t, asset_in, amount.max(1), slot) {
            Some(out) => match asset_in {
                MarketAsset::Base => i128::from(out) - value(amount.max(1)),
                MarketAsset::Quote => value(out) - i128::from(amount.max(1)),
            },
            None => i128::MIN,
        }
    };
    let mut best = 0_i128;
    for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
        let (mut lo, mut hi) = (1_u64, m.side(asset_in.opposite()).reserves.cash_reserve / 2);
        while hi - lo > 2.max(lo / 10_000) {
            let a = lo + (hi - lo) / 3;
            let b = hi - (hi - lo) / 3;
            if profit(asset_in, a) < profit(asset_in, b) {
                lo = a;
            } else {
                hi = b;
            }
        }
        best = best.max(profit(asset_in, lo));
    }
    best
}

struct Decision {
    recorded: u128,
    fresh: u128,
    moved: bool,
    fresh_after: u128,
    spot_before: u128,
    spot_after: u128,
    arbitrage: i128,
}

/// A genuine rise: `pushes` quote-in swaps of `push`, one per slot. After
/// `wait` quiet slots the next slot's first operation runs the controller
/// (no bucket, no protected profit). `refresh` first brings the record up to
/// date, as any inventory checkpoint would. Arbitrage is valued at the spot
/// the market had before the decision.
#[allow(clippy::too_many_arguments)]
fn decide_after_rise(
    amplification: u64,
    vault: u64,
    decimals: u8,
    fee_bps: u16,
    step_nad: u64,
    pushes: u64,
    push: u64,
    refresh: bool,
) -> Decision {
    let scale = 1_000;
    let mut m = quote_vault_pool(amplification, vault, decimals, scale);
    m.config.swap_fee_bps = fee_bps;
    m.config.amm.adjustment_step_nad = step_nad;
    for k in 0..pushes {
        swap_slot(&mut m, MarketAsset::Quote, push * scale, SLOT + k).unwrap();
    }
    let slot = SLOT + pushes + 3_000;
    if refresh {
        m.checkpoint_amm_neutral_inventory_raw(slot - 1, None).unwrap();
    }
    assert_eq!(m.base_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(m.quote_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(m.amm.spendable_protected_profit_nad(), 0);
    let recorded = m.amm.curve_depth_per_share_nad;
    let fresh = fresh_depth_per_share(&m);
    let spot_before = m.current_concentrated_spot_price_e18().unwrap().unwrap();
    m.prepare_amm_for_swap(slot).unwrap();
    let moved = m.advance_one_amm_controller_target(slot).unwrap();
    Decision {
        recorded,
        fresh,
        moved,
        fresh_after: fresh_depth_per_share(&m),
        spot_before,
        spot_after: m.current_concentrated_spot_price_e18().unwrap().unwrap(),
        arbitrage: best_trade_at(&m, spot_before, slot),
    }
}

/// On a market whose mints both carry the amount scale's decimals (12/12
/// here) a re-hedging swap rebuilds no curve cache. Eight 5% buys raise depth
/// per share by over 6% as the vault burns srLP; the record follows each one,
/// keeps the protected buffer, and equals what a full refresh records.
#[test]
fn swaps_that_rehedge_hlp_record_the_new_depth_per_share() {
    big_stack(|| {
        let mut m = quote_vault_pool(4, 300_000, 12, 1_000);
        m.amm.protected_floor_per_share_nad -= 1_000_000;
        let start = m.amm.curve_depth_per_share_nad;
        let buffer = m.amm.spendable_protected_profit_nad();
        assert!(buffer >= 1_000_000);
        for asset_in in [MarketAsset::Quote, MarketAsset::Base] {
            // One slot, so the controller cannot move the center between.
            for k in 0..8_u64 {
                let supply = m.base_side.shares.srlp_supply;
                swap_slot(&mut m, asset_in, 50_000_000, SLOT).unwrap();
                assert_ne!(m.base_side.shares.srlp_supply, supply);
                assert_eq!(m.amm.curve_depth_per_share_nad, fresh_depth_per_share(&m), "swap {k}");
                assert_eq!(m.amm.spendable_protected_profit_nad(), buffer, "swap {k}");
            }
            if asset_in == MarketAsset::Quote {
                assert!(m.amm.curve_depth_per_share_nad > start + start * 6 / 100);
            }
        }
        let recorded = m.amm.curve_depth_per_share_nad;
        m.checkpoint_amm_neutral_inventory_raw(SLOT, None).unwrap();
        assert!(m.amm.curve_depth_per_share_nad.abs_diff(recorded) <= recorded / 1_000_000);
    });
}

/// Trending flow (one 2% buy per slot, a 0.1% step, no bucket and no
/// protected profit) funds no recenter, so none commits, at any decimals. The
/// first swap after a vault activates is the first of each run.
#[test]
fn trending_flow_commits_no_unfunded_recenter() {
    big_stack(|| {
        for decimals in [6_u8, 9, 12] {
            let mut m = quote_vault_pool(4, 600_000, decimals, 1_000);
            let center = m.amm.center_price_e18;
            for k in 0..30_u64 {
                swap_slot(&mut m, MarketAsset::Quote, 20_000_000, SLOT + k).unwrap();
                assert_eq!(m.amm.center_price_e18, center, "{decimals} decimals, slot {k}");
            }
        }
    });
}

/// With neither a bucket nor protected profit the controller refuses an
/// impairing move, whether or not a checkpoint refreshed the record after the
/// trades that wanted it, and the next trader finds no arbitrage.
#[test]
fn an_unfunded_impairing_recenter_is_refused_after_a_rehedge() {
    big_stack(|| {
        for (amplification, fee_bps, pushes, push) in [
            (20_u64, 1_u16, 1_u64, 150_000_u64),
            (4, 1, 1, 50_000),
            (4, 30, 8, 50_000),
        ] {
            for refresh in [false, true] {
                let decision = decide_after_rise(amplification, 600_000, 12, fee_bps, NAD / 100, pushes, push, refresh);
                assert_eq!(decision.recorded, decision.fresh);
                assert!(!decision.moved);
                assert_eq!(decision.fresh_after, decision.fresh);
                assert_eq!(decision.spot_after, decision.spot_before);
                assert_eq!(decision.arbitrage, 0);
            }
        }
    });
}
