// Differential property tests: each helper against a 256-bit reference over
// operands drawn from every magnitude. Complements the Kani harnesses in
// src/kani/arithmetic.rs, which prove the same properties exhaustively on
// u64-sized operands; these sample the full u128 domain.

use super::*;
use proptest::prelude::*;

mod reference {
    use uint::construct_uint;
    construct_uint! { pub struct U256(4); }
}
use reference::U256;

fn wide() -> impl Strategy<Value = u128> {
    (0_u32..=127, any::<u128>()).prop_map(|(bits, raw)| raw >> bits)
}

fn wide_u64() -> impl Strategy<Value = u64> {
    (0_u32..=63, any::<u64>()).prop_map(|(bits, raw)| raw >> bits)
}

const EDGES: [u128; 10] = [
    0,
    1,
    2,
    3,
    NAD as u128,
    u64::MAX as u128,
    1_u128 << 64,
    (1_u128 << 64) + 1,
    u128::MAX - 1,
    u128::MAX,
];

fn assert_isqrt(n: u128) {
    let r = isqrt(n);
    let r2 = U256::from(r) * U256::from(r);
    let next = U256::from(r + 1) * U256::from(r + 1);
    assert!(r2 <= U256::from(n) && U256::from(n) < next, "isqrt({n}) = {r}");
}

fn reference_ceil_div(a: u128, b: u128) -> u128 {
    let (q, r) = (a / b, a % b);
    q + u128::from(r != 0)
}

fn reference_rescale(amount: u128, from: u8, to: u8, round_up: bool) -> Option<u128> {
    if to >= from {
        let k = u32::from(to - from);
        if k > 38 {
            return (amount == 0).then_some(0);
        }
        amount.checked_mul(10_u128.pow(k))
    } else {
        let k = u32::from(from - to);
        let scale = if k > 76 {
            None
        } else {
            Some(U256::from(10).pow(U256::from(k)))
        };
        let Some(scale) = scale else {
            return Some(u128::from(round_up && amount != 0));
        };
        let a = U256::from(amount);
        let q = a / scale;
        let r = a % scale;
        Some((q + U256::from(u8::from(round_up && !r.is_zero()))).as_u128())
    }
}

#[test]
fn isqrt_is_the_floor_root_at_the_edges() {
    for n in EDGES {
        assert_isqrt(n);
    }
    for r in [1_u128, 2, 3, u64::MAX as u128 - 1, u64::MAX as u128] {
        let sq = r * r;
        assert_isqrt(sq - 1);
        assert_isqrt(sq);
        assert_isqrt(sq + 1);
    }
}

#[test]
fn ceil_div_reports_overflow_near_u128_max_even_when_the_quotient_fits() {
    // Characterizes current behavior: `a + b - 1` overflows before the
    // division, so ceil(u128::MAX / 2) = 2^127 is reported as None. Callers
    // treat None as overflow, so this can only turn a valid input into a
    // rejection, never into a wrong result.
    assert_eq!(ceil_div(u128::MAX, 2), None);
    assert_eq!(reference_ceil_div(u128::MAX, 2), 1_u128 << 127);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4_096, ..ProptestConfig::default() })]

    #[test]
    fn isqrt_is_the_floor_root(n in wide()) {
        assert_isqrt(n);
    }

    #[test]
    fn div_rem_native_matches_the_native_operators(n in wide(), d in wide().prop_map(|d| d.max(1))) {
        prop_assert_eq!(div_rem_native(n, d), (n / d, n % d));
    }

    #[test]
    fn ceil_div_matches_reference_when_it_answers(a in wide(), b in wide()) {
        match ceil_div(a, b) {
            Some(q) => prop_assert_eq!(q, reference_ceil_div(a, b)),
            // None only for a zero divisor or when a + b - 1 overflows.
            None => prop_assert!(b == 0 || a.checked_add(b - 1).is_none()),
        }
    }

    #[test]
    fn rescale_amount_matches_reference(amount in wide(), from in 0_u8..=40, to in 0_u8..=40, round_up in any::<bool>()) {
        prop_assert_eq!(rescale_amount(amount, from, to, round_up).ok(), reference_rescale(amount, from, to, round_up));
    }

    /// `amount * 2^64 + prior = delta * supply + remainder`, remainder < supply.
    #[test]
    fn distribute_growth_q64_is_an_exact_division(amount in wide_u64(), supply in wide_u64().prop_map(|s| s.max(1)), prior in wide_u64()) {
        let (delta, remainder) = distribute_growth_q64(amount, supply, prior).unwrap();
        prop_assert!(remainder < supply);
        let lhs = (U256::from(amount) << 64) + U256::from(prior);
        prop_assert_eq!(lhs, U256::from(delta) * U256::from(supply) + U256::from(remainder));
    }

    /// Accruing in two steps (carrying the remainder) equals one step, and
    /// both equal floor((shares * delta + prior) / 2^64).
    #[test]
    fn fee_accrual_is_path_independent(
        shares in wide_u64(),
        start in wide(),
        d1 in wide().prop_map(|d| d >> 40),
        d2 in wide().prop_map(|d| d >> 40),
        prior in wide_u64(),
    ) {
        let mid = start.saturating_add(d1);
        let end = mid.saturating_add(d2);
        let one = accrue_fee_liability_with_remainder(shares, end, start, prior);
        let first = accrue_fee_liability_with_remainder(shares, mid, start, prior);
        let exact = U256::from(shares) * U256::from(end - start) + U256::from(prior);
        let expected = ((exact >> 64) <= U256::from(u64::MAX)).then(|| ((exact >> 64).as_u64(), exact.low_u64()));
        prop_assert_eq!(one.as_ref().ok().copied(), expected);
        if let (Ok((a1, r1)), Ok((total, rem))) = (first, one) {
            let (a2, r2) = accrue_fee_liability_with_remainder(shares, end, mid, r1).unwrap();
            prop_assert_eq!((a1 + a2, r2), (total, rem));
        }
    }

    /// Splitting a stream of amounts with a carried Q64 fraction never pays
    /// more than the exact pro-rata total, and loses less than one atom.
    #[test]
    fn split_with_fraction_tracks_the_exact_pro_rata_total(
        amounts in prop::collection::vec(wide_u64().prop_map(|a| a >> 8), 1..64),
        denominator in wide_u64().prop_map(|d| d.max(1)),
        numerator_permille in 0_u64..=1000,
    ) {
        let numerator = (u128::from(denominator) * u128::from(numerator_permille) / 1000) as u64;
        let mut fraction = 0_u64;
        let mut paid = 0_u128;
        let mut owed = U256::zero();
        for amount in amounts {
            let whole = crate::transitions::interest_ledger::split_with_fraction(amount, numerator, denominator, &mut fraction).unwrap();
            prop_assert!(whole <= amount);
            paid += u128::from(whole);
            owed += U256::from(amount) * U256::from(numerator);
        }
        let exact_floor = (owed / U256::from(denominator)).as_u128();
        prop_assert!(paid <= exact_floor, "paid {} > exact {}", paid, exact_floor);
        prop_assert!(paid + 1 >= exact_floor, "paid {} < exact {} - 1", paid, exact_floor);
    }
}
