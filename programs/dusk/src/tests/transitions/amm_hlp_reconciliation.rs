fn hlp_market() -> Market {
    initialize(Case {
        amp: 4,
        controller: true,
        hlp: true,
        debt_asset: MarketAsset::Quote,
        pieces: 1,
        path: 0,
        cushion: 200,
        withdrawal: 0,
    })
}

#[test]
fn native_hlp_first_deposit_prices_backing_before_receipt_mint() {
    for amp in [1, 4] {
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = initialize(Case {
                amp,
                controller: true,
                hlp: false,
                debt_asset: MarketAsset::Quote,
                pieces: 1,
                path: 0,
                cushion: 200,
                withdrawal: 0,
            });
            market.deposit_single_sided(asset, 10_000 * CALIBRATION_UNIT, 1).unwrap();
            let current_price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
            let cached_price = match asset {
                MarketAsset::Base => market.base_hlp_vault.cached_settlement_price_e18,
                MarketAsset::Quote => market.quote_hlp_vault.cached_settlement_price_e18,
            };
            assert_eq!(cached_price, current_price as u128, "amp={amp} asset={asset:?}");
            // No market move occurred. A second entry must not trip the
            // divergence check against a transient pre-mint curve price.
            market.deposit_single_sided(asset, CALIBRATION_UNIT, 1).unwrap();
            market.assert_market_invariants().unwrap();
        }
    }
}

/// Once a recenter bucket reaches its cap (the side's live LP reserve), a
/// swap's surcharge that does not fit is paid to LPs as fee income, and an
/// hLP deposit locks its whole bucket premium past the cap. Neither enters
/// one side's reserve, so neither moves the price.
#[test]
fn native_hlp_operations_past_a_full_bucket_keep_the_price() {
    let mut market = hlp_market();
    market.config.amm.swap_fee_collect_mode = crate::state::SWAP_FEE_COLLECT_QUOTE_ONLY;
    // Leave room under the aggregate fee cap for the divergence share.
    market.config.divergence_fee_share_cap_bps =
        crate::constants::MAX_PARAMETER_FEE_BPS - market.config.swap_fee_bps - market.config.volatility_fee_share_cap_bps;
    market.config.amm.divergence_fee_coefficient_nad = 10 * NAD;
    // Spot falls 1% below the center with the EMA following it. The empty
    // bucket cannot fund that move, so the next slot defers it and retains
    // dynamic surcharge.
    let center = market.amm.center_price_e18;
    market = sale(&market, MarketAsset::Base, 1_000 * CALIBRATION_UNIT, 2).unwrap().0;
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert!(spot < center - center / 100, "spot={spot} center={center}");
    market.amm.price_ema_e18 = spot;
    market.amm.last_trade_price_e18 = spot;
    market = sale(&market, MarketAsset::Base, 10 * CALIBRATION_UNIT, 3).unwrap().0;
    assert!(market.amm.deferred_controller_target.is_active());
    assert!(market.amm.retain_dynamic_surcharge);

    // Both buckets at their caps, as a reserve drop after funding can leave them.
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let reserves = &market.side(asset).reserves;
        let room = u64::try_from(reserves.live_reserve).unwrap() - reserves.protected_recenter_reserve;
        assert_eq!(market.credit_protected_recenter_reserve(asset, room).unwrap(), 0);
    }
    let full = market.clone();

    // Same slot, so the controller does not act on the full bucket first.
    // Selling base with quote-only fee collection takes the fee from the
    // output side, whose reserve the trade shrinks, so the surcharge overflows.
    let mut probe = full.clone();
    let quote = SwapRequest {
        current_slot: 3,
        current_unix_timestamp: (3 * crate::constants::TARGET_MS_PER_SLOT / 1_000) as i64,
        asset_in: MarketAsset::Base,
        reserve_credit: 10 * CALIBRATION_UNIT,
        protocol_fee_bps: 0,
    }
    .prepare(&mut probe)
    .unwrap()
    .quote;
    assert_eq!(quote.fee.fee_asset, MarketAsset::Quote.code());
    assert!(quote.fee.dynamic_surcharge_debit > 0);
    assert_eq!(quote.fee.retained_surcharge, 0);
    assert_eq!(quote.fee.distributed_surcharge_debit, quote.fee.dynamic_surcharge_debit);
    let (swapped, _) = sale(&full, MarketAsset::Base, 10 * CALIBRATION_UNIT, 3).unwrap();
    swapped.assert_market_invariants().unwrap();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        assert_eq!(
            swapped.side(asset).reserves.protected_recenter_reserve,
            full.side(asset).reserves.protected_recenter_reserve
        );
    }
    let spot = full.current_concentrated_spot_price_e18().unwrap().unwrap();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut deposited = full.clone();
        deposited.deposit_single_sided(asset, 100 * CALIBRATION_UNIT, 3).unwrap();
        deposited.finalize_amm_transition_and_observe_risk(3).unwrap();
        deposited.assert_market_invariants().unwrap();
        assert!(
            deposited.side(asset).reserves.protected_recenter_reserve
                > full.side(asset).reserves.protected_recenter_reserve
        );
        // The hedge the deposit installs rounds at the nad scale (2.4e-10 of
        // spot here); a premium credited to one side moved spot by percents.
        let after = deposited.current_concentrated_spot_price_e18().unwrap().unwrap();
        assert!(after.abs_diff(spot) <= spot / 1_000_000_000, "{asset:?}: {spot} -> {after}");
    }
}

fn fund_recenter(market: &mut Market) {
    // The controller follows the EMA only toward executable spot, so a sale
    // first moves spot below the center, toward the EMA set below.
    let center = market.amm.center_price_e18;
    *market = sale(market, MarketAsset::Base, 1_000 * CALIBRATION_UNIT, 2).unwrap().0;
    assert!(market.current_concentrated_spot_price_e18().unwrap().unwrap() < center - center / 200);
    market
        .credit_protected_recenter_reserve(MarketAsset::Base, 1_000 * CALIBRATION_UNIT)
        .unwrap();
    market
        .credit_protected_recenter_reserve(MarketAsset::Quote, 2_000 * CALIBRATION_UNIT)
        .unwrap();
    market.amm.price_ema_e18 = PRICE_SCALE * 9 / 10;
    // The sale's slot already made its one controller decision, so
    // the funded move lands in the next slot.
    assert!(market.advance_one_amm_controller_target(3).unwrap());
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, 0);
}

#[test]
fn native_hlp_swap_after_funded_recenter() {
    let mut market = hlp_market();
    fund_recenter(&mut market);
    // Before the fix the quote inferred hLP debt from changed claims (10,333
    // / 10,667 tokens against 10,000 recorded). It must read the ledger.
    let state = market.integrated_curve_state_nad().unwrap();
    let base_debt =
        Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad).unwrap();
    let quote_debt =
        Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad).unwrap();
    assert_eq!(
        state.base_hlp_quote_debt,
        market.normalize_amount(base_debt, market.quote_side.asset_decimals).unwrap()
    );
    assert_eq!(
        state.quote_hlp_base_debt,
        market.normalize_amount(quote_debt, market.base_side.asset_decimals).unwrap()
    );
    // The funding proof and committed cache must use the point which will
    // actually be quoted, including hLP's share of the deployed inventory.
    assert_eq!(
        market.amm.concentrated_curve_cache,
        crate::transitions::amm::prepare_concentrated_cache_at_point(
            state.ordinary_base,
            state.ordinary_quote,
            market.current_curve_center_price_e18().unwrap(),
            market.config.amm.concentrated_curve_parameters().unwrap(),
        )
        .unwrap()
    );
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let (after, output) = sale(&market, asset, 100 * CALIBRATION_UNIT, 2).unwrap();
        assert!(output > 0);
        after.assert_market_invariants().unwrap();
    }
}

#[test]
fn native_hlp_start_and_settlement_conserve_recorded_debt_and_funding() {
    for mutation in 0..3 {
        for funding in [false, true] {
            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                let mut market = hlp_market();
                match mutation {
                    0 => fund_recenter(&mut market),
                    1 => {
                        market.remove_liquidity(market.base_side.shares.srlp_supply / 4).unwrap();
                        market.finalize_amm_transition_and_observe_risk(2).unwrap();
                    }
                    _ => {
                        market
                            .credit_protected_recenter_reserve(MarketAsset::Quote, 2_000 * CALIBRATION_UNIT)
                            .unwrap();
                        market.release_protected_recenter_reserves().unwrap();
                        market.finalize_amm_transition_and_observe_risk(2).unwrap();
                    }
                }
                if funding {
                    market.debt.base_borrow_index_nad = 17 * NAD as u128 / 16;
                    market.debt.quote_borrow_index_nad = 33 * NAD as u128 / 32;
                    market.finalize_amm_transition_and_observe_risk(2).unwrap();
                }
                no_accrual(&mut market, 2);
                let mut prepared = SwapRequest {
                    current_slot: 2,
                    current_unix_timestamp: 0,
                    asset_in: asset,
                    reserve_credit: 100 * CALIBRATION_UNIT,
                    protocol_fee_bps: 0,
                }
                .prepare(&mut market)
                .unwrap();
                let state = market.integrated_curve_state_nad().unwrap();
                let reserves = market.curve_reserves_nad().unwrap();
                assert_eq!(
                    state.book_ordinary().unwrap().0 + state.base_hlp_equity + state.quote_hlp_base_debt,
                    reserves.base
                );
                assert_eq!(
                    state.book_ordinary().unwrap().1 + state.quote_hlp_equity + state.base_hlp_quote_debt,
                    reserves.quote
                );
                let base_debt =
                    Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad)
                        .unwrap();
                let quote_debt =
                    Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad)
                        .unwrap();
                assert_eq!(
                    state.base_hlp_quote_debt,
                    market.normalize_amount(base_debt, 3).unwrap()
                );
                assert_eq!(
                    state.quote_hlp_base_debt,
                    market.normalize_amount(quote_debt, 3).unwrap()
                );
                let base_interest = base_debt as u64 - market.base_hlp_vault.debt_principal;
                let quote_interest = quote_debt as u64 - market.quote_hlp_vault.debt_principal;
                let before = market.clone();
                let quote = prepared.quote;
                let finalized = prepared
                    .finalize_state(&mut market, 2, 0, ProtocolAuctionSplit::default())
                    .unwrap();
                assert_eq!(finalized.base_rebalance.interest_paid, base_interest);
                assert_eq!(finalized.quote_rebalance.interest_paid, quote_interest);
                // Physical cash moves once for trader input/output, fee
                // compounding and the protocol share of each hLP's funding
                // payment; paid funding stays in reserve cash. Refinancing
                // synthetic debt cannot manufacture spendable tokens.
                for side in [MarketAsset::Base, MarketAsset::Quote] {
                    let protocol = if side == MarketAsset::Base {
                        finalized.quote_rebalance.protocol_paid
                    } else {
                        finalized.base_rebalance.protocol_paid
                    };
                    let expected = before.side(side).reserves.cash_reserve as i128
                        + if side == asset {
                            quote.fee.amount_in_for_quote as i128
                        } else {
                            -(quote.gross_amount_out as i128)
                        }
                        + if side.code() == quote.fee.fee_asset {
                            quote.fee.compounded_fee_debit as i128
                        } else {
                            0
                        }
                        - protocol as i128;
                    assert_eq!(market.side(side).reserves.cash_reserve as i128, expected);
                }
                market.assert_market_invariants().unwrap();
                assert_eq!(market.base_hlp_vault.residual_exposure, 0);
                assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
            }
        }
    }
}

#[test]
fn native_hlp_still_rejects_unexplained_reserve_changes() {
    let mut market = hlp_market();
    fund_recenter(&mut market);
    no_accrual(&mut market, 2);
    let mut prepared = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 100 * CALIBRATION_UNIT,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    market.base_side.reserves.live_reserve += 4;
    let error = prepared
        .finalize_state(&mut market, 2, 0, ProtocolAuctionSplit::default())
        .unwrap_err();
    assert_eq!(error, error!(ErrorCode::BrokenInvariant));
}
