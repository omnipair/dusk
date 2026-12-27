use anchor_lang::prelude::*;

use crate::{
    constants::{
        BPS_DENOMINATOR, MAX_PARAMETER_FEE_BPS, NAD, NATURAL_LOG_OF_TWO_NAD, TARGET_MS_PER_SLOT, TAYLOR_TERMS,
    },
    errors::ErrorCode,
    math::{checked_mul_div, div_rem_native, mul_div_ceil_u128, taylor_exp, widening_mul_u64},
};

const Q64: u128 = 1_u128 << 64;

/// All fee rates and signals use NAD precision (`NAD == 100%`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DynamicFeeConfig {
    pub base_fee_bps: u16,
    pub divergence_fee_share_cap_bps: u16,
    pub volatility_fee_share_cap_bps: u16,
    /// Near-center marginal fee coefficient for squared outward displacement.
    pub divergence_coefficient_nad: u64,
    /// Near-zero pressure coefficient for the decayed volatility accumulator.
    /// The protocol maps that pressure asymptotically below 100%; this
    /// coefficient is a sensitivity control, not a fee-rate cap.
    pub volatility_coefficient_nad: u64,
    pub volatility_half_life_ms: u64,
    pub volatility_shock_cap_nad: u64,
    pub volatility_accumulator_cap_nad: u64,
}

pub(crate) fn validate_fee_share_caps(
    base_fee_bps: u16,
    divergence_fee_share_cap_bps: u16,
    volatility_fee_share_cap_bps: u16,
) -> Result<()> {
    let hard_cap_bps = MAX_PARAMETER_FEE_BPS;
    require!(
        base_fee_bps <= hard_cap_bps
            && divergence_fee_share_cap_bps <= hard_cap_bps
            && volatility_fee_share_cap_bps <= hard_cap_bps,
        ErrorCode::InvalidSwapFeeBps
    );
    let aggregate_bps = base_fee_bps
        .checked_add(divergence_fee_share_cap_bps)
        .and_then(|value| value.checked_add(volatility_fee_share_cap_bps))
        .ok_or(ErrorCode::InvalidSwapFeeBps)?;
    require!(aggregate_bps <= hard_cap_bps, ErrorCode::InvalidSwapFeeBps);
    Ok(())
}

/// Floors one component's budget against the original gross input.
pub(crate) fn gross_fee_budget_floor(gross_input: u64, fee_share_bps: u16) -> Result<u64> {
    require!(fee_share_bps <= BPS_DENOMINATOR, ErrorCode::InvalidSwapFeeBps);
    u64::try_from(
        (gross_input as u128)
            .checked_mul(fee_share_bps as u128)
            .and_then(|value| value.checked_div(BPS_DENOMINATOR as u128))
            .ok_or(ErrorCode::FeeMathOverflow)?,
    )
    .map_err(|_| ErrorCode::FeeMathOverflow.into())
}

/// The base fee is charged, not a cap, so it rounds up: splitting a trade
/// into children below one charged atom would otherwise pay no base fee. It
/// stays within the hard half-of-gross budget, so a one-atom trade remains
/// executable and fee-free.
pub(crate) fn base_fee_amount_ceil(gross: u64, base_fee_bps: u16) -> Result<u64> {
    require!(base_fee_bps <= BPS_DENOMINATOR, ErrorCode::InvalidSwapFeeBps);
    let fee = u64::try_from((u128::from(gross) * u128::from(base_fee_bps)).div_ceil(u128::from(BPS_DENOMINATOR)))
        .map_err(|_| ErrorCode::FeeMathOverflow)?;
    Ok(fee.min(hard_total_fee_budget_floor(gross)))
}

pub(crate) const fn hard_total_fee_budget_floor(gross_input: u64) -> u64 {
    gross_input / 2
}

/// Converts a maximum share of component gross into a maximum marginal toll
/// over executable input: `share / (1 - share)`, rounded down.
pub(crate) fn fee_share_cap_to_marginal_rate_nad(fee_share_cap_bps: u16) -> Result<u64> {
    require!(fee_share_cap_bps <= MAX_PARAMETER_FEE_BPS, ErrorCode::InvalidSwapFeeBps);
    if fee_share_cap_bps == 0 {
        return Ok(0);
    }
    let denominator_bps = BPS_DENOMINATOR
        .checked_sub(fee_share_cap_bps)
        .ok_or(ErrorCode::FeeMathOverflow)?;
    u64::try_from(
        (fee_share_cap_bps as u128)
            .checked_mul(NAD as u128)
            .and_then(|value| value.checked_div(denominator_bps as u128))
            .ok_or(ErrorCode::FeeMathOverflow)?,
    )
    .map_err(|_| ErrorCode::FeeMathOverflow.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DynamicFeePreState {
    /// Frozen concentration center used for every pass of the quote.
    pub center_price_e18: u128,
    /// Accumulator as committed by the last successful swap.
    pub volatility_accumulator_nad: u64,
    pub volatility_last_update_slot: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DynamicFeeQuote {
    pub base_rate_nad: u64,
    pub divergence_rate_nad: u64,
    pub volatility_rate_nad: u64,
    pub total_rate_nad: u64,
    pub base_fee_amount: u64,
    pub divergence_surcharge_amount: u64,
    pub volatility_surcharge_amount: u64,
    pub dynamic_surcharge_amount: u64,
    pub total_fee_amount: u64,
    /// State after applying elapsed-time decay, before the quoted move.
    pub decayed_volatility_nad: u64,
    /// Candidate state to commit only after the swap succeeds.
    pub post_success_volatility_nad: u64,
}

/// Raw-token state potential for u64 reserve coordinates:
///
/// `F(u) = 4*c*u^3 / [denominator_scale*q0*(q0+u)]`.
///
/// The integer part of `u^3/[q0(q0+u)]` is exact. Its remainder is carried at
/// Q64 precision, which bounds final endpoint error below one raw atom for the
/// configured coefficient range. Endpoint differencing therefore remains
/// telescoping and split-resistant without U256/U512 arithmetic.
fn uncapped_divergence_state_potential_raw_saturating(
    outward_coordinate_raw: u64,
    center_input_reserve_raw: u64,
    coefficient_nad: u64,
) -> Result<(u128, bool)> {
    if outward_coordinate_raw == 0 || coefficient_nad == 0 {
        return Ok((0, false));
    }
    require!(center_input_reserve_raw > 0, ErrorCode::InvalidArgument);
    let denominator_scale = (NAD as u128).checked_mul(3).ok_or(ErrorCode::MarketMathOverflow)?;
    let endpoint = center_input_reserve_raw
        .checked_add(outward_coordinate_raw)
        .ok_or(ErrorCode::ReserveOverflow)?;
    let outward = outward_coordinate_raw as u128;
    let center = center_input_reserve_raw as u128;
    let endpoint = endpoint as u128;

    let outward_squared = widening_mul_u64(outward_coordinate_raw, outward_coordinate_raw);
    let (first_quotient, first_remainder) = div_rem_native(outward_squared, center);
    // Here `outward` and `endpoint` are raw u64 reserve coordinates. Split
    // before multiplying: the only remainder product is therefore 64x64 and
    // cannot overflow u128. Sending this stage through the generic 128-round
    // fallback is both unnecessary and dominant in stressed divergence quotes.
    let (whole_shape, shape_remainder) = div_rem_native(first_quotient, endpoint);
    let base_shape = match whole_shape.checked_mul(outward) {
        Some(value) => value,
        None => return Ok((u128::MAX, true)),
    };
    let (carried_shape, second_remainder) = div_rem_native(shape_remainder * outward, endpoint);
    let mut shape = match base_shape.checked_add(carried_shape) {
        Some(value) => value,
        None => return Ok((u128::MAX, true)),
    };

    // Fraction = second_remainder/endpoint
    //          + (first_remainder/center)*(outward/endpoint).
    let first_fraction_q64 = div_rem_native(second_remainder << 64, endpoint).0;
    let carried_fraction_q64 = div_rem_native(
        div_rem_native(first_remainder << 64, center)
            .0
            .checked_mul(outward)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        endpoint,
    )
    .0;
    let mut fraction_q64 = first_fraction_q64
        .checked_add(carried_fraction_q64)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    if fraction_q64 >= Q64 {
        shape = match shape.checked_add(1) {
            Some(value) => value,
            None => return Ok((u128::MAX, true)),
        };
        fraction_q64 -= Q64;
    }

    let coefficient_times_four = (coefficient_nad as u128)
        .checked_mul(4)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    // Split before multiplying. `shape / denominator_scale` contributes the
    // integer part directly, while the remainder product is bounded by
    // `denominator_scale * (4 * u64::MAX)` and therefore fits u128. If the
    // integer product overflows, the final quotient cannot fit u128 either.
    let (shape_whole, shape_rest) = div_rem_native(shape, denominator_scale);
    let Some(integer_product) = shape_whole.checked_mul(coefficient_times_four) else {
        return Ok((u128::MAX, true));
    };
    let remainder_product = shape_rest
        .checked_mul(coefficient_times_four)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let (rest_whole, remainder) = div_rem_native(remainder_product, denominator_scale);
    let Some(whole) = integer_product.checked_add(rest_whole) else {
        return Ok((u128::MAX, true));
    };
    let Some(fraction_product) = fraction_q64.checked_mul(coefficient_times_four) else {
        return Ok((u128::MAX, true));
    };
    let fractional_whole = fraction_product >> 64;
    let correction = div_rem_native(
        remainder
            .checked_add(fractional_whole)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        denominator_scale,
    )
    .0;
    match whole.checked_add(correction) {
        Some(value) => Ok((value, false)),
        None => Ok((u128::MAX, true)),
    }
}

/// Prepared Huberized divergence state for one input-reserve center. The
/// threshold is solved once, then every implicit-solver probe is constant-time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreparedDivergenceStatePotential {
    center_input_reserve_raw: u64,
    coefficient_nad: u64,
    marginal_cap_nad: u64,
    huber_threshold_outward_raw: u64,
    threshold_potential_raw: u128,
    threshold_potential_saturated: bool,
}

impl PreparedDivergenceStatePotential {
    pub(crate) fn new(center_input_reserve_raw: u64, coefficient_nad: u64, marginal_cap_nad: u64) -> Result<Self> {
        require!(center_input_reserve_raw > 0, ErrorCode::InvalidArgument);
        let maximum_outward = u64::MAX - center_input_reserve_raw;
        let huber_threshold_outward_raw = if coefficient_nad == 0 || marginal_cap_nad == 0 {
            0
        } else {
            capped_divergence_outward_raw(center_input_reserve_raw, coefficient_nad, marginal_cap_nad)?
                .min(maximum_outward)
        };
        let (threshold_potential_raw, threshold_potential_saturated) =
            uncapped_divergence_state_potential_raw_saturating(
                huber_threshold_outward_raw,
                center_input_reserve_raw,
                coefficient_nad,
            )?;
        Ok(Self {
            center_input_reserve_raw,
            coefficient_nad,
            marginal_cap_nad,
            huber_threshold_outward_raw,
            threshold_potential_raw,
            threshold_potential_saturated,
        })
    }

    pub(crate) fn state_potential(self, outward_coordinate_raw: u64) -> Result<(u128, bool)> {
        if outward_coordinate_raw == 0 || self.coefficient_nad == 0 || self.marginal_cap_nad == 0 {
            return Ok((0, false));
        }
        require!(
            outward_coordinate_raw <= u64::MAX - self.center_input_reserve_raw,
            ErrorCode::ReserveOverflow
        );
        if outward_coordinate_raw <= self.huber_threshold_outward_raw {
            return uncapped_divergence_state_potential_raw_saturating(
                outward_coordinate_raw,
                self.center_input_reserve_raw,
                self.coefficient_nad,
            );
        }
        if self.threshold_potential_saturated {
            return Ok((u128::MAX, true));
        }
        let tail = (outward_coordinate_raw - self.huber_threshold_outward_raw) as u128;
        let tail_potential = tail
            .checked_mul(self.marginal_cap_nad as u128)
            .and_then(|value| value.checked_div(NAD as u128))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        match self.threshold_potential_raw.checked_add(tail_potential) {
            Some(value) => Ok((value, false)),
            None => Ok((u128::MAX, true)),
        }
    }
}

/// One-shot gross-path toxicity charge from a capped state potential. The
/// caller freezes this result before producing the executable net quote.
pub(crate) fn gross_path_divergence_fee_raw(
    center_input_reserve_raw: u64,
    start_input_reserve_raw: u64,
    gross_end_input_reserve_raw: u64,
    coefficient_nad: u64,
    divergence_fee_share_cap_bps: u16,
) -> Result<(u128, bool)> {
    require!(
        gross_end_input_reserve_raw >= start_input_reserve_raw,
        ErrorCode::InvalidArgument
    );
    if coefficient_nad == 0 || divergence_fee_share_cap_bps == 0 {
        return Ok((0, false));
    }
    let start_outward = start_input_reserve_raw.saturating_sub(center_input_reserve_raw);
    let end_outward = gross_end_input_reserve_raw.saturating_sub(center_input_reserve_raw);
    if end_outward <= start_outward {
        return Ok((0, false));
    }
    let marginal_cap_nad = fee_share_cap_to_marginal_rate_nad(divergence_fee_share_cap_bps)?;
    // The marginal rate only rises with displacement, so a path that ends
    // within the cap never meets the threshold and needs no solve.
    let uncapped = uncapped_divergence_marginal_rate_raw_nad(center_input_reserve_raw, end_outward, coefficient_nad)?
        <= marginal_cap_nad;
    let ((start, start_saturated), (end, end_saturated)) = if uncapped {
        let potential = |outward| {
            uncapped_divergence_state_potential_raw_saturating(outward, center_input_reserve_raw, coefficient_nad)
        };
        (potential(start_outward)?, potential(end_outward)?)
    } else {
        let potential =
            PreparedDivergenceStatePotential::new(center_input_reserve_raw, coefficient_nad, marginal_cap_nad)?;
        (
            potential.state_potential(start_outward)?,
            potential.state_potential(end_outward)?,
        )
    };
    if start_saturated || end_saturated {
        return Ok((u128::MAX, true));
    }
    Ok((end.checked_sub(start).ok_or(ErrorCode::FeeMathOverflow)?, false))
}

/// The largest displacement whose marginal rate is at most `marginal_cap_nad`,
/// for a nonzero coefficient and a cap below `u64::MAX`.
///
/// `uncapped_divergence_marginal_rate_raw_nad` reads the displacement only
/// through `f = floor(outward * 2^48 / (center + outward))`, and every step of
/// it is monotone. The search therefore runs over the 48-bit `f`, on
/// cross-products instead of the rate's divisions, and the largest `f` within
/// the cap gives the displacement in closed form.
fn capped_divergence_outward_raw(
    center_input_reserve_raw: u64,
    coefficient_nad: u64,
    marginal_cap_nad: u64,
) -> Result<u64> {
    const Q48: u64 = 1 << 48;
    // rate <= cap exactly when the shape is below this limit: the rate is
    // floor(shape * 4c / (3 * 2^48)).
    let shape_limit = div_rem_native(
        (u128::from(marginal_cap_nad) + 1) * 3 * u128::from(Q48) - 1,
        4 * u128::from(coefficient_nad),
    )
    .0 + 1;
    let within_cap = |fraction: u64| {
        let squared = (widening_mul_u64(fraction, fraction) >> 48) as u64;
        // Below 2^98, so a saturated limit still compares as above it.
        let shape_numerator = widening_mul_u64(squared, 3 * Q48 - fraction);
        let limit = match u64::try_from(shape_limit) {
            Ok(shape_limit) => widening_mul_u64(shape_limit, Q48 - fraction),
            Err(_) => shape_limit.saturating_mul(u128::from(Q48 - fraction)),
        };
        shape_numerator < limit
    };
    // A zero fraction has a zero rate; `above` stays past the last one within.
    let (mut within, mut above) = (0, Q48);
    while above - within > 1 {
        let middle = within + (above - within) / 2;
        if within_cap(middle) {
            within = middle;
        } else {
            above = middle;
        }
    }
    if above == Q48 {
        return Ok(u64::MAX);
    }
    // outward * 2^48 < above * (center + outward).
    let (outward, _) = div_rem_native(
        widening_mul_u64(above, center_input_reserve_raw) - 1,
        u128::from(Q48 - above),
    );
    Ok(u64::try_from(outward).unwrap_or(u64::MAX))
}

fn uncapped_divergence_marginal_rate_raw_nad(
    center_input_reserve_raw: u64,
    outward_coordinate_raw: u64,
    coefficient_nad: u64,
) -> Result<u64> {
    if outward_coordinate_raw == 0 || coefficient_nad == 0 {
        return Ok(0);
    }
    let outward = outward_coordinate_raw as u128;
    let endpoint = (center_input_reserve_raw as u128)
        .checked_add(outward)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let q48 = 1_u128 << 48;
    let outward_fraction_q48 = div_rem_native(outward << 48, endpoint).0;
    let outward_squared_q48 = outward_fraction_q48
        .checked_mul(outward_fraction_q48)
        .ok_or(ErrorCode::MarketMathOverflow)?
        >> 48;
    let center_fraction_q48 = q48
        .checked_sub(outward_fraction_q48)
        .ok_or(ErrorCode::BrokenInvariant)?;
    require!(center_fraction_q48 > 0, ErrorCode::BrokenInvariant);
    let slope_factor_q48 = q48
        .checked_mul(3)
        .and_then(|value| value.checked_sub(outward_fraction_q48))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let shape_q48 = outward_squared_q48
        .checked_mul(slope_factor_q48)
        .map(|value| div_rem_native(value, center_fraction_q48).0)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let coefficient_times_four = (coefficient_nad as u128)
        .checked_mul(4)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let Some(numerator) = shape_q48.checked_mul(coefficient_times_four) else {
        return Ok(u64::MAX);
    };
    let rate = div_rem_native(numerator, 3 * q48).0;
    Ok(rate.min(u64::MAX as u128) as u64)
}

pub(crate) fn decay_volatility_nad(
    accumulator_nad: u64,
    last_update_slot: u64,
    current_slot: u64,
    half_life_ms: u64,
) -> Result<u64> {
    if accumulator_nad == 0 {
        return Ok(0);
    }
    if half_life_ms == 0 {
        return Ok(0);
    }
    let elapsed_slots = current_slot
        .checked_sub(last_update_slot)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    if elapsed_slots == 0 {
        return Ok(accumulator_nad);
    }
    let elapsed_ms = elapsed_slots
        .checked_mul(TARGET_MS_PER_SLOT)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let exponent = div_rem_native(
        widening_mul_u64(elapsed_ms, NATURAL_LOG_OF_TWO_NAD),
        half_life_ms as u128,
    )
    .0
    .min(i64::MAX as u128) as i64;
    let alpha_nad = taylor_exp(-exponent, NAD, TAYLOR_TERMS) as u128;
    let decayed =
        checked_mul_div(accumulator_nad as u128, alpha_nad, NAD as u128).ok_or(ErrorCode::MarketMathOverflow)?;
    u64::try_from(decayed).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

/// Produces the accumulator candidate for a successful price-changing swap.
///
/// Calling this function does not mutate state. The caller must commit the
/// result only after all swap checks and transfers succeed.
pub(crate) fn volatility_after_success_nad(
    decayed_accumulator_nad: u64,
    start_price_e18: u128,
    end_price_e18: u128,
    shock_cap_nad: u64,
    accumulator_cap_nad: u64,
) -> Result<u64> {
    require!(shock_cap_nad <= accumulator_cap_nad, ErrorCode::InvalidArgument);
    if start_price_e18 == end_price_e18 {
        return Ok(decayed_accumulator_nad.min(accumulator_cap_nad));
    }
    require!(start_price_e18 > 0 && end_price_e18 > 0, ErrorCode::InvalidArgument);
    let high = start_price_e18.max(end_price_e18);
    let low = start_price_e18.min(end_price_e18);
    // A ratio of two prices, so NAD here is the ratio scale.
    let move_nad = mul_div_ceil_u128(high, NAD as u128, low)?
        .checked_sub(NAD as u128)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let capped_shock = move_nad.min(shock_cap_nad as u128) as u64;
    Ok(decayed_accumulator_nad
        .checked_add(capped_shock)
        .ok_or(ErrorCode::MarketMathOverflow)?
        .min(accumulator_cap_nad))
}

pub(crate) fn effective_rate_floor_nad(amount: u64, total_amount: u64) -> Result<u64> {
    if amount == 0 {
        return Ok(0);
    }
    require!(total_amount > 0 && amount < total_amount, ErrorCode::InvalidArgument);
    let rate = (amount as u128)
        .checked_mul(NAD as u128)
        .ok_or(ErrorCode::MarketMathOverflow)?
        / total_amount as u128;
    let rate = u64::try_from(rate).map_err(|_| ErrorCode::MarketMathOverflow)?;
    require!(rate < NAD, ErrorCode::BrokenInvariant);
    Ok(rate)
}

/// Converts non-negative pressure `signal * coefficient` into the asymptotic
/// fee rate `pressure / (1 + pressure)`. It is linear near zero, monotonically
/// increasing, and strictly below 100% for every finite input. Production
/// signal/coefficient bounds limit pressure; the component gross budget is
/// still the authoritative volatility-fee ceiling.
pub(crate) fn asymptotic_scaled_rate_nad(signal_nad: u128, coefficient_nad: u64) -> Result<u64> {
    if signal_nad == 0 || coefficient_nad == 0 {
        return Ok(0);
    }

    // If p = signal*coefficient/NAD^2, rate = NAD*p/(1+p). Evaluating the
    // complementary distance from 100% avoids the potentially 165-bit
    // `pressure*NAD` product:
    //
    // rate = NAD - ceil(NAD^3 / (NAD^2 + signal*coefficient)).
    let Some(pressure_numerator) = signal_nad.checked_mul(coefficient_nad as u128) else {
        return Ok(NAD - 1);
    };
    let nad_squared = (NAD as u128)
        .checked_mul(NAD as u128)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let Some(denominator) = nad_squared.checked_add(pressure_numerator) else {
        return Ok(NAD - 1);
    };
    let nad_cubed = nad_squared
        .checked_mul(NAD as u128)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let complement = if nad_cubed == 0 {
        0
    } else {
        (nad_cubed - 1) / denominator + 1
    };
    let rate = (NAD as u128)
        .checked_sub(complement)
        .ok_or(ErrorCode::BrokenInvariant)?;
    u64::try_from(rate).map_err(|_| ErrorCode::MarketMathOverflow.into())
}

#[cfg(test)]
include!("../../tests/support/amm_fees.rs");

#[cfg(test)]
mod tests {
    include!("../../tests/transitions/amm_fees.rs");
}

#[cfg(kani)]
mod kani_proofs {
    include!("../../tests/kani/amm_fees.rs");
}
