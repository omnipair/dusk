use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::fees -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn fees() {
    let mut v = Vectors::new("fees");
    for _ in 0..800 * v.scale {
        divergence(&mut v);
        volatility(&mut v);
        let (amount, total, bps) = (v.small(64), v.small(64), v.rng.gen_range(0..=10_001_u16));
        vector!(v, "base_fee", [amount, u64::from(bps)], base_fee_amount_ceil(amount, bps)? => out => [out]);
        vector!(v, "fee_budget", [amount, u64::from(bps)], gross_fee_budget_floor(amount, bps)? => out => [out]);
        vector!(v, "marginal_cap", [bps], fee_share_cap_to_marginal_rate_nad(bps)? => out => [out]);
        vector!(v, "effective_rate", [amount, total], effective_rate_floor_nad(amount, total)? => out => [out]);
    }
}

/// `max` for a potential the program saturated.
fn saturating((value, saturated): (u128, bool)) -> [String; 1] {
    [if saturated { "max".into() } else { value.to_string() }]
}

fn divergence(v: &mut Vectors) {
    let center = v.small(64);
    let (free, near) = (v.small(64), v.near(center.into(), 3.0).min(u64::MAX.into()) as u64);
    let coefficient = v.near(NAD.into(), 6.0) as u64;
    let coefficient = v.pick(&[coefficient, coefficient, 0, NAD * 100]);
    for outward in [free, near] {
        v.line("potential", &[outward, center, coefficient], || {
            Ok(saturating(uncapped_divergence_state_potential_raw_saturating(
                outward,
                center,
                coefficient,
            )?)
            .to_vec())
        });
        vector!(v, "marginal_rate", [center, outward, coefficient],
            uncapped_divergence_marginal_rate_raw_nad(center, outward, coefficient)? => out => [out]);
    }
    let cap_bps = v.rng.gen_range(0..=5_001_u16);
    v.line("huber_threshold", &[center, coefficient, u64::from(cap_bps)], || {
        let cap = fee_share_cap_to_marginal_rate_nad(cap_bps)?;
        let potential = PreparedDivergenceStatePotential::new(center, coefficient, cap)?;
        Ok(vec![potential.huber_threshold_outward_raw.to_string()])
    });
    // Starts on both sides of the center.
    let start = v.near(center.into(), 1.0).min(u64::MAX.into()) as u64;
    let amount = v.near(center.into(), 3.0).min(u64::MAX.into()) as u64;
    let end = start.saturating_add(amount);
    v.line(
        "path_fee",
        &[center, start, end, coefficient, u64::from(cap_bps)],
        || Ok(saturating(gross_path_divergence_fee_raw(center, start, end, coefficient, cap_bps)?).to_vec()),
    );
}

fn volatility(v: &mut Vectors) {
    let (signal, coefficient) = (v.int(128), v.small(64));
    let (small, usual) = (v.int(34), v.near(NAD.into(), 5.0) as u64);
    for (signal, coefficient) in [(signal, coefficient), (small, usual)] {
        vector!(v, "asymptotic", [signal, u128::from(coefficient)],
            asymptotic_scaled_rate_nad(signal, coefficient)? => out => [out]);
    }
    let (accumulator, last, half_life) = (v.small(40), v.small(40), 200 * v.small(16));
    let current = (last + v.small(12)).saturating_sub(v.small(3));
    vector!(v, "decay_volatility", [accumulator, last, current, half_life],
        decay_volatility_nad(accumulator, last, current, half_life)? => out => [out]);
    let start = v.int(128);
    let end = v.near(start, 0.2);
    let (shock, cap) = (v.small(36), v.small(36));
    vector!(v, "volatility_after", [u128::from(accumulator), start, end, u128::from(shock), u128::from(cap)],
        volatility_after_success_nad(accumulator, start, end, shock, cap)? => out => [out]);
}
