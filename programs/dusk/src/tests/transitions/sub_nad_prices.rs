// Prices below one nad (1e-9 quote per whole base token). Whole-nad prices
// floored them: a SELAT/SOL market at 1.94e-9 valued base collateral at 1e-9
// (-48%) and quote collateral at the reciprocal of 1e-9 (+94%), a first
// deposit at 0.5e-9 had a price of zero and reverted, and so did a sale
// ending below 1e-9. Prices now carry eighteen decimals.

/// SELAT (six decimals) and SOL (nine decimals) as seeded from a mainnet
/// SELAT/SOL capture: about 2.1e8 SELAT for 0.41 SOL, 1.9415e-9 SOL per SELAT.
const SELAT_ATOMS: u64 = 209_981_845_009_288;
const SOL_ATOMS: u64 = 407_672_068;

fn cpmm_market_seeded_with(base_decimals: u8, quote_decimals: u8, base: u64, quote: u64) -> Market {
    let mut market = unseeded_market(base_decimals, quote_decimals, Shape::Cpmm);
    market.add_liquidity(base, quote).unwrap();
    market.prepare_amm_for_swap(1).unwrap();
    market
}

/// `|value - exact| <= exact / 10^9`: within a billionth of the exact value.
fn assert_within_a_billionth(value: u128, exact: u128) {
    assert!(
        value.abs_diff(exact) <= exact / 1_000_000_000,
        "value {value} exact {exact}"
    );
}

#[test]
fn a_market_at_1_94e_minus_9_values_collateral_on_both_sides_at_its_price() {
    let market = cpmm_market_seeded_with(6, 9, SELAT_ATOMS, SOL_ATOMS);
    let base = market.normalize_amount(u128::from(SELAT_ATOMS), 6).unwrap();
    let quote = market.normalize_amount(u128::from(SOL_ATOMS), 9).unwrap();
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert_eq!(spot, Price::from_reserves(quote, base, Rounding::Down).unwrap());
    assert_eq!(spot, 1_941_463_405);
    let risk = market.current_risk().unwrap();
    assert_eq!(risk.base_price_ema_e18, spot);
    assert_eq!(risk.quote_price_ema_e18, Price::invert(spot, Rounding::Down).unwrap());

    // A million SELAT is worth about 0.00194 SOL.
    let selat = 1_000_000_000_000;
    let value = market
        .linear_liquidation_collateral_value_nad(MarketAsset::Base, selat, &risk)
        .unwrap();
    let selat_nad = market.normalize_amount(u128::from(selat), 6).unwrap();
    assert_within_a_billionth(value, selat_nad * quote / base);
    // One SOL is worth about 515 million SELAT.
    let sol = 1_000_000_000;
    let value = market
        .linear_liquidation_collateral_value_nad(MarketAsset::Quote, sol, &risk)
        .unwrap();
    let sol_nad = market.normalize_amount(u128::from(sol), 9).unwrap();
    assert_within_a_billionth(value, sol_nad * base / quote);
}

#[test]
fn a_first_deposit_at_half_a_nad_seeds_the_market() {
    // 2e9 base tokens for one quote token: 5e-10 quote per base.
    let (base, quote) = (2_000_000_000_000_000, 1_000_000_000);
    let market = cpmm_market_seeded_with(6, 9, base, quote);
    assert_eq!(market.amm.launch_reference_price_e18, 500_000_000);
    assert_eq!(market.amm.center_price_e18, 500_000_000);
    assert_eq!(market.current_concentrated_spot_price_e18().unwrap(), Some(500_000_000));

    // A launch price of 0.5e-9 prices the first deposit exactly too.
    let mut bootstrapped = unseeded_market(6, 9, Shape::Cpmm);
    bootstrapped.amm.launch_reference_price_e18 = 500_000_000;
    let receipt = bootstrapped.add_liquidity(base, u64::MAX).unwrap();
    assert_eq!(
        (receipt.base_reserve_credit, receipt.quote_reserve_credit),
        (base, quote)
    );
}

#[test]
fn a_cpmm_sale_ending_below_one_nad_settles() {
    // 2e-9 quote per base; selling twice the base reserve leaves 2/9 of the
    // price, about 2.2e-10.
    let mut market = cpmm_market_seeded_with(6, 9, 1_000_000_000_000_000, 2_000_000_000);
    market.update_at_slot(1).unwrap();
    let start = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert_eq!(start, 2_000_000_000);
    assert_eq!(market.risk.base_price_ema_e18, start);
    let out = swap(&mut market, MarketAsset::Base, 2_000_000_000_000_000, 2).unwrap();
    assert!(out > 0);
    let end = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert_eq!(end, 222_222_222);
    assert_eq!(market.amm.last_trade_price_e18, end);
    assert_eq!(market.risk.cached_spot_base_price_e18, end);
    // The risk EMAs follow the new price from the next slot on.
    market.update_at_slot(3).unwrap();
    assert!(market.risk.base_price_ema_e18 > end && market.risk.base_price_ema_e18 < start);
    assert_eq!(market.risk.directional_base_price_ema_e18, end);
    let quote_start = Price::invert(start, Rounding::Down).unwrap();
    let quote_end = Price::invert(end, Rounding::Down).unwrap();
    assert!(market.risk.quote_price_ema_e18 > quote_start && market.risk.quote_price_ema_e18 < quote_end);
}
