// Kani proof harnesses for `transitions/interest_ledger.rs`.
use super::*;

dusk_proof! {
    /// Fraction-carrying splits never pay out more than the amount being split,
    /// and a full share (numerator == denominator) passes the amount through.
    /// Amount and ratio below 2^32; any carried fraction.
    fn split_with_fraction_never_exceeds_amount() {
        let amount: u64 = crate::kani_stubs::any_bounded();
        let numerator: u64 = crate::kani_stubs::any_bounded();
        let denominator: u64 = crate::kani_stubs::any_bounded();
        let mut fraction: u64 = kani::any();
        kani::assume(denominator > 0 && numerator <= denominator);
        let before = fraction;
        let out = split_with_fraction(amount, numerator, denominator, &mut fraction).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(out <= amount);
        if numerator == denominator {
            assert!(out == amount && fraction == before);
        }
    }
}
