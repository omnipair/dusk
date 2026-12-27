// Kani proof harnesses for `state/borrow_position.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

fn any_health(collateral_value: u64, debt: u64) -> LiquidationHealth {
    LiquidationHealth {
        collateral_value,
        debt,
        maintenance_bps: kani::any(),
    }
}

fn any_contribution(collateral: u64, value_nad: u128) -> HealthContribution {
    HealthContribution { collateral, value_nad }
}

/// Any value `distress_progress_bps` can return. The Lean theorem `progress_le`
/// proves the range for every position, and
/// `liquidation_progress_is_at_most_the_whole` checks the code at bounded widths.
fn any_progress(_: &LiquidationHealth) -> Result<u16> {
    let progress: u16 = kani::any();
    kani::assume(progress <= BPS_DENOMINATOR);
    Ok(progress)
}

dusk_proof! {
    /// A partial liquidation never takes all of a nonzero amount, and the split
    /// product never overflows, for any u128 amount.
    fn liquidation_close_factor_cap_always_leaves_something() {
        let amount: u128 = kani::any();
        let cap = liquidation_close_factor_cap(amount);
        assert!(if amount == 0 { cap == 0 } else { cap < amount });
        kani::cover!(cap > u128::from(u64::MAX));
    }
}

dusk_proof! {
    /// The cap is exactly half, rounded down. Amounts below 2^20.
    fn liquidation_close_factor_cap_is_half() {
        let amount: u32 = kani::any();
        kani::assume(amount < 1 << 20);
        assert!(liquidation_close_factor_cap(amount.into()) == u128::from(amount / 2));
    }
}

dusk_proof! {
    /// Eligibility never panics for any value, debt and rate. It fails only
    /// for a rate outside (0, 100%), is false without debt and true once the
    /// debt reaches the collateral value.
    fn liquidation_eligibility_never_panics() {
        let health = any_health(kani::any(), kani::any());
        let valid = health.maintenance_bps > 0 && health.maintenance_bps < BPS_DENOMINATOR;
        match value(health.eligible()) {
            None => assert!(!valid),
            Some(eligible) => {
                assert!(valid);
                assert!(!eligible || health.debt > 0);
                assert!(eligible || health.debt == 0 || health.debt < health.collateral_value);
                kani::cover!(eligible && health.debt < health.collateral_value);
                kani::cover!(!eligible && health.debt > 0);
            }
        }
    }
}

dusk_proof! {
    /// Comparing two positions never panics, for any values, debts and valid
    /// rates. Of two indebted positions with values and debts below 2^12, at
    /// most one improves on the other, so no accepted partial can be undone by
    /// the next one.
    fn liquidation_improvement_is_antisymmetric() {
        let a = any_health(kani::any(), kani::any());
        let b = any_health(kani::any(), kani::any());
        kani::assume(value(a.validate()).is_some() && value(b.validate()).is_some());
        let (forward, backward) = (ok(a.improves(b)), ok(b.improves(a)));
        let amounts = [a.collateral_value, a.debt, b.collateral_value, b.debt];
        let small = amounts.iter().all(|amount| *amount < 1 << 12);
        assert!(!small || !(forward && backward) || a.debt == 0 || b.debt == 0);
        kani::cover!(small && forward && a.debt > 0 && b.debt > 0);
    }
}

dusk_proof! {
    /// Distress progress never panics for any value, debt and valid rate, and
    /// saturates once equity is gone.
    fn liquidation_progress_never_panics() {
        let health = any_health(kani::any(), kani::any());
        kani::assume(value(health.validate()).is_some());
        let progress = ok(health.distress_progress_bps());
        if health.debt == 0 {
            assert!(progress == 0);
        } else if health.debt >= health.collateral_value {
            assert!(progress == BPS_DENOMINATOR);
        }
    }
}

dusk_proof! {
    /// Progress is at most 10,000, so its cast to u16 drops nothing.
    /// Collateral values and debts below 2^12, any valid rate.
    fn liquidation_progress_is_at_most_the_whole() {
        let (collateral_value, debt): (u16, u16) = (kani::any(), kani::any());
        kani::assume(collateral_value < 1 << 12 && debt < 1 << 12);
        let health = any_health(collateral_value.into(), debt.into());
        kani::assume(value(health.validate()).is_some());
        let progress = ok(health.distress_progress_bps());
        assert!(progress <= BPS_DENOMINATOR);
        kani::cover!(progress > 0 && progress < BPS_DENOMINATOR);
    }
}

dusk_proof! {
    /// The buyer discount stays within 0.5% to 5% and the emergency reward
    /// within 1%, and only an indebted position gets rates. Any value, debt and
    /// maintenance rate; progress is any value up to 10,000.
    #[kani::stub(LiquidationHealth::distress_progress_bps, any_progress)]
    fn liquidation_rates_stay_within_their_bands() {
        let health = any_health(kani::any(), kani::any());
        if let Some(rates) = value(health.rates()) {
            assert!(health.debt > 0);
            assert!((LIQUIDATION_MINIMUM_DISCOUNT_BPS..=500).contains(&rates.buyer_discount_bps));
            assert!(rates.emergency_reward_bps <= 100);
            kani::cover!(rates.buyer_discount_bps == 500 && rates.emergency_reward_bps == 100);
        }
    }
}

dusk_proof! {
    /// The liquidation fee never exceeds the repayment or the surplus it is
    /// taken from, and a nonzero repayment with surplus always pays. Any u64.
    fn liquidation_fee_is_capped_and_never_free() {
        let (net, cap): (u64, u64) = (kani::any(), kani::any());
        let fee = liquidation_fee(net, cap);
        assert!(fee <= cap && fee <= net);
        assert!(fee > 0 || net == 0 || cap == 0);
    }
}

dusk_proof! {
    /// Splitting one repayment in two never lowers the fee. Repayments below
    /// 2^10 each, no surplus cap.
    fn liquidation_fee_cannot_be_split_away() {
        let (first, second): (u16, u16) = (kani::any(), kani::any());
        kani::assume(first < 1 << 10 && second < 1 << 10);
        let (first, second) = (u64::from(first), u64::from(second));
        let split = liquidation_fee(first, u64::MAX) + liquidation_fee(second, u64::MAX);
        assert!(split >= liquidation_fee(first + second, u64::MAX));
    }
}

dusk_proof! {
    /// Recovery, principal and interest are each split with nothing created or
    /// lost, principal is repaid before interest, and only debt below principal
    /// is rejected. Any u64.
    fn liquidation_loss_allocation_accounts_for_every_atom() {
        let principal: u64 = kani::any();
        let debt: u64 = kani::any();
        let sale_recovery: u64 = kani::any();
        match value(LiquidationLossAllocation::quote(principal, debt, sale_recovery)) {
            None => assert!(debt < principal),
            Some(a) => {
                assert!(debt >= principal);
                assert!(a.principal_repaid as u128 + a.principal_written_off as u128 == principal as u128);
                assert!(a.interest_paid as u128 + a.interest_canceled as u128 == (debt - principal) as u128);
                assert!(
                    a.principal_repaid as u128 + a.interest_paid as u128 + a.surplus as u128 == sale_recovery as u128
                );
                assert!(a.interest_paid == 0 || a.principal_written_off == 0);
                assert!(a.surplus == 0 || (a.principal_written_off == 0 && a.interest_canceled == 0));
            }
        }
    }
}

dusk_proof! {
    /// Replacing one position's contribution to global health changes the
    /// aggregate by exactly the difference, and fails only when the position
    /// is not in the aggregate or the new total overflows. Any values.
    fn health_contribution_replacement_is_exact() {
        let total = any_contribution(kani::any(), kani::any());
        let current = any_contribution(kani::any(), kani::any());
        let target = any_contribution(kani::any(), kani::any());
        let held = current.collateral <= total.collateral && current.value_nad <= total.value_nad;
        match value(total.replacing(current, target)) {
            None => assert!(
                !held
                    || (total.collateral - current.collateral).checked_add(target.collateral).is_none()
                    || (total.value_nad - current.value_nad).checked_add(target.value_nad).is_none()
            ),
            Some(next) => {
                assert!(held);
                assert!(next.collateral - target.collateral == total.collateral - current.collateral);
                assert!(next.value_nad - target.value_nad == total.value_nad - current.value_nad);
            }
        }
    }
}
