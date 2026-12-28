use super::*;
use proptest::prelude::*;

mod reference {
    use uint::construct_uint;
    construct_uint! { pub struct U256(4); }
}
use reference::U256;

fn reference_mul_div_rem(value: u128, numerator: u128, denominator: u128) -> Option<(u128, u128)> {
    let product = U256::from(value) * U256::from(numerator);
    let quotient = product / U256::from(denominator);
    let remainder = product % U256::from(denominator);
    (quotient <= U256::from(u128::MAX)).then(|| (quotient.as_u128(), remainder.as_u128()))
}

fn assert_matches_reference(value: u128, numerator: u128, denominator: u128) {
    assert_eq!(
        mul_div_rem_u128(value, numerator, denominator).ok(),
        reference_mul_div_rem(value, numerator, denominator),
        "value={value} numerator={numerator} denominator={denominator}"
    );
}

/// Operands drawn across every magnitude, so products land on the native
/// path and the wide division.
fn wide() -> impl Strategy<Value = u128> {
    (0_u32..=127, any::<u128>()).prop_map(|(bits, raw)| raw >> bits)
}

#[test]
fn mul_div_matches_wide_reference_at_the_edges() {
    let edges = [1, 2, 3, 999, NAD as u128, u64::MAX as u128, 1_u128 << 64, u128::MAX / 3, u128::MAX - 1, u128::MAX];
    for value in edges {
        for numerator in edges {
            for denominator in edges {
                assert_matches_reference(value, numerator, denominator);
            }
        }
    }
}

proptest! {
    #[test]
    fn mul_div_matches_wide_reference(value in wide(), numerator in wide(), denominator in wide().prop_map(|d| d.max(1))) {
        assert_matches_reference(value, numerator, denominator);
    }

    // Large amounts scaled by NAD-sized prices or u64 share ratios.
    #[test]
    fn scaled_amounts_match_wide_reference(value in any::<u128>(), numerator in 1_u128..=u64::MAX as u128, denominator in 1_u128..=u64::MAX as u128) {
        assert_matches_reference(value, numerator, denominator);
    }
}

#[test]
fn widening_products_match_u128_at_the_edges() {
    let edges = [0, 1, 2, 0xffff_ffff, 1 << 32, (1 << 63) - 1, 1 << 63, u64::MAX - 1, u64::MAX];
    for lhs in edges {
        for rhs in edges {
            assert_eq!(widening_mul_u64(lhs, rhs), u128::from(lhs) * u128::from(rhs));
        }
    }
}

proptest! {
    #[test]
    fn widening_products_match_u128(lhs in any::<u64>(), rhs in any::<u64>()) {
        prop_assert_eq!(widening_mul_u64(lhs, rhs), u128::from(lhs) * u128::from(rhs));
    }

    // Narrow operands take the widening comparison; wider ones the u128 or
    // the 256-bit products.
    #[test]
    fn ratio_comparisons_match_wide_cross_products(
        left_numerator in wide(),
        left_denominator in wide().prop_map(|d| d.max(1)),
        right_numerator in wide(),
        right_denominator in wide().prop_map(|d| d.max(1)),
    ) {
        prop_assert_eq!(
            ratio_lte_full_width(left_numerator, left_denominator, right_numerator, right_denominator).unwrap(),
            U256::from(left_numerator) * U256::from(right_denominator)
                <= U256::from(right_numerator) * U256::from(left_denominator)
        );
    }
}

/// Divisors whose first quotient-digit estimate is clamped, two too high or
/// exact, at every normalization shift, with remainders at both ends.
#[test]
fn wide_division_recovers_the_digits_it_was_built_from() {
    let limbs = [0, 1, 2, (1_u64 << 32) - 1, 1 << 32, (1 << 63) - 1, 1 << 63, (1 << 63) + 1, u64::MAX - 1, u64::MAX];
    let join = |high: u64, low: u64| (u128::from(high) << 64) | u128::from(low);
    for d1 in limbs {
        for d0 in limbs {
            for shift in [0, 1, 31, 32, 63] {
                let divisor = join(d1, d0) >> shift;
                if divisor == 0 {
                    continue;
                }
                for q1 in limbs {
                    for q0 in limbs {
                        let quotient = join(q1, q0);
                        for remainder in [0, 1, divisor / 2, divisor - 1] {
                            if remainder >= divisor {
                                continue;
                            }
                            let (high, low) = full_product(quotient, divisor);
                            let (low, carry) = low.overflowing_add(remainder);
                            let high = high + u128::from(carry);
                            assert!(high < divisor);
                            assert_eq!(
                                div_rem_wide(high, low, divisor),
                                (quotient, remainder),
                                "quotient={quotient} divisor={divisor} remainder={remainder}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Ratios one unit apart in the last place of 256-bit cross-products.
#[test]
fn ratio_comparisons_separate_neighbouring_wide_products() {
    let max = u128::MAX;
    for (left, right, expected) in [
        ((max, max - 1), (max, max - 1), true),
        ((max - 1, max), (max, max - 1), true),
        ((max, max - 1), (max - 1, max), false),
        // Cross-products differ by one: (2^100 + 1)(2^100 - 1) = 2^200 - 1.
        (((1 << 100) + 1, 1 << 100), (1 << 100, (1 << 100) - 1), true),
        ((1 << 100, (1 << 100) - 1), ((1 << 100) + 1, 1 << 100), false),
        ((0, max), (1, max), true),
        ((1, max), (0, max), false),
    ] {
        let (left, right): ((u128, u128), (u128, u128)) = (left, right);
        assert_eq!(ratio_lte_full_width(left.0, left.1, right.0, right.1).unwrap(), expected, "{left:?} <= {right:?}");
    }
    assert!(ratio_lte_full_width(1, 0, 1, 1).is_err());
    assert!(ratio_lte_full_width(1, 1, 1, 0).is_err());
}

/// `e^x` with plain u128 arithmetic: the same terms, powers and roundings.
fn reference_taylor_exp(x: i64, scale: u64, precision: u64) -> u64 {
    let (scale, reduced) = (u128::from(scale), u128::from(x.unsigned_abs() / 10));
    let (mut term, mut sum) = (scale, scale);
    for i in 1..=u128::from(precision) {
        term = term.checked_mul(reduced).map_or(0, |product| product / (i * scale));
        sum = sum.saturating_add(term);
    }
    let mut result = scale;
    for _ in 0..10 {
        result = result.checked_mul(sum).map_or(u128::MAX, |product| product / scale);
    }
    if x < 0 {
        result = scale * scale / result;
    }
    result as u64
}

/// Exponents on both sides of every switch from native to wide products, up to
/// the largest a decay can ask for.
#[test]
fn taylor_exp_matches_plain_u128_arithmetic() {
    use crate::constants::{NAD, TAYLOR_TERMS};
    let mut exponents = vec![0, 1, 9, 10, i64::MAX - 1, i64::MAX];
    for bit in 0..63 {
        exponents.extend([(1_i64 << bit) - 1, 1 << bit, (1 << bit) + 1]);
    }
    exponents.extend((0..4_000).map(|step| step * 7_654_321));
    for x in exponents {
        for x in [x, -x] {
            assert_eq!(taylor_exp(x, NAD, TAYLOR_TERMS), reference_taylor_exp(x, NAD, TAYLOR_TERMS), "x={x}");
        }
    }
}

/// Amounts around the largest one a native multiply can scale, for every pair
/// of decimals, in both directions.
#[test]
fn rescaling_matches_checked_powers_at_every_scale() {
    for from in 0..=40_u8 {
        for to in 0..=40_u8 {
            let power = 10_u128.checked_pow(u32::from(from.abs_diff(to)));
            let native = power.map_or(0, |power| u128::from(u64::MAX) / power);
            let widest = power.map_or(0, |power| u128::MAX / power);
            for amount in [0, 1, 999, native.saturating_sub(1), native, native + 1, widest, widest.saturating_add(1), u128::MAX] {
                for round_up in [false, true] {
                    let expected = if amount == 0 || from == to {
                        Some(amount)
                    } else if to > from {
                        power.and_then(|power| amount.checked_mul(power))
                    } else {
                        Some(power.map_or(u128::from(round_up), |power| amount / power + u128::from(round_up && amount % power != 0)))
                    };
                    assert_eq!(rescale_amount(amount, from, to, round_up).ok(), expected, "{amount} {from}->{to}");
                }
            }
        }
    }
}

proptest! {
    // `None` only when the product passes u128, even if the quotient fits.
    #[test]
    fn checked_mul_div_matches_checked_products(lhs in wide(), rhs in wide(), divisor in wide().prop_map(|d| d.max(1))) {
        prop_assert_eq!(checked_product(lhs, rhs), lhs.checked_mul(rhs));
        prop_assert_eq!(checked_mul_div(lhs, rhs, divisor), lhs.checked_mul(rhs).map(|product| product / divisor));
    }

    #[test]
    fn narrow_checked_mul_div_matches_checked_products(lhs in 0_u128..1 << 33, rhs in 0_u128..1 << 33, divisor in 1_u128..1 << 40) {
        prop_assert_eq!(checked_mul_div(lhs, rhs, divisor), Some(lhs * rhs / divisor));
    }

    // Divisors below 2^32 take their quotient digits from native divisions.
    #[test]
    fn division_by_narrow_divisors_matches_u128(n in wide(), divisor in 1_u128..1 << 33) {
        prop_assert_eq!(div_rem_native(n, divisor), (n / divisor, n % divisor));
    }

    #[test]
    fn signed_quotients_bracket_the_exact_ratio(value in any::<i64>(), divisor in 1..=i64::MAX as u64) {
        let (value, d) = (i128::from(value), i128::from(divisor));
        let expected = (value.div_euclid(d), value.div_euclid(d) + i128::from(value.rem_euclid(d) != 0));
        prop_assert_eq!(div_floor_ceil_i64(value as i64, divisor), expected);
    }
}

#[test]
fn narrow_divisors_and_signed_quotients_are_exact_at_the_edges() {
    let edges = [0, 1, 2, u64::from(u32::MAX) - 1, u64::from(u32::MAX), 1 << 32, (1 << 32) + 1, u64::MAX - 1, u64::MAX];
    for high in edges {
        for low in edges {
            for divisor in edges.into_iter().filter(|divisor| *divisor > 0) {
                let (n, divisor) = ((u128::from(high) << 64) | u128::from(low), u128::from(divisor));
                assert_eq!(div_rem_native(n, divisor), (n / divisor, n % divisor), "{n} / {divisor}");
            }
        }
    }
    for value in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX] {
        for divisor in [1, 2, 3, i64::MAX as u64] {
            let (v, d) = (i128::from(value), i128::from(divisor));
            assert_eq!(div_floor_ceil_i64(value, divisor), (v.div_euclid(d), -(-v).div_euclid(d)), "{value} / {divisor}");
        }
    }
}

mod formal {
    include!("../formal/arithmetic.rs");
}

mod formal_limb {
    include!("../formal/limb.rs");
}
