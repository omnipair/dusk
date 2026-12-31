use super::*;

// The interval fast paths must return exactly what the general 256-bit and
// Newton paths they replace returned, errors included. The references below
// are those paths, kept here only to compare against.

fn reference_ratio_wide(a: u128, b: u128, d: u128, up: bool) -> Result<u128> {
    let product = U256::from(a) * U256::from(b);
    let divisor = U256::from(d);
    let quotient = if d == ONE as u128 {
        product >> 56
    } else if b == ONE as u128 {
        let inverse = u128::MAX / d;
        let seed = (U256::from(a) * U256::from(inverse)) >> 72;
        require!(seed <= U256::from(u128::MAX), ErrorCode::MarketMathOverflow);
        let residual = product - seed * divisor;
        let correction = if residual <= U256::from(u128::MAX) {
            U256::from(div_rem_native(residual.as_u128(), d).0)
        } else {
            residual / divisor
        };
        seed + correction
    } else {
        product / divisor
    };
    require!(quotient <= U256::from(u128::MAX), ErrorCode::MarketMathOverflow);
    let remainder = product != quotient * divisor;
    quotient
        .as_u128()
        .checked_add(u128::from(up && remainder))
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

fn reference_unsigned_ratio(a: u128, b: u128, d: u128, up: bool) -> Result<u128> {
    require!(d > 0, ErrorCode::DenominatorOverflow);
    let Some(product) = checked_product(a, b) else {
        return reference_ratio_wide(a, b, d, up);
    };
    let (quotient, remainder) = if d == ONE as u128 {
        (product >> 56, product & (ONE as u128 - 1) != 0)
    } else {
        let (q, r) = div_rem_native(product, d);
        (q, r != 0)
    };
    quotient
        .checked_add(u128::from(up && remainder))
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

fn reference_interval_ratio(n: u128, d: u128) -> Result<Interval> {
    Ok(Interval {
        lo: narrow(reference_unsigned_ratio(n, ONE as u128, d, false)?, false)?,
        hi: narrow(reference_unsigned_ratio(n, ONE as u128, d, true)?, false)?,
    })
}

fn reference_sqrt_q56(value: i128, up: bool) -> Result<i128> {
    require!(value >= 0, ErrorCode::InvalidArgument);
    if value == 0 {
        return Ok(0);
    }
    if let Some(n) = (value as u128).checked_mul(ONE as u128) {
        let mut x = 1_u128 << (128 - n.leading_zeros()).div_ceil(2);
        for _ in 0..16 {
            let y = (x + div_rem_native(n, x).0) / 2;
            if y >= x {
                return narrow(x + u128::from(up && x * x != n), false);
            }
            x = y;
        }
        return err!(ErrorCode::MarketMathOverflow);
    }
    sqrt_q56(value, up)
}

fn reference_sqrt(interval: Interval) -> Result<Interval> {
    let lower = reference_sqrt_q56(interval.lo, false)?;
    let upper = if lower > 0 {
        let n = U256::from(interval.hi as u128) << 56;
        let l = lower as u128;
        let residual = n - U256::from(l) * U256::from(l);
        if residual <= U256::from(u128::MAX) {
            let (q, r) = div_rem_native(residual.as_u128(), 2 * l);
            narrow(l + q + u128::from(r > 0), false)?
        } else {
            reference_sqrt_q56(interval.hi, true)?
        }
    } else {
        reference_sqrt_q56(interval.hi, true)?
    };
    Ok(Interval { lo: lower, hi: upper })
}

struct Bits(u64);

impl Bits {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// A value of a random width up to `bits`, so every magnitude shows up.
    fn up_to(&mut self, bits: u32) -> u128 {
        let full = ((self.next() as u128) << 64) | self.next() as u128;
        let width = (self.next() % u64::from(bits + 1)) as u32;
        if width == 0 {
            0
        } else {
            full >> (128 - width)
        }
    }
}

#[test]
fn wide_ratio_matches_the_256_bit_path() {
    let mut bits = Bits(0x9e37_79b9_7f4a_7c15);
    let special = [1, 2, 3, ONE as u128 - 1, ONE as u128, ONE as u128 + 1, u64::MAX as u128, u128::MAX];
    for i in 0..300_000 {
        let a = if i % 7 == 0 { special[i % special.len()] } else { bits.up_to(128) };
        let b = match i % 5 {
            0 => ONE as u128,
            1 => special[(i / 5) % special.len()],
            _ => bits.up_to(128),
        };
        let d = match i % 11 {
            0 => ONE as u128,
            1 => special[(i / 11) % special.len()],
            _ => bits.up_to(128).max(1),
        };
        for up in [false, true] {
            assert_eq!(
                rounded(unsigned_div_rem(a, b, d), up),
                reference_unsigned_ratio(a, b, d, up),
                "a={a} b={b} d={d} up={up}"
            );
            if checked_product(a, b).is_none() {
                assert_eq!(
                    rounded(unsigned_ratio_wide(a, b, d), up),
                    reference_ratio_wide(a, b, d, up),
                    "a={a} b={b} d={d} up={up}"
                );
            }
        }
    }
    assert_eq!(rounded(unsigned_div_rem(1, 1, 0), true), reference_unsigned_ratio(1, 1, 0, true));
}

/// A floor and remainder flag, rounded up when asked, as the callers round.
fn rounded(division: Result<(u128, bool)>, up: bool) -> Result<u128> {
    let (quotient, remainder) = division?;
    quotient
        .checked_add(u128::from(up && remainder))
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

#[test]
fn signed_ratios_match_the_reference_rounding() {
    let mut bits = Bits(0x6a09_e667_f3bc_c908);
    let reference = |a: i128, b: i128, d: i128, up: bool| -> Result<i128> {
        require!(d != 0, ErrorCode::DenominatorOverflow);
        let negative = (a < 0) ^ (b < 0) ^ (d < 0);
        narrow(
            reference_unsigned_ratio(a.unsigned_abs(), b.unsigned_abs(), d.unsigned_abs(), up ^ negative)?,
            negative,
        )
    };
    for i in 0..300_000 {
        let signed = |bits: &mut Bits, sign: bool| {
            let magnitude = bits.up_to(127) as i128;
            if sign { -magnitude } else { magnitude }
        };
        let a = signed(&mut bits, i % 2 == 1);
        let b = if i % 3 == 0 { ONE } else { signed(&mut bits, i % 5 == 1) };
        let d = match i % 7 {
            0 => ONE,
            1 => 0,
            _ => signed(&mut bits, i % 11 == 1),
        };
        for up in [false, true] {
            assert_eq!(rounded_ratio(a, b, d, up), reference(a, b, d, up), "a={a} b={b} d={d} up={up}");
        }
    }
}

#[test]
fn interval_ratio_matches_two_separate_divisions() {
    let mut bits = Bits(0x2545_f491_4f6c_dd1d);
    for i in 0..300_000 {
        let n = bits.up_to(128);
        let d = match i % 9 {
            0 => ONE as u128,
            1 => 0,
            2 => 1,
            _ => bits.up_to(128).max(1),
        };
        assert_eq!(Interval::ratio(n, d), reference_interval_ratio(n, d), "n={n} d={d}");
    }
}

#[test]
fn small_interval_products_match_the_general_path() {
    let mut bits = Bits(0x0123_4567_89ab_cdef);
    let general = |a: Interval, b: Interval| -> Result<Interval> {
        Ok(Interval {
            lo: rounded_ratio(a.lo, b.lo, ONE, false)?,
            hi: rounded_ratio(a.hi, b.hi, ONE, true)?,
        })
    };
    for _ in 0..300_000 {
        let mut interval = || {
            let lo = bits.up_to(65) as i128;
            let hi = lo + bits.up_to(65) as i128;
            Interval { lo, hi }
        };
        let (a, b) = (interval(), interval());
        if a.lo < 0 || b.lo < 0 || a == Interval::ZERO || b == Interval::ZERO {
            continue;
        }
        if a == Interval::UNIT || b == Interval::UNIT {
            continue;
        }
        assert_eq!(a.mul(b), general(a, b), "a={a:?} b={b:?}");
    }
    let top = Interval::point(u64::MAX as i128);
    assert_eq!(top.mul(top), general(top, top));
}

#[test]
fn square_roots_match_the_newton_path() {
    let mut bits = Bits(0xdead_beef_cafe_f00d);
    for i in 0..300_000 {
        let value = match i % 4 {
            0 => {
                let root = bits.up_to(64);
                let square = root.saturating_mul(root);
                (square >> 56).saturating_add(i as u128 % 3).saturating_sub(1)
            }
            _ => bits.up_to(127),
        };
        let value = value.min(i128::MAX as u128) as i128;
        for up in [false, true] {
            assert_eq!(sqrt_q56(value, up), reference_sqrt_q56(value, up), "value={value} up={up}");
        }
        let hi = (value as u128).saturating_add(bits.up_to(100)).min(i128::MAX as u128) as i128;
        let interval = Interval { lo: value, hi };
        assert_eq!(interval.sqrt(), reference_sqrt(interval), "{interval:?}");
    }
}

#[test]
fn ratio_of_products_is_the_exact_quotient_within_a_unit() {
    use num_bigint::BigUint;
    let mut bits = Bits(0x9e37_79b9_7f4a_7c15);
    for i in 0..200_000 {
        let n1 = bits.up_to(128);
        let n2 = if i % 2 == 0 { crate::constants::PRICE_SCALE } else { bits.up_to(64) };
        let (d1, d2) = (bits.up_to(128), bits.up_to(128));
        let result = Interval::ratio_of_products(n1, n2, d1, d2);
        if d1 == 0 || d2 == 0 {
            assert!(result.is_err());
            continue;
        }
        let numerator = (BigUint::from(n1) * BigUint::from(n2)) << 56;
        let denominator = BigUint::from(d1) * BigUint::from(d2);
        let quotient = &numerator / &denominator;
        let exact = (&quotient * &denominator) == numerator;
        match u128::try_from(&quotient) {
            Ok(q) if q < 1 << 126 => {
                assert_eq!(result.unwrap(), Interval { lo: q as i128, hi: (q + u128::from(!exact)) as i128 });
            }
            _ => assert!(result.is_err(), "n1={n1} n2={n2} d1={d1} d2={d2}"),
        }
    }
}

#[test]
fn signed_products_and_halves_keep_outward_rounding() {
    let check = |a: Interval, b: Interval| {
        let mut expected = Interval {
            lo: i128::MAX,
            hi: i128::MIN,
        };
        for x in [a.lo, a.hi] {
            for y in [b.lo, b.hi] {
                expected.lo = expected.lo.min(rounded_ratio(x, y, ONE, false).unwrap());
                expected.hi = expected.hi.max(rounded_ratio(x, y, ONE, true).unwrap());
            }
        }
        assert_eq!(a.mul(b).unwrap(), expected, "a={a:?} b={b:?}");
        assert_eq!(
            a.divide_integer(2).unwrap(),
            Interval {
                lo: a.lo.div_euclid(2),
                hi: -(-a.hi).div_euclid(2),
            }
        );
    };
    let min = i128::from(i64::MIN);
    let max = i128::from(i64::MAX);
    let edges = [
        min - 1,
        min,
        -ONE - 1,
        -ONE,
        -1,
        0,
        1,
        ONE,
        ONE + 1,
        max,
        max + 1,
    ];
    let mut intervals = vec![Interval { lo: min, hi: max }];
    for &lo in &edges {
        for &hi in &edges {
            if lo <= hi {
                intervals.push(Interval { lo, hi });
            }
        }
    }
    for &a in &intervals {
        for &b in &intervals {
            check(a, b);
        }
    }
    let mut bits = Bits(0x675f_70ef_b584_8afd);
    for _ in 0..10_000 {
        let mut sample = || {
            let x = i128::from(bits.next() as i64);
            let y = i128::from(bits.next() as i64);
            Interval {
                lo: x.min(y),
                hi: x.max(y),
            }
        };
        check(sample(), sample());
    }
}
