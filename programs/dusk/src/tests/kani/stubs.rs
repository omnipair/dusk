// Verification-only replacements, used by the Kani harnesses in this directory.

use anchor_lang::{error::Error, prelude::Result, solana_program::program_error::ProgramError};

use crate::{
    constants::{NAD, TAYLOR_TERMS},
    errors::ErrorCode,
};

// Anchor builds every error with formatted strings (`name`, `to_string`,
// `Display`), which makes the model checker explore the whole `core::fmt`
// machinery and run out of memory. These stubs keep error paths intact (an
// `Err` is still returned exactly where the program returns one) but carry no
// message.

pub fn error_from_code(_code: ErrorCode) -> Error {
    Error::from(ProgramError::Custom(0))
}

pub fn with_values<A: ToString, B: ToString>(error: Error, _values: (A, B)) -> Error {
    error
}

pub fn error_name(_code: &ErrorCode) -> String {
    String::new()
}

pub fn error_message(_code: &ErrorCode, _f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
    Ok(())
}

/// `unwrap` without formatting the error.
pub fn ok<T>(result: Result<T>) -> T {
    match value(result) {
        Some(value) => value,
        None => panic!("unexpected Err"),
    }
}

/// `ok` without dropping the error: freeing its boxed strings is slow to model
/// and no part of the program's arithmetic.
pub fn value<T>(result: Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            core::mem::forget(error);
            None
        }
    }
}

// Contract stubs. A SAT solver cannot reason about a 128-bit product divided
// by a symbolic 128-bit divisor, so harnesses over the full type range replace
// the primitive with an arbitrary result limited only by facts that follow
// from its exact specification. The specifications are proved for every input
// in the Lean development (`formal/lean/Dusk/Arithmetic`: `mulDivRem_eq`,
// `divRemNative_eq`), and so are these facts (`mulDivRem_contract`,
// `divRemNative_contract`). `mul_div_rem_u128_meets_its_contract` checks the
// shipped code at a bounded width. A harness that uses one of these is
// therefore a proof about the caller, not about the primitive.

/// Linear consequences of `q * d + r == v * n` with `r < d`, for nonzero `v`,
/// `n` and `d`. `v < d` gives `v * n < d * n`, so `q < n`; `v == d` gives
/// `q == n` and `r == 0`; `v > d` gives `q >= n`; `v < 2 d` gives `q < 2 n`; and
/// the same with `v` and `n` exchanged. When both are at most `d`,
/// `(d - v) * (d - n) >= 0` gives `q + d >= v + n`.
pub fn mul_div_facts(value: u128, numerator: u128, denominator: u128, quotient: u128, remainder: u128) -> bool {
    let bounded = |factor: u128, other: u128| {
        (factor >= denominator || quotient < other)
            && (factor != denominator || (quotient == other && remainder == 0))
            && (factor <= denominator || quotient >= other)
            && (factor >> 1 >= denominator || quotient >> 1 < other)
    };
    remainder < denominator
        && bounded(value, numerator)
        && bounded(numerator, value)
        && (value > denominator
            || numerator > denominator
            || denominator - value >= numerator
            || quotient >= numerator - (denominator - value))
}

/// `mul_div_rem_u128`: the exact quotient and remainder of `v * n / d`, or an
/// error when `d` is zero or the quotient exceeds u128, which needs both
/// factors above `d`.
pub fn mul_div_rem_contract(value: u128, numerator: u128, denominator: u128) -> Result<(u128, u128)> {
    if denominator == 0 {
        return Err(error_from_code(ErrorCode::DenominatorOverflow));
    }
    if value == 0 || numerator == 0 {
        return Ok((0, 0));
    }
    if value > denominator && numerator > denominator && kani::any() {
        return Err(error_from_code(ErrorCode::MarketMathOverflow));
    }
    let (quotient, remainder) = (kani::any(), kani::any());
    kani::assume(mul_div_facts(value, numerator, denominator, quotient, remainder));
    Ok((quotient, remainder))
}

/// `mul_div_rem_u128` as its one exact result, for harnesses whose products
/// all fit u128.
pub fn mul_div_rem_exact(value: u128, numerator: u128, denominator: u128) -> Result<(u128, u128)> {
    if denominator == 0 {
        return Err(error_from_code(ErrorCode::DenominatorOverflow));
    }
    let product = value.checked_mul(numerator);
    assert!(product.is_some(), "product beyond the harness's range");
    Ok(div_rem_exact(product.unwrap_or_default(), denominator))
}

/// `div_rem_native`: the one pair with `q * d + r == n` and `r < d`.
pub fn div_rem_exact(n: u128, d: u128) -> (u128, u128) {
    let (quotient, remainder) = div_rem_contract(n, d);
    kani::assume(
        quotient
            .checked_mul(d)
            .and_then(|product| product.checked_add(remainder))
            == Some(n),
    );
    (quotient, remainder)
}

/// `div_rem_native` without the product, for callers that need only the ranges
/// of its results.
pub fn div_rem_contract(n: u128, d: u128) -> (u128, u128) {
    assert!(d > 0, "division by zero");
    let (quotient, remainder) = (kani::any(), kani::any());
    kani::assume(remainder < d && quotient <= n && (n >= d || (quotient == 0 && remainder == n)));
    (quotient, remainder)
}

/// `widening_mul_u64`: the full product, which always fits u128
/// (`wideningMul_eq`).
pub fn widening_mul_contract(lhs: u64, rhs: u64) -> u128 {
    u128::from(lhs) * u128::from(rhs)
}

/// `taylor_exp` on the only domain its callers use, a decay exponent in
/// `(i64::MIN, 0]` at NAD scale. The Lean theorem `decay_bounds` proves the
/// bound for every such exponent.
pub fn taylor_exp_contract(x: i64, scale: u64, precision: u64) -> u64 {
    assert!(x <= 0 && x > i64::MIN && scale == NAD && precision == TAYLOR_TERMS);
    let factor: u64 = kani::any();
    kani::assume(factor <= NAD);
    factor
}

/// Wraps a harness with the four error stubs above.
macro_rules! dusk_proof {
    ($(#[$meta:meta])* fn $name:ident() $body:block) => {
        #[kani::proof]
        #[kani::stub(
            <anchor_lang::error::Error as core::convert::From<crate::errors::ErrorCode>>::from,
            crate::kani_stubs::error_from_code
        )]
        #[kani::stub(anchor_lang::error::Error::with_values, crate::kani_stubs::with_values)]
        #[kani::stub(crate::errors::ErrorCode::name, crate::kani_stubs::error_name)]
        #[kani::stub(<crate::errors::ErrorCode as core::fmt::Display>::fmt, crate::kani_stubs::error_message)]
        $(#[$meta])*
        fn $name() $body
    };
}
// The harness modules come before this one, so they import the macro by path.
pub(crate) use dusk_proof;
