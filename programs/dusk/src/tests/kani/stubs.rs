// Verification-only replacements for Anchor's error constructors.
//
// Anchor builds every error with formatted strings (`to_string`, `Display`),
// which makes the model checker explore the whole `core::fmt` machinery and
// run out of memory. These stubs keep error *paths* intact (an `Err` is still
// returned exactly where the program returns one) but carry no message.
// They change no `Ok` result, so every property below is about real code.

use anchor_lang::{error::Error, solana_program::program_error::ProgramError};

pub fn error_from_code(_code: crate::errors::ErrorCode) -> Error {
    Error::from(ProgramError::Custom(0))
}

pub fn with_values<A: ToString, B: ToString>(error: Error, _values: (A, B)) -> Error {
    error
}

/// Bit width of the operand domain for harnesses that divide 128-bit values.
/// CBMC encodes every u128 division as a full circuit; bounding the operands
/// keeps those proofs to minutes. The differential tests in
/// `tests/math/arithmetic_differential.rs` sample the full width.
pub const DOMAIN_BITS: u32 = 32;

/// A symbolic `u64` below `2^DOMAIN_BITS`.
pub fn any_bounded() -> u64 {
    let value: u64 = kani::any();
    kani::assume(value >> DOMAIN_BITS == 0);
    value
}

/// Wraps a harness with the two error-constructor stubs above.
macro_rules! dusk_proof {
    ($(#[$meta:meta])* fn $name:ident() $body:block) => {
        #[kani::proof]
        #[kani::stub(<anchor_lang::error::Error as core::convert::From<crate::errors::ErrorCode>>::from, crate::kani_stubs::error_from_code)]
        #[kani::stub(anchor_lang::error::Error::with_values, crate::kani_stubs::with_values)]
        $(#[$meta])*
        fn $name() $body
    };
}
