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
        let spot_before = m.current_concentrated_spot_price_e18().unwrap().unwrap();
        let mut trade = SwapRequest { current_slot: 1, current_unix_timestamp: 120, asset_in: asset.opposite(),
            reserve_credit: 5_000_000, protocol_fee_bps: 2_000 }.prepare(&mut m).unwrap();
        trade.finalize_state(&mut m, 1, 2_000, ProtocolAuctionSplit::default()).unwrap();
        assert_ne!(spot_before, m.current_concentrated_spot_price_e18().unwrap().unwrap());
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
    for fee_mode in [0, 1, 2] { for compounded in [0, 5_000] {
        let mut m = market(amp, hlp);
        m.config.amm.swap_fee_collect_mode = fee_mode;
        m.config.amm.compounding_fee_bps = compounded;
        // Emergency settlement writes off an insolvent position whole.
        let mut p = seeded_position(&mut m, asset, 1_100_000, 1_000_000);
        let token_fee = LeverageCollateralFee::new(Some(TransferFee {
            epoch: 0.into(), maximum_fee: 300_u64.into(), transfer_fee_basis_points: 50_u16.into(),
        }));
        let sold = p.collateral_amount;
        let mut prepared = m.prepare_emergency_liquidation(&Ref::Leverage(&p), asset, sold, true,
            token_fee, token_fee, token_fee, 120, 1, 2_000).unwrap();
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
            - q.reward_debit - q.owner_debit - q.fee
            - finalized.lifecycle.protocol_paid - funding_protocol - debt_output_fee;
        assert_eq!(m.side(asset).reserves.cash_reserve, expected_debt_cash);
        let collateral_fee = if fee_on_input { fee.claimable_fee_debit + fee.retained_surcharge } else { 0 };
        assert_eq!(m.side(asset.opposite()).reserves.cash_reserve,
            cash[asset.opposite().code() as usize] + q.collateral_credit - collateral_fee);
        assert_ne!(cache, m.amm.concentrated_curve_cache);
        assert_eq!(m.amm.center_price_e18, PRICE_SCALE);
        assert!(m.amm.spendable_protected_profit_nad() <= protected_before);
        assert_eq!(m.risk.cached_spot_base_price_e18, m.current_concentrated_spot_price_e18().unwrap().unwrap());
        m.assert_market_invariants().unwrap();
        // A prepared reference plan is consumable exactly once.
        assert!(m.apply_emergency_liquidation(&mut Mut::Leverage(&mut p), asset, &mut prepared, 1, 2_000, ProtocolAuctionSplit::default()).is_err());
        count += 1;
    } } } } }
    assert_eq!(count, 72);
}

/// Emergency settlement output for selling `amount` base at `slot`.
fn settlement_output(m: &Market, amount: u64, slot: u64) -> u64 {
    SwapRequest { current_slot: slot, current_unix_timestamp: 0, asset_in: MarketAsset::Base,
        reserve_credit: amount, protocol_fee_bps: 0 }
        .quote_ema_liquidation(m, &mut None, &mut Default::default()).unwrap().amount_out
}

/// Settlement prices at the lower of the depth EMA and the live depth.
/// Eligibility ignores an LP withdrawal, since health is linear in the
/// symmetric EMA price. The settlement depth loses the withdrawn depth at
/// once, while the depth EMA still remembers it.
#[test]
fn lp_withdrawal_keeps_eligibility_and_shrinks_the_settlement_reference_at_once() {
    for amp in [1, 4, 10] {
        let mut m = market(amp, false);
        let p = seeded_position(&mut m, MarketAsset::Quote, 800_000, 1_000_000);
        let before = m.flash_liquidation_health(&Ref::Leverage(&p), MarketAsset::Quote, LeverageCollateralFee::default()).unwrap();
        let sale = m.base_side.reserves.cash_reserve / 4;
        let output_before = settlement_output(&m, sale, 1);
        let depth_before = m.current_risk().unwrap().settlement_depth_nad();
        let shares = m.base_side.shares.srlp_supply / 4;
        m.remove_liquidity(shares).unwrap();
        m.finalize_amm_transition_and_observe_risk(1).unwrap();
        let after = m.flash_liquidation_health(&Ref::Leverage(&p), MarketAsset::Quote, LeverageCollateralFee::default()).unwrap();
        assert_eq!(before, after);
        assert!(!after.eligible().unwrap());
        let risk = m.current_risk().unwrap();
        assert!(risk.curve_depth_ema_nad > risk.observed_curve_depth_nad, "amp={amp}");
        assert_eq!(risk.settlement_depth_nad(), risk.observed_curve_depth_nad, "amp={amp}");
        assert!(risk.settlement_depth_nad() < depth_before, "amp={amp}");
        assert!(settlement_output(&m, sale, 1) < output_before, "amp={amp}");
        // Time does not change eligibility either.
        m.last_update_slot = 151;
        assert_eq!(after, m.flash_liquidation_health(&Ref::Leverage(&p), MarketAsset::Quote,
            LeverageCollateralFee::default()).unwrap());
    }
}

/// Liquidity added, held four minutes and withdrawn just before settlement
/// would make the pool look 1.94x deeper and pay the settled position about
/// 12.6% more on a sale of 30% of the pool. The depth EMA still remembers
/// that liquidity, but settlement prices at the depth that is really there,
/// as if the liquidity had never come.
#[test]
fn liquidity_held_and_withdrawn_before_settlement_does_not_deepen_it() {
    let hold = 4 * 60 * 1_000 / crate::constants::TARGET_MS_PER_SLOT;
    for amp in [1, 4, 10] { for hlp in [false, true] {
        let base = market(amp, hlp);
        let (start, end) = (1, 1 + hold);
        let sale = base.base_side.reserves.cash_reserve * 3 / 10;
        let mut honest = base.clone();
        honest.observe_current_risk(end).unwrap();
        let mut pumped = base.clone();
        let added = pumped.add_liquidity(base.base_side.reserves.cash_reserve, base.quote_side.reserves.cash_reserve).unwrap();
        pumped.finalize_amm_transition_and_observe_risk(start).unwrap();
        pumped.observe_current_risk(end).unwrap();
        pumped.remove_liquidity(added.srlp_amount).unwrap();
        pumped.finalize_amm_transition_and_observe_risk(end).unwrap();
        let case = format!("amp={amp} hlp={hlp}");
        // The EMA still remembers the deposit; the old rule priced at it.
        assert!(pumped.risk.curve_depth_ema_nad > honest.risk.curve_depth_ema_nad * 3 / 2, "{case}");
        let (paid, fair) = (settlement_output(&pumped, sale, end), settlement_output(&honest, sale, end));
        assert!(paid <= fair, "{case}: {paid} > {fair}");
        assert!(fair - paid <= fair / 10_000, "{case}: {paid} vs {fair}");
    } }
}

/// Depth that arrives counts only as the depth EMA follows
/// it, so a deposit in the settlement's own slot leaves the price unchanged.
#[test]
fn a_deposit_in_the_settlement_slot_does_not_deepen_it() {
    for amp in [1, 4, 10] { for hlp in [false, true] {
        let mut m = market(amp, hlp);
        let sale = m.base_side.reserves.cash_reserve * 3 / 10;
        let before = settlement_output(&m, sale, 1);
        m.add_liquidity(m.base_side.reserves.cash_reserve, m.quote_side.reserves.cash_reserve).unwrap();
        m.finalize_amm_transition_and_observe_risk(1).unwrap();
        let risk = m.current_risk().unwrap();
        assert!(risk.observed_curve_depth_nad > risk.curve_depth_ema_nad, "amp={amp} hlp={hlp}");
        assert_eq!(risk.settlement_depth_nad(), risk.curve_depth_ema_nad, "amp={amp} hlp={hlp}");
        assert_eq!(settlement_output(&m, sale, 1), before, "amp={amp} hlp={hlp}");
    } }
}

#[test]
fn ema_reference_uses_collateral_direction_even_when_price_emas_are_not_reciprocals() {
    for amp in [1, 4, 10] {
        let mut m = market(amp, false);
        m.risk.base_price_ema_e18 = 2 * PRICE_SCALE;
        m.risk.quote_price_ema_e18 = PRICE_SCALE;
        // Keep this fixture's deliberately non-reciprocal EMA values at the
        // same initialized snapshot slot used by the liquidation reference.
        m.risk.last_snapshot_slot = 1;
        for (collateral, price) in [(MarketAsset::Base, 2 * PRICE_SCALE), (MarketAsset::Quote, PRICE_SCALE)] {
            let mut scratch = None;
            let (view, state, _) = m.ema_liquidation_curve(collateral, 1, &mut scratch, &mut Default::default()).unwrap();
            let point = crate::transitions::amm::ConcentratedCurvePoint {
                base_reserve: state.ordinary_base, quote_reserve: state.ordinary_quote,
            };
            let base_price = view.current_concentrated_curve_geometry().unwrap().unwrap().spot_price_e18_prevalidated(point).unwrap();
            let directional = if collateral == MarketAsset::Base { base_price } else { Price::invert(base_price, Rounding::Down).unwrap() };
            // Two nad, the former price unit.
            assert!(directional.abs_diff(price) <= 2 * u128::from(NAD), "{collateral:?}: {directional} vs {price}");
        }
    }
}

#[test]
fn ema_reference_rounds_a_non_dividing_quote_mark_against_the_collateral() {
    // Quote collateral executes quote-to-base, so a floored reciprocal would
    // rebuild the curve at a lower base price and value the collateral above
    // its health mark. PRICE_SCALE² / mark is 10_476_190_468.2 (about 1.05e-8
    // quote per base), so the center must be 10_476_190_469.
    for (quote_mark, base_price) in [(95_454_545_527_272_727_000_000_000, 10_476_190_469), (3 * PRICE_SCALE, PRICE_SCALE / 3 + 1)] {
        let mut m = market(4, false);
        m.risk.quote_price_ema_e18 = quote_mark;
        m.risk.last_snapshot_slot = 1;
        let mut scratch = None;
        let (view, _, _) = m.ema_liquidation_curve(MarketAsset::Quote, 1, &mut scratch, &mut Default::default()).unwrap();
        assert_eq!(view.amm.center_price_e18, base_price);
        assert!(PRICE_SCALE * PRICE_SCALE <= quote_mark * base_price);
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
            before - q.reward_debit - q.owner_debit - q.fee - output_fee - receipt.protocol_paid);
        assert_eq!(p.debt_shares, 0);
        assert!(m.side(asset).fees.ledger.protocol_unpaid <= pu_before);
        m.assert_market_invariants().unwrap();
    } }
}

fn bind_oracle(m: &mut Market, reference_price_e18: u128) {
    m.oracle.policy = crate::state::OraclePolicy {
        lambda_bps: 2_500,
        adjustment_cap_nad: 2 * NAD,
        ..crate::state::OraclePolicy::default()
    };
    m.oracle.runtime = crate::state::RuntimePricing::bind(
        m.oracle.policy,
        crate::state::OracleObservation { price_e18: reference_price_e18, ..Default::default() },
    );
}

#[test]
fn ema_emergency_reference_is_native_on_oracle_markets() {
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
    for reference in [PRICE_SCALE / 2, 3 * PRICE_SCALE / 2] {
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
    other.risk.base_price_ema_e18 = 3 * PRICE_SCALE;
    for amp in [1, 4] { for hlp in [false, true] { for collateral in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market(amp, hlp);
        seeded_position(&mut m, collateral.opposite(), 900_000, 1_000_000);
        bind_oracle(&mut m, 3 * PRICE_SCALE / 2);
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
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = market(amp, hlp);
        let mut reads = LiquidationReads::default();
        for _ in 0..2 {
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
        // At the seeded center the EMA curve would match the live one
        // exactly; a lower depth EMA gives it its own cache.
        m.risk.curve_depth_ema_nad -= m.risk.curve_depth_ema_nad / 100;
        let live = m.amm.concentrated_curve_cache;
        let mut scratch = None;
        let (reference, _, _) = m.ema_liquidation_curve(MarketAsset::Base, 1, &mut scratch, &mut Default::default()).unwrap();
        let ema = reference.amm.concentrated_curve_cache;
        assert_ne!(live, ema);
        let plain = m.clone();
        m.oracle.runtime.memoize_native_geometry();
        // Two curves are kept; a third replaces the one read longest ago.
        let mut other = live;
        other.tail_liquidity += 1;
        for cache in [live, live, ema, ema, live, ema, other, ema, live, other, other] {
            assert_eq!(m.oracle.runtime.geometry(cache).unwrap(), cache.geometry().unwrap(), "amp={amp} hlp={hlp}");
        }
        assert_eq!(m.current_risk_at_slot(1).unwrap(), plain.current_risk_at_slot(1).unwrap());
    } }
}

/// The curve settings are checked once per invocation, but a changed setting is
/// always checked again.
#[test]
fn a_kept_curve_check_never_covers_other_settings() {
    let mut m = market(4, false);
    let first = m.curve_policy().unwrap();
    assert_eq!(first, m.config.amm.concentrated_curve_parameters().unwrap().policy(crate::state::MAX_AMM_AMPLIFICATION_NAD).unwrap());
    assert_eq!(m.curve_policy().unwrap(), first);
    m.config.amm.fade_width_bps += 1;
    let second = m.curve_policy().unwrap();
    assert_ne!(second, first);
    assert_eq!(second.parameters, m.config.amm.concentrated_curve_parameters().unwrap());
    m.config.amm.peak_amplification_nad = crate::state::MAX_AMM_AMPLIFICATION_NAD;
    let refused = m.config.amm.concentrated_curve_parameters().unwrap_err();
    assert_eq!(m.curve_policy().unwrap_err(), refused);
    assert_eq!(m.clone().curve_policy().unwrap_err(), refused);
}

/// A sale that is only valued skips the curve it would leave behind. Whenever
/// the quote answers, the value is its output, and dust refuses with the same
/// error. Far past the reserve the quote's end has no representable price and
/// it refuses; the value is then all the curve holds.
#[test]
fn a_valued_liquidation_sale_matches_the_quoted_one() {
    for amp in [1, 4, 10] { for hlp in [false, true] { for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let m = market(amp, hlp);
        let (_, start, _) = m.ema_liquidation_curve(asset, 1, &mut None, &mut Default::default()).unwrap();
        let (sells, buys) = if asset == MarketAsset::Base { (start.ordinary_base, start.ordinary_quote) } else { (start.ordinary_quote, start.ordinary_base) };
        let raw = |nad, side| m.denormalize_amount_floor(nad, m.side(side).asset_decimals).unwrap();
        let (sells, buys) = (raw(sells, asset), raw(buys, asset.opposite()));
        let (mut sold, mut refused, mut beyond) = (0, 0, 0);
        let mut credit = 1_u64;
        while credit < u64::MAX / 3 {
            let request = SwapRequest { current_slot: 1, current_unix_timestamp: 120, asset_in: asset,
                reserve_credit: credit, protocol_fee_bps: 2_000 };
            let quoted = request.quote_ema_liquidation(&m, &mut None, &mut Default::default()).map(|quote| quote.amount_out);
            let valued = request.ema_liquidation_output(&m, &mut None, &mut Default::default());
            if quoted.is_err() && valued.is_ok() {
                assert!(credit / 1_000_000 > sells && valued.unwrap() >= buys - buys / 1_000_000 - 1, "amp={amp} hlp={hlp} side={asset:?} credit={credit}");
                beyond += 1;
            } else {
                if quoted.is_ok() { sold += 1 } else { refused += 1 }
                assert_eq!(valued, quoted, "amp={amp} hlp={hlp} side={asset:?} credit={credit}");
            }
            credit += credit / 3 + 1;
        }
        assert!(sold > 50 && refused > 0 && beyond > 0, "{sold} {refused} {beyond}");
    } } }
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
