/// Price moves are allowed 3 in a billion here. In the lower tail of this
/// market one atom of the scarce side moves the price by about 2: over 41
/// setups one atom of deposit apart, the same payment moved it by 0 to 2.4.
const TAIL_ATOM_DRIFT: u128 = 3;

fn funding_tail_market(vaults: u8, above: bool) -> Market {
    funding_market_with_shape(vaults, above, curve_parameters(Shape::TailFloor))
}

fn funding_market_with_shape(vaults: u8, above: bool, shape: ConcentratedCurveParameters) -> Market {
    let mut market = seeded_market(PAIRS[1], 1_000_000.0, Shape::TailFloor).unwrap();
    if market.config.amm.concentrated_curve_parameters().unwrap() != shape {
        market.config.amm.set_concentrated_curve_parameters(shape).unwrap();
        *market.amm = Default::default();
        market.prepare_amm_for_swap(1).unwrap();
    }
    for (mask, asset) in [(1, MarketAsset::Base), (2, MarketAsset::Quote)] {
        if vaults & mask != 0 {
            let backing = reserve_raw(&market, asset) / 20;
            market.deposit_hlp_backing(asset, backing).unwrap();
        }
    }
    let asset = if above { MarketAsset::Quote } else { MarketAsset::Base };
    let outer = 10_000 + shape.core_half_width_bps as u64 + shape.fade_width_bps as u64;
    let target = if above {
        150 * PRICE_SCALE * u128::from(outer) / 10_000 * 110 / 100
    } else {
        150 * PRICE_SCALE * 10_000 / u128::from(outer) * 90 / 100
    };
    let boundaries = curve_boundaries(&market);
    let boundary = if above {
        *boundaries.iter().min_by_key(|point| point.base_reserve).unwrap()
    } else {
        *boundaries.iter().max_by_key(|point| point.base_reserve).unwrap()
    };
    let (boundary_asset, boundary_input) = input_to_reach(&market, boundary).unwrap();
    assert_eq!(boundary_asset, asset);
    // Allow for the temporary fee and the portion filled by either vault.
    let (mut low, mut high) = (1, boundary_input * 4);
    while low < high {
        let amount = low + (high - low) / 2;
        let mut candidate = market.clone();
        swap(&mut candidate, asset, amount, 2).unwrap();
        let price = candidate.current_concentrated_spot_price_e18().unwrap().unwrap();
        if if above { price >= target } else { price <= target } {
            high = amount;
        } else {
            low = amount + 1;
        }
    }
    swap(&mut market, asset, low, 2).unwrap();
    let geometry = market.current_concentrated_curve_geometry().unwrap().unwrap();
    assert_eq!(
        geometry.branch(market.ordinary_curve_point_nad().unwrap()),
        if above {
            crate::transitions::amm::ConcentratedCurveBranch::UpperTail
        } else {
            crate::transitions::amm::ConcentratedCurveBranch::LowerTail
        }
    );
    market.assert_market_invariants().unwrap();
    market
}

#[test]
fn idle_hlp_funding_outside_band_preserves_pricing_inventory() {
    for shape in [
        curve_parameters(Shape::TailFloor),
        ConcentratedCurveParameters {
            peak_amplification_nad: max_amplification(500, 0),
            core_half_width_bps: 500,
            fade_width_bps: 0,
        },
        ConcentratedCurveParameters {
            peak_amplification_nad: max_amplification(5_000, 0),
            core_half_width_bps: 5_000,
            fade_width_bps: 0,
        },
    ] {
        for vaults in [1, 2, 3] {
            for above in [false, true] {
                for hours in [1, 24, 7 * 24, 30 * 24] {
                    let mut market = funding_market_with_shape(vaults, above, shape);
                    let point = market.ordinary_curve_point_nad().unwrap();
                    let cache = market.amm.concentrated_curve_cache;
                    let price = market.current_concentrated_spot_price_e18().unwrap();
                    let reserves = market.curve_reserves_nad().unwrap();
                    let cash = (
                        market.base_side.reserves.cash_reserve,
                        market.quote_side.reserves.cash_reserve,
                    );
                    let debt = (market.debt.base_borrow_index_nad, market.debt.quote_borrow_index_nad);
                    let slot = 2 + hours * crate::constants::MS_PER_DAY / 24 / crate::constants::TARGET_MS_PER_SLOT;
                    market.accrue_interest_to_slot(slot).unwrap();
                    assert_eq!(market.curve_reserves_nad().unwrap(), reserves);
                    assert_eq!(
                        (
                            market.base_side.reserves.cash_reserve,
                            market.quote_side.reserves.cash_reserve
                        ),
                        cash
                    );
                    assert!(market.debt.base_borrow_index_nad > debt.0 || market.debt.quote_borrow_index_nad > debt.1);
                    assert_eq!(
                        market.ordinary_curve_point_nad().unwrap(),
                        point,
                        "vaults={vaults} above={above}"
                    );
                    market.update_at_slot(slot).unwrap();
                    assert_eq!(market.amm.concentrated_curve_cache, cache);
                    assert_eq!(market.current_concentrated_spot_price_e18().unwrap(), price);
                    assert_eq!(market.risk.cached_spot_base_price_e18, price.unwrap());
                    market.assert_market_invariants().unwrap();
                }
            }
        }
    }
}

#[test]
fn both_hlp_vaults_settle_idle_funding_once_without_losing_nav_or_hedges() {
    use crate::transitions::liquidity::{current_hlp_curve_prices, current_hlp_signed_navs_with_prices};
    for above in [false, true] {
        for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = funding_tail_market(3, above);
            let prices = current_hlp_curve_prices(&market).unwrap();
            let price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
            let before_accrual = current_hlp_signed_navs_with_prices(&market, prices).unwrap();
            let slot = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
            market.update_at_slot(slot).unwrap();
            let after_accrual = current_hlp_signed_navs_with_prices(&market, prices).unwrap();
            assert!(after_accrual.0 < before_accrual.0 && after_accrual.1 < before_accrual.1);
            let debts = [
                Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad).unwrap()
                    as u64,
                Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad).unwrap()
                    as u64,
            ];
            let interest = [
                debts[0] - market.base_hlp_vault.debt_principal,
                debts[1] - market.quote_hlp_vault.debt_principal,
            ];
            assert!(interest[0] > 0 && interest[1] > 0);
            let amount = raw_amount(
                if asset_in == MarketAsset::Base { 0.001 } else { 0.15 },
                market.side(asset_in).asset_decimals,
            )
            .unwrap();
            let before = market.clone();
            let mut prepared = SwapRequest {
                current_slot: slot,
                current_unix_timestamp: 0,
                asset_in,
                reserve_credit: amount,
                protocol_fee_bps: 0,
            }
            .prepare(&mut market)
            .unwrap();
            let state = before.integrated_curve_state_nad().unwrap();
            let quote = prepared.quote;
            assert_eq!(quote.start_price_e18, before.risk.cached_spot_base_price_e18);
            let receipt = prepared
                .finalize_state(&mut market, slot, 0, ProtocolAuctionSplit::default())
                .unwrap();
            assert_eq!(receipt.base_rebalance.interest_paid, interest[0]);
            assert_eq!(receipt.quote_rebalance.interest_paid, interest[1]);
            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                // Paid funding stays in reserve cash; only its protocol
                // share leaves cash.
                let protocol = if asset == MarketAsset::Base {
                    receipt.quote_rebalance.protocol_paid
                } else {
                    receipt.base_rebalance.protocol_paid
                };
                let expected = before.side(asset).reserves.cash_reserve as i128
                    + if asset == asset_in {
                        i128::from(quote.fee.reserve_input_credit - quote.fee.retained_surcharge)
                    } else {
                        -(quote.gross_amount_out as i128)
                    }
                    - protocol as i128;
                assert_eq!(market.side(asset).reserves.cash_reserve as i128, expected);
            }
            let after_settlement = current_hlp_signed_navs_with_prices(&market, prices).unwrap();
            let base_atom = atom_nad(&market, MarketAsset::Base);
            let quote_atom = atom_nad(&market, MarketAsset::Quote);
            let base_bound = 4 * (base_atom + Price::amount_for(quote_atom, price, Rounding::Down).unwrap());
            let quote_bound = 4 * (quote_atom + Price::value_at(base_atom, price, Rounding::Down).unwrap());
            assert!(state.base_hlp_equity.abs_diff(after_accrual.0 as u128) <= base_bound);
            assert!(state.quote_hlp_equity.abs_diff(after_accrual.1 as u128) <= quote_bound);
            assert!(
                after_settlement.0.abs_diff(after_accrual.0) <= base_bound,
                "base NAV: before={after_accrual:?} after={after_settlement:?}"
            );
            assert!(
                after_settlement.1.abs_diff(after_accrual.1) <= quote_bound,
                "quote NAV: before={after_accrual:?} after={after_settlement:?}"
            );
            let supply = market.base_side.shares.srlp_supply as u128;
            for (vault, opposite, index) in [
                (
                    &market.base_hlp_vault,
                    MarketAsset::Quote,
                    market.debt.quote_borrow_index_nad,
                ),
                (
                    &market.quote_hlp_vault,
                    MarketAsset::Base,
                    market.debt.base_borrow_index_nad,
                ),
            ] {
                // The vault's claim is its srLP share of LP principal.
                let claim = market.curve_reserve(opposite).unwrap() as u128 * vault.srlp_shares as u128 / supply;
                let debt = Debt::shares_to_debt(vault.debt_shares, index).unwrap();
                // The hedge is whole srLP: it misses the debt by less than one
                // share's claim, and the claim and the debt each floor an atom.
                let share = u128::from(market.curve_reserve(opposite).unwrap()) / supply;
                assert!(claim.abs_diff(debt) <= 1 + share, "claim={claim} debt={debt} share={share}");
            }
            market.assert_market_invariants().unwrap();
            assert!(
                market
                    .current_concentrated_spot_price_e18()
                    .unwrap()
                    .unwrap()
                    .abs_diff(quote.reserve_end_price_e18)
                    <= quote.reserve_end_price_e18.div_ceil(u128::from(NAD))
            );
            let mut next = SwapRequest {
                current_slot: slot,
                current_unix_timestamp: 0,
                asset_in,
                reserve_credit: amount,
                protocol_fee_bps: 0,
            }
            .prepare(&mut market)
            .unwrap();
            // Reconstructing a rounded endpoint can move the price slightly.
            // Bound the discrepancy to one part per billion.
            assert!(
                next.quote
                    .start_price_e18
                    .abs_diff(market.risk.cached_spot_base_price_e18)
                    <= market.risk.cached_spot_base_price_e18.div_ceil(u128::from(NAD))
            );
            let second = next
                .finalize_state(&mut market, slot, 0, ProtocolAuctionSplit::default())
                .unwrap();
            assert!(second.base_rebalance.interest_paid <= 1);
            assert!(second.quote_rebalance.interest_paid <= 1);
        }
    }
}

/// Paid funding keeps the executable price but never prices reserve the
/// pool no longer holds: the point is scaled down its price ray.
#[test]
fn funding_payment_alone_preserves_the_price_within_inventory() {
    use crate::transitions::liquidity::prepare_concentrated_hlp_transition_from_end;
    for vaults in [1, 2, 3] {
        for above in [false, true] {
            let mut market = funding_tail_market(vaults, above);
            let slot = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
            market.update_at_slot(slot).unwrap();
            let point = market.ordinary_curve_point_nad().unwrap();
            let price = market.current_concentrated_spot_price_e18().unwrap();
            let cache = market.amm.concentrated_curve_cache;
            let state = market.integrated_curve_state_nad().unwrap();
            assert_eq!(
                state.reconstructed_curve_point().unwrap().unwrap(),
                point,
                "state vaults={vaults} above={above}"
            );
            let payment = prepare_concentrated_hlp_transition_from_end(&market, state, false, market.current_concentrated_spot_price_e18().unwrap().unwrap(), 0, 0).unwrap();
            let planned = payment.final_ordinary_point_nad(&market).unwrap();
            assert!(
                planned.base_reserve <= point.base_reserve && planned.quote_reserve <= point.quote_reserve,
                "plan vaults={vaults} above={above}"
            );
            let (base, quote) = payment.consume(&mut market, crate::transitions::ProtocolCash::Required).unwrap();
            assert!(base.interest_paid > 0 || quote.interest_paid > 0);
            // Installing the plan can move the inventory by a few atoms, which
            // rescales the point along the same ray (same spot).
            let priced = market.ordinary_curve_point_nad().unwrap();
            let cross = |a: crate::transitions::amm::ConcentratedCurvePoint, b: crate::transitions::amm::ConcentratedCurvePoint| {
                crate::math::mul_div_u128(a.base_reserve, b.quote_reserve, 1 << 40).unwrap()
            };
            let (left, right) = (cross(priced, planned), cross(planned, priced));
            assert!(left.abs_diff(right) <= left / 1_000_000_000 + 1, "vaults={vaults} above={above}");
            assert!(priced.base_reserve.abs_diff(planned.base_reserve) <= planned.base_reserve / 1_000_000_000 + 1);
            let inventory = market.ordinary_inventory_point_nad().unwrap();
            assert!(priced.base_reserve <= inventory.base_reserve && priced.quote_reserve <= inventory.quote_reserve);
            assert!(market.amm.hlp_funding_base_pricing_offset_nad <= 0);
            assert!(market.amm.hlp_funding_quote_pricing_offset_nad <= 0);
            assert_ne!(market.amm.concentrated_curve_cache, Default::default());
            let _ = cache;
            // The payment instruction rebuilds the curve through the point.
            market.finalize_amm_transition_and_observe_risk(slot).unwrap();
            let after = market.current_concentrated_spot_price_e18().unwrap().unwrap();
            let before = price.unwrap();
            assert!(after.abs_diff(before) <= before / 1_000_000_000 * TAIL_ATOM_DRIFT + 2 * u128::from(NAD), "vaults={vaults} above={above}: {before} -> {after}");
            market.update_at_slot(slot).unwrap();
            assert!(market.risk.cached_spot_base_price_e18.abs_diff(before) <= before / 1_000_000_000 * TAIL_ATOM_DRIFT + 2 * u128::from(NAD));
            market.assert_market_invariants().unwrap();
        }
    }
}

#[test]
fn funding_payment_on_partial_and_full_hlp_exit_keeps_pricing_principal() {
    for above in [false, true] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = funding_tail_market(3, above);
            let slot = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
            market.update_at_slot(slot).unwrap();
            let point = market.ordinary_curve_point_nad().unwrap();
            let price = market.current_concentrated_spot_price_e18().unwrap();
            let supply = if target == MarketAsset::Base {
                market.base_hlp_vault.hlp_supply
            } else {
                market.quote_hlp_vault.hlp_supply
            };
            for amount in [supply / 2, supply - supply / 2] {
                let receipt = market.withdraw_single_sided(target, amount).unwrap();
                assert!(receipt.interest_paid > 0);
                let priced = market.ordinary_curve_point_nad().unwrap();
                let inventory = market.ordinary_inventory_point_nad().unwrap();
                assert!(priced.base_reserve <= point.base_reserve && priced.quote_reserve <= point.quote_reserve);
                assert!(priced.base_reserve <= inventory.base_reserve && priced.quote_reserve <= inventory.quote_reserve);
                market.finalize_amm_transition_and_observe_risk(slot).unwrap();
                let after = market.current_concentrated_spot_price_e18().unwrap().unwrap();
                let before = price.unwrap();
                assert!(after.abs_diff(before) <= before / 1_000_000_000 * TAIL_ATOM_DRIFT + 2 * u128::from(NAD), "{before} -> {after}");
                market.assert_market_invariants().unwrap();
            }
        }
    }
}

/// An exit that pays funding keeps the priced point, which can scale it down
/// after the curve was last fitted (0.004% here after 30 days; 0.53% for half
/// of a 10% vault after 180 days at 20%). Risk observes the refit curve: right
/// after the exit the observed depth equals a fresh fit of the final state,
/// not the depth before the payment.
#[test]
fn a_funded_hlp_exit_observes_the_refit_depth() {
    let mut stale_rows = 0;
    for above in [false, true] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = funding_tail_market(3, above);
            let slot = 2 + 30 * crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
            market.update_at_slot(slot).unwrap();
            let depth_before = market.risk.observed_curve_depth_nad;
            let supply = if target == MarketAsset::Base {
                market.base_hlp_vault.hlp_supply
            } else {
                market.quote_hlp_vault.hlp_supply
            };
            let receipt = market.withdraw_single_sided(target, supply / 2).unwrap();
            assert!(receipt.interest_paid > 0);
            let mut fresh = market.clone();
            fresh.checkpoint_amm_neutral_inventory_raw(slot, None).unwrap();
            fresh.refresh_risk_at_slot(slot).unwrap();
            let row = format!("above={above} {target:?}");
            assert_eq!(market.risk.observed_curve_depth_nad, fresh.risk.observed_curve_depth_nad, "{row}");
            if fresh.risk.observed_curve_depth_nad != depth_before {
                stale_rows += 1;
            }
        }
    }
    // The payment moves the fitted depth in these rows, so a stale fit
    // would differ from the fresh one.
    assert!(stale_rows >= 2, "too few rows where the payment moves the depth: {stale_rows}");
}

#[test]
fn paid_funding_separation_survives_lp_round_trips_and_both_vault_closures() {
    use crate::transitions::liquidity::prepare_concentrated_hlp_transition_from_end;
    for above in [false, true] {
        for close_vaults in [false, true] {
            let mut market = funding_tail_market(3, above);
            let slot = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
            market.update_at_slot(slot).unwrap();
            let state = market.integrated_curve_state_nad().unwrap();
            prepare_concentrated_hlp_transition_from_end(&market, state, false, market.current_concentrated_spot_price_e18().unwrap().unwrap(), 0, 0)
                .unwrap()
                .consume(&mut market, crate::transitions::ProtocolCash::Required)
                .unwrap();
            market.finalize_amm_transition_and_observe_risk(slot).unwrap();
            if close_vaults {
                for target in [MarketAsset::Base, MarketAsset::Quote] {
                    let supply = if target == MarketAsset::Base {
                        market.base_hlp_vault.hlp_supply
                    } else {
                        market.quote_hlp_vault.hlp_supply
                    };
                    market.withdraw_single_sided(target, supply).unwrap();
                    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
                }
                assert!(!market.has_active_hlp());
            }
            let before = market.ordinary_curve_point_nad().unwrap();
            let hlp_shares = market.base_hlp_vault.srlp_shares + market.quote_hlp_vault.srlp_shares;
            let supply = market.base_side.shares.srlp_supply - hlp_shares;
            let raw = [
                market.curve_reserve(MarketAsset::Base).unwrap(),
                market.curve_reserve(MarketAsset::Quote).unwrap(),
            ];
            // Ordinary minting retains the existing atom-rounded hLP hedge.
            // Bound both its target atom and the converted opposite atom.
            let reserves = market.curve_reserves_nad().unwrap();
            let bounds = [
                2 * (atom_nad(&market, MarketAsset::Base)
                    + atom_nad(&market, MarketAsset::Quote) * reserves.base / reserves.quote),
                2 * (atom_nad(&market, MarketAsset::Quote)
                    + atom_nad(&market, MarketAsset::Base) * reserves.quote / reserves.base),
            ];
            let added = market.add_liquidity(raw[0] / 10, raw[1] / 10).unwrap();
            let enlarged = market.ordinary_curve_point_nad().unwrap();
            for (old, new, bound) in [
                (before.base_reserve, enlarged.base_reserve, bounds[0]),
                (before.quote_reserve, enlarged.quote_reserve, bounds[1]),
            ] {
                let expected =
                    crate::math::mul_div_u128(old, u128::from(added.srlp_supply - hlp_shares), u128::from(supply))
                        .unwrap();
                assert!(
                    new.abs_diff(expected) <= bound,
                    "above={above} closed={close_vaults} old={old} new={new} expected={expected} bound={bound}"
                );
            }
            market.finalize_amm_transition_and_observe_risk(slot).unwrap();
            let removed = market.remove_liquidity(added.srlp_amount).unwrap();
            market.finalize_amm_transition_and_observe_risk(slot).unwrap();
            assert!(removed.base_amount_out <= added.base_reserve_credit);
            assert!(removed.quote_amount_out <= added.quote_reserve_credit);
            let after = market.ordinary_curve_point_nad().unwrap();
            assert!(after.base_reserve.abs_diff(before.base_reserve) <= bounds[0]);
            assert!(after.quote_reserve.abs_diff(before.quote_reserve) <= bounds[1]);
            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                let amount = raw_amount(
                    if asset == MarketAsset::Base { 1.0 } else { 150.0 },
                    market.side(asset).asset_decimals,
                )
                .unwrap();
                for _ in 0..3 {
                    let output = swap(&mut market, asset, amount, slot).unwrap();
                    let returned = swap(&mut market, asset.opposite(), output, slot).unwrap();
                    assert!(returned <= amount, "funding round trip: {returned} > {amount}");
                    market.assert_market_invariants().unwrap();
                }
            }
        }
    }
}

#[test]
fn announced_ramp_survives_last_lp_exit_and_reinitialization() {
    let mut market = seeded_market(PAIRS[1], 1_000_000.0, Shape::Moderate).unwrap();
    market.config.swap_fee_bps = MIN_CONCENTRATED_SWAP_FEE_BPS;
    market
        .execute_parameter_updates(
            &[MarketParameterUpdate::Concentration {
                peak_amplification_nad: 200 * NAD,
                core_half_width_bps: 25,
                fade_width_bps: 50,
                ramp_duration_slots: MIN_CONCENTRATION_RAMP_SLOTS,
            }],
            2,
        )
        .unwrap();
    let ramp = market.amm.concentration_ramp;
    let receipt = market
        .remove_liquidity(market.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY)
        .unwrap();
    market.finalize_amm_transition_and_observe_risk(3).unwrap();
    assert!(!market.amm.initialized);
    market
        .add_liquidity(receipt.base_amount_out, receipt.quote_amount_out)
        .unwrap();
    market.ensure_amm_initialized(4).unwrap();
    assert_eq!(market.amm.concentration_ramp, ramp);
    market.complete_concentration_ramp(ramp.end_slot);
    assert_eq!(market.config.amm.concentrated_curve_parameters().unwrap(), ramp.target);
    assert!(!market.amm.concentration_ramp.active);
}

#[test]
fn concentration_ramp_intermediate_shapes_retain_the_required_tail() {
    use crate::state::ConcentrationRamp;
    let wide = ConcentratedCurveParameters {
        peak_amplification_nad: max_amplification(2_500, 2_500),
        core_half_width_bps: 2_500,
        fade_width_bps: 2_500,
    };
    let narrow = ConcentratedCurveParameters {
        peak_amplification_nad: max_amplification(250, 250),
        core_half_width_bps: 250,
        fade_width_bps: 250,
    };
    let target = ConcentratedCurveParameters {
        peak_amplification_nad: 200 * NAD,
        core_half_width_bps: 25,
        fade_width_bps: 50,
    };
    for (start, target) in [
        (wide, narrow),
        (narrow, wide),
        (curve_parameters(Shape::Moderate), target),
    ] {
        ConcentrationRamp::validate_target(start, target, MIN_CONCENTRATION_RAMP_SLOTS).unwrap();
        let ramp = ConcentrationRamp {
            active: true,
            start,
            target,
            start_slot: 1,
            end_slot: 1 + MIN_CONCENTRATION_RAMP_SLOTS,
            last_attempt_slot: 0,
        };
        assert_eq!(ramp.candidate(1).unwrap(), start);
        for step in 1..1_000 {
            let shape = ramp.candidate(1 + MIN_CONCENTRATION_RAMP_SLOTS * step / 1_000).unwrap();
            shape.validate(MAX_AMM_AMPLIFICATION_NAD).unwrap();
            assert!(shape.liquidity_shares_nad().unwrap().0 >= crate::state::MIN_AMM_TAIL_SHARE_NAD as u128);
        }
        assert_eq!(ramp.candidate(ramp.end_slot).unwrap(), target);
    }
}

#[test]
fn concentration_ramps_complete_off_center_with_both_hlp_vaults() {
    for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = seeded_market(PAIRS[1], 1_000_000.0, Shape::Moderate).unwrap();
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let backing = reserve_raw(&market, asset) / 20;
            market.deposit_hlp_backing(asset, backing).unwrap();
        }
        let amount = reserve_raw(&market, asset_in) / 1_000;
        swap(&mut market, asset_in, amount, 2).unwrap();
        let center = market.amm.center_price_e18;
        let target = ConcentratedCurveParameters {
            peak_amplification_nad: 200 * NAD,
            core_half_width_bps: 25,
            fade_width_bps: 50,
        };
        market.config.swap_fee_bps = MIN_CONCENTRATED_SWAP_FEE_BPS;
        market
            .execute_parameter_updates(
                &[MarketParameterUpdate::Concentration {
                    peak_amplification_nad: target.peak_amplification_nad,
                    core_half_width_bps: target.core_half_width_bps,
                    fade_width_bps: target.fade_width_bps,
                    ramp_duration_slots: MIN_CONCENTRATION_RAMP_SLOTS,
                }],
                3,
            )
            .unwrap();
        let before = market.clone();
        // Attempts one full step apart apply exactly one bounded step each.
        let mut slot = 3;
        while market.amm.concentration_ramp.active {
            slot += MAX_CONCENTRATION_RAMP_STEP_SLOTS;
            assert!(
                market.advance_concentration_ramp(slot).unwrap(),
                "asset={asset_in:?} slot={slot}"
            );
            assert_eq!(market.amm.center_price_e18, center);
            assert_eq!(
                market.base_side.reserves.try_to_vec().unwrap(),
                before.base_side.reserves.try_to_vec().unwrap()
            );
            assert_eq!(
                market.quote_side.reserves.try_to_vec().unwrap(),
                before.quote_side.reserves.try_to_vec().unwrap()
            );
            assert_eq!(market.base_hlp_vault.debt_shares, before.base_hlp_vault.debt_shares);
            assert_eq!(market.quote_hlp_vault.debt_shares, before.quote_hlp_vault.debt_shares);
            market.assert_market_invariants().unwrap();
        }
        assert_eq!(market.config.amm.concentrated_curve_parameters().unwrap(), target);
        assert!(!market.amm.concentration_ramp.active);
    }
}

#[test]
fn frozen_hlp_funding_remains_a_liability_without_moving_pricing_inventory() {
    use crate::transitions::liquidity::{current_hlp_curve_prices, current_hlp_signed_navs_with_prices};
    for above in [false, true] {
        let mut market = funding_tail_market(3, above);
        let point = market.ordinary_curve_point_nad().unwrap();
        let cache = market.amm.concentrated_curve_cache;
        market.debt.base_borrow_index_nad *= 100;
        market.debt.quote_borrow_index_nad *= 100;
        market.recognize_interest(MarketAsset::Base).unwrap();
        market.recognize_interest(MarketAsset::Quote).unwrap();
        let liabilities = (market.base_hlp_vault.debt_shares, market.quote_hlp_vault.debt_shares);
        let nav = current_hlp_signed_navs_with_prices(&market, current_hlp_curve_prices(&market).unwrap()).unwrap();
        market.freeze_negative_hlp_vaults().unwrap();
        assert_eq!(market.hlp_frozen(MarketAsset::Base), nav.0 < 0);
        assert_eq!(market.hlp_frozen(MarketAsset::Quote), nav.1 < 0);
        assert_ne!(market.amm.frozen_hlp_mask, 0);
        assert_eq!(market.ordinary_curve_point_nad().unwrap(), point);
        assert_eq!(market.amm.concentrated_curve_cache, cache);
        assert_eq!(
            (market.base_hlp_vault.debt_shares, market.quote_hlp_vault.debt_shares),
            liabilities
        );
        market.debt.base_borrow_index_nad *= 2;
        market.debt.quote_borrow_index_nad *= 2;
        market.recognize_interest(MarketAsset::Base).unwrap();
        market.recognize_interest(MarketAsset::Quote).unwrap();
        assert_eq!(market.ordinary_curve_point_nad().unwrap(), point);
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn cash_constrained_both_hlp_vaults_pay_funding_and_keep_nav() {
    use crate::transitions::liquidity::{current_hlp_curve_prices, current_hlp_signed_navs_with_prices};
    for above in [false, true] {
        let mut market = funding_tail_market(3, above);
        // Seed outstanding performing public loans to isolate the settlement
        // cash constraint. This fixture does not assert borrowing admission.
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let retained_cash = 10_u64.pow(market.side(asset).asset_decimals.into());
            let borrowed = market.side(asset).reserves.cash_reserve - retained_cash;
            let shares = Debt::debt_to_shares(borrowed, market.debt.borrow_index(asset)).unwrap();
            let actual = Debt::shares_to_debt(shares, market.debt.borrow_index(asset)).unwrap();
            market.side_mut(asset).reserves.cash_reserve = retained_cash;
            market.side_mut(asset).reserves.live_reserve += actual - borrowed as u128;
            if asset == MarketAsset::Base {
                market.debt.fixed_base_shares = shares;
                market.debt.fixed_base_principal = borrowed;
            } else {
                market.debt.fixed_quote_shares = shares;
                market.debt.fixed_quote_principal = borrowed;
            }
        }
        let slot = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
        market.update_at_slot(slot).unwrap();
        let prices = current_hlp_curve_prices(&market).unwrap();
        let nav = current_hlp_signed_navs_with_prices(&market, prices).unwrap();
        let carry_before = [
            Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad).unwrap()
                - market.base_hlp_vault.debt_principal as u128,
            Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad).unwrap()
                - market.quote_hlp_vault.debt_principal as u128,
        ];
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Quote,
            reserve_credit: 150_000,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market)
        .unwrap();
        let before = market.clone();
        let quote = prepared.quote;
        let receipt = prepared
            .finalize_state(&mut market, slot, 0, ProtocolAuctionSplit::default())
            .unwrap();
        // A funding payment needs only its protocol share in cash, so the
        // little cash left still settles both vaults' funding in full.
        assert!(u128::from(receipt.base_rebalance.interest_paid).abs_diff(carry_before[0]) <= 1);
        assert!(u128::from(receipt.quote_rebalance.interest_paid).abs_diff(carry_before[1]) <= 1);
        assert_eq!(
            market.base_side.reserves.cash_reserve,
            before.base_side.reserves.cash_reserve - quote.gross_amount_out - receipt.quote_rebalance.protocol_paid
        );
        assert_eq!(
            market.quote_side.reserves.cash_reserve,
            before.quote_side.reserves.cash_reserve + quote.fee.reserve_input_credit - quote.fee.retained_surcharge
                - receipt.base_rebalance.protocol_paid
        );
        for (i, vault, opposite, index) in [
            (
                0,
                &market.base_hlp_vault,
                MarketAsset::Quote,
                market.debt.quote_borrow_index_nad,
            ),
            (
                1,
                &market.quote_hlp_vault,
                MarketAsset::Base,
                market.debt.base_borrow_index_nad,
            ),
        ] {
            let debt = Debt::shares_to_debt(vault.debt_shares, index).unwrap();
            let carry = debt - vault.debt_principal as u128;
            assert!(carry <= 1 && carry_before[i] > 0);
            // The vault's claim is its srLP share of the curve reserve; its
            // public interest was credited to its holders at accrual.
            let reserve = market.curve_reserve(opposite).unwrap() as u128;
            let claim = reserve * vault.srlp_shares as u128 / market.base_side.shares.srlp_supply as u128;
            assert!(
                claim.abs_diff(debt - carry) <= 1,
                "vault={i} claim={claim} debt={debt} carry={carry} principal={}",
                vault.debt_principal
            );
        }
        let after = current_hlp_signed_navs_with_prices(&market, prices).unwrap();
        let price = before.current_concentrated_spot_price_e18().unwrap().unwrap();
        let base_bound = 4
            * (atom_nad(&market, MarketAsset::Base)
                + Price::amount_for(atom_nad(&market, MarketAsset::Quote), price, Rounding::Down).unwrap());
        let quote_bound = 4
            * (atom_nad(&market, MarketAsset::Quote)
                + Price::value_at(atom_nad(&market, MarketAsset::Base), price, Rounding::Down).unwrap());
        assert!(after.0.abs_diff(nav.0) <= base_bound, "base: {nav:?} -> {after:?}");
        assert!(after.1.abs_diff(nav.1) <= quote_bound, "quote: {nav:?} -> {after:?}");
        market.assert_market_invariants().unwrap();
        let returned = swap(&mut market, MarketAsset::Base, quote.amount_out, slot).unwrap();
        assert!(returned <= 150_000, "paid-funding round trip returned {returned}");
        for _ in 0..2 {
            let bought = swap(&mut market, MarketAsset::Quote, 150_000, slot).unwrap();
            let returned = swap(&mut market, MarketAsset::Base, bought, slot).unwrap();
            assert!(
                returned <= 150_000,
                "repeated paid-funding round trip returned {returned}"
            );
            market.assert_market_invariants().unwrap();
        }
    }
}

#[test]
fn retained_surcharge_entry_pricing_holds_with_paid_funding_offsets() {
    use crate::transitions::liquidity::prepare_concentrated_hlp_transition_from_end;
    for above in [false, true] {
        let mut market = funding_tail_market(3, above);
        let slot = 2 + crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
        market.update_at_slot(slot).unwrap();
        // Paid funding moves the pricing offsets off zero without moving the point.
        let state = market.integrated_curve_state_nad().unwrap();
        let payment = prepare_concentrated_hlp_transition_from_end(&market, state, false, market.current_concentrated_spot_price_e18().unwrap().unwrap(), 0, 0).unwrap();
        payment.consume(&mut market, crate::transitions::ProtocolCash::Required).unwrap();
        assert_ne!(
            (market.amm.hlp_funding_base_pricing_offset_nad, market.amm.hlp_funding_quote_pricing_offset_nad),
            (0, 0),
            "above={above}"
        );
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let bucket = market.curve_reserve(asset).unwrap() / 100;
            market.credit_protected_recenter_reserve(asset, bucket).unwrap();
        }
        let price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        let value = |market: &Market, base: u64, quote: u64| {
            Price::value_at(
                market.normalize_amount(u128::from(base), market.base_side.asset_decimals).unwrap(),
                price,
                Rounding::Down,
            )
            .unwrap()
                + market.normalize_amount(u128::from(quote), market.quote_side.asset_decimals).unwrap()
        };
        // Holders of record own the curve reserves and the undeployed bucket.
        let per_share = |market: &Market| {
            let base = market.curve_reserve(MarketAsset::Base).unwrap() + market.base_side.reserves.protected_recenter_reserve;
            let quote = market.curve_reserve(MarketAsset::Quote).unwrap() + market.quote_side.reserves.protected_recenter_reserve;
            value(market, base, quote) * NAD as u128 / u128::from(market.base_side.shares.srlp_supply)
        };
        let (base_in, quote_in) = (market.curve_reserve(MarketAsset::Base).unwrap(), market.curve_reserve(MarketAsset::Quote).unwrap());

        // An entry and an immediate exit around a bucket cannot gain.
        let mut round_trip = market.clone();
        let entry = round_trip.add_liquidity_with_prefix(base_in, quote_in).unwrap();
        let exit = round_trip.remove_liquidity_with_prefix(entry.srlp_amount).unwrap();
        let paid = value(&round_trip, entry.base_reserve_credit, entry.quote_reserve_credit);
        let received = value(&round_trip, exit.base_amount_out, exit.quote_amount_out);
        assert!(received <= paid, "above={above} paid={paid} received={received}");

        // An entry ahead of the deployment pays for its slice of the bucket,
        // so it does not dilute the holders of record.
        let before = per_share(&market);
        market.add_liquidity(base_in, quote_in).unwrap();
        market.finalize_amm_transition_and_observe_risk(slot).unwrap();
        let after = per_share(&market);
        assert!(after >= before, "above={above} before={before} after={after}");
        assert!(after - before <= before / 1_000_000_000 + 4, "above={above} before={before} after={after}");
        market.assert_market_invariants().unwrap();
    }
}

fn swap_booking_funding(market: &mut Market, asset_in: MarketAsset, reserve_credit: u64, slot: u64) -> Result<(u64, u64, u64)> {
    let mut prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit,
        protocol_fee_bps: 0,
    }
    .prepare(market)?;
    let finalized = prepared.finalize_state(market, slot, 0, ProtocolAuctionSplit::default())?;
    // Paid funding stays in reserve cash; the instruction books its protocol share.
    market.book_protocol_interest(ProtocolAuctionSplit::default())?;
    Ok((prepared.quote.amount_out, finalized.base_rebalance.interest_paid, finalized.quote_rebalance.interest_paid))
}

/// Sell base in doubling chunks until even the smallest chunk reverts, then
/// return the spot price relative to the curve center.
fn sell_base_until_exhausted(market: &mut Market, slot: u64) -> f64 {
    let mut chunk = reserve_raw(market, MarketAsset::Base) / 20 + 1_000;
    let mut sells = 0;
    while chunk >= 1_000 && sells < 300 {
        let mut candidate = market.clone();
        if swap_booking_funding(&mut candidate, MarketAsset::Base, chunk, slot).is_ok() {
            *market = candidate;
            sells += 1;
            chunk = chunk.saturating_mul(2).min(u64::MAX / 4);
        } else {
            chunk /= 2;
        }
    }
    market.current_concentrated_spot_price_e18().unwrap().unwrap() as f64 / market.amm.center_price_e18 as f64
}

/// Paid hLP funding is a real reserve change. The curve never prices quote
/// the pool no longer holds, so repeated funding payments cannot leave a
/// price floor below which base sells revert, even on a narrow band.
#[test]
fn paid_funding_never_sets_a_sell_floor() {
    let slots_per_day = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    for (label, shape) in [
        ("band5", ConcentratedCurveParameters {
            peak_amplification_nad: max_amplification(500, 0),
            core_half_width_bps: 500,
            fade_width_bps: 0,
        }),
        ("tailfloor", curve_parameters(Shape::TailFloor)),
    ] {
        let mut control = funding_market_with_shape(1, true, shape);
        let control_floor = sell_base_until_exhausted(&mut control, 2);
        for days in [1_u64, 7] {
            let mut market = funding_market_with_shape(1, true, shape);
            let mut slot = 2;
            let mut paid_total = 0_u64;
            for _ in 0..days {
                slot += slots_per_day;
                market.update_at_slot(slot).unwrap();
                let before = market.current_concentrated_spot_price_e18().unwrap().unwrap();
                let (_, paid, _) = swap_booking_funding(&mut market, MarketAsset::Quote, 1_000, slot).unwrap();
                paid_total += paid;
                // The cached curve always matches actual reserves.
                let after = market.current_concentrated_spot_price_e18().unwrap().unwrap();
                assert!(after.abs_diff(before) <= before / 100, "{label} days={days}: {before} -> {after}");
                market.assert_market_invariants().unwrap();
            }
            assert!(paid_total > 0);
            let floor = sell_base_until_exhausted(&mut market, slot);
            assert!(
                floor <= control_floor * 1.5 + 0.001,
                "{label} days={days}: floor {floor} vs control {control_floor}"
            );
        }
    }
}

/// A swap pays all hLP funding due. The shared borrow index keeps growing
/// exactly as it would without the payment.
#[test]
fn funding_payment_does_not_stall_the_shared_index() {
    let slots_per_day = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    for markup in [0_u16, 2_000] {
        let mut market = funding_tail_market(1, true);
        market.protocol_interest_markup_bps = markup;
        let i0 = market.debt.quote_borrow_index_nad;
        let mut control = market.clone();
        let d1 = 2 + slots_per_day;
        market.update_at_slot(d1).unwrap();
        let credited = market.quote_side.fees.ledger.credited;
        let (_, paid, _) = swap_booking_funding(&mut market, MarketAsset::Quote, 1_000, d1).unwrap();
        assert!(paid > 0);
        // Paying funding leaves holders' credit in place; only the
        // protocol's share leaves cash.
        assert_eq!(market.quote_side.fees.ledger.credited, credited);
        assert_eq!(market.quote_side.fees.ledger.funding_recognized, 0);
        let i1 = market.debt.quote_borrow_index_nad;
        let d2 = d1 + slots_per_day;
        market.update_at_slot(d2).unwrap();
        control.update_at_slot(d1).unwrap();
        let c1 = control.debt.quote_borrow_index_nad;
        control.update_at_slot(d2).unwrap();
        let c2 = control.debt.quote_borrow_index_nad;
        assert!(c1 > i0);
        assert_eq!(market.debt.quote_borrow_index_nad - i1, c2 - c1);
        assert!(market.quote_side.fees.ledger.funding_recognized > 0);
        market.assert_market_invariants().unwrap();
    }
}

/// A loss can leave less inventory on an axis than its unpriced funding
/// remainder. Only then does the loss rebase cut the remainder (to half the
/// inventory) instead of failing to price the curve; a large but still
/// smaller remainder is left alone so spot does not jump.
#[test]
fn loss_rebase_bounds_only_an_unpriceable_funding_remainder() {
    let mut market = funding_tail_market(1, true);
    let inventory = market.ordinary_inventory_point_nad().unwrap();
    let signed = |value: u128| i128::try_from(value).unwrap();
    let large = -signed(inventory.base_reserve - inventory.base_reserve / 10);
    market.amm.hlp_funding_base_pricing_offset_nad = large;
    market.amm.hlp_funding_quote_pricing_offset_nad = -1;
    market.bound_unpriced_funding_inventory().unwrap();
    assert_eq!(market.amm.hlp_funding_base_pricing_offset_nad, large);
    assert_eq!(market.amm.hlp_funding_quote_pricing_offset_nad, -1);
    market.amm.hlp_funding_base_pricing_offset_nad = -signed(inventory.base_reserve) - 5;
    market.bound_unpriced_funding_inventory().unwrap();
    assert_eq!(market.amm.hlp_funding_base_pricing_offset_nad, -signed(inventory.base_reserve / 2));
    assert_eq!(market.amm.hlp_funding_quote_pricing_offset_nad, -1);
    let priced = market.ordinary_curve_point_nad().unwrap();
    assert!(priced.base_reserve >= inventory.base_reserve / 2);
}

fn bind_oracle_curve(market: &mut Market, lambda: u16, reference: u128) {
    market.oracle.policy = crate::state::OraclePolicy {
        lambda_bps: lambda,
        adjustment_cap_nad: 2 * NAD,
        ..crate::state::OraclePolicy::default()
    };
    market.oracle.runtime = crate::state::RuntimePricing::bind(
        market.oracle.policy,
        crate::state::OracleObservation { price_e18: reference, ..crate::state::OracleObservation::default() },
    );
    market.checkpoint_oracle_risk_depth(false).unwrap();
}

fn prepay_funding(market: &mut Market, slot: u64) -> u64 {
    use crate::transitions::liquidity::prepare_concentrated_hlp_transition_from_end;
    let state = market.integrated_curve_state_nad().unwrap();
    let plan = prepare_concentrated_hlp_transition_from_end(market, state, false, market.current_concentrated_spot_price_e18().unwrap().unwrap(), 0, 0).unwrap();
    let (base, quote) = plan.consume(market, crate::transitions::ProtocolCash::Required).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    base.interest_paid + quote.interest_paid
}

/// On an oracle curve, a swap that also settles accrued hLP funding is priced
/// exactly as if the funding had been paid beforehand: the trader never pays
/// for the depth the payment removes, and small swaps still execute.
#[test]
fn oracle_swap_paying_funding_matches_a_prepaid_market() {
    let slots_per_day = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    for shape in [Shape::Cpmm, Shape::Moderate, Shape::TailFloor] {
        for lambda in [2_500_u16, 5_000] {
            for days in [1_u64, 7] {
                let mut market = seeded_market(PAIRS[1], 1_000_000.0, shape).unwrap();
                let deposit = reserve_raw(&market, MarketAsset::Base) / 20;
                market.deposit_single_sided(MarketAsset::Base, deposit, 1).unwrap();
                let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
                bind_oracle_curve(&mut market, lambda, spot);
                let slot = 2 + days * slots_per_day;
                market.update_at_slot(slot).unwrap();
                let mut prepaid = market.clone();
                assert!(prepay_funding(&mut prepaid, slot) > 0);
                for (asset_in, amount) in [(MarketAsset::Quote, 5_000_001_u64), (MarketAsset::Quote, 500_000_001), (MarketAsset::Base, 20_000_001)] {
                    let label = format!("{shape:?} lambda={lambda} days={days} {asset_in:?} {amount}");
                    let (in_swap, paid, _) = swap_booking_funding(&mut market.clone(), asset_in, amount, slot)
                        .unwrap_or_else(|e| panic!("{label}: {e:?}"));
                    assert!(paid > 0, "{label}");
                    let (expected, _, _) = swap_booking_funding(&mut prepaid.clone(), asset_in, amount, slot).unwrap();
                    assert!(in_swap.abs_diff(expected) <= expected / 10_000 + 2, "{label}: {in_swap} vs {expected}");
                }
                for collateral in [10_000_000_u64, 1_000_000_000] {
                    let accrued = market.leverage_swap_output_at_time(MarketAsset::Base, collateral, slot, 0).unwrap();
                    let settled = prepaid.leverage_swap_output_at_time(MarketAsset::Base, collateral, slot, 0).unwrap();
                    assert!(accrued.abs_diff(settled) <= settled / 10_000 + 2, "{shape:?} {lambda} {days} {collateral}: {accrued} vs {settled}");
                }
            }
        }
    }
}

/// A loss checkpoint with no loss leaves spot where it was, even when trading
/// has left the priced coordinate smaller than the unpriced funding remainder.
#[test]
fn zero_loss_checkpoint_never_moves_spot_through_the_funding_remainder() {
    let slots_per_day = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    let mut market = funding_market_with_shape(1, true, curve_parameters(Shape::TailFloor));
    let mut slot = 2;
    for _ in 0..30 {
        slot += slots_per_day;
        market.update_at_slot(slot).unwrap();
        swap_booking_funding(&mut market, MarketAsset::Quote, 1_000, slot).unwrap();
    }
    let mut largest = 0.0_f64;
    for push in [0_u64, 5, 10, 20] {
        let mut market = market.clone();
        if push > 0 {
            let amount = reserve_raw(&market, MarketAsset::Quote) / 100 * push;
            swap_booking_funding(&mut market, MarketAsset::Quote, amount, slot).unwrap();
        }
        let inventory = market.ordinary_inventory_point_nad().unwrap();
        let priced = market.ordinary_curve_point_nad().unwrap();
        largest = largest.max((inventory.base_reserve - priced.base_reserve) as f64 / inventory.base_reserve as f64);
        let before = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        let point = market.pricing_point_before_loss().unwrap();
        market.finalize_amm_socialized_loss_and_observe_risk(slot, point).unwrap();
        let after = market.current_concentrated_spot_price_e18().unwrap().unwrap();
        assert!(after.abs_diff(before) <= before / 1_000_000_000 + 2 * u128::from(NAD), "push={push}: {before} -> {after}");
    }
    // The scenario does reach a remainder above half the base inventory.
    assert!(largest > 0.5, "largest unpriced share {largest}");
}


/// A loss on the axis that carries the unpriced remainder never moves spot.
/// The remainder takes the loss first; the priced point shrinks along its
/// price ray only once the inventory no longer covers it (losses never move
/// the price, Omnipair v1).
#[test]
fn a_loss_on_the_remainder_axis_keeps_the_price() {
    let slots_per_day = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    let mut market = funding_market_with_shape(1, true, curve_parameters(Shape::TailFloor));
    let mut slot = 2;
    for _ in 0..90 {
        slot += slots_per_day;
        market.update_at_slot(slot).unwrap();
        swap_booking_funding(&mut market, MarketAsset::Quote, 1_000, slot).unwrap();
    }
    let inventory = market.ordinary_inventory_point_nad().unwrap();
    let priced = market.ordinary_curve_point_nad().unwrap();
    assert!((inventory.base_reserve - priced.base_reserve) * 2 > inventory.base_reserve);
    let base_atom_nad = market.normalize_amount(1, market.base_side.asset_decimals).unwrap();
    let remainder = inventory.base_reserve - priced.base_reserve;
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    for loss_nad in [
        priced.base_reserve / 10,
        priced.base_reserve * 99 / 100,
        remainder + priced.base_reserve / 10,
        remainder + priced.base_reserve / 2,
    ] {
        let loss = u64::try_from(loss_nad / base_atom_nad).unwrap();
        let mut with_loss = market.clone();
        let point = with_loss.pricing_point_before_loss().unwrap();
        with_loss.base_side.debit_reserve(loss, true).unwrap();
        with_loss.finalize_amm_socialized_loss_and_observe_risk(slot, point).unwrap();
        let after = with_loss.current_concentrated_spot_price_e18().unwrap().unwrap();
        assert!(after.abs_diff(spot) <= spot / 1_000_000_000 + 2 * u128::from(NAD), "loss {loss_nad}: {spot} -> {after}");
        let kept = with_loss.ordinary_curve_point_nad().unwrap();
        let inventory_after = with_loss.ordinary_inventory_point_nad().unwrap();
        if loss_nad <= remainder {
            // The remainder takes the whole loss: the priced point is unchanged.
            assert_eq!(kept, priced, "loss {loss_nad}");
        } else {
            // The point shrinks to the base inventory left, along its ray.
            assert_eq!(kept.base_reserve, inventory_after.base_reserve, "loss {loss_nad}");
            assert!(kept.quote_reserve < priced.quote_reserve, "loss {loss_nad}");
        }
    }
}


/// Every swap settles hLP funding. Only the payment's protocol share leaves
/// reserve cash; what cash cannot pay of it stays with the LPs.
#[test]
fn funding_payment_takes_only_its_protocol_share_from_cash() {
    let spd = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    let d1 = 2 + spd;
    for markup in [0_u16, 2_000] {
        let mut start = funding_tail_market(1, true);
        start.protocol_interest_markup_bps = markup;
        start.update_at_slot(d1).unwrap();
        let mut paying = start.clone();
        let cash0 = paying.quote_side.reserves.cash_reserve;
        let mut prepared = SwapRequest {
            current_slot: d1,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Base,
            reserve_credit: 1_000,
            protocol_fee_bps: 0,
        }
        .prepare(&mut paying)
        .unwrap();
        let out = prepared.quote.gross_amount_out;
        let finalized = prepared.finalize_state(&mut paying, d1, 0, ProtocolAuctionSplit::default()).unwrap();
        let receipt = finalized.base_rebalance;
        assert!(receipt.interest_paid > 0);
        assert_eq!(receipt.protocol_paid == 0, markup == 0);
        assert_eq!(paying.quote_side.reserves.cash_reserve, cash0 - out - receipt.protocol_paid);
        paying.assert_market_invariants().unwrap();

        // Leave cash one atom short of the output plus the protocol share: the
        // swap pays the share but for that atom.
        if markup > 0 {
            let mut scarce = start.clone();
            let short = scarce.quote_side.reserves.cash_reserve - (out + receipt.protocol_paid) + 1;
            scarce.debt.add_isolated_debt(MarketAsset::Quote, short).unwrap();
            scarce.quote_side.reserves.cash_reserve -= short;
            scarce.recognize_interest(MarketAsset::Quote).unwrap();
            let mut prepared = SwapRequest {
                current_slot: d1,
                current_unix_timestamp: 0,
                asset_in: MarketAsset::Base,
                reserve_credit: 1_000,
                protocol_fee_bps: 0,
            }
            .prepare(&mut scarce)
            .unwrap();
            let finalized = prepared.finalize_state(&mut scarce, d1, 0, ProtocolAuctionSplit::default()).unwrap();
            assert_eq!(finalized.base_rebalance.interest_paid, receipt.interest_paid);
            assert_eq!(finalized.base_rebalance.protocol_paid, receipt.protocol_paid - 1);
            assert_eq!(scarce.quote_side.reserves.cash_reserve, 0);
            assert_eq!(scarce.quote_side.fees.ledger.funding_recognized, 0);
            scarce.assert_market_invariants().unwrap();
        }
    }
}
