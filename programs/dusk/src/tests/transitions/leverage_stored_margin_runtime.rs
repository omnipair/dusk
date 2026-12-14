fn runtime_open(market: &mut Market, debt_asset: MarketAsset, margin: u64, slot: u64) -> LeveragePosition {
    let prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in: debt_asset,
        reserve_credit: margin * 2,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(market, SwapCashPolicy::Borrow {
            asset: debt_asset,
            amount: margin,
        })
    .unwrap();
    let quote = prepared.leverage_quote();
    let mut position = empty_position();
    market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            debt_asset,
            margin,
            20_000,
            quote.amount_out,
            prepared,
            full_fee_credit(&quote),
            0,
            slot,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();
    position
}

#[test]
fn runtime_terms_survive_other_traders_and_lp_activity_across_concentrated_hlp_markets() {
    for amp in [1, 4, 10] {
        for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
            for hlp in [false, true] {
                for controller in [false, true] {
                    let mut market = calibration_market(100_000, amp);
                    market.config.ema_half_life_ms = 60_000;
                    market.config.directional_ema_half_life_ms = 60_000;
                    market.config.curve_depth_ema_half_life_ms = 60_000;
                    if controller {
                        market.config.amm.adjustment_step_nad = NAD / 1_000;
                    }
                    if hlp {
                        market.config.target_hlp_leverage_bps = 20_000;
                        for asset in [MarketAsset::Base, MarketAsset::Quote] {
                            market.deposit_single_sided(asset, 1000 * CALIBRATION_UNIT, 1).unwrap();
                        }
                        market.finalize_amm_transition_and_observe_risk(1).unwrap();
                    }
                    let asset = debt_asset.opposite();
                    let mut first = runtime_open(&mut market, debt_asset, 2000 * CALIBRATION_UNIT, 2);
                    let terms = first.margin_terms;
                    let mut second = runtime_open(&mut market, debt_asset, 1000 * CALIBRATION_UNIT, 2);
                    assert_ne!(first.owner, second.owner);
                    assert_eq!(first.margin_terms, terms);
                    let initial_exposure = first.collateral_amount + second.collateral_amount;
                    assert_eq!(market.leverage_collateral_exposure(asset), initial_exposure);

                    let shares = market.base_side.shares.srlp_supply / 100;
                    market.remove_liquidity(shares).unwrap();
                    market.finalize_amm_transition_and_observe_risk(2).unwrap();
                    assert_eq!(first.margin_terms, terms);
                    assert_eq!(
                        first.margin_terms.initial_bps(first.collateral_amount).unwrap(),
                        terms.initial_bps(first.collateral_amount).unwrap()
                    );

                    let slice = market.leverage_close_slice(&first, 2500).unwrap();
                    let prepared = SwapRequest {
                        current_slot: 3,
                        current_unix_timestamp: 0,
                        asset_in: asset,
                        reserve_credit: slice.collateral_amount,
                        protocol_fee_bps: 0,
                    }
                    .prepare_with_cash_policy(&mut market, SwapCashPolicy::Close {
                            debt_asset,
                            debt_shares: first.debt_shares,
                            debt_principal: first.debt_principal,
                            shares_to_burn: slice.debt_shares,
                        })
                    .unwrap();
                    let quote = prepared.leverage_quote();
                    market
                        .partial_close_leverage(
                            &mut first,
                            2500,
                            0,
                            prepared,
                            full_fee_credit(&quote),
                            0,
                            ProtocolAuctionSplit::default(),
                            3,
                            0,
                            LeverageCollateralFee::default(),
                        )
                        .unwrap();
                    assert_eq!(
                        market.leverage_collateral_exposure(asset),
                        initial_exposure - slice.collateral_amount
                    );
                    assert_eq!(first.margin_terms.reference_collateral, terms.reference_collateral);
                    let expected_retained = mul_div_ceil_u128(
                        terms.admission_equity_collateral_nad,
                        u128::from(first.collateral_amount),
                        u128::from(first.collateral_amount + slice.collateral_amount),
                    )
                    .unwrap();
                    assert_eq!(first.margin_terms.admission_equity_collateral_nad, expected_retained);

                    let repayment = market
                        .debt
                        .isolated_repayment_for_max(debt_asset, first.debt_shares, u64::MAX)
                        .unwrap()
                        .cash_repaid;
                    market.repay_leverage_debt(&mut first, repayment, 3).unwrap();
                    assert_eq!(market.leverage_collateral_exposure(asset), second.collateral_amount);
                    assert_eq!(first.margin_terms.admission_equity_collateral_nad, 0);
                    let repayment = market
                        .debt
                        .isolated_repayment_for_max(debt_asset, second.debt_shares, u64::MAX)
                        .unwrap()
                        .cash_repaid;
                    market.repay_leverage_debt(&mut second, repayment, 3).unwrap();
                    assert_eq!(market.leverage_collateral_exposure(asset), 0);
                    market.assert_market_invariants().unwrap();
                }
            }
        }
    }
}

#[test]
fn runtime_large_solvent_position_is_no_longer_rejected_by_two_percent_unwind() {
    let mut market = calibration_market(100_000, 1);
    let position = runtime_open(&mut market, MarketAsset::Quote, 2500 * CALIBRATION_UNIT, 2);
    let quote = market
        .quote_leverage_swap(MarketAsset::Base, position.collateral_amount, 2)
        .unwrap();
    // This fixture uses equal decimals on both sides.
    let spot = u64::try_from(
        Price::value_at(u128::from(position.collateral_amount), market.current_concentrated_spot_price_e18().unwrap().unwrap(), Rounding::Down)
            .unwrap(),
    )
    .unwrap();
    assert!(u128::from(spot - quote.amount_out) * 10_000 / u128::from(spot) > 200);
    assert_eq!(position.margin_terms.maintenance_rates_bps, [700, 1200, 1700]);
    assert!(
        position
            .margin_terms
            .maintenance_bps(position.collateral_amount)
            .unwrap()
            > 700
    );
}

#[test]
fn falling_potential_cannot_refund_a_retained_requirement() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 12000, 15200);
    position.margin_terms = crate::state::LeverageMarginTerms::at_entry(50000).unwrap();
    position.margin_terms.admission_equity_collateral_nad = 3000 * u128::from(NAD);
    let potential_after = market.leverage_admission_potential(MarketAsset::Quote).unwrap();
    market
        .retain_leverage_admission(&mut position, 0, potential_after + 1000 * u128::from(NAD), false)
        .unwrap();
    assert_eq!(position.margin_terms.reference_collateral, 50000);
    assert_eq!(
        position.margin_terms.admission_equity_collateral_nad,
        3000 * u128::from(NAD)
    );
}

#[test]
fn unhealthy_symmetric_ema_allows_liquidation_even_with_a_better_execution_quote() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1000, 1500);
    let quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1)
        .unwrap();
    assert!(equity_bps(quote.amount_out, 1000).unwrap() > 700);
    let prepared = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );
    market.risk.quote_price_ema_e18 = 7 * PRICE_SCALE / 10;
    assert!(market.leverage_reference_equity_bps(&position, 1500).unwrap() < 700);
    market
        .liquidate_leverage_position(&mut position, Some(prepared), quote.amount_in, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();
    assert_eq!(position.debt_shares, 0);
    assert_eq!(market.leverage_collateral_exposure(MarketAsset::Quote), 0);
}

/// Opens `margin` at `multiplier_bps` the way the runtime instruction does.
fn open_at_multiplier(
    market: &mut Market,
    debt_asset: MarketAsset,
    margin: u64,
    multiplier_bps: u64,
    slot: u64,
) -> Result<(LeveragePosition, LeverageOpenReceipt)> {
    let borrowed = margin * (multiplier_bps - 10_000) / 10_000;
    let prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in: debt_asset,
        reserve_credit: margin + borrowed,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(market, SwapCashPolicy::Borrow {
            asset: debt_asset,
            amount: borrowed,
        })?;
    let quote = prepared.leverage_quote();
    let mut position = empty_position();
    let receipt = market.open_leverage(
        &mut position,
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::default(),
        0,
        debt_asset,
        margin,
        multiplier_bps,
        quote.amount_out,
        prepared,
        full_fee_credit(&quote),
        0,
        slot,
        255,
        0,
        ProtocolAuctionSplit::default(),
        LeverageCollateralFee::default(),
    )?;
    Ok((position, receipt))
}

/// Adds `multiple` times the curve reserves within `slot`, as a flash-funded
/// LP would before removing them again in the same transaction.
fn add_flash_liquidity(market: &mut Market, multiple: u64, slot: u64) {
    market.observe_current_risk(slot).unwrap();
    let base = market.curve_reserve(MarketAsset::Base).unwrap() * multiple;
    let quote = market.curve_reserve(MarketAsset::Quote).unwrap() * multiple;
    market.add_liquidity(base, quote).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
}

/// Re-audit H-1: liquidity added and removed around an open cannot admit a
/// position that is insolvent once the liquidity leaves. Before the fix this
/// 3x position was admitted against the flash depth with most of the pool's
/// base as collateral; once the liquidity left, its closeout was 24.65M
/// against 32M of debt.
#[test]
fn flash_liquidity_cannot_admit_leverage_that_is_insolvent_after_its_exit() {
    let margin = 16_000 * CALIBRATION_UNIT;
    let mut market = calibration_market(100_000, 1);
    market.config.curve_depth_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    let honest = open_at_multiplier(&mut market.clone(), MarketAsset::Quote, margin, 30_000, 2).map(|_| ()).unwrap_err();
    assert_eq!(honest, error!(ErrorCode::LeverageInitialMarginTooLow));

    let mut flashed = market.clone();
    add_flash_liquidity(&mut flashed, 100, 2);
    let flash = open_at_multiplier(&mut flashed.clone(), MarketAsset::Quote, margin, 30_000, 2).map(|_| ()).unwrap_err();
    assert_eq!(flash, error!(ErrorCode::LeverageInitialMarginTooLow));

    // Depth that stays underwrites the same position once it is admitted.
    let later = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    flashed.observe_current_risk(later).unwrap();
    open_at_multiplier(&mut flashed, MarketAsset::Quote, margin, 30_000, later).unwrap();
}

/// Re-audit H-1: cash is reserves minus outstanding debt, so scaling it by
/// admitted over current depth let liquidity added in the same slot count in
/// full against existing debt. The reference stays where it was until the
/// added depth is admitted. The slot's accrual runs first, as in every
/// instruction, so the deposit is not also held back as same-slot cash
/// (R3-LEV-02 is about repaid principal only).
#[test]
fn same_slot_liquidity_does_not_raise_the_leverage_reference() {
    let mut market = calibration_market(100_000, 1);
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    let mut borrower = crate::state::BorrowPosition::default();
    borrower.clear_liquidation_auction();
    market
        .deposit_collateral(&mut borrower, MarketAsset::Base, 50_000 * CALIBRATION_UNIT)
        .unwrap();
    market
        .borrow(&mut borrower, MarketAsset::Quote, 15_000 * CALIBRATION_UNIT, 0, 0)
        .unwrap();
    market.accrue_interest_to_slot(2).unwrap();
    let before = market.leverage_reference_depth(MarketAsset::Base).unwrap();
    let mut flashed = market.clone();
    add_flash_liquidity(&mut flashed, 10, 2);
    let after = flashed.leverage_reference_depth(MarketAsset::Base).unwrap();
    assert!(after <= before && before - after <= before / 10_000, "{before} -> {after}");
}

/// Nemesis R3-LEV-02: repaying public debt raises reserve cash and
/// re-borrowing it lowers it again. An opening between the two, in one
/// transaction or one slot, must not store the raised reference for the
/// position's life: principal repaid since the slot's first accrual comes off
/// the cash.
#[test]
fn a_same_slot_repayment_does_not_raise_the_stored_leverage_reference() {
    let mut market = calibration_market(100_000, 1);
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    let mut borrower = crate::state::BorrowPosition::default();
    borrower.clear_liquidation_auction();
    market
        .deposit_collateral(&mut borrower, MarketAsset::Base, 50_000 * CALIBRATION_UNIT)
        .unwrap();
    let borrowed = 15_000 * CALIBRATION_UNIT;
    market.borrow(&mut borrower, MarketAsset::Quote, borrowed, 0, 0).unwrap();
    let slot = 2;
    // Every instruction accrues first, which records the slot's cash.
    market.accrue_interest_to_slot(slot).unwrap();
    market.observe_current_risk(slot).unwrap();
    let margin = 4_000 * CALIBRATION_UNIT;

    let mut honest = market.clone();
    let honest_position = runtime_open(&mut honest, MarketAsset::Quote, margin, slot);

    let mut gamed = market.clone();
    let debt = u64::try_from(borrower.fixed_quote_debt(&gamed.debt).unwrap()).unwrap();
    let repayment = gamed.fixed_repayment_for_max(&borrower, MarketAsset::Quote, debt).unwrap();
    gamed.repay(&mut borrower, MarketAsset::Quote, repayment.cash_repaid).unwrap();
    gamed.accrue_interest_to_slot(slot).unwrap();
    gamed.observe_current_risk(slot).unwrap();
    let position = runtime_open(&mut gamed, MarketAsset::Quote, margin, slot);
    gamed.borrow(&mut borrower, MarketAsset::Quote, borrowed, 0, slot).unwrap();
    let (honest_reference, gamed_reference) = (
        honest_position.margin_terms.reference_collateral,
        position.margin_terms.reference_collateral,
    );
    assert!(gamed_reference <= honest_reference, "{gamed_reference} > {honest_reference}");
    assert!(
        position.margin_terms.maintenance_bps(position.collateral_amount).unwrap()
            >= honest_position
                .margin_terms
                .maintenance_bps(honest_position.collateral_amount)
                .unwrap()
    );
}

fn borrowed_calibration_market(amp: u64) -> Market {
    let mut market = calibration_market(100_000, amp);
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    let mut borrower = crate::state::BorrowPosition::default();
    borrower.clear_liquidation_auction();
    market
        .deposit_collateral(&mut borrower, MarketAsset::Base, 50_000 * CALIBRATION_UNIT)
        .unwrap();
    market
        .borrow(&mut borrower, MarketAsset::Quote, 10_000 * CALIBRATION_UNIT, 0, 0)
        .unwrap();
    market
}

/// Nemesis LEV-02: a curve shape change at unchanged reserves (a ramp step
/// or a parameter update) adds depth but no money. The recorded risk depths
/// rescale with it, so the leverage reference does not read the new depth as
/// unadmitted cash while the depth EMA catches up.
#[test]
fn a_deeper_curve_shape_does_not_shrink_the_leverage_reference() {
    let mut market = borrowed_calibration_market(2);
    let before = market.leverage_reference_depth(MarketAsset::Base).unwrap();
    let depth = |market: &Market| {
        let cache = market.amm.concentrated_curve_cache;
        cache.tail_liquidity + cache.concentrated_liquidity
    };
    let depth_before = depth(&market);
    let mut parameters = market.config.amm.concentrated_curve_parameters().unwrap();
    parameters.peak_amplification_nad *= 2;
    market.config.amm.set_concentrated_curve_parameters(parameters).unwrap();
    market.apply_concentrated_curve_parameter_update(2).unwrap();
    assert!(depth(&market) > depth_before + depth_before / 4, "the new shape must be deeper");
    let after = market.leverage_reference_depth(MarketAsset::Base).unwrap();
    assert!(after.abs_diff(before) <= before / 10_000, "{before} -> {after}");
    // The admission depth moved with the shape, not with new money.
    let ratio = |a: u128, b: u128| a * 1_000 / b;
    assert_eq!(
        ratio(market.risk.admission_curve_depth_nad, market.risk.curve_depth_ema_nad),
        1_000
    );
}

/// Nemesis LEV-02 on oracle markets: risk depths are recorded on the
/// oracle's recognized basis, so the current depth is measured on it too.
/// A recognized tail below the native one is not unadmitted money: the
/// reference matches the same market without an oracle.
#[test]
fn oracle_recognized_depth_is_not_unadmitted_cash() {
    let plain = borrowed_calibration_market(4);
    let expected = plain.leverage_reference_depth(MarketAsset::Base).unwrap();
    let mut market = plain.clone();
    market.oracle.policy = crate::state::OraclePolicy {
        lambda_bps: 2_500,
        adjustment_cap_nad: 2 * NAD,
        ..crate::state::OraclePolicy::default()
    };
    market.checkpoint_oracle_risk_depth(false).unwrap();
    // The recognized tail lags the native one, as after a native reshaping.
    market.oracle.recognized_tail_liquidity = market.amm.concentrated_curve_cache.tail_liquidity / 2;
    let cache = market.amm.concentrated_curve_cache;
    let recognized = market
        .recognized_oracle_depth(cache.tail_liquidity + cache.concentrated_liquidity)
        .unwrap();
    market.risk.observed_curve_depth_nad = recognized;
    market.risk.curve_depth_ema_nad = recognized;
    market.risk.admission_curve_depth_nad = recognized;
    let reference = market.leverage_reference_depth(MarketAsset::Base).unwrap();
    assert_eq!(reference, expected);
}

/// Nemesis N120-AMM-01: a shape change at unchanged reserves rescales the
/// oracle's recognized tail with the native one. A ramp to a deeper shape and
/// back leaves the whole depth recognized; before, the shallower return step
/// kept the deeper shape's smaller tail and lost recognized depth for good.
#[test]
fn an_oracle_market_keeps_its_recognized_depth_through_a_shape_change() {
    let mut market = borrowed_calibration_market(2);
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    market.oracle.policy = crate::state::OraclePolicy {
        lambda_bps: 2_500,
        adjustment_cap_nad: 2 * NAD,
        ..crate::state::OraclePolicy::default()
    };
    market.oracle.runtime = crate::state::RuntimePricing::bind(
        market.oracle.policy,
        crate::state::OracleObservation { price_e18: spot, ..crate::state::OracleObservation::default() },
    );
    market.checkpoint_oracle_risk_depth(false).unwrap();
    let native = |market: &Market| {
        let cache = market.amm.concentrated_curve_cache;
        cache.tail_liquidity + cache.concentrated_liquidity
    };
    let recognized = |market: &Market| market.recognized_oracle_depth(native(market)).unwrap();
    assert_eq!(recognized(&market), native(&market));
    let start = market.config.amm.concentrated_curve_parameters().unwrap();
    let tail_before = market.amm.concentrated_curve_cache.tail_liquidity;
    for (slot, peak_amplification_nad) in [(2, start.peak_amplification_nad * 2), (3, start.peak_amplification_nad)] {
        let mut parameters = start;
        parameters.peak_amplification_nad = peak_amplification_nad;
        market.config.amm.set_concentrated_curve_parameters(parameters).unwrap();
        market.apply_concentrated_curve_parameter_update(slot).unwrap();
        if slot == 2 {
            assert!(market.amm.concentrated_curve_cache.tail_liquidity < tail_before, "the deeper shape has a smaller tail");
        }
        assert_eq!(recognized(&market), native(&market), "slot {slot}");
    }
}

/// Re-audit H-1: the admitted closeout re-quotes the live curve scaled down
/// to the admitted depth. After a same-slot proportional addition it matches
/// the closeout of the pool without the addition, on CPMM and concentrated
/// curves alike, while the live quote still reads the added depth.
#[test]
fn admitted_closeout_after_a_flash_add_matches_the_pool_without_it() {
    let fee = LeverageCollateralFee::default();
    for amp in [1, 4, 10] {
        let mut market = calibration_market(100_000, amp);
        let position = runtime_open(&mut market, MarketAsset::Quote, 2_000 * CALIBRATION_UNIT, 2);
        let honest = market.leverage_admitted_closeout(&position, 2, 0, fee).unwrap();
        let mut flashed = market.clone();
        add_flash_liquidity(&mut flashed, 100, 2);
        let admitted = flashed.leverage_admitted_closeout(&position, 2, 0, fee).unwrap();
        let unwind_credit = fee.unwind_credit(position.collateral_amount).unwrap();
        let live = flashed
            .leverage_swap_output_at_time(position.collateral_asset().unwrap(), unwind_credit, 2, 0)
            .unwrap();
        assert!(live > honest, "amp {amp}: {live} vs {honest}");
        assert!(
            admitted.abs_diff(honest) <= honest / 10_000,
            "amp {amp}: {admitted} vs {honest}"
        );
    }
}

/// An opening's receipt reports the closeout its check used: at the admitted
/// depth, below the live quote while a flash addition is unadmitted. The
/// opening runs that one closeout quote, not a second live one.
#[test]
fn an_opening_reports_the_admitted_closeout_it_checked() {
    let fee = LeverageCollateralFee::default();
    let mut market = calibration_market(100_000, 4);
    add_flash_liquidity(&mut market, 100, 2);
    let (position, receipt) =
        open_at_multiplier(&mut market, MarketAsset::Quote, 2_000 * CALIBRATION_UNIT, 20_000, 2).unwrap();
    let admitted = market.leverage_admitted_closeout(&position, 2, 0, fee).unwrap();
    let unwind_credit = fee.unwind_credit(position.collateral_amount).unwrap();
    let live = market
        .leverage_swap_output_at_time(position.collateral_asset().unwrap(), unwind_credit, 2, 0)
        .unwrap();
    assert_eq!(receipt.closeout_value, admitted);
    assert!(admitted < live, "{admitted} vs {live}");
    assert_eq!(receipt.equity, admitted - receipt.debt_amount);
}
