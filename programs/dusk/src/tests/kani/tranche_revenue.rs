// Kani proof harnesses for `transitions/tranches/tranche_revenue.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok};

fn any_source() -> TrancheRevenueSource {
    if kani::any() {
        TrancheRevenueSource::SwapFee
    } else {
        TrancheRevenueSource::BorrowInterest
    }
}

dusk_proof! {
    /// Every atom of an LP credit goes to senior, junior or the seed, and the
    /// split never underflows: the carried fraction never pushes junior's part
    /// above the credit. Credits below 2^16, any admitted share and carry.
    fn tranche_revenue_split_conserves_every_atom() {
        let credit: u16 = kani::any();
        let share: u16 = kani::any();
        let mut carry = TrancheRevenueCarry {
            interest_remainder_bps: kani::any(),
            swap_remainder_bps: kani::any(),
        };
        kani::assume(share <= 10_000 && carry.interest_remainder_bps < 10_000 && carry.swap_remainder_bps < 10_000);
        let backed: bool = kani::any();
        let capital = TrancheCapital {
            junior_reserve_shares: u64::from(backed),
            junior_receipt_supply: 1,
            ..TrancheCapital::default()
        };
        let split = ok(carry.allocate(credit.into(), any_source(), &capital, share));
        assert!(split.senior + split.junior + split.rebuild_seed == u64::from(credit));
        assert!(if backed { split.rebuild_seed == 0 } else { split.junior == 0 });
        assert!(carry.interest_remainder_bps < 10_000 && carry.swap_remainder_bps < 10_000);
        kani::cover!(split.junior > 0 && split.senior > 0);
    }
}
