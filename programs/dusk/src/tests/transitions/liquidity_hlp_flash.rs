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
        let (quote, terms) = fully_backed.price_hlp_flash_recovery(target, fee, fee).unwrap();
        assert!(!quote.full);
        assert!(quote.payment > 0 && quote.collateral_debit > 0);
        fully_backed.begin_hlp_flash_recovery(quote).unwrap();
        fully_backed.settle_hlp_flash_recovery(quote, terms, 2).unwrap();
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
                let (q, terms) = m.price_hlp_flash_recovery(target, fee, fee).unwrap();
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
                m.settle_hlp_flash_recovery(q, terms, 1).unwrap_or_else(|e| panic!("amp={amp} target={target:?} funding={funding_bps}: {e}"));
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

/// A frozen vault's partial rescue waits for spot to sit near its risk EMAs.
/// Lets every EMA follow a genuine move first.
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
    let (quote, terms) = market.price_hlp_flash_recovery(MarketAsset::Base, fee, fee)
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
    market.settle_hlp_flash_recovery(quote, terms, 100_000).unwrap();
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
        let (a, terms_a) = m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        let (b, terms_b) = m.price_hlp_flash_recovery(MarketAsset::Quote, fee, fee).unwrap();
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
        m.settle_hlp_flash_recovery(a, terms_a, 1).unwrap();
        assert_eq!(m.quote_hlp_vault.flash_collateral_debit, b.collateral_debit);
        m.settle_hlp_flash_recovery(b, terms_b, 1).unwrap();
        assert!(m.base_side.reserves.cash_reserve >= cash_after_swap);
        assert_eq!(m.base_side.reserves.flash_receivable, 0);
        assert_eq!(m.quote_side.reserves.flash_receivable, 0);
        m.assert_market_invariants().unwrap();
    }
}

#[test]
fn a_spot_swap_settles_hlp_funding_when_cash_only_covers_its_output() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};

    for amp in [1, 4] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = market_for_flash_with_markup(amp, target, 100, 10_000);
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
            // The vault owes nothing more. The protocol's share takes the cash
            // that is left, and the rest of it stays with the LPs.
            assert_eq!(debt_after, u128::from(vault_after.debt_principal));
            assert_eq!(market.side(borrowed).reserves.cash_reserve, 0);
            let settled = if target == MarketAsset::Base { result.base_rebalance } else { result.quote_rebalance };
            assert_eq!(u128::from(settled.interest_paid), interest_before);
            assert_eq!(settled.protocol_paid, cash_before - output);
            market.assert_market_invariants().unwrap();

            // All indexed funding is paid. Only a purchase of customer
            // inventory can remain, with no write-off or debt rebuild.
            let fee = LeverageCollateralFee::default();
            if let Ok((quote,resumed)) = market.price_hlp_flash_recovery(target, fee, fee) {
                assert!(!quote.full && resumed == 0);
                assert_eq!(quote.borrowed_claim, (-market.hlp_funding_limit.spot_position(target).amount(borrowed)) as u64);
            }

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
                "amp={amp} target={target:?} round trip output={reverse_user_output}");
            reversed.assert_market_invariants().unwrap();

            // A later trade replenishes the borrowed asset.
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
        }
    }
}

#[test]
fn a_cash_constrained_swap_settles_both_hlp_funding_liabilities() {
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
        assert_eq!(u128::from(result.base_rebalance.interest_paid), due_before[0]);
        assert_eq!(u128::from(result.quote_rebalance.interest_paid), due_before[1]);
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let vault = if target == MarketAsset::Base { market.base_hlp_vault } else { market.quote_hlp_vault };
            let debt = Debt::shares_to_debt(vault.debt_shares, market.debt.borrow_index(target.opposite())).unwrap();
            assert_eq!(debt, u128::from(vault.debt_principal));
        }
        market.assert_market_invariants().unwrap();
    }
}

/// A trade that empties the reserve's cash makes the token a vault owes funding
/// in as dear as the push. The vault settles that funding in the trade itself,
/// so what it is worth in its target does not depend on the last atom of cash.
#[test]
fn a_push_that_drains_the_cash_never_costs_a_vault_its_funding() {
    use crate::transitions::amm::SwapRequest;
    fn trade(market: &Market, asset_in: MarketAsset, amount: u64) -> Option<(Market, u64)> {
        let mut next = market.clone();
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: amount,
            protocol_fee_bps: 0,
        };
        let mut prepared = request.prepare(&mut next).ok()?;
        let out = prepared.quote.amount_out;
        prepared.finalize_state(&mut next, 1, 0, ProtocolAuctionSplit::default()).ok()?;
        next.assert_market_invariants().unwrap();
        Some((next, out))
    }
    let mut drained = 0;
    for amp in [1, 4] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for lent_bps in [300, 1_000, 5_000] {
                let mut market = market_for_flash_with_markup(amp, target, 500, 10_000);
                let borrowed = target.opposite();
                let lent = market.side(borrowed).reserves.cash_reserve / 10_000 * lent_bps;
                let index = market.debt.borrow_index(borrowed);
                let shares = Debt::debt_to_shares(lent, index).unwrap();
                let owed = Debt::shares_to_debt(shares, index).unwrap();
                match borrowed {
                    MarketAsset::Base => {
                        market.debt.fixed_base_shares = shares;
                        market.debt.fixed_base_principal = lent;
                    }
                    MarketAsset::Quote => {
                        market.debt.fixed_quote_shares = shares;
                        market.debt.fixed_quote_principal = lent;
                    }
                }
                market.side_mut(borrowed).reserves.cash_reserve -= lent;
                market.side_mut(borrowed).reserves.live_reserve += owed - u128::from(lent);
                market.recognize_interest(borrowed).unwrap();
                market.assert_market_invariants().unwrap();
                let receipts = |m: &Market| match target {
                    MarketAsset::Base => m.base_hlp_vault.hlp_supply,
                    MarketAsset::Quote => m.quote_hlp_vault.hlp_supply,
                };
                let leaves = |m: &Market| {
                    let exit = m.clone().withdraw_single_sided(target, receipts(m)).unwrap_or_else(|e| panic!("{e:?} amp={amp} lent={lent_bps} pos={:?} spot={:?} frozen={}",m.hlp_funding_limit.spot_position(target),m.current_concentrated_spot_price_e18(),m.amm.frozen_hlp_mask));
                    let qty = exit.opposite_amount_out;
                    let mark = m.current_concentrated_spot_price_e18().unwrap().unwrap();
                    let other = m.spot_convert(borrowed,qty.unsigned_abs() as u64,mark,if qty < 0 {Rounding::Up} else {Rounding::Down}).unwrap();
                    u64::try_from(i128::from(exit.target_amount_out) + qty.signum()*i128::from(other)).unwrap()
                };
                // A rebuild leaves the vault whole srLP shares and pays the part
                // of a share left over to its holders' interest lane
                // (`Market::settle_hlp_equity`); after a push a share claims
                // many target atoms. That lane is the holders' too.
                let leftovers = |m: &Market| {
                    let (vault, index, held) = match target {
                        MarketAsset::Base => (
                            m.base_hlp_vault,
                            m.base_hlp_vault.base_interest_growth_index_q64,
                            m.base_hlp_vault.unallocated_base_interest_amount,
                        ),
                        MarketAsset::Quote => (
                            m.quote_hlp_vault,
                            m.quote_hlp_vault.quote_interest_growth_index_q64,
                            m.quote_hlp_vault.unallocated_quote_interest_amount,
                        ),
                    };
                    (index * u128::from(vault.hlp_supply) >> 64) as u64 + held
                };
                let before = leaves(&market);
                for keep in [0_u64, 1, 2] {
                    // The least input that leaves no more than `keep` atoms.
                    let (mut low, mut high) = (1_u64, 1_u64 << 54);
                    while low < high {
                        let amount = low + (high - low) / 2;
                        match trade(&market, target, amount) {
                            Some((after, _)) if after.side(borrowed).reserves.cash_reserve > keep => low = amount + 1,
                            _ => high = amount,
                        }
                    }
                    let Some((pushed, out)) = trade(&market, target, low) else { continue };
                    assert!(pushed.side(borrowed).reserves.cash_reserve <= keep);
                    drained += 1;
                    let Some((back, _)) = trade(&pushed, borrowed, out) else {
                        panic!("amp={amp} target={target:?} lent={lent_bps} keep={keep}: no way back")
                    };
                    // The exit is paid the vault's equity at the mark, before
                    // and after. Between them the push and the push back each
                    // rebuild the vault (a leftover each) and the two exits and
                    // two rebuilds each round under an atom in the pool's
                    // favour, as does reading the lane.
                    let after = leaves(&back) + (leftovers(&back) - leftovers(&market));
                    assert!(after + 4 >= before,
                        "amp={amp} target={target:?} lent={lent_bps} keep={keep}: {before} -> {after}");
                }
            }
        }
    }
    assert!(drained >= 30, "only {drained} drains");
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
/// the price (losses never move the price).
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
    let (quote, terms) = market.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
    assert!(!quote.full);
    let credited = market.base_side.fees.ledger.credited;
    let supply = market.base_hlp_vault.hlp_supply;
    market.begin_hlp_flash_recovery(quote).unwrap();
    market.settle_hlp_flash_recovery(quote, terms, 100_000).unwrap();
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
// A frozen vault's partial rescue at a pushed spot.
// A frozen vault is judged and settled on its claims at the EMA point (on a
// guided curve, the point a fee-free swap reaches), its short and the
// payment valued at the symmetric EMA; settle keeps the pricing point, and the
// quote runs only within 1% of the EMAs.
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
    let (quote, terms) = m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|(q, _)| !q.full)?;
    m.begin_hlp_flash_recovery(quote).unwrap();
    m.settle_hlp_flash_recovery(quote, terms, 1).ok()?;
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
    let (quote, terms) = m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|(q, _)| !q.full)?;
    m.begin_hlp_flash_recovery(quote).unwrap();
    if let (Some((input, amount)), true) = (push, between) {
        pushed = Some((input, amount, try_rescue_trade(&mut m, input, amount, 1)?));
    }
    m.settle_hlp_flash_recovery(quote, terms, 1).ok()?;
    let equity = signed(
        engine::hlp_share_nav_nad_with_prices(&m, MarketAsset::Base, current_hlp_curve_prices(&m).unwrap()).unwrap(),
    )
    .unwrap();
    let mut pnl = -(quote.reserve_credit as i128);
    if let Some((input, amount, out)) = pushed {
        pnl += try_rescue_trade(&mut m, input.opposite(), out, 1)? as i128 - amount as i128;
    }
    // A rescue of an atom or two is too small to sell: it cannot cover the
    // settlement rounding a trade pays first.
    let sold = if quote.collateral_credit > 8 {
        try_rescue_trade(&mut m, MarketAsset::Base, quote.collateral_credit, 1)?
    } else {
        0
    };
    Some((pnl + sold as i128, equity))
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

/// A push in either direction before the quote opens no
/// partial rescue on a vault the terminal close faces. A push that lifts the
/// live value out of the close lands in the partial branch, which reads the
/// EMA point and refuses.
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

/// A terminal flash burns the vault's live srLP shares, so it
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

/// A swap that pushes spot does not lower a frozen
/// vault's EMA-point claims, on native and oracle-guided curves alike; swap
/// fees can only add to them. Reading the point on the native curve rebuilt
/// through the pushed point cost holders up to 13% on guided curves.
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

/// The EMA point is where a fee-free swap from the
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

/// On a guided curve an oracle move parts the
/// native price from the mark. With the EMAs at the mark the EMA point is the
/// priced point, so an honest rescue at rest moves nothing to or from ordinary
/// LPs. The native point at the EMA moved 1.3-3.5% of the vault.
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

/// After a genuine move the EMA point trails spot,
/// and a rescue moves that lag's value between the vault and ordinary LPs,
/// more on a concentrated curve (6% of the vault at a 10% move on a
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

/// Measured per regime: a push before the quote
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

/// An honest rescue moves no executable price.
/// Settle used to rebuild the vault at a new point, which moved spot by up to
/// half the price at large gaps.
#[test]
fn frozen_rescue_settle_keeps_the_spot() {
    let fee = LeverageCollateralFee::default();
    for (amplification, lambda) in RESCUE_SHAPES {
        let (mut m, _) = rescuable_frozen(amplification, lambda, &[9_950, 5_000, 2_000]).unwrap();
        let before = base_spot(&m);
        let (quote, terms) = m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        m.begin_hlp_flash_recovery(quote).unwrap();
        m.settle_hlp_flash_recovery(quote, terms, 1).unwrap();
        assert_eq!(m.amm.frozen_hlp_mask, 0);
        let after = base_spot(&m);
        assert!(
            before.abs_diff(after) * 1_000_000_000 <= before,
            "amp {amplification} lambda {lambda}: spot {before} -> {after}"
        );
    }
}

/// Settle resumes the vault with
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
        let (quote, terms) = m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        assert!(!quote.full);
        m.begin_hlp_flash_recovery(quote).unwrap();
        if let Some((input, amount)) = push {
            frozen_rescue_trade(&mut m, input, amount, 1);
        }
        if freeze {
            let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
            m.freeze_hlp_vault_from_basis(MarketAsset::Base, &basis).unwrap();
        }
        if let Err(error) = m.settle_hlp_flash_recovery(quote, terms, 1) {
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
    // An unfrozen vault whose target is sold between begin and settle:
    // the sale paid its holders.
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

/// The released collateral is priced at the higher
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

/// A keeper may sell the released collateral through Dusk
/// inside the session; settle has no price check to fail.
#[test]
fn frozen_rescue_settles_after_the_keeper_sells_collateral_through_dusk() {
    let fee = LeverageCollateralFee::default();
    for (amplification, funding) in [(1_u64, 5_000_u128), (4, 2_000), (10, 2_000)] {
        let start = frozen_solvent_market_at(amplification, 200_000_000_000, funding);
        let (quote, terms) = start.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
        assert!(!quote.full);
        let mut m = start.clone();
        let before = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        m.begin_hlp_flash_recovery(quote).unwrap();
        frozen_rescue_trade(&mut m, MarketAsset::Base, quote.collateral_credit, 1);
        assert!(m.current_concentrated_spot_price_e18().unwrap().unwrap() < before);
        m.settle_hlp_flash_recovery(quote, terms, 1).unwrap();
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

/// After a genuine fall, pushing spot back toward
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

/// Liveness: after a genuine fall the partial rescue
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

/// After a large fall the rescue reopens only once the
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

/// The band's edges are exact. Each
/// symmetric EMA may sit at most 1% above its own directional EMA and at most
/// 1% below the price the other directional EMA implies; nothing else, and
/// no spot price, enters. A quote vault reads both symmetric EMAs, so all four
/// edges bind it; a base vault reads only the base EMA, so only the base pair
/// binds it. Each case keeps the other checks slack.
#[test]
fn frozen_rescue_band_boundary() {
    let m = frozen_solvent_market();
    let one = PRICE_SCALE;
    let pass = |target: MarketAsset, base: u128, quote: u128, dir_base: u128, dir_quote: u128| {
        let mut risk = m.risk;
        risk.base_price_ema_e18 = base;
        risk.quote_price_ema_e18 = quote;
        risk.directional_base_price_ema_e18 = dir_base;
        risk.directional_quote_price_ema_e18 = dir_quote;
        m.require_frozen_hlp_rescue_price(&risk, target).is_ok()
    };
    let high = one * 1_002 / 1_000;
    let low = one * 995 / 1_000;
    // (name, base pair?, varied value -> (base, quote, dir_base, dir_quote)), each slack elsewhere.
    let cases: [(&str, bool, Box<dyn Fn(u128) -> (u128, u128, u128, u128)>); 4] = [
        ("base EMA above its directional", true, Box::new(move |d| (one, high, d, one))),
        ("quote EMA above its directional", false, Box::new(move |d| (high, one, one, d))),
        ("base EMA below 1 / directional quote", true, Box::new(move |d| (one, low, one, d))),
        ("quote EMA below 1 / directional base", false, Box::new(move |d| (low, one, d, one))),
    ];
    for target in [MarketAsset::Quote, MarketAsset::Base] {
        assert!(pass(target, one, one, one, one));
        for (name, base_pair, at) in cases.iter() {
            let check = |d: u128| {
                let (b, q, db, dq) = at(d);
                pass(target, b, q, db, dq)
            };
            if target == MarketAsset::Base && !base_pair {
                continue;
            }
            let (mut lo, mut hi) = (one * 98 / 100, one);
            assert!(!check(lo) && check(hi), "{target:?} {name}");
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if check(mid) { hi = mid } else { lo = mid }
            }
            // The lowest passing directional EMA is the bound EMA / 1.01.
            assert!(check(hi) && !check(hi - 1), "{target:?} {name}: edge {hi}");
            let expected = one * 10_000 / 10_100;
            assert!(hi.abs_diff(expected) <= 2, "{target:?} {name}: edge {hi}, expected about {expected}");
        }
    }
    // A base vault never reads the symmetric quote EMA: with the base pair at
    // rest, any value of it passes for a base vault, and only values inside
    // the band pass for a quote vault.
    for quote in [one / 2, one * 98 / 100, one * 102 / 100, one * 2] {
        assert!(pass(MarketAsset::Base, one, quote, one, one), "base vault, quote EMA {quote}");
        assert!(!pass(MarketAsset::Quote, one, quote, one, one), "quote vault, quote EMA {quote}");
    }
}

/// After a genuine move, while the symmetric EMA lags spot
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

/// After a genuine base rise, a frozen quote vault's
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

/// The lag a rescue may still see (just under 1%) moves at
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

/// The band only gates a frozen vault's partial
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

/// A frozen vault that a genuine move brought back is quoted a partial rescue,
/// and any it is quoted settles. Settle values the vaults at the live price,
/// not at the one the vault froze at: read there, a recovered vault looks
/// insolvent on a steep curve and its holders stay locked.
#[test]
fn every_rescue_quoted_to_a_recovered_vault_settles() {
    let fee = LeverageCollateralFee::default();
    for amplification in [1_u64, 10, 20, 50] {
        let mut settled = 0;
        for funding in [9_900_u128, 10_050, 10_500, 12_000, 15_000] {
            for buy in [10_000_000_000_u64, 100_000_000_000, 300_000_000_000, 600_000_000_000, 1_000_000_000_000] {
                let mut m = frozen_shaped(amplification, 0, 200_000_000_000, funding);
                if try_rescue_trade(&mut m, MarketAsset::Quote, buy, 1).is_none() {
                    continue;
                }
                pin_emas_to_spot(&mut m);
                let Some((quote, terms)) = m.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|(q, _)| !q.full) else {
                    continue;
                };
                let price = m.current_concentrated_spot_price_e18().unwrap().unwrap();
                m.begin_hlp_flash_recovery(quote).unwrap();
                m.settle_hlp_flash_recovery(quote, terms, 1)
                    .unwrap_or_else(|e| panic!("amp={amplification} funding={funding} buy={buy}: {e}"));
                assert!(!m.hlp_frozen(MarketAsset::Base));
                assert!(m.current_concentrated_spot_price_e18().unwrap().unwrap().abs_diff(price) <= price / 1_000_000);
                settled += 1;
            }
        }
        assert!(settled >= 5, "amp={amplification}: {settled}");
    }
}

/// Scope pin for the frozen band: an unfrozen vault is re-hedged at
/// every swap, so a push before its partial rescue earns exactly what the
/// same round trip earns without the rescue.
#[test]
fn unfrozen_partial_rescue_gains_nothing_from_a_push() {
    let fee = LeverageCollateralFee::default();
    // Every swap settles the funding a rescue needs, so more accrues after the
    // push.
    let accrue = |m: &mut Market| {
        m.debt.quote_borrow_index_nad += m.debt.quote_borrow_index_nad / 10_000;
        m.recognize_accrued_interest(MarketAsset::Quote).unwrap();
    };
    let mut measured = 0;
    for vault in [20_000_000_000_u64, 200_000_000_000] {
        for input in [MarketAsset::Quote, MarketAsset::Base] {
            for push in [500_000_000_u64, 1_000_000_000, 4_000_000_000, 8_000_000_000] {
                let start = frozen_rescue_market(1, vault, 9_950);
                assert_eq!(start.amm.frozen_hlp_mask, 0);
                let mut a = start.clone();
                let out = frozen_rescue_trade(&mut a, input, push, 1);
                accrue(&mut a);
                let Some((quote, terms)) = a.price_hlp_flash_recovery(MarketAsset::Base, fee, fee).ok().filter(|(q, _)| !q.full) else {
                    continue;
                };
                a.begin_hlp_flash_recovery(quote).unwrap();
                a.settle_hlp_flash_recovery(quote, terms, 1).unwrap();
                let back = frozen_rescue_trade(&mut a, input.opposite(), out, 1);
                let mut c = start.clone();
                let out_c = frozen_rescue_trade(&mut c, input, push, 1);
                accrue(&mut c);
                let back_c = frozen_rescue_trade(&mut c, input.opposite(), out_c, 1);
                assert_eq!(back, back_c, "vault={vault} push={push} {input:?}: the rescue changed the round trip");
                measured += 1;
            }
        }
    }
    assert!(measured >= 4, "too few unfrozen rescues measured");
}

// ---------------------------------------------------------------------------
// On an oracle-guided curve a genuine move arrives with a
// report. Binding it moves the mark without observing risk, so a caller who
// posts the report and swaps the mark back in the same transaction used to
// hide the move from the directional EMAs: the frozen rescue band opened at
// the full lag, and borrow and leverage admission valued collateral at the
// pushed-back mark. Every trade now caps the directional EMAs at its start
// mark too. The reports here go through the real `bind_oracle`.
// ---------------------------------------------------------------------------

/// A normalized single-feed report source for `bind_oracle`.
#[derive(Clone, Copy)]
struct GuidedFeed {
    key: Pubkey,
    owner: Pubkey,
    sequence: u64,
}

impl GuidedFeed {
    /// Turns a guided fixture's hand-bound runtime into this feed, binds its
    /// first report at the current oracle price, and pins the EMAs at rest.
    fn install(m: &mut Market) -> Self {
        let mut feed = Self {
            key: Pubkey::new_unique(),
            owner: Pubkey::new_unique(),
            sequence: 0,
        };
        m.base_side.asset_mint = Pubkey::new_unique();
        m.quote_side.asset_mint = Pubkey::new_unique();
        let policy = m.oracle.policy;
        m.oracle.policy = crate::state::OraclePolicy {
            format: crate::state::NORMALIZED_ORACLE_V1,
            provider: feed.owner,
            base_account: feed.key,
            base_feed_id: [7; 32],
            lambda_bps: policy.lambda_bps,
            adjustment_cap_nad: policy.adjustment_cap_nad,
            max_age_seconds: 100_000,
            max_age_slots: 100_000,
            max_confidence_bps: 100,
            ..crate::state::OraclePolicy::default()
        };
        let price = m.oracle.runtime.observation().unwrap().price_e18;
        feed.bind(m, price, 1);
        pin_emas_to_spot(m);
        m.observe_current_risk(1).unwrap();
        feed
    }

    /// Binds a report of `price_e18` (six-decimal tokens) at `slot`, as every
    /// instruction does first.
    fn bind(&mut self, m: &mut Market, price_e18: u128, slot: u64) {
        self.sequence += 1;
        let report = crate::state::NormalizedOracleV1 {
            magic: crate::state::NORMALIZED_ORACLE_MAGIC,
            feed_id: [7; 32],
            base_mint: m.base_side.asset_mint,
            quote_mint: m.quote_side.asset_mint,
            price_nad: u64::try_from(price_e18 / 1_000_000_000).unwrap(),
            confidence_nad: 0,
            publish_time: 10_000 + slot as i64,
            publish_slot: slot,
            sequence: self.sequence,
            status: 1,
        };
        let mut data = report.try_to_vec().unwrap();
        let mut lamports = 1;
        let info = AccountInfo::new(&self.key, false, false, &mut lamports, &mut data, &self.owner, false, 0);
        let clock = Clock {
            slot,
            unix_timestamp: 10_000 + slot as i64,
            ..Clock::default()
        };
        m.bind_oracle(&[info], &clock).unwrap();
    }

    fn price(m: &Market) -> u128 {
        m.oracle.runtime.observation().unwrap().price_e18
    }
}

/// A frozen quote vault of `vault` atoms on a native or guided curve, at rest:
/// `frozen_shaped` mirrored.
fn frozen_quote_shaped(amplification: u64, lambda_bps: u16, vault: u64, funding_bps: u128) -> Market {
    let mut m = Market::current_layout();
    m.base_side.asset_decimals = 6;
    m.quote_side.asset_decimals = 6;
    m.debt.base_borrow_index_nad = u128::from(NAD);
    m.debt.quote_borrow_index_nad = u128::from(NAD);
    m.add_liquidity(1_000_000_000_000, 1_000_000_000_000).unwrap();
    m.deposit_single_sided(MarketAsset::Quote, vault, 1).unwrap();
    m.deposit_single_sided(MarketAsset::Base, 20_000_000_000, 1).unwrap();
    m.config.amm.peak_amplification_nad = amplification * NAD;
    let (core, fade) = if amplification == 1 { (0, 0) } else { (100, 400) };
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
    m.debt.base_borrow_index_nad += u128::from(NAD) * funding_bps / 10_000;
    m.recognize_interest(MarketAsset::Base).unwrap();
    pin_emas_to_spot(&mut m);
    let basis = m.hlp_curve_basis_from_reserves_nad(m.curve_reserves_nad().unwrap()).unwrap();
    m.freeze_hlp_vault_from_basis(MarketAsset::Quote, &basis).unwrap();
    pin_emas_to_spot(&mut m);
    m
}

/// The trade at `slot` that brings the base mark to `target_e18`, to 100 atoms.
fn trade_to_base_mark(market: &Market, target_e18: u128, slot: u64) -> (MarketAsset, u64) {
    let input = if target_e18 > base_spot(market) { MarketAsset::Quote } else { MarketAsset::Base };
    let reached = |amount: u64| -> bool {
        let mut c = market.clone();
        try_rescue_trade(&mut c, input, amount, slot).is_none_or(|_| {
            let spot = base_spot(&c);
            if input == MarketAsset::Quote { spot >= target_e18 } else { spot <= target_e18 }
        })
    };
    let (mut low, mut high) = (0_u64, 4_000_000_000_000_u64);
    while high - low > 100 {
        let mid = low + (high - low) / 2;
        if reached(mid) { high = mid } else { low = mid }
    }
    (input, high)
}

/// The rescue quote in `begin_hlp_flash`'s order after its bind: accrue,
/// advance the AMM clock, quote. True when a partial rescue is quoted.
fn partial_rescue_quoted(m: &Market, target: MarketAsset, slot: u64) -> bool {
    let fee = LeverageCollateralFee::default();
    let mut c = m.clone();
    c.accrue_interest_to_slot(slot).unwrap();
    c.advance_amm_clock(slot).unwrap();
    c.quote_hlp_flash_recovery(target, fee, fee).is_ok_and(|q| !q.full)
}

/// The push-back attack above, through the real bind:
/// a report moves a guided mark out of the band; the caller's swap pushes the
/// mark back to within 1% of the lagging symmetric EMA; the rescue stays
/// refused, on every guided shape, for base and quote vaults, rises and falls
/// of 3-20%, pushes to 1.0099%, 1% and 0.9% of the EMA, swap fees of 30 and
/// 1 bp, and right away or ten EMA half-lives after the last observation. An
/// honest rescue at the band edge (EMAs 0.99% behind the moved mark) opens.
#[test]
fn frozen_rescue_refuses_a_report_undone_by_a_push() {
    let half_life = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
    let (mut refused, mut edge_open, mut edges) = (0, 0, 0);
    for (amplification, lambda) in [(1_u64, 5_000_u16), (1, 9_000), (10, 9_000), (10, 9_990)] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for move_ppm in [-200_000_i128, -100_000, -30_000, 30_000, 100_000, 200_000] {
                for (fee_bps, idle) in [(30_u16, 0_u64), (1, 0), (30, 10)] {
                    let mut m = if target == MarketAsset::Base {
                        frozen_shaped(amplification, lambda, 200_000_000_000, 500)
                    } else {
                        frozen_quote_shaped(amplification, lambda, 200_000_000_000, 500)
                    };
                    let mut feed = GuidedFeed::install(&mut m);
                    m.config.swap_fee_bps = fee_bps;
                    m.config.ema_half_life_ms = 600_000;
                    m.config.directional_ema_half_life_ms = 600_000;
                    let slot = 1 + idle * half_life;
                    let price = GuidedFeed::price(&m);
                    feed.bind(&mut m, (price as i128 * (1_000_000 + move_ppm) / 1_000_000) as u128, slot);
                    if partial_rescue_quoted(&m, target, slot) {
                        continue; // the move is inside the band
                    }
                    let mark = base_spot(&m);
                    let lagging = m.risk.base_price_ema_e18;
                    for push_ppm in [10_099_i128, 10_000, 9_000] {
                        let to = if mark < lagging {
                            (lagging as i128 * 1_000_000 / (1_000_000 + push_ppm)) as u128
                        } else {
                            (lagging as i128 * (1_000_000 + push_ppm) / 1_000_000) as u128
                        };
                        let mut pushed = m.clone();
                        let (input, amount) = trade_to_base_mark(&pushed, to, slot);
                        if try_rescue_trade(&mut pushed, input, amount, slot).is_none() {
                            continue;
                        }
                        assert!(
                            !partial_rescue_quoted(&pushed, target, slot),
                            "amp {amplification} lambda {lambda} {target:?} report {move_ppm} fee {fee_bps} idle {idle}: push {push_ppm} opened the rescue"
                        );
                        refused += 1;
                    }
                    let mut honest = m.clone();
                    honest.accrue_interest_to_slot(slot).unwrap();
                    honest.advance_amm_clock(slot).unwrap();
                    set_ema_lag(&mut honest, if mark < lagging { 9_900 } else { -9_900 });
                    honest.risk.last_snapshot_slot = slot;
                    edges += 1;
                    edge_open += usize::from(partial_rescue_quoted(&honest, target, slot));
                }
            }
        }
    }
    println!("pushes refused {refused}; honest band-edge rescues open {edge_open}/{edges}");
    assert!(refused >= 300, "too few pushes: {refused}");
    assert_eq!(edge_open, edges);
}

/// The same attack on admission, which values collateral at the lower of the
/// symmetric and directional EMAs. A report moves the collateral's guided
/// mark down; the caller's swap pushes it back by half, 90% or 99% of the
/// move; then borrow (and leverage) binds the same report and observes. The
/// borrow capacity is no higher than an honest borrow right after the
/// report, and the leverage admission price no higher than the honest one.
/// Before the fix the push back raised capacity by up to 37%.
#[test]
fn admission_ignores_a_push_that_undoes_a_report() {
    let fee = LeverageCollateralFee::default();
    let mut checked = 0;
    for (amplification, lambda) in [(1_u64, 5_000_u16), (1, 9_000), (10, 9_000), (10, 9_990)] {
        for move_ppm in [-300_000_i128, -100_000, -50_000, 50_000, 100_000, 300_000] {
            // The collateral is the asset whose price the report lowers.
            let collateral = if move_ppm < 0 { MarketAsset::Base } else { MarketAsset::Quote };
            for share in [0.5_f64, 0.9, 0.99] {
                let mut start = shaped_rescue_market(amplification, lambda, 20_000_000_000, 0);
                let mut feed = GuidedFeed::install(&mut start);
                let slot = 2;
                let report = (GuidedFeed::price(&start) as i128 * (1_000_000 + move_ppm) / 1_000_000) as u128;
                let admission = |m: &Market| {
                    let capacity = m
                        .borrow_capacity_quote(collateral, 50_000_000_000, fee, None)
                        .unwrap()
                        .max_debt_by_health;
                    let price = match collateral {
                        MarketAsset::Base => m.risk.directional_base_price_ema_e18.min(m.risk.base_price_ema_e18),
                        MarketAsset::Quote => m.risk.directional_quote_price_ema_e18.min(m.risk.quote_price_ema_e18),
                    };
                    (capacity, price)
                };
                let mut honest = start.clone();
                let mut honest_feed = feed;
                honest_feed.bind(&mut honest, report, slot);
                honest.update_at_slot(slot).unwrap();
                let (honest_capacity, honest_price) = admission(&honest);
                let moved = base_spot(&honest);
                let rest = base_spot(&start);
                let back = (moved as f64 + (rest as f64 - moved as f64) * share) as u128;
                let mut m = start.clone();
                feed.bind(&mut m, report, slot);
                let (input, amount) = trade_to_base_mark(&m, back, slot);
                if try_rescue_trade(&mut m, input, amount, slot).is_none() {
                    continue;
                }
                // The borrow (or a leverage open after its own prepare)
                // binds the same report and observes the pushed mark.
                feed.bind(&mut m, report, slot);
                m.update_at_slot(slot).unwrap();
                let (capacity, price) = admission(&m);
                assert!(
                    capacity <= honest_capacity,
                    "amp {amplification} lambda {lambda} report {move_ppm} push back {share}: capacity {capacity} > honest {honest_capacity}"
                );
                assert!(
                    price <= honest_price,
                    "amp {amplification} lambda {lambda} report {move_ppm} push back {share}: admission price {price} > honest {honest_price}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 60, "too few rows: {checked}");
}

/// The trade-start cap is not specific to reports: any move of the mark since
/// the last observation (here a recenter applied as the controller commits
/// one, before the trade) is a mark the market held, and a trade that undoes
/// it still records it.
#[test]
fn a_trade_records_the_mark_it_started_from() {
    for amplification in [10_u64, 500] {
        for direction in [-1_i128, 1] {
            let mut m = frozen_shaped(amplification, 0, 200_000_000_000, 0);
            let rest = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
            // Move the center by 2% at unchanged inventory, unobserved.
            let center = m.amm.center_price_e18;
            let moved_center = (center as i128 * (1_000 + 20 * direction) / 1_000) as u128;
            let ordinary = m.ordinary_curve_point_nad().unwrap();
            m.amm.center_price_e18 = moved_center;
            m.amm.concentrated_curve_cache = crate::transitions::amm::prepare_concentrated_cache_at_point(
                ordinary.base_reserve,
                ordinary.quote_reserve,
                moved_center,
                m.config.amm.concentrated_curve_parameters().unwrap(),
            )
            .unwrap();
            let start = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
            assert_ne!(start.base_e18, rest.base_e18);
            // The trade undoes the move.
            let (input, amount) = trade_to_base_mark(&m, rest.base_e18, 1);
            frozen_rescue_trade(&mut m, input, amount, 1);
            let (dir_base, dir_quote) = (m.risk.directional_base_price_ema_e18, m.risk.directional_quote_price_ema_e18);
            if start.base_e18 < rest.base_e18 {
                assert_eq!(dir_base, start.base_e18, "amp {amplification}: base start not recorded");
                assert_eq!(m.risk.directional_base_price_ema_remainder_nad, 0);
            } else {
                let quote_start = Price::invert(start.base_e18, Rounding::Down).unwrap();
                assert_eq!(dir_quote, quote_start, "amp {amplification}: quote start not recorded");
                assert_eq!(m.risk.directional_quote_price_ema_remainder_nad, 0);
            }
        }
    }
}

/// A frozen base vault reads only the symmetric base EMA.
/// After a genuine base rise its rescue opens as soon as the base pair is
/// inside the band, without waiting for the symmetric quote EMA it never
/// reads; at that moment the quote is the one a consistent quote EMA would
/// give, and its transfer stays inside the accepted lag residual. Before,
/// the band waited up to 1.57 half-lives longer after a 200% rise.
#[test]
fn frozen_base_rescue_does_not_wait_for_the_quote_ema() {
    let fee = LeverageCollateralFee::default();
    let half_life = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
    let band = 10_100_u128;
    let base_pair = |r: &Risk| {
        r.base_price_ema_e18 <= r.directional_base_price_ema_e18 * band / 10_000
            && (r.base_price_ema_e18 * r.directional_quote_price_ema_e18 / PRICE_SCALE) * band >= PRICE_SCALE * 10_000
    };
    let mut worst_bps = 0_i128;
    for (amplification, lambda) in [(1_u64, 0_u16), (10, 0), (500, 0), (1, 9_000)] {
        for rise_bps in [500_i128, 20_000] {
            let mut m = frozen_shaped(amplification, lambda, 200_000_000_000, 500);
            m.config.ema_half_life_ms = 600_000;
            m.config.directional_ema_half_life_ms = 600_000;
            let target = (base_spot(&m) as i128 * (10_000 + rise_bps) / 10_000) as u128;
            let (input, amount) = trade_toward_base_spot(&m, target);
            frozen_rescue_trade(&mut m, input, amount, 1);
            let mut slot = 1;
            loop {
                slot += half_life / 100;
                assert!(slot < 40 * half_life, "amp {amplification} rise {rise_bps}: never opened");
                m.last_update_slot = slot;
                m.advance_amm_clock(slot).unwrap();
                m.observe_current_risk(slot).unwrap();
                if !base_pair(&m.current_risk_at_slot(slot).unwrap()) {
                    assert!(!m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).is_ok_and(|q| !q.full));
                    continue;
                }
                let quote = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee);
                assert!(
                    quote.as_ref().is_ok_and(|q| !q.full),
                    "amp {amplification} rise {rise_bps}: base pair in band, rescue refused: {quote:?}"
                );
                let quote = quote.unwrap();
                let mut consistent = m.clone();
                consistent.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / consistent.risk.base_price_ema_e18;
                let same = consistent.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
                assert_eq!(
                    (quote.collateral_debit, quote.reserve_credit, quote.reference_equity),
                    (same.collateral_debit, same.reserve_credit, same.reference_equity)
                );
                let vault = signed(m.normalize_amount(200_000_000_000, 6).unwrap()).unwrap();
                let gain = rescue_transfer_nad(&m, MarketAsset::Base).unwrap_or(0);
                worst_bps = worst_bps.max(gain.abs() * 10_000 / vault);
                break;
            }
        }
    }
    // The accepted lag residual: about 0.55% of the vault at 500x.
    assert!(worst_bps <= 56, "transfer at the opening {worst_bps} bps of the vault");
}

/// What an honest partial rescue of `target` moves to ordinary LPs, target
/// nad at the live mark, settled at the market's slot. None when no partial
/// rescue is quoted or settle refuses.
fn rescue_transfer_nad(market: &Market, target: MarketAsset) -> Option<i128> {
    let fee = LeverageCollateralFee::default();
    let mut m = market.clone();
    let slot = m.amm.last_observation_slot;
    let prices = current_hlp_curve_prices(&m).unwrap();
    let nav = |m: &Market| -> Option<i128> { signed(engine::hlp_share_nav_nad_with_prices(m, target, prices).ok()?).ok() };
    let before = nav(&m)?;
    let (quote, terms) = m.price_hlp_flash_recovery(target, fee, fee).ok().filter(|(q, _)| !q.full)?;
    m.begin_hlp_flash_recovery(quote).unwrap();
    m.settle_hlp_flash_recovery(quote, terms, slot).ok()?;
    let after = nav(&m)?;
    let released = signed(m.normalize_amount(u128::from(quote.collateral_credit), 6).unwrap()).unwrap();
    let paid = signed(
        engine::asset_value_in_target_nad_with_prices(&m, prices, target.opposite(), quote.reserve_credit, target).unwrap(),
    )
    .unwrap();
    Some(-(after - before + released - paid))
}

/// Accepted residual: before a report, a caller pushes the
/// mark against the coming move under the old report, as far as the band's
/// cross check allows (the push is observed), then binds the report and
/// rescues, then unwinds the push. The band admits more than 1% of lag
/// against the honest post-report mark (up to the adjustment clamp on a
/// lambda 0.999 curve, where the report does not move the pushed mark), but
/// the push costs more than the rescue moves: neither a holder of the whole
/// vault nor an owner of the whole ordinary pool nets more than 0.01% of the
/// vault, at zero swap fee. Values at the honest post-report prices.
#[test]
fn a_push_before_the_report_does_not_pay_for_a_rescue() {
    let fee = LeverageCollateralFee::default();
    let (mut opened, mut worst_lag_ppm, mut best_holder_bps, mut best_lp_bps) = (0, 0_i128, i128::MIN, i128::MIN);
    for (amplification, lambda) in [(1_u64, 5_000_u16), (1, 9_000), (10, 9_990)] {
        for vault_atoms in [200_000_000_000_u64, 900_000_000_000] {
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                for move_ppm in [-60_000_i128, -40_000, -25_000, -15_000, 15_000, 25_000, 40_000, 60_000] {
                    for push_ppm in [9_000_i128, 9_900] {
                        let mut start = if target == MarketAsset::Base {
                            frozen_shaped(amplification, lambda, vault_atoms, 500)
                        } else {
                            frozen_quote_shaped(amplification, lambda, vault_atoms, 500)
                        };
                        let feed = GuidedFeed::install(&mut start);
                        start.config.swap_fee_bps = 0;
                        let slot = 2;
                        let report = (GuidedFeed::price(&start) as i128 * (1_000_000 + move_ppm) / 1_000_000) as u128;
                        let mut honest = start.clone();
                        let mut honest_feed = feed;
                        honest_feed.bind(&mut honest, report, slot);
                        honest.accrue_interest_to_slot(slot).unwrap();
                        honest.advance_amm_clock(slot).unwrap();
                        let honest_mark = base_spot(&honest) as i128;
                        let prices = current_hlp_curve_prices(&honest).unwrap();
                        let vault = signed(honest.normalize_amount(u128::from(vault_atoms), 6).unwrap()).unwrap();
                        let lagging = start.risk.base_price_ema_e18 as i128;
                        let to = if move_ppm < 0 {
                            lagging * (1_000_000 + push_ppm) / 1_000_000
                        } else {
                            lagging * 1_000_000 / (1_000_000 + push_ppm)
                        } as u128;
                        let mut m = start.clone();
                        let (input, amount) = trade_to_base_mark(&m, to, slot);
                        let Some(out) = try_rescue_trade(&mut m, input, amount, slot) else {
                            continue;
                        };
                        let mut pushed_feed = feed;
                        pushed_feed.bind(&mut m, report, slot);
                        if !partial_rescue_quoted(&m, target, slot) {
                            continue;
                        }
                        m.accrue_interest_to_slot(slot).unwrap();
                        m.advance_amm_clock(slot).unwrap();
                        let nav = |x: &Market| signed(engine::hlp_share_nav_nad_with_prices(x, target, prices).unwrap()).unwrap();
                        let before = nav(&honest);
                        let (quote, terms) = m.price_hlp_flash_recovery(target, fee, fee).unwrap();
                        m.begin_hlp_flash_recovery(quote).unwrap();
                        if m.settle_hlp_flash_recovery(quote, terms, slot).is_err() {
                            continue;
                        }
                        let Some(back) = try_rescue_trade(&mut m, input.opposite(), out, slot) else {
                            continue;
                        };
                        let value = |asset: MarketAsset, atoms: u64| {
                            signed(engine::asset_value_in_target_nad_with_prices(&m, prices, asset, atoms, target).unwrap()).unwrap()
                        };
                        // Positive: ordinary LPs gain from the vault.
                        let transfer = -(nav(&m) - before + value(target, quote.collateral_credit)
                            - value(target.opposite(), quote.reserve_credit));
                        let push = value(input, back.abs_diff(amount)) * if back >= amount { 1 } else { -1 };
                        opened += 1;
                        worst_lag_ppm = worst_lag_ppm.max((lagging - honest_mark).abs() * 1_000_000 / honest_mark);
                        best_holder_bps = best_holder_bps.max((push - transfer) * 10_000 / vault);
                        best_lp_bps = best_lp_bps.max((push + transfer) * 10_000 / vault);
                    }
                }
            }
        }
    }
    println!("push before the report: {opened} rescues, admitted lag up to {worst_lag_ppm} ppm, best net: holder {best_holder_bps} bps, ordinary LPs {best_lp_bps} bps of the vault");
    assert!(opened >= 20, "too few rescues: {opened}");
    assert!(best_holder_bps <= 1 && best_lp_bps <= 1, "holder {best_holder_bps} bps, LPs {best_lp_bps} bps");
}

/// Borrowing under the previous report after the price moved
/// (any report no older than the last bound one, within `max_age`) is an
/// oracle-policy matter, out of scope here. A push before the new report adds
/// nothing to it: the capacity is never above the stale-report borrow's,
/// since the push's own observation and start cap hold the directional EMA at
/// most at the old report's mark, and it never pays (debt over the collateral's
/// value at the new report, after the push's round trip).
#[test]
fn a_push_before_the_report_never_beats_a_stale_report_borrow() {
    let fee = LeverageCollateralFee::default();
    let (mut rows, mut stale_pays) = (0, 0);
    for (amplification, lambda) in [(1_u64, 9_000_u16), (10, 5_000), (10, 9_990)] {
        for fee_bps in [0_u16, 30] {
            for move_ppm in [-300_000_i128, -100_000, 100_000, 300_000] {
                let collateral = if move_ppm < 0 { MarketAsset::Base } else { MarketAsset::Quote };
                for collateral_atoms in [50_000_000_000_u64, 300_000_000_000] {
                    let mut start = shaped_rescue_market(amplification, lambda, 20_000_000_000, 0);
                    let feed = GuidedFeed::install(&mut start);
                    start.config.swap_fee_bps = fee_bps;
                    let slot = 2;
                    let report = (GuidedFeed::price(&start) as i128 * (1_000_000 + move_ppm) / 1_000_000) as u128;
                    let capacity = |m: &Market| {
                        m.borrow_capacity_quote(collateral, collateral_atoms, fee, None)
                            .unwrap()
                            .max_debt_by_health
                    };
                    // The collateral's value in debt atoms at the new report.
                    let value = match collateral {
                        MarketAsset::Base => collateral_atoms as u128 * report / PRICE_SCALE,
                        MarketAsset::Quote => collateral_atoms as u128 * PRICE_SCALE / report,
                    } as i128;
                    let mut stale = start.clone();
                    stale.update_at_slot(slot).unwrap();
                    let stale_capacity = capacity(&stale);
                    stale_pays += usize::from(stale_capacity as i128 > value);
                    for push_ppm in [10_000_i128, 50_000, 200_000] {
                        let mut m = start.clone();
                        let rest = base_spot(&m) as i128;
                        let to = match collateral {
                            MarketAsset::Base => rest * (1_000_000 + push_ppm) / 1_000_000,
                            MarketAsset::Quote => rest * 1_000_000 / (1_000_000 + push_ppm),
                        } as u128;
                        let (input, amount) = trade_to_base_mark(&m, to, slot);
                        let Some(out) = try_rescue_trade(&mut m, input, amount, slot) else {
                            continue;
                        };
                        let mut pushed_feed = feed;
                        pushed_feed.bind(&mut m, report, slot);
                        m.update_at_slot(slot).unwrap();
                        let pushed_capacity = capacity(&m);
                        let Some(back) = try_rescue_trade(&mut m, input.opposite(), out, slot) else {
                            continue;
                        };
                        assert_eq!(input, collateral.opposite());
                        assert!(
                            pushed_capacity <= stale_capacity,
                            "amp {amplification} lambda {lambda} fee {fee_bps} report {move_ppm} collateral {collateral_atoms} push {push_ppm}: {pushed_capacity} > stale {stale_capacity}"
                        );
                        let net = pushed_capacity as i128 - value - (amount as i128 - back as i128);
                        assert!(
                            net <= 0,
                            "amp {amplification} lambda {lambda} fee {fee_bps} report {move_ppm} collateral {collateral_atoms} push {push_ppm}: net {net}"
                        );
                        rows += 1;
                    }
                }
            }
        }
    }
    println!("push before the report, borrow: {rows} rows; the stale-report borrow alone pays in {stale_pays} setups (oracle policy)");
    assert!(rows >= 100, "too few rows: {rows}");
}

/// Distance of `a` from `b` in parts per billion of `b`.
fn ppb(a: u128, b: u128) -> u128 {
    a.abs_diff(b) * 1_000_000_000 / b.max(1)
}

/// The start a trade caps at is the live mark after
/// the trade's own preparation (accrual, ramp, recenter, funding, a report
/// bound before it), so the cap records only a mark the market held, never a
/// lower one; and the trade records it. Native and guided curves, frozen or
/// not, reports of +-15%, right away or ten EMA half-lives after the last
/// observation, small and 8%-of-pool trades either way.
#[test]
fn a_trade_starts_at_the_live_mark_and_records_it() {
    use crate::transitions::{amm::SwapRequest, liquidity::SwapCashPolicy, LeverageSwapFeeCredit};
    let half_life = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
    let mut checked = 0;
    for (amplification, lambda) in [(10_u64, 0_u16), (1, 9_000), (10, 9_990)] {
        for frozen in [false, true] {
            for move_ppm in [0_i128, -150_000, 150_000] {
                if lambda == 0 && move_ppm != 0 {
                    continue;
                }
                for idle in [0_u64, 10] {
                    let mut m = if frozen {
                        frozen_shaped(amplification, lambda, 200_000_000_000, 500)
                    } else {
                        shaped_rescue_market(amplification, lambda, 200_000_000_000, 500)
                    };
                    let slot = 2 + idle * half_life;
                    if lambda > 0 {
                        let mut feed = GuidedFeed::install(&mut m);
                        let price = GuidedFeed::price(&m);
                        feed.bind(&mut m, (price as i128 * (1_000_000 + move_ppm) / 1_000_000) as u128, slot);
                    }
                    for (input, amount) in [
                        (MarketAsset::Base, 1_000_000_u64),
                        (MarketAsset::Base, 80_000_000_000),
                        (MarketAsset::Quote, 1_000_000),
                        (MarketAsset::Quote, 80_000_000_000),
                    ] {
                        let mut c = m.clone();
                        let request = SwapRequest {
                            current_slot: slot,
                            current_unix_timestamp: 0,
                            asset_in: input,
                            reserve_credit: amount,
                            protocol_fee_bps: 0,
                        };
                        let Ok(mut prepared) = request.prepare(&mut c) else {
                            continue;
                        };
                        let start = prepared.quote.start_price_e18;
                        let live = base_spot(&c);
                        assert!(
                            ppb(start, live) <= 1,
                            "amp {amplification} lambda {lambda} frozen {frozen} report {move_ppm} idle {idle} {input:?} {amount}: start {start} live {live}"
                        );
                        let credit = LeverageSwapFeeCredit::from_total_actual_credit(
                            &prepared.leverage_quote(),
                            prepared.quote.fee.claimable_fee_debit,
                        )
                        .unwrap();
                        if prepared
                            .apply(&mut c, SwapCashPolicy::Spot, credit, slot, 0, ProtocolAuctionSplit::default(), None)
                            .is_err()
                        {
                            continue;
                        }
                        // The asset whose price the trade raised keeps its start.
                        let r = c.risk;
                        let recorded = if input == MarketAsset::Quote {
                            (r.directional_base_price_ema_e18, r.directional_base_price_ema_remainder_nad) <= (start, 0)
                        } else {
                            let quote = Price::invert(start, Rounding::Down).unwrap();
                            (r.directional_quote_price_ema_e18, r.directional_quote_price_ema_remainder_nad) <= (quote, 0)
                        };
                        assert!(
                            recorded,
                            "amp {amplification} lambda {lambda} frozen {frozen} report {move_ppm} idle {idle} {input:?} {amount}: start not recorded"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    println!("trade starts checked and recorded: {checked}");
    assert!(checked >= 80, "too few trades: {checked}");
}

/// On a guided curve, a report followed by a push
/// back (all of the report's move, or 1.5 times it) leaves every price EMA,
/// symmetric and directional, both assets, where an honest observation at the
/// report followed by the same push leaves it: right after, and after the
/// EMAs integrate one slot, a tenth, one and five half-lives more. Right away
/// or ten half-lives after the last observation; directional half-life 10 or
/// 1 minute.
#[test]
fn a_push_back_leaves_the_emas_as_an_honest_observation_would() {
    let half_life = 600_000 / crate::constants::TARGET_MS_PER_SLOT;
    let same = |a: &Risk, b: &Risk| {
        [
            (a.base_price_ema_e18, b.base_price_ema_e18),
            (a.quote_price_ema_e18, b.quote_price_ema_e18),
            (a.directional_base_price_ema_e18, b.directional_base_price_ema_e18),
            (a.directional_quote_price_ema_e18, b.directional_quote_price_ema_e18),
        ]
        .iter()
        .all(|&(x, y)| ppb(x, y) <= 1)
    };
    let mut rows = 0;
    for (amplification, lambda) in [(1_u64, 9_000_u16), (10, 9_990)] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for move_ppm in [-200_000_i128, -10_000, 50_000] {
                for idle in [0_u64, 10] {
                    for (directional_ms, share_pct) in [(600_000_u64, 100_i128), (60_000, 150)] {
                        let mut start = if target == MarketAsset::Base {
                            frozen_shaped(amplification, lambda, 200_000_000_000, 500)
                        } else {
                            frozen_quote_shaped(amplification, lambda, 200_000_000_000, 500)
                        };
                        let mut feed = GuidedFeed::install(&mut start);
                        start.config.ema_half_life_ms = 600_000;
                        start.config.directional_ema_half_life_ms = directional_ms;
                        let slot = 2 + idle * half_life;
                        let report = (GuidedFeed::price(&start) as i128 * (1_000_000 + move_ppm) / 1_000_000) as u128;
                        let mut attack = start.clone();
                        feed.bind(&mut attack, report, slot);
                        let moved = base_spot(&attack) as i128;
                        let rest = base_spot(&start) as i128;
                        let back = (moved + (rest - moved) * share_pct / 100) as u128;
                        let (input, amount) = trade_to_base_mark(&attack, back, slot);
                        let mut honest = attack.clone();
                        honest.update_at_slot(slot).unwrap();
                        if try_rescue_trade(&mut attack, input, amount, slot).is_none()
                            || try_rescue_trade(&mut honest, input, amount, slot).is_none()
                            // The honest update may freeze a vault the attack's
                            // swap does not; that changes the trade, not the cap.
                            || attack.amm.frozen_hlp_mask != honest.amm.frozen_hlp_mask
                        {
                            continue;
                        }
                        let row = format!("amp {amplification} lambda {lambda} {target:?} report {move_ppm} idle {idle} directional {directional_ms} push {share_pct}%");
                        assert!(same(&attack.risk, &honest.risk), "{row}: EMAs differ");
                        for later in [1_u64, half_life / 10, half_life, 5 * half_life] {
                            let (a, h) = (
                                attack.current_risk_at_slot(slot + later).unwrap(),
                                honest.current_risk_at_slot(slot + later).unwrap(),
                            );
                            assert!(same(&a, &h), "{row}: EMAs differ {later} slots later");
                        }
                        rows += 1;
                    }
                }
            }
        }
    }
    println!("push backs matching an honest observation: {rows}");
    assert!(rows >= 30, "too few rows: {rows}");
}

/// Begin binds the report without observing it. Before
/// losses kept the price, the close lifted the mark (+8.4% on a flat curve
/// guided at lambda 0.5, +1.6% at 0.9, +0.2% on a 10x curve) and could hide
/// that report; now it keeps the mark, and still caps at the mark it started
/// from (a remainder cut by `bound_unpriced_funding_inventory` moves it): after the close and a
/// borrow's bind and update, the directional base EMA is where an honest
/// update before the close leaves it, the report's mark.
#[test]
fn a_terminal_flash_close_records_the_mark_it_started_from() {
    let fee = LeverageCollateralFee::default();
    for (amplification, lambda) in [(1_u64, 5_000_u16), (1, 9_000), (10, 9_000)] {
        for report_ppm in [-10_000_i128, -20_000, -50_000] {
            let mut m = shaped_rescue_market(amplification, lambda, 200_000_000_000, 10_050);
            let mut feed = GuidedFeed::install(&mut m);
            m.freeze_negative_hlp_vaults().unwrap();
            let report = (GuidedFeed::price(&m) as i128 * (1_000_000 + report_ppm) / 1_000_000) as u128;
            feed.bind(&mut m, report, 2);
            let close = |m: &mut Market| {
                m.accrue_interest_to_slot(2).unwrap();
                m.advance_amm_clock(2).unwrap();
                let q = m.quote_hlp_flash_recovery(MarketAsset::Base, fee, fee).unwrap();
                assert!(q.full);
                m.begin_hlp_flash_recovery(q).unwrap();
                m.settle_terminal_hlp_flash(q, u64::MAX, 2).unwrap();
            };
            let mut attack = m.clone();
            close(&mut attack);
            let mut honest = m.clone();
            honest.update_at_slot(2).unwrap();
            close(&mut honest);
            assert_eq!(base_spot(&attack), base_spot(&m), "the close keeps the mark (losses keep the price)");
            for x in [&mut attack, &mut honest] {
                feed.clone().bind(x, report, 2);
                x.update_at_slot(2).unwrap();
            }
            let dir = |x: &Market| (x.risk.directional_base_price_ema_e18, x.risk.directional_base_price_ema_remainder_nad);
            assert_eq!(dir(&attack), dir(&honest), "amp {amplification} lambda {lambda} report {report_ppm}");
            assert_eq!(dir(&attack), (base_spot(&m), 0));
        }
    }
}

/// The native terminal close (`close_insolvent_hlp`) only
/// advances the clock before it absorbs the loss and rebases the curve, so a
/// report bound in the same instruction was never observed; before losses
/// kept the price, the close pushed the base mark down and hid a base rise
/// from the quote directional EMA (up to 2.5% above the reported mark). It now
/// keeps the mark; the handler still reads the start mark before
/// the waterfall and caps at it after the end observation; this runs its
/// market steps in the same order. After the close, a borrow's bind and
/// update, both directional EMAs are where an honest update before the close
/// leaves them.
#[test]
fn a_native_terminal_close_records_the_mark_it_started_from() {
    for (amplification, lambda) in [(1_u64, 5_000_u16), (1, 9_000), (10, 9_000)] {
        for report_ppm in [10_000_i128, 20_000, 50_000, -20_000] {
            let mut m = shaped_rescue_market(amplification, lambda, 200_000_000_000, 10_050);
            let mut feed = GuidedFeed::install(&mut m);
            m.freeze_negative_hlp_vaults().unwrap();
            let report = (GuidedFeed::price(&m) as i128 * (1_000_000 + report_ppm) / 1_000_000) as u128;
            feed.bind(&mut m, report, 2);
            // `CloseInsolventHlp::update_and_validate` then `handle`, market side.
            let close = |m: &mut Market| {
                m.accrue_interest_to_slot(2).unwrap();
                m.advance_amm_clock(2).unwrap();
                let start = m.operation_start_mark_e18().unwrap();
                let plan = m.prepare_terminal_hlp_waterfall(MarketAsset::Base, 2, 0, 0).unwrap();
                plan.consume(m, u64::MAX).unwrap();
                let pricing = m.pricing_point_before_loss().unwrap();
                m.finalize_amm_socialized_loss_and_observe_risk(2, pricing).unwrap();
                m.cap_risk_at_operation_start(start).unwrap();
            };
            let mut attack = m.clone();
            close(&mut attack);
            let mut honest = m.clone();
            honest.update_at_slot(2).unwrap();
            close(&mut honest);
            assert_eq!(base_spot(&attack), base_spot(&m), "the close keeps the mark (losses keep the price)");
            for x in [&mut attack, &mut honest] {
                feed.clone().bind(x, report, 2);
                x.update_at_slot(2).unwrap();
            }
            let dir = |x: &Market| {
                (
                    x.risk.directional_base_price_ema_e18,
                    x.risk.directional_base_price_ema_remainder_nad,
                    x.risk.directional_quote_price_ema_e18,
                    x.risk.directional_quote_price_ema_remainder_nad,
                )
            };
            assert_eq!(dir(&attack), dir(&honest), "amp {amplification} lambda {lambda} report {report_ppm}");
        }
    }
}

/// A flash-liquidation settle may bind a report its begin
/// did not observe. A pool loss used to move the mark (here a base write-off
/// lifted the base price); it now keeps it, and the settle still records the
/// mark it started from: after
/// it, and a borrow's bind and update, the directional base EMA is where an
/// honest update before the settle leaves it.
#[test]
fn a_loss_bearing_flash_liquidation_settle_records_the_mark_it_started_from() {
    use crate::transitions::{flash_liquidation::LiquidationPositionRef, flash_settlement::LiquidationPositionMut};
    for (amplification, lambda) in [(1_u64, 5_000_u16), (1, 9_000), (10, 9_990)] {
        for report_ppm in [-10_000_i128, -50_000] {
            let mut m = shaped_rescue_market(amplification, lambda, 20_000_000_000, 0);
            let mut feed = GuidedFeed::install(&mut m);
            // A base borrow of 20k against 5k quote collateral, insolvent.
            let debt = 20_000_000_000_u64;
            let mut position = crate::state::BorrowPosition::default();
            position.fixed_base_shares = u128::from(debt);
            position.fixed_base_principal = debt;
            position.quote_collateral = 5_000_000_000;
            position.base_liquidation_cf_bps = 9_000;
            position.quote_liquidation_cf_bps = 9_000;
            m.debt.fixed_base_shares += u128::from(debt);
            m.debt.fixed_base_principal += debt;
            m.base_side.reserves.cash_reserve -= debt;
            // Begin observes at the old report; settle binds a new one.
            m.update_at_slot(2).unwrap();
            let report = (GuidedFeed::price(&m) as i128 * (1_000_000 + report_ppm) / 1_000_000) as u128;
            feed.bind(&mut m, report, 2);
            let start = base_spot(&m);
            let settle = |x: &mut Market| {
                let mut p = position.clone();
                let allocation =
                    x.liquidation_debt_allocation(&LiquidationPositionRef::Borrow(&p), MarketAsset::Base, u128::from(debt)).unwrap();
                let (loss, _) = x
                    .settle_flash_recovery(&mut LiquidationPositionMut::Borrow(&mut p), MarketAsset::Base, allocation, 5_000_000_000, 5_000_000_000, true, 2)
                    .unwrap();
                assert!(loss.principal_written_off > 0, "a pool loss");
            };
            let mut attack = m.clone();
            settle(&mut attack);
            let mut honest = m.clone();
            honest.update_at_slot(2).unwrap();
            settle(&mut honest);
            assert_eq!(base_spot(&attack), start, "the loss keeps the base mark (losses keep the price)");
            for x in [&mut attack, &mut honest] {
                feed.clone().bind(x, report, 2);
                x.update_at_slot(2).unwrap();
            }
            let dir = |x: &Market| (x.risk.directional_base_price_ema_e18, x.risk.directional_base_price_ema_remainder_nad);
            assert_eq!(dir(&attack), dir(&honest), "amp {amplification} lambda {lambda} report {report_ppm}");
            assert_eq!(dir(&attack), (start, 0));
        }
    }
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

/// A push between begin and settle of a terminal flash,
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

/// The native close priced the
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

/// A push before the terminal quote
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

/// With an unpriced remainder in the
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

include!("hlp_vault_settlement.rs");

mod formal {
    include!("../formal/rescue.rs");
}
