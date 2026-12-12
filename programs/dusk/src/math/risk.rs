use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, NAD, NATURAL_LOG_OF_TWO_NAD, TAYLOR_TERMS},
    errors::ErrorCode,
    math::{div_rem_native, mul_div_u128, slots_to_ms, taylor_exp},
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
    let x = (dt as u128)
        .saturating_mul(NATURAL_LOG_OF_TWO_NAD as u128)
        .checked_div(half_life_ms as u128)
        .unwrap_or(u128::MAX)
        .min(i64::MAX as u128) as i64;
    taylor_exp(-x, NAD, TAYLOR_TERMS)
}

// The first component is the nearest whole price unit. The signed remainder
// keeps the state exact at NAD times that unit across serialization and
// subsequent updates.
pub(crate) fn price_ema(previous: (u128, i32), observed: u128, alpha_nad: u64) -> (u128, i32) {
    let (last, fraction) = previous;
    if last == 0 || observed == 0 {
        return (observed, 0);
    }
    if alpha_nad == NAD || previous == (observed, 0) {
        return previous;
    }

    // The state is V = last * NAD + fraction, with |fraction| <= NAD / 2, and
    // V' = last * alpha + observed * (NAD - alpha) + round(fraction * alpha / NAD).
    // Written as V' = observed * NAD + (last - observed) * alpha + retained,
    // the weighted difference splits exactly into whole units and a remainder
    // below NAD, so no product of a price and a weight is formed. The old
    // fraction's weighted product fits i64 even at full retention.
    let weighted_fraction = i64::from(fraction) * alpha_nad as i64;
    let retained = (weighted_fraction + weighted_fraction.signum() * (NAD / 2) as i64) / NAD as i64;
    let (units, sub_unit) = div_rem_native(last.abs_diff(observed), u128::from(NAD));
    // `sub_unit` and `alpha_nad` are below NAD, so their product fits u64,
    // and `units * alpha_nad` stays below the difference.
    let weighted = sub_unit as u64 * alpha_nad;
    let whole = units * u128::from(alpha_nad) + u128::from(weighted / NAD);
    // `remainder < NAD` and `|retained| <= NAD / 2`, so the carried part lies
    // in (-NAD, 2 * NAD) and rounds to -1, 0 or 1 whole units.
    let remainder = (weighted % NAD) as i64;
    let scale = NAD as i64;
    let carried = if last >= observed {
        remainder + retained + scale / 2
    } else {
        retained + scale / 2 - remainder
    };
    let carry = carried.div_euclid(scale);
    let next_fraction = carried - carry * scale - scale / 2;
    // V' >= min(last, observed) * NAD - NAD / 2 > 0, so the rounded unit is
    // never negative.
    let moved = if last >= observed {
        observed + whole
    } else {
        observed - whole
    };
    let rounded = if carry >= 0 {
        moved + carry as u128
    } else {
        moved - carry.unsigned_abs() as u128
    };
    (rounded, next_fraction as i32)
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
