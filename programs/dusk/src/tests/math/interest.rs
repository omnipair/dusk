use super::*;

#[test]
fn utilization_is_ratio_of_borrowed_to_supplied() {
    assert_eq!(utilization_bps(600, 400).unwrap(), 6_000);
    assert_eq!(utilization_bps(1_000, 0).unwrap(), 10_000);
    assert_eq!(utilization_bps(0, 0).unwrap(), 0);
}

#[test]
fn full_repay_splits_exactly_principal_and_interest() {
    assert_eq!(realized_interest_split(110, 110, 100).unwrap(), (100, 10));
}

#[test]
fn partial_repay_splits_proportionally() {
    assert_eq!(realized_interest_split(55, 110, 100).unwrap(), (50, 5));
}

#[test]
fn no_accrued_interest_routes_nothing() {
    assert_eq!(realized_interest_split(100, 100, 100).unwrap(), (100, 0));
    assert_eq!(realized_interest_split(40, 100, 100).unwrap(), (40, 0));
}

#[test]
fn repay_above_debt_is_rejected() {
    assert_eq!(
        realized_interest_split(120, 110, 100).unwrap_err(),
        error!(ErrorCode::InsufficientDebt)
    );
}

#[test]
fn principal_rounds_down_so_interest_is_never_underfunded() {
    assert_eq!(realized_interest_split(1, 3, 2).unwrap(), (0, 1));
}

#[test]
fn price_ema_reaches_one_nad_observation_at_longest_half_life() {
    use crate::constants::{MAX_HALF_LIFE_MS, TARGET_MS_PER_SLOT};
    let alpha = ema_decay_nad(0, 1, MAX_HALF_LIFE_MS);
    for start in [1, u128::from(u64::MAX)] {
        let observed = if start == 1 { 2 } else { u128::from(u64::MAX) - 1 };
        let mut price = (start, 0);
        for _ in 0..2 * MAX_HALF_LIFE_MS / TARGET_MS_PER_SLOT {
            price = price_ema(price, u128::from(observed), alpha);
        }
        assert_eq!(price.0, observed);
        assert_ne!(price.1, 0);
        assert_eq!(price_ema(price, u128::from(observed), NAD), price);
        assert_eq!(price_ema(price, u128::from(observed), 0), (observed, 0));
    }
    assert_eq!(price_ema((0, 0), u128::from(u64::MAX), NAD), (u128::from(u64::MAX), 0));
    assert_eq!(price_ema((u128::from(u64::MAX), 0), 1, NAD / 2), (1_u128 << 63, 0));
}

#[test]
fn health_saturates_for_overcollateralized_positions() {
    assert_eq!(health_bps(15_000, 10_000).unwrap(), 15_000);
    // The ratio no longer fits u64: saturate like zero debt.
    assert_eq!(health_bps(u128::from(u64::MAX), 1).unwrap(), u64::MAX);
    // The scaled product no longer fits u128.
    assert_eq!(health_bps(u128::MAX, 7).unwrap(), u64::MAX);
    assert_eq!(health_bps(1, 0).unwrap(), u64::MAX);
}

#[test]
fn large_balanced_health_keeps_fractional_ratio() {
    let unit = u128::MAX / 4;
    assert_eq!(crate::math::health_bps(3 * unit, 2 * unit).unwrap(), 15_000);
}
