use anchor_lang::prelude::*;

use crate::{
    constants::{NAD, TARGET_MS_PER_SLOT, YIELD_GROWTH_FRACTION_MASK_Q64, YIELD_GROWTH_SCALE_Q64},
    errors::ErrorCode,
};

/// Converts backed token atoms and prior carry into Q64 per-share growth while
/// preserving `amount * 2^64 + prior = delta * supply + remainder` exactly.
pub(crate) fn distribute_growth_q64(amount: u64, supply: u64, prior_remainder_scaled: u64) -> Result<(u128, u64)> {
    require!(supply > 0, ErrorCode::SupplyUnderflow);
    // Maximum numerator is `(2^64 - 1) * 2^64 + (2^64 - 1)`, exactly
    // `u128::MAX`. No wider production integer is required.
    let scaled = (amount as u128)
        .checked_mul(YIELD_GROWTH_SCALE_Q64)
        .and_then(|value| value.checked_add(prior_remainder_scaled as u128))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let remainder = u64::try_from(scaled % supply as u128).map_err(|_| ErrorCode::MarketMathOverflow)?;
    Ok((scaled / supply as u128, remainder))
}

/// Holder accrual without narrowing the entitlement. Cumulative credited
/// interest is tracked in u128, so one holder's uncheckpointed claim can
/// exceed u64 even though every individual payment fits u64.
pub fn accrue_fee_liability_with_remainder_wide(
    shares: u64,
    fee_growth_index_q64: u128,
    fee_growth_checkpoint_q64: u128,
    prior_remainder_q64: u64,
) -> Result<(u128, u64)> {
    if shares == 0 || fee_growth_index_q64 <= fee_growth_checkpoint_q64 {
        return Ok((0, prior_remainder_q64));
    }
    let delta = fee_growth_index_q64
        .checked_sub(fee_growth_checkpoint_q64)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    // Never multiply a u64 balance by the accumulated u128 index directly.
    // Split the delta into whole and fractional Q64 limbs. Each product is at
    // most `(2^64 - 1)^2`; the fractional product plus its prior remainder is
    // at most `u128::MAX`.
    let whole_per_share = u64::try_from(delta >> 64).map_err(|_| ErrorCode::MarketMathOverflow)?;
    let whole_accrual = (shares as u128)
        .checked_mul(whole_per_share as u128)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let fractional_scaled = (shares as u128)
        .checked_mul(delta & YIELD_GROWTH_FRACTION_MASK_Q64)
        .and_then(|value| value.checked_add(prior_remainder_q64 as u128))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let accrued = whole_accrual
        .checked_add(fractional_scaled >> 64)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let remainder =
        u64::try_from(fractional_scaled & YIELD_GROWTH_FRACTION_MASK_Q64).map_err(|_| ErrorCode::MarketMathOverflow)?;
    Ok((accrued, remainder))
}

pub fn accrue_fee_liability_with_remainder(
    shares: u64,
    fee_growth_index_q64: u128,
    fee_growth_checkpoint_q64: u128,
    prior_remainder_q64: u64,
) -> Result<(u64, u64)> {
    let (accrued, remainder) = accrue_fee_liability_with_remainder_wide(
        shares,
        fee_growth_index_q64,
        fee_growth_checkpoint_q64,
        prior_remainder_q64,
    )?;
    Ok((
        u64::try_from(accrued).map_err(|_| ErrorCode::MarketMathOverflow)?,
        remainder,
    ))
}

// Convert units with an explicit rounding direction. Market quantities only
// scale upward on entry, so normalization cannot hide a nonzero token balance.
// Construct powers at compile time: composite oracle/hLP operations rescale
// hundreds of amounts, so repeatedly exponentiating the same decimals wastes
// transaction compute. 10^38 is the last power representable by u128.
const DECIMAL_SCALES: [u128; 39] = {
    let mut scales = [1; 39];
    let mut i = 1;
    while i < scales.len() {
        scales[i] = scales[i - 1] * 10;
        i += 1;
    }
    scales
};

pub(crate) fn rescale_amount(amount: u128, from: u8, to: u8, round_up: bool) -> Result<u128> {
    if amount == 0 || from == to {
        return Ok(amount);
    }
    if to > from {
        let scale = DECIMAL_SCALES
            .get(usize::from(to - from))
            .copied()
            .ok_or(ErrorCode::MarketMathOverflow)?;
        amount
            .checked_mul(scale)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    } else {
        let Some(&scale) = DECIMAL_SCALES.get(usize::from(from - to)) else {
            // The divisor exceeds every u128 amount. No overflowing power or
            // numerator is needed to determine the correctly rounded result.
            return Ok(u128::from(round_up));
        };
        let (whole, rest) = div_rem_native(amount, scale);
        Ok(whole + u128::from(round_up && rest != 0))
    }
}

pub(crate) fn observed_or_current(cached_observation: u128, current_observation: u128) -> u128 {
    if cached_observation == 0 {
        current_observation
    } else {
        cached_observation
    }
}

/// `n / divisor` and its remainder when the quotient fits u64, that is when
/// the high half of `n` is below the divisor: two base-2^32 quotient digits,
/// so SBF needs no software u128 division. Normalization bounds each trial
/// quotient error by two; wrapping below discards only cancelling high limbs,
/// and the resulting remainder is less than the divisor.
fn div_rem_u64(n: u128, divisor: u64) -> (u64, u64) {
    let shift = divisor.leading_zeros();
    let v = divisor << shift;
    let (v1, v0) = (v >> 32, v & 0xffff_ffff);
    let (high, low) = ((n >> 64) as u64, n as u64);
    let upper = if shift == 0 {
        high
    } else {
        (high << shift) | (low >> (64 - shift))
    };
    let lower = low << shift;
    let (u1, u0) = (lower >> 32, lower & 0xffff_ffff);
    const BASE: u64 = 1 << 32;
    let digit = |upper: u64, next: u64| {
        let mut q = upper / v1;
        let mut r = upper % v1;
        while q >= BASE || q * v0 > BASE * r + next {
            q -= 1;
            r += v1;
            if r >= BASE {
                break;
            }
        }
        q
    };
    let q1 = digit(upper, u1);
    let middle = upper
        .wrapping_mul(BASE)
        .wrapping_add(u1)
        .wrapping_sub(q1.wrapping_mul(v));
    let q0 = digit(middle, u0);
    let remainder = middle
        .wrapping_mul(BASE)
        .wrapping_add(u0)
        .wrapping_sub(q0.wrapping_mul(v))
        >> shift;
    ((q1 << 32) | q0, remainder)
}

/// One 64-bit digit of `(rest * 2^64 + next) / divisor` and its remainder,
/// for a divisor with its top bit set and `rest < divisor`. The leading
/// divisor limb estimates the digit at most two too high; comparing the second
/// limb as well makes it exact. The remainder is below the divisor, so the
/// wrapping steps discard only cancelling high bits.
fn div_rem_digit(rest: u128, next: u64, divisor: u128) -> (u64, u128) {
    let (d1, d0) = ((divisor >> 64) as u64, divisor as u64);
    let (mut quotient, mut partial) = if (rest >> 64) as u64 >= d1 {
        (u64::MAX, u128::from(rest as u64) + u128::from(d1))
    } else {
        let (quotient, partial) = div_rem_u64(rest, d1);
        (quotient, u128::from(partial))
    };
    let mut product = widening_mul_u64(quotient, d0);
    while partial <= u128::from(u64::MAX) && product > (partial << 64) | u128::from(next) {
        quotient -= 1;
        partial += u128::from(d1);
        product -= u128::from(d0);
    }
    (quotient, ((partial << 64) | u128::from(next)).wrapping_sub(product))
}

/// `n / d` and `n % d` on native u64 operations. Its cost does not depend on
/// the operands' size.
pub(crate) fn div_rem_native(n: u128, d: u128) -> (u128, u128) {
    let (high, low) = ((n >> 64) as u64, n as u64);
    if d <= u128::from(u64::MAX) {
        let divisor = d as u64;
        if high == 0 {
            return (u128::from(low / divisor), u128::from(low % divisor));
        }
        let (upper, rest) = (high / divisor, high % divisor);
        let (lower, remainder) = div_rem_u64((u128::from(rest) << 64) | u128::from(low), divisor);
        return ((u128::from(upper) << 64) | u128::from(lower), u128::from(remainder));
    }
    // The divisor is above 2^64, so the quotient is one digit. The scaled
    // dividend's leading 128 bits stay below 2^127, under the divisor.
    let shift = d.leading_zeros();
    let (quotient, remainder) = div_rem_digit(n >> (64 - shift), low << shift, d << shift);
    (u128::from(quotient), remainder >> shift)
}

/// Full product of two u64 values. SBF has no 64-bit high multiply, and a
/// u128 multiply is a call; four 32-bit partial products are cheaper.
pub(crate) fn widening_mul_u64(lhs: u64, rhs: u64) -> u128 {
    const LOW: u64 = 0xffff_ffff;
    let (lhs_low, lhs_high) = (lhs & LOW, lhs >> 32);
    let (rhs_low, rhs_high) = (rhs & LOW, rhs >> 32);
    // Each partial product of two 32-bit halves is below 2^64.
    let low_low = lhs_low * rhs_low;
    let low_high = lhs_low * rhs_high;
    let high_low = lhs_high * rhs_low;
    let high_high = lhs_high * rhs_high;
    // Below 3 * 2^32.
    let middle = (low_low >> 32) + (low_high & LOW) + (high_low & LOW);
    let low = (low_low & LOW) | (middle << 32);
    let high = high_high + (low_high >> 32) + (high_low >> 32) + (middle >> 32);
    (u128::from(high) << 64) | u128::from(low)
}

/// Exact 256-bit product as `(high, low)` halves, which order like the product.
fn full_product(lhs: u128, rhs: u128) -> (u128, u128) {
    const LOW: u128 = u64::MAX as u128;
    let (lhs_low, lhs_high) = (lhs as u64, (lhs >> 64) as u64);
    let (rhs_low, rhs_high) = (rhs as u64, (rhs >> 64) as u64);
    let low_low = widening_mul_u64(lhs_low, rhs_low);
    let low_high = widening_mul_u64(lhs_low, rhs_high);
    let high_low = widening_mul_u64(lhs_high, rhs_low);
    let high_high = widening_mul_u64(lhs_high, rhs_high);
    // Below 3 * 2^64. The high half is at most (2^128 - 1)^2 / 2^128.
    let middle = (low_low >> 64) + (low_high & LOW) + (high_low & LOW);
    let low = (low_low & LOW) | (middle << 64);
    let high = high_high + (low_high >> 64) + (high_low >> 64) + (middle >> 64);
    (high, low)
}

/// `(high * 2^128 + low) / divisor` and its remainder, for `high < divisor`:
/// long division with two 64-bit quotient digits.
fn div_rem_wide(high: u128, low: u128, divisor: u128) -> (u128, u128) {
    let (low_high, low_low) = ((low >> 64) as u64, low as u64);
    let join = |upper: u64, lower: u64| (u128::from(upper) << 64) | u128::from(lower);
    if divisor <= u128::from(u64::MAX) {
        let divisor = divisor as u64;
        let (upper, rest) = div_rem_u64(join(high as u64, low_high), divisor);
        let (lower, remainder) = div_rem_u64(join(rest, low_low), divisor);
        return (join(upper, lower), u128::from(remainder));
    }
    let shift = divisor.leading_zeros();
    let divisor = divisor << shift;
    let high = if shift == 0 {
        high
    } else {
        (high << shift) | (low >> (128 - shift))
    };
    let low = low << shift;
    let (upper, rest) = div_rem_digit(high, (low >> 64) as u64, divisor);
    let (lower, remainder) = div_rem_digit(rest, low as u64, divisor);
    (join(upper, lower), remainder >> shift)
}

/// Exact `floor(value * numerator / denominator)` with a checked u128 result.
pub(crate) fn mul_div_rem_u128(value: u128, numerator: u128, denominator: u128) -> Result<(u128, u128)> {
    require!(denominator > 0, ErrorCode::DenominatorOverflow);
    if value == 0 || numerator == 0 {
        return Ok((0, 0));
    }
    if value <= u128::from(u64::MAX) && numerator <= u128::from(u64::MAX) {
        return Ok(div_rem_native(
            widening_mul_u64(value as u64, numerator as u64),
            denominator,
        ));
    }
    // The quotient fits u128 exactly when the product's high half is below the
    // denominator.
    let (high, low) = full_product(value, numerator);
    if high == 0 {
        return Ok(div_rem_native(low, denominator));
    }
    require!(high < denominator, ErrorCode::MarketMathOverflow);
    Ok(div_rem_wide(high, low, denominator))
}

pub(crate) fn mul_div_u128(value: u128, numerator: u128, denominator: u128) -> Result<u128> {
    Ok(mul_div_rem_u128(value, numerator, denominator)?.0)
}

pub(crate) fn mul_div_ceil_u128(value: u128, numerator: u128, denominator: u128) -> Result<u128> {
    let (quotient, remainder) = mul_div_rem_u128(value, numerator, denominator)?;
    quotient
        .checked_add(u128::from(remainder != 0))
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

/// Compare two unsigned ratios without overflowing their u128 cross-products.
/// The cost is bounded for every operand: a concentrated curve makes about a
/// hundred of these comparisons in one recentering swap, and the products pass
/// 128 bits on ordinary deep markets.
pub(crate) fn ratio_lte_full_width(
    left_numerator: u128,
    left_denominator: u128,
    right_numerator: u128,
    right_denominator: u128,
) -> Result<bool> {
    require!(
        left_denominator > 0 && right_denominator > 0,
        ErrorCode::DenominatorOverflow
    );
    let narrow = |value: u128| value <= u128::from(u64::MAX);
    if narrow(left_numerator) && narrow(left_denominator) && narrow(right_numerator) && narrow(right_denominator) {
        return Ok(widening_mul_u64(left_numerator as u64, right_denominator as u64)
            <= widening_mul_u64(right_numerator as u64, left_denominator as u64));
    }
    Ok(full_product(left_numerator, right_denominator) <= full_product(right_numerator, left_denominator))
}

/// Integer square root (floor), Newton's method on u128.
pub fn isqrt(value: u128) -> u128 {
    if value < 2 {
        return value;
    }
    // An eight-bit integer seed is a strict upper bound, including the
    // discarded low bits. Newton still stops only at the exact floor root.
    const ROOTS: [u8; 256] = {
        let mut roots = [0; 256];
        let mut n = 0;
        let mut r = 0;
        while n < 256 {
            if (r + 1) * (r + 1) <= n {
                r += 1;
            }
            roots[n] = r as u8;
            n += 1;
        }
        roots
    };
    let shift = ((128 - value.leading_zeros()).saturating_sub(7).div_ceil(2)) * 2;
    let top = (value >> shift) as usize;
    let mut x = (u128::from(ROOTS[top]) + 1) << (shift / 2);
    loop {
        let next = (x + div_rem_native(value, x).0) / 2;
        if next >= x {
            return x;
        }
        x = next;
    }
}

/// `sqrt(r)` in NAD, where `r_nad = r * NAD`. Returns `sqrt(r) * NAD`.
pub fn sqrt_ratio_nad(r_nad: u128) -> Result<u128> {
    let scaled = r_nad.checked_mul(NAD as u128).ok_or(ErrorCode::MarketMathOverflow)?;
    Ok(isqrt(scaled))
}

/// Converts consensus slot progress to nominal milliseconds for economic math.
/// This is deterministic and cannot be skewed by a block leader's chosen
/// `Clock.unix_timestamp`, but it is not measured wall-clock elapsed time.
/// Skipped slots count; a future slot-cadence change needs a protocol update.
pub fn slots_to_ms(start_slot: u64, end_slot: u64) -> Option<u64> {
    end_slot.checked_sub(start_slot)?.checked_mul(TARGET_MS_PER_SLOT)
}

pub fn taylor_exp(x: i64, scale: u64, precision: u64) -> u64 {
    // For negative x, we calculate exp(-x) and take reciprocal
    let is_negative = x < 0;
    let abs_x = if is_negative { -x } else { x };

    // Choose a suitable n for range reduction
    let n = 10u64;
    // Reduce x by n
    let reduced_x = abs_x / (n as i64);

    // Start with 1 (scaled by `scale`)
    let mut term = scale as u128;
    // Initialize sum with 1 (scaled by `scale`)
    let mut sum = scale as u128;

    // Compute Taylor series terms
    for i in 1..=precision {
        // Compute the next term (scaled) with overflow protection
        term = term
            .checked_mul(reduced_x as u128)
            .map(|t| div_rem_native(t, i as u128 * scale as u128).0)
            .unwrap_or(0);
        // Add the term to the sum with overflow protection
        sum = sum.saturating_add(term);
    }

    // Start with 1 (scaled by `scale`)
    let mut result = scale as u128;
    // Raise the result to the power of n with overflow protection
    for _i in 0..n {
        result = result
            .checked_mul(sum)
            .map(|r| div_rem_native(r, scale as u128).0)
            .unwrap_or(u128::MAX);
    }

    // If x was negative, take reciprocal
    if is_negative {
        result = div_rem_native(scale as u128 * scale as u128, result).0;
    }

    result as u64
}

// Babylonian (Newton's) method (https://en.wikipedia.org/wiki/Methods_of_computing_square_roots#Babylonian_method)
// Safe sqrt function that returns None if the input is negative
pub trait SqrtU128 {
    fn sqrt(&self) -> Option<u128>;
}

impl SqrtU128 for u128 {
    fn sqrt(&self) -> Option<u128> {
        let y = *self;
        if y > 3 {
            let mut z = y;
            let mut x = y.checked_div(2)?.checked_add(1)?;
            while x < z {
                z = x;
                x = (y.checked_div(x)?.checked_add(x)?).checked_div(2)?;
            }
            Some(z)
        } else if y != 0 {
            Some(1)
        } else {
            Some(0)
        }
    }
}

/// Ceiling division: rounds up to the nearest integer
/// Formula: ceil(a / b) = (a + b - 1) / b
/// Returns None on overflow
pub fn ceil_div(a: u128, b: u128) -> Option<u128> {
    if b == 0 {
        return None;
    }
    a.checked_add(b - 1)?.checked_div(b)
}

#[cfg(test)]
include!("../tests/support/arithmetic.rs");

#[cfg(test)]
mod mul_div_tests {
    include!("../tests/math/arithmetic.rs");
}
