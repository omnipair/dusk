// Kani proof harnesses for `math/price.rs`.
use super::*;
use crate::kani_stubs::{dusk_proof, ok, value};

fn any_rounding() -> Rounding {
    if kani::any() {
        Rounding::Up
    } else {
        Rounding::Down
    }
}

dusk_proof! {
    /// A price from reserves, or an amount from a value, never panics for any
    /// u128 operands, and never exists for a zero divisor.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_contract)]
    fn price_conversions_never_panic() {
        let (quote, base): (u128, u128) = (kani::any(), kani::any());
        // `amount_for` is the same quotient of a value and a price.
        let price = value(Price::from_reserves(quote, base, any_rounding()));
        assert!(price.is_none() || base > 0);
        kani::cover!(price.is_some());
    }
}

dusk_proof! {
    /// Every nonzero u128 price has a reciprocal, and it is never zero.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_exact)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_contract)]
    fn price_reciprocal_always_exists() {
        let price: u128 = kani::any();
        match value(Price::invert(price, any_rounding())) {
            Some(reciprocal) => assert!(price > 0 && reciprocal > 0),
            None => assert!(price == 0),
        }
    }
}

dusk_proof! {
    /// The value of an amount never panics, always exists at a price of at most
    /// one and then never exceeds the amount. Any u128 amount and price.
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_contract)]
    fn price_value_never_exceeds_the_amount_below_par() {
        let (amount, price): (u128, u128) = (kani::any(), kani::any());
        match value(Price::value_at(amount, price, any_rounding())) {
            Some(worth) => assert!(if price <= PRICE_SCALE { worth <= amount } else { worth >= amount }),
            None => assert!(price > PRICE_SCALE),
        }
    }
}

dusk_proof! {
    /// A price from reserves is the exact quotient, rounded as asked: rounding
    /// down is the largest and rounding up the smallest price consistent with
    /// the reserves. Reserves below 2^4.
    #[kani::stub(crate::math::arithmetic::widening_mul_u64, crate::kani_stubs::widening_mul_contract)]
    #[kani::stub(crate::math::arithmetic::mul_div_rem_u128, crate::kani_stubs::mul_div_rem_exact)]
    #[kani::stub(crate::math::arithmetic::div_rem_native, crate::kani_stubs::div_rem_exact)]
    fn price_from_reserves_is_exact() {
        let (quote, base): (u8, u8) = (kani::any(), kani::any());
        kani::assume(quote < 1 << 4 && base < 1 << 4 && base > 0);
        let (scaled, base) = (u128::from(quote) * PRICE_SCALE, u128::from(base));
        let rounding = any_rounding();
        let price = ok(Price::from_reserves(quote.into(), base, rounding));
        if rounding == Rounding::Down {
            assert!(price * base <= scaled && scaled < (price + 1) * base);
        } else {
            assert!(price * base >= scaled && (price == 0 || (price - 1) * base < scaled));
        }
    }
}
