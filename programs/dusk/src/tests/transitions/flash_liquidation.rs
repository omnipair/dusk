use super::*;
use crate::state::{liquidation_close_factor_cap, BorrowPosition, LeverageMarginTerms};
use crate::transitions::{flash_liquidation::LiquidationPositionRef, flash_settlement::LiquidationPositionMut};

/// The close factor replaces the full-close proof: a flash full close is
/// allowed exactly when the position is insolvent or the largest partial the
/// close factor allows is refused. Emergency settlement writes off insolvent
/// positions only, whole (Nemesis R2-LEV-01).
#[test]
fn full_close_is_allowed_exactly_when_the_close_factor_partial_cannot_help() {
    let (mut flash_partials, mut solvent_flash_fulls, mut write_offs) = (0, 0, 0);
    for scale in [1_u64, 100] {
    for (swap_bps, token_bps, fee_mode) in [(0, 0, 0), (300, 0, 0), (300, 0, 1), (300, 0, 2), (100, 100, 0)] {
    let fee = LeverageCollateralFee::new((token_bps > 0).then_some(TransferFee {
        epoch: 0.into(), maximum_fee: 1_u64.into(), transfer_fee_basis_points: (token_bps as u16).into(),
    }));
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for reference in [100 * scale, 10_000 * scale] {
            for debt in 90..=101 {
                let debt = debt * scale;
                let mut market = test_market(50_000 * scale, 50_000 * scale);
                market.config.swap_fee_bps = swap_bps;
                market.config.amm.swap_fee_collect_mode = fee_mode;
                let mut position = seeded_position(&mut market, asset, debt, 100 * scale);
                position.margin_terms.reference_collateral = reference;
                let p = LiquidationPositionRef::Leverage(&position);
                let health = market.flash_liquidation_health(&p, asset, fee).unwrap();
                if !health.eligible().unwrap() { continue; }
                let insolvent = health.debt >= health.collateral_value;
                let case = format!("{asset:?}, scale {scale}, swap {swap_bps}, token {token_bps}, mode {fee_mode}, reference {reference}, debt {debt}");
                let partial = market.quote_flash_liquidation(&p, asset, u64::MAX, false, fee, fee, fee);
                if let Ok(q) = &partial {
                    assert!(health.improves(q.health_after).unwrap(), "{case}");
                    // Debt per collateral falls, whatever the maintenance tier.
                    assert!(u128::from(q.health_after.debt) * u128::from(health.collateral_value)
                        < u128::from(health.debt) * u128::from(q.health_after.collateral_value), "{case}");
                    assert_eq!(q.debt_shares_to_burn, liquidation_close_factor_cap(position.debt_shares), "{case}");
                    assert_eq!(q.rates, health.rates().unwrap(), "{case}");
                    flash_partials += 1;
                }
                let full = market.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee);
                assert_eq!(full.is_ok(), insolvent || partial.is_err(), "flash: {case}: {partial:?}");
                solvent_flash_fulls += usize::from(full.is_ok() && !insolvent);
                let sale = |debit, full| market.clone().prepare_emergency_liquidation(&p, asset, debit, full, fee, fee, fee, 120, 0, 0);
                assert!(sale(1, false).is_err(), "emergency partial: {case}");
                assert_eq!(sale(100 * scale, true).is_ok(), insolvent, "emergency: {case}");
                write_offs += usize::from(insolvent);
            }
        }
    }
    }
    }
    assert!(flash_partials > 0);
    assert!(solvent_flash_fulls > 0);
    assert!(write_offs > 0);
}

/// Nemesis CF-01. At 30% of its reference depth this position's tiered
/// maintenance is 13.67%; halving the collateral would lower it to 10.29%
/// while raising debt per collateral (4.00% equity to 1.38%). The liquidation
/// check holds maintenance at the starting rate, so that half is refused and
/// the full close repays every atom at once instead of a forced partial
/// followed by a full close that writes off principal.
#[test]
fn tiered_maintenance_drop_does_not_count_as_improvement() {
    let fee = LeverageCollateralFee::default();
    let refused = |result: Result<_>, code: ErrorCode| {
        matches!(result, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(code))
    };
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(50_000_000, 50_000_000);
        let mut position = seeded_position(&mut market, asset, 960_000, 1_000_000);
        position.margin_terms = LeverageMarginTerms::at_entry(3_333_333).unwrap();
        let p = LiquidationPositionRef::Leverage(&position);
        let health = market.flash_liquidation_health(&p, asset, fee).unwrap();
        assert_eq!((health.collateral_value, health.debt, health.maintenance_bps), (1_000_000, 960_000, 1_367));
        assert!(refused(
            market.quote_flash_liquidation(&p, asset, u64::MAX, false, fee, fee, fee).map(|_| ()),
            ErrorCode::LiquidationDoesNotImproveHealth
        ));
        let full = market.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee).unwrap();
        assert_eq!(full.repayment, health.debt, "{asset:?}: the full close repays all debt");
        // Solvent at the EMA price: emergency settlement does not open.
        let result = market.clone().prepare_emergency_liquidation(&p, asset, 1_000_000, true, fee, fee, fee, 120, 0, 0).map(|_| ());
        assert!(matches!(result, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(ErrorCode::PositionNotLiquidatable)));
    }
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

/// Nemesis R2-LEV-01. An insolvent position a third of a thin pool's size:
/// the reference curve's impact cuts the sale output far below the
/// collateral's EMA value. Junior absorbs first only the shortfall at the
/// EMA price (with the caller reward); the impact part of the write-off is
/// matched by the inventory the pool bought and is shared pro rata.
#[test]
fn emergency_write_off_books_junior_only_the_ema_shortfall() {
    let fee = LeverageCollateralFee::default();
    let asset = MarketAsset::Quote;
    let pool = 3_000_000_u64;
    let mut market = test_market(pool, pool);
    let mut position = seeded_position(&mut market, asset, 1_020_000, 1_000_000);
    position.margin_terms = LeverageMarginTerms::at_entry(3_333_333).unwrap();
    let supply = market.base_side.shares.srlp_supply;
    market.tranches.junior_reserve_shares = supply / 5;
    market.tranches.junior_receipt_supply = supply / 5;
    let values = |m: &Market| {
        let funded = m.funded_reserve_value().unwrap();
        (funded, m.tranches.junior_value(funded, m.base_side.shares.srlp_supply).unwrap())
    };
    let (funded_before, junior_before) = values(&market);
    let unit = funded_before / u128::from(2 * pool);
    let p = LiquidationPositionRef::Leverage(&position);
    let mut prepared = market.prepare_emergency_liquidation(&p, asset, 1_000_000, true, fee, fee, fee, 120, 0, 0).unwrap();
    let q = prepared.quote;
    let written_off = q.health_before.debt - q.repayment;
    assert!(q.swap_output < 800_000, "the thin reference curve takes a large impact");
    assert!(written_off > 200_000);
    market.apply_emergency_liquidation(&mut LiquidationPositionMut::Leverage(&mut position), asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default()).unwrap();
    let (_, junior_after) = values(&market);
    let ema_shortfall = u128::from(q.health_before.debt + q.reward_debit - 1_000_000);
    let junior_loss = (junior_before - junior_after) / unit;
    assert!(junior_loss.abs_diff(ema_shortfall) <= 1, "junior lost {junior_loss}, EMA shortfall {ema_shortfall}");
    market.assert_virtual_reserve_invariant(asset).unwrap();
}

/// Nemesis R3-LEV-01. The protocol absorbs its own share of written-off
/// interest, so the junior cap excludes it: at every interest markup junior
/// absorbs exactly the pool's loss at the EMA price and senior pays nothing;
/// when the protocol's write-off turns the pool's result into a gain, junior
/// absorbs nothing and the gain is shared pro rata.
#[test]
fn emergency_junior_cap_excludes_the_protocol_interest_share() {
    let fee = LeverageCollateralFee::default();
    let asset = MarketAsset::Quote;
    let pool = 3_000_000_u64;
    for markup in [0_u16, 2_000, 10_000] {
        let mut market = test_market(pool, pool);
        market.protocol_interest_markup_bps = markup;
        // 1,000,000 principal; a 10% index rise makes the debt 1,100,000.
        let mut position = seeded_position(&mut market, asset, 1_000_000, 1_090_000);
        position.margin_terms = LeverageMarginTerms::at_entry(3_333_333).unwrap();
        let before = market.debt.isolated_debt(asset).unwrap();
        market.debt.quote_borrow_index_nad = (NAD as u128) * 11 / 10;
        let accrued = u64::try_from(market.debt.isolated_debt(asset).unwrap() - before).unwrap();
        market.quote_side.reserves.live_reserve += u128::from(accrued);
        market.recognize_accrued_interest(asset).unwrap();
        let supply = market.base_side.shares.srlp_supply;
        market.tranches.junior_reserve_shares = supply / 5;
        market.tranches.junior_receipt_supply = supply / 5;
        let values = |m: &Market| {
            let funded = m.funded_reserve_value().unwrap();
            (funded, m.tranches.junior_value(funded, m.base_side.shares.srlp_supply).unwrap())
        };
        let (funded_before, junior_before) = values(&market);
        let unit = (funded_before / u128::from(2 * pool)) as i128;
        let p = LiquidationPositionRef::Leverage(&position);
        let mut prepared = market.prepare_emergency_liquidation(&p, asset, 1_090_000, true, fee, fee, fee, 120, 0, 0).unwrap();
        market.apply_emergency_liquidation(&mut LiquidationPositionMut::Leverage(&mut position), asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default()).unwrap();
        let (funded_after, junior_after) = values(&market);
        let pool_loss = (funded_before as i128 - funded_after as i128) / unit;
        let junior_loss = (junior_before as i128 - junior_after as i128) / unit;
        let senior_change = junior_loss - pool_loss;
        if pool_loss >= 0 {
            assert!((junior_loss - pool_loss).abs() <= 2, "markup {markup}: junior {junior_loss}, pool {pool_loss}");
            assert!(senior_change.abs() <= 2, "markup {markup}: senior {senior_change}");
        } else {
            // Pro rata: junior holds a fifth of srLP.
            assert!((junior_loss - pool_loss / 5).abs() <= 2, "markup {markup}: junior {junior_loss}, pool {pool_loss}");
        }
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
                shares: 4_000, principal_removed: 4_000, debt_reduced: 4_000, repayment: 4_000, junior_loss_cap: None, };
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
fn flash_partial_quote_improves_health_and_leaves_unrelated_position_untouched() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let mut position = seeded_position(&mut market, asset, 940_000, 1_000_000);
        let unrelated = seeded_position(&mut market, asset, 20_000, 60_000);
        let before_other = unrelated.try_to_vec().unwrap();
        let q = market.quote_flash_liquidation(
            &LiquidationPositionRef::Leverage(&position), asset, 100_000, false,
            LeverageCollateralFee::default(), LeverageCollateralFee::default(), LeverageCollateralFee::default(),
        ).unwrap();
        assert_eq!(q.fee, 3_000);
        assert!(q.health_before.improves(q.health_after).unwrap());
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
            LeverageCollateralFee::default(), LeverageCollateralFee::default(), LeverageCollateralFee::default(),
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
            fee, fee, fee).unwrap();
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
fn positive_equity_full_close_works_at_raw_token_scale() {
    let fee = LeverageCollateralFee::default();
    for scale in [1, 1_000, 1_000_000] {
        let mut market = test_market(50_000 * scale, 50_000 * scale);
        let position = seeded_position(&mut market, MarketAsset::Quote, 995 * scale, 1_000 * scale);
        let p = LiquidationPositionRef::Leverage(&position);
        let health = market.flash_liquidation_health(&p, MarketAsset::Quote, fee).unwrap();
        assert!(health.collateral_value > health.debt, "scale {scale}");
        // Half the debt at the ramp discount costs more equity than it frees.
        assert!(market.quote_flash_liquidation(&p, MarketAsset::Quote, u64::MAX, false, fee, fee, fee).is_err(), "scale {scale}");
        let full = market.quote_flash_liquidation(&p, MarketAsset::Quote, 0, true, fee, fee, fee).unwrap();
        assert_eq!(full.collateral_debit, 1_000 * scale, "scale {scale}");
    }
}

/// Exhaustive over small positions: every accepted partial burns at most the
/// close factor, executes at the ramp discount and improves health; a request
/// above the cap is clamped to it, so the largest accepted fill is the cap.
#[test]
fn partials_stay_within_the_close_factor_at_the_ramp_discount() {
    let fee = LeverageCollateralFee::default();
    let (mut accepted, mut rounded) = (0, 0);
    for collateral in 60_u64..=120 {
        for debt in (collateral * 8 / 10)..(collateral * 11 / 10) {
            let mut market = test_market(50_000, 50_000);
            let position = seeded_position(&mut market, MarketAsset::Quote, debt, collateral);
            let p = LiquidationPositionRef::Leverage(&position);
            let health = market.flash_liquidation_health(&p, MarketAsset::Quote, fee).unwrap();
            if !health.eligible().unwrap() { continue; }
            let cap = liquidation_close_factor_cap(position.debt_shares);
            let mut largest = None;
            for size in 1..=debt + 1 {
                let Ok(q) = market.quote_flash_liquidation(&p, MarketAsset::Quote, size, false, fee, fee, fee) else { continue };
                assert!(q.debt_shares_to_burn <= cap, "collateral {collateral}, debt {debt}, size {size}");
                assert_eq!(q.rates, health.rates().unwrap());
                assert!(health.improves(q.health_after).unwrap());
                largest = largest.max(Some(q.debt_shares_to_burn));
                accepted += 1;
            }
            // The full close is judged at the cap fill alone. At a few dozen
            // atoms, rounding can refuse the cap fill while a slightly smaller
            // one still improves health; the full close is then allowed.
            if largest.is_some() && largest != Some(cap) {
                assert!(market.quote_flash_liquidation(&p, MarketAsset::Quote, 0, true, fee, fee, fee).is_ok());
                rounded += 1;
            }
        }
    }
    assert!(accepted > 0);
    // 34 of 1,968 at this scale; rounding effects shrink with position size.
    assert!(rounded * 20 < accepted, "{rounded} rounding cases of {accepted}");
}

#[test]
fn useful_partials_have_no_economic_remaining_debt_floor() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(50_000_000, 50_000_000);
        // 4.85% equity: above where a ramp-discount partial stops improving
        // health.
        let position = seeded_position(&mut market, asset, 951_500, 1_000_000);
        let fee = LeverageCollateralFee::default();
        let p = LiquidationPositionRef::Leverage(&position);
        let flash = market.quote_flash_liquidation(&p, asset, 100_000, false, fee, fee, fee).unwrap();
        assert_eq!(flash.repayment, 100_000);
        assert_eq!(flash.health_after.debt, 851_500);
        assert!(flash.health_before.improves(flash.health_after).unwrap());
        // Emergency settlement is for insolvent positions only.
        assert!(market.clone().prepare_emergency_liquidation(&p, asset, 1_000_000, true,
            fee, fee, fee, 0, 0, 0).is_err());
        // A caller cannot choose full liquidation while the close-factor
        // partial is useful.
        assert!(market.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee).is_err());
    }
}

#[test]
fn health_only_partials_quote_at_the_ramp_for_both_ledgers() {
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
            // The quote reads no clock: the discount follows health alone.
            let late = market.quote_flash_liquidation(&position, asset, 100_000_000, false, fee, fee, fee).unwrap();
            assert_eq!(late.rates.buyer_discount_bps, 146);
            assert_eq!(late.rates, health.rates().unwrap());
            assert_eq!(late.repayment, 100_000_000);
            assert_eq!(late.fee, 3_000_000);
            assert_eq!(late.health_after.debt, 845_000_000);
            assert!(health.improves(late.health_after).unwrap());
            assert!(market.quote_flash_liquidation(&position, asset, 0, true, fee, fee, fee).is_err());
        }
    }
}

/// A fee-heavy AMM never blocks every liquidation: at each equity, either the
/// flash close-factor partial is useful or the flash full close opens, and the
/// emergency write-off opens exactly at EMA insolvency.
#[test]
fn fee_heavy_market_never_blocks_every_liquidation() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for debt in (940..=1_010).step_by(5) {
            let mut market = test_market(50_000, 50_000);
            market.config.swap_fee_bps = 300;
            let mut position = seeded_position(&mut market, asset, debt, 1_000);
            position.margin_terms = LeverageMarginTerms::at_entry(50_000).unwrap();
            let p = LiquidationPositionRef::Leverage(&position);
            let fee = LeverageCollateralFee::default();
            let health = market.flash_liquidation_health(&p, asset, fee).unwrap();
            let partial = market.quote_flash_liquidation(&p, asset, u64::MAX, false, fee, fee, fee);
            let full = market.quote_flash_liquidation(&p, asset, 0, true, fee, fee, fee);
            assert!(partial.is_ok() != full.is_ok(), "flash, debt {debt}: {partial:?} {full:?}");
            let write_off = market.clone().prepare_emergency_liquidation(&p, asset, 1_000, true, fee, fee, fee, 120, 0, 0);
            assert_eq!(write_off.is_ok(), health.debt >= health.collateral_value, "emergency, debt {debt}");
        }
    }
}

/// Emergency settlement sells nothing partially: it writes off an insolvent
/// position whole and refuses a solvent one (Nemesis R2-LEV-01).
#[test]
fn emergency_writes_off_insolvent_positions_whole_only() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for fee_mode in [0, 1, 2] {
            let mut market = test_market(500_000, 500_000);
            market.config.swap_fee_bps = 100;
            market.config.amm.swap_fee_collect_mode = fee_mode;
            let fee = LeverageCollateralFee::default();
            for (debt, insolvent) in [(952, false), (1_000, true), (1_050, true)] {
                let mut m = market.clone();
                let mut position = seeded_position(&mut m, asset, debt, 1_000);
                position.margin_terms = LeverageMarginTerms::at_entry(50_000).unwrap();
                let p = LiquidationPositionRef::Leverage(&position);
                let sale = |debit, full| m.clone().prepare_emergency_liquidation(&p, asset, debit, full, fee, fee, fee, 120, 0, 0);
                let result = sale(500, false).map(|_| ());
                if insolvent {
                    assert!(matches!(result, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(ErrorCode::InvalidArgument)), "partial, debt {debt}");
                    let q = sale(1_000, true).unwrap().quote;
                    assert!(q.full && q.collateral_debit == 1_000 && q.health_after.debt == 0);
                } else {
                    assert!(matches!(result, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(ErrorCode::PositionNotLiquidatable)), "partial, debt {debt}");
                    let result = sale(1_000, true).map(|_| ());
                    assert!(matches!(result, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(ErrorCode::PositionNotLiquidatable)), "full, debt {debt}");
                }
            }
        }
    }
}

/// A solvent position liquidates through flash routes and emergency settlement
/// refuses it; at EMA insolvency the emergency write-off clears it on both
/// debt ledgers at the reference curve's output (Nemesis R2-LEV-01).
#[test]
fn emergency_write_off_needs_ema_insolvency_on_both_ledgers() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for isolated in [false, true] {
            for (debt, insolvent) in [(951_000, false), (1_010_000, true)] {
            let mut market = test_market(50_000_000, 50_000_000);
            market.config.swap_fee_bps = 300;
            let mut leverage = seeded_position(&mut market, asset, debt, 1_000_000);
            leverage.margin_terms = LeverageMarginTerms::at_entry(50_000_000).unwrap();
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
            if !insolvent {
                // 4.9% equity: a ramp-discount flash partial improves health;
                // emergency settlement does not open.
                let partial = market.quote_flash_liquidation(&reference, asset, 100_000, false, fee, fee, fee).unwrap();
                assert!(partial.health_before.improves(partial.health_after).unwrap());
                assert!(market.quote_flash_liquidation(&reference, asset, 0, true, fee, fee, fee).is_err());
                let result = market.prepare_emergency_liquidation(&reference, asset, 1_000_000, true, fee, fee, fee, 120, 0, 0).map(|_| ());
                assert!(matches!(result, Err(anchor_lang::error::Error::AnchorError(e)) if e.error_code_number == u32::from(ErrorCode::PositionNotLiquidatable)));
                continue;
            }
            let expected = SwapRequest { current_slot: 0, current_unix_timestamp: 120,
                asset_in: asset.opposite(), reserve_credit: 1_000_000, protocol_fee_bps: 0 }
                .prepare_with_cash_policy(&mut market.clone(), SwapCashPolicy::LiquidationQuote).unwrap().quote;
            let mut prepared = market.prepare_emergency_liquidation(&reference, asset, 1_000_000, true, fee, fee, fee, 120, 0, 0).unwrap();
            assert!(prepared.quote.health_before.collateral_value <= prepared.quote.health_before.debt);
            assert_eq!(prepared.quote.swap_output, expected.amount_out);
            assert!(prepared.quote.loss.principal_written_off > 0);
            let mut position = if isolated { LiquidationPositionMut::Leverage(&mut leverage) } else { LiquidationPositionMut::Borrow(&mut borrow) };
            market.apply_emergency_liquidation(&mut position, asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default()).unwrap();
            market.assert_virtual_reserve_invariant(asset).unwrap();
            market.assert_virtual_reserve_invariant(asset.opposite()).unwrap();
            }
        }
    }
}

/// On concentrated and fee-taxed curves the emergency write-off opens exactly
/// at EMA insolvency and never sells part of a position (Nemesis R2-LEV-01).
#[test]
fn concentrated_emergency_write_off_opens_at_ema_insolvency() {
    let mut write_offs = 0;
    let mut refused = 0;
    for amp in [1, 3] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
    for mode in [0, 1, 2] { for taxed in [false, true] { for indexed in [false, true] { for deep in [false, true] {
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
        // position-vs-aggregate one-atom floor allowance in the share burn.
        let _other = seeded_position(&mut market, asset, 7, 100);
        let debt = match (indexed, deep) { (true, false) => 795, (true, true) => 860, (false, false) => 970, (false, true) => 1_020 };
        let mut position = seeded_position(&mut market, asset, debt, 1_000);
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
        let insolvent = health.debt >= health.collateral_value;
        let sale = |debit, full| market.clone().prepare_emergency_liquidation(&p, asset, debit, full, fee, fee, fee, 120, 0, 0);
        let case = format!("amp={amp} asset={asset:?} mode={mode} taxed={taxed} indexed={indexed} deep={deep}");
        assert!(sale(500, false).is_err(), "{case}");
        let full = sale(1_000, true);
        assert_eq!(full.is_ok(), insolvent, "{case}: {:?}", full.as_ref().map(|_| ()));
        write_offs += usize::from(insolvent);
        refused += usize::from(!insolvent);
    }}}}}}
    assert!(write_offs > 0); assert!(refused > 0);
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

/// Repaid principal frees the daily borrow capacity; principal a write-off
/// loses never returned and frees none (Nemesis N120-LEND-01).
#[test]
fn liquidated_public_principal_frees_daily_borrow_capacity() {
    for (recovery, bucket_after) in [(1_000, 500), (600, 900)] {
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
        let (loss, _) = market
            .settle_flash_recovery(&mut LiquidationPositionMut::Borrow(&mut position), MarketAsset::Base, allocation, 800, recovery, true, 1)
            .unwrap();
        assert_eq!(loss.principal_written_off, 1_000 - recovery);
        assert_eq!(market.base_side.daily_borrow_bucket.borrowed_bucket, bucket_after);
    }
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
            fee, fee, fee).unwrap();
        let allocation = market.liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, position.debt_shares).unwrap();
        // The share move above left the cache stale; the spot the write-off
        // must keep is the one a zero-loss checkpoint reads at this point.
        let mut rebuilt = market.clone();
        let point = rebuilt.pricing_point_before_loss().unwrap();
        rebuilt.finalize_amm_socialized_loss_and_observe_risk(1, point).unwrap();
        let spot_before = rebuilt.current_concentrated_spot_price_e18().unwrap().unwrap();
        let (loss, _) = market.settle_flash_recovery(&mut LiquidationPositionMut::Leverage(&mut position), asset, allocation, q.collateral_debit, q.repayment, true, 1).unwrap();
        assert!(loss.principal_written_off > 0);
        // The vault borrowing the written-off asset lost srLP claim, not debt.
        let vault = if asset == MarketAsset::Base { market.quote_hlp_vault } else { market.base_hlp_vault };
        assert!(vault.write_off_recovery_exempt > 0, "{asset:?}");
        let gap_after = crate::transitions::liquidity::hlp_recovery_gaps(&market).unwrap()[target.code() as usize];
        assert_eq!(vault.write_off_recovery_exempt, gap_after - gap_before);
        // The write-off kept the price (losses never move the price). Until a
        // rebuild, quotes start from that published point, whether or not the
        // pending exemption anchors them: the loss left an unpriced remainder,
        // and the pricing offsets anchor the quote on their own.
        let published = market.current_concentrated_spot_price_e18().unwrap();
        let spot_after = published.unwrap();
        assert!(spot_after.abs_diff(spot_before) <= spot_before / 1_000_000_000, "{asset:?}: {spot_before} -> {spot_after}");
        let quote = market.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
        let mut book = market.clone();
        book.base_hlp_vault.write_off_recovery_exempt = 0;
        book.quote_hlp_vault.write_off_recovery_exempt = 0;
        let unanchored = book.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
        assert_eq!(Some(quote.start_price_e18), published, "{asset:?}");
        assert_eq!(Some(unanchored.start_price_e18), published, "{asset:?}");
    }
}

/// The flash debit is the smallest whole collateral amount worth the
/// discounted obligation: at most one atom above the fractional quote.
#[test]
fn flash_collateral_debit_rounds_up_by_at_most_one_atom() {
    let market = test_market(1_000_000, 1_000_000);
    let fee = LeverageCollateralFee::default();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for price in [PRICE_SCALE / 3, PRICE_SCALE, 7 * PRICE_SCALE / 5, 3 * PRICE_SCALE] {
            for discount in [50_u16, 333, 500] {
                for repayment in [1_u64, 7, 999, 12_345] {
                    let debit = market
                        .flash_collateral_debit_at_price(asset, repayment, 0, discount, fee, price)
                        .unwrap();
                    // Value of `amount` collateral atoms in debt atoms, scaled by
                    // 10,000 - discount, against the obligation scaled by 10,000.
                    let covers = |amount: u64| {
                        u128::from(amount) * price * u128::from(10_000 - discount)
                            >= u128::from(repayment) * 10_000 * PRICE_SCALE
                    };
                    assert!(covers(debit), "{asset:?} price={price} d={discount} r={repayment}");
                    assert!(!covers(debit - 1), "{asset:?} price={price} d={discount} r={repayment}");
                }
            }
        }
    }
}

/// Nemesis R154-LEND-01: on a 0/18-decimal market about 1,900x outside the
/// launch range, the nested debit's intermediates exceeded u128 although the
/// debit fits. Both regions now quote the exact ceiling (checked in BigInt).
#[test]
fn flash_collateral_debit_fits_wherever_its_result_fits() {
    let mut market = test_market(1_000_000, 1_000_000);
    market.base_side.asset_decimals = 0;
    market.quote_side.asset_decimals = 18;
    let fee = LeverageCollateralFee::default();
    // Quote debt against base at 1e-16 (100 at PRICE_SCALE): the obligation
    // over the price exceeded u128 before the discount.
    let long = market
        .flash_collateral_debit_at_price(MarketAsset::Quote, 4_230_000_000_000_000_000, 0, 500, fee, 100)
        .unwrap();
    assert_eq!(long, 44_526_315_789_473_685);
    // Base debt against quote at 1e16: the normalized obligation times 10,000
    // exceeded u128.
    let short = market
        .flash_collateral_debit_at_price(MarketAsset::Base, 47_000_000_000_000_000, 0, 500, fee, 10_u128.pow(34))
        .unwrap();
    assert_eq!(short, 4_947_368_421_052_631_579);
}

#[test]
fn flash_collateral_quotes_at_low_prices_round_only_the_final_raw_atom() {
    let market = test_market(1_000_000, 1_000_000);
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = market.clone();
        market.base_side.asset_decimals = crate::constants::MIN_AMOUNT_DECIMALS;
        market.quote_side.asset_decimals = crate::constants::MIN_AMOUNT_DECIMALS;
        let price = PRICE_SCALE / 10;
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
    let published = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
    assert_eq!(quote.start_price_e18, published);
    market.amm.bucket_price_anchor = false;
    let without_anchor = market.quote_leverage_swap(MarketAsset::Base, 1_000, 1).unwrap();
    assert_ne!(without_anchor.start_price_e18, published);
}

/// A write-off that opens an hLP funding gap without rebuilding the vault
/// records it as exempt, so neither the next swap's recovery bonus nor a
/// keeper's flash recovery discount is paid on it (DUSK-073, Nemesis
/// N5-AMM-01). The flash quote used to price its discount from the raw gap.
#[test]
fn a_write_off_gap_earns_no_flash_recovery_discount() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = active_concentrated_hlp_market();
        let mut position = seeded_position(&mut market, asset, 100_000, 50_000);
        let fee = LeverageCollateralFee::default();
        let q = market
            .quote_flash_liquidation(&LiquidationPositionRef::Leverage(&position), asset, 0, true, fee, fee, fee)
            .unwrap();
        let allocation = market
            .liquidation_debt_allocation(&LiquidationPositionRef::Leverage(&position), asset, position.debt_shares)
            .unwrap();
        let (loss, _) = market
            .settle_flash_recovery(
                &mut LiquidationPositionMut::Leverage(&mut position),
                asset,
                allocation,
                q.collateral_debit,
                q.repayment,
                true,
                1,
            )
            .unwrap();
        assert!(loss.principal_written_off > 0);
        let target = asset.opposite();
        let vault = if target == MarketAsset::Base {
            market.base_hlp_vault
        } else {
            market.quote_hlp_vault
        };
        let gap = crate::transitions::liquidity::hlp_recovery_gaps(&market).unwrap()[target.code() as usize];
        assert!(gap > 0 && vault.write_off_recovery_exempt == gap);
        assert!(!market.hlp_frozen(target));

        let flash = market.quote_hlp_flash_recovery(target, fee, fee).unwrap();
        assert!(!flash.full);
        assert_eq!(flash.discount_bps, 0, "{asset:?}");
        // At no discount the keeper receives collateral worth what it pays at
        // the quote's symmetric EMA, up to the release's one-atom rounding.
        let risk = market.current_risk_at_slot(market.amm.last_observation_slot).unwrap();
        let ema = u128::from(match target {
            MarketAsset::Base => risk.base_price_ema_e18,
            MarketAsset::Quote => risk.quote_price_ema_e18,
        });
        let collateral_value = Price::value_at(u128::from(flash.collateral_credit), ema, Rounding::Down).unwrap();
        assert!(collateral_value <= u128::from(flash.reserve_credit) + 1, "{asset:?}");
    }
}

/// P154-LEND-04: emergency settlement rebuilds its reference curve at the
/// EMA. With the sqrt coordinate floored at 1e9 a 10 bps band was about 1,000
/// coordinate units wide at the 1e-12 launch floor and rounded shut, so the
/// write-off reverted with `InvalidMarketConfig` and bad debt waited for a
/// keeper's flash close. At 1e18 it builds down to 1e-15, for the narrowest
/// shape too.
#[test]
fn emergency_write_off_builds_its_reference_curve_at_the_launch_floor_and_below() {
    let fee = LeverageCollateralFee::default();
    for (amplification, core, fade) in [(10, 10_u16, 10_u16), (2, 1, 1)] {
        // Ten base atoms (0 decimals) per quote at 12 decimals: 1e-11.
        let mut market = test_market(1_000_000_000, 10_000_000_000);
        market.base_side.asset_decimals = 0;
        market.quote_side.asset_decimals = 12;
        market.config.amm.peak_amplification_nad = amplification * NAD;
        market.config.amm.core_half_width_bps = core;
        market.config.amm.fade_width_bps = fade;
        *market.amm = AmmState::default();
        market.risk = Risk::default();
        market.prepare_amm_for_swap(1).unwrap();
        market.refresh_risk().unwrap();
        // Long base against 5,000 quote atoms of debt, insolvent at each EMA.
        // At 1e-15 a thousand base atoms are worth one quote atom, so that
        // case holds a million: a one-atom sale floors to nothing once the
        // reference curve starts at its mark (Nemesis R154-AMM-01).
        for (ema, collateral) in [(1_000_000_u128, 1_000_u64), (1_000, 1_000_000)] {
            let mut m = market.clone();
            let position = seeded_position(&mut m, MarketAsset::Quote, 5_000, collateral);
            m.risk.base_price_ema_e18 = ema;
            m.risk.directional_base_price_ema_e18 = ema;
            m.risk.quote_price_ema_e18 = Price::invert(ema, Rounding::Down).unwrap();
            m.risk.directional_quote_price_ema_e18 = m.risk.quote_price_ema_e18;
            let p = LiquidationPositionRef::Leverage(&position);
            let health = m.flash_liquidation_health(&p, MarketAsset::Quote, fee).unwrap();
            assert!(health.debt >= health.collateral_value, "{core}/{fade} at {ema}: {health:?}");
            m.prepare_emergency_liquidation(&p, MarketAsset::Quote, collateral, true, fee, fee, fee, 120, 1, 0)
                .unwrap_or_else(|error| panic!("{core}/{fade} at {ema}: {error:?}"));
        }
    }
}

/// Nemesis P154-LEND-01: the flash debit multiplied the price by the
/// discount factor before dividing, which overflowed above a collateral price
/// of about 3.4e16 (here 4e16, a base atom at 12 decimals worth 40,000 whole
/// quote tokens) and left an eligible, solvent position without a flash
/// route. Nested ceilings give the same debit without that product.
#[test]
fn flash_debit_takes_no_product_of_the_price_and_the_discount() {
    use num_bigint::BigUint;
    let fee = LeverageCollateralFee::default();
    for quote_per_base_atom in [30_000_u64, 40_000] {
        let base_cash = 1_000_000_000_u64;
        let mut market = test_market(base_cash, base_cash * quote_per_base_atom);
        market.base_side.asset_decimals = 12;
        market.quote_side.asset_decimals = 0;
        *market.amm = AmmState::default();
        market.risk = Risk::default();
        market.prepare_amm_for_swap(1).unwrap();
        market.refresh_risk().unwrap();
        let price = market.risk.base_price_ema_e18;
        assert_eq!(price, u128::from(quote_per_base_atom) * 1_000_000_000_000 * PRICE_SCALE);
        // Long base, quote debt at 94% of the collateral's value.
        let collateral = 1_000_000_u64;
        let debt = collateral * quote_per_base_atom / 1_000 * 940;
        let position = seeded_position(&mut market, MarketAsset::Quote, debt, collateral);
        let p = LiquidationPositionRef::Leverage(&position);
        assert!(market.flash_liquidation_health(&p, MarketAsset::Quote, fee).unwrap().eligible().unwrap());
        // The close-factor partial quotes, and the full close is refused for
        // the reason it should be: the partial improves health.
        market.quote_flash_liquidation(&p, MarketAsset::Quote, u64::MAX, false, fee, fee, fee).unwrap();
        assert_eq!(
            market.quote_flash_liquidation(&p, MarketAsset::Quote, 0, true, fee, fee, fee).err().unwrap(),
            error!(ErrorCode::LiquidationRepayTooLarge)
        );
        // The debit is the one ceiling of the whole quotient, on quote
        // normalized from 0 to 12 decimals.
        let repayment = debt / 10;
        for discount in [0_u16, 50, 500, 9_999] {
            let debit = market
                .flash_collateral_debit_at_price(MarketAsset::Quote, repayment, 0, discount, fee, price)
                .unwrap();
            let numerator =
                BigUint::from(repayment) * 1_000_000_000_000_u64 * 10_000_u64 * BigUint::from(PRICE_SCALE);
            let denominator = BigUint::from(10_000 - discount) * BigUint::from(price);
            let expected = (numerator + &denominator - 1_u8) / denominator;
            assert_eq!(BigUint::from(debit), expected, "price {price} discount {discount}");
        }
    }
}


/// Nemesis N120-LEND-01 on the emergency swap route (N120R2-LEND-I1):
/// a Borrow-position write-off frees the daily bucket by the principal the
/// EMA sale repaid, not by the whole principal removed.
#[test]
fn an_emergency_write_off_frees_only_the_repaid_principal() {
    let fee = LeverageCollateralFee::default();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(5_000_000, 5_000_000);
        let principal = 1_000_000_u64;
        let mut position = BorrowPosition::default();
        position.clear_liquidation_auction();
        match asset {
            MarketAsset::Base => {
                position.fixed_base_shares = u128::from(principal);
                position.fixed_base_principal = principal;
                position.quote_collateral = 900_000;
                position.base_liquidation_cf_bps = 8_500;
                market.debt.fixed_base_shares = u128::from(principal);
                market.debt.fixed_base_principal = principal;
            }
            MarketAsset::Quote => {
                position.fixed_quote_shares = u128::from(principal);
                position.fixed_quote_principal = principal;
                position.base_collateral = 900_000;
                position.quote_liquidation_cf_bps = 8_500;
                market.debt.fixed_quote_shares = u128::from(principal);
                market.debt.fixed_quote_principal = principal;
            }
        }
        market.side_mut(asset).reserves.cash_reserve -= principal;
        market.side_mut(asset).daily_borrow_bucket.borrowed_bucket = 1_500_000;
        let p = LiquidationPositionRef::Borrow(&position);
        let mut prepared = market
            .prepare_emergency_liquidation(&p, asset, 900_000, true, fee, fee, fee, 120, 0, 0)
            .unwrap();
        let q = prepared.quote;
        assert!(q.loss.principal_written_off > 0, "{asset:?}: a write-off");
        assert_eq!(q.loss.principal_repaid + q.loss.principal_written_off, principal);
        market
            .apply_emergency_liquidation(&mut LiquidationPositionMut::Borrow(&mut position), asset, &mut prepared, 0, 0, ProtocolAuctionSplit::default())
            .unwrap();
        assert_eq!(position.principal(asset), 0);
        assert_eq!(position.debt_shares(asset), 0);
        assert_eq!(
            market.side(asset).daily_borrow_bucket.borrowed_bucket,
            1_500_000 - q.loss.principal_repaid,
            "{asset:?}: bucket freed by repaid principal {} only (written off {})",
            q.loss.principal_repaid,
            q.loss.principal_written_off
        );
    }
}

fn oracle_market_at_spot() -> Market {
    let mut market = test_market(5_000_000_000, 5_000_000_000);
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    market.oracle.policy = OraclePolicy {
        lambda_bps: 5_000,
        adjustment_cap_nad: 2 * NAD,
        ..OraclePolicy::default()
    };
    market.oracle.runtime = RuntimePricing::bind(
        market.oracle.policy,
        OracleObservation { price_e18: spot, ..OracleObservation::default() },
    );
    market.checkpoint_oracle_risk_depth(false).unwrap();
    market
}

/// The `settle_with_amm` market transition for a full leverage close that
/// writes off a senior loss.
fn amm_settled_full_close(market: &mut Market, position: &LeveragePosition, asset: MarketAsset) {
    let allocation = market
        .liquidation_debt_allocation(&LiquidationPositionRef::Leverage(position), asset, position.debt_shares)
        .unwrap();
    let mut swap = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: asset.opposite(),
        reserve_credit: position.collateral_amount,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(market, SwapCashPolicy::LiquidationQuote)
    .unwrap();
    let repayment = swap.quote.amount_out.min(allocation.debt);
    let policy = SwapCashPolicy::SettleLiquidation {
        debt_asset: asset,
        isolated: true,
        full: true,
        shares: allocation.shares,
        principal_removed: allocation.principal,
        debt_reduced: allocation.debt,
        repayment,
        junior_loss_cap: None,
    };
    swap.bind_liquidation(market, policy).unwrap();
    let credit = crate::transitions::LeverageSwapFeeCredit::from_total_actual_credit(
        &swap.leverage_quote(),
        swap.quote.fee.claimable_fee_debit,
    )
    .unwrap();
    let finalized = swap
        .apply(market, policy, credit, 2, 0, ProtocolAuctionSplit::default(), None)
        .unwrap();
    assert!(finalized.lifecycle.socialized_principal_loss > 0, "a senior write-off");
}

/// Nemesis P158-01: a full leverage close settled through the AMM
/// (`settle_with_amm`) with a senior write-off lowers the oracle's
/// recognized-depth ceiling, as the external buyer route does.
#[test]
fn an_amm_settled_write_off_lowers_the_recognized_ceiling() {
    let asset = MarketAsset::Quote;
    let mut market = oracle_market_at_spot();
    let ceiling = market.oracle.recognized_tail_liquidity;
    let position = seeded_position(&mut market, asset, 900_000_000, 500_000_000);
    amm_settled_full_close(&mut market, &position, asset);
    let tail = market.amm.concentrated_curve_cache.tail_liquidity;
    assert!(tail < ceiling);
    assert_eq!(market.oracle.recognized_tail_liquidity, tail);
}

/// Nemesis P158B-01: with hLP vaults the write-off's swap rebuilds them after
/// the loss, which moves the tail again. The ceiling ends at or below the
/// final tail, not at the tail before that rebuild.
#[test]
fn an_amm_settled_write_off_records_the_tail_after_the_hlp_rebuild() {
    let asset = MarketAsset::Quote;
    for vaults in [1_u8, 2, 3] {
        for deposit in [200_000_000_u64, 1_000_000_000] {
            let mut market = oracle_market_at_spot();
            for (mask, target) in [(1, MarketAsset::Base), (2, MarketAsset::Quote)] {
                if vaults & mask != 0 {
                    market.deposit_single_sided(target, deposit, 1).unwrap();
                }
            }
            market.checkpoint_oracle_risk_depth(false).unwrap();
            let position = seeded_position(&mut market, asset, 900_000_000, 500_000_000);
            amm_settled_full_close(&mut market, &position, asset);
            let tail = market.amm.concentrated_curve_cache.tail_liquidity;
            assert_eq!(
                market.oracle.recognized_tail_liquidity, tail,
                "vaults={vaults} deposit={deposit}: the ceiling is the final tail"
            );
        }
    }
}

/// `seeded_position` books its share rounding as the Borrow kernel does. Once
/// interest has moved the index, an amount lent can owe one atom more; without
/// that atom in the live reserve the fixture starts off the virtual-reserve
/// invariant and every write-off from it reverts, which read as an emergency
/// liveness bug.
#[test]
fn a_position_seeded_at_an_accrued_index_keeps_the_virtual_reserve() {
    let (asset, fee) = (MarketAsset::Quote, LeverageCollateralFee::default());
    let mut market = test_market(5_000_000_000, 5_000_000_000);
    // Seeded at index 1.0, this debt carries the index up through accrual.
    seeded_position(&mut market, asset, 100_000_000, 200_000_000);
    let slot = 90 * 24 * 3_600_000 / crate::constants::TARGET_MS_PER_SLOT;
    market.accrue_interest_to_slot(slot).unwrap();
    market.refresh_risk_at_slot(slot).unwrap();
    assert!(market.debt.quote_borrow_index_nad > NAD as u128);
    // The first amount from 1,020,000,000 whose shares owe one atom more.
    let (amount, mut market, mut position) = (1_020_000_000..1_020_001_000)
        .find_map(|amount| {
            let mut seeded = market.clone();
            let before = seeded.debt.isolated_debt(asset).unwrap();
            let position = seeded_position(&mut seeded, asset, amount, 1_000_000_000);
            (seeded.debt.isolated_debt(asset).unwrap() - before == u128::from(amount) + 1).then_some((amount, seeded, position))
        })
        .unwrap();
    // The next instruction recognizes the atom as interest when it accrues.
    market.accrue_interest_to_slot(slot).unwrap();
    market.assert_market_invariants().unwrap();
    let mut prepared = market
        .prepare_emergency_liquidation(&LiquidationPositionRef::Leverage(&position), asset, 1_000_000_000, true, fee, fee, fee, 0, slot, 0)
        .unwrap();
    market
        .apply_emergency_liquidation(&mut LiquidationPositionMut::Leverage(&mut position), asset, &mut prepared, slot, 0, ProtocolAuctionSplit::default())
        .unwrap();
    assert_eq!(position.debt_shares, 0, "amount {amount}");
    market.assert_market_invariants().unwrap();
}
