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
    // The quote price comes from the same reserves (Nemesis P154-LEND-02).
    // The reciprocal of the floored base price reads it about 5e-10 high.
    assert_eq!(risk.quote_price_ema_e18, Price::from_reserves(base, quote, Rounding::Down).unwrap());
    assert_eq!(risk.quote_price_ema_e18, 515_075_379_187_587_607_792_643_767);
    assert_eq!(Price::invert(spot, Rounding::Down).unwrap(), 515_075_379_440_386_619_082_320_534);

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

/// The narrowest shape the protocol admits: a 1 bp core and a 1 bp fade at
/// 2x, with the minimum concentrated base fee.
fn narrowest_curve_parameters() -> ConcentratedCurveParameters {
    ConcentratedCurveParameters { peak_amplification_nad: 2 * NAD, core_half_width_bps: 1, fade_width_bps: 1 }
}

/// Every curve shape in the repository builds, and trades both ways, at
/// centers from 1e-15 to 1e12 quote per base (P154-AMM-01). On a sqrt
/// coordinate floored at 1e9 the bands rounded onto each other: Stable
/// failed at 1e-12, TailFloor below about 7e-14, Moderate below about
/// 8e-16, and the 1 bp / 1 bp shape across [1e-12, 1e-10].
#[test]
fn every_curve_shape_builds_and_trades_from_1e_minus_15_to_1e12() {
    use crate::transitions::amm::{
        prepare_concentrated_cache_and_geometry_at_depth, prepare_concentrated_cache_and_geometry_at_point,
        ConcentratedCurveDirection,
    };
    let shapes = [
        curve_parameters(Shape::Moderate),
        curve_parameters(Shape::TailFloor),
        curve_parameters(Shape::Stable),
        narrowest_curve_parameters(),
    ];
    let depth = 1_000_000_000_000_000_000_000_u128;
    for parameters in shapes {
        parameters.validate(MAX_AMM_AMPLIFICATION_NAD).unwrap();
        for exponent in 3_u32..=30 {
            for mantissa in [1_u128, 3, 7] {
                // 1e-15 to 7e12 quote per base, at PRICE_SCALE.
                let center = 10_u128.pow(exponent) * mantissa;
                let context = format!("{parameters:?} center {center}");
                let (cache, geometry) =
                    prepare_concentrated_cache_and_geometry_at_depth(center, depth, parameters).expect(&context);
                assert!(
                    cache.outer_lower_sqrt_price_e18 < cache.core_lower_sqrt_price_e18
                        && cache.core_upper_sqrt_price_e18 < cache.outer_upper_sqrt_price_e18,
                    "{context}"
                );
                let point = cache.center_point_with_geometry(center, geometry).expect(&context);
                for (direction, reverse, reserve) in [
                    (ConcentratedCurveDirection::BaseToQuote, ConcentratedCurveDirection::QuoteToBase, point.base_reserve),
                    (ConcentratedCurveDirection::QuoteToBase, ConcentratedCurveDirection::BaseToQuote, point.quote_reserve),
                ] {
                    // A trade across the core into the shoulder, then back on
                    // the curve rebuilt at its endpoint, as a live swap would.
                    let input = reserve / 50;
                    let forward = geometry.quote_exact_in(point, input, direction).expect(&context);
                    let (_, rebuilt) = prepare_concentrated_cache_and_geometry_at_point(
                        &mut None,
                        forward.end.base_reserve,
                        forward.end.quote_reserve,
                        center,
                        parameters,
                    )
                    .expect(&context);
                    let back = rebuilt.quote_exact_in(forward.end, forward.amount_out, reverse).expect(&context);
                    assert!(back.amount_out <= input + input / 10_000, "{context} {direction:?}: {input} -> {back:?}");
                }
            }
        }
    }
}

/// P154-AMM-01: a market of the narrowest shape seeded near 1e-10 used to
/// lock after one large sale. The controller builds its candidate curve
/// before checking that a move is funded, and with the sqrt coordinate
/// floored at 1e9 that curve failed below about 1e-10, so every later swap
/// and srLP exit reverted. The candidate now builds at any price.
#[test]
fn a_narrow_market_near_1e_minus_10_keeps_trading_and_exiting_after_a_large_sale() {
    // Seeded at 1.05e-10, 1.1e-10 and 1.2e-10 quote per base.
    for base_raw in [9_523_809_523_809_524_u64, 9_090_909_090_909_091, 8_333_333_333_333_333] {
        let mut market = unseeded_market(6, 9, Shape::Cpmm);
        let parameters = narrowest_curve_parameters();
        market.config.amm.peak_amplification_nad = parameters.peak_amplification_nad;
        market.config.amm.core_half_width_bps = parameters.core_half_width_bps;
        market.config.amm.fade_width_bps = parameters.fade_width_bps;
        market.config.swap_fee_bps = MIN_CONCENTRATED_SWAP_FEE_BPS;
        market.config.validate().unwrap();
        market.add_liquidity(base_raw, 1_000_000_000).unwrap();
        market.prepare_amm_for_swap(1).unwrap();
        // One sale of twice the base reserve, then ordinary operations as the
        // EMA follows the price down.
        swap(&mut market, MarketAsset::Base, base_raw * 2, 2).unwrap();
        for slot in (3..20_000_u64).step_by(50) {
            swap(&mut market.clone(), MarketAsset::Quote, 1_000, slot).unwrap();
        }
        let slot = 20_000;
        market.accrue_interest_to_slot(slot).unwrap();
        market.prepare_amm_for_swap(slot).unwrap();
        market.advance_one_amm_controller_target(slot).unwrap();
        market.update_at_slot(slot).unwrap();
        let srlp = market.base_side.shares.srlp_supply / 2;
        market.remove_liquidity(srlp).unwrap();
    }
}

/// Nemesis P154-AMM-02: a forced one-unit EMA step was a fixed velocity of
/// one 1e-18 unit per refresh, a millionth of a 1e-12 price. Spot pushed
/// about 2% and refreshed every slot for an hour moved the 12-hour risk EMA
/// about 180 bps instead of 11.3. With a sub-unit remainder each EMA keeps
/// its half-life at every price: the base EMA at 1e-12, and the quote EMA of
/// a market at 1e12, whose quote price is 1e-12.
#[test]
fn risk_emas_keep_their_half_life_at_the_launch_range_edges() {
    use crate::constants::{MAX_HALF_LIFE_MS, TARGET_MS_PER_SLOT};
    let hour = 3_600_000 / TARGET_MS_PER_SLOT;
    let exact_share = 1.0 - 0.5_f64.powf(3_600_000.0 / MAX_HALF_LIFE_MS as f64);
    // (decimals, atoms, the asset paid in, whether the quote EMA is tracked)
    for ((base_decimals, quote_decimals), (base_raw, quote_raw), asset_in, quote_ema) in [
        ((6, 9), (1_000_000_000_000_000_000_u64, 1_000_000_000_u64), MarketAsset::Quote, false),
        ((6, 6), (1_000_000, 1_000_000_000_000_000_000), MarketAsset::Base, true),
    ] {
        let mut market = unseeded_market(base_decimals, quote_decimals, Shape::Cpmm);
        market.config.ema_half_life_ms = MAX_HALF_LIFE_MS;
        market.add_liquidity(base_raw, quote_raw).unwrap();
        market.prepare_amm_for_swap(1).unwrap();
        market.update_at_slot(1).unwrap();
        let ema = |m: &Market| if quote_ema { m.risk.quote_price_ema_e18 } else { m.risk.base_price_ema_e18 };
        let before = ema(&market);
        assert_eq!(before, 1_000_000, "the tracked EMA starts at 1e-12");
        // One percent of the input reserve moves the
        // tracked price about 2%, and the next refreshes observe it.
        let amount = reserve_raw(&market, asset_in) / 100;
        swap(&mut market, asset_in, amount, 2).unwrap();
        let pushed = if quote_ema {
            market.risk.cached_spot_quote_price_e18
        } else {
            market.risk.cached_spot_base_price_e18
        };
        for slot in 3..3 + hour {
            market.update_at_slot(slot).unwrap();
        }
        let moved_bps = (ema(&market) - before) as f64 * 1e4 / before as f64;
        let exact_bps = (pushed - before) as f64 * 1e4 / before as f64 * exact_share;
        assert!((10.0..12.0).contains(&exact_bps), "pushed {pushed}");
        assert!((moved_bps - exact_bps).abs() < 0.05, "moved {moved_bps} bps, exact {exact_bps} bps");
    }
}

/// Nemesis P154-LEND-02: risk read the quote price as the reciprocal of the
/// floored base price, which reads it high by up to one part in the base
/// price's units: about 0.6% at 1.5e-16. Risk and the side snapshots now
/// read both prices from the same curve reserves.
#[test]
fn the_quote_spot_comes_from_the_curve_reserves_not_a_floored_reciprocal() {
    // Launched at 1e-12, then sold down 82-fold in base: about 1.5e-16.
    let mut market = cpmm_market_seeded_with(6, 9, 100_000_000_000_000_000, 100_000_000);
    market.update_at_slot(1).unwrap();
    swap(&mut market, MarketAsset::Base, 8_100_000_000_000_000_000, 2).unwrap();
    // A refresh observes the curve where it now stands.
    market.update_at_slot(3).unwrap();
    let point = market.ordinary_curve_point_nad().unwrap();
    let base = market.risk.cached_spot_base_price_e18;
    let quote = market.risk.cached_spot_quote_price_e18;
    assert_eq!(base, Price::from_reserves(point.quote_reserve, point.base_reserve, Rounding::Down).unwrap());
    assert_eq!(quote, Price::from_reserves(point.base_reserve, point.quote_reserve, Rounding::Down).unwrap());
    assert!((140..160).contains(&base), "base price {base}");
    let reciprocal = Price::invert(base, Rounding::Down).unwrap();
    assert!(reciprocal > quote + quote / 1_000, "{reciprocal} vs {quote}");
    assert_eq!(market.current_risk().unwrap().cached_spot_quote_price_e18, quote);
}

#[test]
fn a_spot_below_one_unit_is_refused_as_a_settlement_price_before_its_quote_overflows() {
    use crate::transitions::amm::SpotPrices;
    // 4e20 base per quote: a base price of 2.5e-21, which floors to zero at
    // PRICE_SCALE, and a quote price of 4e20, which at PRICE_SCALE (4e38)
    // does not fit a u128.
    let (base, quote) = (400_000_000_000_000_000_000_u128, 1);
    assert_eq!(PRICE_SCALE.checked_mul(base), None);
    assert_eq!(
        SpotPrices::from_reserves(base, quote).unwrap_err(),
        error!(crate::errors::ErrorCode::InvalidSettlementPrice)
    );
    assert_eq!(
        SpotPrices::from_base_mark(0).unwrap_err(),
        error!(crate::errors::ErrorCode::InvalidSettlementPrice)
    );
    // One unit is the lowest price taken, and its quote fits.
    let spot = SpotPrices::from_reserves(PRICE_SCALE, 1).unwrap();
    assert_eq!((spot.base_e18, spot.quote_e18), (1, PRICE_SCALE * PRICE_SCALE));
}
