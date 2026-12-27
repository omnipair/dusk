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

/// The EMA after `slots` per-slot steps toward `observed` from `start`, and
/// the exact EMA, `observed - (observed - start) * alpha^slots`, in f64.
fn per_slot_ema(start: u128, observed: u128, alpha: u64, slots: u64) -> ((u128, i32), f64) {
    let mut ema = (start, 0);
    for _ in 0..slots {
        ema = price_ema(ema, observed, alpha);
    }
    let retained = (alpha as f64 / NAD as f64).powf(slots as f64);
    (ema, observed as f64 - (observed as f64 - start as f64) * retained)
}

#[test]
fn price_ema_keeps_its_half_life_at_one_unit_per_step_and_below() {
    // Refreshed every slot at the longest half-life, a
    // 1e-12 price (1e6 units) held 2% away moves about 0.13 units a slot.
    // A forced one-unit step moved it 16 times faster than configured; the
    // remainder keeps it on the exact EMA, about 11.3 bps in an hour.
    use crate::constants::{MAX_HALF_LIFE_MS, TARGET_MS_PER_SLOT};
    let alpha = ema_decay_nad(0, 1, MAX_HALF_LIFE_MS);
    let hour = 3_600_000 / TARGET_MS_PER_SLOT;
    for (start, observed) in [(1_000_000_u128, 1_020_000), (1_020_000, 1_000_000), (1_000_000, 1_000_050)] {
        let ((value, remainder), exact) = per_slot_ema(start, observed, alpha, hour);
        let ema = value as f64 + f64::from(remainder) / NAD as f64;
        assert!((ema - exact).abs() < 1e-5, "{start} -> {observed}: {value} {remainder} vs {exact}");
    }
    let ((value, _), _) = per_slot_ema(1_000_000, 1_020_000, alpha, hour);
    let moved_bps = (value - 1_000_000) as f64 / 100.0;
    assert!((moved_bps - 11.2).abs() < 0.1, "moved {moved_bps} bps");
}

#[test]
fn price_ema_reaches_a_steady_observation() {
    // However small its steps, an EMA refreshed every slot reaches
    // an observation it starts a few units from, at either end of the u128
    // range, and then stays there; the value field is the nearest unit.
    use crate::constants::{MAX_HALF_LIFE_MS, TARGET_MS_PER_SLOT};
    let alpha = ema_decay_nad(0, 1, MAX_HALF_LIFE_MS);
    let half_life_slots = MAX_HALF_LIFE_MS / TARGET_MS_PER_SLOT;
    for (start, observed) in [(1_u128, 4), (4, 1), (u128::MAX - 3, u128::MAX), (u128::MAX, u128::MAX - 3)] {
        let mut ema = (start, 0);
        let mut slots = 0;
        while ema.0 != observed {
            let next = price_ema(ema, observed, alpha);
            assert!(next.0.abs_diff(observed) <= ema.0.abs_diff(observed));
            assert!((-(NAD as i64) / 2..NAD as i64 / 2).contains(&i64::from(next.1)));
            ema = next;
            slots += 1;
            assert!(slots < 4 * half_life_slots, "{start} -> {observed} stalled at {ema:?}");
        }
        // Three units from the observation, it is the nearest unit once the
        // distance halves about 2.6 times.
        assert!(slots > 2 * half_life_slots);
        for _ in 0..1_000 {
            ema = price_ema(ema, observed, alpha);
            assert_eq!(ema.0, observed);
        }
    }
}

#[test]
fn price_ema_edges() {
    let start = (1_000_000_u128, 123_456_789);
    // No time passed: the EMA, remainder included, is unchanged.
    assert_eq!(price_ema(start, 2_000_000, NAD), start);
    // A full weight lands on the observation exactly.
    assert_eq!(price_ema(start, 2_000_000, 0), (2_000_000, 0));
    // Zero is the uninitialised sentinel on either side.
    assert_eq!(price_ema((0, 0), u128::MAX, NAD), (u128::MAX, 0));
    assert_eq!(price_ema((u128::MAX, 0), 0, NAD / 2), (0, 0));
    // Half of the whole u128 range, exactly.
    assert_eq!(price_ema((u128::MAX, 0), 1, NAD / 2), (1_u128 << 127, 0));
    // An EMA at the observation with no remainder stays put.
    assert_eq!(price_ema((7, 0), 7, NAD / 3), (7, 0));
    // A remainder at the observation decays by alpha, rounded half away.
    assert_eq!(price_ema((7, -400), 7, NAD / 2), (7, -200));
    assert_eq!(price_ema((7, 401), 7, NAD / 2), (7, 201));
}

mod price_ema_reference {
    use uint::construct_uint;
    construct_uint! { pub struct U256(4); }
}

proptest::proptest! {
    // Each step lands within half a billionth of a unit of the exact EMA,
    // `E + (observed - E) (1 - alpha)` with `E = value + remainder / NAD`,
    // keeps the remainder in [-NAD/2, NAD/2) and never passes the observation.
    #[test]
    fn price_ema_steps_to_the_exact_ema_within_half_a_billionth(
        previous in 1_u128..,
        remainder in -(NAD as i32 / 2)..(NAD as i32 / 2),
        observed in 1_u128..,
        alpha in 0_u64..NAD,
    ) {
        use price_ema_reference::U256;
        let (value, next_remainder) = price_ema((previous, remainder), observed, alpha);
        let nad = U256::from(NAD);
        // Both sides in units of 1 / NAD² of a price unit, with every
        // negative term moved across so each side is a plain sum.
        let next = (U256::from(value) * nad + U256::from(next_remainder.unsigned_abs())) * nad;
        let next = if next_remainder < 0 {
            next - U256::from(2 * u64::from(next_remainder.unsigned_abs())) * nad
        } else {
            next
        };
        let weight = U256::from(NAD - alpha);
        let start = U256::from(previous) * nad * nad;
        let toward = U256::from(observed.abs_diff(previous)) * weight * nad;
        let kept = U256::from(remainder.unsigned_abs()) * U256::from(alpha);
        let exact_plus_negatives = start
            + if observed > previous { toward } else { U256::zero() }
            + if remainder > 0 { kept } else { U256::zero() };
        let negatives = if observed < previous { toward } else { U256::zero() }
            + if remainder < 0 { kept } else { U256::zero() };
        let exact = exact_plus_negatives - negatives;
        let error = if next > exact { next - exact } else { exact - next };
        proptest::prop_assert!(error <= nad / 2, "error {error} of NAD² units");
        proptest::prop_assert!((-(NAD as i32) / 2..NAD as i32 / 2).contains(&next_remainder));
        let low = previous.min(observed);
        let high = previous.max(observed);
        proptest::prop_assert!(value >= low && value <= high);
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

mod formal {
    include!("../formal/risk.rs");
}
