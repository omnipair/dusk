use super::super::*;
use crate::{
    state::ProtocolAuctionSplit,
    transitions::{
        amm::SwapRequest,
        liquidity::{apply_concentrated_hlp_recovery, prepare_concentrated_hlp_transition},
    },
};

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::history -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn history() {
    let mut v = Vectors::new("history");
    for _ in 0..600 * v.scale {
        if let Some(market) = pool(&mut v) {
            trades(&mut v, market);
        }
    }
}

/// A pool with or without hedge vaults and inventory its curve doesn't price.
fn pool(v: &mut Vectors) -> Option<Market> {
    let decimals = [0, 1].map(|_| v.pick(&[0_u8, 2, 6, 6, 9]));
    let unit = decimals.map(|d| 10_u128.pow(u32::from(12 - d)));
    let atoms = [0, 1].map(|_| 10_000 + v.small(46));
    let mut market = Market {
        version: MARKET_LAYOUT_VERSION,
        ..Market::default()
    };
    (market.base_side.asset_decimals, market.quote_side.asset_decimals) = (decimals[0], decimals[1]);
    let supply = (atoms[0] as f64 * atoms[1] as f64).sqrt() as u64 / v.pick(&[1, 1, 100]) + 2_000;
    for (side, atoms) in [(&mut market.base_side, atoms[0]), (&mut market.quote_side, atoms[1])] {
        side.reserves.cash_reserve = atoms;
        side.reserves.live_reserve = atoms.into();
        side.shares.srlp_supply = supply;
    }
    let nad = u128::from(NAD);
    (market.debt.base_borrow_index_nad, market.debt.quote_borrow_index_nad) =
        (v.pick(&[nad, nad + nad / 3]), v.pick(&[nad, nad + nad / 3]));
    market.config.swap_fee_bps = v.pick(&[1, 30, 300]);
    market.config.settlement_divergence_bps = 10_000;
    market.config.target_hlp_leverage_bps = 20_000;
    let (amplification, core, fade) = v.pick(&[(1, 0, 0), (4, 100, 0), (4, 100, 400), (4, 100, 400), (200, 20, 30)]);
    market.config.amm = AmmConfig {
        peak_amplification_nad: amplification * NAD,
        core_half_width_bps: core,
        fade_width_bps: fade,
        // Fee compounding and the one-token fee setting are gone: the program
        // always runs compounding 0 with fees in the input token.
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        ..AmmConfig::default()
    };
    market.prepare_amm_for_swap(0).ok()?;
    market.refresh_risk().ok()?;
    market.synchronize_tranche_income();
    let vaults = v.pick(&[0, 0, 1, 2]);
    for (side, asset) in [MarketAsset::Base, MarketAsset::Quote]
        .into_iter()
        .enumerate()
        .take(vaults)
    {
        let amount = atoms[side] / v.pick(&[1, 3, 10, 100, 1_000]);
        let mut after = market.clone();
        if after.deposit_single_sided(asset, amount, 1).is_ok()
            && after.finalize_amm_transition_and_observe_risk(0).is_ok()
        {
            market = after;
        }
    }
    if vaults == 0 && v.rng.gen() {
        // What a loss leaves outside the curve, for fees to return.
        let rest = [0, 1].map(|side| v.pick(&[0, 1]) * (v.near(u128::from(atoms[side] / 100), 3.0) as u64));
        for (side, rest) in [(&mut market.base_side, rest[0]), (&mut market.quote_side, rest[1])] {
            side.reserves.cash_reserve += rest;
            side.reserves.live_reserve += u128::from(rest);
        }
        market.amm.hlp_funding_base_pricing_offset_nad = -((u128::from(rest[0]) * unit[0]) as i128);
        market.amm.hlp_funding_quote_pricing_offset_nad = -((u128::from(rest[1]) * unit[1]) as i128);
    }
    Some(market)
}

/// The point the next swap is priced from, and the curve it is quoted on.
fn quoted_on(market: &Market) -> Result<(ConcentratedCurvePoint, ConcentratedCurveCache)> {
    let (state, mut mark) = market.integrated_curve_state_with_mark_nad()?;
    let kept = market.amm.concentrated_curve_cache;
    if !state.uses_book_hedge() {
        let point = ConcentratedCurvePoint {
            base_reserve: state.ordinary_base,
            quote_reserve: state.ordinary_quote,
        };
        return Ok((point, kept));
    }
    market.prepare_book_curve_mark(&state, &mut mark, &mut None)?;
    let point = state.reconstructed_curve_point()?.unwrap();
    let cache = if point == market.ordinary_curve_point_nad()? {
        kept
    } else {
        fitted(market, point)?
    };
    assert_eq!(cache.geometry()?, mark.unwrap().0);
    Ok((point, cache))
}

fn fitted(market: &Market, point: ConcentratedCurvePoint) -> Result<ConcentratedCurveCache> {
    prepare_concentrated_cache_at_point(
        point.base_reserve,
        point.quote_reserve,
        market.current_curve_center_price_e18()?,
        market.config.amm.concentrated_curve_parameters()?,
    )
}

/// Swaps in a row. Each line has one quote, what a compounded fee makes of its
/// end, the point the next swap starts from, and where the program fitted the
/// curve it is quoted on: zeros when it kept the last one.
fn trades(v: &mut Vectors, mut market: Market) {
    let parameters = market.config.amm.concentrated_curve_parameters().unwrap();
    let unit = [market.base_side.asset_decimals, market.quote_side.asset_decimals]
        .map(|decimals| market.normalize_amount(1, decimals).unwrap());
    let reserves = [
        market.base_side.reserves.cash_reserve,
        market.quote_side.reserves.cash_reserve,
    ];
    let protocol_fee_bps = v.pick(&[0, 1_000]);
    let mut last: Option<(ConcentratedCurvePoint, ConcentratedCurveCache)> = None;
    for _ in 0..12 {
        let side = v.pick(&[0, 1]);
        let share = reserves[side] / v.pick(&[3, 10, 100, 1_000]);
        let atom = v.near(u128::from(reserves[side] / reserves[1 - side]) + 1, 1.0) as u64;
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in: [MarketAsset::Base, MarketAsset::Quote][side],
            reserve_credit: v.pick(&[1, share, share, share, atom]).max(1),
            protocol_fee_bps,
        };
        let mut after = market.clone();
        let Ok(mut prepared) = request.prepare(&mut after) else {
            continue;
        };
        if after.amm.frozen_hlp_mask != 0 {
            continue;
        }
        // The prepared swap doesn't keep where its trade ends, so quote it again.
        // The trade pays the vaults' settlement rounding first and is priced on
        // the rest, `fee.reserve_credit`.
        let quote = after.dynamic_fee_pre_state(1).and_then(|state| {
            let (asset, amount) = (request.asset_in, prepared.quote.fee.reserve_credit);
            let inputs = after.preliminary_swap_inputs_for_state_at_time(asset, amount, 1, 0, state)?;
            // The quote no longer carries interest (it was `false` here); no
            // start price reads the spot itself.
            let (start, mut quote) = after.prepare_current_hlp_quote(asset, amount, inputs, protocol_fee_bps)?;
            apply_concentrated_hlp_recovery(&after, asset, start, None, &mut quote)?;
            let plan = prepare_concentrated_hlp_transition(&after, &start, &quote, asset)?;
            let own = [start.ordinary_base, start.ordinary_quote];
            Ok((quote, plan.final_ordinary_point_nad(&after)?, own))
        });
        let (quote, planned, before) = quote.unwrap();
        assert_eq!(quote.gross_amount_out, prepared.quote.gross_amount_out);
        if quote.recovery.bonus_output > 0 {
            continue;
        }
        let (start, curve) = quoted_on(&after).unwrap();
        if let Some(last) = last {
            assert_eq!(last, (start, curve));
        }
        let center = after.current_curve_center_price_e18().unwrap();
        let end = quote.integrated.executable.pricing_end;
        let own = ConcentratedCurvePoint {
            base_reserve: quote.integrated.executable.end.ordinary_base,
            quote_reserve: quote.integrated.executable.end.ordinary_quote,
        };
        let split = ProtocolAuctionSplit::default();
        if prepared.finalize_state(&mut after, 1, protocol_fee_bps, split).is_err() {
            continue;
        }
        let next = quoted_on(&after).unwrap();
        let fit = if next.1 == curve {
            ConcentratedCurvePoint::default()
        } else {
            // At the next start, the hedge's plan, or the end with its
            // compounded fee.
            let settled = after.ordinary_curve_point_nad().unwrap();
            let at = |point: &ConcentratedCurvePoint| fitted(&after, *point).is_ok_and(|cache| cache == next.1);
            [next.0, settled, planned, own].into_iter().find(at).unwrap_or(next.0)
        };
        let moved = [
            end.base_reserve as i128 - start.base_reserve as i128,
            end.quote_reserve as i128 - start.quote_reserve as i128,
        ];
        let mut input: Vec<u128> = vec![
            parameters.peak_amplification_nad.into(),
            parameters.core_half_width_bps.into(),
            parameters.fade_width_bps.into(),
            center,
            unit[0],
            unit[1],
            curve.tail_liquidity,
            curve.concentrated_liquidity,
            side as u128,
            u128::try_from(moved[side]).unwrap(),
        ];
        // The hedge moves the priced point along with the ordinary reserves.
        let compounded = ConcentratedCurvePoint {
            base_reserve: start.base_reserve + own.base_reserve - before[0],
            quote_reserve: start.quote_reserve + own.quote_reserve - before[1],
        };
        for point in [start, end, compounded, fit, next.0] {
            input.extend([point.base_reserve, point.quote_reserve]);
        }
        v.line("trade", &input, || {
            Ok([next.1.tail_liquidity, next.1.concentrated_liquidity]
                .map(|part| part.to_string())
                .to_vec())
        });
        market = after;
        last = Some(next);
    }
}
