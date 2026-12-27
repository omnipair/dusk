// Kani proof harnesses for `math/arithmetic.rs`.
use super::*;
use crate::{
    constants::TAYLOR_TERMS,
    kani_stubs::{dusk_proof, mul_div_facts, ok, value},
};

dusk_proof! {
    /// The four partial products of a full 64-bit multiply never overflow, for
    /// every pair of u64 factors.
    fn widening_mul_u64_never_overflows() {
        widening_mul_u64(kani::any(), kani::any());
    }
}

dusk_proof! {
    /// The four-limb product equals the native u128 product. Factors whose two
    /// 32-bit halves are each below 2^6.
    fn widening_mul_u64_is_the_exact_product() {
        let halves: [u8; 4] = kani::any();
        kani::assume(halves.iter().all(|half| *half < 1 << 6));
        let factor = |high: u8, low: u8| (u64::from(high) << 32) | u64::from(low);
        let (lhs, rhs) = (factor(halves[0], halves[1]), factor(halves[2], halves[3]));
        assert!(widening_mul_u64(lhs, rhs) == u128::from(lhs) * u128::from(rhs));
    }
}

// The long division's exact quotient and remainder over the full u128 domain
// is proved in Z3 (div_rem_u64, div_rem_digit, div_rem_native in
// formal/z3/widths.py); a full-width Kani check does not finish.
dusk_proof! {
    /// The two-digit division never panics and corrects each trial digit at
    /// most twice, for every dividend and nonzero divisor.
    #[kani::unwind(3)]
    fn div_rem_native_never_panics() {
        let (n, d): (u128, u128) = (kani::any(), kani::any());
        kani::assume(d > 0);
        div_rem_native(n, d);
    }
}

dusk_proof! {
    /// The scaled quotient and remainder are exact, and satisfy every fact its
    /// contract stub assumes. Operands below 2^5.
    #[kani::unwind(3)]
    fn mul_div_rem_u128_meets_its_contract() {
        let (value, numerator, denominator): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(value < 1 << 5 && numerator < 1 << 5 && denominator < 1 << 5 && denominator > 0);
        let (v, n, d) = (u128::from(value), u128::from(numerator), u128::from(denominator));
        let (q, r) = ok(mul_div_rem_u128(v, n, d));
        assert!(q * d + r == v * n && r < d);
        assert!(v == 0 || n == 0 || mul_div_facts(v, n, d, q, r));
        kani::cover!(v > d && n > d && r > 0);
    }
}

dusk_proof! {
    /// The long-division fallback, for products beyond u128, is exact. Values
    /// and denominators are multiples of 2^124, so every step works at the top
    /// of the range, and numerators are below 2^5.
    #[kani::unwind(6)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn mul_div_rem_u128_is_exact_beyond_u128() {
        let (value, numerator, denominator): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
        kani::assume(value < 1 << 4 && numerator < 1 << 5 && denominator < 1 << 4 && denominator > 0);
        let (v, n, d) = (u128::from(value) << 124, u128::from(numerator), u128::from(denominator) << 124);
        let (q, r) = ok(mul_div_rem_u128(v, n, d));
        // Exact in units of 2^124.
        assert!(r << 4 == 0 && r < d);
        assert!(q * u128::from(denominator) + (r >> 124) == u128::from(value) * n);
        kani::cover!(value > denominator && q > 0 && r > 0);
    }
}

dusk_proof! {
    /// Ratio comparison agrees with exact cross products. Terms below 2^8.
    #[kani::unwind(5)]
    fn ratio_comparison_matches_cross_products() {
        let terms: [u8; 4] = kani::any();
        kani::assume(terms[1] > 0 && terms[3] > 0);
        let [a, b, c, d] = terms.map(u128::from);
        assert!(ok(ratio_lte_full_width(a, b, c, d)) == (a * d <= c * b));
    }
}

dusk_proof! {
    /// The Euclidean fallback for cross products beyond u128 ends and gives the
    /// same answer. Terms are multiples of 2^120 below 2^124.
    #[kani::unwind(8)]
    fn ratio_comparison_fallback_matches_cross_products() {
        let terms: [u8; 4] = kani::any();
        kani::assume(terms.iter().all(|term| *term < 1 << 4) && terms[1] > 0 && terms[3] > 0);
        let [a, b, c, d] = terms.map(u128::from);
        let lte = ok(ratio_lte_full_width(a << 120, b << 120, c << 120, d << 120));
        assert!(lte == (a * d <= c * b));
        kani::cover!(a > 0 && c > 0 && a * d != c * b && a / b == c / d);
    }
}

dusk_proof! {
    /// Decimal rescaling never panics for any amount and decimals. It fails
    /// only when scaling up overflows u128.
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn rescale_amount_never_panics() {
        let (from, to): (u8, u8) = (kani::any(), kani::any());
        if value(rescale_amount(kani::any(), from, to, kani::any())).is_none() {
            assert!(to > from);
        }
    }
}

dusk_proof! {
    /// Scaling down by the decimal gap between a 9- and a 6-decimal mint gives
    /// the exact floor or ceiling. Amounts below 2^16.
    fn rescale_amount_rounds_exactly() {
        let amount: u16 = kani::any();
        let amount = u128::from(amount);
        let floor = ok(rescale_amount(amount, 9, 6, false));
        let ceiling = ok(rescale_amount(amount, 9, 6, true));
        assert!(floor * 1_000 <= amount && amount < (floor + 1) * 1_000);
        assert!(ceiling * 1_000 >= amount && (ceiling == 0 || (ceiling - 1) * 1_000 < amount));
    }
}

dusk_proof! {
    /// Growth distribution never fails for a nonzero supply, and its carried
    /// remainder is always below that supply. Any u64 inputs.
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn growth_distribution_never_fails() {
        let supply: u64 = kani::any();
        kani::assume(supply > 0);
        let (_, remainder) = ok(distribute_growth_q64(kani::any(), supply, kani::any()));
        assert!(remainder < supply);
    }
}

dusk_proof! {
    /// Holder accrual never fails, for any balance, index, checkpoint and
    /// carried remainder.
    fn holder_accrual_never_fails() {
        ok(accrue_fee_liability_with_remainder_wide(kani::any(), kani::any(), kani::any(), kani::any()));
    }
}

dusk_proof! {
    /// Holder accrual is exact: accrued interest and the new remainder equal
    /// the balance times the index growth plus the old remainder. Balances
    /// below 2^4, growth with four symbolic bits on each side of the Q64 point,
    /// any remainder.
    fn holder_accrual_is_exact() {
        let (shares, growth): (u8, u8) = (kani::any(), kani::any());
        kani::assume(shares < 1 << 4);
        let (growth, prior): (u128, u64) = (u128::from(growth) << 60, kani::any());
        let (accrued, remainder) = ok(accrue_fee_liability_with_remainder_wide(shares.into(), growth, 0, prior));
        assert!((accrued << 64) + u128::from(remainder) == u128::from(shares) * growth + u128::from(prior));
    }
}

dusk_proof! {
    /// The integer square root ends and is the exact floor. Values below 2^12.
    #[kani::unwind(4)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn isqrt_is_the_floor_root() {
        let value: u16 = kani::any();
        kani::assume(value < 1 << 12);
        let root = isqrt(value.into());
        assert!(root * root <= value.into() && u128::from(value) < (root + 1) * (root + 1));
    }
}

dusk_proof! {
    /// The decay factor never panics and is at most one, for every exponent
    /// callers pass: `[-i64::MAX, 0]`, since each clamps to `i64::MAX` before
    /// negating.
    #[kani::unwind(12)]
    #[kani::solver(kissat)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn taylor_exp_is_a_bounded_decay_factor() {
        let x: i64 = kani::any();
        kani::assume(x <= 0 && x > i64::MIN);
        assert!(taylor_exp(x, NAD, TAYLOR_TERMS) <= NAD);
    }
}

dusk_proof! {
    /// Ceiling division never panics, and fails only for a zero divisor or a
    /// rounded numerator beyond u128. Any u128 operands.
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn ceil_div_never_panics() {
        let (a, b): (u128, u128) = (kani::any(), kani::any());
        if ceil_div(a, b).is_none() {
            assert!(b == 0 || a > u128::MAX - (b - 1));
        }
    }
}
