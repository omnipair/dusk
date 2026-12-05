use crate::transitions::{flash_liquidation::LiquidationPositionRef as Ref, flash_settlement::LiquidationPositionMut as Mut};

fn market(amp: u64, hlp: bool) -> Market {
    let mut m = calibration_market(100_000, amp);
    m.config.ema_half_life_ms = 60_000;
    m.config.curve_depth_ema_half_life_ms = 60_000;
    m.config.amm.divergence_fee_coefficient_nad = 10 * NAD;
    if hlp {
        for side in [MarketAsset::Base, MarketAsset::Quote] {
            m.deposit_single_sided(side, 10_000 * CALIBRATION_UNIT, 1).unwrap();
        }
        m.finalize_amm_transition_and_observe_risk(1).unwrap();
    }
    m
}

#[test]
fn ema_emergency_quote_ignores_same_slot_spot_and_observed_depth_in_both_directions() {
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market(amp, hlp);
        let p = seeded_position(&mut m, asset, 1_100_000, 1_000_000);
        let fee = LeverageCollateralFee::default();
        let quote = |m: &Market| m.clone().prepare_emergency_liquidation(&Ref::Leverage(&p), asset,
            p.collateral_amount, true, fee, fee, fee, 120, 1, 2_000).unwrap().quote;
        let before = quote(&m);
        let spot_before = m.current_concentrated_spot_price_nad().unwrap().unwrap();
        let mut trade = SwapRequest { current_slot: 1, current_unix_timestamp: 120, asset_in: asset.opposite(),
            reserve_credit: 5_000_000, protocol_fee_bps: 2_000 }.prepare(&mut m).unwrap();
        trade.finalize_state(&mut m, 1, 2_000, ProtocolAuctionSplit::default()).unwrap();
        assert_ne!(spot_before, m.current_concentrated_spot_price_nad().unwrap().unwrap());
        m.risk.observed_curve_depth_nad /= 2;
        let after = quote(&m);
        assert_eq!(before, after, "amp={amp} hlp={hlp} side={asset:?}");
        let mut executed = m.clone();
        let mut next = p.clone();
        let mut prepared = executed.prepare_emergency_liquidation(&Ref::Leverage(&next), asset,
            p.collateral_amount, true, fee, fee, fee, 120, 1, 2_000).unwrap();
        executed.apply_emergency_liquidation(&mut Mut::Leverage(&mut next), asset, &mut prepared, 1, 2_000, ProtocolAuctionSplit::default()).unwrap();
        executed.assert_market_invariants().unwrap();
        assert_eq!(next.collateral_amount, 0);
        assert_eq!(next.debt_shares, 0);
        m.risk.curve_depth_ema_nad /= 2;
        let shallower = quote(&m);
        assert!(shallower.swap_output < after.swap_output);
        assert_eq!(shallower.health_before, after.health_before);
    } } }
}

#[test]
fn ema_emergency_concentration_hlp_fees_and_real_cash_settle_without_virtual_reserves() {
    let mut count = 0;
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
    for fee_mode in [0, 1, 2] { for compounded in [0, 5_000] { for full in [false, true] {
        let mut m = market(amp, hlp);
        m.config.amm.swap_fee_collect_mode = fee_mode;
        m.config.amm.compounding_fee_bps = compounded;
        let mut p = seeded_position(&mut m, asset, if full { 1_100_000 } else { 960_000 }, 1_000_000);
        let token_fee = LeverageCollateralFee::new(Some(TransferFee {
            epoch: 0.into(), maximum_fee: 300_u64.into(), transfer_fee_basis_points: 50_u16.into(),
        }));
        let partial = if full { None } else {
            (1..1_000).find_map(|step| {
                let sold = step * 1_000;
                m.clone().prepare_emergency_liquidation(&Ref::Leverage(&p), asset, sold, false,
                    token_fee, token_fee, token_fee, 120, 1, 2_000).ok().map(|plan| (sold, plan))
            })
        };
        let (sold, mut prepared) = match partial {
            Some((sold, _)) => (sold, m.prepare_emergency_liquidation(&Ref::Leverage(&p), asset, sold, false,
                token_fee, token_fee, token_fee, 120, 1, 2_000).unwrap()),
            None => (p.collateral_amount, m.prepare_emergency_liquidation(&Ref::Leverage(&p), asset, p.collateral_amount, true,
                token_fee, token_fee, token_fee, 120, 1, 2_000).unwrap()),
        };
        let q = prepared.quote;
        let fee = prepared.swap.as_ref().unwrap().quote.fee;
        let cash = [m.base_side.reserves.cash_reserve, m.quote_side.reserves.cash_reserve];
        let cache = m.amm.concentrated_curve_cache;
        let protected_before = m.amm.spendable_protected_profit_nad();
        let finalized = m.apply_emergency_liquidation(&mut Mut::Leverage(&mut p), asset, &mut prepared, 1, 2_000, ProtocolAuctionSplit::default()).unwrap().0.unwrap();
        assert_eq!(p.collateral_amount, 1_000_000 - sold);
        assert_eq!(finalized.lifecycle.socialized_principal_loss, q.loss.principal_written_off);
        let fee_on_input = fee.fee_asset == asset.opposite().code();
        let debt_output_fee = if fee_on_input { 0 } else { fee.claimable_fee_debit + fee.retained_surcharge };
        // Paid interest stays in cash; only its protocol share (and that of
        // any funding the vault borrowing this asset paid) leaves it.
        let funding_protocol = if asset == MarketAsset::Base {
            finalized.quote_rebalance.protocol_paid
        } else {
            finalized.base_rebalance.protocol_paid
        };
        let expected_debt_cash = cash[asset.code() as usize]
            - q.reward_debit - q.owner_debit - q.junior_fee_debit - q.revenue_fee_debit
            - finalized.lifecycle.protocol_paid - funding_protocol - debt_output_fee;
        assert_eq!(m.side(asset).reserves.cash_reserve, expected_debt_cash);
        let collateral_fee = if fee_on_input { fee.claimable_fee_debit + fee.retained_surcharge } else { 0 };
        assert_eq!(m.side(asset.opposite()).reserves.cash_reserve,
            cash[asset.opposite().code() as usize] + q.collateral_credit - collateral_fee);
        assert_ne!(cache, m.amm.concentrated_curve_cache);
        assert_eq!(m.amm.center_price_nad, NAD);
        assert!(m.amm.spendable_protected_profit_nad() <= protected_before);
        assert_eq!(m.risk.cached_spot_base_price_nad, m.current_concentrated_spot_price_nad().unwrap().unwrap());
        m.assert_market_invariants().unwrap();
        // A prepared reference plan is consumable exactly once.
        assert!(m.apply_emergency_liquidation(&mut Mut::Leverage(&mut p), asset, &mut prepared, 1, 2_000, ProtocolAuctionSplit::default()).is_err());
        count += 1;
    } } } } } }
    assert_eq!(count, 144);
}

#[test]
fn ema_health_and_reference_survive_proportional_lp_withdrawal() {
    for amp in [1, 4, 10] {
        let mut m = market(amp, false);
        let p = seeded_position(&mut m, MarketAsset::Quote, 800_000, 1_000_000);
        let before = m.flash_liquidation_health(&Ref::Leverage(&p), MarketAsset::Quote, LeverageCollateralFee::default()).unwrap();
        let mut first = None;
        let (reference, state, _) = m.ema_liquidation_curve(MarketAsset::Base, 1, &mut first, &mut Default::default()).unwrap();
        let shares = m.base_side.shares.srlp_supply / 4;
        m.remove_liquidity(shares).unwrap();
        m.finalize_amm_transition_and_observe_risk(1).unwrap();
        let after = m.flash_liquidation_health(&Ref::Leverage(&p), MarketAsset::Quote, LeverageCollateralFee::default()).unwrap();
        assert_eq!(before, after);
        assert!(!after.eligible().unwrap());
        let mut second = None;
        let (next, next_state, _) = m.ema_liquidation_curve(MarketAsset::Base, 1, &mut second, &mut Default::default()).unwrap();
        assert_eq!(state, next_state);
        assert_eq!(reference.amm.concentrated_curve_cache, next.amm.concentrated_curve_cache);
        // Time incorporates the withdrawn depth without changing price/health.
        m.last_update_slot = 151;
        let risk = m.current_risk().unwrap();
        assert!(risk.curve_depth_ema_nad < m.risk.curve_depth_ema_nad);
        assert!(risk.curve_depth_ema_nad > m.risk.observed_curve_depth_nad);
        assert_eq!(after, m.flash_liquidation_health(&Ref::Leverage(&p), MarketAsset::Quote,
            LeverageCollateralFee::default()).unwrap());
    }
}

#[test]
fn ema_reference_uses_collateral_direction_even_when_price_emas_are_not_reciprocals() {
    for amp in [1, 4, 10] {
        let mut m = market(amp, false);
        m.risk.base_price_ema_nad = 2 * NAD;
        m.risk.quote_price_ema_nad = NAD;
        // Keep this fixture's deliberately non-reciprocal EMA values at the
        // same initialized snapshot slot used by the liquidation reference.
        m.risk.last_snapshot_slot = 1;
        for (collateral, price) in [(MarketAsset::Base, 2 * NAD), (MarketAsset::Quote, NAD)] {
            let mut scratch = None;
            let (view, state, _) = m.ema_liquidation_curve(collateral, 1, &mut scratch, &mut Default::default()).unwrap();
            let point = crate::transitions::amm::ConcentratedCurvePoint {
                base_reserve: state.ordinary_base, quote_reserve: state.ordinary_quote,
            };
            let base_price = view.current_concentrated_curve_geometry().unwrap().unwrap().spot_price_nad_prevalidated(point).unwrap();
            let directional = if collateral == MarketAsset::Base { base_price } else { u128::from(NAD).pow(2) / base_price };
            assert!(directional.abs_diff(u128::from(price)) <= 2);
        }
    }
}

#[test]
fn ema_reference_rounds_a_non_dividing_quote_mark_against_the_collateral() {
    // Quote collateral executes quote-to-base, so a floored reciprocal would
    // rebuild the curve at a lower base price and value the collateral above
    // its health mark. Low coordinates make that gap large (10 instead of 11).
    for (quote_mark, base_price) in [(95_454_545_527_272_727, 11), (3 * NAD, NAD / 3 + 1)] {
        let mut m = market(4, false);
        m.risk.quote_price_ema_nad = quote_mark;
        m.risk.last_snapshot_slot = 1;
        let mut scratch = None;
        let (view, _, _) = m.ema_liquidation_curve(MarketAsset::Quote, 1, &mut scratch, &mut Default::default()).unwrap();
        assert_eq!(view.amm.center_price_nad, base_price);
        assert!(u128::from(NAD).pow(2) <= u128::from(quote_mark) * u128::from(base_price));
    }
}

#[test]
fn ema_emergency_pays_accrued_hlp_funding_from_real_cash_and_cancels_unpaid_loan_interest() {
    for amp in [1, 4, 10] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market(amp, true);
        let mut p = seeded_position(&mut m, asset, 1_100_000, 1_000_000);
        let slot = 1_000_001;
        m.accrue_interest_to_slot(slot).unwrap();
        m.observe_current_risk(slot).unwrap();
        let fee = LeverageCollateralFee::default();
        let mut prepared = m.prepare_emergency_liquidation(&Ref::Leverage(&p), asset, p.collateral_amount,
            true, fee, fee, fee, 400_000, slot, 2_000).unwrap();
        let q = prepared.quote;
        let f = prepared.swap.as_ref().unwrap().quote.fee;
        let before = m.side(asset).reserves.cash_reserve;
        let pu_before = m.side(asset).fees.ledger.protocol_unpaid;
        let (result, public_protocol) = m.apply_emergency_liquidation(&mut Mut::Leverage(&mut p), asset, &mut prepared, slot, 2_000, ProtocolAuctionSplit::default()).unwrap();
        let result = result.unwrap();
        let receipt = if asset == MarketAsset::Base {result.quote_rebalance} else {result.base_rebalance};
        assert!(receipt.interest_paid > 0);
        assert!(q.loss.interest_canceled > 0);
        assert_eq!(q.loss.interest_paid, 0);
        // A short recovery pays principal first: no interest and nothing to
        // the protocol. Paid funding leaves cash only by its protocol share.
        assert_eq!(public_protocol, 0);
        assert!(receipt.protocol_paid <= receipt.interest_paid);
        let output_fee = if f.fee_asset == asset.code() { f.claimable_fee_debit + f.retained_surcharge } else {0};
        assert_eq!(m.side(asset).reserves.cash_reserve,
            before - q.reward_debit - q.owner_debit - q.junior_fee_debit - q.revenue_fee_debit - output_fee - receipt.protocol_paid);
        assert_eq!(p.debt_shares, 0);
        assert!(m.side(asset).fees.ledger.protocol_unpaid <= pu_before);
        m.assert_market_invariants().unwrap();
    } }
}

fn bind_oracle(m: &mut Market, reference_price_nad: u64) {
    m.oracle.policy = crate::state::OraclePolicy {
        lambda_bps: 2_500,
        adjustment_cap_nad: 2 * NAD,
        ..crate::state::OraclePolicy::default()
    };
    m.oracle.runtime = crate::state::RuntimePricing::bind(
        m.oracle.policy,
        crate::state::OracleObservation { price_nad: reference_price_nad, ..Default::default() },
    );
}

#[test]
fn ema_emergency_reference_is_native_on_oracle_markets() {
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
    for reference in [NAD / 2, 3 * NAD / 2] {
        let mut native = market(amp, hlp);
        let p = seeded_position(&mut native, asset, 1_100_000, 1_000_000);
        let mut oracle = native.clone();
        bind_oracle(&mut oracle, reference);
        let fee = LeverageCollateralFee::default();
        let prepare = |m: &mut Market| m.prepare_emergency_liquidation(&Ref::Leverage(&p), asset,
            p.collateral_amount, true, fee, fee, fee, 120, 1, 2_000).unwrap();
        // The EMA already carries any oracle adjustment of the live price, so
        // the reference curve is the native one and the live oracle is unused.
        let native_quote = prepare(&mut native.clone()).quote;
        let mut executed = oracle.clone();
        let mut prepared = prepare(&mut executed);
        assert_eq!(prepared.quote, native_quote, "amp={amp} hlp={hlp} side={asset:?} reference={reference}");
        let mut next = p.clone();
        executed.apply_emergency_liquidation(&mut Mut::Leverage(&mut next), asset, &mut prepared, 1, 2_000,
            ProtocolAuctionSplit::default()).unwrap();
        executed.assert_market_invariants().unwrap();
        assert_eq!(next.collateral_amount, 0);
        assert_eq!(next.debt_shares, 0);
    } } } }
}

#[test]
fn kept_emergency_reference_matches_a_fresh_copy() {
    let mut other = market(10, true);
    seeded_position(&mut other, MarketAsset::Quote, 1_100_000, 1_000_000);
    other.risk.base_price_ema_nad = 3 * NAD;
    for amp in [1, 4] { for hlp in [false, true] { for collateral in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market(amp, hlp);
        seeded_position(&mut m, collateral.opposite(), 900_000, 1_000_000);
        bind_oracle(&mut m, 3 * NAD / 2);
        let mut kept = None;
        other.ema_liquidation_curve(collateral, 1, &mut kept, &mut Default::default()).unwrap();
        let mut fresh = None;
        let (expected, expected_state, _) = m.ema_liquidation_curve(collateral, 1, &mut fresh, &mut Default::default()).unwrap();
        let (refreshed, state, _) = m.ema_liquidation_curve(collateral, 1, &mut kept, &mut Default::default()).unwrap();
        assert_eq!(state, expected_state);
        assert_eq!(refreshed.try_to_vec().unwrap(), expected.try_to_vec().unwrap(), "amp={amp} hlp={hlp}");
        assert_eq!(refreshed.oracle.policy.lambda_bps, 0);
        assert!(refreshed.oracle.runtime.observation().is_err());
    } } }
}

#[test]
fn repeated_liquidation_reads_match_fresh_reads() {
    use crate::transitions::flash_liquidation::LiquidationReads;
    let fee = LeverageCollateralFee::default();
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market(amp, hlp);
        let p = seeded_position(&mut m, asset, 1_100_000, 1_000_000);
        let position = Ref::Leverage(&p);
        let mut reads = LiquidationReads::default();
        for _ in 0..2 {
            assert_eq!(reads.health(&m, &position, asset, fee).unwrap(),
                m.flash_liquidation_health(&position, asset, fee).unwrap());
            assert_eq!(reads.current_risk(&m).unwrap(), m.current_risk().unwrap());
            assert_eq!(reads.risk_at_slot(&m, 1).unwrap(), m.current_risk_at_slot(1).unwrap());
        }
        // A kept EMA curve, and the geometry returned with it, equal a fresh build.
        let collateral = asset.opposite();
        let (mut kept, mut fresh) = (None, None);
        m.ema_liquidation_curve(collateral, 1, &mut kept, &mut reads).unwrap();
        let (reused, state, geometry) = m.ema_liquidation_curve(collateral, 1, &mut kept, &mut reads).unwrap();
        let (built, built_state, built_geometry) =
            m.ema_liquidation_curve(collateral, 1, &mut fresh, &mut LiquidationReads::default()).unwrap();
        assert_eq!(state, built_state, "amp={amp} hlp={hlp} asset={asset:?}");
        assert_eq!(geometry, built_geometry);
        assert_eq!(geometry, built.amm.concentrated_curve_cache.geometry().unwrap());
        assert_eq!(reused.try_to_vec().unwrap(), built.try_to_vec().unwrap());
        // A changed EMA depth builds a new curve once the change is reported.
        m.risk.curve_depth_ema_nad /= 2;
        reads.market_changed();
        let (_, halved_state, halved_geometry) = m.ema_liquidation_curve(collateral, 1, &mut kept, &mut reads).unwrap();
        let (_, expected_state, expected_geometry) =
            m.ema_liquidation_curve(collateral, 1, &mut fresh, &mut LiquidationReads::default()).unwrap();
        assert_ne!(halved_state, state);
        assert_eq!(halved_state, expected_state);
        assert_eq!(halved_geometry, expected_geometry);
    } } }
}

#[test]
fn native_geometry_memo_returns_each_cache_its_own_geometry() {
    for amp in [1, 4, 10] { for hlp in [false, true] {
        let mut m = market(amp, hlp);
        seeded_position(&mut m, MarketAsset::Quote, 1_100_000, 1_000_000);
        let live = m.amm.concentrated_curve_cache;
        let mut scratch = None;
        let (reference, _, _) = m.ema_liquidation_curve(MarketAsset::Base, 1, &mut scratch, &mut Default::default()).unwrap();
        let ema = reference.amm.concentrated_curve_cache;
        assert_ne!(live, ema);
        let plain = m.clone();
        m.oracle.runtime.memoize_native_geometry();
        for cache in [live, live, ema, ema, live] {
            assert_eq!(m.oracle.runtime.geometry(cache).unwrap(), cache.geometry().unwrap(), "amp={amp} hlp={hlp}");
        }
        assert_eq!(m.current_risk_at_slot(1).unwrap(), plain.current_risk_at_slot(1).unwrap());
    } }
}

#[test]
fn valuation_only_quote_matches_the_finished_swap() {
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
    for credit in [1_000, 50_000, 5_000_000] {
        let m = market(amp, hlp);
        let preliminary = m.preliminary_swap_inputs_for_state_at_time(asset, credit, 1, 120,
            m.dynamic_fee_pre_state(1).unwrap()).unwrap();
        let state = m.integrated_curve_state_nad().unwrap();
        // The valuation skips the boxed quote; its output must equal the swap's.
        let (valued, none) = m.evaluate_concentrated_swap(asset, credit, preliminary, state, 0, false).unwrap();
        let (finished, quote) = m.evaluate_concentrated_swap(asset, credit, preliminary, state, 0, true).unwrap();
        assert!(none.is_none());
        assert_eq!(valued, finished, "amp={amp} hlp={hlp} side={asset:?} credit={credit}");
        assert_eq!(quote.unwrap().amount_out, finished);
    } } } }
}
