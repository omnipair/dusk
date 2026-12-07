use super::*;
use crate::state::{BorrowPosition, LeverageMarginTerms};
use crate::transitions::{flash_liquidation::LiquidationPositionRef, flash_settlement::LiquidationPositionMut};

#[test]
fn full_close_certificate_never_overrides_a_useful_integer_partial() {
    let mut certified = 0;
    let mut useful = 0;
    let mut emergency_certified = 0;
    // The liquidation fee rounds up, so on 100-atom positions no partial
    // fill improves health and every eligible case certifies a full close.
    // The 100x grid keeps the useful-partial branch covered.
    for scale in [1_u64, 100] {
    for (swap_bps, token_bps, fee_mode) in [(0, 0, 0), (300, 0, 0), (300, 0, 1), (300, 0, 2), (100, 100, 0)] {
    let fee = LeverageCollateralFee::new((token_bps > 0).then_some(TransferFee {
        epoch: 0.into(), maximum_fee: 1_u64.into(), transfer_fee_basis_points: (token_bps as u16).into(),
    }));
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for reference in [100 * scale, 10_000 * scale] {
            for debt in 94..=99 {
                let debt = debt * scale;
                let market_template = test_market(50_000 * scale, 50_000 * scale);
                let mut market = market_template;
                market.config.swap_fee_bps = swap_bps;
                market.config.amm.swap_fee_collect_mode = fee_mode;
                let mut position = seeded_position(&mut market, asset, debt, 100 * scale);
                position.margin_terms.reference_collateral = reference;
                let p = LiquidationPositionRef::Leverage(&position);
                let health = market.flash_liquidation_health(&p, asset, fee).unwrap();
                if !health.emergency_allowed().unwrap() { continue; }
                let proof = market.proves_partial_bound(&p, asset, fee, fee, fee, 120, 0, None, &mut None, &mut Default::default()).unwrap();
                let mut found = false;
                let mut found_recovery = false;
                for size in (1..100).map(|size| size * scale) {
                    if let Ok(q) = market.quote_flash_liquidation(&p, asset, size, false, fee, fee, fee, 120, 0) {
                        assert!(health.improves(q.health_after).unwrap());
                        found = true;
                    }
                    if let Ok(prepared) = market.clone().prepare_emergency_liquidation(&p, asset, size, false, fee, fee, fee, 120, 0, 0) {
                        assert!(health.improves(prepared.quote.health_after).unwrap());
                        found = true;
                        found_recovery |= prepared.quote.health_after.recovered().unwrap();
                    }
                }
                if market.clone().prepare_emergency_liquidation(&p, asset, 100 * scale, true, fee, fee, fee, 120, 0, 0).is_ok() {
                    emergency_certified += 1;
                    assert!(!found_recovery, "full AMM sale bypassed recovery: {asset:?}, reference {reference}, debt {debt}");
                }
                if proof { certified += 1; assert!(!found, "false full-close permission: {asset:?}, reference {reference}, debt {debt}"); }
                if found { useful += 1; assert!(!proof); }
            }
        }
    }
    }
    }
    assert!(certified > 0);
    assert!(useful > 0);
    assert!(emergency_certified > 0);
}

#[test]
fn emergency_sale_uses_principal_first_waterfall_and_clears_both_directions() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let mut position = indexed_position(&mut market, asset, 900_000);
        let remove = position.collateral_amount - 850_000;
        market.reduce_leverage_collateral(&mut position, remove).unwrap();
        let mut prepared = market.prepare_emergency_liquidation(&LiquidationPositionRef::Leverage(&position), asset,
            850_000, true, LeverageCollateralFee::default(), LeverageCollateralFee::default(), LeverageCollateralFee::default(),
            0, 0, 0).unwrap();
        let q = prepared.quote;
        assert_eq!(q.rates.emergency_reward_bps, 100);
        assert_eq!(q.fee, 0);
        assert_eq!(q.loss.interest_paid, 0);
        assert_eq!(q.loss.interest_canceled, 450_000);
        assert!(q.loss.principal_written_off > 0);
        assert_eq!(q.swap_output, q.repayment + q.reward_debit);
        let finalized = market.apply_emergency_liquidation(&mut LiquidationPositionMut::Leverage(&mut position), asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default()).unwrap().0.unwrap();
        assert_eq!(finalized.lifecycle.socialized_principal_loss, q.loss.principal_written_off);
        assert_eq!(position.debt_shares, 0);
        assert_eq!(position.debt_principal, 0);
        assert_eq!(position.collateral_amount, 0);
        market.assert_virtual_reserve_invariant(asset).unwrap();
    }
}

#[test]
fn full_emergency_sale_takes_live_collateral_above_the_priced_amount() {
    let fee = LeverageCollateralFee::default();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let mut position = indexed_position(&mut market, asset, 900_000);
        let remove = position.collateral_amount - 850_000;
        market.reduce_leverage_collateral(&mut position, remove).unwrap();
        let position_ref = LiquidationPositionRef::Leverage(&position);
        // Collateral credited after the caller priced the sale (a one-atom
        // donation ahead of it) no longer makes the full fallback revert.
        let prepared = market
            .clone()
            .prepare_emergency_liquidation(&position_ref, asset, 849_999, true, fee, fee, fee, 0, 0, 0)
            .unwrap();
        assert_eq!(prepared.quote.collateral_debit, 850_000);
        // The priced amount remains a floor.
        assert!(market
            .clone()
            .prepare_emergency_liquidation(&position_ref, asset, 850_001, true, fee, fee, fee, 0, 0, 0)
            .is_err());
    }
}

#[test]
fn emergency_partial_improves_health_after_reward_and_charge() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(50_000_000, 50_000_000);
        let mut position = seeded_position(&mut market, asset, 960_000, 1_000_000);
        let mut prepared = market.prepare_emergency_liquidation(&LiquidationPositionRef::Leverage(&position), asset,
            100_000, false, LeverageCollateralFee::default(), LeverageCollateralFee::default(), LeverageCollateralFee::default(),
            0, 0, 0).unwrap();
        let q = prepared.quote;
        assert!(q.health_before.improves(q.health_after).unwrap());
        assert_eq!(q.fee, (q.repayment * 3).div_ceil(100));
        assert_eq!(q.loss.principal_written_off, 0);
        assert_eq!(q.swap_output, q.repayment + q.reward_debit + q.fee + q.owner_debit);
        market.apply_emergency_liquidation(&mut LiquidationPositionMut::Leverage(&mut position), asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default()).unwrap();
        assert_eq!(position.collateral_amount, 900_000);
        assert_eq!(position.debt_amount(&market.debt).unwrap(), q.health_after.debt);
        market.assert_virtual_reserve_invariant(asset).unwrap();
    }
}

#[test]
fn internal_liquidation_nets_principal_for_both_debt_ledgers_without_wallet_cash() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for isolated in [false, true] {
            let mut market = test_market(10_000, 10_000);
            market.side_mut(asset).reserves.cash_reserve = 1_000;
            if isolated {
                match asset {
                    MarketAsset::Base => { market.debt.isolated_base_shares = 9_000; market.debt.isolated_base_principal = 9_000; }
                    MarketAsset::Quote => { market.debt.isolated_quote_shares = 9_000; market.debt.isolated_quote_principal = 9_000; }
                }
            } else {
                match asset {
                    MarketAsset::Base => { market.debt.fixed_base_shares = 9_000; market.debt.fixed_base_principal = 9_000; }
                    MarketAsset::Quote => { market.debt.fixed_quote_shares = 9_000; market.debt.fixed_quote_principal = 9_000; }
                }
            }
            market.assert_virtual_reserve_invariant(asset).unwrap();
            let policy = SwapCashPolicy::SettleLiquidation { debt_asset: asset, isolated, full: false,
                shares: 4_000, principal_removed: 4_000, debt_reduced: 4_000, repayment: 4_000, };
            // A wallet swap of this size would need 4,100 output atoms. Only
            // the 100-atom residual leaves custody during a netted liquidation.
            let transition = market.apply_leverage_lifecycle_transition(policy, asset.opposite(), 7_000, 4_100, 4_100).unwrap();
            assert_eq!(transition.clearance.principal_paid, 4_000);
            assert_eq!(transition.clearance.interest_paid, 0);
            assert_eq!(market.side(asset).reserves.cash_reserve, 900);
            assert_eq!(market.side(asset).reserves.live_reserve, 5_900);
            assert_eq!(transition.socialized_principal_loss, 0);
            market.assert_virtual_reserve_invariant(asset).unwrap();
        }
    }
}

#[test]
fn flash_partial_quote_recovers_health_and_leaves_unrelated_position_untouched() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let mut position = seeded_position(&mut market, asset, 940_000, 1_000_000);
        let unrelated = seeded_position(&mut market, asset, 20_000, 60_000);
        let before_other = unrelated.try_to_vec().unwrap();
        let q = market.quote_flash_liquidation(
            &LiquidationPositionRef::Leverage(&position), asset, 100_000, false,
            LeverageCollateralFee::default(), LeverageCollateralFee::default(), LeverageCollateralFee::default(), 0, 0,
        ).unwrap();
        assert_eq!(q.fee, 3_000);
        assert!(q.health_before.improves(q.health_after).unwrap());
        assert!(!q.health_after.recovered().unwrap());
        let allocation = market.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, q.debt_shares_to_burn).unwrap();
        let (loss, _) = market.settle_flash_recovery(&mut LiquidationPositionMut::Leverage(&mut position), asset, allocation, q.collateral_debit, allocation.debt, false, 0).unwrap();
        assert_eq!(loss.principal_written_off, 0);
        assert_eq!(loss.interest_canceled, 0);
        assert_eq!(position.collateral_amount, 1_000_000 - q.collateral_debit);
        assert_eq!(position.debt_amount(&market.debt).unwrap(), q.health_after.debt);
        assert_eq!(unrelated.try_to_vec().unwrap(), before_other);
        assert_eq!(market.leverage_collateral_exposure(asset.opposite()), position.collateral_amount + unrelated.collateral_amount);
    }
}

#[test]
fn full_borrow_recovery_preserves_the_other_debt_leg() {
    let mut market = test_market(5_000_000, 5_000_000);
    let mut position = crate::state::BorrowPosition::default();
    position.fixed_base_shares = 1_000;
    position.fixed_quote_shares = 500;
    position.fixed_base_principal = 1_000;
    position.fixed_quote_principal = 500;
    position.base_collateral = 2_000;
    position.quote_collateral = 800;
    position.base_liquidation_cf_bps = 9_000;
    position.quote_liquidation_cf_bps = 9_000;
    market.debt.fixed_base_shares = 1_000;
    market.debt.fixed_base_principal = 1_000;
    market.debt.fixed_quote_shares = 500;
    market.debt.fixed_quote_principal = 500;
    market.base_side.reserves.cash_reserve -= 1_000;
    market.quote_side.reserves.cash_reserve -= 500;
    let allocation = market.liquidation_debt_allocation(&LiquidationPositionRef::Borrow(&position), MarketAsset::Base, 1_000).unwrap();
    let (loss, _) = market.settle_flash_recovery(&mut LiquidationPositionMut::Borrow(&mut position), MarketAsset::Base, allocation, 800, 700, true, 1).unwrap();
    assert_eq!(loss.principal_written_off, 300);
    assert_eq!(position.fixed_base_shares, 0);
    assert_eq!(position.quote_collateral, 0);
    assert_eq!(position.fixed_quote_shares, 500);
    assert_eq!(position.base_collateral, 2_000);
    assert_eq!(position.quote_liquidation_cf_bps, 9_000);
}

#[test]
fn flash_quote_payment_covers_both_possible_aggregate_floor_phases() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let mut position = indexed_position(&mut market, asset, 60_001);
        let remove = position.collateral_amount - 95_000;
        market.reduce_leverage_collateral(&mut position, remove).unwrap();
        let q = market.quote_flash_liquidation(
            &LiquidationPositionRef::Leverage(&position), asset, 1_001, false,
            LeverageCollateralFee::default(), LeverageCollateralFee::default(), LeverageCollateralFee::default(), 0, 0,
        ).unwrap();
        for extra in 0..=1 {
            let mut changed = market.clone();
            match asset {
                MarketAsset::Base => changed.debt.isolated_base_shares += extra,
                MarketAsset::Quote => changed.debt.isolated_quote_shares += extra,
            }
            let allocation = changed.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, q.debt_shares_to_burn).unwrap();
            assert!(allocation.debt <= q.repayment);
            assert!(q.repayment - allocation.debt <= 1);
            assert_eq!(allocation.remaining_debt, q.health_after.debt);
        }
    }
}

#[test]
fn external_flash_loss_preserves_concentrated_hlp_backing() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = active_concentrated_hlp_market();
        let mut position = seeded_position(&mut market, asset, 100_000, 50_000);
        let fee = LeverageCollateralFee::default();
        let q = market.quote_flash_liquidation(&LiquidationPositionRef::Leverage(&position), asset, 0, true,
            fee, fee, fee, 0, 1).unwrap();
        let allocation = market.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, position.debt_shares).unwrap();
        let (loss, _) = market.settle_flash_recovery(&mut LiquidationPositionMut::Leverage(&mut position), asset, allocation, q.collateral_debit, q.repayment, true, 1).unwrap();
        assert!(loss.principal_written_off > 0);
        market.assert_virtual_reserve_invariant(asset).unwrap();
        market.assert_virtual_reserve_invariant(asset.opposite()).unwrap();
        market.prepare_amm_for_swap(2).unwrap();
        assert!(market.current_concentrated_curve_geometry().unwrap().is_some());
        for side in [MarketAsset::Base, MarketAsset::Quote] {
            let shares = if side == MarketAsset::Base { market.base_hlp_vault.hlp_supply } else { market.quote_hlp_vault.hlp_supply } / 10;
            market.withdraw_single_sided(side, shares).unwrap();
            market.assert_virtual_reserve_invariant(side).unwrap();
        }
    }
}

#[test]
fn positive_equity_full_close_proof_handles_raw_token_scale() {
    let fee = LeverageCollateralFee::default();
    for scale in [1, 1_000, 1_000_000] {
        let mut market = test_market(50_000 * scale, 50_000 * scale);
        let position = seeded_position(&mut market, MarketAsset::Quote, 995 * scale, 1_000 * scale);
        assert!(market.proves_partial_bound(&LiquidationPositionRef::Leverage(&position), MarketAsset::Quote,
            fee, fee, fee, 120, 0, None, &mut None, &mut Default::default()).unwrap(), "scale {scale}");
    }
}

#[test]
fn recovery_target_cannot_be_crossed_twice_by_larger_permitted_fills() {
    for cap in [0, 1, 10] {
        let token_fee = LeverageCollateralFee::new(Some(TransferFee {
            epoch: 0.into(), maximum_fee: cap.into(), transfer_fee_basis_points: 300_u16.into(),
        }));
        for debt in 92..100 {
            let mut market = test_market(50_000, 50_000);
            let position = seeded_position(&mut market, MarketAsset::Quote, debt, 100);
            let reference = LiquidationPositionRef::Leverage(&position);
            let fee = LeverageCollateralFee::default();
            let mut recovered_flash = None;
            let mut recovered_amm = None;
            for size in 1..100 {
                if let Ok(q) = market.quote_flash_liquidation(&reference, MarketAsset::Quote, size, false,
                    token_fee, token_fee, fee, 0, 0) {
                    if q.health_after.recovered().unwrap() {
                        assert!(recovered_flash.is_none(), "flash repeated target: cap {cap}, debt {debt}, first {recovered_flash:?}, size {size}");
                        recovered_flash = Some(size);
                    }
                }
                if let Ok(q) = market.clone().prepare_emergency_liquidation(&reference, MarketAsset::Quote, size, false,
                    token_fee, token_fee, fee, 0, 0, 0) {
                    if q.quote.health_after.recovered().unwrap() {
                        assert!(recovered_amm.is_none(), "AMM repeated target: cap {cap}, debt {debt}, first {recovered_amm:?}, size {size}");
                        recovered_amm = Some(size);
                    }
                }
            }
        }
    }
}

/// A smaller burn is quoted at its own highest improving discount, which can
/// be lower than a larger burn's. The first-recovery proof must judge it at
/// that discount: once any smaller executable quote recovers, no larger
/// partial may be accepted. Exhaustive over small integers; before the fix,
/// for example, 103 collateral and 97 debt accepted burn 81 after burn 77
/// had already recovered.
#[test]
fn first_recovery_proof_uses_each_smaller_burns_own_discount() {
    let fee = LeverageCollateralFee::default();
    let mut searched = 0;
    for collateral in 60_u64..=120 {
        for debt in (collateral * 8 / 10)..(collateral * 11 / 10) {
            let mut market = test_market(50_000, 50_000);
            let position = seeded_position(&mut market, MarketAsset::Quote, debt, collateral);
            let reference = LiquidationPositionRef::Leverage(&position);
            let mut first_recovery = None;
            for size in 1..debt {
                let Ok(q) = market.quote_flash_liquidation(&reference, MarketAsset::Quote, size, false,
                    fee, fee, fee, 0, 0) else { continue };
                assert!(first_recovery.is_none(),
                    "collateral {collateral}, debt {debt}: burn {} accepted after {first_recovery:?} recovered",
                    q.debt_shares_to_burn);
                if q.health_after.recovered().unwrap() {
                    first_recovery = Some(q.debt_shares_to_burn);
                }
                if q.rates.buyer_discount_bps < q.health_before.rates().unwrap().buyer_discount_bps { searched += 1; }
            }
        }
    }
    // The cases exercise quotes below the ramp discount.
    assert!(searched > 0);
}

/// The same exhaustive check across progressive maintenance bands. A burn
/// that leaves less collateral can drop to a lower band, so the ramp can fail
/// to improve health for a smaller burn and succeed for a larger one; the
/// proof bounds an interval at the ramp only when every burn in it improves.
#[test]
fn first_recovery_proof_holds_across_maintenance_bands() {
    let fee = LeverageCollateralFee::default();
    let (mut checked, mut recovered) = (0, 0);
    for reference in [500_u64, 1_000, 2_000] {
        for collateral in (60_u64..=120).step_by(3) {
            for debt in (collateral * 8 / 10)..(collateral * 11 / 10) {
                let mut market = test_market(50_000, 50_000);
                let mut position = seeded_position(&mut market, MarketAsset::Quote, debt, collateral);
                position.margin_terms.reference_collateral = reference;
                position.margin_terms.maintenance_rates_bps = [700, 1_200, 1_700];
                let reference_position = LiquidationPositionRef::Leverage(&position);
                let mut first_recovery = None;
                for size in 1..debt {
                    let Ok(q) = market.quote_flash_liquidation(&reference_position, MarketAsset::Quote, size,
                        false, fee, fee, fee, 0, 0) else { continue };
                    checked += 1;
                    assert!(first_recovery.is_none(),
                        "reference {reference}, collateral {collateral}, debt {debt}: burn {} accepted after {first_recovery:?} recovered",
                        q.debt_shares_to_burn);
                    if q.health_after.recovered().unwrap() {
                        first_recovery = Some(q.debt_shares_to_burn);
                        recovered += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 0 && recovered > 0);
}

/// The same exhaustive check where rounding is uneven: collateral priced off
/// par in both directions and a borrow index above one, so a share repays a
/// fractional amount and the equity bound's slack is exercised.
#[test]
fn first_recovery_proof_holds_at_uneven_prices_and_indexes() {
    let fee = LeverageCollateralFee::default();
    let (mut checked, mut recovered) = (0, 0);
    for (base_cash, quote_cash) in [(50_000_u64, 137_000_u64), (91_000, 50_000)] {
        for index in [u128::from(NAD), u128::from(NAD) * 137 / 100] {
            for collateral in (60_u64..=120).step_by(4) {
                let mut market = test_market(base_cash, quote_cash);
                market.debt.quote_borrow_index_nad = index;
                let value = market.liquidation_value(MarketAsset::Quote, collateral).unwrap();
                for debt in (value * 8 / 10)..(value * 11 / 10) {
                    let mut market = market.clone();
                    let position = seeded_position(&mut market, MarketAsset::Quote, debt, collateral);
                    let reference = LiquidationPositionRef::Leverage(&position);
                    let mut first_recovery = None;
                    for size in 1..debt {
                        let Ok(q) = market.quote_flash_liquidation(&reference, MarketAsset::Quote, size, false,
                            fee, fee, fee, 0, 0) else { continue };
                        checked += 1;
                        // Above par, several repayment caps round to one burn.
                        if first_recovery == Some(q.debt_shares_to_burn) { continue; }
                        assert!(first_recovery.is_none(),
                            "cash {base_cash}/{quote_cash}, index {index}, collateral {collateral}, debt {debt}: burn {} accepted after {first_recovery:?} recovered",
                            q.debt_shares_to_burn);
                        if q.health_after.recovered().unwrap() {
                            first_recovery = Some(q.debt_shares_to_burn);
                            recovered += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 0 && recovered > 0, "{checked} quotes, {recovered} recoveries");
}

/// Nemesis LEV-01. 1M collateral against 950k debt at 7% maintenance has a
/// 1.78% ramp. The proof used to bound every smaller burn at the 0.5% minimum,
/// which says any burn from about 690,800 shares on might recover, so it
/// checked them one by one and rejected every fill from 691,000 up to the
/// first recovery at 875,027. Those burns are all quoted at the ramp, which
/// recovers none of them, and the first recovery is now accepted.
#[test]
fn first_recovery_proof_reaches_a_large_positions_first_recovery() {
    let fee = LeverageCollateralFee::default();
    let mut market = test_market(50_000_000, 50_000_000);
    let position = seeded_position(&mut market, MarketAsset::Quote, 950_000, 1_000_000);
    let reference = LiquidationPositionRef::Leverage(&position);
    let quote = |size| market.quote_flash_liquidation(&reference, MarketAsset::Quote, size, false, fee, fee, fee, 0, 0);
    for size in [691_000, 700_000, 800_000, 875_026] {
        let accepted = quote(size).unwrap_or_else(|error| panic!("size {size}: {error:?}"));
        assert_eq!(accepted.rates.buyer_discount_bps, 178);
        assert!(!accepted.health_after.recovered().unwrap(), "size {size} recovered early");
    }
    let first = quote(875_027).unwrap();
    assert_eq!(first.debt_shares_to_burn, 875_027);
    assert!(first.health_after.recovered().unwrap());
    assert_eq!(quote(875_028).unwrap_err(), error!(ErrorCode::LiquidationRepayTooLarge));
}

#[test]
fn useful_partials_have_no_economic_remaining_debt_floor() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(50_000_000, 50_000_000);
        let position = seeded_position(&mut market, asset, 960_000, 1_000_000);
        let fee = LeverageCollateralFee::default();
        let p = LiquidationPositionRef::Leverage(&position);
        let flash = market.quote_flash_liquidation(&p, asset, 100_000, false, fee, fee, fee, 0, 0).unwrap();
        assert_eq!(flash.repayment, 100_000);
        assert_eq!(flash.health_after.debt, 860_000);
        assert!(flash.health_before.improves(flash.health_after).unwrap());
        let amm = market.clone().prepare_emergency_liquidation(&p, asset, 100_000, false,
            fee, fee, fee, 0, 0, 0).unwrap().quote;
        assert!(amm.health_after.debt < 940_000);
        assert!(amm.health_before.improves(amm.health_after).unwrap());
        // Removing the minimum does not let a caller choose full liquidation
        // while a useful partial exists inside the emergency boundary.
        assert!(market.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee, 0, 0).is_err());
    }
}

#[test]
fn health_only_partials_are_timestamp_independent_for_both_ledgers() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for borrowing in [false, true] {
            let mut market = test_market(50_000_000_000, 50_000_000_000);
            let mut leverage = seeded_position(&mut market, asset, 945_000_000, 1_000_000_000);
            leverage.margin_terms = LeverageMarginTerms::at_entry(100_000_000_000).unwrap();
            let mut borrow = BorrowPosition::default();
            if borrowing {
                match asset {
                    MarketAsset::Base => {
                        market.debt.fixed_base_shares = market.debt.isolated_base_shares;
                        market.debt.fixed_base_principal = market.debt.isolated_base_principal;
                        market.debt.isolated_base_shares = 0;
                        market.debt.isolated_base_principal = 0;
                        borrow.fixed_base_shares = 945_000_000;
                        borrow.quote_collateral = 1_000_000_000;
                        borrow.base_liquidation_cf_bps = 9_300;
                    }
                    MarketAsset::Quote => {
                        market.debt.fixed_quote_shares = market.debt.isolated_quote_shares;
                        market.debt.fixed_quote_principal = market.debt.isolated_quote_principal;
                        market.debt.isolated_quote_shares = 0;
                        market.debt.isolated_quote_principal = 0;
                        borrow.fixed_quote_shares = 945_000_000;
                        borrow.base_collateral = 1_000_000_000;
                        borrow.quote_liquidation_cf_bps = 9_300;
                    }
                }
            }
            let position = if borrowing { LiquidationPositionRef::Borrow(&borrow) }
                else { LiquidationPositionRef::Leverage(&leverage) };
            let fee = LeverageCollateralFee::default();
            let health = market.flash_liquidation_health(&position, asset, fee).unwrap();
            assert_eq!(health.maintenance_bps, 700);
            assert!(!health.emergency_allowed().unwrap());
            let early = market.quote_flash_liquidation(&position, asset, 100_000_000, false, fee, fee, fee, 0, 0).unwrap();
            let late = market.quote_flash_liquidation(&position, asset, 100_000_000, false, fee, fee, fee, 120, 0).unwrap();
            assert_eq!(early.rates.buyer_discount_bps, 146);
            assert_eq!(late.rates, early.rates);
            assert_eq!(late.collateral_debit, early.collateral_debit);
            assert_eq!(late.payment, early.payment);
            assert_eq!(late.health_after, early.health_after);
            for now in [i64::MIN, -1, 1, 60, 86_400, i64::MAX] {
                let quote = market.quote_flash_liquidation(&position, asset, 100_000_000, false, fee, fee, fee, now, 0).unwrap();
                assert_eq!(quote.rates, early.rates);
                assert_eq!(quote.collateral_debit, early.collateral_debit);
                assert_eq!(quote.payment, early.payment);
            }
            assert_eq!(late.repayment, 100_000_000);
            assert_eq!(late.fee, 3_000_000);
            assert_eq!(late.health_after.debt, 845_000_000);
            assert!(health.improves(late.health_after).unwrap());
            assert!(market.quote_flash_liquidation(&position, asset, 0, true, fee, fee, fee, 120, 0).is_err());
        }
    }
}

#[test]
fn affordable_flash_prevents_fee_heavy_market_from_blocking_every_liquidation() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for debt in [960, 970] {
            let market = { let mut m = test_market(50_000, 50_000); m.config.swap_fee_bps = 300; m };
            let mut market = market;
            let mut position = seeded_position(&mut market, asset, debt, 1_000);
            position.margin_terms = LeverageMarginTerms::at_entry(50_000).unwrap();
            let p = LiquidationPositionRef::Leverage(&position);
            let fee = LeverageCollateralFee::default();
            let partial = market.quote_flash_liquidation(&p, asset, 100, false, fee, fee, fee, 120, 0);
            if debt == 960 {
                let quote = partial.unwrap();
                assert!(quote.health_before.emergency_allowed().unwrap());
                assert!(quote.health_before.improves(quote.health_after).unwrap());
                assert!(quote.rates.buyer_discount_bps < 500);
                assert!(!market.proves_partial_bound(&p, asset, fee, fee, fee, 120, 0, None, &mut None, &mut Default::default()).unwrap());
                assert!(market.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee, 120, 0).is_err());
            } else {
                assert!(partial.is_err());
                let full = market.clone().prepare_emergency_liquidation(
                    &p, asset, position.collateral_amount, true, fee, fee, fee, 120, 0, 0
                ).unwrap();
                assert!(full.quote.full);
            }
        }
    }
}

#[test]
fn emergency_recovery_cap_uses_actual_fee_bearing_partials() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for fee_mode in [0, 1, 2] {
            let mut market = test_market(500_000, 500_000);
            market.config.swap_fee_bps = 100;
            market.config.amm.swap_fee_collect_mode = fee_mode;
            let mut position = seeded_position(&mut market, asset, 952, 1_000);
            position.margin_terms = LeverageMarginTerms::at_entry(50_000).unwrap();
            let p = LiquidationPositionRef::Leverage(&position);
            let fee = LeverageCollateralFee::default();
            let first = (1..1_000).find(|size| {
                market.clone().prepare_emergency_candidate(&p, asset, *size, false, fee, fee, fee, 120, 0, 0, &mut None, &mut Default::default())
                    .is_ok_and(|candidate| candidate.quote.health_after.recovered().unwrap())
            }).expect("a fee-bearing recovery crossing exists");
            let quote = market.clone().prepare_emergency_liquidation(&p, asset, first, false, fee, fee, fee, 120, 0, 0).unwrap().quote;
            assert!(quote.health_after.recovered().unwrap());
            let full = market.clone().prepare_emergency_liquidation(&p, asset, position.collateral_amount, true, fee, fee, fee, 120, 0, 0);
            assert!(matches!(full, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(ErrorCode::LiquidationRepayTooLarge)));
            assert!(market.clone().prepare_emergency_liquidation(&p, asset, first + 10, false, fee, fee, fee, 120, 0, 0).is_err());
        }
    }
}

#[test]
fn emergency_fallback_can_close_despite_a_useful_flash_partial() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for isolated in [false, true] {
            let mut market = test_market(50_000, 50_000);
            market.config.swap_fee_bps = 300;
            let mut leverage = seeded_position(&mut market, asset, 960, 1_000);
            leverage.margin_terms = LeverageMarginTerms::at_entry(50_000).unwrap();
            let mut borrow = BorrowPosition::default();
            if !isolated {
                match asset {
                    MarketAsset::Base => {
                        market.debt.fixed_base_shares = market.debt.isolated_base_shares;
                        market.debt.fixed_base_principal = market.debt.isolated_base_principal;
                        market.debt.isolated_base_shares = 0;
                        market.debt.isolated_base_principal = 0;
                        borrow.fixed_base_shares = leverage.debt_shares;
                        borrow.fixed_base_principal = leverage.debt_principal as u64;
                        market.debt.leverage_quote_collateral -= leverage.collateral_amount;
                        borrow.quote_collateral = leverage.collateral_amount;
                    }
                    MarketAsset::Quote => {
                        market.debt.fixed_quote_shares = market.debt.isolated_quote_shares;
                        market.debt.fixed_quote_principal = market.debt.isolated_quote_principal;
                        market.debt.isolated_quote_shares = 0;
                        market.debt.isolated_quote_principal = 0;
                        borrow.fixed_quote_shares = leverage.debt_shares;
                        borrow.fixed_quote_principal = leverage.debt_principal as u64;
                        market.debt.leverage_base_collateral -= leverage.collateral_amount;
                        borrow.base_collateral = leverage.collateral_amount;
                    }
                }
                borrow.set_liquidation_cf_bps(asset, 9_300);
            }
            let reference = if isolated { LiquidationPositionRef::Leverage(&leverage) } else { LiquidationPositionRef::Borrow(&borrow) };
            let fee = LeverageCollateralFee::default();
            let partial = market.quote_flash_liquidation(&reference, asset, 100, false, fee, fee, fee, 120, 0).unwrap();
            assert!(partial.health_before.improves(partial.health_after).unwrap());
            assert!(market.quote_flash_liquidation(&reference, asset, 0, true, fee, fee, fee, 120, 0).is_err());
            let expected = SwapRequest { current_slot: 0, current_unix_timestamp: 120,
                asset_in: asset.opposite(), reserve_credit: 1_000, protocol_fee_bps: 0 }
                .prepare_with_cash_policy(&mut market.clone(), SwapCashPolicy::LiquidationQuote).unwrap().quote;
            let mut prepared = market.prepare_emergency_liquidation(&reference, asset, 1_000, true, fee, fee, fee, 120, 0, 0).unwrap();
            assert!(prepared.quote.health_before.collateral_value > prepared.quote.health_before.debt);
            assert_eq!(prepared.quote.swap_output, expected.amount_out);
            assert!(prepared.quote.loss.principal_written_off > 0);
            let mut position = if isolated { LiquidationPositionMut::Leverage(&mut leverage) } else { LiquidationPositionMut::Borrow(&mut borrow) };
            market.apply_emergency_liquidation(&mut position, asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default()).unwrap();
            market.assert_virtual_reserve_invariant(asset).unwrap();
            market.assert_virtual_reserve_invariant(asset.opposite()).unwrap();
        }
    }
}

#[test]
fn concentrated_recovery_certificate_never_skips_a_fee_bearing_integer_recovery() {
    let mut certified = 0;
    let mut witnesses = 0;
    for amp in [1, 3] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
    for mode in [0, 1, 2] { for taxed in [false, true] { for indexed in [false, true] {
        let mut market = test_market(50_000, 50_000);
        market.config.swap_fee_bps = if indexed { 25 } else { 300 };
        market.config.amm.swap_fee_collect_mode = mode;
        if amp > 1 {
            market.config.amm.set_concentrated_curve_parameters(ConcentratedCurveParameters {
                peak_amplification_nad: amp * NAD, core_half_width_bps: 250, fade_width_bps: 500,
            }).unwrap();
            market.amm = Default::default(); market.risk = Default::default();
            market.prepare_amm_for_swap(0).unwrap(); market.refresh_risk().unwrap();
        }
        // Another position and a fractional interest index exercise the
        // position-vs-aggregate one-atom floor allowance in the certificate.
        let _other = seeded_position(&mut market, asset, 7, 100);
        let mut position = seeded_position(&mut market, asset, if indexed { 795 } else { 970 }, 1_000);
        if indexed {
            let debt_before = market.debt.isolated_debt(asset).unwrap();
            match asset {
                MarketAsset::Base => market.debt.base_borrow_index_nad = 1_200_000_001,
                MarketAsset::Quote => market.debt.quote_borrow_index_nad = 1_200_000_001,
            }
            let accrued = market.debt.isolated_debt(asset).unwrap() - debt_before;
            market.side_mut(asset).reserves.live_reserve += u128::from(u64::try_from(accrued).unwrap());
        }
        position.margin_terms = LeverageMarginTerms::at_entry(50_000).unwrap();
        let fee = LeverageCollateralFee::new(taxed.then_some(TransferFee {
            epoch: 0.into(), maximum_fee: 3_u64.into(), transfer_fee_basis_points: 100_u16.into(),
        }));
        let p = LiquidationPositionRef::Leverage(&position);
        let health = market.flash_liquidation_health(&p, asset, fee).unwrap();
        if !health.emergency_allowed().unwrap() { continue; }
        let proof = market.proves_partial_bound(&p, asset, fee, fee, fee, 120, 0, Some(1_000), &mut None, &mut Default::default()).unwrap();
        let recovery = (1..1_000).any(|size| market.clone()
            .prepare_emergency_candidate(&p, asset, size, false, fee, fee, fee, 120, 0, 0, &mut None, &mut Default::default())
            .is_ok_and(|candidate| candidate.quote.health_after.recovered().unwrap()));
        if proof {certified += 1;assert!(!recovery,"amp={amp} asset={asset:?} mode={mode} taxed={taxed} indexed={indexed}");}
        if recovery {witnesses += 1;assert!(!proof);}
    }}}}}
    assert!(certified > 0); assert!(witnesses > 0);
}

#[test]
fn full_external_recovery_writes_off_all_unrecovered_principal_and_cancels_interest() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let mut position = indexed_position(&mut market, asset, 900_000);
        let remove = position.collateral_amount - 850_000;
        market.reduce_leverage_collateral(&mut position, remove).unwrap();
        let before_curve = market.curve_reserve(asset).unwrap();
        let allocation = market.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, position.debt_shares).unwrap();
        assert_eq!((allocation.debt, allocation.principal), (1_350_000, 900_000));
        let (loss, _) = market.settle_flash_recovery(&mut LiquidationPositionMut::Leverage(&mut position), asset, allocation, 850_000, 400_000, true, 1).unwrap();
        assert_eq!(loss.principal_written_off, 500_000);
        assert_eq!(loss.interest_canceled, 450_000);
        assert_eq!(loss.interest_paid, 0);
        assert_eq!(position.debt_shares, 0);
        assert_eq!(position.debt_principal, 0);
        assert_eq!(position.collateral_amount, 0);
        // Interest credited to holders at accrual and then defaulted is a
        // pool loss alongside the principal (no protocol markup here).
        assert_eq!(market.curve_reserve(asset).unwrap(), before_curve - 500_000 - 450_000);
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn liquidated_public_principal_frees_daily_borrow_capacity() {
    let mut market = test_market(5_000_000, 5_000_000);
    let mut position = crate::state::BorrowPosition {
        fixed_base_shares: 1_000,
        fixed_base_principal: 1_000,
        quote_collateral: 800,
        base_liquidation_cf_bps: 9_000,
        ..Default::default()
    };
    market.debt.fixed_base_shares = 1_000;
    market.debt.fixed_base_principal = 1_000;
    market.base_side.reserves.cash_reserve -= 1_000;
    market.base_side.daily_borrow_bucket.borrowed_bucket = 1_500;
    let allocation = market
        .liquidation_debt_allocation(&LiquidationPositionRef::Borrow(&position), MarketAsset::Base, 1_000)
        .unwrap();
    market
        .settle_flash_recovery(&mut LiquidationPositionMut::Borrow(&mut position), MarketAsset::Base, allocation, 800, 1_000, true, 1)
        .unwrap();
    assert_eq!(market.base_side.daily_borrow_bucket.borrowed_bucket, 500);
}

#[test]
fn external_write_off_gap_earns_no_bonus_and_quotes_from_the_published_point() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = active_concentrated_hlp_market();
        let mut position = seeded_position(&mut market, asset, 100_000, 50_000);
        // A prior funding shortfall remains eligible for recovery. Move vault
        // shares to ordinary srLP without changing either market-wide supply.
        let target = asset.opposite();
        let vault = if target == MarketAsset::Base { &mut market.base_hlp_vault } else { &mut market.quote_hlp_vault };
        vault.srlp_shares -= vault.srlp_shares / 100;
        let gap_before = crate::transitions::liquidity::hlp_recovery_gaps(&market).unwrap()[target.code() as usize];
        assert!(gap_before > 0);
        let fee = LeverageCollateralFee::default();
        let q = market.quote_flash_liquidation(&LiquidationPositionRef::Leverage(&position), asset, 0, true,
            fee, fee, fee, 0, 1).unwrap();
        let allocation = market.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, position.debt_shares).unwrap();
        let (loss, _) = market.settle_flash_recovery(&mut LiquidationPositionMut::Leverage(&mut position), asset, allocation, q.collateral_debit, q.repayment, true, 1).unwrap();
        assert!(loss.principal_written_off > 0);
        // The vault borrowing the written-off asset lost srLP claim, not debt.
        let vault = if asset == MarketAsset::Base { market.quote_hlp_vault } else { market.base_hlp_vault };
        assert!(vault.write_off_recovery_exempt > 0, "{asset:?}");
        let gap_after = crate::transitions::liquidity::hlp_recovery_gaps(&market).unwrap()[target.code() as usize];
        assert_eq!(vault.write_off_recovery_exempt, gap_after - gap_before);
        // Until a rebuild, quotes start from the published point.
        let published = market.current_concentrated_spot_price_nad().unwrap();
        let quote = market.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
        let mut book = market.clone();
        book.base_hlp_vault.write_off_recovery_exempt = 0;
        book.quote_hlp_vault.write_off_recovery_exempt = 0;
        let unanchored = book.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
        assert_eq!(Some(quote.start_price_nad), published, "{asset:?}");
        assert_ne!(Some(unanchored.start_price_nad), published, "{asset:?}");
    }
}

/// The flash debit is the smallest whole collateral amount worth the
/// discounted obligation: at most one atom above the fractional quote.
#[test]
fn flash_collateral_debit_rounds_up_by_at_most_one_atom() {
    let market = test_market(1_000_000, 1_000_000);
    let fee = LeverageCollateralFee::default();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for price in [NAD / 3, NAD, 7 * NAD / 5, 3 * NAD] {
            for discount in [50_u16, 333, 500] {
                for repayment in [1_u64, 7, 999, 12_345] {
                    let debit = market
                        .flash_collateral_debit_at_price(asset, repayment, 0, discount, fee, price)
                        .unwrap();
                    // Value of `amount` collateral atoms in debt atoms, scaled by
                    // 10,000 - discount, against the obligation scaled by 10,000.
                    let covers = |amount: u64| {
                        u128::from(amount) * u128::from(price) * u128::from(10_000 - discount)
                            >= u128::from(repayment) * 10_000 * u128::from(NAD)
                    };
                    assert!(covers(debit), "{asset:?} price={price} d={discount} r={repayment}");
                    assert!(!covers(debit - 1), "{asset:?} price={price} d={discount} r={repayment}");
                }
            }
        }
    }
}

#[test]
fn flash_collateral_quotes_at_low_prices_round_only_the_final_raw_atom() {
    let market = test_market(1_000_000, 1_000_000);
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = market.clone();
        market.base_side.asset_decimals = crate::constants::MIN_AMOUNT_DECIMALS;
        market.quote_side.asset_decimals = crate::constants::MIN_AMOUNT_DECIMALS;
        let price = NAD / 10;
        let debit = market.flash_collateral_debit_at_price(asset, 1, 0, 100, LeverageCollateralFee::default(), price).unwrap();
        assert_eq!(debit, 11);
    }
}

#[test]
fn same_slot_hlp_quote_uses_published_price_after_bucket_release() {
    let mut market = active_concentrated_hlp_market();
    let initial_gap = crate::transitions::liquidity::hlp_recovery_gaps(&market).unwrap();
    market.credit_protected_recenter_reserve(MarketAsset::Base, 25_000).unwrap();
    assert!(market.amm.bucket_price_anchor);
    assert_eq!(crate::transitions::liquidity::hlp_recovery_gaps(&market).unwrap(), initial_gap);
    market.release_protected_recenter_reserves().unwrap();
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    let published = market.current_concentrated_spot_price_nad().unwrap().unwrap();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
    assert_eq!(quote.start_price_nad, published);
    market.amm.bucket_price_anchor = false;
    let without_anchor = market.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
    assert_ne!(without_anchor.start_price_nad, published);
}


/// The equity slack in `require_first_flash_recovery`. Without collateral
/// transfer fees, at one discount and price, equity after a larger burn is
/// below equity after a smaller burn plus three debt atoms and the value of
/// two collateral atoms. Sampled across mint decimals, prices from one atom to
/// far above par, borrow indexes up to 5x, discounts and burn gaps down to
/// one share, through the same debit and valuation the proof calls.
#[test]
fn ramp_equity_rises_with_the_burn_only_by_the_proof_slack() {
    use crate::{math::mul_div_ceil_u128, state::liquidation_fee};
    let fee = LeverageCollateralFee::default();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let (mut checked, mut largest_rise) = (0_u64, i128::MIN);
    for case in 0..50_000_u64 {
        let mut market = test_market(50_000, 50_000);
        market.base_side.asset_decimals = (next() % 13) as u8;
        market.quote_side.asset_decimals = (next() % 13) as u8;
        let price = match case % 3 {
            0 => 1 + next() % 1_000,
            1 => 1 + next() % (10 * NAD),
            _ => 1 + next() % 1_000_000_000_000_000_000,
        };
        let index = u128::from(NAD) + u128::from(next() % (4 * NAD)) * u128::from(case % 2);
        let discount = 50 + (next() % 451) as u16;
        let shares = 2 + u128::from(if case % 2 == 0 { next() % 2_000 } else { next() % 1_000_000_000_000 });
        let collateral = 1 + next() % (u64::MAX / 4);
        let risk = Risk { base_price_ema_nad: price, ..Risk::default() };
        let equity = |burn: u128| -> Option<i128> {
            let cash = u64::try_from(mul_div_ceil_u128(burn, index, u128::from(NAD)).ok()?).ok()?;
            let debit = market
                .flash_collateral_debit_at_price(MarketAsset::Quote, cash, liquidation_fee(cash, u64::MAX), discount, fee, price)
                .ok()?;
            let remaining = collateral.checked_sub(debit).filter(|remaining| *remaining > 0)?;
            let value_nad = market.linear_liquidation_collateral_value_nad(MarketAsset::Base, remaining, &risk).ok()?;
            let value = market.denormalize_amount_floor(value_nad, market.quote_side.asset_decimals).ok()?;
            let debt = u64::try_from(Debt::shares_to_debt(shares - burn, index).ok()?).ok()?;
            Some(i128::from(value) - i128::from(debt))
        };
        let Ok(slack) = market
            .normalize_amount(2, market.base_side.asset_decimals)
            .and_then(|two| mul_div_ceil_u128(two, u128::from(price), u128::from(NAD)))
            .and_then(|value| market.denormalize_amount_ceil(value, market.quote_side.asset_decimals))
        else {
            continue;
        };
        let slack = i128::from(slack) + 3;
        let smaller = 1 + u128::from(next()) % (shares - 1);
        let gap = if case % 4 < 2 { u128::from(next() % 4) } else { u128::from(next()) };
        let larger = (smaller + gap % (shares - smaller)).min(shares - 1);
        let (Some(before), Some(after)) = (equity(smaller), equity(larger)) else { continue };
        let rise = after - before;
        assert!(rise < slack,
            "rise {rise} >= slack {slack}: decimals {}/{}, price {price}, index {index}, discount {discount}, shares {shares}, burns {smaller}..{larger}",
            market.base_side.asset_decimals, market.quote_side.asset_decimals);
        checked += 1;
        largest_rise = largest_rise.max(rise);
    }
    // Most samples compute; some rise by rounding, so the bound is exercised.
    assert!(checked > 10_000, "{checked} samples");
    assert!(largest_rise > 0, "largest rise {largest_rise}");
}
