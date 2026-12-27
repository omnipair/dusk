// Kani proof harnesses for `transitions/amm/swap.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

fn claimable(base: u64, surcharge: u64) -> SwapFeeBreakdown {
    SwapFeeBreakdown {
        base_fee_debit: base,
        distributed_surcharge_debit: surcharge,
        claimable_fee_debit: base.saturating_add(surcharge),
        ..SwapFeeBreakdown::default()
    }
}

dusk_proof! {
    /// A claimable credit splits into base and surcharge parts that sum to it,
    /// and an inconsistent breakdown is rejected without panicking. Any u64
    /// amounts.
    fn claimable_fee_credit_split_conserves_every_atom() {
        let fee = SwapFeeBreakdown {
            claimable_fee_debit: kani::any(),
            ..claimable(kani::any(), kani::any())
        };
        let credit: u64 = kani::any();
        if let Some((base, surcharge)) = value(split_claimable_fee_credit(&fee, credit)) {
            assert!(credit <= fee.claimable_fee_debit);
            assert!(u128::from(base) + u128::from(surcharge) == credit.into());
        }
    }
}

dusk_proof! {
    /// The split never fails for a consistent breakdown, and neither part
    /// exceeds what its source can pay. Fees below 2^7.
    fn claimable_fee_credit_split_stays_within_each_source() {
        let (base, surcharge, credit): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(base < 1 << 7 && surcharge < 1 << 7 && credit <= base + surcharge);
        let (base_credit, surcharge_credit) =
            ok(split_claimable_fee_credit(&claimable(base.into(), surcharge.into()), credit.into()));
        assert!(base_credit <= base.into() && surcharge_credit <= surcharge.into());
        kani::cover!(base_credit > 0 && surcharge_credit > 0);
    }
}
