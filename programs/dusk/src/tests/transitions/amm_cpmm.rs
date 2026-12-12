use super::*;
use crate::constants::PRICE_SCALE;

#[test]
fn virtual_reserves_match_spot_when_pessimistic_price_matches_spot() {
    let x = 1_000 * NAD as u128;
    let y = 500 * NAD as u128;

    let (x_virt, y_virt) = cpmm_virtual_reserves_at_pessimistic_price(x, y, PRICE_SCALE / 2, PRICE_SCALE / 2).unwrap();

    assert_eq!(x_virt, x);
    assert_eq!(y_virt, y);
}

#[test]
fn virtual_reserves_move_to_lower_pessimistic_price_coordinate() {
    let x = 1_000 * NAD as u128;
    let y = 1_000 * NAD as u128;

    let (x_virt, y_virt) = cpmm_virtual_reserves_at_pessimistic_price(x, y, 2 * PRICE_SCALE, PRICE_SCALE / 4).unwrap();

    assert_eq!(x_virt, 2_000 * NAD as u128);
    assert_eq!(y_virt, 500 * NAD as u128);
    assert_eq!(x_virt.checked_mul(y_virt).unwrap(), x.checked_mul(y).unwrap());
}

#[test]
fn raw_amount_out_matches_constant_product_rounding_down() {
    let dy = cpmm_amount_out(1_000, 2_000, 100).unwrap();

    assert_eq!(dy, 181);
}

#[test]
fn normalized_cpmm_uses_full_width_products_without_changing_raw_rounding() {
    let scale = NAD as u128;
    let x_raw = 9_223_372_036_854_775_807_u128;
    let y_raw = 6_148_914_691_236_517_205_u128;
    let dx_raw = 4_611_686_018_427_387_903_u128;
    let dy_raw = 1_844_674_407_370_955_161_u128;
    let x = x_raw * scale;
    let y = y_raw * scale;
    let dx = dx_raw * scale;
    let dy = dy_raw * scale;

    assert!(dx.checked_mul(y).is_none());
    let amount_out_nad = cpmm_amount_out_nad(x, y, dx).unwrap();
    assert_eq!(amount_out_nad / scale, 2_049_638_230_412_172_401);

    assert!(dy.checked_mul(x).is_none());
    let amount_in_nad = cpmm_amount_in_nad(x, y, dy).unwrap();
    assert_eq!(amount_in_nad.div_ceil(scale), 3_952_873_730_080_618_202);

    assert_eq!(cpmm_amount_in_nad(u128::MAX, u128::MAX, 1).unwrap(), 2);
    assert!(cpmm_amount_in_nad(u128::MAX, 3, 2).is_err());
}

#[test]
fn preview_liquidity_supports_the_full_valid_reserve_domain() {
    use crate::state::Reserves;

    let side = MarketSide {
        asset_decimals: 0,
        reserves: Reserves {
            live_reserve: u128::from(u64::MAX),
            ..Reserves::default()
        },
        ..MarketSide::default()
    };
    let normalized_reserve = u64::MAX as u128 * NAD as u128;

    assert!(normalized_reserve.checked_mul(normalized_reserve).is_none());
    assert_eq!(
        geometric_mean_floor(
            normalize_to_nad(side.reserves.live_reserve as u128, side.asset_decimals).unwrap(),
            normalize_to_nad(side.reserves.live_reserve as u128, side.asset_decimals).unwrap(),
        )
        .unwrap(),
        normalized_reserve
    );
}

#[test]
fn conservative_k_reconstruction_preserves_spot_ratio() {
    let x = 4_000 * NAD as u128;
    let y = 1_000 * NAD as u128;
    let conservative_k = (1_000 * NAD as u128).pow(2);

    let (x_depth, y_depth) = cpmm_reserves_from_invariant_at_spot_ratio(x, y, conservative_k).unwrap();

    assert_eq!(x_depth, 2_000 * NAD as u128);
    assert_eq!(y_depth, 500 * NAD as u128);
    assert_eq!(x_depth * y_depth, conservative_k);
    assert_eq!(x_depth * y, y_depth * x);
}

#[test]
fn conservative_k_reconstruction_never_expands_spot_depth() {
    let x = 700 * NAD as u128;
    let y = 1_300 * NAD as u128;
    let spot_k = x * y;

    let (x_depth, y_depth) = cpmm_reserves_from_invariant_at_spot_ratio(x, y, spot_k * 2).unwrap();

    assert_eq!((x_depth, y_depth), (x, y));
}

#[test]
fn wide_square_root_seed_preserves_exact_floor() {
    let check = |value: U512| {
        let root = sqrt_floor_u512(value).unwrap();
        assert!(root.checked_mul(root).unwrap() <= value);
        let next = root + U512::one();
        assert!(next.checked_mul(next).map(|square| square > value).unwrap_or(true));
    };
    check(U512::zero());
    check(U512::MAX);
    for bit in 0..512 {
        let value = U512::one() << bit;
        check(value);
        check(value - U512::one());
        check(value + U512::one());
    }
    let mut seed = 0x5df0_4e16_39b2_711d_u64;
    for sample in 0..4096 {
        let mut value = U512::zero();
        for word in 0..8 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            value |= U512::from(seed) << (word * 64);
        }
        check(value >> (sample % 512));
    }
}

#[test]
fn base32_wide_division_matches_reference() {
    use crate::transitions::amm::curve::{div_floor_u512, wide::U512};
    let mut seed = 0x83bdec1173aa5812_u64;
    let mut random = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for i in 0..20_000 {
        let mut a = U512::zero();
        let mut b = U512::zero();
        for j in 0..8 { a.0[j] = random(); b.0[j] = random(); }
        a >>= i % 512;
        b >>= (i * 137) % 512;
        if b.is_zero() { b = U512::one(); }
        assert_eq!(div_floor_u512(a, b).unwrap(), a / b, "case {i}");
        assert_eq!(div_floor_u512(a, U512::one()).unwrap(), a);
        assert_eq!(div_floor_u512(b, b).unwrap(), U512::one());
    }
    for bit in 0..512 {
        let d = U512::one() << bit;
        for denominator in [d, d.saturating_add(U512::one()), d.saturating_sub(U512::one())] {
            if !denominator.is_zero() {
                for numerator in [U512::MAX, denominator, denominator.saturating_sub(U512::one())] {
                    assert_eq!(div_floor_u512(numerator, denominator).unwrap(), numerator / denominator);
                }
            }
        }
    }
    assert!(div_floor_u512(U512::one(), U512::zero()).is_err());
}
