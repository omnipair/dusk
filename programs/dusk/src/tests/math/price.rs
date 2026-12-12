use super::*;
use proptest::prelude::*;

mod reference {
    use uint::construct_uint;
    construct_uint! { pub struct U256(4); }
}
use reference::U256;

const E9: u128 = 1_000_000_000;
const E18: u128 = 1_000_000_000_000_000_000;
type AtE9 = PriceMath<E9>;
type AtE18 = PriceMath<E18>;

/// `a * b / d` in 256 bits, rounded as asked; `None` when it exceeds u128.
fn reference(a: u128, b: u128, d: u128, rounding: Rounding) -> Option<u128> {
    let product = U256::from(a) * U256::from(b);
    let mut quotient = product / U256::from(d);
    if rounding == Rounding::Up && !(product % U256::from(d)).is_zero() {
        quotient += U256::one();
    }
    (quotient <= U256::from(u128::MAX)).then(|| quotient.as_u128())
}

fn reference_sqrt(price: u128, scale: u128) -> Option<u128> {
    let scaled = U256::from(price) * U256::from(E18) / U256::from(scale);
    (scaled <= U256::from(u128::MAX)).then(|| U256::integer_sqrt(&scaled).as_u128())
}

fn reference_invert(price: u128, scale: u128, rounding: Rounding) -> u128 {
    reference(scale, scale, price, rounding).unwrap().max(1)
}

/// Operands across every magnitude, so products take the native, the
/// single-division and the bitwise paths of the full-width quotient.
fn wide() -> impl Strategy<Value = u128> {
    (0_u32..=127, any::<u128>()).prop_map(|(bits, raw)| raw >> bits)
}

fn rounding() -> impl Strategy<Value = Rounding> {
    prop_oneof![Just(Rounding::Down), Just(Rounding::Up)]
}

macro_rules! assert_scale_matches_reference {
    ($math:ty, $scale:expr, $a:expr, $b:expr, $rounding:expr) => {{
        let (a, b, rounding): (u128, u128, Rounding) = ($a, $b, $rounding);
        if b > 0 {
            assert_eq!(<$math>::from_reserves(a, b, rounding).ok(), reference(a, $scale, b, rounding));
            assert_eq!(<$math>::amount_for(a, b, rounding).ok(), reference(a, $scale, b, rounding));
            assert_eq!(<$math>::invert(b, rounding).unwrap(), reference_invert(b, $scale, rounding));
        }
        assert_eq!(<$math>::value_at(a, b, rounding).ok(), reference(a, b, $scale, rounding));
        assert_eq!(<$math>::sqrt(a).ok(), reference_sqrt(a, $scale));
    }};
}

#[test]
fn program_prices_carry_eighteen_decimals() {
    assert_eq!(PRICE_SCALE, E18);
    assert_eq!(crate::constants::PRICE_DECIMALS, 18);
    assert_eq!(10_u128.pow(u32::from(crate::constants::PRICE_DECIMALS)), PRICE_SCALE);
    // A price of 1.94e-9 keeps nine significant digits; at whole nad it was 1.
    assert_eq!(Price::from_reserves(194, 100_000_000_000, Rounding::Down).unwrap(), 1_940_000_000);
}

/// The quotient splits at NAD when one native division cannot hold it: a
/// price above about 18 from reserves, or the reciprocal of one below about
/// 0.05. Both forms give the exact quotient.
#[test]
fn split_quotients_match_the_single_division() {
    let cases = [
        (150 * E9, E9),             // 150 quote per base
        (u64::MAX as u128, 1),      // the widest u64 ratio
        (1, 3),                     // single native division
        (2 * E18, 3 * E9),          // about 6.7e8
        (u64::MAX as u128, u64::MAX as u128 - 1),
    ];
    for (quote, base) in cases {
        for rounding in [Rounding::Down, Rounding::Up] {
            assert_eq!(
                AtE18::from_reserves(quote, base, rounding).ok(),
                reference(quote, E18, base, rounding)
            );
        }
    }
    for price in [1, 3, 54 * E9, 5 * E18 / 100, E18, u64::MAX as u128, 150 * E18] {
        for rounding in [Rounding::Down, Rounding::Up] {
            assert_eq!(AtE18::invert(price, rounding).unwrap(), reference_invert(price, E18, rounding));
        }
    }
}

#[test]
fn price_math_matches_wide_reference_at_the_edges() {
    let edges = [
        0,
        1,
        2,
        3,
        999,
        E9 - 1,
        E9,
        E9 + 1,
        u64::MAX as u128,
        1_u128 << 64,
        E18,
        E18 * E18,
        u128::MAX / 3,
        u128::MAX - 1,
        u128::MAX,
    ];
    for a in edges {
        for b in edges {
            for rounding in [Rounding::Down, Rounding::Up] {
                assert_scale_matches_reference!(AtE9, E9, a, b, rounding);
                assert_scale_matches_reference!(AtE18, E18, a, b, rounding);
            }
        }
    }
}

#[test]
fn rounding_direction_is_the_callers() {
    // 1 quote per 3 base: 0.333... at nine and eighteen decimals.
    assert_eq!(AtE9::from_reserves(1, 3, Rounding::Down).unwrap(), 333_333_333);
    assert_eq!(AtE9::from_reserves(1, 3, Rounding::Up).unwrap(), 333_333_334);
    assert_eq!(AtE18::from_reserves(1, 3, Rounding::Down).unwrap(), E18 / 3);
    assert_eq!(AtE18::from_reserves(1, 3, Rounding::Up).unwrap(), E18 / 3 + 1);
    // Ten base at 1.5 is fifteen quote; seven base at 0.5 rounds either way.
    assert_eq!(AtE9::value_at(10, 3 * E9 / 2, Rounding::Down).unwrap(), 15);
    assert_eq!(AtE18::value_at(7, E18 / 2, Rounding::Down).unwrap(), 3);
    assert_eq!(AtE18::value_at(7, E18 / 2, Rounding::Up).unwrap(), 4);
    assert_eq!(AtE18::amount_for(15, 3 * E18 / 2, Rounding::Down).unwrap(), 10);
    assert_eq!(AtE9::amount_for(1, 3 * E9, Rounding::Up).unwrap(), 1);
}

#[test]
fn reciprocal_has_one_clamp_for_every_rounding() {
    // A base price above SCALE² has a reciprocal below one unit.
    assert_eq!(AtE9::invert(E18 + 1, Rounding::Down).unwrap(), 1);
    assert_eq!(AtE9::invert(E18 + 1, Rounding::Up).unwrap(), 1);
    assert_eq!(AtE9::invert(u128::MAX, Rounding::Down).unwrap(), 1);
    assert_eq!(AtE18::invert(u128::MAX, Rounding::Up).unwrap(), 1);
    assert_eq!(AtE9::invert(3, Rounding::Down).unwrap(), E18 / 3);
    assert_eq!(AtE9::invert(3, Rounding::Up).unwrap(), E18 / 3 + 1);
    assert_eq!(AtE18::invert(E18, Rounding::Down).unwrap(), E18);
    assert_eq!(
        AtE9::invert(0, Rounding::Down).unwrap_err(),
        error!(ErrorCode::MarketMathOverflow)
    );
}

#[test]
fn sqrt_coordinate_does_not_depend_on_the_price_scale() {
    // The same real price, 2.25, has the same sqrt coordinate, 1.5 * NAD.
    assert_eq!(AtE9::sqrt(9 * E9 / 4).unwrap(), 3 * E9 / 2);
    assert_eq!(AtE18::sqrt(9 * E18 / 4).unwrap(), 3 * E9 / 2);
    // It is the coordinate the curve built from a NAD ratio.
    assert_eq!(AtE9::sqrt(9 * E9 / 4).unwrap(), crate::math::sqrt_ratio_nad(9 * E9 / 4).unwrap());
    // Every u128 price has a coordinate at 1e18; at 1e9 the scaled price can overflow.
    assert_eq!(AtE18::sqrt(u128::MAX).unwrap(), u64::MAX as u128);
    assert_eq!(
        AtE9::sqrt(u128::MAX).unwrap_err(),
        error!(ErrorCode::MarketMathOverflow)
    );
}

#[test]
fn a_one_unit_price_at_either_scale_is_the_same_real_price() {
    // One base for one quote is a price of one whole unit at either scale.
    assert_eq!(AtE9::from_reserves(5, 5, Rounding::Down).unwrap(), E9);
    assert_eq!(AtE18::from_reserves(5, 5, Rounding::Down).unwrap(), E18);
    assert_eq!(AtE9::value_at(123, E9, Rounding::Down).unwrap(), 123);
    assert_eq!(AtE18::value_at(123, E18, Rounding::Down).unwrap(), 123);
    assert_eq!(AtE9::invert(E9, Rounding::Down).unwrap(), E9);
    assert_eq!(AtE18::invert(E18, Rounding::Down).unwrap(), E18);
}

proptest! {
    #[test]
    fn price_math_matches_wide_reference(a in wide(), b in wide(), rounding in rounding()) {
        assert_scale_matches_reference!(AtE9, E9, a, b, rounding);
        assert_scale_matches_reference!(AtE18, E18, a, b, rounding);
    }

    // Reserves and amounts at token scale with prices across the band.
    #[test]
    fn market_sized_operands_match_wide_reference(
        amount in 1_u128..=(u64::MAX as u128) * 10_u128.pow(19),
        price in 1_u128..=E18 * E18,
        rounding in rounding(),
    ) {
        assert_scale_matches_reference!(AtE9, E9, amount, price, rounding);
        assert_scale_matches_reference!(AtE18, E18, amount, price, rounding);
    }
}
