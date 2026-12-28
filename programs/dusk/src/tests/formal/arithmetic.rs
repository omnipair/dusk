use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::arithmetic -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn arithmetic() {
    let mut v = Vectors::new("arithmetic");
    for _ in 0..1_000 * v.scale {
        multiplication_and_division(&mut v);
        ratios(&mut v);
        roots(&mut v);
        growth(&mut v);
        let (amount, bits) = (v.int(128), v.pick(&[4, 6, 8]));
        let (from, to, up) = (v.int(bits) as u8, v.int(bits) as u8, v.rng.gen::<bool>());
        vector!(v, "rescale", [amount, from, to, u8::from(up)], rescale_amount(amount, from, to, up)? => out => [out]);
        let x = v.int(63) as i64;
        vector!(v, "decay", [x], taylor_exp(-x, NAD, crate::constants::TAYLOR_TERMS) => out => [out]);
    }
}

/// `quotient * divisor + remainder` with quotient digits and remainder at
/// their extremes, where the digit estimates of a long division are off.
fn dividend(v: &mut Vectors, divisor: u128) -> u128 {
    const DIGIT: u128 = 0xffff_ffff;
    let digit = |v: &mut Vectors| {
        let random = v.int(32);
        v.pick(&[0, 1, DIGIT, DIGIT - 1, random, random])
    };
    let quotient = (digit(v) << 32) | digit(v);
    let random = v.int(127) % divisor;
    let remainder = v.pick(&[0, divisor - 1, divisor / 2, random]);
    quotient.saturating_mul(divisor).saturating_add(remainder)
}

fn multiplication_and_division(v: &mut Vectors) {
    let (lhs, rhs) = (v.small(64), v.small(64));
    vector!(v, "widening_mul", [lhs, rhs], widening_mul_u64(lhs, rhs) => out => [out]);

    let (n, d) = (v.int(128), v.int(128));
    vector!(v, "div_rem", [n, d], div_rem_native(n, d) => (q, r) => [q, r]);
    let d = v.int(64).max(1);
    let n = dividend(v, d);
    vector!(v, "div_rem", [n, d], div_rem_native(n, d) => (q, r) => [q, r]);

    // Free operands, and a denominator near the numerator: most products are
    // then wide and most quotients still fit.
    let (value, numerator, free) = (v.int(128), v.int(128), v.int(128));
    let close = v.near(numerator, 2.0);
    for d in [free, close] {
        vector!(v, "mul_div_rem", [value, numerator, d], mul_div_rem_u128(value, numerator, d)? => (q, r) => [q, r]);
        vector!(v, "mul_div", [value, numerator, d], mul_div_u128(value, numerator, d)? => q => [q]);
        vector!(v, "mul_div_ceil", [value, numerator, d], mul_div_ceil_u128(value, numerator, d)? => q => [q]);
    }
}

fn ratios(v: &mut Vectors) {
    let (a, b, c, d) = (v.int(128), v.int(128), v.int(128), v.int(128));
    vector!(v, "ratio_lte", [a, b, c, d], ratio_lte_full_width(a, b, c, d)? => out => [u8::from(out)]);
    // Two ratios that agree in their leading digits.
    let factor = 1 + v.int(40);
    let (c, d) = (a / factor, b / factor);
    for (c, d) in [(c, d), (c.saturating_add(1), d), (c, d.saturating_add(1))] {
        vector!(v, "ratio_lte", [a, b, c, d], ratio_lte_full_width(a, b, c, d)? => out => [u8::from(out)]);
        vector!(v, "ratio_lte", [c, d, a, b], ratio_lte_full_width(c, d, a, b)? => out => [u8::from(out)]);
    }
}

fn roots(v: &mut Vectors) {
    let square = v.int(64).pow(2);
    for value in [v.int(128), square, square.saturating_sub(1), square + 1] {
        vector!(v, "isqrt", [value], isqrt(value) => out => [out]);
    }
}

fn growth(v: &mut Vectors) {
    let (amount, supply, prior) = (v.small(64), v.small(64), v.small(64));
    vector!(v, "distribute", [amount, supply, prior],
        distribute_growth_q64(amount, supply, prior)? => (delta, r) => [delta, r]);
    let (shares, index, checkpoint) = (v.small(64), v.int(128), v.int(128));
    vector!(v, "accrue_growth", [shares, index, checkpoint, prior],
        accrue_fee_liability_with_remainder_wide(shares, index, checkpoint, prior)? => (accrued, r) => [accrued, r]);
}
