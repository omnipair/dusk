use super::*;
use crate::{
    constants::{MARKET_LAYOUT_VERSION, MIN_AMOUNT_DECIMALS, PRICE_SCALE},
    math::{Price, Rounding},
    state::MarketSide,
};
use proptest::prelude::*;

#[test]
fn decimal_scale_lookup_matches_exponentiation_and_all_rounding_edges() {
    for from in 0_u8..=u8::MAX {
        for to in 0_u8..=u8::MAX {
            for amount in [0, 1, u128::from(u64::MAX), u128::MAX / 1000, u128::MAX] {
                for round_up in [false, true] {
                    let expected = if amount == 0 || from == to {
                        Some(amount)
                    } else if to > from {
                        10_u128.checked_pow(u32::from(to - from)).and_then(|scale| amount.checked_mul(scale))
                    } else {
                        Some(match 10_u128.checked_pow(u32::from(from - to)) {
                            Some(scale) => amount / scale + u128::from(round_up && amount % scale != 0),
                            None => u128::from(round_up),
                        })
                    };
                    assert_eq!(rescale_amount(amount, from, to, round_up).ok(), expected,
                        "amount={amount}, from={from}, to={to}, round_up={round_up}");
                }
            }
        }
    }
}

fn market_with_decimals(base: u8, quote: u8) -> Market {
    Market {
        version: MARKET_LAYOUT_VERSION,
        base_side: Box::new(MarketSide { asset_decimals: base, ..MarketSide::default() }),
        quote_side: Box::new(MarketSide { asset_decimals: quote, ..MarketSide::default() }),
        ..Market::current_layout()
    }
}

fn rejects_layout<T>(result: Result<T>) -> bool {
    matches!(result, Err(anchor_lang::error::Error::AnchorError(error)) if error.error_name == "InvalidVersion")
}

#[test]
fn common_precision_keeps_sub_nad_atoms_and_price_ratios() {
    for (base, quote) in [(10, 9), (12, 6), (6, 12), (18, 9), (18, 18), (255, 255)] {
        let market = market_with_decimals(base, quote);
        for decimals in [base, quote] {
            for raw in [0, 1, 9, 999, 1_001, u64::MAX] {
                let scaled = market.normalize_amount(u128::from(raw), decimals).unwrap();
                assert_eq!(scaled == 0, raw == 0);
                assert_eq!(market.denormalize_amount_floor(scaled, decimals).unwrap(), raw);
                assert_eq!(market.denormalize_amount_ceil(scaled, decimals).unwrap(), raw);
            }
        }
    }
    let market = market_with_decimals(12, 6);
    let base = market.normalize_amount(1_000_000_000_000, 12).unwrap();
    let quote = market.normalize_amount(2_000_000, 6).unwrap();
    assert_eq!(Price::from_reserves(quote, base, Rounding::Down).unwrap(), 2 * PRICE_SCALE);
    assert_eq!(market.denormalize_amount_floor(999_999, 6).unwrap(), 0);
    assert_eq!(market.denormalize_amount_ceil(999_999, 6).unwrap(), 1);
}

#[test]
fn markets_count_amounts_in_at_least_twelve_decimals() {
    // Prices use `PRICE_SCALE`; only the amount scale has the twelve-decimal minimum.
    // Markets whose mints already carry twelve or more decimals keep the
    // mint precision, so the minimum leaves them unchanged.
    for base in 0..=18 {
        for quote in 0..=18 {
            let market = market_with_decimals(base, quote);
            let scale = MIN_AMOUNT_DECIMALS.max(base).max(quote);
            assert_eq!(market.amount_decimals().unwrap(), scale);
            for decimals in [base, quote] {
                for amount in [0, 1, 1_001, u128::from(u64::MAX)] {
                    assert_eq!(
                        market.normalize_amount(amount, decimals).unwrap(),
                        amount * 10_u128.pow(u32::from(scale - decimals))
                    );
                }
            }
        }
    }
}

#[test]
fn markets_at_any_other_layout_are_rejected_before_their_amounts_are_read() {
    // Earlier layouts share these bytes but stored their amounts at another
    // scale. Every conversion refuses them instead of reinterpreting them.
    for version in [0, MARKET_LAYOUT_VERSION - 1, MARKET_LAYOUT_VERSION + 1, u8::MAX] {
        let mut market = market_with_decimals(9, 6);
        market.version = version;
        assert!(rejects_layout(market.assert_current_version()), "{version}");
        assert!(rejects_layout(market.amount_decimals()), "{version}");
        assert!(rejects_layout(market.normalize_amount(1, 9)), "{version}");
        assert!(rejects_layout(market.denormalize_amount_floor(1_000, 9)), "{version}");
        assert!(rejects_layout(market.denormalize_amount_ceil(1_000, 9)), "{version}");
    }
    let market = market_with_decimals(9, 6);
    market.assert_current_version().unwrap();
    assert_eq!(market.normalize_amount(1, 9).unwrap(), 1_000);
}

#[test]
fn scale_boundaries_return_errors_without_losing_nonzero_quantities() {
    assert!(rescale_amount(u128::MAX, 9, 10, false).is_err());
    assert!(rescale_amount(1, 0, 255, false).is_err());
    assert_eq!(rescale_amount(0, 0, 255, false).unwrap(), 0);
    assert_eq!(rescale_amount(u128::MAX, 255, 0, false).unwrap(), 0);
    assert_eq!(rescale_amount(u128::MAX, 255, 0, true).unwrap(), 1);
    assert_eq!(rescale_amount(u128::MAX, 10, 9, true).unwrap(), u128::MAX / 10 + 1);
}

proptest! {
    #[test]
    fn normalization_roundtrips_every_raw_amount(raw in any::<u64>(), base in 0_u8..=18, quote in 0_u8..=18) {
        let market = market_with_decimals(base, quote);
        for decimals in [base, quote] {
            let scaled = market.normalize_amount(u128::from(raw), decimals).unwrap();
            prop_assert_eq!(market.denormalize_amount_floor(scaled, decimals).unwrap(), raw);
            prop_assert_eq!(market.denormalize_amount_ceil(scaled, decimals).unwrap(), raw);
        }
    }
}

/// DUSK-102: creation bounds the gap between the amount scale and the less
/// precise mint, not either mint's decimals. Every accepted pair holds each
/// mint's full u64 range; a rejected pair overflows on its largest amounts,
/// and the reported 0/39-decimal pair cannot hold a single atom.
#[test]
fn market_creation_bounds_the_decimal_gap_not_the_decimals() {
    for (base, quote) in [(0, 0), (0, 12), (0, 19), (19, 0), (9, 28), (6, 25), (40, 40), (236, 255), (255, 255)] {
        Market::validate_amount_scale(base, quote).unwrap();
        let market = market_with_decimals(base, quote);
        for decimals in [base, quote] {
            market.normalize_amount(u128::from(u64::MAX), decimals).unwrap();
        }
    }
    for (base, quote) in [(0, 20), (20, 0), (8, 28), (6, 26), (0, 39), (235, 255)] {
        assert_eq!(
            Market::validate_amount_scale(base, quote).unwrap_err(),
            error!(ErrorCode::UnsupportedAssetDecimals),
            "base={base}, quote={quote}"
        );
        let market = market_with_decimals(base, quote);
        assert!(market.normalize_amount(u128::from(u64::MAX), base.min(quote)).is_err());
    }
    assert!(market_with_decimals(0, 39).normalize_amount(1, 0).is_err());
}
