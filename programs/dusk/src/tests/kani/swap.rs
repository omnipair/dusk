// Kani proof harnesses for `transitions/amm/swap.rs`.
use super::*;

dusk_proof! {
    /// A claimable fee credit splits into base and surcharge parts that sum to
    /// the credit, each within its own claimable source. Amounts below 2^32.
    fn split_claimable_fee_credit_conserves() {
        let claimable_base: u64 = crate::kani_stubs::any_bounded();
        let claimable_surcharge: u64 = crate::kani_stubs::any_bounded();
        let total_credit: u64 = kani::any();
        kani::assume(claimable_base.checked_add(claimable_surcharge).is_some());
        let claimable = claimable_base + claimable_surcharge;
        kani::assume(total_credit <= claimable);
        let fee = SwapFeeBreakdown {
            base_fee_debit: claimable_base,
            distributed_surcharge_debit: claimable_surcharge,
            claimable_fee_debit: claimable,
            ..SwapFeeBreakdown::default()
        };
        let (base, surcharge) = split_claimable_fee_credit(&fee, total_credit).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(base as u128 + surcharge as u128 == total_credit as u128);
        assert!(base <= claimable_base);
        assert!(surcharge <= claimable_surcharge);
    }
}
