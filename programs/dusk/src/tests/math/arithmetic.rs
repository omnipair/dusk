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
