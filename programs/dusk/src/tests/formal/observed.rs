use super::*;
use crate::{
    constants::MIN_LIQUIDITY,
    state::{Market, MarketConfig, Risk},
};

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::observed -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn observed() {
    let mut v = Vectors::new("observed");
    for _ in 0..2_000 * v.scale {
        reports(&mut v);
        ceilings(&mut v);
        refreshes(&mut v);
    }
}

/// A price and a confidence as a feed may publish them, sometimes with a band that reaches zero.
fn report(v: &mut Vectors) -> (u64, u64) {
    let price = v.small(63).max(1);
    let share = v.pick(&[0, 1, 10, 50, 100, 1_000, 9_999, 10_000, 20_000]);
    let confidence = (u128::from(price) * share / 10_000) as u64;
    (price, confidence.min(price - 1 + v.pick(&[0, 0, 0, 1])))
}

/// One or two reports through the whole reader, and the ratio by itself.
fn reports(v: &mut Vectors) {
    let two = v.rng.gen::<bool>();
    let (base, quote) = (report(v), report(v));
    let exponents = [0, 1].map(|_| v.rng.gen_range(-18..=18_i32));
    let bps = v.pick(&[1_u16, 100, 1_000, 9_999]);
    let account = |id: u8, (price, confidence): (u64, u64), exponent: i32| {
        let mut data = pyth([id; 32], price as i64, Verification::Full, 995, 95);
        data[81..89].copy_from_slice(&confidence.to_le_bytes());
        data[89..93].copy_from_slice(&exponent.to_le_bytes());
        FeedAccount {
            key: Pubkey::new_from_array([id; 32]),
            owner: PYTH_RECEIVER,
            lamports: 1,
            data,
        }
    };
    let mut accounts = [account(1, base, exponents[0]), account(2, quote, exponents[1])];
    let mut policy = OraclePolicy {
        format: PYTH_DIRECT_V3,
        provider: PYTH_RECEIVER,
        base_account: accounts[0].key,
        base_feed_id: [1; 32],
        lambda_bps: 5_000,
        adjustment_cap_nad: 2 * NAD,
        max_age_seconds: 30,
        max_age_slots: 20,
        max_confidence_bps: bps,
        ..OraclePolicy::default()
    };
    // A direct price is a ratio to one.
    let (mut second, mut exponent) = ((1, 0), exponents[0]);
    if two {
        policy.format = PYTH_RATIO_V2;
        policy.quote_account = accounts[1].key;
        policy.quote_feed_id = [2; 32];
        (second, exponent) = (quote, exponents[0] - exponents[1]);
    }
    policy.validate().unwrap();
    let input = [
        base.0.into(),
        base.1.into(),
        second.0.into(),
        second.1.into(),
        i128::from(exponent),
        bps.into(),
    ];
    let infos = accounts.each_mut().map(|account| account.info());
    v.line("observe", &input, || {
        let read = policy.read(&infos, &clock(), Pubkey::default(), Pubkey::default())?;
        Ok(vec![read.price_e18.to_string(), read.confidence_e18.to_string()])
    });

    let (base, quote, up) = (v.small(64), v.small(64), v.rng.gen::<bool>());
    let exponent = v.rng.gen_range(-36..=36_i32);
    v.line(
        "feed_ratio",
        &[base.into(), quote.into(), i128::from(exponent), up.into()],
        || Ok(vec![ratio_price(base, quote, exponent, up)?.to_string()]),
    );
}

/// The ceiling on the depth of a guided curve, recorded and read.
fn ceilings(v: &mut Vectors) {
    let mut market = Market::current_layout();
    market.oracle.policy.lambda_bps = 5_000;
    market.amm.initialized = true;
    let bits = v.pick(&[11, 40, 62]);
    let ordinary = v.small(bits);
    let vaults = [0, 1].map(|_| if v.rng.gen() { 0 } else { v.small(60) });
    market.base_side.shares.srlp_supply = ordinary + vaults[0] + vaults[1];
    market.base_hlp_vault.srlp_shares = vaults[0];
    market.quote_hlp_vault.srlp_shares = vaults[1];
    let near = v.near(ordinary.into(), 0.5) as u64;
    let other = v.small(62);
    let supply = v.pick(&[0, ordinary, ordinary, near, near, other]);
    let tail = v.int(128);
    let live = v.near(tail, 0.3).max(1);
    let far = v.int(128);
    let live = v.pick(&[live, live, live, tail, far]);
    market.oracle.recognized_tail_liquidity = tail;
    market.oracle.recognized_ordinary_supply = supply;
    market.amm.concentrated_curve_cache.tail_liquidity = live;
    let total = v.int(128);
    v.line("recognized", &[tail, supply.into(), live, total], || {
        Ok(vec![market.recognized_oracle_depth(total)?.to_string()])
    });
    let loss = v.rng.gen::<bool>();
    let whole = market.base_side.shares.srlp_supply;
    assert_eq!(MIN_LIQUIDITY, 1_000);
    v.line(
        "ceiling",
        &[tail, supply.into(), whole.into(), ordinary.into(), live, loss.into()],
        || {
            market.checkpoint_oracle_risk_depth(loss)?;
            Ok(vec![
                market.oracle.recognized_tail_liquidity.to_string(),
                market.oracle.recognized_ordinary_supply.to_string(),
            ])
        },
    );
}

/// A few observations in a row, each followed by the cap at the price its trade started from.
fn refreshes(v: &mut Vectors) {
    let half = NAD as i32 / 2;
    let level = v.int(100).max(1);
    let unset = v.rng.gen_bool(0.1);
    let price = |v: &mut Vectors| {
        if unset && v.rng.gen() {
            0
        } else {
            v.near(level, 0.2).max(1)
        }
    };
    let mut risk = Risk {
        base_price_ema_e18: price(v),
        quote_price_ema_e18: price(v),
        directional_base_price_ema_e18: price(v),
        directional_quote_price_ema_e18: price(v),
        cached_spot_base_price_e18: price(v),
        cached_spot_quote_price_e18: price(v),
        observed_curve_depth_nad: price(v),
        curve_depth_ema_nad: price(v),
        admission_curve_depth_nad: price(v),
        last_snapshot_slot: v.small(40),
        ..Risk::default()
    };
    for remainder in [
        &mut risk.base_price_ema_remainder_nad,
        &mut risk.quote_price_ema_remainder_nad,
        &mut risk.directional_base_price_ema_remainder_nad,
        &mut risk.directional_quote_price_ema_remainder_nad,
    ] {
        *remainder = v.pick(&[0, -half, half - 1]);
        if v.rng.gen() {
            *remainder = v.rng.gen_range(-half..half);
        }
    }
    let mut config = MarketConfig::default();
    for life in [
        &mut config.ema_half_life_ms,
        &mut config.directional_ema_half_life_ms,
        &mut config.curve_depth_ema_half_life_ms,
    ] {
        *life = 60_000 + v.small(31);
    }
    let fields = |r: &Risk| -> Vec<i128> {
        vec![
            r.base_price_ema_e18 as i128,
            r.base_price_ema_remainder_nad.into(),
            r.directional_base_price_ema_e18 as i128,
            r.directional_base_price_ema_remainder_nad.into(),
            r.cached_spot_base_price_e18 as i128,
            r.quote_price_ema_e18 as i128,
            r.quote_price_ema_remainder_nad.into(),
            r.directional_quote_price_ema_e18 as i128,
            r.directional_quote_price_ema_remainder_nad.into(),
            r.cached_spot_quote_price_e18 as i128,
            r.observed_curve_depth_nad as i128,
            r.curve_depth_ema_nad as i128,
            r.admission_curve_depth_nad as i128,
            r.last_snapshot_slot.into(),
        ]
    };
    for _ in 0..4 {
        let base = v.near(risk.cached_spot_base_price_e18.max(1), 0.05).max(1);
        let quote = v.near(risk.cached_spot_quote_price_e18.max(1), 0.05).max(1);
        let depth = v.near(risk.observed_curve_depth_nad.max(1), 0.3).max(1);
        let elapsed = v.small(20);
        let slot = risk.last_snapshot_slot + v.pick(&[0, 1, elapsed, elapsed]);
        let close = v.near(base, 0.01);
        let start = v.pick(&[0, base, close, close]);
        let mut input = fields(&risk);
        input.extend([
            config.ema_half_life_ms.into(),
            config.directional_ema_half_life_ms.into(),
            config.curve_depth_ema_half_life_ms.into(),
            base as i128,
            quote as i128,
            depth as i128,
            slot.into(),
            start as i128,
        ]);
        let mut next = None;
        v.line("risk_refresh", &input, || {
            let mut out = risk.refreshed(base, quote, depth, &config, slot)?;
            out.cap_at_trade_start(start, base)?;
            next = Some(out);
            Ok(fields(&out).iter().map(|x| x.to_string()).collect())
        });
        match next {
            Some(out) => risk = out,
            None => break,
        }
    }
}
