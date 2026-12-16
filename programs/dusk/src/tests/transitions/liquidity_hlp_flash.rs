use super::*;

/// Raw atoms of the six-decimal fixture tokens, in internal amount units.
fn fixture_atoms_nad(market: &Market, atoms: u128) -> u128 {
    market.normalize_amount(atoms, 6).unwrap()
}

/// An srLP amount's share of LP principal (`curve_reserve`). Paid funding
/// stays in reserve cash, so the live reserve no longer measures principal.
fn srlp_principal_amount(market: &Market, asset: MarketAsset, srlp_amount: u64) -> u64 {
    (u128::from(market.curve_reserve(asset).unwrap()) * u128::from(srlp_amount)
        / u128::from(market.side(asset).shares.srlp_supply)) as u64
}

fn market_for_flash(amplification: u64, target: MarketAsset, funding_bps: u128) -> Market {
    market_for_flash_with_markup(amplification, target, funding_bps, 0)
}

/// A funding payment needs only its protocol share in reserve cash. A
/// protocol markup gives that share a size, so a cash shortage can carry.
fn market_for_flash_with_markup(amplification: u64, target: MarketAsset, funding_bps: u128, markup_bps: u16) -> Market {
    let mut m = Market::current_layout();
    m.protocol_interest_markup_bps = markup_bps;
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000_000_000, 1_000_000_000_000).unwrap();
    m.deposit_single_sided(MarketAsset::Base, 20_000_000_000, 1).unwrap();
    m.deposit_single_sided(MarketAsset::Quote, 20_000_000_000, 1).unwrap();
    m.config.amm.peak_amplification_nad = amplification * NAD;
    m.config.amm.core_half_width_bps = if amplification == 1 { 0 } else { 100 };
    m.config.amm.fade_width_bps = if amplification == 1 { 0 } else { 400 };
    m.config.swap_fee_bps = 30;
    *m.amm = AmmState::default();
    m.prepare_amm_for_swap(1).unwrap();
    m.risk.base_price_ema_e18 = PRICE_SCALE;
    m.risk.quote_price_ema_e18 = PRICE_SCALE;
    m.observe_current_risk(1).unwrap();
    match target {
        MarketAsset::Base => m.debt.quote_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000,
        MarketAsset::Quote => m.debt.base_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000,
    }
    m.recognize_interest(target.opposite()).unwrap();
    m
}

#[test]
fn terminal_hlp_native_recovery_uses_ema_price_smoothed_depth_and_fees() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    fn trade(market: &mut Market, input: MarketAsset, amount: u64, slot: u64) -> u64 {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in: input,
            reserve_credit: amount,
            protocol_fee_bps: 0,
        }
        .prepare(market)
        .unwrap();
        let output = prepared.quote.amount_out;
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
            &prepared.leverage_quote(),
            prepared.quote.fee.claimable_fee_debit,
        )
        .unwrap();
        prepared
            .apply(
                market,
                SwapCashPolicy::Spot,
                credit,
                slot,
                0,
                ProtocolAuctionSplit::default(),
                None,
            )
            .unwrap();
        output
    }

    let recovery = |market: &Market, target, target_claim, borrowed_claim| {
        let output = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in: target,
            reserve_credit: target_claim,
            protocol_fee_bps: 2_000,
        }
        .quote_ema_liquidation(market, &mut None, &mut Default::default())
        .unwrap()
        .amount_out;
        borrowed_claim + output
    };

    for amplification in [1, 4, 10] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = market_for_flash(amplification, target, 15_000);
            let target_claim = 10_000_000_000;
            let borrowed_claim = 3_000_000_000;
            let baseline = recovery(&market, target, target_claim, borrowed_claim);
            let spot_before = market.current_concentrated_spot_price_e18().unwrap().unwrap();

            trade(&mut market, target, 50_000_000_000, 1);
            assert_ne!(spot_before, market.current_concentrated_spot_price_e18().unwrap().unwrap());
            assert_eq!(
                recovery(&market, target, target_claim, borrowed_claim),
                baseline,
                "same-slot spot changed terminal recovery: amp={amplification} target={target:?}"
            );

            let mut shallower = market.clone();
            shallower.risk.curve_depth_ema_nad /= 2;
            assert!(
                recovery(&shallower, target, target_claim, borrowed_claim) < baseline,
                "smoothed depth did not affect terminal recovery: amp={amplification} target={target:?}"
            );

            let mut fee_free = market.clone();
            fee_free.config.swap_fee_bps = 0;
            assert!(
                recovery(&fee_free, target, target_claim, borrowed_claim) > baseline,
                "full swap fee was not charged: amp={amplification} target={target:?}"
            );

            let vault = match target {
                MarketAsset::Base => market.base_hlp_vault,
                MarketAsset::Quote => market.quote_hlp_vault,
            };
            let actual_target_claim = engine::srlp_live_underlying_amount(&market, target, vault.srlp_shares).unwrap();
            let actual_borrowed_claim =
                engine::srlp_live_underlying_amount(&market, target.opposite(), vault.srlp_shares).unwrap();
            let expected = recovery(&market, target, actual_target_claim, actual_borrowed_claim);
            let plan = market
                .clone()
                .prepare_terminal_hlp_waterfall(target, 1, 0, 2_000)
                .unwrap();
            assert_eq!(plan.reference_recovery(), expected);
        }
    }
}

#[test]
fn terminal_hlp_eligibility_refreshes_ema_to_the_current_slot() {
    let target = MarketAsset::Base;
    let mut market = market_for_flash(4, target, 5_000);
    let vault = market.base_hlp_vault;
    let borrowed = target.opposite();
    let debt = u64::try_from(Debt::shares_to_debt(
        vault.debt_shares,
        market.debt.borrow_index(borrowed),
    )
    .unwrap())
    .unwrap();
    let target_claim = engine::srlp_live_underlying_amount(&market, target, vault.srlp_shares).unwrap();
    let borrowed_claim = engine::srlp_live_underlying_amount(&market, borrowed, vault.srlp_shares).unwrap();

    // Model an old low-price snapshot whose cached observation has already
    // recovered. Advancing the market clock must refresh the EMA used by both
    // terminal paths even when no separate risk-observation instruction ran.
    market.risk.base_price_ema_e18 = PRICE_SCALE / 2;
    market.risk.quote_price_ema_e18 = 2 * PRICE_SCALE;
    market.risk.directional_base_price_ema_e18 = PRICE_SCALE / 2;
    market.risk.directional_quote_price_ema_e18 = 2 * PRICE_SCALE;
    market.risk.cached_spot_base_price_e18 = PRICE_SCALE;
    market.risk.cached_spot_quote_price_e18 = PRICE_SCALE;
    market.risk.last_snapshot_slot = 1;
    market.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    market.last_update_slot = 100_000;
    market.advance_amm_clock(100_000).unwrap();

    let stale_target_value = Price::value_at(
        market
            .normalize_amount(u128::from(target_claim), market.side(target).asset_decimals)
            .unwrap(),
        PRICE_SCALE / 2,
        Rounding::Down,
    )
    .unwrap();
    let stale_target_value = market
        .denormalize_amount_floor(stale_target_value, market.side(borrowed).asset_decimals)
        .unwrap();
    assert!(borrowed_claim + stale_target_value <= debt);

    let refreshed = market
        .hlp_ema_collateral_value_in_borrowed(target, target_claim, borrowed_claim, Some(100_000))
        .unwrap();
    assert!(refreshed > debt);
    let fee = LeverageCollateralFee::default();
    assert!(market
        .prepare_terminal_hlp_waterfall(target, 100_000, 0, 0)
        .is_err());
    assert!(!market.quote_hlp_flash_recovery(target, fee, fee).unwrap().full);
}

#[test]
fn solvent_vault_can_get_funded_rescue_before_critical_gap() {
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = market_for_flash(4, target, 100);
        let fee = LeverageCollateralFee::default();
        let early = market.quote_hlp_flash_recovery(target, fee, fee).unwrap();
        assert!(!early.full);
        assert!(early.payment > 0 && early.collateral_debit > 0);
        // Freeze it the way the program does, with its carve-out: a bare mask
        // bit moves the priced point, which the rescue band now notices.
        let basis = market.hlp_curve_basis_from_reserves_nad(market.curve_reserves_nad().unwrap()).unwrap();
        market.freeze_hlp_vault_from_basis(target, &basis).unwrap();
        let quote = market.quote_hlp_flash_recovery(target, fee, fee).unwrap();
        assert!(!quote.full);
        assert!(quote.payment > 0 && quote.collateral_debit > 0);

        let mut fully_backed = market_for_flash(4, target, 0);
        let basis = fully_backed.hlp_curve_basis_from_reserves_nad(fully_backed.curve_reserves_nad().unwrap()).unwrap();
        fully_backed.freeze_hlp_vault_from_basis(target, &basis).unwrap();
        let quote = fully_backed.quote_hlp_flash_recovery(target, fee, fee).unwrap();
        assert!(!quote.full);
        assert!(quote.payment > 0 && quote.collateral_debit > 0);
        fully_backed.begin_hlp_flash_recovery(quote).unwrap();
        fully_backed.settle_hlp_flash_recovery(quote, 2).unwrap();
        assert_eq!(fully_backed.amm.frozen_hlp_mask, 0);
        fully_backed.assert_market_invariants().unwrap();
    }
}

#[test]
fn flash_recovery_preserves_other_holders_and_restores_hedge() {
    for amp in [1, 4, 10] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for funding_bps in [50, 100, 500, 1250, 2500, 7500] {
                let mut m = market_for_flash(amp, target, funding_bps);
                let fee = LeverageCollateralFee::default();
                let q = m.quote_hlp_flash_recovery(target, fee, fee).unwrap();
                let before = m.clone();
                let cash = m.side(target).reserves.cash_reserve;
                m.begin_hlp_flash_recovery(q).unwrap();
                assert_eq!(m.side(target).reserves.cash_reserve, cash - q.collateral_debit);
                assert_eq!(m.curve_reserves_nad().unwrap(), before.curve_reserves_nad().unwrap());
                assert!(m.deposit_single_sided(target, 1_000_000, 1).is_err());
                assert!(m.withdraw_single_sided(target, 1_000_000).is_err());
                let prices = current_hlp_curve_prices(&m).unwrap();
                let other = target.opposite();
                let other_nav = engine::hlp_share_nav_nad_with_prices(&m, other, prices).unwrap();
                let own_nav = engine::hlp_share_nav_nad_with_prices(&m, target, prices).unwrap();
                let expected = own_nav + engine::asset_value_in_target_nad_with_prices(&m, prices, other, q.reserve_credit, target).unwrap()
                    - m.normalize_amount(u128::from(q.collateral_debit), m.side(target).asset_decimals).unwrap();
                let ordinary = m.base_side.shares.srlp_supply - m.base_hlp_vault.srlp_shares - m.quote_hlp_vault.srlp_shares;
                let ordinary_value = |m: &Market| [MarketAsset::Base, MarketAsset::Quote].into_iter().map(|asset| {
                    engine::asset_value_in_target_nad_with_prices(m, prices, asset, srlp_principal_amount(m, asset, ordinary), MarketAsset::Quote).unwrap()
                }).sum::<u128>();
                let ordinary_before = ordinary_value(&m);
                m.settle_hlp_flash_recovery(q, 1).unwrap_or_else(|e| panic!("amp={amp} target={target:?} funding={funding_bps}: {e}"));
                assert!(engine::hlp_share_nav_nad_with_prices(&m, other, prices).unwrap().abs_diff(other_nav) < fixture_atoms_nad(&m, 100));
                assert!(engine::hlp_share_nav_nad_with_prices(&m, target, prices).unwrap().abs_diff(expected) < fixture_atoms_nad(&m, 100));
                assert!(ordinary_value(&m).abs_diff(ordinary_before) < fixture_atoms_nad(&m, 100));
                for t in [MarketAsset::Base, MarketAsset::Quote] {
                    let v = if t == MarketAsset::Base { m.base_hlp_vault } else { m.quote_hlp_vault };
                    let claim = srlp_principal_amount(&m, t.opposite(), v.srlp_shares);
                    let debt = Debt::shares_to_debt(v.debt_shares, m.debt.borrow_index(t.opposite())).unwrap();
                    assert!(debt.abs_diff(u128::from(claim)) <= 1);
                    assert_eq!(m.side(t).reserves.flash_receivable, 0);
                    assert_eq!(v.flash_collateral_debit, 0);
                }
                m.assert_market_invariants().unwrap();
            }
        }
    }
}

#[test]
fn terminal_flash_composes_with_same_market_swap() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    for amp in [1, 4, 10] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = market_for_flash(amp, target, 15_000);
            let fee = LeverageCollateralFee::default();
            let quote = market.quote_hlp_flash_recovery(target, fee, fee).unwrap();
            assert!(quote.full);
            let vault = if target == MarketAsset::Base {
                market.base_hlp_vault
            } else {
                market.quote_hlp_vault
            };
            let debt = u64::try_from(Debt::shares_to_debt(
                vault.debt_shares,
                market.debt.borrow_index(target.opposite()),
            )
            .unwrap())
            .unwrap();
            let expected_loss = LiquidationLossAllocation::quote(vault.debt_principal, debt, quote.borrowed_claim + quote.reserve_credit)
            .unwrap();
            market.begin_hlp_flash_recovery(quote).unwrap();
            assert!(market.hlp_frozen(target));

            // Model a liquidator routing part of the released collateral back
            // through Dusk before delivering the fixed borrowed-token payment.
            let mut swap = SwapRequest {
                current_slot: 1,
                current_unix_timestamp: 0,
                asset_in: target,
                reserve_credit: 1_000_000_000,
                protocol_fee_bps: 0,
            }
            .prepare(&mut market)
            .unwrap();
            let credit = LeverageSwapFeeCredit::from_total_actual_credit(
                &swap.leverage_quote(),
                swap.quote.fee.claimable_fee_debit,
            )
            .unwrap();
            swap.apply(
                &mut market,
                SwapCashPolicy::Spot,
                credit,
                1,
                0,
                ProtocolAuctionSplit::default(),
                None,
            )
            .unwrap();

            let settlement = market
                .settle_terminal_hlp_flash(quote, u64::MAX, 1)
                .unwrap_or_else(|error| panic!("amp={amp} target={target:?}: {error}"));
            assert_eq!(settlement.loss, expected_loss);
            assert_eq!(market.side(target).reserves.flash_receivable, 0);
            assert!(!market.hlp_frozen(target));
            market.assert_market_invariants().unwrap();
        }
    }
}

#[test]
fn terminal_flash_clears_frozen_vault_before_receipt_exit() {
    let mut market = market_for_flash(4, MarketAsset::Base, 15_000);
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    let fee = LeverageCollateralFee::default();
    let quote = market.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
    assert!(quote.full);
    let receipt_supply = market.base_hlp_vault.hlp_supply;
    market.begin_hlp_flash_recovery(quote).unwrap();
    market.settle_terminal_hlp_flash(quote, u64::MAX, 2).unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 0);
    let exit = market.withdraw_single_sided(MarketAsset::Base, receipt_supply).unwrap();
    assert_eq!(exit.target_amount_out, 0);
    assert_eq!(exit.hlp_supply, 0);
    market.assert_market_invariants().unwrap();
}

/// A frozen vault's partial rescue waits for spot to sit near its risk EMAs
/// (Nemesis N120R3-HLP-01). Lets every EMA follow a genuine move first.
fn let_the_emas_follow_spot(market: &mut Market, slot: u64) {
    market.config.ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    market.config.directional_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    market.last_update_slot = slot;
    market.advance_amm_clock(slot).unwrap();
    market.observe_current_risk(slot).unwrap();
}

#[test]
fn solvent_recovery_of_frozen_vault_must_repay_debt_and_unfreeze() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    for amp in [1, 4, 10] {
    let mut market = market_for_flash(amp, MarketAsset::Base, 10_500);
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    let mut trade = SwapRequest { current_slot: 2, current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote, reserve_credit: if amp == 1 { 300_000_000_000 } else { 500_000_000_000 }, protocol_fee_bps: 0 }
        .prepare(&mut market).unwrap();
    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&trade.leverage_quote(),
        trade.quote.fee.claimable_fee_debit).unwrap();
    trade.apply(&mut market, SwapCashPolicy::Spot, credit, 2, 0,
        ProtocolAuctionSplit::default(), None).unwrap();
    let_the_emas_follow_spot(&mut market, 100_000);
    let fee = LeverageCollateralFee::default();
    let quote = market.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee)
        .unwrap_or_else(|e| panic!("amp={amp}: {e}"));
    assert!(!quote.full);
    let prices = current_hlp_curve_prices(&market).unwrap();
    let ordinary_shares = market.base_side.shares.srlp_supply
        - market.base_hlp_vault.srlp_shares - market.quote_hlp_vault.srlp_shares;
    let ordinary_value = |m: &Market| [MarketAsset::Base, MarketAsset::Quote].into_iter().map(|asset| {
        engine::asset_value_in_target_nad_with_prices(m, prices, asset,
            srlp_principal_amount(m, asset, ordinary_shares), MarketAsset::Quote).unwrap()
    }).sum::<u128>();
    let ordinary_before = ordinary_value(&market);
    let healthy_nav_before = engine::hlp_share_nav_nad_with_prices(&market, MarketAsset::Quote, prices).unwrap();
    let debt_before = Debt::shares_to_debt(market.base_hlp_vault.debt_shares,
        market.debt.quote_borrow_index_nad).unwrap();
    market.begin_hlp_flash_recovery(quote).unwrap();
    market.settle_hlp_flash_recovery(quote, 100_000).unwrap();
    assert!(ordinary_value(&market).abs_diff(ordinary_before) < fixture_atoms_nad(&market, 100));
    let healthy_nav_after = engine::hlp_share_nav_nad_with_prices(&market, MarketAsset::Quote, prices).unwrap();
    assert!(healthy_nav_after.abs_diff(healthy_nav_before) < fixture_atoms_nad(&market, 100));
    let debt_after = Debt::shares_to_debt(market.base_hlp_vault.debt_shares,
        market.debt.quote_borrow_index_nad).unwrap();
    assert!(debt_after < debt_before);
    assert_eq!(market.amm.frozen_hlp_mask, 0);
    let exit = market.withdraw_single_sided(MarketAsset::Base, market.base_hlp_vault.hlp_supply / 10).unwrap();
    assert!(exit.target_amount_out > 0);
    market.assert_market_invariants().unwrap();
    }
}

#[test]
fn flash_receivables_compose_with_same_market_swaps_and_independent_recovery() {
    use crate::transitions::amm::SwapRequest;
    use crate::transitions::liquidity::SwapCashPolicy;
    use crate::transitions::LeverageSwapFeeCredit;
    for amp in [1, 4, 10] {
        let mut m = market_for_flash(amp, MarketAsset::Base, 2500);
        m.debt.base_borrow_index_nad = u128::from(NAD) * 5 / 4;
        let fee = LeverageCollateralFee::default();
        let a = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        let b = m.quote_hlp_flash_recovery(MarketAsset::Quote, fee, fee).unwrap();
        m.begin_hlp_flash_recovery(a).unwrap();
        m.begin_hlp_flash_recovery(b).unwrap();
        let mut swap = SwapRequest { current_slot: 1, current_unix_timestamp: 0,
            asset_in: MarketAsset::Base, reserve_credit: 1_000_000_000, protocol_fee_bps: 0,
        }.prepare(&mut m).unwrap();
        assert_eq!(swap.quote.recovery.bonus_output, 0, "no second incentive for an active flash recovery");
        let quote = swap.leverage_quote();
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, swap.quote.fee.claimable_fee_debit).unwrap();
        swap.apply(&mut m, SwapCashPolicy::Spot, credit, 1, 0, ProtocolAuctionSplit::default(), None).unwrap();
        let cash_after_swap = m.base_side.reserves.cash_reserve;
        m.settle_hlp_flash_recovery(a, 1).unwrap();
        assert_eq!(m.quote_hlp_vault.flash_collateral_debit, b.collateral_debit);
        m.settle_hlp_flash_recovery(b, 1).unwrap();
        assert!(m.base_side.reserves.cash_reserve >= cash_after_swap);
        assert_eq!(m.base_side.reserves.flash_receivable, 0);
        assert_eq!(m.quote_side.reserves.flash_receivable, 0);
        m.assert_market_invariants().unwrap();
    }
}

#[test]
fn spot_swap_carries_hlp_interest_when_cash_only_covers_trader_output() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    for amp in [1, 4] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for compounding_bps in [0, 10_000] {
            let mut market = market_for_flash_with_markup(amp, target, 100, 10_000);
            market.config.amm.compounding_fee_bps = compounding_bps;
            let borrowed = target.opposite();
            let principal = 1_019_050_000_000_u64;
            match borrowed {
                MarketAsset::Base => {
                    market.debt.fixed_base_shares = u128::from(principal);
                    market.debt.fixed_base_principal = principal;
                }
                MarketAsset::Quote => {
                    market.debt.fixed_quote_shares = u128::from(principal);
                    market.debt.fixed_quote_principal = principal;
                }
            }
            let public_interest = market.public_unpaid_interest(borrowed).unwrap() as u64;
            market.side_mut(borrowed).reserves.cash_reserve -= principal;
            market.side_mut(borrowed).reserves.live_reserve += u128::from(public_interest);
            market.recognize_interest(borrowed).unwrap();
            market.assert_market_invariants().unwrap();
            let vault_before = if target == MarketAsset::Base { market.base_hlp_vault } else { market.quote_hlp_vault };
            let debt_before = Debt::shares_to_debt(vault_before.debt_shares, market.debt.borrow_index(borrowed)).unwrap();
            let interest_before = debt_before - u128::from(vault_before.debt_principal);
            let mut swap = SwapRequest {
                current_slot: 1,
                current_unix_timestamp: 0,
                asset_in: target,
                reserve_credit: 900_000_000,
                protocol_fee_bps: 0,
            }
            .prepare(&mut market)
            .unwrap_or_else(|e| panic!("amp={amp} target={target:?} prepare: {e}"));
            let quote = swap.leverage_quote();
            let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, swap.quote.fee.claimable_fee_debit).unwrap();
            let output = swap.quote.gross_amount_out;
            let trader_output = swap.quote.amount_out;
            let cash_before = market.side(borrowed).reserves.cash_reserve;
            let protocol_share = market.side(borrowed).fees.ledger.protocol_share(interest_before as u64).unwrap();
            assert!(cash_before >= output);
            assert!(cash_before - output < protocol_share,
                "amp={amp} target={target:?} cash={cash_before} output={output} protocol share={protocol_share}");
            let result = swap.apply(&mut market, SwapCashPolicy::Spot, credit, 1, 0,
                ProtocolAuctionSplit::default(), None)
                .unwrap_or_else(|e| panic!("amp={amp} target={target:?} apply: {e}"));
            let vault_after = if target == MarketAsset::Base { market.base_hlp_vault } else { market.quote_hlp_vault };
            let debt_after = Debt::shares_to_debt(vault_after.debt_shares, market.debt.borrow_index(borrowed)).unwrap();
            assert_eq!(debt_after - u128::from(vault_after.debt_principal), interest_before);
            assert_eq!(market.side(borrowed).reserves.cash_reserve, cash_before - output);
            assert_eq!(result.base_rebalance.interest_paid + result.quote_rebalance.interest_paid, 0);
            market.assert_market_invariants().unwrap();

            // A keeper can instead supply the missing token atomically while
            // the original cash shortage persists.
            let mut rescued = market.clone();
            let fee = LeverageCollateralFee::default();
            let rescue = rescued.quote_hlp_flash_recovery(target, fee, fee).unwrap();
            assert!(!rescue.full);
            rescued.begin_hlp_flash_recovery(rescue).unwrap();
            rescued.settle_hlp_flash_recovery(rescue, 2).unwrap();
            let rescued_vault = if target == MarketAsset::Base { rescued.base_hlp_vault } else { rescued.quote_hlp_vault };
            let rescued_debt = Debt::shares_to_debt(rescued_vault.debt_shares, rescued.debt.borrow_index(borrowed)).unwrap();
            assert_eq!(rescued_debt, u128::from(rescued_vault.debt_principal));
            rescued.assert_market_invariants().unwrap();

            // Crossing the cash threshold must not let a same-slot trader
            // extract target tokens by reversing the ordinary spot swap.
            let mut reversed = market.clone();
            let mut reverse = SwapRequest {
                current_slot: 1,
                current_unix_timestamp: 0,
                asset_in: borrowed,
                reserve_credit: trader_output,
                protocol_fee_bps: 0,
            }
            .prepare(&mut reversed).unwrap();
            let reverse_user_output = reverse.quote.amount_out;
            let reverse_quote = reverse.leverage_quote();
            let reverse_credit = LeverageSwapFeeCredit::from_total_actual_credit(
                &reverse_quote, reverse.quote.fee.claimable_fee_debit,
            ).unwrap();
            reverse.apply(&mut reversed, SwapCashPolicy::Spot, reverse_credit, 1, 0,
                ProtocolAuctionSplit::default(), None).unwrap();
            assert!(reverse_user_output <= 900_000_000,
                "amp={amp} target={target:?} compounding={compounding_bps} round trip output={reverse_user_output}");
            reversed.assert_market_invariants().unwrap();

            // A later trade replenishes the borrowed asset. Interest remains
            // indexed until a subsequent safe settlement pays it once.
            let mut replenish = SwapRequest {
                current_slot: 2,
                current_unix_timestamp: 0,
                asset_in: borrowed,
                reserve_credit: 1_000_000_000,
                protocol_fee_bps: 0,
            }
            .prepare(&mut market)
            .unwrap_or_else(|e| panic!("amp={amp} target={target:?} replenish prepare: {e}"));
            let replenish_quote = replenish.leverage_quote();
            let replenish_credit = LeverageSwapFeeCredit::from_total_actual_credit(
                &replenish_quote, replenish.quote.fee.claimable_fee_debit,
            ).unwrap();
            replenish.apply(&mut market, SwapCashPolicy::Spot, replenish_credit, 2, 0,
                ProtocolAuctionSplit::default(), None)
                .unwrap_or_else(|e| panic!("amp={amp} target={target:?} replenish apply: {e}"));
            market.assert_market_invariants().unwrap();

            // Inventory and writeoff flows rebuild the hLP endpoint from an
            // already materialized market instead of consuming the swap plan.
            let mut rebuilt = market.clone();
            let current = crate::transitions::liquidity::prepare_concentrated_hlp_transition_at_current_state(&rebuilt)
                .unwrap_or_else(|e| panic!("amp={amp} target={target:?} rebuild: {e}"));
            current.consume(&mut rebuilt, crate::transitions::ProtocolCash::Required)
                .unwrap_or_else(|e| panic!("amp={amp} target={target:?} rebuild consume: {e}"));
            rebuilt.assert_market_invariants().unwrap();

            let mut settle = SwapRequest {
                current_slot: 3,
                current_unix_timestamp: 0,
                asset_in: target,
                reserve_credit: 100_000_000,
                protocol_fee_bps: 0,
            }
            .prepare(&mut market)
            .unwrap_or_else(|e| panic!("amp={amp} target={target:?} settle prepare: {e}"));
            let settle_quote = settle.leverage_quote();
            let settle_credit = LeverageSwapFeeCredit::from_total_actual_credit(
                &settle_quote, settle.quote.fee.claimable_fee_debit,
            ).unwrap();
            let settled = settle.apply(&mut market, SwapCashPolicy::Spot, settle_credit, 3, 0,
                ProtocolAuctionSplit::default(), None)
                .unwrap_or_else(|e| panic!("amp={amp} target={target:?} settle apply: {e}"));
            assert!(settled.base_rebalance.interest_paid + settled.quote_rebalance.interest_paid > 0);
            let final_vault = if target == MarketAsset::Base { market.base_hlp_vault } else { market.quote_hlp_vault };
            let final_debt = Debt::shares_to_debt(final_vault.debt_shares, market.debt.borrow_index(borrowed)).unwrap();
            assert_eq!(final_debt, u128::from(final_vault.debt_principal));
            market.assert_market_invariants().unwrap();
            }
        }
    }
}

#[test]
fn cash_constrained_swap_carries_both_hlp_funding_liabilities() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    for amp in [1, 4] {
        let mut market = market_for_flash_with_markup(amp, MarketAsset::Base, 100, 10_000);
        market.debt.base_borrow_index_nad = u128::from(NAD) * 101 / 100;
        let principal = 1_019_050_000_000_u64;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            match asset {
                MarketAsset::Base => {
                    market.debt.fixed_base_shares = u128::from(principal);
                    market.debt.fixed_base_principal = principal;
                }
                MarketAsset::Quote => {
                    market.debt.fixed_quote_shares = u128::from(principal);
                    market.debt.fixed_quote_principal = principal;
                }
            }
            let public_interest = market.public_unpaid_interest(asset).unwrap() as u64;
            market.side_mut(asset).reserves.cash_reserve -= principal;
            market.side_mut(asset).reserves.live_reserve += u128::from(public_interest);
            market.recognize_interest(asset).unwrap();
        }
        market.assert_market_invariants().unwrap();
        let due_before = [MarketAsset::Base, MarketAsset::Quote].map(|target| {
            let vault = if target == MarketAsset::Base { market.base_hlp_vault } else { market.quote_hlp_vault };
            Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(target.opposite())).unwrap()
                - u128::from(vault.debt_principal)
        });
        let mut swap = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Base,
            reserve_credit: 900_000_000,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market).unwrap();
        let quote = swap.leverage_quote();
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, swap.quote.fee.claimable_fee_debit).unwrap();
        let result = swap.apply(&mut market, SwapCashPolicy::Spot, credit, 1, 0,
            ProtocolAuctionSplit::default(), None).unwrap();
        assert_eq!(result.base_rebalance.interest_paid, 0);
        assert_eq!(result.quote_rebalance.interest_paid, 0);
        for (i, target) in [MarketAsset::Base, MarketAsset::Quote].into_iter().enumerate() {
            let vault = if target == MarketAsset::Base { market.base_hlp_vault } else { market.quote_hlp_vault };
            let due = Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(target.opposite())).unwrap()
                - u128::from(vault.debt_principal);
            assert_eq!(due, due_before[i]);
        }
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn terminal_flash_closes_principal_loss_and_unpaid_interest_without_external_coverage() {
    for amp in [1, 4, 10] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for principal_loss in [false, true] {
                let mut m = market_for_flash(amp, target, 15_000);
                if principal_loss {
                    // Model an existing pooled principal writeoff, which has
                    // already reduced both asset claims without returning cash.
                    let pricing = m.pricing_point_before_loss().unwrap();
                    for asset in [MarketAsset::Base, MarketAsset::Quote] {
                        m.side_mut(asset).reserves.cash_reserve -= 800_000_000_000;
                        m.side_mut(asset).reserves.live_reserve -= 800_000_000_000;
                    }
                    m.rebase_concentrated_curve_after_terminal_hlp_loss(pricing).unwrap();
                }
                let fee = LeverageCollateralFee::default();
                let q = m.quote_hlp_flash_recovery(target, fee, fee).unwrap();
                assert!(q.full);
                let v = if target == MarketAsset::Base { m.base_hlp_vault } else { m.quote_hlp_vault };
                let borrowed = target.opposite();
                let debt = Debt::shares_to_debt(v.debt_shares, m.debt.borrow_index(borrowed)).unwrap() as u64;
                let expected = LiquidationLossAllocation::quote(v.debt_principal, debt,
                    q.borrowed_claim + q.reserve_credit).unwrap();
                m.begin_hlp_flash_recovery(q).unwrap();
                let r = m.settle_terminal_hlp_flash(q, u64::MAX, 1)
                    .unwrap_or_else(|e| panic!("amp={amp} target={target:?} loss={principal_loss}: {e}"));
                assert_eq!(r.loss, expected);
                assert_eq!(r.loss.principal_repaid + r.loss.principal_written_off, v.debt_principal);
                if !principal_loss { assert_eq!(r.loss.principal_written_off, 0); }
                assert_eq!(r.loss.interest_paid + r.loss.interest_canceled, debt - v.debt_principal);
                let closed = if target == MarketAsset::Base { m.base_hlp_vault } else { m.quote_hlp_vault };
                assert_eq!(closed.hlp_supply, v.hlp_supply);
                assert_eq!(closed.srlp_shares, 0);
                assert_eq!(closed.debt_shares, 0);
                assert_eq!(closed.flash_collateral_debit, 0);
                assert_eq!(m.side(target).reserves.flash_receivable, 0);
                m.assert_market_invariants().unwrap();
            }
        }
    }
}

#[test]
fn partial_flash_payment_covers_the_released_collateral() {
    let fee = LeverageCollateralFee::default();
    let mut checked = 0;
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        for funding_bps in [300, 600, 1_200, 2_400] {
            let market = market_for_flash(4, target, funding_bps);
            let Ok(quote) = market.quote_hlp_flash_recovery(target, fee, fee) else {
                continue;
            };
            if quote.full {
                continue;
            }
            let risk = market.current_risk().unwrap();
            let reference = match target {
                MarketAsset::Base => risk.base_price_ema_e18,
                MarketAsset::Quote => risk.quote_price_ema_e18,
            };
            let released_nad = market
                .normalize_amount(u128::from(quote.collateral_credit), market.side(target).asset_decimals)
                .unwrap();
            let owed_nad = crate::math::mul_div_ceil_u128(
                Price::value_at(released_nad, reference, Rounding::Up).unwrap(),
                u128::from(BPS_DENOMINATOR - quote.discount_bps),
                u128::from(BPS_DENOMINATOR),
            )
            .unwrap();
            let owed = market
                .denormalize_amount_ceil(owed_nad, market.side(target.opposite()).asset_decimals)
                .unwrap();
            assert!(owed <= quote.reserve_credit, "{target:?} {funding_bps}: {owed} > {}", quote.reserve_credit);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

/// Both terminal closes keep the priced point from before the close, scaled
/// down its price ray only as far as the inventory left requires. Paid
/// funding, recovered collateral and written-off debt change what LPs own, not
/// the price (losses never move the price; Nemesis N120R3-HLP-02, S2).
#[test]
fn terminal_paths_keep_the_pre_close_point() {
    for flash in [false, true] {
        for amplification in [1, 4, 10] {
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                let mut market = market_for_flash(amplification, target, 15_000);
                let before = market.ordinary_curve_point_nad().unwrap();
                let spot = base_spot(&market);
                let interest_paid = if flash {
                    let fee = LeverageCollateralFee::default();
                    let quote = market.quote_hlp_flash_recovery(target, fee, fee).unwrap();
                    assert!(quote.full);
                    market.begin_hlp_flash_recovery(quote).unwrap();
                    let receipt = market
                        .settle_terminal_hlp_flash(quote, u64::MAX, 1)
                        .unwrap();
                    assert_eq!(receipt.loss.principal_written_off, 0);
                    receipt.loss.interest_paid
                } else {
                    let plan = market
                        .prepare_terminal_hlp_waterfall(target, 1, 0, 0)
                        .unwrap();
                    let receipt = plan.consume(&mut market, u64::MAX).unwrap();
                    // No principal is lost; only canceled interest or an
                    // unfunded bounty can reach the waterfall.
                    assert!(receipt.socialized_loss <= receipt.interest_canceled + receipt.caller_bounty);
                    receipt.interest_paid
                };
                assert!(interest_paid > 0);
                let point = market.ordinary_curve_point_nad().unwrap();
                let expected = before.within_inventory(market.ordinary_inventory_point_nad().unwrap()).unwrap();
                assert_eq!(point, expected, "flash={flash} amp={amplification} target={target:?}");
                let after = base_spot(&market);
                assert!(
                    after.abs_diff(spot) <= spot / 1_000_000_000,
                    "flash={flash} amp={amplification} target={target:?}: spot {spot} -> {after}"
                );
                market.assert_market_invariants().unwrap();
            }
        }
    }
}

/// Both terminal paths keep paid funding in reserve cash: only its protocol
/// share leaves cash (plus the native caller bounty, paid from pool cash).
#[test]
fn terminal_paths_keep_paid_funding_in_cash() {
    for flash in [false, true] {
        for markup in [0_u16, 2_000] {
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                let mut market = market_for_flash(1, target, 0);
                market.protocol_interest_markup_bps = markup;
                let borrowed = target.opposite();
                // The same funding as `market_for_flash(1, target, 15_000)`,
                // credited at this markup.
                match borrowed {
                    MarketAsset::Base => market.debt.base_borrow_index_nad += u128::from(NAD) * 15_000 / 10_000,
                    MarketAsset::Quote => market.debt.quote_borrow_index_nad += u128::from(NAD) * 15_000 / 10_000,
                }
                market.recognize_interest(borrowed).unwrap();
                assert!(market.side(borrowed).fees.ledger.funding_recognized > 0);
                let cash = market.side(borrowed).reserves.cash_reserve;
                let (paid, protocol, cash_after_expected) = if flash {
                    let none = LeverageCollateralFee::default();
                    let quote = market.quote_hlp_flash_recovery(target, none, none).unwrap();
                    market.begin_hlp_flash_recovery(quote).unwrap();
                    let receipt = market.settle_terminal_hlp_flash(quote, u64::MAX, 1).unwrap();
                    let own = if target == MarketAsset::Base { receipt.base } else { receipt.quote };
                    (receipt.loss.interest_paid, own.protocol_paid, cash + quote.reserve_credit - own.protocol_paid)
                } else {
                    let plan = market.prepare_terminal_hlp_waterfall(target, 1, 0, 0).unwrap();
                    let receipt = plan.consume(&mut market, u64::MAX).unwrap();
                    (
                        receipt.interest_paid,
                        receipt.protocol_paid,
                        cash - receipt.protocol_paid - receipt.caller_bounty,
                    )
                };
                assert!(paid > 0, "flash={flash} target={target:?}");
                assert!(protocol <= paid);
                assert_eq!(protocol == 0, markup == 0, "flash={flash} target={target:?}");
                assert_eq!(market.side(borrowed).reserves.cash_reserve, cash_after_expected);
                assert_eq!(market.side(borrowed).fees.ledger.funding_recognized, 0);
                market.assert_market_invariants().unwrap();
            }
        }
    }
}

/// A frozen vault that recovers instead of closing owes nothing beyond its
/// debt: the interest it held for its creditors while frozen is published
/// to its holders when the recovery unfreezes it, without moving `credited`.
#[test]
fn recovery_releases_interest_held_while_frozen() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    let mut market = market_for_flash(4, MarketAsset::Base, 10_500);
    market.freeze_negative_hlp_vaults().unwrap();
    assert_eq!(market.amm.frozen_hlp_mask, 1);
    // Base public interest accrues while the base vault is frozen.
    let borrowed = 100_000_000_000;
    let shares = Debt::debt_to_shares(borrowed, market.debt.base_borrow_index_nad).unwrap();
    market.debt.fixed_base_shares += shares;
    market.debt.fixed_base_principal += borrowed;
    market.base_side.reserves.cash_reserve -= borrowed;
    let before = market.public_unpaid_interest(MarketAsset::Base).unwrap();
    market.debt.base_borrow_index_nad = market.debt.base_borrow_index_nad * 12 / 10;
    let accrued = market.public_unpaid_interest(MarketAsset::Base).unwrap() - before;
    market.base_side.reserves.live_reserve += accrued;
    let index_before = market.base_hlp_vault.base_interest_growth_index_q64;
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    let held = market.base_hlp_vault.held_base_interest;
    assert!(held > 0);
    assert_eq!(market.base_hlp_vault.base_interest_growth_index_q64, index_before);
    // The pool recovers enough for a funded recovery of the vault.
    let mut trade = SwapRequest { current_slot: 2, current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote, reserve_credit: 500_000_000_000, protocol_fee_bps: 0 }
        .prepare(&mut market).unwrap();
    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&trade.leverage_quote(),
        trade.quote.fee.claimable_fee_debit).unwrap();
    trade.apply(&mut market, SwapCashPolicy::Spot, credit, 2, 0, ProtocolAuctionSplit::default(), None).unwrap();
    let_the_emas_follow_spot(&mut market, 100_000);
    let fee = LeverageCollateralFee::default();
    let quote = market.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
    assert!(!quote.full);
    let credited = market.base_side.fees.ledger.credited;
    let supply = market.base_hlp_vault.hlp_supply;
    market.begin_hlp_flash_recovery(quote).unwrap();
    market.settle_hlp_flash_recovery(quote, 100_000).unwrap();
    assert_eq!(market.amm.frozen_hlp_mask & 1, 0);
    assert_eq!(market.base_hlp_vault.held_interest(MarketAsset::Base), (0, 0));
    assert_eq!(market.base_side.fees.ledger.credited, credited);
    // Published to the holders' index: claimable by the vault's holders.
    let growth = market.base_hlp_vault.base_interest_growth_index_q64 - index_before;
    let published = growth * u128::from(supply) / crate::constants::YIELD_GROWTH_SCALE_Q64;
    assert!(u128::from(held) - published <= 1, "held {held} published {published}");
    market.assert_market_invariants().unwrap();
}

// ---------------------------------------------------------------------------
// Nemesis N120R3-HLP-01: a frozen vault's partial rescue at a pushed spot.
// A frozen vault is judged and settled on its claims at the EMA point (on a
// guided curve, the point a fee-free swap reaches: C1), its short and the
// payment valued at the symmetric EMA; settle keeps the pricing point, and the
// quote runs only within 1% of the EMAs (C2).
// ---------------------------------------------------------------------------

/// (peak amplification, oracle weight in bps) of the curves the rescue is
/// measured on: native 1x to 500x, oracle-guided up to lambda 0.999.
const RESCUE_SHAPES: [(u64, u16); 9] = [
    (1, 0),
    (4, 0),
    (10, 0),
    (50, 0),
    (500, 0),
    (1, 5_000),
    (1, 9_000),
    (1, 9_990),
    (10, 9_990),
];

fn try_rescue_trade(market: &mut Market, input: MarketAsset, amount: u64, slot: u64) -> Option<u64> {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};
    let mut prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in: input,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    }
    .prepare(market)
    .ok()?;
    let output = prepared.quote.amount_out;
    let credit =
        LeverageSwapFeeCredit::from_total_actual_credit(&prepared.leverage_quote(), prepared.quote.fee.claimable_fee_debit)
            .ok()?;
    prepared
        .apply(market, SwapCashPolicy::Spot, credit, slot, 0, ProtocolAuctionSplit::default(), None)
        .ok()?;
    Some(output)
}

fn frozen_rescue_trade(market: &mut Market, input: MarketAsset, amount: u64, slot: u64) -> u64 {
    try_rescue_trade(market, input, amount, slot).expect("trade")
}

fn base_spot(market: &Market) -> u128 {
    market.current_concentrated_spot_prices_e18().unwrap().unwrap().base_e18
}

/// The trade that brings the base spot to `target_e18`, to 1000 atoms.
fn trade_toward_base_spot(market: &Market, target_e18: u128) -> (MarketAsset, u64) {
    let input = if target_e18 > base_spot(market) { MarketAsset::Quote } else { MarketAsset::Base };
    let reached = |amount: u64| -> bool {
        let mut c = market.clone();
        try_rescue_trade(&mut c, input, amount, 1).is_none_or(|_| {
            let spot = base_spot(&c);
            if input == MarketAsset::Quote { spot >= target_e18 } else { spot <= target_e18 }
        })
    };
    let (mut low, mut high) = (0_u64, 2_000_000_000_000_u64);
    while high - low > 1_000 {
        let mid = low + (high - low) / 2;
        if reached(mid) { high = mid } else { low = mid }
    }
    (input, low)
}

/// A 1M-a-side pool with a base hLP vault of `vault` atoms whose quote debt
/// grew by `funding_bps` of principal, and an unfrozen 20k quote vault. A
/// 500x curve gets a 0.1% core and 0.4% fade. A positive `lambda_bps` makes it
/// oracle-guided (adjustment cap 2x), the oracle at the pool's spot.
fn shaped_rescue_market(amplification: u64, lambda_bps: u16, vault: u64, funding_bps: u128) -> Market {
    let mut m = Market::current_layout();
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000_000_000, 1_000_000_000_000).unwrap();
    m.deposit_single_sided(MarketAsset::Base, vault, 1).unwrap();
    m.deposit_single_sided(MarketAsset::Quote, 20_000_000_000, 1).unwrap();
    m.config.amm.peak_amplification_nad = amplification * NAD;
    let (core, fade) = if amplification == 1 {
        (0, 0)
    } else if amplification < 500 {
        (100, 400)
    } else {
        (10, 40)
    };
    m.config.amm.core_half_width_bps = core;
    m.config.amm.fade_width_bps = fade;
    m.config.swap_fee_bps = 30;
    *m.amm = AmmState::default();
    m.prepare_amm_for_swap(1).unwrap();
    if lambda_bps > 0 {
        let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        m.oracle.policy = crate::state::OraclePolicy {
            lambda_bps,
            adjustment_cap_nad: 2 * NAD,
            ..crate::state::OraclePolicy::default()
        };
        m.oracle.runtime = crate::state::RuntimePricing::bind(
            m.oracle.policy,
            crate::state::OracleObservation {
                price_e18: spot,
                ..crate::state::OracleObservation::default()
            },
        );
        m.checkpoint_oracle_risk_depth(false).unwrap();
    }
    m.risk.base_price_ema_e18 = PRICE_SCALE;
    m.risk.quote_price_ema_e18 = PRICE_SCALE;
    m.observe_current_risk(1).unwrap();
    m.debt.quote_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000;
    m.recognize_interest(MarketAsset::Quote).unwrap();
    m
}

fn frozen_rescue_market(amplification: u64, vault: u64, funding_bps: u128) -> Market {
    shaped_rescue_market(amplification, 0, vault, funding_bps)
}

/// Every price EMA exactly at spot: the state at rest.
fn pin_emas_to_spot(market: &mut Market) {
    let spot = market.current_concentrated_spot_prices_e18().unwrap().unwrap();
    let risk = &mut market.risk;
    risk.base_price_ema_e18 = spot.base_e18;
    risk.quote_price_ema_e18 = spot.quote_e18;
    risk.directional_base_price_ema_e18 = spot.base_e18;
    risk.directional_quote_price_ema_e18 = spot.quote_e18;
    risk.base_price_ema_remainder_nad = 0;
    risk.quote_price_ema_remainder_nad = 0;
    risk.directional_base_price_ema_remainder_nad = 0;
    risk.directional_quote_price_ema_remainder_nad = 0;
    risk.cached_spot_base_price_e18 = spot.base_e18;
    risk.cached_spot_quote_price_e18 = spot.quote_e18;
}

/// `shaped_rescue_market` with its base vault frozen at rest.
fn frozen_shaped(amplification: u64, lambda_bps: u16, vault: u64, funding_bps: u128) -> Market {
    let mut m = shaped_rescue_market(amplification, lambda_bps, vault, funding_bps);
    pin_emas_to_spot(&mut m);
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
    pin_emas_to_spot(&mut m);
    m
}

/// A frozen 200k base vault at rest on this shape that an honest partial
/// rescue can unfreeze: the first of `fundings` that allows one.
fn rescuable_frozen(amplification: u64, lambda_bps: u16, fundings: &[u128]) -> Option<(Market, u128)> {
    let fee = LeverageCollateralFee::default();
    fundings.iter().copied().find_map(|funding| {
        let m = frozen_shaped(amplification, lambda_bps, 200_000_000_000, funding);
        let partial = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok_and(|q| !q.full);
        partial.then_some((m, funding))
    })
}

/// A frozen EMA-solvent base vault with a funding gap: a partial rescue is
/// its only way back to a hedge. The EMAs stay at the fixture's 1.0.
fn frozen_solvent_market() -> Market {
    frozen_solvent_market_at(1, 200_000_000_000, 9_950)
}

fn frozen_solvent_market_at(amplification: u64, vault: u64, funding_bps: u128) -> Market {
    let mut m = frozen_rescue_market(amplification, vault, funding_bps);
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
    m
}

fn refused(result: Result<HlpFlashQuote>) -> bool {
    match result {
        Ok(quote) => {
            assert!(quote.full, "a partial rescue quoted outside the band");
            false
        }
        Err(error) => {
            assert_eq!(error, anchor_lang::prelude::error!(ErrorCode::InvalidSettlementPrice));
            true
        }
    }
}

/// A frozen base vault's EMA-point claims valued at the symmetric base EMA,
/// in base nad.
fn ema_point_value(market: &Market) -> u128 {
    let risk = market.current_risk_at_slot(market.amm.last_observation_slot).unwrap();
    let (base, quote) = market.hlp_flash_claims_nad(MarketAsset::Base, &risk).unwrap();
    base + Price::amount_for(quote, risk.base_price_ema_e18, Rounding::Down).unwrap()
}

/// What an honest partial rescue of the base vault moves to ordinary LPs, in
/// base nad at the live mark: minus the vault's and the keeper's gains, since
/// the rescue moves no price. None when no partial rescue is quoted, or when
/// settle refuses a vault with negative equity at the live mark.
fn rescue_ordinary_gain_nad(market: &Market) -> Option<i128> {
    let fee = LeverageCollateralFee::default();
    let mut m = market.clone();
    let prices = current_hlp_curve_prices(&m).unwrap();
    let nav = |m: &Market| -> Option<i128> {
        signed(engine::hlp_share_nav_nad_with_prices(m, MarketAsset::Base, prices).ok()?).ok()
    };
    let before = nav(&m)?;
    let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|q| !q.full)?;
    m.begin_hlp_flash_recovery(quote).unwrap();
    m.settle_hlp_flash_recovery(quote, 1).ok()?;
    let after = nav(&m)?;
    let released = signed(m.normalize_amount(u128::from(quote.collateral_credit), 6).unwrap()).unwrap();
    let paid = signed(
        engine::asset_value_in_target_nad_with_prices(&m, prices, MarketAsset::Quote, quote.reserve_credit, MarketAsset::Base)
            .unwrap(),
    )
    .unwrap();
    Some(-(after - before + released - paid))
}

/// Keeper P&L, in atoms, of a partial rescue and the sale of its collateral,
/// with an optional push before the quote (`between` false) or between begin
/// and settle (`between` true), reversed after settle; and the vault's equity
/// in base nad right after settle. None when no partial rescue is quoted, or
/// when the push or settle fails.
fn rescue_outcome(start: &Market, push: Option<(MarketAsset, u64)>, between: bool) -> Option<(i128, i128)> {
    let fee = LeverageCollateralFee::default();
    let mut m = start.clone();
    let mut pushed = None;
    if let (Some((input, amount)), false) = (push, between) {
        pushed = Some((input, amount, try_rescue_trade(&mut m, input, amount, 1)?));
    }
    let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|q| !q.full)?;
    m.begin_hlp_flash_recovery(quote).unwrap();
    if let (Some((input, amount)), true) = (push, between) {
        pushed = Some((input, amount, try_rescue_trade(&mut m, input, amount, 1)?));
    }
    m.settle_hlp_flash_recovery(quote, 1).ok()?;
    let equity = signed(
        engine::hlp_share_nav_nad_with_prices(&m, MarketAsset::Base, current_hlp_curve_prices(&m).unwrap()).unwrap(),
    )
    .unwrap();
    let mut pnl = -(quote.reserve_credit as i128);
    if let Some((input, amount, out)) = pushed {
        pnl += try_rescue_trade(&mut m, input.opposite(), out, 1)? as i128 - amount as i128;
    }
    Some((pnl + try_rescue_trade(&mut m, MarketAsset::Base, quote.collateral_credit, 1)? as i128, equity))
}

/// The risk EMAs as after a genuine move to the current spot whose symmetric
/// base EMA still lags it by `lag_ppm` (negative after a rise, positive after
/// a fall). Each directional EMA has followed a fall in its asset at once.
fn set_ema_lag(m: &mut Market, lag_ppm: i128) {
    let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
    let base = (spot.base_e18 as i128 * (1_000_000 + lag_ppm) / 1_000_000) as u128;
    let quote = PRICE_SCALE * PRICE_SCALE / base;
    let r = &mut m.risk;
    r.base_price_ema_e18 = base;
    r.quote_price_ema_e18 = quote;
    r.directional_base_price_ema_e18 = base.min(spot.base_e18);
    r.directional_quote_price_ema_e18 = quote.min(spot.quote_e18);
    r.base_price_ema_remainder_nad = 0;
    r.quote_price_ema_remainder_nad = 0;
    r.directional_base_price_ema_remainder_nad = 0;
    r.directional_quote_price_ema_remainder_nad = 0;
    r.cached_spot_base_price_e18 = spot.base_e18;
    r.cached_spot_quote_price_e18 = spot.quote_e18;
}

/// A frozen `vault`-atom quote hLP vault whose base debt grew by
/// `funding_bps`, beside an unfrozen 20k base vault, at rest.
fn frozen_quote_vault_market(amplification: u64, vault: u64, funding_bps: u128) -> Market {
    let mut m = Market::current_layout();
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000_000_000, 1_000_000_000_000).unwrap();
    m.deposit_single_sided(MarketAsset::Quote, vault, 1).unwrap();
    m.deposit_single_sided(MarketAsset::Base, 20_000_000_000, 1).unwrap();
    m.config.amm.peak_amplification_nad = amplification * NAD;
    m.config.amm.core_half_width_bps = if amplification == 1 { 0 } else { 100 };
    m.config.amm.fade_width_bps = if amplification == 1 { 0 } else { 400 };
    m.config.swap_fee_bps = 30;
    *m.amm = AmmState::default();
    m.prepare_amm_for_swap(1).unwrap();
    m.risk.base_price_ema_e18 = PRICE_SCALE;
    m.risk.quote_price_ema_e18 = PRICE_SCALE;
    m.observe_current_risk(1).unwrap();
    m.debt.base_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000;
    m.recognize_interest(MarketAsset::Base).unwrap();
    pin_emas_to_spot(&mut m);
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(MarketAsset::Quote, &basis).unwrap();
    pin_emas_to_spot(&mut m);
    m
}

/// `start` after a genuine move of `move_bps` in the base price, in the same
/// slot: the symmetric EMAs still lag at the old price, and each directional
/// EMA has already followed a fall in its asset's price.
fn after_a_genuine_move(start: &Market, move_bps: i128) -> Market {
    let mut m = start.clone();
    let target = (base_spot(&m) as i128 * (10_000 + move_bps) / 10_000) as u128;
    let (input, amount) = trade_toward_base_spot(&m, target);
    frozen_rescue_trade(&mut m, input, amount, 1);
    let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
    m.risk.directional_base_price_ema_e18 = m.risk.directional_base_price_ema_e18.min(spot.base_e18);
    m.risk.directional_quote_price_ema_e18 = m.risk.directional_quote_price_ema_e18.min(spot.quote_e18);
    m
}

/// Nemesis N120R3-HLP-01: a push in either direction before the quote opens no
/// partial rescue on a vault the terminal close faces. A push that lifts the
/// live value out of the close lands in the partial branch, which reads the
/// EMA point and refuses. The reported push opened a partial rescue.
#[test]
fn frozen_rescue_push_opens_no_partial_rescue() {
    let fee = LeverageCollateralFee::default();
    for vault in [20_000_000_000_u64, 200_000_000_000] {
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            for push in [1_000_000_000_u64, 5_000_000_000, 100_000_000_000] {
                let mut m = frozen_rescue_market(1, vault, 10_050);
                m.freeze_negative_hlp_vaults().unwrap();
                assert_eq!(m.amm.frozen_hlp_mask, 1);
                assert!(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap().full);
                frozen_rescue_trade(&mut m, input, push, 2);
                assert!(
                    !m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok_and(|q| !q.full),
                    "vault {vault} {input:?} {push}: the push opened a partial rescue"
                );
            }
        }
    }
}

/// Nemesis P160C-01: a terminal flash burns the vault's live srLP shares, so it
/// releases and counts exactly the vault's live claims, at rest or after a
/// genuine move, on every curve, and closes exactly when the native close
/// would. Reading the EMA point there released up to 2.7x the live claim.
#[test]
fn frozen_terminal_flash_releases_the_live_claims() {
    let fee = LeverageCollateralFee::default();
    let mut measured = 0;
    for (amplification, lambda) in RESCUE_SHAPES {
        let start = frozen_shaped(amplification, lambda, 200_000_000_000, 10_050);
        for move_bps in [0_i128, -1_000, 1_000] {
            let m = if move_bps == 0 { start.clone() } else { after_a_genuine_move(&start, move_bps) };
            let Ok(quote) = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee) else {
                continue;
            };
            assert!(quote.full, "amp {amplification} lambda {lambda} move {move_bps}: a partial rescue");
            let live = |asset: MarketAsset| engine::hlp_full_underlying_amount(&m, MarketAsset::Base, asset).unwrap();
            assert_eq!(quote.collateral_debit, live(MarketAsset::Base), "amp {amplification} lambda {lambda} move {move_bps}");
            assert_eq!(quote.borrowed_claim, live(MarketAsset::Quote), "amp {amplification} lambda {lambda} move {move_bps}");
            let mut flash = m.clone();
            let flash_closes = flash
                .begin_hlp_flash_recovery(quote)
                .and_then(|_| flash.settle_terminal_hlp_flash(quote, u64::MAX, 1))
                .is_ok();
            let mut native = m.clone();
            let native_closes = native
                .prepare_terminal_hlp_waterfall(MarketAsset::Base, 1, 0, 0)
                .and_then(|plan| plan.consume(&mut native, u64::MAX))
                .is_ok();
            assert_eq!(
                flash_closes, native_closes,
                "amp {amplification} lambda {lambda} move {move_bps}: flash and native close disagree"
            );
            measured += 1;
        }
    }
    assert!(measured >= 18, "too few terminal quotes measured: {measured}");
}

/// Nemesis N120R3-HLP-01, C1: a swap that pushes spot does not lower a frozen
/// vault's EMA-point claims, on native and oracle-guided curves alike; swap
/// fees can only add to them. Reading the point on the native curve rebuilt
/// through the pushed point cost holders up to 13% on guided curves (BR-01).
#[test]
fn frozen_rescue_claims_ignore_a_push_on_every_curve() {
    for (amplification, lambda) in RESCUE_SHAPES {
        let start = frozen_shaped(amplification, lambda, 200_000_000_000, 2_000);
        let before = ema_point_value(&start);
        let (mut measured, mut gain) = (0, 0_i128);
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            for push in [10_000_000_000_u64, 100_000_000_000, 400_000_000_000] {
                let mut m = start.clone();
                if try_rescue_trade(&mut m, input, push, 1).is_none() {
                    continue;
                }
                let after = ema_point_value(&m);
                assert!(
                    after * 100_000 >= before * 99_999,
                    "amp {amplification} lambda {lambda} {input:?} {push}: claims {before} -> {after}"
                );
                gain = gain.max(after as i128 - before as i128);
                measured += 1;
            }
        }
        println!(
            "amp {amplification:>3} lambda {lambda:>4}: EMA-point claims under pushes up to 40% of the pool: at most {:+.5}%",
            gain as f64 * 100.0 / before as f64
        );
        assert!(measured >= 4, "amp {amplification} lambda {lambda}: too few pushes measured");
    }
}

/// Nemesis N120R3-HLP-01, C1: the EMA point is where a fee-free swap from the
/// priced point brings the mark to the EMA. Checked against the swap engine's
/// endpoint on native and oracle-guided curves, with the EMA 5% and 20%
/// either side.
#[test]
fn frozen_rescue_ema_point_matches_a_fee_free_swap() {
    for (amplification, lambda) in RESCUE_SHAPES {
        for move_bps in [-2_000_i128, -500, 500, 2_000] {
            let mut m = frozen_shaped(amplification, lambda, 200_000_000_000, 2_000);
            let ema = (base_spot(&m) as i128 * (10_000 + move_bps) / 10_000) as u128;
            m.risk.base_price_ema_e18 = ema;
            m.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / ema;
            let risk = m.current_risk_at_slot(m.amm.last_observation_slot).unwrap();
            assert_eq!(risk.base_price_ema_e18, ema);
            let priced = m.ordinary_curve_point_nad().unwrap();
            let point = match m.bounded_curve().unwrap() {
                Some(curve) => curve.invariant_point_at_price_e18(priced, ema).unwrap(),
                None => m
                    .current_concentrated_curve_geometry()
                    .unwrap()
                    .unwrap()
                    .point_at_price_e18(ema, m.amm.concentrated_curve_cache.tail_liquidity)
                    .unwrap(),
            };
            m.hlp_flash_claims_nad(MarketAsset::Base, &risk).unwrap();
            let mut swapped = m.clone();
            swapped.config.swap_fee_bps = 0;
            let (input, amount) = trade_toward_base_spot(&swapped, ema);
            frozen_rescue_trade(&mut swapped, input, amount, 1);
            let swap = swapped.ordinary_curve_point_nad().unwrap();
            for (point, swap) in [
                (point.base_reserve, swap.base_reserve),
                (point.quote_reserve, swap.quote_reserve),
            ] {
                assert!(
                    point.abs_diff(swap) * 1_000_000 <= swap,
                    "amp {amplification} lambda {lambda} move {move_bps}: EMA point {point}, swap {swap}"
                );
            }
        }
    }
}

/// Nemesis N120R3-HLP-01, C1: on a guided curve an oracle move parts the
/// native price from the mark. With the EMAs at the mark the EMA point is the
/// priced point, so an honest rescue at rest moves nothing to or from ordinary
/// LPs. The native point at the EMA moved 1.3-3.5% of the vault (BR-01).
#[test]
fn frozen_rescue_at_rest_is_fair_after_an_oracle_move() {
    let mut measured = 0;
    for (amplification, lambda) in RESCUE_SHAPES {
        for (numerator, denominator) in [(4_u128, 5_u128), (1, 1), (5, 4)] {
            if lambda == 0 && numerator != denominator {
                continue;
            }
            for funding in [9_950_u128, 5_000, 2_000] {
                let mut m = frozen_shaped(amplification, lambda, 200_000_000_000, funding);
                if lambda > 0 {
                    let observation = m.oracle.runtime.observation().unwrap();
                    m.oracle.runtime = crate::state::RuntimePricing::bind(
                        m.oracle.policy,
                        crate::state::OracleObservation {
                            price_e18: observation.price_e18 * numerator / denominator,
                            ..observation
                        },
                    );
                    m.checkpoint_oracle_risk_depth(false).unwrap();
                    pin_emas_to_spot(&mut m);
                }
                let Some(gain) = rescue_ordinary_gain_nad(&m) else {
                    continue;
                };
                let vault = signed(m.normalize_amount(200_000_000_000, 6).unwrap()).unwrap();
                assert!(
                    gain.abs() * 1_000_000 <= vault,
                    "amp {amplification} lambda {lambda} oracle x{numerator}/{denominator}: ordinary gained {gain}"
                );
                measured += 1;
                break;
            }
        }
    }
    assert!(measured >= 12, "too few rescues at rest measured: {measured}");
}

/// Nemesis N120R3-HLP-01, C2: after a genuine move the EMA point trails spot,
/// and a rescue moves that lag's value between the vault and ordinary LPs,
/// more on a concentrated curve (BR-02: 6% of the vault at a 10% move on a
/// 500x curve). The quote admits at most 1% of lag, which bounds the transfer
/// to `BOUND_BPS` of the vault on every curve; a larger lag waits for the EMAs.
#[test]
fn frozen_rescue_lag_transfer_is_bounded_by_the_quote_band() {
    const BOUND_BPS: i128 = 50;
    let fee = LeverageCollateralFee::default();
    for (amplification, lambda) in RESCUE_SHAPES {
        let measured = [500_u128, 2_000, 5_000].into_iter().find_map(|funding| {
            let start = frozen_shaped(amplification, lambda, 200_000_000_000, funding);
            let gains: Vec<i128> = [-95_i128, -50, -20, 20, 50, 95]
                .into_iter()
                .filter_map(|move_bps| rescue_ordinary_gain_nad(&after_a_genuine_move(&start, move_bps)))
                .collect();
            (gains.len() >= 2).then(|| (start, funding, gains.into_iter().map(i128::abs).max().unwrap()))
        });
        let Some((start, funding, worst)) = measured else {
            panic!("amp {amplification} lambda {lambda}: too few rescues inside the band");
        };
        let vault = signed(start.normalize_amount(200_000_000_000, 6).unwrap()).unwrap();
        println!(
            "amp {amplification} lambda {lambda} funding {funding}: lag transfer up to 0.95% = {:.3}% of the vault",
            worst as f64 * 100.0 / vault as f64
        );
        assert!(worst * 10_000 <= vault * BOUND_BPS, "amp {amplification} lambda {lambda}: {worst}");
        for move_bps in [-300_i128, 300, -1_000, 1_000] {
            let m = after_a_genuine_move(&start, move_bps);
            assert!(
                refused(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee)),
                "amp {amplification} lambda {lambda}: a {move_bps} bps lag was quoted"
            );
        }
    }
}

/// Nemesis N120R3-HLP-01, measured per regime: a push before the quote
/// (inside the band) or between begin and settle adds at most 1 bp of the
/// vault to the keeper's designed edge, on native curves from 1x to 500x and
/// on oracle-guided curves up to lambda 0.999, with fees or without. A
/// fee-free push between begin and settle moves the vault's resumed equity by
/// at most one part in a million of the vault (settle uses the equity the
/// quote judged), and one before the quote, inside the band, by at most 1 bp
/// of the vault: the quote takes the largest whole-bp discount the vault can
/// afford, so a push only moves where in that bp the search lands.
#[test]
fn frozen_rescue_push_extraction_regime_table() {
    for (amplification, lambda) in RESCUE_SHAPES {
        let Some((start, funding)) = rescuable_frozen(amplification, lambda, &[9_950, 5_000, 2_000]) else {
            panic!("amp {amplification} lambda {lambda}: no honest rescue at rest");
        };
        let vault = 200_000_000_000_i128;
        let vault_nad = signed(start.normalize_amount(200_000_000_000, 6).unwrap()).unwrap();
        let (honest, _) = rescue_outcome(&start, None, false).unwrap();
        let spot = base_spot(&start) as i128;
        let (mut before, mut between, mut holders) = (i128::MIN, i128::MIN, 0_i128);
        let (mut quoted, mut settled) = (0, 0);
        for bps in [-90_i128, -40, 40, 90] {
            let push = trade_toward_base_spot(&start, (spot * (10_000 + bps) / 10_000) as u128);
            if let Some((attack, _)) = rescue_outcome(&start, Some(push), false) {
                before = before.max(attack - honest);
                quoted += 1;
            }
        }
        let mut free = start.clone();
        free.config.swap_fee_bps = 0;
        let (free_honest, free_equity) = rescue_outcome(&free, None, false).unwrap();
        let (mut free_before, mut free_between, mut holders_before) = (i128::MIN, i128::MIN, 0_i128);
        for bps in [-90_i128, -40, 40, 90] {
            let push = trade_toward_base_spot(&free, (spot * (10_000 + bps) / 10_000) as u128);
            if let Some((attack, equity)) = rescue_outcome(&free, Some(push), false) {
                free_before = free_before.max(attack - free_honest);
                holders_before = holders_before.max((equity - free_equity).abs());
            }
        }
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            for amount in [10_000_000_000_u64, 100_000_000_000, 400_000_000_000] {
                if let Some((attack, _)) = rescue_outcome(&start, Some((input, amount)), true) {
                    between = between.max(attack - honest);
                    settled += 1;
                }
                if let Some((attack, equity)) = rescue_outcome(&free, Some((input, amount)), true) {
                    free_between = free_between.max(attack - free_honest);
                    holders = holders.max((equity - free_equity).abs());
                }
            }
        }
        println!(
            "amp {amplification:>3} lambda {lambda:>4} funding {funding}: keeper extra before quote {:+.4}% (fee-free {:+.4}%, {quoted}/4 quoted), between begin and settle {:+.4}% (fee-free {:+.4}%, {settled}/6 settled); holders moved by a fee-free push {:.5}% before, {:.5}% between, of the vault",
            before as f64 * 100.0 / vault as f64,
            free_before as f64 * 100.0 / vault as f64,
            between as f64 * 100.0 / vault as f64,
            free_between as f64 * 100.0 / vault as f64,
            holders_before as f64 * 100.0 / vault_nad as f64,
            holders as f64 * 100.0 / vault_nad as f64
        );
        assert!(quoted >= 2 && settled >= 2, "amp {amplification} lambda {lambda}: too few attacks measured");
        assert!(before * 10_000 <= vault, "amp {amplification} lambda {lambda}: before {before}");
        assert!(between * 10_000 <= vault, "amp {amplification} lambda {lambda}: between {between}");
        assert!(free_between * 10_000 <= vault, "amp {amplification} lambda {lambda}: fee-free between {free_between}");
        // Fee-free, a push before the quote can land the discount search at the
        // keeper's end of its last bp, and its reversal trades on the depth the
        // rescue's re-hedge added, as around any liquidity added between a
        // round trip. Real fees make every row negative.
        assert!(free_before * 10_000 <= vault * 2, "amp {amplification} lambda {lambda}: fee-free before {free_before}");
        assert!(
            holders_before * 10_000 <= vault_nad,
            "amp {amplification} lambda {lambda}: holders before {holders_before}"
        );
        assert!(holders * 1_000_000 <= vault_nad, "amp {amplification} lambda {lambda}: holders {holders}");
    }
}

/// Nemesis N120R3-HLP-01, R1: an honest rescue moves no executable price.
/// Settle used to rebuild the vault at a new point, which moved spot by up to
/// half the price at large gaps (study S-1).
#[test]
fn frozen_rescue_settle_keeps_the_spot() {
    let fee = LeverageCollateralFee::default();
    for (amplification, lambda) in RESCUE_SHAPES {
        let (mut m, _) = rescuable_frozen(amplification, lambda, &[9_950, 5_000, 2_000]).unwrap();
        let before = base_spot(&m);
        let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        m.begin_hlp_flash_recovery(quote).unwrap();
        m.settle_hlp_flash_recovery(quote, 1).unwrap();
        assert_eq!(m.amm.frozen_hlp_mask, 0);
        let after = base_spot(&m);
        assert!(
            before.abs_diff(after) * 1_000_000_000 <= before,
            "amp {amplification} lambda {lambda}: spot {before} -> {after}"
        );
    }
}

/// Nemesis N120R3-HLP-01, P160B-02, P160B-05: settle resumes the vault with
/// the equity its quote judged, so a push between begin and settle, a swap
/// that freezes the vault there, or a sale of an unfrozen vault's target
/// leaves it the same equity. Read again at settle, the
/// EMA-point claims followed the other vault's re-hedge along the push: up to
/// 1.7% of the vault for a push of 40% of the pool.
#[test]
fn frozen_rescue_settle_ignores_a_push_after_begin() {
    let fee = LeverageCollateralFee::default();
    let equity_after = |start: &Market, push: Option<(MarketAsset, u64)>, freeze: bool| -> Option<u128> {
        let mut m = start.clone();
        let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        assert!(!quote.full);
        m.begin_hlp_flash_recovery(quote).unwrap();
        if let Some((input, amount)) = push {
            frozen_rescue_trade(&mut m, input, amount, 1);
        }
        if freeze {
            let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
            m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
        }
        if let Err(error) = m.settle_hlp_flash_recovery(quote, 1) {
            assert_eq!(error, anchor_lang::prelude::error!(ErrorCode::HlpSettlementUnavailable));
            return None;
        }
        assert_eq!(m.amm.frozen_hlp_mask, 0);
        Some(
            engine::hlp_share_nav_nad_with_prices(&m, MarketAsset::Base, current_hlp_curve_prices(&m).unwrap())
                .unwrap(),
        )
    };
    let vault = frozen_solvent_market().normalize_amount(200_000_000_000, 6).unwrap();
    let close = |a: u128, b: u128| a.abs_diff(b) * 1_000_000 <= vault;
    let frozen = frozen_solvent_market();
    let honest = equity_after(&frozen, None, false).unwrap();
    let mut settled = 0;
    for input in [MarketAsset::Quote, MarketAsset::Base] {
        for amount in [10_000_000_000_u64, 100_000_000_000, 400_000_000_000] {
            if let Some(pushed) = equity_after(&frozen, Some((input, amount)), false) {
                assert!(close(pushed, honest), "{input:?} {amount}: equity {honest} -> {pushed}");
                settled += 1;
            }
        }
    }
    assert!(settled >= 2, "too few pushed settles");
    // A vault a swap distress-freezes between begin and settle.
    let unfrozen = frozen_rescue_market(1, 200_000_000_000, 9_950);
    let at_rest = equity_after(&unfrozen, None, true).unwrap();
    let pushed = equity_after(&unfrozen, Some((MarketAsset::Quote, 100_000_000_000)), true).unwrap();
    assert!(close(pushed, at_rest), "frozen after begin: equity {at_rest} -> {pushed}");
    // An unfrozen vault whose target is sold between begin and settle
    // (Nemesis P160B-05): the sale paid its holders.
    let honest = equity_after(&unfrozen, None, false).unwrap();
    let mut sold = 0;
    for amount in [10_000_000_000_u64, 50_000_000_000, 100_000_000_000] {
        if let Some(pushed) = equity_after(&unfrozen, Some((MarketAsset::Base, amount)), false) {
            assert!(close(pushed, honest), "unfrozen, sale {amount}: equity {honest} -> {pushed}");
            sold += 1;
        }
    }
    assert!(sold >= 1, "no unfrozen rescue settled after a sale");
}

/// Nemesis N120R3-HLP-01, R5: the released collateral is priced at the higher
/// of the symmetric EMA and the target's live spot, so a push up inside the
/// band only raises what the caller pays: the collateral is worth no more at
/// spot than the discounted payment.
#[test]
fn frozen_rescue_prices_collateral_at_the_higher_of_ema_and_spot() {
    let fee = LeverageCollateralFee::default();
    for (amplification, lambda) in RESCUE_SHAPES {
        let (start, _) = rescuable_frozen(amplification, lambda, &[9_950, 5_000, 2_000]).unwrap();
        let spot = base_spot(&start);
        for bps in [20_u128, 50, 90] {
            let mut m = start.clone();
            let (input, amount) = trade_toward_base_spot(&m, spot * (10_000 + bps) / 10_000);
            frozen_rescue_trade(&mut m, input, amount, 1);
            let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
            assert!(!quote.full);
            let pushed = base_spot(&m);
            assert!(pushed > m.risk.base_price_ema_e18);
            let released = m.normalize_amount(u128::from(quote.collateral_credit), 6).unwrap();
            let paid = m.normalize_amount(u128::from(quote.reserve_credit), 6).unwrap();
            let at_spot = Price::value_at(released, pushed, Rounding::Down).unwrap();
            let discounted = at_spot * u128::from(BPS_DENOMINATOR - quote.discount_bps) / u128::from(BPS_DENOMINATOR);
            assert!(
                discounted <= paid + paid / 1_000_000,
                "amp {amplification} lambda {lambda} push {bps} bps: collateral {discounted} at spot for {paid}"
            );
        }
    }
}

/// Nemesis P160-02: a keeper may sell the released collateral through Dusk
/// inside the session; settle has no price check to fail.
#[test]
fn frozen_rescue_settles_after_the_keeper_sells_collateral_through_dusk() {
    let fee = LeverageCollateralFee::default();
    for (amplification, funding) in [(1_u64, 5_000_u128), (4, 2_000), (10, 2_000)] {
        let start = frozen_solvent_market_at(amplification, 200_000_000_000, funding);
        let quote = start.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        assert!(!quote.full);
        let mut m = start.clone();
        let before = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        m.begin_hlp_flash_recovery(quote).unwrap();
        frozen_rescue_trade(&mut m, MarketAsset::Base, quote.collateral_credit, 1);
        assert!(m.current_concentrated_spot_price_e18().unwrap().unwrap() < before);
        m.settle_hlp_flash_recovery(quote, 1).unwrap();
        assert_eq!(m.amm.frozen_hlp_mask, 0);
    }
}

/// After a genuine fall of `fall_bps` in the base price: spot sits at the new
/// price, the symmetric EMAs still lag at the old one, and the directional
/// base EMA has already followed spot down.
fn frozen_after_a_fall(fall_bps: u128) -> Market {
    frozen_after_a_fall_at(1, fall_bps)
}

fn frozen_after_a_fall_at(amplification: u64, fall_bps: u128) -> Market {
    let mut m = frozen_solvent_market_at(amplification, 200_000_000_000, 9_950);
    let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
    let old_base = spot.base_e18 * 10_000 / (10_000 - fall_bps);
    m.risk.base_price_ema_e18 = old_base;
    m.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / old_base;
    m.risk.directional_base_price_ema_e18 = spot.base_e18;
    m.risk.directional_quote_price_ema_e18 = m.risk.quote_price_ema_e18;
    m
}

/// Nemesis N120R3-HLP-01, C2: after a genuine fall, pushing spot back toward
/// the lagging symmetric EMA does not open a partial rescue, because the
/// directional EMA already followed the fall. A band on the symmetric EMA
/// alone would let that push through.
#[test]
fn frozen_rescue_refuses_a_push_back_to_a_lagging_ema() {
    let fee = LeverageCollateralFee::default();
    for (fall_bps, push) in [(2_000_u128, 118_000_000_000_u64), (1_000, 54_000_000_000)] {
        let mut m = frozen_after_a_fall(fall_bps);
        frozen_rescue_trade(&mut m, MarketAsset::Quote, push, 1);
        let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
        assert!(
            spot.base_e18 * 10_000 > m.risk.base_price_ema_e18 * 9_900,
            "fall {fall_bps}: the push reached the lagging EMA's band"
        );
        assert!(refused(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee)));
        // The same state passes a band on the symmetric EMAs alone.
        let mut symmetric_only = m.clone();
        symmetric_only.risk.directional_base_price_ema_e18 = symmetric_only.risk.base_price_ema_e18;
        symmetric_only.risk.directional_quote_price_ema_e18 = symmetric_only.risk.quote_price_ema_e18;
        assert!(!symmetric_only.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap().full);
    }
}

/// Nemesis N120R3-HLP-01, liveness: after a genuine fall the partial rescue
/// waits until the EMAs follow spot, then reopens. The band is the same on
/// every curve.
#[test]
fn frozen_rescue_reopens_once_the_emas_follow() {
    let fee = LeverageCollateralFee::default();
    for amplification in [1_u64, 10] {
        for fall_bps in [500_u128, 1_000, 2_000] {
            let mut m = frozen_after_a_fall_at(amplification, fall_bps);
            // The ten-minute production default for both price EMAs.
            m.config.ema_half_life_ms = 600_000;
            m.config.directional_ema_half_life_ms = 600_000;
            assert!(refused(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee)));
            let half_life_slots = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
            let mut slot = 1;
            loop {
                slot += half_life_slots / 20;
                m.last_update_slot = slot;
                m.advance_amm_clock(slot).unwrap();
                m.observe_current_risk(slot).unwrap();
                if m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok() {
                    break;
                }
                assert!(slot < 30 * half_life_slots, "amp {amplification}, fall {fall_bps} bps: still closed");
            }
            println!(
                "amp {amplification}: frozen rescue reopens {:.2} half-lives after a {fall_bps} bps fall",
                (slot - 1) as f64 / half_life_slots as f64
            );
        }
    }
}

/// Nemesis P160C-02: after a large fall the rescue reopens only once the
/// symmetric base EMA, where the EMA point is read, is within 1% of spot. The
/// quote-asset check alone reopened it with that EMA 1.4-3.3% above spot,
/// since the quote EMA averages 1/p.
#[test]
fn frozen_rescue_reopens_with_the_point_ema_inside_the_band() {
    let fee = LeverageCollateralFee::default();
    for amplification in [1_u64, 10] {
        for fall_bps in [3_000_u128, 5_000, 7_000] {
            let mut m = frozen_after_a_fall_at(amplification, fall_bps);
            m.config.ema_half_life_ms = 600_000;
            m.config.directional_ema_half_life_ms = 600_000;
            let half_life_slots = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
            let mut slot = 1;
            loop {
                slot += half_life_slots / 50;
                m.last_update_slot = slot;
                m.advance_amm_clock(slot).unwrap();
                m.observe_current_risk(slot).unwrap();
                if m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok() {
                    break;
                }
                assert!(slot < 40 * half_life_slots, "amp {amplification}, fall {fall_bps} bps: still closed");
            }
            let spot = base_spot(&m);
            assert!(
                m.risk.base_price_ema_e18 * 10_000 <= spot * 10_100,
                "amp {amplification}, fall {fall_bps} bps: reopened with the base EMA {} over spot {spot}",
                m.risk.base_price_ema_e18
            );
        }
    }
}

/// Nemesis P160D-01, P160D-02: the band's four edges are exact. Each
/// symmetric EMA may sit at most 1% above its own directional EMA and at most
/// 1% below the price the other directional EMA implies; nothing else, and
/// no spot price, enters. Each case keeps the other three checks slack.
#[test]
fn frozen_rescue_band_boundary() {
    let m = frozen_solvent_market();
    let one = PRICE_SCALE;
    let pass = |base: u128, quote: u128, dir_base: u128, dir_quote: u128| {
        let mut risk = m.risk;
        risk.base_price_ema_e18 = base;
        risk.quote_price_ema_e18 = quote;
        risk.directional_base_price_ema_e18 = dir_base;
        risk.directional_quote_price_ema_e18 = dir_quote;
        m.require_frozen_hlp_rescue_price(&risk).is_ok()
    };
    assert!(pass(one, one, one, one));
    let high = one * 1_002 / 1_000;
    let low = one * 995 / 1_000;
    // (name, varied value -> (base, quote, dir_base, dir_quote)), each slack elsewhere.
    let cases: [(&str, Box<dyn Fn(u128) -> (u128, u128, u128, u128)>); 4] = [
        ("base EMA above its directional", Box::new(move |d| (one, high, d, one))),
        ("quote EMA above its directional", Box::new(move |d| (high, one, one, d))),
        ("base EMA below 1 / directional quote", Box::new(move |d| (one, low, one, d))),
        ("quote EMA below 1 / directional base", Box::new(move |d| (low, one, d, one))),
    ];
    for (name, at) in cases.iter() {
        let check = |d: u128| {
            let (b, q, db, dq) = at(d);
            pass(b, q, db, dq)
        };
        let (mut lo, mut hi) = (one * 98 / 100, one);
        assert!(!check(lo) && check(hi), "{name}");
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if check(mid) { hi = mid } else { lo = mid }
        }
        // The lowest passing directional EMA is the bound EMA / 1.01.
        assert!(check(hi) && !check(hi - 1), "{name}: edge {hi}");
        let expected = one * 10_000 / 10_100;
        assert!(hi.abs_diff(expected) <= 2, "{name}: edge {hi}, expected about {expected}");
    }
}

/// Nemesis P160D-01: after a genuine move, while the symmetric EMA lags spot
/// by more than 1%, a push of just under 1% back toward the EMA does not open
/// the rescue. The old band read spot, so that push admitted about 2% of lag
/// (1.09% of the vault to the holders on a 500x curve).
#[test]
fn frozen_rescue_push_back_toward_a_lagging_ema_stays_refused() {
    let fee = LeverageCollateralFee::default();
    let mut checked = 0;
    for (amplification, lambda) in RESCUE_SHAPES {
        for funding in [500_u128, 2_000] {
            let start = frozen_shaped(amplification, lambda, 200_000_000_000, funding);
            for move_bps in [500_i128, -500] {
                let moved = after_a_genuine_move(&start, move_bps);
                let spot = base_spot(&moved);
                for lag_ppm in [15_000_i128, 19_500] {
                    let mut m = moved.clone();
                    // A rise leaves the EMA below spot; a fall leaves it above.
                    set_ema_lag(&mut m, if move_bps > 0 { -lag_ppm } else { lag_ppm });
                    assert!(
                        !m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok_and(|q| !q.full),
                        "amp {amplification} lambda {lambda}: a {lag_ppm} ppm lag was quoted without a push"
                    );
                    let push_to = if move_bps > 0 { spot * 10_000 / 10_099 } else { spot * 10_099 / 10_000 };
                    let (input, amount) = trade_toward_base_spot(&m, push_to);
                    if try_rescue_trade(&mut m, input, amount, 1).is_none() {
                        continue;
                    }
                    assert!(
                        !m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok_and(|q| !q.full),
                        "amp {amplification} lambda {lambda} move {move_bps}: a push opened a {lag_ppm} ppm lag"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked >= 20, "too few pushes checked: {checked}");
}

/// Nemesis P160D-02: after a genuine base rise, a frozen quote vault's
/// rescue reopens only with the symmetric quote EMA, its own reference,
/// within 1% of the price the directional base EMA implies. Before, it
/// reopened up to 2.96% above quote spot after a 200% rise.
#[test]
fn frozen_quote_rescue_reopens_with_its_ema_inside_the_band() {
    let fee = LeverageCollateralFee::default();
    for amplification in [1_u64, 10] {
        for rise_bps in [3_000_i128, 10_000, 20_000] {
            let mut m = frozen_quote_vault_market(amplification, 200_000_000_000, 0);
            m.config.ema_half_life_ms = 600_000;
            m.config.directional_ema_half_life_ms = 600_000;
            let target = (base_spot(&m) as i128 * (10_000 + rise_bps) / 10_000) as u128;
            let (input, amount) = trade_toward_base_spot(&m, target);
            frozen_rescue_trade(&mut m, input, amount, 1);
            let half_life_slots = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
            let mut slot = 1;
            loop {
                slot += half_life_slots / 50;
                m.last_update_slot = slot;
                m.advance_amm_clock(slot).unwrap();
                m.observe_current_risk(slot).unwrap();
                match m.quote_hlp_flash_recovery(MarketAsset::Quote, fee, fee) {
                    Ok(_) => break,
                    Err(e) => assert_eq!(e, anchor_lang::prelude::error!(ErrorCode::InvalidSettlementPrice)),
                }
                assert!(slot < 40 * half_life_slots, "amp {amplification} rise {rise_bps}: still closed");
            }
            let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
            let lag = m.risk.quote_price_ema_e18 as f64 / spot.quote_e18 as f64 - 1.0;
            println!(
                "amp {amplification} rise {rise_bps}: quote rescue reopens {:.2} half-lives later, quote EMA {:+.3}% vs spot",
                (slot - 1) as f64 / half_life_slots as f64,
                lag * 100.0
            );
            assert!(lag.abs() <= 0.0102, "amp {amplification} rise {rise_bps}: quote EMA lag {lag}");
        }
    }
}

/// Nemesis P160D-03: the lag a rescue may still see (just under 1%) moves at
/// most `BOUND_BPS` of the vault between the vault and ordinary LPs, also for
/// a vault that has recovered past its debt after a real move, where the
/// short and the payment at the EMA no longer cancel. Prints the regime table
/// the docs quote.
#[test]
fn frozen_rescue_lag_transfer_after_real_moves() {
    const BOUND_BPS: i128 = 60;
    for (amplification, lambda) in RESCUE_SHAPES {
        let mut worst = 0_i128;
        let mut rows = 0;
        for funding in [500_u128, 2_000, 5_000] {
            let start = frozen_shaped(amplification, lambda, 200_000_000_000, funding);
            let vault = signed(start.normalize_amount(200_000_000_000, 6).unwrap()).unwrap();
            for move_bps in [300_i128, 500, 1_000, 2_000, -300, -500, -1_000, -2_000] {
                let (input, amount) = trade_toward_base_spot(&start, (base_spot(&start) as i128 * (10_000 + move_bps) / 10_000) as u128);
                let mut moved = start.clone();
                if try_rescue_trade(&mut moved, input, amount, 1).is_none() {
                    continue;
                }
                set_ema_lag(&mut moved, if move_bps > 0 { -9_500 } else { 9_500 });
                if let Some(gain) = rescue_ordinary_gain_nad(&moved) {
                    worst = worst.max(gain.abs() * 10_000 / vault);
                    rows += 1;
                }
            }
        }
        println!(
            "amp {amplification:>3} lambda {lambda:>4}: lag transfer at 0.95% after real moves, worst {:.3}% of the vault ({rows} rescues)",
            worst as f64 / 100.0
        );
        assert!(rows >= 4, "amp {amplification} lambda {lambda}: too few rescues");
        assert!(worst <= BOUND_BPS, "amp {amplification} lambda {lambda}: {worst} bps");
    }
}

/// Nemesis N120R3-HLP-01: the band only gates a frozen vault's partial
/// rescue. Terminal closes stay open whatever the spot.
#[test]
fn frozen_rescue_band_leaves_terminal_paths_open() {
    let fee = LeverageCollateralFee::default();
    let mut m = frozen_rescue_market(1, 200_000_000_000, 10_050);
    m.freeze_negative_hlp_vaults().unwrap();
    m.risk.directional_base_price_ema_e18 = m.risk.base_price_ema_e18 / 2;
    m.risk.directional_quote_price_ema_e18 = m.risk.quote_price_ema_e18 / 2;
    let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
    assert!(quote.full);
    let mut flash = m.clone();
    flash.begin_hlp_flash_recovery(quote).unwrap();
    flash.settle_terminal_hlp_flash(quote, u64::MAX, 1).unwrap();
    let mut native = m.clone();
    native
        .prepare_terminal_hlp_waterfall(MarketAsset::Base, 1, 0, 0)
        .and_then(|plan| plan.consume(&mut native, u64::MAX))
        .unwrap();
}

/// Scope pin for Nemesis N120R3-HLP-01: an unfrozen vault is re-hedged at
/// every swap, so a push before its partial rescue earns exactly what the
/// same round trip earns without the rescue.
#[test]
fn unfrozen_partial_rescue_gains_nothing_from_a_push() {
    let fee = LeverageCollateralFee::default();
    let mut measured = 0;
    for vault in [20_000_000_000_u64, 200_000_000_000] {
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            for push in [500_000_000_u64, 1_000_000_000, 4_000_000_000, 8_000_000_000] {
                let start = frozen_rescue_market(1, vault, 9_950);
                assert_eq!(start.amm.frozen_hlp_mask, 0);
                let mut a = start.clone();
                let out = frozen_rescue_trade(&mut a, input, push, 1);
                let Some(quote) = a.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|q| !q.full) else {
                    continue;
                };
                a.begin_hlp_flash_recovery(quote).unwrap();
                a.settle_hlp_flash_recovery(quote, 1).unwrap();
                let back = frozen_rescue_trade(&mut a, input.opposite(), out, 1);
                let mut c = start.clone();
                let out_c = frozen_rescue_trade(&mut c, input, push, 1);
                let back_c = frozen_rescue_trade(&mut c, input.opposite(), out_c, 1);
                assert_eq!(back, back_c, "vault={vault} push={push} {input:?}: the rescue changed the round trip");
                measured += 1;
            }
        }
    }
    assert!(measured >= 4, "too few unfrozen rescues measured");
}

// ---------------------------------------------------------------------------
// Losses never move the price (2026-12-16): the hLP close and rescue paths.
// An attacker pushes before or inside a close or rescue and trades back to the
// start spot. The close keeps the price and adds no depth, so the round trip
// earns what it would earn with no close: nothing, after fees.
// ---------------------------------------------------------------------------

/// A 1M-a-side pool with a `vault`-atom hLP vault on `target` (the other vault
/// 20k) whose debt grew by `funding_bps`, on this shape, EMAs at spot.
fn lkp_market(target: MarketAsset, amplification: u64, lambda_bps: u16, vault: u64, funding_bps: u128) -> Market {
    let mut m = Market::current_layout();
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000_000_000, 1_000_000_000_000).unwrap();
    let (base, quote) = if target == MarketAsset::Base { (vault, 20_000_000_000) } else { (20_000_000_000, vault) };
    m.deposit_single_sided(MarketAsset::Base, base, 1).unwrap();
    m.deposit_single_sided(MarketAsset::Quote, quote, 1).unwrap();
    m.config.amm.peak_amplification_nad = amplification * NAD;
    let (core, fade) = if amplification == 1 { (0, 0) } else if amplification < 500 { (100, 400) } else { (10, 40) };
    m.config.amm.core_half_width_bps = core;
    m.config.amm.fade_width_bps = fade;
    m.config.swap_fee_bps = 30;
    *m.amm = AmmState::default();
    m.prepare_amm_for_swap(1).unwrap();
    if lambda_bps > 0 {
        let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        m.oracle.policy = crate::state::OraclePolicy {
            lambda_bps,
            adjustment_cap_nad: 2 * NAD,
            ..crate::state::OraclePolicy::default()
        };
        m.oracle.runtime = crate::state::RuntimePricing::bind(
            m.oracle.policy,
            crate::state::OracleObservation { price_e18: spot, ..crate::state::OracleObservation::default() },
        );
        m.checkpoint_oracle_risk_depth(false).unwrap();
    }
    m.risk.base_price_ema_e18 = PRICE_SCALE;
    m.risk.quote_price_ema_e18 = PRICE_SCALE;
    m.observe_current_risk(1).unwrap();
    match target.opposite() {
        MarketAsset::Base => m.debt.base_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000,
        MarketAsset::Quote => m.debt.quote_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000,
    }
    m.recognize_interest(target.opposite()).unwrap();
    pin_emas_to_spot(&mut m);
    m
}

/// `lkp_market` with a 200k target vault frozen at rest.
fn lkp_frozen(target: MarketAsset, amplification: u64, lambda_bps: u16, funding_bps: u128) -> Market {
    let mut m = lkp_market(target, amplification, lambda_bps, 200_000_000_000, funding_bps);
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(target, &basis).unwrap();
    pin_emas_to_spot(&mut m);
    m
}

/// `lkp_frozen` (base target, funding 10,050) with an unpriced base remainder
/// of `remainder` tokens and a genuine fall of `fall_bps` since the freeze,
/// EMAs at the new spot: a close or rescue there could re-price the remainder.
fn lkp_with_remainder(amplification: u64, lambda_bps: u16, remainder: u128, fall_bps: i128) -> Market {
    let mut m = lkp_frozen(MarketAsset::Base, amplification, lambda_bps, 10_050);
    let nad = m.normalize_amount(1_000_000, 6).unwrap();
    m.amm.hlp_funding_base_pricing_offset_nad = -((remainder * nad) as i128);
    let priced = m.pricing_point_before_loss().unwrap();
    m.rebase_concentrated_curve_after_terminal_hlp_loss(priced).unwrap();
    pin_emas_to_spot(&mut m);
    let target = (base_spot(&m) as i128 * (10_000 - fall_bps) / 10_000) as u128;
    let (input, amount) = lkp_toward(&m, target);
    frozen_rescue_trade(&mut m, input, amount, 1);
    pin_emas_to_spot(&mut m);
    m
}

/// The trade that brings the base spot to `target_e18`, to 1000 atoms,
/// treating an unreadable spot as reached.
fn lkp_toward(market: &Market, target_e18: u128) -> (MarketAsset, u64) {
    let spot = |m: &Market| m.current_concentrated_spot_prices_e18().ok().flatten().map(|s| s.base_e18);
    let input = if target_e18 > spot(market).unwrap_or(target_e18) { MarketAsset::Quote } else { MarketAsset::Base };
    let reached = |amount: u64| -> bool {
        let mut c = market.clone();
        try_rescue_trade(&mut c, input, amount, 1).is_none_or(|_| match spot(&c) {
            None => true,
            Some(s) => if input == MarketAsset::Quote { s >= target_e18 } else { s <= target_e18 },
        })
    };
    let (mut low, mut high) = (0_u64, 2_000_000_000_000_u64);
    while high - low > 1_000 {
        let mid = low + (high - low) / 2;
        if reached(mid) { high = mid } else { low = mid }
    }
    (input, low)
}

/// Value in quote atoms at the start prices `p0`.
fn lkp_value(m: &Market, p0: HlpCurvePrices, asset: MarketAsset, amount: i128) -> i128 {
    let atom = m.normalize_amount(1, 6).unwrap() as i128;
    let v = engine::asset_value_in_target_nad_with_prices(m, p0, asset, amount.unsigned_abs() as u64, MarketAsset::Quote)
        .unwrap() as i128
        / atom;
    if amount < 0 { -v } else { v }
}

/// Attacker P&L at the start prices of an optional push, the close (a terminal
/// flash with the push before the quote or between begin and settle, or the
/// native close after the push), then a trade back to the start spot.
fn lkp_close_round_trip(
    start: &Market,
    target: MarketAsset,
    push: Option<(MarketAsset, u64)>,
    flash: bool,
    before_quote: bool,
) -> Option<i128> {
    let fee = LeverageCollateralFee::default();
    let p0 = current_hlp_curve_prices(start).unwrap();
    let s0 = base_spot(start);
    let mut m = start.clone();
    let mut pnl = 0_i128;
    let do_push = |m: &mut Market, pnl: &mut i128| -> Option<()> {
        if let Some((input, amount)) = push {
            let out = try_rescue_trade(m, input, amount, 1)?;
            *pnl += lkp_value(m, p0, input.opposite(), out as i128) - lkp_value(m, p0, input, amount as i128);
        }
        Some(())
    };
    if flash {
        if before_quote {
            do_push(&mut m, &mut pnl)?;
        }
        let q = m.quote_hlp_flash_recovery(target, fee, fee).ok().filter(|q| q.full)?;
        m.begin_hlp_flash_recovery(q).ok()?;
        if !before_quote {
            do_push(&mut m, &mut pnl)?;
        }
        m.settle_terminal_hlp_flash(q, u64::MAX, 1).ok()?;
        pnl += lkp_value(&m, p0, target, q.collateral_credit as i128)
            - lkp_value(&m, p0, target.opposite(), q.reserve_credit as i128);
    } else {
        do_push(&mut m, &mut pnl)?;
        let receipt = m.prepare_terminal_hlp_waterfall(target, 1, 0, 0).and_then(|p| p.consume(&mut m, u64::MAX)).ok()?;
        pnl += lkp_value(&m, p0, target.opposite(), receipt.caller_bounty as i128);
    }
    let (input, amount) = lkp_toward(&m, s0);
    if amount > 0 {
        let out = try_rescue_trade(&mut m, input, amount, 1)?;
        pnl += lkp_value(&m, p0, input.opposite(), out as i128) - lkp_value(&m, p0, input, amount as i128);
    }
    m.assert_market_invariants().unwrap();
    Some(pnl)
}

/// Worst attacker gain over the honest close, pushes of 10% and 40% of the
/// pool both ways, and how many pushed closes ran.
fn lkp_worst_close_extra(start: &Market, target: MarketAsset, flash: bool, before_quote: bool) -> (i128, usize) {
    let honest = lkp_close_round_trip(start, target, None, flash, before_quote).expect("honest close");
    let mut worst = i128::MIN;
    let mut ran = 0;
    for input in [MarketAsset::Quote, MarketAsset::Base] {
        for amount in [100_000_000_000_u64, 400_000_000_000] {
            if let Some(pnl) = lkp_close_round_trip(start, target, Some((input, amount)), flash, before_quote) {
                worst = worst.max(pnl - honest);
                ran += 1;
            }
        }
    }
    (worst, ran)
}

/// Nemesis N120R3-HLP-02: a push between begin and settle of a terminal flash,
/// reversed after, earned up to 14% of the vault: settle priced the payment
/// it had paid out as interest and jumped the price. It now earns nothing, on
/// native, concentrated and oracle-guided curves, and where the vault froze
/// before a fall with an unpriced remainder in the pool (the close may not
/// re-price it: `within_inventory` only shrinks).
#[test]
fn a_push_inside_a_terminal_flash_never_pays() {
    let mut cases: Vec<(String, Market)> = [(1_u64, 0_u16), (4, 0), (10, 0), (500, 0), (1, 5_000), (1, 9_990)]
        .into_iter()
        .map(|(amp, lambda)| (format!("amp {amp} lambda {lambda}"), lkp_frozen(MarketAsset::Base, amp, lambda, 10_500)))
        .collect();
    cases.push(("quote target amp 4".into(), lkp_frozen(MarketAsset::Quote, 4, 0, 10_500)));
    cases.push(("500x, remainder, fall".into(), lkp_with_remainder(500, 0, 300_000, 3_000)));
    for (label, start) in cases {
        let target = if label.starts_with("quote") { MarketAsset::Quote } else { MarketAsset::Base };
        let (worst, ran) = lkp_worst_close_extra(&start, target, true, false);
        assert!(ran >= 2, "{label}: too few pushed closes ran");
        assert!(worst <= 0, "{label}: a push inside the flash earned {worst}");
    }
}

/// Nemesis S2 (found by the HLP-02 study): the native close priced the
/// absorbed collateral at once, so a push down before it, bought back after,
/// earned up to 10% of the vault. The close now keeps the price.
#[test]
fn a_push_before_a_native_close_never_pays() {
    for (amp, lambda) in [(1_u64, 0_u16), (4, 0), (10, 0), (1, 5_000), (1, 9_990)] {
        let start = lkp_frozen(MarketAsset::Base, amp, lambda, 10_500);
        let (worst, ran) = lkp_worst_close_extra(&start, MarketAsset::Base, false, false);
        assert!(ran >= 2, "amp {amp} lambda {lambda}: too few pushed closes ran");
        assert!(worst <= 0, "amp {amp} lambda {lambda}: a push before the native close earned {worst}");
    }
}

/// Nemesis S4 (found by the HLP-02 study): a push before the terminal quote
/// moved base into a frozen vault's live claim, and the keeper took the 5%
/// discount on the extra. The discount is now judged on the EMA-point claims.
#[test]
fn a_push_before_the_terminal_quote_earns_no_extra_discount() {
    for (amp, lambda) in [(50_u64, 0_u16), (500, 0), (10, 9_990)] {
        let start = lkp_frozen(MarketAsset::Base, amp, lambda, 10_500);
        let (worst, ran) = lkp_worst_close_extra(&start, MarketAsset::Base, true, true);
        assert!(ran >= 2, "amp {amp} lambda {lambda}: too few pushed closes ran");
        assert!(worst <= 0, "amp {amp} lambda {lambda}: a push before the quote earned {worst}");
    }
}

/// Nemesis S3 (found by the HLP-02 study): with an unpriced remainder in the
/// pool and a rise since the freeze, the partial rescue's settle re-priced the
/// remainder at the pushed point, and a push between begin and settle earned
/// 1-3% of the vault. `within_inventory` now only shrinks.
#[test]
fn a_frozen_rescue_with_an_unpriced_remainder_never_deepens() {
    for (amp, lambda) in [(1_u64, 0_u16), (4, 0), (500, 0), (1, 9_990)] {
        let mut m = lkp_market(MarketAsset::Base, amp, lambda, 200_000_000_000, 2_000);
        let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
        m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
        // The other vault pays 50% funding through a swap: that leaves a
        // remainder; then a genuine 8% rise, EMAs following.
        m.deposit_single_sided(MarketAsset::Quote, 80_000_000_000, 1).unwrap();
        m.debt.base_borrow_index_nad += u128::from(NAD) * 5_000 / 10_000;
        m.recognize_interest(MarketAsset::Base).unwrap();
        frozen_rescue_trade(&mut m, MarketAsset::Quote, 1_000_000_000, 1);
        frozen_rescue_trade(&mut m, MarketAsset::Base, 1_000_000_000, 1);
        pin_emas_to_spot(&mut m);
        let target = base_spot(&m) * 10_800 / 10_000;
        let (input, amount) = lkp_toward(&m, target);
        frozen_rescue_trade(&mut m, input, amount, 1);
        pin_emas_to_spot(&mut m);
        assert!(
            m.amm.hlp_funding_base_pricing_offset_nad != 0 || m.amm.hlp_funding_quote_pricing_offset_nad != 0,
            "amp {amp} lambda {lambda}: the fixture needs a remainder"
        );
        let Some((honest, _)) = rescue_outcome(&m, None, false) else {
            panic!("amp {amp} lambda {lambda}: no honest rescue");
        };
        let mut ran = 0;
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            for amount in [10_000_000_000_u64, 100_000_000_000, 400_000_000_000] {
                if let Some((attack, _)) = rescue_outcome(&m, Some((input, amount)), true) {
                    assert!(attack <= honest, "amp {amp} lambda {lambda} {input:?} {amount}: {attack} > {honest}");
                    ran += 1;
                }
            }
        }
        assert!(ran >= 3, "amp {amp} lambda {lambda}: too few pushed rescues ran");
    }
}
