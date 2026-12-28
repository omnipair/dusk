// Kani proof harnesses for `math/op_gamm/interval.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, error_from_code, ok, value};

/// Any ordered interval.
fn any_interval() -> Interval {
    let (lo, hi) = (kani::any(), kani::any());
    kani::assume(lo <= hi);
    Interval { lo, hi }
}

/// An ordered interval whose ends are multiples of `unit` in `[-8, 8)` units.
fn multiples_of(unit: i128) -> Interval {
    let (lo, hi): (i8, i8) = (kani::any(), kani::any());
    kani::assume(-8 <= lo && lo <= hi && hi < 8);
    Interval {
        lo: i128::from(lo) * unit,
        hi: i128::from(hi) * unit,
    }
}

/// `unsigned_ratio` at Q56 for a multiple of a quarter and a few Q56 units, per
/// `interval_ratio_rounds_as_asked`.
fn small_ratio(a: u128, b: u128, d: u128, up: bool) -> Result<u128> {
    assert!(d == ONE as u128 && a << 74 == 0 && a >> 54 <= 8 && b <= 8);
    let product = (a >> 54) as u8 * b as u8;
    Ok(u128::from(product / 4 + u8::from(up && product % 4 != 0)))
}

/// Any member of an interval.
fn any_member(interval: Interval) -> i128 {
    let member: i128 = kani::any();
    kani::assume(interval.lo <= member && member <= interval.hi);
    member
}

/// Any result of the 256-bit path, for products beyond u128.
fn any_wide_ratio(_: u128, _: u128, _: u128) -> Result<(u128, bool)> {
    if kani::any() {
        return Err(error_from_code(ErrorCode::MarketMathOverflow));
    }
    Ok((kani::any(), kani::any()))
}

/// `unsigned_div_rem` for the same small arguments as `small_ratio`.
fn small_div_rem(a: u128, b: u128, d: u128) -> Result<(u128, bool)> {
    assert!(d == ONE as u128 && a << 74 == 0 && a >> 54 <= 8 && b <= 8);
    let product = (a >> 54) as u8 * b as u8;
    Ok((u128::from(product / 4), product % 4 != 0))
}

dusk_proof! {
    /// Interval addition, negation and subtraction never panic, stay ordered
    /// and enclose the exact result of every pair of members. Any i128 ends.
    fn interval_sums_enclose_every_member() {
        let (x, y) = (any_interval(), any_interval());
        let (a, b) = (any_member(x), any_member(y));
        if let Some(sum) = value(x.add(y)) {
            assert!(sum.lo <= sum.hi && sum.lo <= a + b && a + b <= sum.hi);
        }
        if let Some(negated) = value(x.neg()) {
            assert!(negated.lo <= negated.hi && negated.lo <= -a && -a <= negated.hi);
        }
        if let Some(difference) = value(x.sub(y)) {
            assert!(difference.lo <= difference.hi && difference.lo <= a - b && a - b <= difference.hi);
        }
    }
}

dusk_proof! {
    /// Scaling and widening never panic, stay ordered, and widening keeps every
    /// member. Any i128 ends, factor and radius.
    fn interval_scale_and_widen_never_panic() {
        let x = any_interval();
        if let Some(scaled) = value(x.scale(kani::any())) {
            assert!(scaled.lo <= scaled.hi);
        }
        let radius: i128 = kani::any();
        if let Some(widened) = value(x.widen(radius)) {
            assert!(radius >= 0 && widened.lo <= x.lo && x.hi <= widened.hi);
        }
    }
}

dusk_proof! {
    /// Interval multiplication never panics for any i128 ends, whatever the
    /// 256-bit path returns.
    #[kani::unwind(3)]
    #[kani::stub(unsigned_ratio_wide, any_wide_ratio)]
    fn interval_product_never_panics() {
        value(any_interval().mul(any_interval()));
    }
}

dusk_proof! {
    /// The unsigned ratio at Q56 rounds in the direction asked. First factors up
    /// to eight quarters and second factors up to eight units, every case
    /// `interval_product_encloses_every_corner` meets.
    #[kani::stub(unsigned_ratio_wide, any_wide_ratio)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_contract)]
    fn interval_ratio_rounds_as_asked() {
        let (a, b, up): (u8, u8, bool) = (kani::any(), kani::any(), kani::any());
        kani::assume(a <= 8 && b <= 8);
        let (scaled, one) = (u128::from(a) << 54, ONE as u128);
        let (quotient, remainder) = ok(unsigned_div_rem(scaled, b.into(), one));
        assert!(quotient + u128::from(up && remainder) == ok(small_ratio(scaled, b.into(), one, up)));
    }
}

dusk_proof! {
    /// An interval product picks the right corners for every combination of
    /// signs: it is ordered and encloses all four products of the factors'
    /// ends, which bound every product of members. One factor's ends are
    /// quarters in [-2, 2), the other's a few Q56 units, so products round.
    #[kani::unwind(3)]
    #[kani::stub(unsigned_div_rem, small_div_rem)]
    fn interval_product_encloses_every_corner() {
        let (x, y) = (multiples_of(ONE / 4), multiples_of(1));
        let product = ok(x.mul(y));
        assert!(product.lo <= product.hi);
        for a in [x.lo, x.hi] {
            for b in [y.lo, y.hi] {
                let quarters = (a >> 54) as i8 * b as i8;
                assert!(product.lo * 4 <= quarters.into() && i128::from(quarters) <= product.hi * 4);
            }
        }
        kani::cover!(x.lo < 0 && x.hi > 0 && y.lo < 0 && y.hi > 0);
    }
}

dusk_proof! {
    /// Division by an integer never panics for any i128 ends, and fails only
    /// for a divisor that is not positive.
    fn interval_integer_division_never_panics() {
        let n: i128 = kani::any();
        assert!(value(any_interval().divide_integer(n)).is_some() == (n > 0));
    }
}
