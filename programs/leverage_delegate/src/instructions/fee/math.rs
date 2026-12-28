//! Exact fee-order arithmetic: amounts are raw token atoms, prices quote per
//! base at the market's 1e18 scale over normalized amounts.
use super::*;

/// `floor(a * b / d)` over a 256-bit product; `None` when `d` is zero or the
/// quotient does not fit.
pub(crate) fn mul_div_floor(a: u128, b: u128, d: u128) -> Option<u128> {
    if d == 0 {
        return None;
    }
    if let Some(product) = a.checked_mul(b) {
        return Some(product / d);
    }
    const LOW: u128 = u64::MAX as u128;
    let (a1, a0) = (a >> 64, a & LOW);
    let (b1, b0) = (b >> 64, b & LOW);
    let (p00, p01, p10, p11) = (a0 * b0, a0 * b1, a1 * b0, a1 * b1);
    let middle = (p00 >> 64) + (p01 & LOW) + (p10 & LOW);
    let low = (p00 & LOW) | (middle << 64);
    let high = p11 + (p01 >> 64) + (p10 >> 64) + (middle >> 64);
    if high >= d {
        return None;
    }
    // Long division of high:low by d, with high < d throughout.
    let (mut remainder, mut quotient) = (high, 0u128);
    for bit in (0..128).rev() {
        let carry = remainder >> 127;
        remainder = (remainder << 1) | ((low >> bit) & 1);
        if carry == 1 || remainder >= d {
            remainder = remainder.wrapping_sub(d);
            quotient |= 1 << bit;
        }
    }
    Some(quotient)
}

fn pow10(decimals: u8) -> Result<u128> {
    10u128
        .checked_pow(u32::from(decimals))
        .ok_or_else(|| error!(LeverageDelegateError::MathOverflow))
}

/// Quote atoms `base` atoms are worth at `price_e18`, rounded down.
pub(crate) fn quote_value(
    base: u64,
    price_e18: u128,
    base_decimals: u8,
    quote_decimals: u8,
) -> Result<u128> {
    let scaled = u128::from(base)
        .checked_mul(pow10(quote_decimals)?)
        .ok_or(LeverageDelegateError::MathOverflow)?;
    let denominator = PRICE_SCALE
        .checked_mul(pow10(base_decimals)?)
        .ok_or(LeverageDelegateError::MathOverflow)?;
    mul_div_floor(scaled, price_e18, denominator)
        .ok_or_else(|| error!(LeverageDelegateError::MathOverflow))
}

/// Base atoms `quote` atoms buy at `price_e18`, rounded down once:
/// `floor(floor(x / p) / q) = floor(x / (p q))`, so dividing by the price
/// before the quote scale loses nothing.
pub(crate) fn base_value(
    quote: u64,
    price_e18: u128,
    base_decimals: u8,
    quote_decimals: u8,
) -> Result<u128> {
    let scaled = u128::from(quote)
        .checked_mul(pow10(base_decimals)?)
        .ok_or(LeverageDelegateError::MathOverflow)?;
    let at_price =
        mul_div_floor(scaled, PRICE_SCALE, price_e18).ok_or(LeverageDelegateError::MathOverflow)?;
    Ok(at_price / pow10(quote_decimals)?)
}

/// `amount` less `bps` of it, rounded down.
pub(crate) fn less_bps(amount: u128, bps: u16) -> u128 {
    amount - amount * u128::from(bps) / u128::from(BPS_DENOMINATOR)
}

/// The swap that brings claimed `(base, quote)` to the curve's reserve ratio
/// `(base_reserve, quote_reserve)` before a proportional deposit, the trade
/// valued at `price_e18`: `Some((true, x))` sells `x` base, `Some((false,
/// y))` sells `y` quote, `None` when nothing needs selling. Selling `x` base
/// at price p leaves `(base - x) / Rb = (quote + x p) / Rq`.
pub(crate) fn rebalancing_swap(
    base: u64,
    quote: u64,
    base_reserve: u64,
    quote_reserve: u64,
    price_e18: u128,
    base_decimals: u8,
    quote_decimals: u8,
) -> Result<Option<(bool, u64)>> {
    require!(
        base_reserve > 0 && quote_reserve > 0,
        LeverageDelegateError::InvalidFeeOrder
    );
    let (rb, rq) = (u128::from(base_reserve), u128::from(quote_reserve));
    let reserve_value = quote_value(base_reserve, price_e18, base_decimals, quote_decimals)?;
    let denominator = reserve_value
        .checked_add(rq)
        .ok_or(LeverageDelegateError::MathOverflow)?;
    let overflow = || error!(LeverageDelegateError::MathOverflow);
    let quote_in_base = mul_div_floor(u128::from(quote), rb, rq).ok_or_else(overflow)?;
    if u128::from(base) > quote_in_base {
        let sell = mul_div_floor(u128::from(base) - quote_in_base, rq, denominator)
            .ok_or_else(overflow)?;
        return Ok((sell > 0).then_some((true, u64::try_from(sell).map_err(|_| overflow())?)));
    }
    let base_in_quote = mul_div_floor(u128::from(base), rq, rb).ok_or_else(overflow)?;
    if u128::from(quote) > base_in_quote {
        let sell = mul_div_floor(
            u128::from(quote) - base_in_quote,
            reserve_value,
            denominator,
        )
        .ok_or_else(overflow)?;
        return Ok((sell > 0).then_some((false, u64::try_from(sell).map_err(|_| overflow())?)));
    }
    Ok(None)
}

/// srLP a proportional deposit of `(base, quote)` mints at least, before the
/// owner's slippage: the smaller side's share of `supply`.
pub(crate) fn proportional_srlp(
    base: u64,
    quote: u64,
    base_reserve: u64,
    quote_reserve: u64,
    supply: u64,
) -> u128 {
    let side = |amount: u64, reserve: u64| {
        mul_div_floor(u128::from(amount), u128::from(supply), u128::from(reserve)).unwrap_or(0)
    };
    if base_reserve == 0 || quote_reserve == 0 {
        return 0;
    }
    side(base, base_reserve).min(side(quote, quote_reserve))
}
