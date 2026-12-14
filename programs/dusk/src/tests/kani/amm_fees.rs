// Kani proof harnesses for fee allocation in `transitions/amm/mod.rs`.
use super::*;

dusk_proof! {
    /// Compounding never creates or destroys fee atoms, and never compounds the
    /// protocol's share of the base fee into LP principal. Fees below 2^32, any
    /// bps.
    fn split_compounded_swap_fee_conserves_and_spares_protocol() {
        let base_fee: u64 = crate::kani_stubs::any_bounded();
        let surcharge: u64 = crate::kani_stubs::any_bounded();
        let protocol_fee_bps: u16 = kani::any();
        let compounding_fee_bps: u16 = kani::any();
        kani::assume(protocol_fee_bps <= BPS_DENOMINATOR && compounding_fee_bps <= BPS_DENOMINATOR);
        let a = split_compounded_swap_fee(base_fee, surcharge, protocol_fee_bps, compounding_fee_bps).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(a.claimable_base_fee as u128 + a.compounded_base_fee as u128 == base_fee as u128);
        assert!(a.claimable_dynamic_surcharge as u128 + a.compounded_dynamic_surcharge as u128 == surcharge as u128);
        let protocol_fee = fee_bps_floor(base_fee, protocol_fee_bps).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(a.claimable_base_fee >= protocol_fee);
    }
}
