use super::*;
use crate::{
    constants::{DEFAULT_BORROW_APR_NAD, MARKET_LAYOUT_VERSION, MIN_HALF_LIFE_MS, PRICE_SCALE},
    state::{AmmConfig, Debt, MarketAsset, MarketConfig, MarketSide, ReserveShares, Reserves},
    transitions::amm::ConcentratedCurveParameters,
};

mod spot_maturity {
    include!("spot_maturity.rs");
}

mod spot_depth {
    include!("hlp_spot_depth.rs");
}

fn concentrated_config() -> AmmConfig {
    AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        adjustment_step_nad: NAD / 1_000,
        ..AmmConfig::default()
    }
}

#[test]
fn price_emas_follow_one_half_life_across_refresh_schedules() {
    let half_life_ms = 300_000;
    let end_slot = 1 + half_life_ms / TARGET_MS_PER_SLOT;
    let config = MarketConfig {
        ema_half_life_ms: half_life_ms,
        directional_ema_half_life_ms: half_life_ms,
        amm: AmmConfig {
            center_ema_half_life_ms: half_life_ms,
            ..concentrated_config()
        },
        ..MarketConfig::default()
    };
    // Prices of a few millionths of a quote per base: whole-nad prices could
    // not move between them. Each EMA covers half its gap in one half-life,
    // on both sides of its observation and on every refresh schedule.
    let nad = u128::from(NAD);
    let nearest_nad = |price: u128| (price + nad / 2) / nad;
    for (base_start, base_spot, quote_start, quote_spot) in [
        (9_400 * nad, 10_000 * nad, 5_600 * nad, 5_200 * nad),
        (10_000 * nad, 9_400 * nad, 5_200 * nad, 5_600 * nad),
    ] {
        let initial = Risk::default().refreshed(base_start, quote_start, 1, &config, 1).unwrap();
        let risk = initial.refreshed(base_spot, quote_spot, 1, &config, 1).unwrap();
        assert_eq!(risk.base_price_ema_e18, base_start);
        assert_eq!(risk.quote_price_ema_e18, quote_start);
        let mut amm = AmmState::initialize(&config.amm, base_start, 1, 1).unwrap();
        amm.last_trade_price_e18 = base_spot;

        for stride in [1, end_slot - 1] {
            let mut risk = risk;
            let mut amm = amm;
            for slot in (1 + stride..=end_slot).step_by(stride as usize) {
                risk = risk.refreshed(base_spot, quote_spot, 1, &config, slot).unwrap();
                amm.observe_slot_from_validated_config(&config.amm, slot).unwrap();
                if slot == 2 {
                    // One slot moves each EMA by less than a nad.
                    assert_ne!(risk.base_price_ema_e18, base_start);
                    assert_eq!(nearest_nad(risk.base_price_ema_e18), base_start / nad);
                    assert_ne!(amm.price_ema_e18, base_start);
                    // An account round trip carries the whole state to the next slot.
                    risk = Risk::try_from_slice(&risk.try_to_vec().unwrap()).unwrap();
                    amm = AmmState::try_from_slice(&amm.try_to_vec().unwrap()).unwrap();
                }
            }
            assert_eq!(nearest_nad(risk.base_price_ema_e18), 9_700);
            assert_eq!(nearest_nad(risk.quote_price_ema_e18), 5_400);
            assert_eq!(nearest_nad(amm.price_ema_e18), 9_700);
            assert_eq!(
                risk.directional_base_price_ema_e18,
                base_spot.min(risk.directional_base_price_ema_e18)
            );
            assert_eq!(nearest_nad(risk.directional_base_price_ema_e18), (base_spot / nad).min(9_700));
            assert_eq!(nearest_nad(risk.directional_quote_price_ema_e18), (quote_spot / nad).min(5_400));
        }
    }
}

#[test]
fn directional_price_cap_takes_the_current_spot_exactly() {
    let nad = u128::from(NAD);
    let risk = Risk {
        base_price_ema_e18: 10_000 * nad + 42,
        directional_base_price_ema_e18: 10_000 * nad + 42,
        cached_spot_base_price_e18: 10_000 * nad,
        last_snapshot_slot: 7,
        ..Risk::default()
    };
    let refreshed = risk.refreshed(10_000 * nad, PRICE_SCALE, 1, &MarketConfig::default(), 7).unwrap();
    assert_eq!(refreshed.directional_base_price_ema_e18, 10_000 * nad);
    assert_eq!(refreshed.base_price_ema_e18, 10_000 * nad + 42);
}

#[test]
fn adverse_fresh_price_snaps_the_directional_mark_on_the_first_refresh() {
    // An oracle revision bound in this instruction lowers the current price
    // below the cached spot; the borrow that follows must see the lower mark.
    let nad = u128::from(NAD);
    let risk = Risk {
        base_price_ema_e18: 10_000 * nad,
        quote_price_ema_e18: PRICE_SCALE,
        directional_base_price_ema_e18: 10_000 * nad,
        directional_quote_price_ema_e18: PRICE_SCALE,
        cached_spot_base_price_e18: 10_000 * nad,
        cached_spot_quote_price_e18: PRICE_SCALE,
        observed_curve_depth_nad: 1,
        last_snapshot_slot: 7,
        ..Risk::default()
    };
    let config = MarketConfig::default();
    for slot in [7, 8] {
        let refreshed = risk.refreshed(8_000 * nad, PRICE_SCALE / 2, 1, &config, slot).unwrap();
        assert_eq!(refreshed.directional_base_price_ema_e18, 8_000 * nad);
        assert_eq!(refreshed.directional_quote_price_ema_e18, PRICE_SCALE / 2);
        assert_eq!(
            (refreshed.cached_spot_base_price_e18, refreshed.cached_spot_quote_price_e18),
            (8_000 * nad, PRICE_SCALE / 2)
        );
    }
    // Idle time before a favorable observation cannot count toward its recovery.
    let up = risk.refreshed(12_000 * nad, 2 * PRICE_SCALE, 1, &config, 100_007).unwrap();
    assert_eq!(up.directional_base_price_ema_e18, 10_000 * nad);
    assert_eq!(up.directional_quote_price_ema_e18, PRICE_SCALE);
}

fn market_with_liquidity(config: AmmConfig) -> Market {
    let reserve = 1_000_000 * NAD;
    Market {
        tranches: Default::default(),
        junior_exit_config: Default::default(),
        junior_mint: Pubkey::default(),
        version: MARKET_LAYOUT_VERSION,
        base_side: Box::new(MarketSide {
            asset_decimals: 9,
            reserves: Reserves {
                live_reserve: u128::from(reserve),
                cash_reserve: reserve,
                ..Reserves::default()
            },
            shares: ReserveShares {
                srlp_supply: reserve,
                forfeited_srlp_supply: 0,
            },
            ..MarketSide::default()
        }),
        quote_side: Box::new(MarketSide {
            asset_decimals: 9,
            reserves: Reserves {
                live_reserve: u128::from(reserve),
                cash_reserve: reserve,
                ..Reserves::default()
            },
            shares: ReserveShares {
                srlp_supply: reserve,
                forfeited_srlp_supply: 0,
            },
            ..MarketSide::default()
        }),
        config: MarketConfig {
            divergence_fee_share_cap_bps: 2_000,
            volatility_fee_share_cap_bps: 2_000,
            amm: config,
            ..MarketConfig::default()
        },
        debt: Debt {
            base_borrow_index_nad: NAD as u128,
            quote_borrow_index_nad: NAD as u128,
            base_borrow_apr_nad: DEFAULT_BORROW_APR_NAD,
            quote_borrow_apr_nad: DEFAULT_BORROW_APR_NAD,
            ..Debt::default()
        },
        ..Market::current_layout()
    }
}

#[test]
fn distressed_hlp_does_not_block_spot_swap() {
    use crate::transitions::amm::SwapRequest;

    let mut market = market_with_liquidity(AmmConfig::default());
    market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
    market.debt.quote_borrow_index_nad = 3 * NAD as u128;
    let prices = crate::transitions::liquidity::current_hlp_curve_prices(&market).unwrap();
    let (base_nav, _) = crate::transitions::liquidity::current_hlp_signed_navs_with_prices(&market, prices).unwrap();
    assert!(base_nav < 0);

    let before_shares = market.base_hlp_vault.srlp_shares;
    let before_debt_shares = market.base_hlp_vault.debt_shares;
    let before_principal = market.base_hlp_vault.debt_principal;
    let mut prepared = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote,
        reserve_credit: 1_000 * NAD,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    assert!(prepared.quote.amount_out > 0);
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    assert!(market.assert_hlp_entry_available(MarketAsset::Base).is_err());
    assert!(market.deposit_single_sided(MarketAsset::Base, NAD, 1).is_err());
    let credit = crate::transitions::LeverageSwapFeeCredit::from_total_actual_credit(
        &prepared.leverage_quote(),
        prepared.quote.fee.claimable_fee_debit,
    )
    .unwrap();
    prepared
        .apply(
            &mut market,
            crate::transitions::liquidity::SwapCashPolicy::Spot,
            credit,
            2,
            0,
            crate::state::ProtocolAuctionSplit::default(),
            None,
        )
        .unwrap();
    assert_eq!(market.base_hlp_vault.srlp_shares, before_shares);
    assert_eq!(market.base_hlp_vault.debt_shares, before_debt_shares);
    assert_eq!(market.base_hlp_vault.debt_principal, before_principal);
    market.assert_market_invariants().unwrap();
}

/// A market created before the fee-token setting, fee compounding and the
/// daily borrow limit were removed still stores their values in the reserved
/// bytes. Nothing reads them: it trades exactly as a market storing zeros.
#[test]
fn reserved_bytes_left_by_removed_settings_change_nothing() {
    use crate::transitions::amm::SwapRequest;

    let swap = |market: &mut Market, asset_in: MarketAsset| {
        let mut prepared = SwapRequest {
            current_slot: 2,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: 1_000 * NAD,
            protocol_fee_bps: 2_000,
        }
        .prepare(market)
        .unwrap();
        let credit = crate::transitions::LeverageSwapFeeCredit::from_total_actual_credit(
            &prepared.leverage_quote(),
            prepared.quote.fee.claimable_fee_debit,
        )
        .unwrap();
        let amount_out = prepared.quote.amount_out;
        prepared
            .apply(
                market,
                crate::transitions::liquidity::SwapCashPolicy::Spot,
                credit,
                2,
                2_000,
                crate::state::ProtocolAuctionSplit::default(),
                None,
            )
            .unwrap();
        amount_out
    };
    let concentrated = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        ..AmmConfig::default()
    };
    for config in [AmmConfig::default(), concentrated] {
        let mut clean = market_with_liquidity(config);
        let mut stored = clean.clone();
        // As META/USDC stores them: input-asset fees, 25% compounding, a 30%
        // daily borrow limit, a used quote bucket and a junior carry.
        stored.config.amm.reserved = [0, 0xC4, 0x09];
        stored.config.reserved = 3_000_u16.to_le_bytes();
        stored.quote_side.reserved = [8_297_137, 1, 2];
        stored.tranches.reserved = 14_979_065_451_552_570_544;
        for asset_in in [MarketAsset::Quote, MarketAsset::Base] {
            assert_eq!(swap(&mut stored, asset_in), swap(&mut clean, asset_in));
        }
        assert_eq!(stored.config.amm.reserved, [0, 0xC4, 0x09]);
        assert_eq!(stored.config.reserved, 3_000_u16.to_le_bytes());
        stored.config.amm.reserved = [0; 3];
        stored.config.reserved = [0; 2];
        stored.quote_side.reserved = [0; 3];
        stored.tranches.reserved = 0;
        assert_eq!(stored.try_to_vec().unwrap(), clean.try_to_vec().unwrap());
    }
}

#[test]
fn frozen_hlp_keeps_opposite_hedge_and_cannot_reset_the_swap_price() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    for config in [AmmConfig::default(), concentrated_config()] {
        let mut market = market_with_liquidity(config);
        market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
        market.deposit_single_sided(MarketAsset::Quote, 20_000 * NAD, 1).unwrap();
        market.debt.quote_borrow_index_nad = 3 * NAD as u128;
        market.prepare_amm_for_swap(2).unwrap();
        let initial_price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        let frozen_shares = market.base_hlp_vault.srlp_shares;
        let frozen_debt_shares = market.base_hlp_vault.debt_shares;
        let frozen_principal = market.base_hlp_vault.debt_principal;
        market.freeze_negative_hlp_vaults().unwrap();
        assert_eq!(market.amm.frozen_hlp_mask, 1);
        assert_eq!(market.current_concentrated_spot_price_e18().unwrap().unwrap(), initial_price);

        let mut forward = SwapRequest {
            current_slot: 2,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Quote,
            reserve_credit: 1_000 * NAD,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market)
        .unwrap();
        let base_out = forward.quote.amount_out;
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
            &forward.leverage_quote(),
            forward.quote.fee.claimable_fee_debit,
        )
        .unwrap();
        forward
            .apply(&mut market, SwapCashPolicy::Spot, credit, 2, 0, ProtocolAuctionSplit::default(), None)
            .unwrap();
        assert_eq!(market.base_hlp_vault.srlp_shares, frozen_shares);
        assert_eq!(market.base_hlp_vault.debt_shares, frozen_debt_shares);
        assert_eq!(market.base_hlp_vault.debt_principal, frozen_principal);
        let healthy_claim = (u128::from(market.base_side.reserves.live_reserve)
            * u128::from(market.quote_hlp_vault.srlp_shares)
            / u128::from(market.base_side.shares.srlp_supply)) as u64;
        let healthy_debt = Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad)
            .unwrap();
        assert!(healthy_debt.abs_diff(u128::from(healthy_claim)) <= 1);

        // Funding interest keeps accruing on the frozen liability. It must
        // neither change executable price nor turn that debt into swap cash.
        let price_before_interest = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        market.debt.quote_borrow_index_nad = 31 * NAD as u128 / 10;
        assert_eq!(market.current_concentrated_spot_price_e18().unwrap().unwrap(), price_before_interest);

        let mut reverse = SwapRequest {
            current_slot: 3,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Base,
            reserve_credit: base_out,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market)
        .unwrap();
        let quote_out = reverse.quote.amount_out;
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
            &reverse.leverage_quote(),
            reverse.quote.fee.claimable_fee_debit,
        )
        .unwrap();
        reverse
            .apply(&mut market, SwapCashPolicy::Spot, credit, 3, 0, ProtocolAuctionSplit::default(), None)
            .unwrap();
        assert!(quote_out <= 1_000 * NAD, "round-trip profit: {quote_out}");
        assert_eq!(market.amm.frozen_hlp_mask, 1);
        market.assert_market_invariants().unwrap();
        let mut liquidity = market.clone();
        let added = liquidity.deposit_single_sided(MarketAsset::Quote, 1_000 * NAD, 1).unwrap();
        let exited = liquidity.withdraw_single_sided(MarketAsset::Quote, added.hlp_amount).unwrap();
        assert!(exited.target_amount_out > 0);
        assert_eq!(liquidity.amm.frozen_hlp_mask, 1);
        assert!(liquidity.add_liquidity(1_000 * NAD, 1_000 * NAD).is_err());
        let ordinary = liquidity.base_side.shares.srlp_supply
            - MIN_LIQUIDITY
            - liquidity.base_hlp_vault.srlp_shares
            - liquidity.quote_hlp_vault.srlp_shares;
        liquidity.remove_liquidity(ordinary / 100).unwrap();
        liquidity.assert_market_invariants().unwrap();
    }
}

#[test]
fn frozen_hlp_terminal_close_restores_ordinary_swaps() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    let mut market = market_with_liquidity(AmmConfig::default());
    market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
    market.deposit_single_sided(MarketAsset::Quote, 20_000 * NAD, 1).unwrap();
    market.debt.quote_borrow_index_nad = 3 * NAD as u128;
    market.recognize_interest(MarketAsset::Quote).unwrap();
    market.risk.base_price_ema_e18 = PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE;
    market.prepare_amm_for_swap(2).unwrap();
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    let plan = market.prepare_terminal_hlp_waterfall(MarketAsset::Base, 2, 0, 0).unwrap();
    let receipt = plan.consume(&mut market, u64::MAX).unwrap();
    assert!(receipt.debt_closed > 0);
    assert_eq!(market.base_hlp_vault.srlp_shares, 0);
    assert_eq!(market.amm.frozen_hlp_mask, 0);
    let closed_receipts = market.base_hlp_vault.hlp_supply;
    assert!(closed_receipts > 0);
    let exit = market.withdraw_single_sided(MarketAsset::Base, closed_receipts).unwrap();
    assert_eq!(exit.target_amount_out, 0);
    assert_eq!(exit.hlp_supply, 0);
    market.assert_market_invariants().unwrap();
    let mut prepared = SwapRequest { current_slot: 3, current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote, reserve_credit: 1_000 * NAD, protocol_fee_bps: 0 }
        .prepare(&mut market).unwrap();
    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&prepared.leverage_quote(),
        prepared.quote.fee.claimable_fee_debit).unwrap();
    prepared.apply(&mut market, SwapCashPolicy::Spot, credit, 3, 0,
        ProtocolAuctionSplit::default(), None).unwrap();
    market.assert_market_invariants().unwrap();
}

#[test]
fn spot_only_hlp_deficit_cannot_write_off_the_vault() {
    use crate::transitions::LeverageCollateralFee;

    let mut market = market_with_liquidity(AmmConfig::default());
    market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
    market.debt.quote_borrow_index_nad = 3 * NAD as u128;
    market.risk.base_price_ema_e18 = 3 * PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE / 3;
    market.prepare_amm_for_swap(2).unwrap();
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    let fee = LeverageCollateralFee::default();
    assert!(market.prepare_terminal_hlp_waterfall(MarketAsset::Base, 2, 0, 0).is_err());
    assert!(market.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_err());
}

#[test]
fn closing_one_of_two_frozen_hlp_vaults_keeps_the_other_isolated() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    let mut market = market_with_liquidity(AmmConfig::default());
    market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
    market.deposit_single_sided(MarketAsset::Quote, 20_000 * NAD, 1).unwrap();
    market.debt.quote_borrow_index_nad = 3 * NAD as u128;
    market.debt.base_borrow_index_nad = 3 * NAD as u128;
    market.recognize_interest(MarketAsset::Base).unwrap();
    market.recognize_interest(MarketAsset::Quote).unwrap();
    market.risk.base_price_ema_e18 = PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE;
    market.prepare_amm_for_swap(2).unwrap();
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 3);
    let quote_shares = market.quote_hlp_vault.srlp_shares;
    let quote_debt = market.quote_hlp_vault.debt_shares;
    let plan = market.prepare_terminal_hlp_waterfall(MarketAsset::Base, 2, 0, 0).unwrap();
    plan.consume(&mut market, u64::MAX).unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 2);
    assert_eq!(market.quote_hlp_vault.srlp_shares, quote_shares);
    assert_eq!(market.quote_hlp_vault.debt_shares, quote_debt);
    let mut prepared = SwapRequest { current_slot: 3, current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote, reserve_credit: 1_000 * NAD, protocol_fee_bps: 0 }
        .prepare(&mut market).unwrap();
    assert!(prepared.quote.amount_out > 0);
    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&prepared.leverage_quote(),
        prepared.quote.fee.claimable_fee_debit).unwrap();
    prepared.apply(&mut market, SwapCashPolicy::Spot, credit, 3, 0,
        ProtocolAuctionSplit::default(), None).unwrap();
    assert_eq!(market.quote_hlp_vault.srlp_shares, quote_shares);
    assert_eq!(market.quote_hlp_vault.debt_shares, quote_debt);
    market.assert_market_invariants().unwrap();
}

/// A frozen vault is priced as a fixed carve-out, while its srLP claims a part of
/// the reserves that moves with the price. Liquidity added at a pushed price and
/// removed after the way back would take the difference, so a frozen vault stops
/// deposits. An exit stays open and leaves the executable price unchanged; made
/// at a pushed price, it leaves the difference to the LPs who stay.
#[test]
fn a_frozen_vault_stops_srlp_deposits_and_never_an_exit() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    fn swap(market: &mut Market, asset_in: MarketAsset, reserve_credit: u64, slot: u64) {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit,
            protocol_fee_bps: 0,
        }
        .prepare(market)
        .unwrap();
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
            &prepared.leverage_quote(),
            prepared.quote.fee.claimable_fee_debit,
        )
        .unwrap();
        prepared
            .apply(market, SwapCashPolicy::Spot, credit, slot, 0, ProtocolAuctionSplit::default(), None)
            .unwrap();
    }
    let spot = |market: &Market| market.current_concentrated_spot_price_e18().unwrap().unwrap();

    for config in [AmmConfig::default(), concentrated_config()] {
        for frozen_mask in [0_u8, 1, 3] {
            let mut market = market_with_liquidity(config);
            market.deposit_single_sided(MarketAsset::Base, 500_000 * NAD, 1).unwrap();
            if frozen_mask == 3 {
                market.deposit_single_sided(MarketAsset::Quote, 500_000 * NAD, 1).unwrap();
            }
            market.prepare_amm_for_swap(2).unwrap();
            if frozen_mask != 0 {
                market.debt.quote_borrow_index_nad = 3 * NAD as u128;
                if frozen_mask == 3 {
                    market.debt.base_borrow_index_nad = 3 * NAD as u128;
                }
                market.freeze_negative_hlp_vaults().unwrap();
            }
            assert_eq!(market.amm.frozen_hlp_mask, frozen_mask);
            // Move the price after the freeze, so each frozen carve-out no
            // longer equals the vault's pro-rata claim.
            swap(&mut market, MarketAsset::Quote, 20_000 * NAD, 2);
            let price = spot(&market);
            assert!(price.abs_diff(market.amm.center_price_e18) > PRICE_SCALE / 200);
            let ordinary = market.base_side.shares.srlp_supply
                - market.base_hlp_vault.srlp_shares
                - market.quote_hlp_vault.srlp_shares;

            let mut added = market.clone();
            let deposit = |asset| market.curve_reserve(asset).unwrap() * 9;
            let (base, quote) = (deposit(MarketAsset::Base), deposit(MarketAsset::Quote));
            assert_eq!(market.preview_add_liquidity(base, quote).is_ok(), frozen_mask == 0);
            assert_eq!(added.add_liquidity(base, quote).is_ok(), frozen_mask == 0);
            added.finalize_amm_transition_and_observe_risk(2).unwrap();

            let mut removed = market.clone();
            removed.remove_liquidity(ordinary * 9 / 10).unwrap();
            removed.finalize_amm_transition_and_observe_risk(2).unwrap();

            // Point coordinates are ~1e15 NAD units and every rescale term
            // rounds by under one unit, moving spot by under about 1e-15 of
            // itself: about a thousand units at PRICE_SCALE, far below the
            // one-nad (1e-9) tolerance. The unscaled carve-out moved spot by
            // 3e15 to 2e17 units here.
            for (moved, label) in [(&added, "add 9x"), (&removed, "remove 90%")] {
                assert!(
                    spot(moved).abs_diff(price) <= u128::from(NAD),
                    "{label}, mask {frozen_mask}: spot {} -> {}",
                    price,
                    spot(moved)
                );
                moved.assert_market_invariants().unwrap();
            }
            assert_eq!(added.amm.frozen_hlp_mask, frozen_mask);
            assert_eq!(removed.amm.frozen_hlp_mask, frozen_mask);

            // An LP who leaves at a price pushed far off, before the way back,
            // takes nothing from those who stay.
            let per_share = |market: &Market| {
                let value = Price::value_at(
                    u128::from(market.curve_reserve(MarketAsset::Base).unwrap()),
                    price,
                    Rounding::Down,
                )
                .unwrap()
                    + u128::from(market.curve_reserve(MarketAsset::Quote).unwrap());
                value as f64 / market.base_side.shares.srlp_supply as f64
            };
            let had = per_share(&market);
            for push in [MarketAsset::Base, MarketAsset::Quote] {
                let mut left = market.clone();
                swap(&mut left, push, market.curve_reserve(push).unwrap() / 2, 2);
                left.remove_liquidity(ordinary / 5).unwrap();
                left.finalize_amm_transition_and_observe_risk(2).unwrap();
                let back = push.opposite();
                let (mut low, mut high) = (0, left.curve_reserve(back).unwrap() * 40);
                while high - low > 1 {
                    let amount = low + (high - low) / 2;
                    let mut trial = left.clone();
                    swap(&mut trial, back, amount.max(NAD), 2);
                    let past = if back == MarketAsset::Quote { spot(&trial) > price } else { spot(&trial) < price };
                    if past { high = amount } else { low = amount }
                }
                swap(&mut left, back, low, 2);
                assert!(spot(&left).abs_diff(price) <= price / 1_000_000);
                assert!(per_share(&left) >= had * (1.0 - 1e-6),
                    "mask {frozen_mask} push {push:?}: {had} -> {}", per_share(&left));
            }
        }
    }
}

#[test]
fn first_liquidity_initializes_center_without_an_oracle() {
    let mut market = market_with_liquidity(concentrated_config());
    assert!(market.ensure_amm_initialized(10).unwrap());
    assert_eq!(market.amm.center_price_e18, PRICE_SCALE);
    assert_eq!(market.amm.price_ema_e18, PRICE_SCALE);
    assert_eq!(
        market.amm.concentrated_curve_cache.parameters(),
        market.config.amm.concentrated_curve_parameters().unwrap()
    );
    assert_eq!(market.amm.spendable_protected_profit_nad(), 0);
}

#[test]
fn final_user_withdrawal_allows_the_amm_to_reinitialize() {
    let mut market = market_with_liquidity(concentrated_config());
    market.ensure_amm_initialized(10).unwrap();
    let user_shares = market.base_side.shares.srlp_supply - MIN_LIQUIDITY;
    market.remove_liquidity(user_shares).unwrap();
    market.finalize_amm_transition_and_observe_risk(11).unwrap();
    assert!(!market.amm.initialized);

    market.add_liquidity(100_000 * NAD, 100_000 * NAD).unwrap();
    market.finalize_amm_transition_and_observe_risk(12).unwrap();
    assert!(market.amm.initialized);
    assert!(market.current_concentrated_spot_price_e18().unwrap().is_some());
}

#[test]
fn concentrated_curve_initializes_and_quotes_the_integrated_ordinary_tranche() {
    let mut config = AmmConfig::default();
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    let mut market = market_with_liquidity(config);
    market.ensure_amm_initialized(10).unwrap();
    assert_eq!(
        market.amm.concentrated_curve_cache.parameters(),
        market.config.amm.concentrated_curve_parameters().unwrap()
    );

    let quote = market
        .quote_integrated_concentrated_exact_in_nad(10_000 * NAD as u128, 100 * NAD as u128, MarketAsset::Base)
        .unwrap()
        .unwrap();
    assert_eq!(quote.amount_in_after_fee, 9_900 * NAD as u128);
    assert_eq!(quote.executable.curve.boundary_crossings, 0);
    assert!(quote.executable.amount_out > 0);

    let pre_state = market.dynamic_fee_pre_state(10).unwrap();
    let preliminary = market
        .preliminary_swap_inputs_for_state(MarketAsset::Base, 10_000 * NAD, 10, pre_state)
        .unwrap();
    let fee_quote = market
        .quote_concentrated_integrated_with_fee(MarketAsset::Base, 10_000 * NAD, preliminary, 0)
        .unwrap()
        .unwrap();
    assert_eq!(
        fee_quote.fee.total_fee_debit + fee_quote.fee.amount_in_for_quote,
        fee_quote.fee.reserve_credit
    );
    // Payouts are whole token atoms: the floor of the curve's internal output.
    assert_eq!(
        fee_quote.amount_out,
        market
            .denormalize_amount_floor(fee_quote.integrated.executable.amount_out, market.quote_side.asset_decimals)
            .unwrap()
    );
}

fn controller_config(adjustment_step_nad: u64) -> AmmConfig {
    let mut config = AmmConfig {
        adjustment_step_nad,
        ..AmmConfig::default()
    };
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    config
}

/// Executes a fee-free swap and returns its output.
fn swap_in(market: &mut Market, asset_in: MarketAsset, reserve_credit: u64, slot: u64) -> u64 {
    let mut prepared = crate::transitions::amm::SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit,
        protocol_fee_bps: 0,
    }
    .prepare(market)
    .unwrap();
    let amount_out = prepared.quote.amount_out;
    prepared
        .finalize_state(market, slot, 0, ProtocolAuctionSplit::default())
        .unwrap();
    amount_out
}

/// Buys base so executable spot sits more than 2% above the center, as after
/// a price rise. The controller follows the EMA only toward spot.
fn lift_spot_above_center(market: &mut Market, slot: u64) -> u128 {
    let center = market.amm.center_price_e18;
    swap_in(market, MarketAsset::Quote, 50_000 * NAD, slot);
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert!(spot > center + center / 50, "spot={spot} center={center}");
    spot
}

#[test]
fn concentrated_center_move_reconstructs_unchanged_reserves_in_closed_form() {
    let mut market = market_with_liquidity(controller_config(NAD / 100));
    market.ensure_amm_initialized(10).unwrap();
    let center = market.amm.center_price_e18;
    let spot = lift_spot_above_center(&mut market, 10);
    let ordinary_before = market.integrated_curve_state_nad().unwrap();
    let cache_before = market.amm.concentrated_curve_cache;
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    market.amm.protected_floor_per_share_nad = 0;

    assert!(market.advance_one_amm_controller_target(11).unwrap());
    assert_eq!(market.integrated_curve_state_nad().unwrap(), ordinary_before);
    assert_ne!(market.amm.concentrated_curve_cache, cache_before);
    // The EMA lies beyond spot, so the move stays between the center and spot.
    assert!(market.amm.center_price_e18 > center && market.amm.center_price_e18 <= u128::from(spot));
    assert_eq!(market.amm.last_adjustment_slot, 11);
    assert!(market.current_concentrated_spot_price_e18().unwrap().unwrap() > 0);
}

/// With spot at the center, a displaced EMA must not move the center,
/// whatever could fund it. Such a move raises depth per share, so admission
/// alone would accept it, and it only reprices unchanged inventory.
#[test]
fn controller_does_not_move_the_center_away_from_inventory() {
    for (ema, funded_profit, bucket) in [
        (PRICE_SCALE + PRICE_SCALE / 50, false, false),
        (2 * PRICE_SCALE, true, false),
        (2 * PRICE_SCALE, false, true),
        (PRICE_SCALE / 2, true, true),
    ] {
        let mut market = market_with_liquidity(controller_config(NAD / 100));
        market.ensure_amm_initialized(10).unwrap();
        let center = market.amm.center_price_e18;
        let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        assert!(spot.abs_diff(center) <= u128::from(NAD), "spot={spot} center={center}");
        market.amm.price_ema_e18 = ema;
        if funded_profit {
            market.amm.protected_floor_per_share_nad = 0;
        }
        if bucket {
            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                market.credit_protected_recenter_reserve(asset, 100_000 * NAD).unwrap();
            }
        }
        let cache = market.amm.concentrated_curve_cache;
        let reserves = |market: &Market| {
            (
                market.base_side.reserves.try_to_vec().unwrap(),
                market.quote_side.reserves.try_to_vec().unwrap(),
            )
        };
        let reserves_before = reserves(&market);

        assert!(!market.advance_one_amm_controller_target(11).unwrap(), "ema={ema}");
        assert_eq!(market.amm.center_price_e18, center);
        assert_eq!(market.amm.concentrated_curve_cache, cache);
        assert_eq!(reserves(&market), reserves_before);
        assert!(!market.amm.deferred_controller_target.is_active());
        // No move is wanted, so the surcharge is distributed, not retained.
        assert!(!market.amm.retain_dynamic_surcharge);
    }
}

/// A move deferred while spot was above the center is
/// dropped once spot returns, so a bucket funded afterwards cannot carry the
/// center away from the inventory.
#[test]
fn deferred_recenter_is_dropped_when_spot_no_longer_supports_it() {
    let mut market = market_with_liquidity(controller_config(NAD / 100));
    market.ensure_amm_initialized(10).unwrap();
    let center = market.amm.center_price_e18;
    let bought = swap_in(&mut market, MarketAsset::Quote, 50_000 * NAD, 10);
    assert!(market.current_concentrated_spot_price_e18().unwrap().unwrap() > center + center / 50);
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;

    // Neither profit nor a bucket funds the impairing move toward spot.
    assert!(!market.advance_one_amm_controller_target(11).unwrap());
    let pending = market.amm.deferred_controller_target;
    assert!(pending.is_active() && pending.center_price_e18 > center);

    // Spot returns while the EMA stays displaced; then a bucket appears.
    swap_in(&mut market, MarketAsset::Base, bought, 12);
    assert!(market.current_concentrated_spot_price_e18().unwrap().unwrap() < pending.center_price_e18);
    assert_eq!(market.amm.center_price_e18, center);
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        market.credit_protected_recenter_reserve(asset, 100_000 * NAD).unwrap();
    }

    assert!(!market.advance_one_amm_controller_target(13).unwrap());
    assert_eq!(market.amm.center_price_e18, center);
    assert!(!market.amm.deferred_controller_target.is_active());
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 100_000 * NAD);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, 100_000 * NAD);
}

/// The protected bucket pays for impairment only. A move toward spot
/// small enough to leave depth per share unchanged at the ordinary inventory
/// commits there and leaves the bucket locked.
#[test]
fn recenter_without_impairment_leaves_the_bucket_locked() {
    let mut market = market_with_liquidity(controller_config(crate::state::MIN_AMM_ADJUSTMENT_NAD));
    market.ensure_amm_initialized(10).unwrap();
    let center = market.amm.center_price_e18;
    swap_in(&mut market, MarketAsset::Quote, 5 * NAD, 10);
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert!(spot > center && spot - center < center / 10_000, "spot={spot} center={center}");
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    let depth_before = market.amm.curve_depth_per_share_nad;
    let reserves = (market.base_side.reserves.live_reserve, market.quote_side.reserves.live_reserve);
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        market.credit_protected_recenter_reserve(asset, 100_000 * NAD).unwrap();
    }

    assert!(market.advance_one_amm_controller_target(11).unwrap());
    assert!(market.amm.center_price_e18 > center);
    // Rounding leaves depth per share at or above its prior value, so the
    // move needed no funding; without the gate it would spend the bucket.
    assert!(market.amm.curve_depth_per_share_nad >= depth_before);
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 100_000 * NAD);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, 100_000 * NAD);
    assert_eq!(
        (market.base_side.reserves.live_reserve, market.quote_side.reserves.live_reserve),
        reserves
    );
    market.assert_market_invariants().unwrap();
}

/// One controller decision per slot. The slot's first
/// operation finds no move while spot sits at the center. A push toward the
/// lagging EMA later in the same slot must not let a second operation
/// recenter on the bucket and hand the pusher a deeper curve to trade back
/// against. The wanted move waits for the next slot, so the pusher carries a
/// slot of price exposure.
#[test]
fn a_same_slot_push_cannot_buy_a_recenter_from_the_bucket() {
    let mut market = market_with_liquidity(controller_config(NAD / 100));
    market.ensure_amm_initialized(10).unwrap();
    let center = market.amm.center_price_e18;
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    let protected = 100_000 * NAD;
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        market.credit_protected_recenter_reserve(asset, protected).unwrap();
    }
    let bucket = |market: &Market| {
        (
            market.base_side.reserves.protected_recenter_reserve,
            market.quote_side.reserves.protected_recenter_reserve,
        )
    };

    assert!(!market.advance_one_amm_controller_target(11).unwrap());
    assert_eq!(market.amm.last_adjustment_slot, 11);
    lift_spot_above_center(&mut market, 11);
    assert!(!market.advance_one_amm_controller_target(11).unwrap());
    assert_eq!(market.amm.center_price_e18, center);
    assert_eq!(bucket(&market), (protected, protected));

    assert!(market.advance_one_amm_controller_target(12).unwrap());
    assert!(market.amm.center_price_e18 > center);
    assert_eq!(market.amm.last_adjustment_slot, 12);
    assert!(!market.advance_one_amm_controller_target(12).unwrap());
    market.assert_market_invariants().unwrap();
}

/// Once a slot has decided, a later operation in it no
/// longer clears an older pending target that a same-slot push made
/// unreachable. Clearing it decided "no move" against the pushed spot and
/// switched retention off; the next slot drops it instead.
#[test]
fn a_decided_slot_keeps_an_older_pending_target() {
    let mut market = market_with_liquidity(controller_config(NAD / 100));
    market.ensure_amm_initialized(10).unwrap();
    let bought = swap_in(&mut market, MarketAsset::Quote, 50_000 * NAD, 10);
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    assert!(!market.advance_one_amm_controller_target(11).unwrap());
    assert!(market.amm.deferred_controller_target.is_active());
    market.amm.deferred_controller_target.saturated = true;

    // Slot 12 decides: the saturated target waits for a bucket.
    assert!(!market.advance_one_amm_controller_target(12).unwrap());
    assert_eq!(market.amm.last_adjustment_slot, 12);
    // A push in the same slot makes the target unreachable.
    swap_in(&mut market, MarketAsset::Base, bought, 12);
    assert!(!market.advance_one_amm_controller_target(12).unwrap());
    assert!(market.amm.deferred_controller_target.is_active());

    assert!(!market.advance_one_amm_controller_target(13).unwrap());
    assert!(!market.amm.deferred_controller_target.is_active());
}

#[test]
fn partially_funded_recenter_retries_once_per_slot_and_preserves_depth() {
    for input in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market_with_liquidity(controller_config(NAD / 1_000));
        m.ensure_amm_initialized(10).unwrap();
        let center = m.amm.center_price_e18;
        swap_in(&mut m, input, 150_000 * NAD, 10);
        let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        m.amm.price_ema_e18 = spot;
        let depth = m.amm.curve_depth_per_share_nad;
        m.credit_protected_recenter_reserve(input, 100 * NAD).unwrap();
        assert!(!m.advance_one_amm_controller_target(11).unwrap());
        let original = m.amm.deferred_controller_target.center_price_e18;
        let mut distance = center.abs_diff(original);
        for slot in 12..=24 {
            let moved = m.advance_one_amm_controller_target(slot).unwrap();
            assert!(!m.advance_one_amm_controller_target(slot).unwrap());
            if moved {
                assert!(m.amm.curve_depth_per_share_nad >= depth);
                assert!(m.amm.center_price_e18.abs_diff(spot) < center.abs_diff(spot));
                assert!(m.amm.center_price_e18.abs_diff(center) < center.abs_diff(original));
                assert!(!m.amm.deferred_controller_target.is_active());
                assert_eq!(m.side(input).reserves.protected_recenter_reserve, 0);
                break;
            }
            let next = center.abs_diff(m.amm.deferred_controller_target.center_price_e18);
            assert!(next < distance, "{input:?} {slot} {distance} {next}");
            distance = next;
            assert_eq!(m.amm.center_price_e18, center);
            assert_eq!(m.side(input).reserves.protected_recenter_reserve, 100 * NAD);
        }
        assert_ne!(m.amm.center_price_e18, center);
        m.assert_market_invariants().unwrap();
    }
}

#[test]
fn concentrated_center_move_deploys_locked_bucket_only_when_it_preserves_srlp_principal() {
    let mut market = market_with_liquidity(controller_config(NAD / 100));
    market.ensure_amm_initialized(10).unwrap();
    let center = market.amm.center_price_e18;
    let spot = lift_spot_above_center(&mut market, 10);
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    let depth_before = market.amm.curve_depth_per_share_nad;
    let base_live_before = market.base_side.reserves.live_reserve;
    let quote_live_before = market.quote_side.reserves.live_reserve;
    let protected = 100_000 * NAD;

    market
        .credit_protected_recenter_reserve(MarketAsset::Base, protected)
        .unwrap();
    market
        .credit_protected_recenter_reserve(MarketAsset::Quote, protected)
        .unwrap();
    assert_eq!(market.base_side.reserves.live_reserve, base_live_before);
    assert_eq!(market.quote_side.reserves.live_reserve, quote_live_before);

    assert!(market.advance_one_amm_controller_target(11).unwrap());
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(market.base_side.reserves.live_reserve, base_live_before + u128::from(protected));
    assert_eq!(market.quote_side.reserves.live_reserve, quote_live_before + u128::from(protected));
    assert!(market.amm.curve_depth_per_share_nad >= depth_before);
    assert!(market.amm.center_price_e18 > center && market.amm.center_price_e18 <= u128::from(spot));
    market.assert_market_invariants().unwrap();
}

#[test]
fn funded_recenter_with_a_frozen_vault_caches_the_quoted_point() {
    let mut config = AmmConfig {
        adjustment_step_nad: NAD / 100,
        ..AmmConfig::default()
    };
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    let mut market = market_with_liquidity(config);
    market.ensure_amm_initialized(10).unwrap();
    market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
    market.debt.quote_borrow_index_nad = 3 * NAD as u128;
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    // A trade after the freeze moves the frozen vault's claim away from its
    // frozen exposure. Indexed funding alone no longer moves the pricing point.
    {
        use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};
        market.risk.base_price_ema_e18 = PRICE_SCALE;
        market.risk.quote_price_ema_e18 = PRICE_SCALE;
        // Large enough to lift spot more than one controller step above the
        // center, the only direction the controller may then move.
        let mut prepared = SwapRequest {
            current_slot: 10,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Quote,
            reserve_credit: 50_000 * NAD,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market)
        .unwrap();
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
            &prepared.leverage_quote(),
            prepared.quote.fee.claimable_fee_debit,
        )
        .unwrap();
        prepared
            .apply(&mut market, SwapCashPolicy::Spot, credit, 10, 0, ProtocolAuctionSplit::default(), None)
            .unwrap();
    }
    let unadjusted = market
        .hlp_curve_basis_from_reserves_nad(market.curve_reserves_nad().unwrap())
        .unwrap()
        .ordinary;
    assert_ne!(market.ordinary_curve_point_nad().unwrap(), unadjusted);

    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        market
            .credit_protected_recenter_reserve(asset, 100_000 * NAD)
            .unwrap();
    }
    assert!(market.advance_one_amm_controller_target(11).unwrap());
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    // Quotes evaluate the frozen-adjusted point, so the admitted cache must
    // pass through it.
    let ordinary = market.ordinary_curve_point_nad().unwrap();
    assert_eq!(
        market.amm.concentrated_curve_cache,
        crate::transitions::amm::prepare_concentrated_cache_at_point(
            ordinary.base_reserve,
            ordinary.quote_reserve,
            market.current_curve_center_price_e18().unwrap(),
            market.config.amm.concentrated_curve_parameters().unwrap(),
        )
        .unwrap()
    );
}

fn retained_surcharge_market(base_bucket: u64, quote_bucket: u64) -> Market {
    let mut config = AmmConfig::default();
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    let mut market = market_with_liquidity(config);
    market.ensure_amm_initialized(10).unwrap();
    market
        .credit_protected_recenter_reserve(MarketAsset::Base, base_bucket)
        .unwrap();
    market
        .credit_protected_recenter_reserve(MarketAsset::Quote, quote_bucket)
        .unwrap();
    market
}

fn deploy_retained_surcharge(market: &mut Market, slot: u64) {
    market.release_protected_recenter_reserves().unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
}

#[test]
fn srlp_entry_buys_its_slice_of_retained_surcharge() {
    let reserve = 1_000_000 * NAD;
    for (base_bucket, quote_bucket) in [(10_000 * NAD, 10_000 * NAD), (25_000 * NAD, 0), (0, 40_000 * NAD)] {
        for k in [1_u64, 10, 100] {
            let mut market = retained_surcharge_market(base_bucket, quote_bucket);
            let price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
            let value = |base: u64, quote: u64| {
                Price::value_at(u128::from(base), price, Rounding::Down).unwrap() + u128::from(quote)
            };
            let reserves = |market: &Market| {
                value(
                    market.curve_reserve(MarketAsset::Base).unwrap(),
                    market.curve_reserve(MarketAsset::Quote).unwrap(),
                )
            };
            let mut alone = market.clone();
            deploy_retained_surcharge(&mut alone, 11);
            let held = reserves(&alone);

            // An entry and an immediate exit around a bucket cannot gain.
            let mut round_trip = market.clone();
            let entry = round_trip.add_liquidity(k * reserve, k * reserve).unwrap();
            let exit = round_trip.remove_liquidity(entry.srlp_amount).unwrap();
            assert!(
                value(exit.base_amount_out, exit.quote_amount_out)
                    <= value(entry.base_reserve_credit, entry.quote_reserve_credit),
                "k={k}"
            );

            // An entry ahead of the deployment recovers what it paid and no
            // more; the holders of record keep the whole bucket.
            let entry = market.add_liquidity(k * reserve, k * reserve).unwrap();
            market.finalize_amm_transition_and_observe_risk(10).unwrap();
            deploy_retained_surcharge(&mut market, 11);
            let exit = market.remove_liquidity(entry.srlp_amount).unwrap();
            let paid = value(entry.base_reserve_credit, entry.quote_reserve_credit);
            let received = value(exit.base_amount_out, exit.quote_amount_out);
            assert!(received <= paid, "k={k} paid={paid} received={received}");
            assert!(paid - received <= paid / 1_000_000_000 + 4, "k={k} paid={paid} received={received}");
            assert!(reserves(&market) >= held, "k={k}");
            market.assert_market_invariants().unwrap();
        }
    }
}

#[test]
fn srlp_entry_ahead_of_a_funded_controller_recenter_gains_nothing() {
    let reserve = 1_000_000 * NAD;
    let mut config = AmmConfig {
        adjustment_step_nad: NAD / 100,
        ..AmmConfig::default()
    };
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    let mut market = market_with_liquidity(config);
    market.ensure_amm_initialized(10).unwrap();
    lift_spot_above_center(&mut market, 10);
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    let protected = 200_000 * NAD;
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        market.credit_protected_recenter_reserve(asset, protected).unwrap();
    }
    let price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    let value = |base: u64, quote: u64| {
        Price::value_at(u128::from(base), price, Rounding::Down).unwrap() + u128::from(quote)
    };
    let reserves = |market: &Market| {
        value(
            market.curve_reserve(MarketAsset::Base).unwrap(),
            market.curve_reserve(MarketAsset::Quote).unwrap(),
        )
    };
    let mut alone = market.clone();
    assert!(alone.advance_one_amm_controller_target(11).unwrap());
    let held = reserves(&alone);

    let entry = market.add_liquidity(reserve, reserve).unwrap();
    market.finalize_amm_transition_and_observe_risk(10).unwrap();
    // The swap controller path deploys the bucket in a later slot.
    assert!(market.advance_one_amm_controller_target(11).unwrap());
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    let exit = market.remove_liquidity(entry.srlp_amount).unwrap();
    let paid = value(entry.base_reserve_credit, entry.quote_reserve_credit);
    let received = value(exit.base_amount_out, exit.quote_amount_out);
    assert!(received <= paid, "paid={paid} received={received}");
    assert!(paid - received <= paid / 1_000_000_000 + 4, "paid={paid} received={received}");
    assert!(reserves(&market) >= held);
}

#[test]
fn hlp_entry_pays_for_retained_surcharge_its_srlp_will_claim() {
    use crate::transitions::liquidity::current_hlp_curve_prices;
    let deposit = 200_000 * NAD;
    let rounding = |market: &Market, target| {
        market
            .entry_rounding(target, current_hlp_curve_prices(market).unwrap())
            .unwrap()
            .total()
    };
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        for (base_bucket, quote_bucket) in [(20_000 * NAD, 20_000 * NAD), (0, 40_000 * NAD)] {
            let market = retained_surcharge_market(base_bucket, quote_bucket);
            let (reserve_value, bucket_value) = market.protected_recenter_value(target, false).unwrap().unwrap();
            let capture = mul_div_u128(u128::from(deposit), bucket_value, reserve_value).unwrap();

            // The same entry after the bucket reached its holders.
            let mut deployed_first = market.clone();
            deploy_retained_surcharge(&mut deployed_first, 11);
            let control_rounding = rounding(&deployed_first, target);
            let entry = deployed_first.deposit_single_sided(target, deposit, 1).unwrap();
            let control = deployed_first
                .withdraw_single_sided(target, entry.hlp_amount)
                .unwrap()
                .target_amount_out;

            let mut market = market;
            let entry_rounding = rounding(&market, target);
            let entry = market.deposit_single_sided(target, deposit, 1).unwrap();
            assert!(
                market.side(target).reserves.protected_recenter_reserve
                    > match target {
                        MarketAsset::Base => base_bucket,
                        MarketAsset::Quote => quote_bucket,
                    }
            );
            deploy_retained_surcharge(&mut market, 11);
            let received = market
                .withdraw_single_sided(target, entry.hlp_amount)
                .unwrap()
                .target_amount_out;
            // Without the entry payment the vault's new srLP would capture
            // about `capture` of the bucket. The payment is made in the
            // target asset, so a one-sided bucket costs the entry slightly
            // more than its slice once deployed; it never gains. Settlement
            // rounding is priced at each entry's own market, so it is set aside.
            let (received, control) = (received + entry_rounding, control + control_rounding);
            assert!(received <= control, "{target:?} {received} > {control}");
            assert!(
                u128::from(received) + capture / 50 >= u128::from(control),
                "{target:?} {received} vs {control}"
            );
            market.assert_market_invariants().unwrap();
        }
    }
}

#[test]
fn concentrated_proportional_liquidity_scales_and_restores_both_tranches() {
    let mut config = AmmConfig::default();
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    let mut market = market_with_liquidity(config);
    market.ensure_amm_initialized(10).unwrap();
    let cache_before = market.amm.concentrated_curve_cache;
    let spot_before = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    let credit = 100_000 * NAD;
    let added = market.add_liquidity(credit, credit).unwrap();
    market.finalize_amm_transition_and_observe_risk(11).unwrap();
    assert!(market.amm.concentrated_curve_cache.tail_liquidity > cache_before.tail_liquidity);
    assert!(
        market.amm.concentrated_curve_cache.concentrated_liquidity > cache_before.concentrated_liquidity
    );

    market.remove_liquidity(added.srlp_amount).unwrap();
    market.finalize_amm_transition_and_observe_risk(12).unwrap();
    assert_eq!(market.amm.concentrated_curve_cache.parameters(), cache_before.parameters());
    assert!(market
        .current_concentrated_spot_price_e18()
        .unwrap()
        .unwrap()
        .abs_diff(spot_before)
        <= 2 * u128::from(NAD));
    market.assert_market_invariants().unwrap();
}

fn bind_test_oracle(market: &mut Market, lambda: u16, reference_e18: u128) {
    market.oracle.policy = OraclePolicy {lambda_bps:lambda,adjustment_cap_nad:2*NAD,..OraclePolicy::default()};
    market.oracle.runtime = RuntimePricing::bind(market.oracle.policy, OracleObservation {
        price_e18:reference_e18, ..OracleObservation::default()
    });
    market.checkpoint_oracle_risk_depth(false).unwrap();
}
fn oracle_test_trade(market: &mut Market, asset: MarketAsset, input: u64) -> Result<u64> {
    use crate::transitions::{liquidity::SwapCashPolicy, LeverageSwapFeeCredit};
    let curve = market.bounded_curve()?;
    let mut prepared = SwapRequest {current_slot:2,current_unix_timestamp:0,asset_in:asset,
        reserve_credit:input,protocol_fee_bps:0}.prepare(market)?;
    // Quote preparation accrues interest before computing the executable
    // curve. Compare the swap against that post-accrual boundary; the rate
    // advance is a separate state transition from the swap itself.
    let before = market.ordinary_curve_point_nad()?;
    let output=prepared.quote.amount_out;
    let credit=LeverageSwapFeeCredit::from_total_actual_credit(&prepared.leverage_quote(), prepared.quote.fee.claimable_fee_debit)?;
    prepared.apply(market,SwapCashPolicy::Spot,credit,2,0,ProtocolAuctionSplit::default(),None)?;
    market.assert_market_invariants()?;
    if let Some(curve) = curve {
        let after = market.ordinary_curve_point_nad()?;
        let delta = curve.invariant_delta_bounds(before,after)?;
        assert!(delta.1>=0,"materialized invariant decreased: asset={asset:?} lambda={} frozen={} before={before:?} after={after:?} delta={delta:?} after_state={:?}",
            market.oracle.policy.lambda_bps,
            market.amm.frozen_hlp_mask, market.integrated_curve_state_nad()?);
    }
    Ok(output)
}

#[test]
fn bounded_oracle_swaps_materialize_hlp_and_reject_cycle_profit() {
    for config in [AmmConfig::default(),concentrated_config()] {
        for lambda in [0,2500,5000,9999] {
            for owners in [0,1,2,3] {
                let mut market=market_with_liquidity(config);

                market.prepare_amm_for_swap(1).unwrap();
                if owners&1!=0 {market.deposit_single_sided(MarketAsset::Base,20_000*NAD,1).unwrap();}
                if owners&2!=0 {market.deposit_single_sided(MarketAsset::Quote,20_000*NAD,1).unwrap();}
                market.finalize_amm_transition_and_observe_risk(1).unwrap();
                bind_test_oracle(&mut market,lambda,3*PRICE_SCALE/2);
                for cycle in 0..8 {
                    for asset in [MarketAsset::Base,MarketAsset::Quote] {
                        let initial=1000*NAD;
                        let out=oracle_test_trade(&mut market,asset,initial).unwrap_or_else(|e|panic!("lambda={lambda} owners={owners} cycle={cycle} direction={asset:?}: {e}"));
                        let returned=oracle_test_trade(&mut market,asset.opposite(),out).unwrap_or_else(|e|panic!("reverse lambda={lambda} owners={owners} cycle={cycle} direction={asset:?}: {e}"));
                        assert!(returned<=initial,"profitable cycle lambda={lambda} owners={owners}: {returned}>{initial}");
                    }
                }
            }
        }
    }
}

#[test]
fn bounded_oracle_funding_is_charged_once_by_repeated_materialization() {
    use crate::transitions::liquidity::prepare_concentrated_hlp_transition;
    for lambda in [2500,5000,9999] {
        for asset in [MarketAsset::Base,MarketAsset::Quote] {
            let mut market=market_with_liquidity(AmmConfig::default());
            market.prepare_amm_for_swap(1).unwrap();
            market.deposit_single_sided(MarketAsset::Base,20_000*NAD,1).unwrap();
            market.deposit_single_sided(MarketAsset::Quote,20_000*NAD,1).unwrap();
            market.debt.base_borrow_index_nad=101*NAD as u128/100;
            market.debt.quote_borrow_index_nad=101*NAD as u128/100;
            for asset in [MarketAsset::Base,MarketAsset::Quote] {market.recognize_interest(asset).unwrap();}
            market.oracle.policy=OraclePolicy{lambda_bps:lambda,adjustment_cap_nad:2*NAD,..OraclePolicy::default()};
            market.oracle.runtime=RuntimePricing::bind(market.oracle.policy,OracleObservation{price_e18:3*PRICE_SCALE/2,..OracleObservation::default()});
            let mut trade=|side:MarketAsset,input:u64|->Result<u64>{
                let preliminary=market.preliminary_swap_inputs_for_state(side,input,2,DynamicFeePreState {center_price_e18:market.amm.center_price_e18,volatility_accumulator_nad:market.amm.volatility_accumulator_nad,volatility_last_update_slot:market.amm.last_observation_slot})?;
                let (start,quote)=market.prepare_current_hlp_quote(side,input,preliminary,0)?;
                let plan=prepare_concentrated_hlp_transition(&market,&start,&quote,side)?;
                let previous_point=market.ordinary_curve_point_nad()?;
                market.side_mut(side).credit_reserve(quote.fee.amount_in_for_quote,true)?;
                market.side_mut(side.opposite()).debit_reserve(quote.gross_amount_out,true)?;
                plan.consume(&mut market, crate::transitions::ProtocolCash::Required)?;
                market.checkpoint_amm_neutral_inventory_raw(2,quote.post_fee_curve_cache)?;
                market.assert_market_invariants()?;
                let after=market.ordinary_curve_point_nad()?;
                // Only the trade that pays the funding leaves less to price.
                assert!(plan.pays_funding()||market.bounded_curve()?.unwrap().invariant_delta_bounds(previous_point,after)?.1>=0);
                Ok(quote.amount_out)
            };
            for cycle in 0..32 {
                let input=1000*NAD;
                let out=trade(asset,input).unwrap_or_else(|e|panic!("funding lambda={lambda} cycle={cycle} asset={asset:?}: {e}"));
                let returned=trade(asset.opposite(),out).unwrap_or_else(|e|panic!("reverse funding lambda={lambda} cycle={cycle} asset={asset:?}: {e}"));
                assert!(returned<=input,"funding round-trip extraction: {returned}>{input}");
            }
        }
    }
}

#[test]
fn bounded_oracle_fees_and_frozen_cohorts_preserve_cycles() {
    for lambda in [2500,5000,9999] {
        for frozen in [0,1,2,3] {
            let mut market=market_with_liquidity(concentrated_config());

            market.config.swap_fee_bps=100;
            market.prepare_amm_for_swap(1).unwrap();
            market.deposit_single_sided(MarketAsset::Base,20_000*NAD,1).unwrap();
            market.deposit_single_sided(MarketAsset::Quote,20_000*NAD,1).unwrap();
            if frozen&1!=0 {market.debt.quote_borrow_index_nad=3*NAD as u128;}
            if frozen&2!=0 {market.debt.base_borrow_index_nad=3*NAD as u128;}
            bind_test_oracle(&mut market,lambda,3*PRICE_SCALE/2);
            let mut previous_depth=market.oracle.recognized_tail_liquidity;
            for cycle in 0..8 {
                for asset in [MarketAsset::Base,MarketAsset::Quote] {
                    let input=1000*NAD;
                    let out=oracle_test_trade(&mut market,asset,input).unwrap_or_else(|e|panic!("lambda={lambda} frozen={frozen} cycle={cycle} asset={asset:?}: {e}"));
                    let returned=oracle_test_trade(&mut market,asset.opposite(),out).unwrap();
                    assert!(returned<=input,"fee/frozen round-trip profit");
                    assert!(market.oracle.recognized_tail_liquidity<=previous_depth);
                    previous_depth=market.oracle.recognized_tail_liquidity;
                }
            }
        }
    }
}

/// An OP round trip dips the native tail only while it
/// lasts. The ceiling keeps the funded tail, so the round trip leaves it
/// unchanged; only a loss checkpoint lowers it to the live tail.
#[test]
fn an_oracle_round_trip_keeps_the_recognized_ceiling() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for lambda in [2_500u16, 5_000, 9_999] {
            for loss_while_dipped in [false, true] {
                let mut market = market_with_liquidity(config);
                market.config.swap_fee_bps = 30;
                market.prepare_amm_for_swap(1).unwrap();
                bind_test_oracle(&mut market, lambda, PRICE_SCALE);
                let ceiling = market.oracle.recognized_tail_liquidity;
                let out = oracle_test_trade(&mut market, MarketAsset::Base, 1_000_000 * NAD).unwrap();
                let dipped = market.amm.concentrated_curve_cache.tail_liquidity;
                assert!(dipped < ceiling, "lambda={lambda}: the trade must dip the tail");
                assert_eq!(market.oracle.recognized_tail_liquidity, ceiling);
                if loss_while_dipped {
                    market.checkpoint_oracle_risk_depth(true).unwrap();
                    assert_eq!(market.oracle.recognized_tail_liquidity, dipped);
                }
                oracle_test_trade(&mut market, MarketAsset::Quote, out).unwrap();
                let expected = if loss_while_dipped { dipped } else { ceiling };
                assert_eq!(market.oracle.recognized_tail_liquidity, expected, "lambda={lambda}");
                let cache = market.amm.concentrated_curve_cache;
                let native = cache.tail_liquidity + cache.concentrated_liquidity;
                assert!(market.recognized_oracle_depth(native).unwrap() <= native);
            }
        }
    }
}

#[test]
fn bounded_oracle_exit_loans_cannot_outpay_own_pool_acquisition() {
    use crate::transitions::LeverageCollateralFee;
    for config in [AmmConfig::default(),concentrated_config()] {
        for lambda in [0,2500,5000,9999] {
            for reference in [PRICE_SCALE/10,PRICE_SCALE,10*PRICE_SCALE] {
                for with_hlp in [false,true] {
                    for asset in [MarketAsset::Base,MarketAsset::Quote] {
                        for input_tokens in [100,10_000,200_000] {
                            let mut market=market_with_liquidity(config);

                            market.prepare_amm_for_swap(1).unwrap();
                            if with_hlp {
                                market.deposit_single_sided(MarketAsset::Base,20_000*NAD,1).unwrap();
                                market.deposit_single_sided(MarketAsset::Quote,20_000*NAD,1).unwrap();
                            }
                            bind_test_oracle(&mut market,lambda,reference);
                            let input=input_tokens*NAD;
                            let collateral=oracle_test_trade(&mut market,asset,input).unwrap();
                            // Grant the attacker fully settled favorable filters. The
                            // exit bound must not depend on waiting out an EMA.
                            let price=market.current_concentrated_spot_price_e18().unwrap().unwrap();
                            market.risk.base_price_ema_e18=price;
                            market.risk.directional_base_price_ema_e18=price;
                            market.risk.quote_price_ema_e18=Price::invert(price,Rounding::Down).unwrap();
                            market.risk.directional_quote_price_ema_e18=Price::invert(price,Rounding::Down).unwrap();
                            market.risk.curve_depth_ema_nad=market.risk.observed_curve_depth_nad;
                            let capacity=market.borrow_capacity_quote(asset.opposite(),collateral,
                                LeverageCollateralFee::default(),None).unwrap();
                            assert!(capacity.max_debt<=input,
                                "exit loan: lambda={lambda} reference={reference} hlp={with_hlp} direction={asset:?} input={input} debt={}",capacity.max_debt);
                            // Splitting the purchase must consume shared debt capacity.
                            let mut total=0_u64;
                            for _ in 0..8 {
                                let amount=collateral/8;
                                let capacity=market.borrow_capacity_quote(asset.opposite(),amount,
                                    LeverageCollateralFee::default(),None).unwrap();
                                if capacity.max_debt==0 {break;}
                                let mut position=BorrowPosition::default();
                                match asset {MarketAsset::Base=>position.quote_collateral=amount,
                                    MarketAsset::Quote=>position.base_collateral=amount}
                                market.borrow(&mut position,asset,capacity.max_debt,0,2).unwrap();
                                total+=capacity.max_debt;
                            }
                            assert!(total<=input,"split exit loan: {total}>{input}");
                            market.assert_market_invariants().unwrap();
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn oracle_only_repricing_records_volatility_once_without_rehedging() {
    let mut market=market_with_liquidity(AmmConfig::default());
    market.config.amm.volatility_shock_cap_nad=NAD;
    market.config.amm.volatility_cap_nad=10*NAD;
    market.prepare_amm_for_swap(1).unwrap();
    market.deposit_single_sided(MarketAsset::Base,20_000*NAD,1).unwrap();
    market.base_side.asset_mint=Pubkey::new_unique();
    market.quote_side.asset_mint=Pubkey::new_unique();
    let provider=Pubkey::new_unique();
    let key=Pubkey::new_unique();
    market.oracle.policy=OraclePolicy{format:crate::state::NORMALIZED_ORACLE_V1,provider,base_account:key,
        base_feed_id:[7;32],lambda_bps:5000,adjustment_cap_nad:2*NAD,max_age_seconds:1000,max_age_slots:1000,
        max_confidence_bps:100,..Default::default()};
    let before=(market.base_side.try_to_vec().unwrap(),market.quote_side.try_to_vec().unwrap(),
        market.base_hlp_vault.try_to_vec().unwrap(),market.debt.try_to_vec().unwrap());
    let mut feed=crate::state::NormalizedOracleV1{magic:crate::state::NORMALIZED_ORACLE_MAGIC,feed_id:[7;32],
        base_mint:market.base_side.asset_mint,quote_mint:market.quote_side.asset_mint,price_nad:NAD,
        confidence_nad:0,publish_time:100,publish_slot:2,sequence:1,status:1};
    let mut lamports=1;
    for (seq,reference) in [(1,NAD),(2,4*NAD)] {
        feed.sequence=seq;feed.price_nad=reference;
        let mut data=feed.try_to_vec().unwrap();
        let account=AccountInfo::new(&key,false,false,&mut lamports,&mut data,&provider,false,0);
        market.bind_oracle(&[account],&Clock{slot:2,unix_timestamp:100,..Clock::default()}).unwrap();
    }
    let volatility=market.amm.volatility_accumulator_nad;
    assert!(volatility>0);
    let mut data=feed.try_to_vec().unwrap();
    let account=AccountInfo::new(&key,false,false,&mut lamports,&mut data,&provider,false,0);
    market.bind_oracle(&[account],&Clock{slot:2,unix_timestamp:100,..Clock::default()}).unwrap();
    assert_eq!(market.amm.volatility_accumulator_nad,volatility);
    assert_eq!((market.base_side.try_to_vec().unwrap(),market.quote_side.try_to_vec().unwrap(),
        market.base_hlp_vault.try_to_vec().unwrap(),market.debt.try_to_vec().unwrap()),before);
    assert_eq!(market.amm.last_trade_price_e18,market.current_concentrated_spot_price_e18().unwrap().unwrap());
}

/// The reset pays what holders are owed from cash first, the retained bucket
/// included, and gives the rest to the protocol fee lane, leaving the pool
/// empty beside the locked minimum with no launch price.
#[test]
fn the_reset_pays_holders_first_and_gives_the_rest_to_the_protocol() {
    for case in 0..3 {
        let mut market = market_with_liquidity(concentrated_config());
        market.ensure_amm_initialized(10).unwrap();
        market.amm.launch_reference_price_e18 = 2 * PRICE_SCALE;
        market.credit_protected_recenter_reserve(MarketAsset::Base, 1_000).unwrap();
        let user_shares = market.base_side.shares.srlp_supply - MIN_LIQUIDITY;
        market.remove_liquidity(user_shares).unwrap();
        let held = u128::from(market.base_side.reserves.cash_reserve) + 1_000;
        let quote_left = market.quote_side.reserves.cash_reserve;
        // Holders owed nothing, part of the cash, or more than it.
        let owed = [0, 500, held + 9][case];
        market.base_side.fees.ledger.credited = owed;
        market.finalize_amm_transition_and_observe_risk(11).unwrap();
        assert!(!market.amm.initialized);
        assert_eq!(market.amm.launch_reference_price_e18, 0);
        assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
        let kept = held.min(owed);
        assert_eq!(u128::from(market.base_side.reserves.cash_reserve), kept, "case {case}");
        assert_eq!(market.base_side.reserves.live_reserve, kept);
        assert_eq!(
            u128::from(market.base_side.fees.interest_protocol_fee_liability),
            held - kept,
            "case {case}"
        );
        assert_eq!(market.quote_side.reserves.cash_reserve, 0);
        assert_eq!(market.quote_side.fees.interest_protocol_fee_liability, quote_left);
        assert_eq!(market.curve_reserve(MarketAsset::Quote).unwrap(), 0);
    }
}

/// After every LP leaves a pool whose inventory no longer sits at its price,
/// the next deposit is a first deposit at its own price: it takes both its
/// amounts, starts the curve there, and gets them back less the locked
/// minimum, whatever the departed LPs left and whatever the first launch
/// price was. Pro rata, the 1:1 deposit here would have had to match the
/// leftover's skewed ratio.
#[test]
fn a_deposit_into_an_emptied_pool_is_priced_by_itself_not_the_leftover() {
    let mut market = market_with_liquidity(concentrated_config());
    market.ensure_amm_initialized(10).unwrap();
    market.amm.launch_reference_price_e18 = 2 * PRICE_SCALE;
    swap_in(&mut market, MarketAsset::Base, 400_000 * NAD, 10);
    let user_shares = market.base_side.shares.srlp_supply - MIN_LIQUIDITY;
    market.remove_liquidity(user_shares).unwrap();
    let left = [market.base_side.reserves.cash_reserve, market.quote_side.reserves.cash_reserve];
    assert!(left[0] > 2 * left[1], "the leftover is skewed: {left:?}");
    market.finalize_amm_transition_and_observe_risk(11).unwrap();
    assert_eq!(market.base_side.fees.interest_protocol_fee_liability, left[0]);
    assert_eq!(market.quote_side.fees.interest_protocol_fee_liability, left[1]);

    let deposit = 1_000_000 * NAD;
    let receipt = market.add_liquidity(deposit, deposit).unwrap();
    assert_eq!((receipt.base_reserve_credit, receipt.quote_reserve_credit), (deposit, deposit));
    market.finalize_amm_transition_and_observe_risk(12).unwrap();
    assert_eq!(market.amm.launch_reference_price_e18, PRICE_SCALE);
    // The curve is the one a never-launched pool gets from the same deposit.
    let mut fresh = market_with_liquidity(concentrated_config());
    fresh.ensure_amm_initialized(12).unwrap();
    assert_eq!(market.amm.concentrated_curve_cache, fresh.amm.concentrated_curve_cache);
    assert_eq!(
        market.current_concentrated_spot_price_e18().unwrap(),
        fresh.current_concentrated_spot_price_e18().unwrap()
    );
    let supply = market.base_side.shares.srlp_supply;
    assert_eq!(receipt.srlp_amount, supply - MIN_LIQUIDITY);
    let exit = market.remove_liquidity(receipt.srlp_amount).unwrap();
    let back = u64::try_from(u128::from(deposit) * u128::from(receipt.srlp_amount) / u128::from(supply)).unwrap();
    assert_eq!((exit.base_amount_out, exit.quote_amount_out), (back, back));
}


/// Seed compounding adds the junior seed's custody as liquidity. In a pool
/// that awaits its first deposit it would be that deposit, priced at the
/// custody's own ratio, so it waits for the relaunch deposit, as it waits for
/// the first launch, and the relaunch is priced by itself.
#[test]
fn seed_compounding_waits_for_the_relaunch_deposit() {
    let mut market = market_with_liquidity(concentrated_config());
    market.ensure_amm_initialized(10).unwrap();
    let user_shares = market.base_side.shares.srlp_supply - MIN_LIQUIDITY;
    market.remove_liquidity(user_shares).unwrap();
    market.finalize_amm_transition_and_observe_risk(11).unwrap();
    assert!(market.awaits_first_liquidity());
    // Seed custody three to one, far from any price the relaunch picks.
    for (side, amount) in [(&mut market.base_side, 300_000 * NAD), (&mut market.quote_side, 100_000 * NAD)] {
        side.fees.junior.seed_swap_amount = amount;
        side.fees.swap_fee_liability += amount;
        side.fees.swap_fee_custody_balance += amount;
    }
    let error = market.clone().compound_junior_seed().err().expect("seed compounding waits for the relaunch");
    assert_eq!(error, error!(ErrorCode::InsufficientLiquidity));
    let deposit = 1_000_000 * NAD;
    let receipt = market.add_liquidity(deposit, deposit).unwrap();
    assert_eq!((receipt.base_reserve_credit, receipt.quote_reserve_credit), (deposit, deposit));
    market.finalize_amm_transition_and_observe_risk(12).unwrap();
    assert_eq!(market.amm.launch_reference_price_e18, PRICE_SCALE);
}

#[test]
fn new_retention_is_capped_at_the_live_reserve() {
    let mut market = market_with_liquidity(concentrated_config());
    let live = u64::try_from(market.quote_side.reserves.live_reserve).unwrap();
    let cash = market.quote_side.reserves.cash_reserve;
    market.credit_protected_recenter_reserve(MarketAsset::Quote, live + 7).unwrap();
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, live);
    assert_eq!(market.quote_side.reserves.cash_reserve, cash + 7);
    // A later reserve decline leaves existing custody in place. The next
    // fee goes entirely to cash while the bucket exceeds the live reserve.
    market.quote_side.debit_reserve(20, true).unwrap();
    market.credit_protected_recenter_reserve(MarketAsset::Quote, 3).unwrap();
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, live);
    assert_eq!(market.quote_side.reserves.cash_reserve, cash + 7 - 20 + 3);
}

#[test]
fn released_recenter_bucket_is_principal_like_its_entry_price() {
    let mut market = market_with_liquidity(concentrated_config());
    market.base_side.fees.junior.initialized = true;
    market.credit_protected_recenter_reserve(MarketAsset::Base, 1_000).unwrap();
    let cash = market.base_side.reserves.cash_reserve;
    let fees = market.base_side.fees.swap_fee_liability;
    market.release_protected_recenter_reserves().unwrap();
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(market.base_side.reserves.cash_reserve, cash + 1_000);
    assert_eq!(market.base_side.fees.swap_fee_liability, fees);
}

/// EMA liquidation preparation applies a due center target before freezing
/// its curve, in the same order as an ordinary swap.
#[test]
fn ema_liquidation_preparation_runs_the_recenter_controller() {
    let mut market = market_with_liquidity(controller_config(NAD / 100));
    market.ensure_amm_initialized(10).unwrap();
    // The controller follows the EMA only toward executable spot.
    lift_spot_above_center(&mut market, 10);
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    market.amm.protected_floor_per_share_nad = 0;
    // An ordinary swap accrues, advances the AMM clock and ramp, then runs
    // the controller.
    let mut ordinary = market.clone();
    ordinary.accrue_interest_to_slot(11).unwrap();
    ordinary.prepare_amm_for_swap(11).unwrap();
    assert!(ordinary.advance_one_amm_controller_target(11).unwrap());
    assert_ne!(ordinary.amm.center_price_e18, market.amm.center_price_e18);

    let request = SwapRequest {
        current_slot: 11,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 1_000,
        protocol_fee_bps: 0,
    };
    let _ = request.prepare_ema_liquidation(&mut market, &mut None, &mut Default::default());
    assert_eq!(market.amm.center_price_e18, ordinary.amm.center_price_e18);
    assert_eq!(market.amm.concentrated_curve_cache, ordinary.amm.concentrated_curve_cache);
}

/// A frozen hLP vault is left out of the per-swap re-hedge, so its
/// value follows the price. An hLP stop order cannot use that: it executes
/// through `withdraw_single_sided`, which refuses a frozen vault before and
/// after a swap in either direction.
#[test]
fn a_frozen_hlp_vault_cannot_be_exited_by_a_stop_order() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    let mut config = AmmConfig {
        adjustment_step_nad: NAD / 100,
        ..AmmConfig::default()
    };
    config
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    let mut market = market_with_liquidity(config);
    market.ensure_amm_initialized(10).unwrap();
    market.deposit_single_sided(MarketAsset::Base, 20_000 * NAD, 1).unwrap();
    let slice = market.base_hlp_vault.hlp_supply / 10;
    market.debt.quote_borrow_index_nad = 3 * NAD as u128;
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    let assert_exit_refused = |market: &Market| {
        assert!(market.hlp_frozen(MarketAsset::Base));
        assert_eq!(
            market.clone().withdraw_single_sided(MarketAsset::Base, slice).unwrap_err(),
            error!(ErrorCode::HlpSettlementUnavailable)
        );
    };
    assert_exit_refused(&market);

    market.risk.base_price_ema_e18 = PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE;
    let start_price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    for (slot, asset_in, amount) in [(10, MarketAsset::Quote, 50_000 * NAD), (11, MarketAsset::Base, 120_000 * NAD)] {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: amount,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market)
        .unwrap();
        let credit =
            LeverageSwapFeeCredit::from_total_actual_credit(&prepared.leverage_quote(), prepared.quote.fee.claimable_fee_debit)
                .unwrap();
        prepared
            .apply(&mut market, SwapCashPolicy::Spot, credit, slot, 0, ProtocolAuctionSplit::default(), None)
            .unwrap();
        let price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        // Each swap leaves the price on the other side of where it started.
        assert_eq!(asset_in == MarketAsset::Quote, price > start_price);
        assert_exit_refused(&market);
    }
}

/// Ordinary LPs exit an hLP-dominated pool while a
/// retained recenter bucket waits for a pending move. Re-splitting hLP
/// ownership with the bucket added needs more ordinary inventory than is
/// left, so the bucket cannot fund the move: the controller declines it and
/// every operation keeps working, instead of all of them reverting forever.
#[test]
fn an_unplaceable_recenter_bucket_never_freezes_the_market() {
    fn prepare(market: &mut Market, slot: u64) -> Result<()> {
        market.accrue_interest_to_slot(slot)?;
        market.prepare_amm_for_swap(slot)?;
        market.advance_one_amm_controller_target(slot)?;
        market.update_at_slot(slot)
    }
    fn swap(market: &mut Market, asset_in: MarketAsset, reserve_credit: u64, slot: u64, historical: bool) -> Result<u64> {
        let request = crate::transitions::amm::SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit,
            protocol_fee_bps: 0,
        };
        let mut prepared = if historical {
            request.prepare_ordinary_reference(market)?
        } else {
            request.prepare(market)?
        };
        let out = prepared.quote.amount_out;
        prepared.finalize_state(market, slot, 0, ProtocolAuctionSplit::default())?;
        Ok(out)
    }
    fn hlp_deposit(market: &mut Market, target: MarketAsset, amount: u64, slot: u64) -> Result<u64> {
        market.accrue_interest_to_slot(slot)?;
        market.prepare_amm_for_swap(slot)?;
        market.advance_one_amm_controller_target(slot)?;
        market.checkpoint_hlp_vaults()?;
        market.observe_current_risk(slot)?;
        let receipt = market.deposit_single_sided(target, amount, 1)?;
        market.finalize_amm_transition_and_observe_risk(slot)?;
        Ok(receipt.hlp_amount)
    }
    fn hlp_withdraw(market: &mut Market, target: MarketAsset, amount: u64, slot: u64) -> Result<()> {
        prepare(market, slot)?;
        market.withdraw_single_sided(target, amount)?;
        if !market.hlp_terminally_closed(target) {
            market.finalize_amm_transition_and_observe_risk(slot)?;
        }
        Ok(())
    }
    fn add(market: &mut Market, amount: u64, slot: u64) -> Result<()> {
        prepare(market, slot)?;
        market.add_liquidity(amount, amount)?;
        market.finalize_amm_transition_and_observe_risk(slot)
    }
    fn remove(market: &mut Market, srlp: u64, slot: u64) -> Result<()> {
        prepare(market, slot)?;
        market.remove_liquidity(srlp)?;
        market.finalize_amm_transition_and_observe_risk(slot)
    }

    let mut config = controller_config(NAD / 100);
    config.divergence_fee_coefficient_nad = NAD;
    // A fast center EMA lets the swaps fill the recenter bucket.
    config.center_ema_half_life_ms = MIN_HALF_LIFE_MS;
    let mut market = market_with_liquidity(config);
    market.config.swap_fee_bps = 30;
    market.ensure_amm_initialized(10).unwrap();
    let hlp = hlp_deposit(&mut market, MarketAsset::Base, 400_000 * NAD, 10).unwrap();
    let mut slot = 10;
    // Reconstruct the original pre-upgrade cash, bucket and funding.
    // On the live route the changed price and debt can legitimately
    // exhaust cash headroom before this historical fixture is reached.
    for _ in 0..30 {
        slot += 150;
        swap(&mut market, MarketAsset::Quote, 15_000 * NAD, slot, true).unwrap();
    }
    assert!(market.quote_side.reserves.protected_recenter_reserve > 4_000 * NAD);
    let ordinary = market.base_side.shares.srlp_supply
        - market.quote_hlp_vault.srlp_shares
        - market.base_hlp_vault.srlp_shares
        - market.tranches.junior_reserve_shares
        - crate::constants::MIN_LIQUIDITY;
    let keep = ordinary / 1_000;
    slot += 1;
    remove(&mut market, ordinary - keep, slot).unwrap();
    assert!(market.base_hlp_vault.srlp_shares * 1_000 > market.base_side.shares.srlp_supply * 998);

    // Within days. Months of unpaid hLP funding on so thin an ordinary
    // inventory is a separate limit.
    for later in [1_u64, 1_000, 100_000, 1_000_000] {
        let s = slot + later;
        assert!(!market.clone().advance_one_amm_controller_target(s).unwrap());
        swap(&mut market.clone(), MarketAsset::Base, NAD, s,false).unwrap();
        swap(&mut market.clone(), MarketAsset::Quote, NAD, s,false).unwrap();
        hlp_withdraw(&mut market.clone(), MarketAsset::Base, hlp / 10, s).unwrap();
        remove(&mut market.clone(), keep / 2, s).unwrap();
        add(&mut market.clone(), 100_000 * NAD, s).unwrap();
        hlp_deposit(&mut market.clone(), MarketAsset::Quote, 10_000 * NAD, s).unwrap();
    }
}

/// A relaunched oracle market starts at its own live tail, at its oracle price.
/// The reset clears the old LPs' ceiling and their launch price, and leaves
/// nothing to trade before the relaunch, so no lagged ceiling reaches it.
#[test]
fn relaunched_oracle_market_starts_at_its_live_tail() {
    let mut market = market_with_liquidity(AmmConfig::default());
    market.amm.launch_reference_price_e18 = 3 * PRICE_SCALE / 2;
    market.config.swap_fee_bps = 100;
    market.prepare_amm_for_swap(1).unwrap();
    bind_test_oracle(&mut market, 5_000, PRICE_SCALE);
    // Reserves behind the old LPs' shares grow without new shares, so their
    // ceiling lags the live tail.
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        market.side_mut(asset).credit_reserve(30_000 * NAD, true).unwrap();
    }
    market.checkpoint_amm_neutral_inventory_raw(2, None).unwrap();
    let tail = market.amm.concentrated_curve_cache.tail_liquidity;
    assert!(market.oracle.recognized_tail_liquidity < tail, "the old market carries a lag");
    // Every LP leaves: the reset path.
    let supply = market.base_side.shares.srlp_supply;
    market.remove_liquidity(supply - MIN_LIQUIDITY).unwrap();
    market.finalize_amm_transition_and_observe_risk(3).unwrap();
    assert!(!market.amm.initialized);
    assert_eq!(market.oracle.recognized_ordinary_supply, 0);
    assert_eq!(market.oracle.recognized_tail_liquidity, 0);
    assert!(oracle_test_trade(&mut market, MarketAsset::Quote, NAD).is_err());
    // The guided first deposit takes the oracle ratio from its caps.
    let receipt = market.add_liquidity(1_000 * NAD, 2_000 * NAD).unwrap();
    assert_eq!((receipt.base_reserve_credit, receipt.quote_reserve_credit), (1_000 * NAD, 1_000 * NAD));
    market.finalize_amm_transition_and_observe_risk(4).unwrap();
    let cache = market.amm.concentrated_curve_cache;
    let native = cache.tail_liquidity + cache.concentrated_liquidity;
    assert_eq!(
        market.recognized_oracle_depth(native).unwrap(),
        native,
        "the relaunch did not start at its live tail"
    );
}

/// Beside a frozen vault, with the EMA at the spot price, the daily hLP
/// funding limit counts a deposit into the other vault at the funding it takes.
#[test]
fn the_hlp_limit_counts_what_a_vault_borrows_beside_a_frozen_vault() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};
    for config in [AmmConfig::default(), concentrated_config()] {
        for push in [0_u64, 20_000, 100_000] {
            let mut market = market_with_liquidity(config);
            market.deposit_single_sided(MarketAsset::Base, 500_000 * NAD, 1).unwrap();
            market.deposit_single_sided(MarketAsset::Quote, 100_000 * NAD, 1).unwrap();
            market.prepare_amm_for_swap(2).unwrap();
            market.debt.quote_borrow_index_nad = 3 * NAD as u128;
            market.freeze_negative_hlp_vaults().unwrap();
            assert_eq!(market.amm.frozen_hlp_mask, 1);
            if push > 0 {
                let mut prepared = SwapRequest {
                    current_slot: 2,
                    current_unix_timestamp: 0,
                    asset_in: MarketAsset::Quote,
                    reserve_credit: push * NAD,
                    protocol_fee_bps: 0,
                }
                .prepare(&mut market)
                .unwrap();
                let credit = LeverageSwapFeeCredit::from_total_actual_credit(
                    &prepared.leverage_quote(),
                    prepared.quote.fee.claimable_fee_debit,
                )
                .unwrap();
                prepared
                    .apply(&mut market, SwapCashPolicy::Spot, credit, 2, 0, Default::default(), None)
                    .unwrap();
            }
            let spot = market.current_concentrated_spot_prices_e18().unwrap().unwrap();
            (market.risk.base_price_ema_e18, market.risk.quote_price_ema_e18) = (spot.base_e18, spot.quote_e18);
            (market.risk.base_price_ema_remainder_nad, market.risk.quote_price_ema_remainder_nad) = (0, 0);
            let mut n = market.clone();
            let before = n.quote_hlp_vault.debt_principal;
            let amount = 10_000 * NAD;
            n.deposit_single_sided(MarketAsset::Quote, amount, 1).unwrap();
            n.finalize_amm_transition_and_observe_risk(2).unwrap();
            let added = n.quote_hlp_vault.debt_principal - before;
            let counted = n.hlp_funding_at_ema(MarketAsset::Quote, amount).unwrap();
            assert!(
                added.abs_diff(counted) <= counted / 1_000 + 2,
                "push {push}: counted {counted}, funding {added}"
            );
        }
    }
}

mod formal {
    include!("../formal/swap_fee.rs");
    mod history {
        include!("../formal/history.rs");
        mod center {
            include!("../formal/center.rs");
        }
    }
}
