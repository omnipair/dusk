use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, NAD, NATURAL_LOG_OF_TWO_NAD, TAYLOR_TERMS},
    errors::ErrorCode,
    math::{div_floor_ceil_i64, div_rem_native, mul_div_u128, slots_to_ms, taylor_exp, widening_mul_u64},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DynamicCollateralTerms {
    pub max_debt_nad: u128,
    pub max_cf_bps: u16,
    pub liquidation_cf_bps: u16,
}

pub(crate) fn health_bps(utilized_collateral_value_nad: u128, effective_debt_nad: u128) -> Result<u64> {
    if effective_debt_nad == 0 {
        return Ok(u64::MAX);
    }
    // Beyond this whole-number ratio, even the floored result exceeds u64.
    let scale = u128::from(BPS_DENOMINATOR);
    if let Some(scaled) = utilized_collateral_value_nad.checked_mul(scale) {
        return Ok(u64::try_from(scaled / effective_debt_nad).unwrap_or(u64::MAX));
    }
    if utilized_collateral_value_nad / effective_debt_nad > u128::from(u64::MAX) / scale {
        return Ok(u64::MAX);
    }
    let health = crate::math::mul_div_u128(utilized_collateral_value_nad, scale, effective_debt_nad)?;
    Ok(u64::try_from(health).unwrap_or(u64::MAX))
}

pub(crate) fn ema_decay_nad(last_slot: u64, current_slot: u64, half_life_ms: u64) -> u64 {
    let Some(dt) = slots_to_ms(last_slot, current_slot) else {
        return NAD;
    };
    if dt == 0 || half_life_ms == 0 {
        return NAD;
    }
    let x = div_rem_native(widening_mul_u64(dt, NATURAL_LOG_OF_TWO_NAD), half_life_ms as u128)
        .0
        .min(i64::MAX as u128) as i64;
    taylor_exp(-x, NAD, TAYLOR_TERMS)
}

/// One step of a price EMA at `PRICE_SCALE`, carried as `(value, remainder)`:
/// the nearest whole unit and a signed remainder in billionths of a unit
/// (NAD) within `[-NAD/2, NAD/2)`, so the EMA is `value + remainder / NAD`.
/// It moves toward the observation by `1 - alpha` of the distance, rounded to
/// a billionth of a unit. Steps far below one unit accumulate in the
/// remainder, so the EMA keeps its half-life at every price, and frequent
/// updates cannot hold it short of a steady observation: while the value
/// differs from the observation the step is at least one billionth. Zero is
/// the uninitialised sentinel: either side at zero yields the observation.
pub(crate) fn price_ema(previous: (u128, i32), observed: u128, alpha_nad: u64) -> (u128, i32) {
    let (value, remainder) = previous;
    if value == 0 || observed == 0 {
        return (observed, 0);
    }
    if alpha_nad >= NAD || previous == (observed, 0) {
        return previous;
    }
    let scale = NAD as i64;
    let weight = NAD - alpha_nad;
    // In billionths the next EMA is value * NAD + (observed - value) * weight
    // + remainder * alpha / NAD. The distance splits at NAD, so its whole
    // part moves by whole units, `units * weight` never exceeding the
    // distance, and the rest stays below NAD² billionths, within i64.
    let (units, sub_unit) = div_rem_native(value.abs_diff(observed), u128::from(NAD));
    let moved = units * u128::from(weight);
    // Neither product below can wrap: `sub_unit`, `weight`, `alpha` and the
    // remainder's magnitude are all at most one NAD.
    let toward = (sub_unit as i64).wrapping_mul(weight as i64);
    let weighted_remainder = i64::from(remainder).wrapping_mul(alpha_nad as i64);
    // The nearest billionth, ties away from zero.
    let retained = ((weighted_remainder.unsigned_abs() + NAD / 2) / NAD) as i64 * weighted_remainder.signum();
    let billionths = if observed > value { toward } else { -toward } + retained;
    // The nearest whole unit, ties up. The next EMA lies between the previous
    // one and the observation, so the value stays within [1, max(value,
    // observed)].
    let whole = div_floor_ceil_i64(billionths + scale / 2, NAD).0 as i64;
    let next_remainder = billionths - whole * scale;
    let base = if observed > value { value + moved } else { value - moved };
    let next_value = if whole >= 0 {
        base + whole as u128
    } else {
        base - u128::from(whole.unsigned_abs())
    };
    (next_value, next_remainder as i32)
}

pub(crate) fn ema_u128(last_ema: u128, input: u128, last_slot: u64, current_slot: u64, half_life_ms: u64) -> u128 {
    let alpha = u128::from(ema_decay_nad(last_slot, current_slot, half_life_ms));
    if alpha == u128::from(NAD) {
        return last_ema;
    }
    // floor((input * (NAD - alpha) + last * alpha) / NAD), moved from the
    // older value by a weighted difference. The products of the weighted sum
    // exceed u128 for curve depths above about 3e29 units; the difference
    // form is exact for every u128 input and cannot overflow, because the
    // weighted step never exceeds the difference.
    if input >= last_ema {
        let step = mul_div_u128(input - last_ema, (NAD as u128).saturating_sub(alpha), NAD as u128);
        step.map_or(input, |step| last_ema + step)
    } else {
        let step = mul_div_u128(last_ema - input, alpha, NAD as u128);
        step.map_or(last_ema, |step| input + step)
    }
}

/// EMA variant for signals where zero is a real observation rather than an
/// uninitialized sentinel. Initialization is bound to `last_slot`, allowing a
/// funding-rate signal to decay toward zero over its configured half-life.
pub(crate) fn ema_u128_including_zero(
    last_ema: u128,
    input: u128,
    last_slot: u64,
    current_slot: u64,
    half_life_ms: u64,
) -> u128 {
    if last_slot == 0 {
        return input;
    }
    ema_u128(last_ema, input, last_slot, current_slot, half_life_ms)
}

/// Utilization of a side, in bps, as `borrowed / (borrowed + idle_cash)`.
/// Returns 0 when nothing is supplied, clamped to `BPS_DENOMINATOR`.
pub fn utilization_bps(borrowed: u128, idle_cash: u128) -> Result<u64> {
    let supplied = borrowed.checked_add(idle_cash).ok_or(ErrorCode::MarketMathOverflow)?;
    if supplied == 0 {
        return Ok(0);
    }
    let util = borrowed
        .checked_mul(BPS_DENOMINATOR as u128)
        .and_then(|value| value.checked_div(supplied))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    Ok(u64::try_from(util.min(BPS_DENOMINATOR as u128)).unwrap_or(BPS_DENOMINATOR as u64))
}

/// Split a debt repayment into the principal returned to the reserve and the
/// interest owed to suppliers, proportional to the outstanding debt.
///
/// `total_debt = shares * index >= principal`, `repaid <= total_debt`. The
/// interest portion is what a repay/close path settles against the interest
/// ledger. Principal is rounded **down** (so interest rounds up), so the
/// credited interest a repayment settles is never understated.
pub fn realized_interest_split(repaid: u64, total_debt: u128, principal: u128) -> Result<(u64, u64)> {
    require!(total_debt >= principal, ErrorCode::MarketMathOverflow);
    let repaid_u = repaid as u128;
    require!(repaid_u <= total_debt, ErrorCode::InsufficientDebt);
    if repaid_u == 0 {
        return Ok((0, 0));
    }
    let principal_paid = if repaid_u == total_debt {
        principal
    } else {
        principal
            .checked_mul(repaid_u)
            .and_then(|value| value.checked_div(total_debt))
            .ok_or(ErrorCode::MarketMathOverflow)?
    };
    let interest_paid = repaid_u
        .checked_sub(principal_paid)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let principal_paid = u64::try_from(principal_paid).map_err(|_| ErrorCode::MarketMathOverflow)?;
    let interest_paid = u64::try_from(interest_paid).map_err(|_| ErrorCode::MarketMathOverflow)?;
    Ok((principal_paid, interest_paid))
}

#[cfg(test)]
mod tests {
    include!("../tests/math/interest.rs");
}

#[cfg(kani)]
mod kani_proofs {
    include!("../tests/kani/risk.rs");
}
