use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::borrow_controller -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn borrow_controller() {
    use crate::transitions::tranches::{MAX_BORROW_HALF_LIFE_MS, MIN_BORROW_HALF_LIFE_MS};
    let mut v = Vectors::new("borrow_controller");
    for _ in 0..1_000 * v.scale {
        let (short, middle, long) = (
            v.small(36),
            v.rng.gen_range(MIN_BORROW_HALF_LIFE_MS..=MAX_BORROW_HALF_LIFE_MS),
            1,
        );
        let half_life = v.pick(&[
            middle,
            middle,
            middle,
            MIN_BORROW_HALF_LIFE_MS,
            MAX_BORROW_HALF_LIFE_MS,
            short.max(long),
        ]);
        let wide = v.small(64);
        let elapsed = v.near(half_life as u128, 6.0) as u64;
        let elapsed = v.pick(&[wide, elapsed, elapsed, half_life, half_life * 2]);
        vector!(v, "growth_factor", [elapsed, half_life], fractional_factor(elapsed, half_life)? => out => [out]);
        let start = v.int(94);
        for rising in [true, false] {
            vector!(v, "evolve", [start, elapsed as u128, half_life as u128, rising as u128],
                evolve(start, elapsed, half_life, rising)? => out => [out]);
        }
        let high = v.int(94);
        // The crossing now stops early once it is past `elapsed`; an elapsed of
        // u64::MAX never stops it, so it returns the whole crossing time.
        vector!(v, "crossing", [high, start, half_life as u128],
            half_life_crossing_ms(high, start, half_life, u64::MAX)? => out => [out]);

        let (junior, debt, utilization) = (v.int(128), v.int(128), v.rng.gen_range(0..=10_010));
        vector!(v, "coverage", [junior, debt, utilization as u128],
            coverage_signal_nad(junior, debt, utilization)?
                => out => [out.map_or(-1, |s| s.min(i128::MAX as u128) as i128)]);
        whole_step(&mut v, half_life, elapsed);
    }
}

fn whole_step(v: &mut Vectors, half_life_ms: u64, elapsed: u64) {
    let lower_signal_nad = 1 + v.small(40);
    let lower_utilization_bps = v.rng.gen_range(0..9_998);
    let config = RiskRateConfig {
        lower_signal_nad,
        upper_signal_nad: lower_signal_nad + 1 + v.small(40),
        lower_utilization_bps,
        upper_utilization_bps: v.rng.gen_range(lower_utilization_bps + 1..9_999),
        half_life_ms,
        initial_apr_nad: MINIMUM_BORROW_APR_NAD,
    };
    // Rates from below the floor to above the ceiling of 2^64 * 1e9, about 2^94.
    let (free, floor) = (v.int(95), v.near(10_u128.pow(16), 4.0));
    let previous = v.pick(&[free, floor]);
    let near_band = v.near(u128::from(config.upper_signal_nad), 1.0);
    let signal = v.pick(&[
        None,
        Some(0),
        Some(near_band),
        Some(1 << 60),
        Some(u128::from(lower_signal_nad)),
    ]);
    let utilization_bps = v.rng.gen_range(0..=10_000);
    let input = [
        u128::from(config.lower_signal_nad),
        u128::from(config.upper_signal_nad),
        u128::from(config.lower_utilization_bps),
        u128::from(config.upper_utilization_bps),
        u128::from(half_life_ms),
        previous,
        u128::from(signal.is_some()),
        signal.unwrap_or(0),
        u128::from(utilization_bps),
        u128::from(elapsed),
    ];
    v.line("risk_rate", &input, || {
        let signal = RiskRateInput {
            signal_nad: signal,
            utilization_bps,
        };
        let out = accrue_risk_rate(&config, previous, signal, elapsed)?;
        Ok(vec![out.end_apr_e18.to_string(), out.integrated_apr_nad_ms.to_string()])
    });
}
