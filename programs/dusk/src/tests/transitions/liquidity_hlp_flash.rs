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
                    let inventory = m.ordinary_inventory_point_nad().unwrap();
                    for asset in [MarketAsset::Base, MarketAsset::Quote] {
                        m.side_mut(asset).reserves.cash_reserve -= 800_000_000_000;
                        m.side_mut(asset).reserves.live_reserve -= 800_000_000_000;
                    }
                    m.rebase_concentrated_curve_after_terminal_hlp_loss(inventory).unwrap();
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

#[test]
fn terminal_paths_exclude_paid_funding_from_pricing() {
    for flash in [false, true] {
        for amplification in [1, 4, 10] {
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                let mut market = market_for_flash(amplification, target, 15_000);
                let offsets_before = (
                    market.amm.hlp_funding_base_pricing_offset_nad,
                    market.amm.hlp_funding_quote_pricing_offset_nad,
                );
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
                // Preserve every other terminal cash flow and ownership change.
                // Only the paid funding bill is excluded from trading principal.
                let mut without_payment = market.clone();
                without_payment.amm.hlp_funding_base_pricing_offset_nad = offsets_before.0;
                without_payment.amm.hlp_funding_quote_pricing_offset_nad = offsets_before.1;
                let borrowed = target.opposite();
                let mut reserves = without_payment.curve_reserves_nad().unwrap();
                let paid = market
                    .normalize_amount(
                        u128::from(interest_paid),
                        market.side(borrowed).asset_decimals,
                    )
                    .unwrap();
                if borrowed == MarketAsset::Base {
                    reserves.base += paid;
                } else {
                    reserves.quote += paid;
                }
                // The pre-payment point, scaled down its price ray so it never
                // exceeds the inventory that remains after the payment.
                let expected = without_payment
                    .frozen_adjusted_ordinary(
                        &without_payment
                            .hlp_curve_basis_from_reserves_nad(reserves)
                            .unwrap(),
                    )
                    .unwrap()
                    .within_inventory(market.ordinary_inventory_point_nad().unwrap())
                    .unwrap();
                assert_eq!(
                    point, expected,
                    "flash={flash} amp={amplification} target={target:?}"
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
// ---------------------------------------------------------------------------

fn frozen_rescue_trade(market: &mut Market, input: MarketAsset, amount: u64, slot: u64) -> u64 {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};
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
    let credit =
        LeverageSwapFeeCredit::from_total_actual_credit(&prepared.leverage_quote(), prepared.quote.fee.claimable_fee_debit)
            .unwrap();
    prepared
        .apply(market, SwapCashPolicy::Spot, credit, slot, 0, ProtocolAuctionSplit::default(), None)
        .unwrap();
    output
}

/// A 1M-a-side pool with a base hLP vault of `vault` atoms whose quote debt
/// grew by `funding_bps` of principal.
fn frozen_rescue_market(amplification: u64, vault: u64, funding_bps: u128) -> Market {
    let mut m = Market::current_layout();
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000_000_000, 1_000_000_000_000).unwrap();
    m.deposit_single_sided(MarketAsset::Base, vault, 1).unwrap();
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
    m.debt.quote_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000;
    m.recognize_interest(MarketAsset::Quote).unwrap();
    m
}

/// A frozen base vault that is EMA-solvent with a funding gap: a partial
/// rescue is its only way back to a hedge.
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
            assert!(quote.full, "a partial rescue quoted at a pushed spot");
            false
        }
        Err(error) => {
            assert_eq!(error, anchor_lang::prelude::error!(ErrorCode::InvalidSettlementPrice));
            true
        }
    }
}

/// Nemesis N120R3-HLP-01: a push in either direction before the quote no
/// longer turns a frozen vault the terminal close faces into a partial rescue.
#[test]
fn frozen_rescue_refuses_a_spot_pushed_from_rest() {
    let fee = LeverageCollateralFee::default();
    for vault in [20_000_000_000_u64, 200_000_000_000] {
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            let mut m = frozen_rescue_market(1, vault, 10_050);
            m.freeze_negative_hlp_vaults().unwrap();
            assert_eq!(m.amm.frozen_hlp_mask, 1);
            assert!(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap().full);
            frozen_rescue_trade(&mut m, input, 100_000_000_000, 2);
            refused(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee));
        }
    }
    // The reported case: the push used to open a partial rescue.
    let mut m = frozen_rescue_market(1, 200_000_000_000, 10_050);
    m.freeze_negative_hlp_vaults().unwrap();
    frozen_rescue_trade(&mut m, MarketAsset::Quote, 100_000_000_000, 2);
    assert!(refused(m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee)));
}

/// Nemesis N120R3-HLP-01: a rescue quoted at rest settles only while the
/// target's spot stays in the band, so pushing the target up between begin
/// and settle is refused. Without the push the rescue unfreezes the vault.
#[test]
fn frozen_rescue_settle_refuses_a_push_after_begin() {
    let fee = LeverageCollateralFee::default();
    let start = frozen_solvent_market();
    let quote = start.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
    assert!(!quote.full);
    let mut honest = start.clone();
    honest.begin_hlp_flash_recovery(quote).unwrap();
    honest.settle_hlp_flash_recovery(quote, 1).unwrap();
    assert_eq!(honest.amm.frozen_hlp_mask, 0);
    let mut m = start.clone();
    m.begin_hlp_flash_recovery(quote).unwrap();
    frozen_rescue_trade(&mut m, MarketAsset::Quote, 100_000_000_000, 1);
    let error = m.settle_hlp_flash_recovery(quote, 1).err().expect("settled at a pushed spot");
    assert_eq!(error, anchor_lang::prelude::error!(ErrorCode::InvalidSettlementPrice));
}

/// Nemesis P160-02: a keeper may sell the released collateral through Dusk
/// inside the session, even when that sale moves the target's price down by
/// more than the band:
/// settle checks only a rise in the target's price, which is what pays a
/// caller. A fall pays ordinary LPs.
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
        let after = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        // The sale moves the target by more than this curve's band (1% / amp).
        assert!(
            (before - after) * 100 * u128::from(amplification) > before,
            "amp {amplification}: the keeper's sale stayed inside the band"
        );
        m.settle_hlp_flash_recovery(quote, 1).unwrap();
        assert_eq!(m.amm.frozen_hlp_mask, 0);
    }
}

/// Nemesis N120R3-HLP-01: a vault that a swap distress-freezes between begin
/// and settle is checked at settle too.
#[test]
fn frozen_rescue_checks_a_vault_frozen_after_begin() {
    let fee = LeverageCollateralFee::default();
    let mut m = frozen_rescue_market(1, 200_000_000_000, 9_950);
    assert_eq!(m.amm.frozen_hlp_mask, 0);
    let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
    assert!(!quote.full);
    m.begin_hlp_flash_recovery(quote).unwrap();
    frozen_rescue_trade(&mut m, MarketAsset::Quote, 100_000_000_000, 1);
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
    let error = m.settle_hlp_flash_recovery(quote, 1).err().expect("settled at a pushed spot");
    assert_eq!(error, anchor_lang::prelude::error!(ErrorCode::InvalidSettlementPrice));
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

/// Nemesis N120R3-HLP-01: after a genuine fall, pushing spot back toward the
/// lagging symmetric EMA does not open a partial rescue, because the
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
/// waits until the EMAs follow spot, then reopens. A concentrated curve's
/// narrower band (P160-01) waits longer.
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

/// Nemesis N120R3-HLP-01, P160-01: the band's edge is exact on whichever
/// side binds, and it narrows with the curve's peak amplification:
/// `ceiling = reference + reference / (100 × amplification)`.
#[test]
fn frozen_rescue_band_boundary() {
    let fee = LeverageCollateralFee::default();
    for (amplification, funding) in [(1_u64, 9_950_u128), (4, 2_000), (10, 2_000)] {
        let start = frozen_solvent_market_at(amplification, 200_000_000_000, funding);
        assert!(!start.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap().full);
        let step = 100 * u128::from(amplification);
        for side in [MarketAsset::Base, MarketAsset::Quote] {
            let spot = start.current_concentrated_spot_prices_e18().unwrap().unwrap();
            let price = if side == MarketAsset::Base { spot.base_e18 } else { spot.quote_e18 };
            // The lowest reference whose ceiling still admits this spot.
            let (mut low, mut high) = (price * step / (step + 1) - 2, price);
            while low < high {
                let mid = low + (high - low) / 2;
                if mid + mid / step >= price { high = mid } else { low = mid + 1 }
            }
            for (reference, passes) in [(low, true), (low - 1, false)] {
                let mut m = start.clone();
                match side {
                    MarketAsset::Base => m.risk.directional_base_price_ema_e18 = reference,
                    MarketAsset::Quote => m.risk.directional_quote_price_ema_e18 = reference,
                }
                assert_eq!(
                    m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok(),
                    passes,
                    "amp {amplification} {side:?} reference {reference}"
                );
            }
        }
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


/// Keeper P&L, in quote atoms, of a partial rescue followed by selling the
/// released collateral, after an optional same-slot push; `None` when no
/// partial rescue is quoted.
fn frozen_rescue_pnl(start: &Market, push: Option<(MarketAsset, u64)>) -> Option<i128> {
    let fee = LeverageCollateralFee::default();
    let mut m = start.clone();
    let pushed = push.map(|(input, amount)| (input, amount, frozen_rescue_trade(&mut m, input, amount, 1)));
    let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|q| !q.full)?;
    m.begin_hlp_flash_recovery(quote).unwrap();
    m.settle_hlp_flash_recovery(quote, 1).unwrap();
    let mut pnl = -(quote.reserve_credit as i128);
    if let Some((input, amount, out)) = pushed {
        pnl += frozen_rescue_trade(&mut m, input.opposite(), out, 1) as i128 - amount as i128;
    }
    Some(pnl + frozen_rescue_trade(&mut m, MarketAsset::Base, quote.collateral_credit, 1) as i128)
}

/// Nemesis N120R3-HLP-01, P160-01, measured residual: a frozen vault that is
/// still EMA-solvent with a funding gap may be rescued at rest; a push to the
/// band's edge adds at most `BOUND_BPS` of the vault to the keeper's designed
/// edge (DUSK-073), on every curve shape. A flat 1% band allowed 2-4% on
/// concentrated curves.
#[test]
fn frozen_rescue_band_edge_extraction_is_bounded_on_every_curve() {
    const BOUND_BPS: i128 = 100;
    let fee = LeverageCollateralFee::default();
    for (amplification, vault, funding) in [
        (1_u64, 20_000_000_000_u64, 9_950_u128),
        (1, 200_000_000_000, 9_950),
        (4, 200_000_000_000, 9_950),
        (4, 300_000_000_000, 9_950),
        (10, 200_000_000_000, 9_950),
        (10, 200_000_000_000, 8_000),
        (10, 300_000_000_000, 9_950),
    ] {
        let start = frozen_solvent_market_at(amplification, vault, funding);
        let Some(honest) = frozen_rescue_pnl(&start, None) else {
            println!("amp {amplification} vault {vault} funding {funding}: no honest rescue");
            continue;
        };
        let passes = |amount: u64| {
            let mut m = start.clone();
            frozen_rescue_trade(&mut m, MarketAsset::Quote, amount, 1);
            m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).map(|q| !q.full).unwrap_or(false)
        };
        let (mut low, mut high) = (0_u64, 400_000_000_000_u64);
        while high - low > 1_000_000 {
            let mid = low + (high - low) / 2;
            if passes(mid) { low = mid } else { high = mid }
        }
        let mut worst = 0_i128;
        for k in 1..=20_u64 {
            if let Some(attack) = frozen_rescue_pnl(&start, Some((MarketAsset::Quote, low / 20 * k))) {
                worst = worst.max(attack - honest);
            }
        }
        println!(
            "amp {amplification} vault {vault} funding {funding}: band-edge push {low}, worst extra {worst} = {:.3}% of the vault",
            worst as f64 * 100.0 / vault as f64
        );
        assert!(worst * 10_000 <= vault as i128 * BOUND_BPS, "amp {amplification} vault {vault}: extra {worst}");
    }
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
