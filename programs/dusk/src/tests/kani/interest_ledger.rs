// Kani proof harnesses for `transitions/interest_ledger.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

fn ledger(public_recognized: u128, funding_recognized: u128, protocol_unpaid: u128) -> InterestLedger {
    InterestLedger {
        public_recognized,
        funding_recognized,
        protocol_unpaid,
        ..InterestLedger::default()
    }
}

fn source(public: bool) -> InterestSource {
    if public {
        InterestSource::Public
    } else {
        InterestSource::Funding
    }
}

fn recognized(ledger: &InterestLedger, public: bool) -> u128 {
    if public {
        ledger.public_recognized
    } else {
        ledger.funding_recognized
    }
}

dusk_proof! {
    /// Removing any part of a source's recognized interest, paid in any
    /// proportion, always succeeds: `protocol_unpaid` never underflows, it
    /// falls by exactly the two returned shares, only the named source is
    /// reduced, and the bucket drains when the last interest leaves. Any
    /// u128 ledger whose total interest fits u128.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn interest_settlement_never_underflows() {
        let before = ledger(kani::any(), kani::any(), kani::any());
        let interest = before.public_recognized.checked_add(before.funding_recognized);
        kani::assume(interest.is_some());
        let interest = interest.unwrap_or_default();
        let (public, removed, paid): (bool, u128, u64) = (kani::any(), kani::any(), kani::any());
        kani::assume(removed <= recognized(&before, public) && u128::from(paid) <= removed);

        let mut after = before;
        let (share_paid, share_written_off) = ok(after.settle(source(public), removed, paid));

        assert!(before.protocol_unpaid - after.protocol_unpaid == share_paid + share_written_off);
        assert!(recognized(&before, public) - recognized(&after, public) == removed);
        assert!(recognized(&before, !public) == recognized(&after, !public));
        if removed == interest && interest > 0 {
            assert!(after.protocol_unpaid == 0);
        }
        // The protocol's share of the interest is at most all of it.
        if before.protocol_unpaid <= interest {
            assert!(share_paid <= u128::from(paid));
            assert!(share_written_off <= removed - u128::from(paid));
        }
        kani::cover!(share_paid > 0 && share_written_off > 0 && after.protocol_unpaid > 0);
        kani::cover!(removed == interest && share_paid > 0);
    }
}

dusk_proof! {
    /// A settlement keeps the protocol's unpaid share within the interest still
    /// outstanding, so later settlements start from a valid ledger. Interest
    /// per source below 2^4.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_exact)]
    fn interest_settlement_keeps_the_share_within_interest() {
        let (public_part, funding_part, unpaid): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(public_part < 1 << 4 && funding_part < 1 << 4 && unpaid <= public_part + funding_part);
        let mut state = ledger(public_part.into(), funding_part.into(), unpaid.into());
        let (public, removed, paid): (bool, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(u128::from(removed) <= recognized(&state, public) && paid <= removed);
        ok(state.settle(source(public), removed.into(), paid.into()));
        assert!(state.protocol_unpaid <= state.public_recognized + state.funding_recognized);
        kani::cover!(state.protocol_unpaid > 0 && paid > 0 && removed > paid);
    }
}

dusk_proof! {
    /// The cash bound quoted before a settlement covers the share it takes and
    /// exceeds it by at most one atom. Interest below 2^6.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_exact)]
    fn protocol_share_bound_covers_the_share() {
        let (interest, unpaid, paid): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(interest < 1 << 6 && unpaid <= interest && paid <= interest);
        let state = ledger(interest.into(), 0, unpaid.into());
        let (share, bound) = (ok(state.protocol_share(paid.into())), ok(state.protocol_share_bound(paid.into())));
        assert!(share <= bound && bound - share <= 1);
        kani::cover!(share < bound);
    }
}

dusk_proof! {
    /// The bound itself never panics, never exceeds the unpaid share and
    /// rejects only results beyond u64. Any ledger, any payment.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn protocol_share_bound_never_exceeds_the_unpaid_share() {
        let state = ledger(kani::any(), kani::any(), kani::any());
        let paid: u64 = kani::any();
        let interest = state.public_recognized.checked_add(state.funding_recognized);
        match value(state.protocol_share_bound(paid)) {
            Some(bound) => assert!(u128::from(bound) <= state.protocol_unpaid),
            None => assert!(
                interest.is_none_or(|interest| u128::from(paid) > interest)
                    || state.protocol_unpaid > u128::from(u64::MAX)
            ),
        }
    }
}

dusk_proof! {
    /// A fraction-carrying split at a basis-point rate never fails, for any
    /// amount, rate and carried fraction.
    fn split_with_fraction_never_fails_at_bps_rates() {
        let (amount, numerator): (u64, u64) = (kani::any(), kani::any());
        let mut fraction: u64 = kani::any();
        kani::assume(numerator <= u64::from(BPS_DENOMINATOR));
        ok(split_with_fraction(amount, numerator, BPS_DENOMINATOR.into(), &mut fraction));
    }
}

dusk_proof! {
    /// A fraction-carrying split never hands out more than the amount.
    /// Amounts and denominators below 2^8, any carried fraction.
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn split_with_fraction_never_exceeds_the_amount() {
        let (amount, numerator, denominator): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        let mut fraction: u64 = kani::any();
        kani::assume(denominator > 0 && numerator <= denominator);
        let part = ok(split_with_fraction(amount.into(), numerator.into(), denominator.into(), &mut fraction));
        assert!(part <= amount.into());
        kani::cover!(part > 0 && part < amount.into());
    }
}
