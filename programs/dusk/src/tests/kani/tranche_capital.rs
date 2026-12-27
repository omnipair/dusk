// Kani proof harnesses for `transitions/tranches/tranche_capital.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

/// Any capital state `validate` accepts for `total` reserve shares.
fn any_capital(total: u64) -> TrancheCapital {
    let capital = TrancheCapital {
        junior_reserve_shares: kani::any(),
        junior_receipt_supply: kani::any(),
        permanent_receipts: kani::any(),
        queued_receipts: kani::any(),
        generation: kani::any(),
        overburned_loss_value: kani::any(),
        opening_receipt_padding: kani::any(),
        ..TrancheCapital::default()
    };
    kani::assume(value(capital.validate(total)).is_some());
    capital
}

dusk_proof! {
    /// A loss burns junior shares only: junior and total supply fall by the
    /// same amount, so senior holds the same number of shares. The state stays
    /// valid and nothing underflows. It fails only with no reserve shares at
    /// all, where the caller returns before it, or for an over-burn credit
    /// beyond u128. Any valid capital, funded value and loss up to that value.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn tranche_loss_burns_junior_shares_only() {
        let total: u64 = kani::any();
        let before = any_capital(total);
        let (funded, loss): (u128, u128) = (kani::any(), kani::any());
        kani::assume(loss <= funded);
        let (mut after, mut remaining) = (before, total);
        match value(after.absorb_loss(funded, loss, &mut remaining)) {
            None => assert!(total == 0 || before.overburned_loss_value > u128::MAX - funded),
            Some(receipt) => {
                assert!(total - remaining == receipt.reserve_shares_burned);
                assert!(before.junior_reserve_shares - after.junior_reserve_shares == receipt.reserve_shares_burned);
                ok(after.validate(remaining));
                assert!(ok(after.senior_reserve_shares(remaining)) == ok(before.senior_reserve_shares(total)));
                assert!(receipt.senior_loss_value <= loss);
                assert!(receipt.senior_loss_value == 0 || loss > receipt.junior_value_before);
                assert!(after.junior_receipt_supply == before.junior_receipt_supply);
                kani::cover!(receipt.reserve_shares_burned > 0 && !receipt.junior_wiped);
                kani::cover!(receipt.junior_wiped && receipt.senior_loss_value > 0);
            }
        }
    }
}

dusk_proof! {
    /// Converting a queued exit never panics, pays at most junior's backing,
    /// moves exactly the converted receipts and shares out, and keeps the state
    /// valid. Any valid capital and receipt count.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn tranche_exit_conversion_never_underflows() {
        let total: u64 = kani::any();
        let before = any_capital(total);
        let receipts: u64 = kani::any();
        let mut after = before;
        match value(after.convert_queued(receipts)) {
            None => assert!(receipts == 0 || before.junior_reserve_shares == 0 || receipts > before.queued_receipts),
            Some(shares) => {
                assert!(before.junior_reserve_shares - after.junior_reserve_shares == shares);
                assert!(before.junior_receipt_supply - after.junior_receipt_supply == receipts);
                assert!(before.queued_receipts - after.queued_receipts == receipts);
                assert!(after.permanent_receipts == before.permanent_receipts);
                assert!(after.junior_receipt_supply > 0 || after.junior_reserve_shares == 0);
                // The converted shares become senior, so the total stays.
                ok(after.validate(total));
                kani::cover!(shares > 0 && after.junior_receipt_supply > 0);
            }
        }
    }
}

dusk_proof! {
    /// An entry never panics, moves exactly the entering shares from senior to
    /// junior, gives the holder only nonpermanent receipts, and keeps the state
    /// valid. Any valid capital and entry size.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn tranche_entry_conserves_reserve_shares() {
        let (total, shares): (u64, u64) = (kani::any(), kani::any());
        let before = any_capital(total);
        let mut after = before;
        if let Some(minted) = value(after.enter(shares, total)) {
            assert!(after.junior_reserve_shares - before.junior_reserve_shares == shares);
            ok(after.validate(total));
            let permanent = after.permanent_receipts - before.permanent_receipts;
            assert!(minted > 0 && permanent <= JUNIOR_MIN_PERMANENT_RECEIPTS);
            assert!(after.junior_receipt_supply - before.junior_receipt_supply == minted + permanent);
            kani::cover!(permanent > 0);
            kani::cover!(before.junior_reserve_shares > 0);
        }
    }
}

dusk_proof! {
    /// Permanent capital never panics on entry, issues only permanent receipts,
    /// opens with at least the minimum supply, and keeps the state valid. Any
    /// valid capital and entry size.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn tranche_permanent_entry_conserves_reserve_shares() {
        let (total, shares): (u64, u64) = (kani::any(), kani::any());
        let before = any_capital(total);
        let mut after = before;
        if let Some(issued) = value(after.enter_permanent(shares, total)) {
            assert!(after.junior_reserve_shares - before.junior_reserve_shares == shares);
            ok(after.validate(total));
            assert!(after.permanent_receipts - before.permanent_receipts == issued);
            assert!(after.junior_receipt_supply - before.junior_receipt_supply == issued);
            assert!(before.junior_receipt_supply > 0 || issued >= JUNIOR_MIN_PERMANENT_RECEIPTS);
            let padding = u64::from(after.opening_receipt_padding);
            assert!(padding <= JUNIOR_MIN_PERMANENT_RECEIPTS || before.junior_receipt_supply > 0);
        }
    }
}

dusk_proof! {
    /// The creator's seed is positive, never more than the allocation, and
    /// opens a valid generation of permanent receipts. Any allocation within
    /// the reserve shares.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn tranche_creator_seed_never_fails() {
        let (allocation, total): (u64, u64) = (kani::any(), kani::any());
        kani::assume(allocation > 0 && allocation <= total);
        let mut capital = TrancheCapital::default();
        let seed = ok(capital.seed_from_creator(allocation, total));
        assert!(seed > 0 && seed <= allocation);
        assert!(capital.junior_reserve_shares == seed);
        ok(capital.validate(total));
        assert!(capital.permanent_receipts == capital.junior_receipt_supply);
    }
}

dusk_proof! {
    /// The archive test and the seed fee never panic, and neither fails for a
    /// valid state: the archive test always answers for a real opening, and a
    /// fee within the free receipts always moves. Any valid capital.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn tranche_archive_test_and_seed_fee_never_fail() {
        let total: u64 = kani::any();
        let mut capital = any_capital(total);
        kani::assume(u64::from(capital.opening_receipt_padding) <= JUNIOR_MIN_PERMANENT_RECEIPTS);
        let archivable = ok(capital.archivable(total));
        assert!(!archivable || capital.junior_receipt_supply > 0);
        // A wiped generation can always be archived.
        assert!(archivable || capital.junior_reserve_shares > 0 || capital.junior_receipt_supply == 0);
        let free = capital.junior_receipt_supply - capital.permanent_receipts - capital.queued_receipts;
        let fee: u64 = kani::any();
        assert!(value(capital.pay_seed_fee(fee)).is_some() == (fee <= free));
        ok(capital.validate(total));
    }
}
