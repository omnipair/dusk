// Kani proof harnesses for `math/arithmetic.rs`.
//
// Run one with: cargo kani -p dusk --lib --harness <name>
// Harnesses that divide 128-bit values bound their operands to
// `kani_stubs::DOMAIN_BITS`; their full-width counterparts are the property
// tests in `tests/math/arithmetic_differential.rs`.

use super::*;

dusk_proof! {
    /// `taylor_exp` negates its argument. Every production caller passes a
    /// non-positive value bounded by `-(i64::MAX)`; for that domain it must not
    /// panic and must return a decay factor in `[0, scale]`.
    #[kani::unwind(12)]
    fn taylor_exp_decay_factor_is_bounded() {
        let x: i64 = kani::any();
        kani::assume(x >= -i64::MAX && x <= 0);
        let alpha = taylor_exp(x, NAD, crate::constants::TAYLOR_TERMS);
        assert!(alpha <= NAD);
    }
}

dusk_proof! {
    /// Same function over its whole declared input range (any `i64`).
    /// Expected to fail at `i64::MIN`: documents an unreachable edge.
    #[kani::unwind(12)]
    fn taylor_exp_never_panics_for_any_i64() {
        let x: i64 = kani::any();
        let _ = taylor_exp(x, NAD, crate::constants::TAYLOR_TERMS);
    }
}

dusk_proof! {
    /// Ceiling division is exact: `q * b >= a` and `(q - 1) * b < a`.
    /// Operands below 2^32.
    fn ceil_div_is_the_least_upper_quotient() {
        let a: u64 = crate::kani_stubs::any_bounded();
        let b: u64 = crate::kani_stubs::any_bounded();
        kani::assume(b > 0);
        let q = ceil_div(a as u128, b as u128).unwrap_or_else(|| panic!("unexpected None"));
        assert!(q * b as u128 >= a as u128);
        if q > 0 {
            assert!((q - 1) * (b as u128) < a as u128);
        }
    }
}

dusk_proof! {
    /// Decimal rescaling: rounding up exceeds rounding down by at most one atom,
    /// a nonzero amount never rounds up to zero, and scaling up then down is the
    /// identity. Decimals are bounded to the SPL range used by real mints;
    /// amounts below 2^32.
    fn rescale_amount_rounding_is_tight() {
        let amount: u64 = crate::kani_stubs::any_bounded();
        let from: u8 = kani::any();
        let to: u8 = kani::any();
        kani::assume(from <= 18 && to <= 18);
        let down = rescale_amount(amount as u128, from, to, false).unwrap_or_else(|_| panic!("unexpected Err"));
        let up = rescale_amount(amount as u128, from, to, true).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(up >= down && up - down <= 1);
        if amount > 0 {
            assert!(up > 0);
        }
        let there = rescale_amount(amount as u128, from, to, true).unwrap_or_else(|_| panic!("unexpected Err"));
        if to >= from {
            assert!(rescale_amount(there, to, from, false).unwrap_or_else(|_| panic!("unexpected Err")) == amount as u128);
        }
    }
}

dusk_proof! {
    /// The four-partial-product multiply equals native u128 multiply, for
    /// every pair of u64 operands.
    fn widening_mul_u64_matches_native() {
        let lhs: u64 = kani::any();
        let rhs: u64 = kani::any();
        assert_eq!(widening_mul_u64(lhs, rhs), (lhs as u128) * (rhs as u128));
    }
}

dusk_proof! {
    /// Hand-written two-digit division returns the exact quotient and
    /// remainder on the path it is written for (quotient fits u64). Divisor
    /// below 2^32, so the dividend is below 2^96.
    #[kani::unwind(6)]
    fn div_rem_native_is_exact_on_its_fast_path() {
        let low: u64 = kani::any();
        let d: u64 = crate::kani_stubs::any_bounded();
        let high: u64 = kani::any();
        kani::assume(d > 0 && high < d);
        let n = ((high as u128) << 64) | low as u128;
        let (q, r) = div_rem_native(n, d as u128);
        assert!(r < d as u128);
        assert!(q <= u64::MAX as u128);
        assert!(q * (d as u128) + r == n);
    }
}

dusk_proof! {
    /// Growth distribution keeps `amount * 2^64 + prior = delta * supply + rem`.
    /// Operands below 2^32.
    fn distribute_growth_q64_is_exact() {
        let amount: u64 = crate::kani_stubs::any_bounded();
        let supply: u64 = crate::kani_stubs::any_bounded();
        let prior: u64 = crate::kani_stubs::any_bounded();
        kani::assume(supply > 0);
        let (delta, rem) = distribute_growth_q64(amount, supply, prior).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!((rem as u128) < supply as u128);
        let lhs = ((amount as u128) << 64) + prior as u128;
        assert!(delta.checked_mul(supply as u128).and_then(|v| v.checked_add(rem as u128)) == Some(lhs));
    }
}
