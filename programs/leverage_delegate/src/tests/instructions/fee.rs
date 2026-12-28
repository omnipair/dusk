use super::*;

/// A simple generator for wide random inputs, so the tests need no crate.
struct Bits(u64);
impl Bits {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn wide(&mut self) -> u128 {
        let bits = self.next() % 129;
        let value = (u128::from(self.next()) << 64) | u128::from(self.next());
        if bits == 128 { value } else { value & ((1u128 << bits) - 1) }
    }
}

/// The exact 256-bit quotient, checked against the identity
/// `q * d + r == a * b` with `r < d`, recomputed in 64-bit limbs.
#[test]
fn mul_div_floor_is_exact_over_the_full_width() {
    let mut bits = Bits(0x9e37_79b9_7f4a_7c15);
    for _ in 0..200_000 {
        let (a, b, d) = (bits.wide(), bits.wide(), bits.wide().max(1));
        let wide = |x: u128, y: u128| -> [u64; 4] {
            let (x, y) = ([x as u64, (x >> 64) as u64], [y as u64, (y >> 64) as u64]);
            let mut out = [0u64; 4];
            for i in 0..2 {
                let mut carry = 0u128;
                for j in 0..2 {
                    let t = u128::from(x[i]) * u128::from(y[j]) + u128::from(out[i + j]) + carry;
                    out[i + j] = t as u64;
                    carry = t >> 64;
                }
                out[i + 2] = carry as u64;
            }
            out
        };
        let product = wide(a, b);
        match mul_div_floor(a, b, d) {
            Some(q) => {
                let qd = wide(q, d);
                // product - q*d must be in [0, d).
                let to_u256 = |w: [u64; 4]| (u128::from(w[1]) << 64 | u128::from(w[0]), u128::from(w[3]) << 64 | u128::from(w[2]));
                let (pl, ph) = to_u256(product);
                let (ql, qh) = to_u256(qd);
                let (rl, borrow) = pl.overflowing_sub(ql);
                let rh = ph.wrapping_sub(qh).wrapping_sub(u128::from(borrow));
                assert_eq!(rh, 0, "{a} * {b} / {d}");
                assert!(rl < d, "{a} * {b} / {d}");
            }
            None => {
                // Only a quotient beyond 128 bits is refused.
                let high = u128::from(product[3]) << 64 | u128::from(product[2]);
                assert!(high >= d, "{a} * {b} / {d}");
            }
        }
    }
    assert_eq!(mul_div_floor(1, 1, 0), None);
}

/// Values at a price convert back within one atom, across decimals.
#[test]
fn values_at_a_price_round_down_and_round_trip() {
    let price = 2_900_000_000_000_000_000u128; // 2.9 quote per base
    assert_eq!(quote_value(1_000_000, price, 6, 6).unwrap(), 2_900_000);
    assert_eq!(base_value(2_900_000, price, 6, 6).unwrap(), 1_000_000);
    // 9-decimal base, 6-decimal quote: one whole base is 2.9 whole quote.
    assert_eq!(quote_value(1_000_000_000, price, 9, 6).unwrap(), 2_900_000);
    assert_eq!(base_value(2_900_000, price, 9, 6).unwrap(), 1_000_000_000);
    assert_eq!(less_bps(10_000, 50), 9_950);
    // One rounding only: a single quote atom is worth 344 base atoms here,
    // not zero.
    assert_eq!(base_value(1, price, 9, 6).unwrap(), 344);
    // Against one exact division, over random amounts, prices and decimals.
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..100_000 {
        let (amount, price) = (next() >> (next() % 64), u128::from(next() >> 4).max(1) * 1_000_000_000);
        let (base_decimals, quote_decimals) = ((next() % 10) as u8, (next() % 10) as u8);
        let base_scale = 10u128.pow(u32::from(base_decimals));
        let quote_scale = 10u128.pow(u32::from(quote_decimals));
        let exact_base = mul_div_floor(u128::from(amount) * base_scale, PRICE_SCALE, price * quote_scale).unwrap();
        assert_eq!(base_value(amount, price, base_decimals, quote_decimals).unwrap(), exact_base);
        let exact_quote = mul_div_floor(u128::from(amount) * quote_scale, price, PRICE_SCALE * base_scale).unwrap();
        assert_eq!(quote_value(amount, price, base_decimals, quote_decimals).unwrap(), exact_quote);
    }
}

/// The rebalancing swap leaves the claimed tokens at the reserve ratio, up to
/// rounding, when the trade fills at the valuation price.
#[test]
fn rebalancing_swap_reaches_the_reserve_ratio() {
    let price = 3_000_000_000_000_000_000u128;
    // Pool 1,000 base : 3,000 quote at price 3; claims 10 base and 0 quote.
    let (rb, rq) = (1_000_000_000u64, 3_000_000_000u64);
    let (sell_base, x) = rebalancing_swap(10_000_000, 0, rb, rq, price, 6, 6).unwrap().unwrap();
    assert!(sell_base);
    let (b, q) = (10_000_000 - x, quote_value(x, price, 6, 6).unwrap() as u64);
    // b / rb == q / rq within an atom.
    assert!((u128::from(b) * u128::from(rq)).abs_diff(u128::from(q) * u128::from(rb)) <= u128::from(rq.max(rb)));
    assert_eq!(x, 5_000_000);
    // Quote surplus sells quote.
    let (sell_base, y) = rebalancing_swap(0, 30_000_000, rb, rq, price, 6, 6).unwrap().unwrap();
    assert!(!sell_base);
    assert_eq!(y, 15_000_000);
    // Already at the ratio: nothing to sell.
    assert_eq!(rebalancing_swap(1_000_000, 3_000_000, rb, rq, price, 6, 6).unwrap(), None);
}

#[test]
fn proportional_srlp_takes_the_smaller_side() {
    assert_eq!(proportional_srlp(10, 30, 1_000, 3_000, 2_000), 20);
    assert_eq!(proportional_srlp(10, 3, 1_000, 3_000, 2_000), 2);
    assert_eq!(proportional_srlp(10, 30, 0, 3_000, 2_000), 0);
}

#[test]
fn a_rule_outside_its_limits_is_refused() {
    let rule = FeeOrderRule {
        action: FEE_ORDER_ACTION_REINVEST,
        min_claim_quote: 1,
        min_interval_slots: 0,
        min_price_e18: 0,
        max_price_e18: 0,
        max_spot_ema_gap_bps: 100,
        slippage_bps: 50,
        keeper_fee_bps: 50,
        expires_at: 0,
    };
    rule.validate().unwrap();
    for bad in [
        FeeOrderRule { action: 0, ..rule },
        FeeOrderRule { action: 4, ..rule },
        FeeOrderRule { min_claim_quote: 0, ..rule },
        FeeOrderRule { keeper_fee_bps: MAX_FEE_ORDER_KEEPER_BPS + 1, ..rule },
        FeeOrderRule { slippage_bps: MAX_FEE_ORDER_TOLERANCE_BPS + 1, ..rule },
        FeeOrderRule { max_spot_ema_gap_bps: MAX_FEE_ORDER_TOLERANCE_BPS + 1, ..rule },
        FeeOrderRule { min_price_e18: 5, max_price_e18: 4, ..rule },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
}

mod formal_fee_math {
    include!("../formal/fee_math.rs");
}
