use anchor_lang::prelude::*;

use crate::{
    constants::{BPS_DENOMINATOR, NAD, NATURAL_LOG_OF_TWO_NAD, TAYLOR_TERMS},
    errors::ErrorCode,
    math::{mul_div_u128, slots_to_ms, taylor_exp},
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

// The first component is the nearest whole NAD unit. The signed remainder
// retains the exact e18 state across serialization and subsequent updates.
pub(crate) fn price_ema(previous: (u64, i32), observed_nad: u64, alpha_nad: u64) -> (u64, i32) {
    let (last_nad, fraction_e18) = previous;
    if last_nad == 0 || observed_nad == 0 {
        return (observed_nad, 0);
    }
    if alpha_nad == NAD || previous == (observed_nad, 0) {
        return previous;
    }

    // NAD prices times NAD weights are already e18. Only the old fraction
    // needs a division. Its magnitude is at most NAD/2, so its weighted
    // product fits i64 even at full retention.
    let weighted_fraction = i64::from(fraction_e18) * alpha_nad as i64;
    let retained_fraction = (weighted_fraction + weighted_fraction.signum() * (NAD / 2) as i64) / NAD as i64;
    let next_e18 = i128::from(last_nad) * i128::from(alpha_nad)
        + i128::from(observed_nad) * i128::from(NAD - alpha_nad)
        + i128::from(retained_fraction);
    let scale = i128::from(NAD);
    let rounded_nad = (next_e18 + scale / 2) / scale;
    (rounded_nad as u64, (next_e18 - rounded_nad * scale) as i32)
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
