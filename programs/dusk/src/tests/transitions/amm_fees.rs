use super::*;
use crate::constants::PRICE_SCALE;
use proptest::strategy::Strategy;

fn price(integer: u64) -> u128 {
    u128::from(integer) * PRICE_SCALE
}

const DIVERGENCE_CAP_BPS: u16 = 2_000;

fn default_config() -> DynamicFeeConfig {
    DynamicFeeConfig {
        base_fee_bps: 10,
        divergence_fee_share_cap_bps: DIVERGENCE_CAP_BPS,
        volatility_fee_share_cap_bps: 2_000,
        divergence_coefficient_nad: NAD / 10, // 10% near-center coefficient
        volatility_coefficient_nad: NAD / 20, // 5% of volatility pressure near zero
        volatility_half_life_ms: 4_000,
        volatility_shock_cap_nad: NAD / 5,
        volatility_accumulator_cap_nad: NAD,
    }
}

fn pre(center_price_e18: u128, volatility: u64, slot: u64) -> DynamicFeePreState {
    DynamicFeePreState {
        center_price_e18,
        volatility_accumulator_nad: volatility,
        volatility_last_update_slot: slot,
    }
}

fn path(
    amount: u64,
    start_price_e18: u128,
    end_price_e18: u128,
    slot: u64,
    divergence_surcharge_amount: u64,
) -> DynamicFeePath {
    DynamicFeePath {
        amount_in: amount,
        start_price_e18,
        end_price_e18,
        current_slot: slot,
        divergence_surcharge_amount,
    }
}

#[test]
fn symmetric_distance_is_direction_independent() {
    assert_eq!(
        symmetric_ratio_distance_nad(200, 100).unwrap(),
        NAD as u128
    );
    assert_eq!(
        symmetric_ratio_distance_nad(100, 200).unwrap(),
        NAD as u128
    );
}

#[test]
fn trend_charges_invariant_coordinate_divergence_potential() {
    let q0 = 1_000_000_u128;
    let outward_fee =
        outward_divergence_fee_potential_nad(q0, q0, q0 + 50_000, NAD / 10, DIVERGENCE_CAP_BPS).unwrap() as u64;
    let quote = quote_dynamic_fee(
        default_config(),
        pre(price(100), 0, 10),
        path(50_000, price(100), price(110), 10, outward_fee),
    )
    .unwrap();

    assert!(outward_fee > 0);
    assert!(quote.divergence_surcharge_amount > 0);
    assert!(quote.divergence_surcharge_amount <= outward_fee);
    assert!(quote.divergence_rate_nad > 0);
    assert_eq!(quote.volatility_rate_nad, 0);
    assert_eq!(quote.post_success_volatility_nad, NAD / 10);
    assert!(quote.total_fee_amount < 50_000);
}

#[test]
fn restorative_and_center_crossing_coordinates_only_charge_outward_flow() {
    let q0 = 1_000_000_u128;
    let coefficient = NAD / 10;
    let restorative =
        outward_divergence_fee_potential_nad(q0, 800_000, 900_000, coefficient, DIVERGENCE_CAP_BPS).unwrap();
    assert_eq!(restorative, 0);

    let crossing =
        outward_divergence_fee_potential_nad(q0, 800_000, 1_100_000, coefficient, DIVERGENCE_CAP_BPS).unwrap();
    let center_to_end =
        outward_divergence_fee_potential_nad(q0, q0, 1_100_000, coefficient, DIVERGENCE_CAP_BPS).unwrap();
    assert_eq!(crossing, center_to_end);

    let outward =
        outward_divergence_fee_potential_nad(q0, 1_100_000, 1_200_000, coefficient, DIVERGENCE_CAP_BPS).unwrap();
    assert!(outward > 0);
}

#[test]
fn test_reference_mul_div_matches_wide_arithmetic_and_saturates_only_the_quotient() {
    let cases = [
        (u128::MAX, u64::MAX as u128, u128::MAX),
        (u128::MAX - 17, 1_u128 << 64, u128::MAX - 31),
        (1_u128 << 127, 3, 7),
    ];
    for (value, numerator, denominator) in cases {
        let (quotient, remainder, saturated) = mul_div_rem_saturating(value, numerator, denominator).unwrap();
        let product = U512::from(value) * U512::from(numerator);
        let reference_quotient = product / U512::from(denominator);
        let reference_remainder = product % U512::from(denominator);
        assert!(!saturated);
        assert_eq!(U512::from(quotient), reference_quotient);
        assert_eq!(U512::from(remainder), reference_remainder);
    }

    let (_, _, saturated) = mul_div_rem_saturating(u128::MAX, u128::MAX, 1).unwrap();
    assert!(saturated);
}

#[test]
fn test_reference_mul_div_fallback_is_bounded_by_the_q48_multiplier_width() {
    let numerator = 3 * Q48;
    let (quotient, _, saturated) = mul_div_rem_saturating(u128::MAX - 1, numerator, u128::MAX).unwrap();
    let iterations = u128::BITS - numerator.leading_zeros();

    assert!(!saturated);
    assert_eq!(quotient, numerator - 1);
    assert_eq!(iterations, u128::BITS - numerator.leading_zeros());
    assert!(iterations <= 50);
}

#[test]
fn analytical_reference_u64_coordinates_finish_gcd_well_inside_the_hard_bound() {
    // Consecutive Fibonacci numbers are the Euclidean algorithm's worst case.
    let center = 7_540_113_804_746_346_429_u128;
    let outward = 4_660_046_610_375_530_309_u128;
    let _ = outward_divergence_marginal_rate_nad(center, center + outward, NAD, DIVERGENCE_CAP_BPS).unwrap();
    let (mut a, mut b) = (center, outward);
    let mut iterations = 0;
    while b != 0 {
        (a, b) = (b, a % b);
        iterations += 1;
    }

    assert!(iterations > 80);
    assert!(iterations < 96);
    assert!(iterations < MAX_EUCLID_GCD_ITERATIONS);
}

#[test]
fn additive_potential_telescopes_across_split_monotonic_path() {
    let mut config = default_config();
    config.base_fee_bps = 0;
    config.volatility_coefficient_nad = 0;

    let q0 = 1_000_000_u128;
    let whole_potential = outward_divergence_fee_potential_nad(
        q0,
        q0,
        1_200_000,
        config.divergence_coefficient_nad,
        config.divergence_fee_share_cap_bps,
    )
    .unwrap() as u64;
    let first_potential = outward_divergence_fee_potential_nad(
        q0,
        q0,
        1_100_000,
        config.divergence_coefficient_nad,
        config.divergence_fee_share_cap_bps,
    )
    .unwrap() as u64;
    let second_potential = outward_divergence_fee_potential_nad(
        q0,
        1_100_000,
        1_200_000,
        config.divergence_coefficient_nad,
        config.divergence_fee_share_cap_bps,
    )
    .unwrap() as u64;
    assert_eq!(whole_potential, first_potential + second_potential);

    let whole = quote_dynamic_fee(
        config,
        pre(price(100), 0, 0),
        path(200_000, price(100), price(120), 0, whole_potential),
    )
    .unwrap();
    let first = quote_dynamic_fee(
        config,
        pre(price(100), 0, 0),
        path(100_000, price(100), price(110), 0, first_potential),
    )
    .unwrap();
    let second = quote_dynamic_fee(
        config,
        pre(price(100), 0, 0),
        path(100_000, price(110), price(120), 0, second_potential),
    )
    .unwrap();

    assert_eq!(whole.total_fee_amount, first.total_fee_amount + second.total_fee_amount);
}

#[test]
fn divergence_marginal_deterioration_is_monotonic_then_huber_capped() {
    let q0 = 1_000_000_u128;
    let step = 250_000_u128;
    let coefficient = NAD;
    let mut segment_fees = Vec::new();

    for segment in 0_u128..8 {
        let start = q0 + segment * step;
        let end = start + step;
        segment_fees
            .push(outward_divergence_fee_potential_nad(q0, start, end, coefficient, DIVERGENCE_CAP_BPS).unwrap());
    }

    assert!(segment_fees.windows(2).all(|pair| pair[1] >= pair[0]));
    let marginal_cap = fee_share_cap_to_marginal_rate_nad(DIVERGENCE_CAP_BPS).unwrap() as u128;
    assert!(segment_fees.last().copied().unwrap() <= step * marginal_cap / NAD as u128 + 1);
}

#[test]
fn analytical_divergence_marginal_matches_the_convex_additive_potential() {
    let q0 = 1_000_000_000_000_u128;
    let coefficient = NAD / 10;
    let step = q0 / 1_000_000;
    let mut rates = Vec::new();

    for multiple in [0_u128, 1, 10, 100, 1_000, 100_000] {
        let start = q0 + multiple * q0 / 100;
        let rate = outward_divergence_marginal_rate_nad(q0, start, coefficient, DIVERGENCE_CAP_BPS).unwrap();
        rates.push(rate);
        if start > q0 {
            let segment =
                outward_divergence_fee_potential_nad(q0, start, start + step, coefficient, DIVERGENCE_CAP_BPS).unwrap();
            let observed_rate = segment * NAD as u128 / step;
            // The state potential is floored to raw reserve atoms at both
            // endpoints. Differencing can therefore lose up to two atoms
            // before it is rescaled into a marginal NAD rate.
            let potential_rounding_tolerance = 2 * NAD as u128 / step;
            let tolerance = (rate as u128 / 500).max(3) + potential_rounding_tolerance;
            assert!(observed_rate.abs_diff(rate as u128) <= tolerance);
        }
    }

    assert_eq!(rates[0], 0);
    assert!(rates.windows(2).all(|pair| pair[1] >= pair[0]));
    assert_eq!(
        rates.last().copied().unwrap(),
        fee_share_cap_to_marginal_rate_nad(DIVERGENCE_CAP_BPS).unwrap()
    );
}

#[test]
fn divergence_near_center_remains_quadratic_and_far_tail_is_linear() {
    let q0 = 1_000_000_000_000_u128;
    let coefficient = NAD / 10;
    let start_outward = q0 / 100;
    let step = q0 / 10_000;
    let fee = outward_divergence_fee_potential_nad(
        q0,
        q0 + start_outward,
        q0 + start_outward + step,
        coefficient,
        DIVERGENCE_CAP_BPS,
    )
    .unwrap();
    let midpoint = start_outward + step / 2;
    let quadratic_estimate = 4_u128 * coefficient as u128 * midpoint * midpoint * step / (NAD as u128 * q0 * q0);
    assert!(fee.abs_diff(quadratic_estimate) * 100 < quadratic_estimate * 5);

    let far_start = q0 + 1_000 * q0;
    let far_end = far_start + q0;
    let far_fee =
        outward_divergence_fee_potential_nad(q0, far_start, far_end, coefficient, DIVERGENCE_CAP_BPS).unwrap();
    let marginal_cap = fee_share_cap_to_marginal_rate_nad(DIVERGENCE_CAP_BPS).unwrap() as u128;
    assert_eq!(far_fee, q0 * marginal_cap / NAD as u128);
}

#[test]
fn volatility_pressure_is_monotonic_and_asymptotic() {
    let signals = [NAD as u128 / 100, NAD as u128, 100 * NAD as u128, u128::MAX];
    let rates: Vec<u64> = signals
        .iter()
        .map(|signal| asymptotic_scaled_rate_nad(*signal, NAD).unwrap())
        .collect();

    assert!(rates.windows(2).all(|pair| pair[1] > pair[0]));
    assert!(rates.iter().all(|rate| *rate < NAD));
    assert!(rates[3] >= NAD - 1);
}

#[test]
fn configured_maximum_volatility_pressure_has_the_documented_asymptote() {
    let rate = asymptotic_scaled_rate_nad(10 * NAD as u128, 100 * NAD).unwrap();
    assert_eq!(rate, 999_000_999);
    assert!(rate < NAD);
}

#[test]
fn chop_builds_volatility_and_charges_the_reversal() {
    let config = default_config();
    let outward = quote_dynamic_fee(
        config,
        pre(price(100), 0, 10),
        path(1_000_000, price(100), price(110), 10, 0),
    )
    .unwrap();
    assert_eq!(outward.volatility_rate_nad, 0);

    let reversal = quote_dynamic_fee(
        config,
        pre(price(100), outward.post_success_volatility_nad, 10),
        path(1_000_000, price(110), price(100), 10, 0),
    )
    .unwrap();
    assert_eq!(reversal.divergence_rate_nad, 0);
    assert!(reversal.volatility_rate_nad > 0);
    assert!(reversal.volatility_rate_nad < NAD / 200); // p/(1+p) is below its linear approximation.
    assert_eq!(reversal.post_success_volatility_nad, NAD / 5);
}

#[test]
fn volatility_decays_by_half_after_one_half_life() {
    // Ten slots at 200 ms each are one 2,000 ms half-life.
    let decayed = decay_volatility_nad(NAD, 10, 20, 2_000).unwrap();

    // The shared bounded exponential approximation is within one ppm here.
    assert!(decayed.abs_diff(NAD / 2) <= 1_000);
}

#[test]
fn shock_and_accumulator_caps_bound_repeated_moves() {
    let after_first = volatility_after_success_nad(0, price(100), price(200), NAD / 20, NAD / 10).unwrap();
    assert_eq!(after_first, NAD / 20);
    let after_second = volatility_after_success_nad(after_first, price(200), price(100), NAD / 20, NAD / 10).unwrap();
    assert_eq!(after_second, NAD / 10);
    let after_third = volatility_after_success_nad(after_second, price(100), price(200), NAD / 20, NAD / 10).unwrap();
    assert_eq!(after_third, NAD / 10);
}

#[test]
fn composed_fees_respect_component_and_hard_gross_budgets() {
    let mut config = default_config();
    config.base_fee_bps = 1_000;
    config.volatility_coefficient_nad = NAD;
    config.volatility_shock_cap_nad = 0;
    config.volatility_accumulator_cap_nad = NAD;

    let quote = quote_dynamic_fee(
        config,
        pre(price(100), NAD, 0),
        path(1_000_000_000, price(100), price(100), 0, 2_000_000),
    )
    .unwrap();

    assert!(quote.base_fee_amount > 0);
    assert!(quote.volatility_surcharge_amount > 0);
    assert!(quote.divergence_surcharge_amount > 0);
    assert!(quote.divergence_surcharge_amount <= 2_000_000);
    assert!(quote.divergence_surcharge_amount <= gross_fee_budget_floor(1_000_000_000, 2_000).unwrap());
    assert!(quote.volatility_surcharge_amount <= gross_fee_budget_floor(1_000_000_000, 2_000).unwrap());
    assert!(quote.total_fee_amount <= hard_total_fee_budget_floor(1_000_000_000));
    assert!(1_000_000_000 - quote.total_fee_amount >= 1_000_000_000 - hard_total_fee_budget_floor(1_000_000_000));
    assert_eq!(
        quote.dynamic_surcharge_amount,
        quote.divergence_surcharge_amount + quote.volatility_surcharge_amount
    );
}

#[test]
fn composed_fee_components_preserve_positive_input_across_parameter_extremes() {
    let amount_in = 1_000_000_000_000_u64;
    for base_fee_bps in [0_u16, 1, 100, 1_000] {
        for volatility in [0_u64, NAD, 10 * NAD] {
            for volatility_coefficient_nad in [0_u64, NAD, 100 * NAD] {
                let config = DynamicFeeConfig {
                    base_fee_bps,
                    divergence_fee_share_cap_bps: 2_000,
                    volatility_fee_share_cap_bps: 2_000,
                    divergence_coefficient_nad: 100 * NAD,
                    volatility_coefficient_nad,
                    volatility_half_life_ms: 4_000,
                    volatility_shock_cap_nad: 10 * NAD,
                    volatility_accumulator_cap_nad: 10 * NAD,
                };
                let without_divergence = quote_dynamic_fee(
                    config,
                    pre(price(100), volatility, 0),
                    path(amount_in, price(100), price(100), 0, 0),
                )
                .unwrap();
                let executable_before_divergence = amount_in - without_divergence.total_fee_amount;
                let divergence = (executable_before_divergence.saturating_sub(1) / 2)
                    .min(gross_fee_budget_floor(amount_in, config.divergence_fee_share_cap_bps).unwrap());
                let quote = quote_dynamic_fee(
                    config,
                    pre(price(100), volatility, 0),
                    path(amount_in, price(100), price(100), 0, divergence),
                )
                .unwrap();

                assert_eq!(
                    quote.dynamic_surcharge_amount,
                    quote.divergence_surcharge_amount + quote.volatility_surcharge_amount
                );
                assert_eq!(
                    quote.total_fee_amount,
                    quote.base_fee_amount + quote.dynamic_surcharge_amount
                );
                assert!(quote.total_fee_amount <= hard_total_fee_budget_floor(amount_in));
                assert!(amount_in - quote.total_fee_amount >= amount_in - hard_total_fee_budget_floor(amount_in));
                assert!(quote.total_rate_nad < NAD);
            }
        }
    }
}

#[test]
fn one_atom_quotes_either_preserve_input_or_fail_closed() {
    let mut config = default_config();
    config.base_fee_bps = 0;
    config.divergence_coefficient_nad = 0;
    config.volatility_coefficient_nad = 0;
    let free = quote_dynamic_fee(config, pre(price(100), 0, 0), path(1, price(100), price(100), 0, 0)).unwrap();
    assert_eq!(free.total_fee_amount, 0);

    config.volatility_coefficient_nad = u64::MAX;
    config.volatility_accumulator_cap_nad = u64::MAX;
    let volatile = quote_dynamic_fee(
        config,
        pre(price(100), u64::MAX, 0),
        path(1, price(100), price(100), 0, 0),
    )
    .unwrap();
    assert_eq!(volatile.total_fee_amount, 0); // floor rounding leaves the atom executable.

    config.volatility_coefficient_nad = 0;
    config.divergence_coefficient_nad = NAD;
    assert!(quote_dynamic_fee(config, pre(price(100), 0, 0), path(1, price(100), price(101), 0, 1)).is_err());

    config.divergence_coefficient_nad = 0;
    config.base_fee_bps = 1;
    let base_floor = quote_dynamic_fee(config, pre(price(100), 0, 0), path(1, price(100), price(100), 0, 0)).unwrap();
    assert_eq!(base_floor.total_fee_amount, 0);
}

#[test]
fn coefficient_signal_and_coordinate_extremes_saturate_or_fail_closed() {
    let capped = outward_divergence_fee_potential_nad(1, 1, u128::MAX, u64::MAX, 5_000).unwrap();
    assert!(capped < u128::MAX);
    let (capped_fee, saturated) = gross_path_divergence_fee_raw(1, u64::MAX - 1, u64::MAX, u64::MAX, 5_000).unwrap();
    // The split-resistant Huber potential caps this one-atom tail increment.
    assert!(!saturated);
    assert!(capped_fee <= 1);

    let (restorative_fee, restorative_saturated) =
        gross_path_divergence_fee_raw(u64::MAX, u64::MAX - 1, u64::MAX, u64::MAX, 5_000).unwrap();
    assert_eq!(restorative_fee, 0);
    assert!(!restorative_saturated);

    let rate = asymptotic_scaled_rate_nad(u128::MAX, u64::MAX).unwrap();
    assert!(rate < NAD);

    let mut config = default_config();
    config.base_fee_bps = 1_000;
    config.volatility_coefficient_nad = u64::MAX;
    config.volatility_shock_cap_nad = 0;
    config.volatility_accumulator_cap_nad = u64::MAX;
    let quote = quote_dynamic_fee(
        config,
        pre(price(100), u64::MAX, 0),
        path(u64::MAX, price(100), price(100), 0, 0),
    )
    .unwrap();
    assert!(quote.total_fee_amount <= hard_total_fee_budget_floor(u64::MAX));
    assert!(quote.total_rate_nad < NAD);
}

#[test]
fn gross_path_divergence_fee_telescopes_for_high_decimal_raw_reserves() {
    for decimals in [9_u32, 12, 18] {
        let center = 10_u64.pow(decimals);
        let start = center + center / 10;
        let midpoint = center + center / 5;
        let end = center + center / 4;
        let coefficient = 10 * NAD;
        let (whole, whole_saturated) =
            gross_path_divergence_fee_raw(center, start, end, coefficient, 2_000).unwrap();
        let (first, first_saturated) =
            gross_path_divergence_fee_raw(center, start, midpoint, coefficient, 2_000).unwrap();
        let (second, second_saturated) =
            gross_path_divergence_fee_raw(center, midpoint, end, coefficient, 2_000).unwrap();
        assert!(!whole_saturated && !first_saturated && !second_saturated);
        assert!(whole > 0);
        assert_eq!(whole, first + second);
    }
}

#[test]
fn fee_rounding_and_invalid_inputs_fail_checked() {
    assert_eq!(fee_amount_ceil(1, 1).unwrap(), 1);
    assert_eq!(gross_fee_budget_floor(1, 5_000).unwrap(), 0);
    assert_eq!(hard_total_fee_budget_floor(5), 2);
    assert_eq!(5 - hard_total_fee_budget_floor(5), 3);
    assert_eq!(hard_total_fee_budget_floor(6), 3);
    assert_eq!(6 - hard_total_fee_budget_floor(6), 3);
    assert!(symmetric_ratio_distance_nad(0, 100).is_err());
    // No time, no decay.
    assert_eq!(decay_volatility_nad(NAD - 7, 5, 5, 1_000).unwrap(), NAD - 7);
    assert!(decay_volatility_nad(NAD, 2, 1, 1_000).is_err());
    assert!(decay_volatility_nad(NAD, 0, u64::MAX, 1_000).is_err());

    let mut invalid = default_config();
    invalid.base_fee_bps = 5_001;
    assert!(quote_dynamic_fee(invalid, pre(price(100), 0, 0), path(100, price(100), price(100), 0, 0)).is_err());
}

#[test]
fn every_fee_component_respects_the_5000_bps_edge_for_odd_and_even_gross() {
    for gross in [1_u64, 2, 5, 6, 1_000_001, 1_000_002] {
        let budget = hard_total_fee_budget_floor(gross);
        let executable = gross - hard_total_fee_budget_floor(gross);

        let mut base = default_config();
        base.base_fee_bps = 5_000;
        base.divergence_fee_share_cap_bps = 0;
        base.volatility_fee_share_cap_bps = 0;
        base.divergence_coefficient_nad = 0;
        base.volatility_coefficient_nad = 0;
        let base_quote =
            quote_dynamic_fee(base, pre(price(100), 0, 0), path(gross, price(100), price(100), 0, 0)).unwrap();
        assert_eq!(base_quote.base_fee_amount, budget);
        assert_eq!(gross - base_quote.total_fee_amount, executable);

        let mut volatility = default_config();
        volatility.base_fee_bps = 0;
        volatility.divergence_fee_share_cap_bps = 0;
        volatility.volatility_fee_share_cap_bps = 5_000;
        volatility.divergence_coefficient_nad = 0;
        volatility.volatility_coefficient_nad = u64::MAX;
        volatility.volatility_shock_cap_nad = 0;
        volatility.volatility_accumulator_cap_nad = u64::MAX;
        let volatility_quote = quote_dynamic_fee(
            volatility,
            pre(price(100), u64::MAX, 0),
            path(gross, price(100), price(100), 0, 0),
        )
        .unwrap();
        assert_eq!(volatility_quote.volatility_surcharge_amount, budget);
        assert_eq!(gross - volatility_quote.total_fee_amount, executable);

        let mut divergence = default_config();
        divergence.base_fee_bps = 0;
        divergence.divergence_fee_share_cap_bps = 5_000;
        divergence.volatility_fee_share_cap_bps = 0;
        divergence.volatility_coefficient_nad = 0;
        let divergence_quote = quote_dynamic_fee(
            divergence,
            pre(price(100), 0, 0),
            path(gross, price(100), price(101), 0, budget),
        )
        .unwrap();
        assert!(divergence_quote.divergence_surcharge_amount <= budget);
        assert!(gross - divergence_quote.total_fee_amount >= executable);
    }
}

#[test]
fn huberized_raw_state_is_marginally_capped_and_telescopes() {
    let center = 1_000_000_u64;
    let marginal_cap = fee_share_cap_to_marginal_rate_nad(2_000).unwrap();
    assert_eq!(marginal_cap, 250_000_000);
    assert_eq!(fee_share_cap_to_marginal_rate_nad(5_000).unwrap(), NAD);

    let state = PreparedDivergenceStatePotential::new(center, 100 * NAD, marginal_cap).unwrap();
    let threshold = state.huber_threshold_outward_raw();
    assert!(threshold > 0);
    assert!(state.marginal_rate_nad(threshold).unwrap() <= marginal_cap);
    assert_eq!(
        state.marginal_rate_nad(threshold.saturating_add(1)).unwrap(),
        marginal_cap
    );

    let a = threshold / 2;
    let b = threshold.saturating_add(center);
    let c = b.saturating_add(center);
    let pa = state.state_potential(a).unwrap().0;
    let pb = state.state_potential(b).unwrap().0;
    let pc = state.state_potential(c).unwrap().0;
    assert_eq!(pc - pa, (pb - pa) + (pc - pb));
    assert!(pc - pb <= (c - b) as u128 * marginal_cap as u128 / NAD as u128 + 1);

    let whole = gross_path_divergence_fee_raw(center, center + a, center + c, 100 * NAD, 2_000).unwrap();
    let first = gross_path_divergence_fee_raw(center, center + a, center + b, 100 * NAD, 2_000).unwrap();
    let second = gross_path_divergence_fee_raw(center, center + b, center + c, 100 * NAD, 2_000).unwrap();
    assert!(!whole.1 && !first.1 && !second.1);
    assert_eq!(whole.0, first.0 + second.0);
}

#[test]
fn split_child_swaps_still_pay_the_base_fee() {
    let mut config = default_config();
    config.base_fee_bps = 30;
    config.divergence_fee_share_cap_bps = 0;
    config.volatility_fee_share_cap_bps = 0;
    config.divergence_coefficient_nad = 0;
    config.volatility_coefficient_nad = 0;
    let fee = |gross| {
        quote_dynamic_fee(config, pre(price(100), 0, 0), path(gross, price(100), price(100), 0, 0))
            .unwrap()
            .base_fee_amount
    };
    // One 3,000-atom swap pays 9; flooring let 100 children of 30 pay 0.
    assert_eq!(fee(3_000), 9);
    assert!((0..100).map(|_| fee(30)).sum::<u64>() >= fee(3_000));
    // A one-atom swap stays executable inside the half-of-gross budget.
    assert_eq!(fee(1), 0);
}

#[test]
fn volatility_fee_rounds_up_on_both_fee_sides_within_the_gross_caps() {
    let mut config = default_config();
    config.base_fee_bps = 0;
    config.divergence_fee_share_cap_bps = 0;
    let charges = |gross| {
        let one = price(1);
        let input = quote_dynamic_fee(config, pre(one, NAD / 10, 0), path(gross, one, one, 0, 0)).unwrap();
        let output = super::super::output_denominated_dynamic_fee(gross, gross, 0, NAD / 10, 0, config).unwrap();
        [input.volatility_surcharge_amount, output.volatility_surcharge_amount]
    };
    assert_eq!(charges(1), [0, 0]);
    assert_eq!(charges(10), [1, 1]);
    let bulk = charges(1_000);
    for side in 0..2 {
        assert!(bulk[side] > 1);
        assert!(100 * charges(10)[side] >= bulk[side]);
    }
}

/// The threshold as a binary search over the displacement itself, on the rate
/// it bounds.
fn searched_divergence_threshold(center: u64, coefficient: u64, cap: u64) -> u64 {
    let within = |outward| uncapped_divergence_marginal_rate_raw_nad(center, outward, coefficient).unwrap() <= cap;
    let (mut low, mut high) = (0, u64::MAX - center);
    if within(high) {
        return high;
    }
    while low < high {
        let middle = low + (high - low) / 2 + (high - low) % 2;
        if within(middle) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    low
}

#[test]
fn the_closed_form_divergence_threshold_matches_a_search_at_the_edges() {
    let edges = [1, 2, 3, 999, 1 << 32, 1 << 48, u64::MAX / 2, u64::MAX - 1, u64::MAX];
    for center in edges {
        for coefficient in [1, NAD / 1_000, NAD, 100 * NAD, u64::MAX] {
            for share_cap_bps in [1, 30, 2_000, 4_970, 5_000] {
                let cap = fee_share_cap_to_marginal_rate_nad(share_cap_bps).unwrap();
                let prepared = PreparedDivergenceStatePotential::new(center, coefficient, cap).unwrap();
                assert_eq!(
                    prepared.huber_threshold_outward_raw(),
                    searched_divergence_threshold(center, coefficient, cap),
                    "center={center} coefficient={coefficient} cap={cap}"
                );
            }
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2_000))]
    #[test]
    fn the_closed_form_divergence_threshold_matches_a_search(
        center in (0_u32..64, 1_u64..).prop_map(|(shift, raw)| (raw >> shift).max(1)),
        coefficient in (0_u32..64, 1_u64..).prop_map(|(shift, raw)| (raw >> shift).max(1)),
        cap in (0_u32..64, 1_u64..u64::MAX).prop_map(|(shift, raw)| (raw >> shift).max(1)),
    ) {
        let prepared = PreparedDivergenceStatePotential::new(center, coefficient, cap).unwrap();
        proptest::prop_assert_eq!(
            prepared.huber_threshold_outward_raw(),
            searched_divergence_threshold(center, coefficient, cap)
        );
    }

    // A path that ends within the cap skips the threshold; the fee is the
    // one the capped potential gives.
    #[test]
    fn a_path_within_the_cap_pays_the_capped_potential(
        center in (0_u32..60, 1_u64..).prop_map(|(shift, raw)| (raw >> shift).max(1) / 2 + 1),
        start_ppm in 0_u64..3_000_000,
        width_ppm in 1_u64..3_000_000,
        coefficient in 1_u64..200 * NAD,
        share_cap_bps in 1_u16..=5_000,
    ) {
        let at = |ppm: u64| u64::try_from(u128::from(center) * u128::from(1_000_000 + ppm) / 1_000_000).unwrap_or(u64::MAX);
        let (start, end) = (at(start_ppm), at(start_ppm + width_ppm));
        let cap = fee_share_cap_to_marginal_rate_nad(share_cap_bps).unwrap();
        let prepared = PreparedDivergenceStatePotential::new(center, coefficient, cap).unwrap();
        let expected = prepared.state_potential(end - center).unwrap().0 - prepared.state_potential(start - center).unwrap().0;
        proptest::prop_assert_eq!(
            gross_path_divergence_fee_raw(center, start, end, coefficient, share_cap_bps).unwrap(),
            (expected, false)
        );
    }
}
