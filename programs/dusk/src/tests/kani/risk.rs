// Kani proof harnesses for `math/risk.rs`.
use super::*;

dusk_proof! {
    /// Utilization stays in `[0, 10_000]` bps, is zero with no debt and full with
    /// no idle cash. Operands below 2^32.
    fn utilization_bps_is_a_bounded_ratio() {
        let borrowed: u64 = crate::kani_stubs::any_bounded();
        let idle: u64 = crate::kani_stubs::any_bounded();
        let u = utilization_bps(borrowed as u128, idle as u128).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(u <= BPS_DENOMINATOR as u64);
        if borrowed == 0 {
            assert!(u == 0);
        }
        if borrowed > 0 && idle == 0 {
            assert!(u == BPS_DENOMINATOR as u64);
        }
    }
}

dusk_proof! {
    /// A repayment splits into principal and interest that sum to the repayment.
    /// Principal never exceeds outstanding principal, interest never exceeds
    /// outstanding interest, and a full repayment returns exactly the principal.
    /// Operands below 2^32.
    fn realized_interest_split_conserves_and_is_bounded() {
        let repaid: u64 = crate::kani_stubs::any_bounded();
        let total: u64 = crate::kani_stubs::any_bounded();
        let principal: u64 = crate::kani_stubs::any_bounded();
        kani::assume(principal <= total && repaid <= total);
        let (p, i) = realized_interest_split(repaid, total as u128, principal as u128).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(p as u128 + i as u128 == repaid as u128);
        assert!(p <= principal);
        assert!(i <= total - principal);
        if repaid == total {
            assert!(p == principal);
        }
    }
}

dusk_proof! {
    /// Invalid inputs are rejected, never panicking.
    fn realized_interest_split_never_panics() {
        let repaid: u64 = kani::any();
        let total: u128 = kani::any();
        let principal: u128 = kani::any();
        let _ = realized_interest_split(repaid, total, principal);
    }
}
