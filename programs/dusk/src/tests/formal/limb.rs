use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal_limb -- --ignored`: the `u64`-limb division of
/// `math/arithmetic.rs`, its private steps included, on inputs whose quotient digits and
/// remainders sit at their extremes, where the digit estimates need their corrections.
/// Compared with `Dusk.Arithmetic.Limb` by `formal/lean/DifferentialNew.lean`.
#[test]
#[ignore = "writes vectors for formal/lean/DifferentialNew.lean"]
fn limb() {
    let mut v = Vectors::new("limb");
    for _ in 0..2_000 * v.scale {
        steps(&mut v);
        callers(&mut v);
    }
}

const DIGIT32: u128 = 0xffff_ffff;

/// A base-`2^32` digit at an extreme, or random.
fn digit32(v: &mut Vectors) -> u128 {
    let random = v.int(32);
    v.pick(&[0, 1, DIGIT32, DIGIT32 - 1, random, random])
}

/// A `u64` quotient whose two base-`2^32` digits are extreme or random.
fn quotient64(v: &mut Vectors) -> u128 {
    (digit32(v) << 32) | digit32(v)
}

/// A remainder below `divisor`: zero, the largest, the middle or random.
fn remainder(v: &mut Vectors, divisor: u128) -> u128 {
    let random = v.int(128) % divisor;
    v.pick(&[0, divisor - 1, divisor / 2, random])
}

/// `quotient * divisor + rest` as 256-bit halves.
fn compose(quotient: u128, divisor: u128, rest: u128) -> (u128, u128) {
    let (high, low) = full_product(quotient, divisor);
    let (low, carry) = low.overflowing_add(rest);
    (high + u128::from(carry), low)
}

/// A divisor of every size: tiny, at the 32- and 64-bit edges, with its top bit set.
fn divisor(v: &mut Vectors) -> u128 {
    let bits = v.pick(&[8, 32, 33, 64, 65, 127, 128]);
    let random = v.int(bits).max(1);
    v.pick(&[
        random,
        random,
        u128::from(u32::MAX),
        u128::from(u32::MAX) + 1,
        u128::from(u64::MAX),
        u128::from(u64::MAX) + 1,
        1 << 127,
        u128::MAX,
        (1 << 127) | u128::from(u64::MAX),
        u128::MAX << 64,
    ])
}

fn steps(v: &mut Vectors) {
    // `div_rem_u64(n, d)`, called only with `n >> 64 < d`.
    let d = (divisor(v) as u64).max(1);
    let (high, n) = compose(quotient64(v), u128::from(d), remainder(v, u128::from(d)));
    if high == 0 && n >> 64 < u128::from(d) {
        vector!(v, "div_rem_u64", [n, u128::from(d)], div_rem_u64(n, d) => (q, r) => [q, r]);
    }

    // `div_rem_digit(rest, next, D)` for a divisor with its top bit set and `rest < D`:
    // the dividend is `t * D + R` with `t < 2^64`, so it fits 192 bits.
    let top = (1_u128 << 127) | divisor(v);
    let (q1, q2) = (quotient64(v), quotient64(v));
    let t = v.pick(&[0, 1, u128::from(u64::MAX), u128::from(u64::MAX) - 1, q1, q2]);
    let (high, low) = compose(t, top, remainder(v, top));
    let (rest, next) = ((high << 64) | (low >> 64), low as u64);
    if high >> 64 == 0 && rest < top {
        vector!(v, "div_rem_digit", [rest, u128::from(next), top], div_rem_digit(rest, next, top) => (q, r) => [q, r]);
    }

    // `div_rem_wide(high, low, d)` with `high < d`: any quotient below `2^128`.
    let d = divisor(v);
    let quotient = (quotient64(v) << 64) | quotient64(v);
    let (high, low) = compose(quotient, d, remainder(v, d));
    if high < d {
        vector!(v, "div_rem_wide", [high, low, d], div_rem_wide(high, low, d) => (q, r) => [q, r]);
    }

    let (a, b) = (v.int(128), v.int(128));
    vector!(v, "full_product", [a, b], full_product(a, b) => (h, l) => [h, l]);
    let edge = v.pick(&[u128::MAX, u128::from(u64::MAX), u128::from(u32::MAX)]);
    vector!(v, "full_product", [edge, edge], full_product(edge, edge) => (h, l) => [h, l]);
}

fn option(value: Option<u128>) -> String {
    value.map_or("none".to_string(), |x| x.to_string())
}

fn callers(v: &mut Vectors) {
    // `div_rem_native` with extreme digits on both of its paths.
    let d = divisor(v);
    // Drop whole digits until `quotient * d` fits, keeping the digit pattern.
    let mut quotient = (quotient64(v) << 64) | quotient64(v);
    while full_product(quotient, d).0 != 0 || full_product(quotient, d).1 > u128::MAX - d {
        quotient >>= 32;
    }
    let (high, n) = compose(quotient, d, remainder(v, d));
    if high == 0 {
        vector!(v, "div_rem", [n, d], div_rem_native(n, d) => (q, r) => [q, r]);
    }
    let n = v.int(128);
    vector!(v, "div_rem", [n, 0_u128], div_rem_native(n, 0) => (q, r) => [q, r]);

    // `mul_div_rem_u128` with a quotient at the edge of `u128`.
    let d = divisor(v);
    let (value, numerator) = (v.int(128), v.int(128));
    for denominator in [d, d.saturating_add(1), (full_product(value, numerator).0).saturating_add(1)] {
        vector!(v, "mul_div_rem", [value, numerator, denominator],
            mul_div_rem_u128(value, numerator, denominator)? => (q, r) => [q, r]);
    }

    // `ratio_lte_full_width` where the 256-bit products share their high halves.
    let (a, b) = (v.int(128), v.int(128));
    let (c, d) = (a.saturating_add(v.int(2)), b);
    vector!(v, "ratio_lte", [a, b.max(1), c, d.max(1)], ratio_lte_full_width(a, b.max(1), c, d.max(1))? => out => [u8::from(out)]);

    let bits = v.pick(&[32, 33, 64, 65, 128]);
    let (a, b) = (v.int(bits), v.int(bits));
    vector!(v, "checked_product", [a, b], checked_product(a, b) => p => [option(p)]);
    let divisor = v.int(128).max(1);
    vector!(v, "checked_mul_div", [a, b, divisor], checked_mul_div(a, b, divisor) => p => [option(p)]);

    // `rescale_amount` around the native-multiply limit and beyond the table.
    let (from, to) = (v.int(6) as u8, v.int(6) as u8);
    let power = usize::from(to.saturating_sub(from)).min(38);
    let limit = if 10_u128.pow(power as u32) <= u128::from(u64::MAX) { u128::from(u64::MAX) / 10_u128.pow(power as u32) } else { 0 };
    let up = v.rng.gen::<bool>();
    for amount in [v.int(128), limit, limit + 1, v.int(64)] {
        vector!(v, "rescale", [amount, u128::from(from), u128::from(to), u128::from(up)],
            rescale_amount(amount, from, to, up)? => out => [out]);
    }

    let (amount, supply, prior) = (v.small(64), v.small(64), v.small(64));
    vector!(v, "distribute", [amount, supply, prior],
        distribute_growth_q64(amount, supply, prior)? => (delta, r) => [delta, r]);
}
