// Kani proof harnesses for `math/risk.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

dusk_proof! {
    /// An integer EMA always lands between its previous value and the input,
    /// for any u128 values, clock and half-life.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    #[kani::stub(crate::math::arithmetic::taylor_exp, crate::kani_stubs::taylor_exp_contract)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn ema_stays_between_its_value_and_the_input() {
        let (last, input): (u128, u128) = (kani::any(), kani::any());
        let next = ema_u128(last, input, kani::any(), kani::any(), kani::any());
        assert!(next >= last.min(input) && next <= last.max(input));
        kani::cover!(next > last && next < input);
        kani::cover!(next < last && next > input);
    }
}

dusk_proof! {
    /// Health never panics and never fails, for any collateral value and debt.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn health_never_fails() {
        let (collateral, debt): (u128, u128) = (kani::any(), kani::any());
        let health = ok(health_bps(collateral, debt));
        assert!(debt != 0 || health == u64::MAX);
    }
}

dusk_proof! {
    /// Utilization never panics, never exceeds 100%, and fails only when the
    /// supply or the scaled debt overflows u128. Any u128 amounts.
    fn utilization_is_at_most_the_whole() {
        let (borrowed, idle): (u128, u128) = (kani::any(), kani::any());
        match value(utilization_bps(borrowed, idle)) {
            Some(bps) => {
                assert!(bps <= u64::from(BPS_DENOMINATOR));
                assert!(borrowed != 0 || bps == 0);
                kani::cover!(bps > 0 && bps < u64::from(BPS_DENOMINATOR));
            }
            None => assert!(
                borrowed.checked_add(idle).is_none() || borrowed.checked_mul(u128::from(BPS_DENOMINATOR)).is_none()
            ),
        }
    }
}

dusk_proof! {
    /// A repayment split never panics, and whatever it returns sums to the
    /// repayment. Any inputs, including inconsistent ones.
    fn realized_interest_split_never_panics() {
        let repaid: u64 = kani::any();
        if let Some((principal, interest)) = value(realized_interest_split(repaid, kani::any(), kani::any())) {
            assert!(u128::from(principal) + u128::from(interest) == repaid.into());
        }
    }
}

dusk_proof! {
    /// A valid repayment always splits, principal and interest never exceed
    /// what is owed of each, and repaying everything returns exactly the
    /// principal. Debts below 2^7.
    fn realized_interest_split_stays_within_each_part() {
        let (repaid, total, principal): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(total < 1 << 7 && principal <= total && repaid <= total);
        let (paid, interest) = ok(realized_interest_split(repaid.into(), total.into(), principal.into()));
        assert!(paid <= principal.into() && interest <= u64::from(total - principal));
        assert!(repaid != total || paid == u64::from(principal));
        kani::cover!(paid > 0 && interest > 0 && repaid < total);
    }
}
