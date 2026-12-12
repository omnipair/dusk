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
    math::{div_rem_native, isqrt, mul_div_rem_u128, widening_mul_u64},
};

/// Direction to round a price conversion. Each caller picks the direction
/// that is conservative for its use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    Down,
    Up,
}

/// Price arithmetic at a fixed-point scale. Program code uses [`Price`], at
/// [`PRICE_SCALE`]; the scale is a parameter so the same code is tested at
/// both 1e9 and 1e18.
pub(crate) struct PriceMath<const SCALE: u128>;

/// Price arithmetic at the program's price scale.
pub(crate) type Price = PriceMath<PRICE_SCALE>;

impl<const SCALE: u128> PriceMath<SCALE> {
    /// `numerator * SCALE / denominator`, rounded as asked. Prices from
    /// reserves, amounts from values and reciprocals share this one quotient.
    fn scaled_quotient(numerator: u128, denominator: u128, rounding: Rounding) -> Result<u128> {
        require!(denominator > 0, ErrorCode::DenominatorOverflow);
        // One native division when the quotient fits u64: a price below
        // about 18 from reserves, or a reciprocal of a price above about 0.05.
        if numerator <= u128::from(u64::MAX) && denominator <= u128::from(u64::MAX) && SCALE <= u128::from(u64::MAX) {
            let product = widening_mul_u64(numerator as u64, SCALE as u64);
            if product >> 64 < denominator {
                let (quotient, remainder) = div_rem_native(product, denominator);
                return round(quotient, remainder, rounding);
            }
        }
        // Otherwise SCALE = (SCALE / NAD) * NAD in two quotients, each a
        // native division for u64 operands: the second divides a remainder
        // below the denominator, so its quotient always fits u64. A single
        // product would take the software u128 division instead.
        let (whole, rest) = mul_div_rem_u128(numerator, SCALE / u128::from(NAD), denominator)?;
        let (fraction, remainder) = mul_div_rem_u128(rest, u128::from(NAD), denominator)?;
        let quotient = whole
            .checked_mul(u128::from(NAD))
            .and_then(|whole| whole.checked_add(fraction))
            .ok_or(ErrorCode::MarketMathOverflow)?;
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
        if price == 0 {
            return err!(ErrorCode::MarketMathOverflow);
        }
        // Risk observes this on every swap; the shared quotient keeps it on
        // native divisions for every u64 price above about 5e-11.
        Ok(Self::scaled_quotient(SCALE, price, rounding)?.max(1))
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

// The square-root coordinate assumes the scale divides NAD², and the
// two-quotient split assumes NAD divides the scale.
const _: () = assert!((NAD as u128 * NAD as u128).is_multiple_of(PRICE_SCALE));
const _: () = assert!(PRICE_SCALE.is_multiple_of(NAD as u128));

#[cfg(test)]
mod tests {
    include!("../tests/math/price.rs");
}
