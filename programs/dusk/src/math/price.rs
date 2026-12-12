//! Fixed-point prices. A price is quote units per base unit, both counted at
//! the market amount scale, carried as a `u128` with [`PRICE_DECIMALS`]
//! decimals. Every conversion between prices, amounts and values goes through
//! [`Price`], so the price scale is set in one place ([`PRICE_SCALE`]) and is
//! never confused with NAD, which stays the scale of rates, ratios and
//! weights.
//!
//! [`PRICE_DECIMALS`]: crate::constants::PRICE_DECIMALS
use anchor_lang::prelude::*;

use crate::{
    constants::{NAD, PRICE_SCALE},
    errors::ErrorCode,
    math::{div_rem_native, isqrt, mul_div_rem_u128},
};

/// Direction to round a price conversion. Each caller picks the direction
/// that is conservative for its use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    Down,
    Up,
}

/// Price arithmetic at a fixed-point scale. Program code uses [`Price`], at
/// [`PRICE_SCALE`]; the scale is a parameter so the same code can be tested at
/// both the current and the planned scale.
pub(crate) struct PriceMath<const SCALE: u128>;

/// Price arithmetic at the program's price scale.
pub(crate) type Price = PriceMath<PRICE_SCALE>;

impl<const SCALE: u128> PriceMath<SCALE> {
    /// `numerator * SCALE / denominator`, rounded as asked. Prices from
    /// reserves and amounts from values share this one quotient.
    fn scaled_quotient(numerator: u128, denominator: u128, rounding: Rounding) -> Result<u128> {
        let (quotient, remainder) = mul_div_rem_u128(numerator, SCALE, denominator)?;
        round(quotient, remainder, rounding)
    }

    /// Price of `quote` per `base`, both at the market amount scale:
    /// `quote * SCALE / base`.
    pub(crate) fn from_reserves(quote: u128, base: u128, rounding: Rounding) -> Result<u128> {
        Self::scaled_quotient(quote, base, rounding)
    }

    /// Quote value of a base amount at `price`: `amount * price / SCALE`.
    pub(crate) fn value_at(amount: u128, price: u128, rounding: Rounding) -> Result<u128> {
        let (quotient, remainder) = mul_div_rem_u128(amount, price, SCALE)?;
        round(quotient, remainder, rounding)
    }

    /// Base amount worth a quote value at `price`: `value * SCALE / price`.
    pub(crate) fn amount_for(value: u128, price: u128, rounding: Rounding) -> Result<u128> {
        Self::scaled_quotient(value, price, rounding)
    }

    /// Reciprocal price, `SCALE² / price`, never below one unit. A base price
    /// whose reciprocal is below one unit would otherwise read as zero, which
    /// every price consumer rejects.
    pub(crate) fn invert(price: u128, rounding: Rounding) -> Result<u128> {
        let square = SCALE.checked_mul(SCALE).ok_or(ErrorCode::MarketMathOverflow)?;
        if price == 0 {
            return err!(ErrorCode::MarketMathOverflow);
        }
        // Risk observes this on every swap: SCALE² and a u64 price take the
        // native divide, as the whole-nad reciprocal did.
        let (quotient, remainder) = div_rem_native(square, price);
        Ok(round(quotient, remainder, rounding)?.max(1))
    }

    /// Concentrated-curve coordinate of a price: `sqrt(price / SCALE) * NAD`,
    /// floored. The curve keeps this coordinate at NAD whatever the price
    /// scale, so its geometry does not change with it.
    pub(crate) fn sqrt(price: u128) -> Result<u128> {
        // NAD² / SCALE re-expresses the price at NAD²; SCALE divides NAD².
        let to_nad_squared = u128::from(NAD) * u128::from(NAD) / SCALE;
        let scaled = price.checked_mul(to_nad_squared).ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(isqrt(scaled))
    }
}

fn round(quotient: u128, remainder: u128, rounding: Rounding) -> Result<u128> {
    if rounding == Rounding::Up && remainder != 0 {
        return quotient
            .checked_add(1)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into());
    }
    Ok(quotient)
}

// The square-root coordinate assumes the scale divides NAD².
const _: () = assert!((NAD as u128 * NAD as u128).is_multiple_of(PRICE_SCALE));

#[cfg(test)]
mod tests {
    include!("../tests/math/price.rs");
}
