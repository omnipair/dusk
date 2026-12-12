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
    // DUSK-001: refreshed every slot at the longest half-life, an EMA steps a
    // few thousand units of a 1e18 price, under 1e-14 of a price unit. It
    // still reaches an observation one nad away: to the nearest nad within
    // two half-lives, and exactly once its steps round to nothing.
    use crate::constants::{MAX_HALF_LIFE_MS, TARGET_MS_PER_SLOT};
    let alpha = ema_decay_nad(0, 1, MAX_HALF_LIFE_MS);
    let nad = u128::from(NAD);
    let half_life_slots = MAX_HALF_LIFE_MS / TARGET_MS_PER_SLOT;
    for (start, observed) in [(nad, 2 * nad), (u128::from(u64::MAX) * nad, u128::from(u64::MAX - 1) * nad)] {
        let mut price = start;
        for _ in 0..2 * half_life_slots {
            price = price_ema(price, observed, alpha);
        }
        assert_ne!(price, observed);
        assert_eq!((price + nad / 2) / nad, observed / nad);
        let mut slots = 2 * half_life_slots;
        while price != observed {
            let next = price_ema(price, observed, alpha);
            assert!(next.abs_diff(observed) < price.abs_diff(observed));
            price = next;
            slots += 1;
        }
        assert!(slots < 16 * half_life_slots);
        assert_eq!(price_ema(price, observed, NAD), price);
        assert_eq!(price_ema(start, observed, NAD), start);
        assert_eq!(price_ema(start, observed, 0), observed);
    }
    assert_eq!(price_ema(0, u128::MAX, NAD), u128::MAX);
    assert_eq!(price_ema(u128::MAX, 0, NAD / 2), 0);
    assert_eq!(price_ema(u128::MAX, 1, NAD / 2), 1_u128 << 127);
}

mod price_ema_reference {
    use uint::construct_uint;
    construct_uint! { pub struct U256(4); }
}

proptest::proptest! {
    // Each step moves by (1 - alpha) of the distance, rounded half away from
    // zero and at least one unit, and never past the observation.
    #[test]
    fn price_ema_steps_by_the_rounded_weighted_distance(
        previous in 1_u128..,
        observed in 1_u128..,
        alpha in 0_u64..NAD,
    ) {
        use price_ema_reference::U256;
        let next = price_ema(previous, observed, alpha);
        let distance = previous.abs_diff(observed);
        let weighted = U256::from(distance) * U256::from(NAD - alpha);
        let (whole, rest) = weighted.div_mod(U256::from(NAD));
        let half_up = U256::from(u8::from(rest >= U256::from(NAD / 2)));
        let step = (whole + half_up).as_u128().max(u128::from(distance > 0));
        let expected = if observed > previous { previous + step } else { previous - step };
        proptest::prop_assert_eq!(next, expected);
        proptest::prop_assert!(next.abs_diff(observed) <= distance);
    }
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
