use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::launch -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn launch() {
    let mut v = Vectors::new("launch");
    for _ in 0..20_000 * v.scale {
        fee(&mut v);
    }
}

/// The base fee of one swap in a market with random launch settings.
fn fee(v: &mut Vectors) {
    let mut config = MarketConfig {
        swap_fee_bps: v.pick(&[1, 30, 100, 300]),
        start_time: 1_000_000,
        ..MarketConfig::default()
    };
    let base = config.swap_fee_bps;
    let duration = |v: &mut Vectors| v.pick(&[1, 7, 60, 3_600, 86_400, MAX_LAUNCH_FEE_DURATION_SECONDS]);
    let mode = v.pick(&[0, 1, 1, 2, 2]);
    let steps = mode > 0 && v.rng.gen();
    if mode > 0 {
        config.amm.launch_fee_decay_mode = [LAUNCH_FEE_DECAY_LINEAR, LAUNCH_FEE_DECAY_EXPONENTIAL][mode - 1];
        config.amm.launch_fee_start_bps = v.rng.gen_range(base + 1..=5_000);
        config.amm.launch_fee_duration_seconds = duration(v);
    }
    if steps {
        config.amm.launch_market_price_step_bps = v.near(500, 3.0) as u16;
        config.amm.launch_market_number_of_periods = v.rng.gen_range(1..=64);
        config.amm.launch_market_reduction_factor_bps = v.rng.gen_range(1..10_000);
    }
    let limited = v.rng.gen();
    if limited {
        config.amm.launch_rate_limit_asset = v.pick(&[LAUNCH_RATE_LIMIT_ASSET_BASE, LAUNCH_RATE_LIMIT_ASSET_QUOTE]);
        config.amm.launch_rate_limit_reference_nad = 1 + v.small(50);
        config.amm.launch_rate_limit_increment_bps = 1 + v.small(10) as u16;
        config.amm.launch_rate_limit_max_fee_bps =
            v.rng.gen_range(base.max(config.amm.launch_fee_start_bps) + 1..=5_001);
        config.amm.launch_rate_limit_duration_seconds = duration(v);
    }
    let amm = config.amm;
    // Around either window's end, the start, and anything between.
    let window = v.pick(&[amm.launch_fee_duration_seconds, amm.launch_rate_limit_duration_seconds]);
    let elapsed = match v.pick(&[0, 1, 2, 2, 2]) {
        0 => window as i64 + v.pick(&[-1, 0, 1]),
        1 => v.pick(&[-1_000_000, -1, 0, 1]),
        _ => v.rng.gen_range(0..=window) as i64,
    };
    let reference = 1 + v.int(100);
    let current = match v.pick(&[0, 1, 1, 1]) {
        0 => 1 + v.int(100),
        _ => v.near(reference, 3.0).max(1),
    };
    let offset = v.pick(&[0, 0, 1]) * v.rng.gen_range(0..=amm.launch_market_number_of_periods);
    let gross = match v.pick(&[0, 1, 1, 1]) {
        0 => v.int(120),
        _ => v.near(u128::from(amm.launch_rate_limit_reference_nad), 5.0),
    };
    let asset = v.pick(&[MarketAsset::Base, MarketAsset::Quote]);
    let launched = if amm.launch_rate_limit_asset == LAUNCH_RATE_LIMIT_ASSET_BASE {
        MarketAsset::Base
    } else {
        MarketAsset::Quote
    };
    // The price schedule treats Base as the launch token: its price is the
    // current one, as the removed quote-only fee setting had it.
    let (price, first) = (current, reference);
    vector!(
        v,
        "launch_fee",
        [
            base,
            mode,
            amm.launch_fee_start_bps,
            amm.launch_fee_duration_seconds,
            amm.launch_market_price_step_bps,
            amm.launch_market_number_of_periods,
            amm.launch_market_reduction_factor_bps,
            offset,
            amm.launch_rate_limit_reference_nad,
            amm.launch_rate_limit_increment_bps,
            amm.launch_rate_limit_max_fee_bps,
            amm.launch_rate_limit_duration_seconds,
            u8::from(asset != launched),
            gross,
            price,
            first,
            elapsed.max(0),
        ],
        {
            config.effective_base_fee_bps_for_swap_at(
                asset,
                gross,
                config.start_time + elapsed,
                current,
                reference,
                offset,
            )?
        } => fee => [fee]
    );
}
