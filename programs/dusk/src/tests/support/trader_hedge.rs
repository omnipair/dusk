// Fixed-center native spot experiment. Both hLP target equities stay
// unchanged. Reprice the hedge before any trader cash actually leaves.
use crate::transitions::liquidity::prepare_concentrated_hlp_transition_from_end;

struct HedgeQuote {
    swap: Box<PreparedSwap>,
    passive_out: u64,
    passive_price: u128,
    simultaneous_out: u64,
    simultaneous_price: u128,
    // Normalized input sold back and output shortfall, by target vault.
    returned: [u128; 2],
    cost: [u128; 2],
    trader_crossings: u8,
    hedge_crossings: u8,
    rounding: u64,
    native_rounding: bool,
}

fn advance(point: &mut ConcentratedCurvePoint, input: MarketAsset, dx: u128, dy: u128) -> Result<()> {
    let (x, y) = match input {
        Base => (&mut point.base_reserve, &mut point.quote_reserve),
        Quote => (&mut point.quote_reserve, &mut point.base_reserve),
    };
    *x = x.checked_add(dx).ok_or(ErrorCode::ReserveOverflow)?;
    *y = y.checked_sub(dy).ok_or(ErrorCode::InsufficientLiquidity)?;
    Ok(())
}

fn trader_hedge(m: &mut Market, req: SwapRequest) -> Result<HedgeQuote> {
    // Reuse the production preflight, frozen fee schedule, eligibility
    // and settlement rounding. Neither the old output nor its price is
    // an input to either execution leg. The ordinary plan is retained
    // through the final check of fractional LP ownership.
    let mut swap = req.prepare_ordinary_reference(m)?;
    let shares = [m.base_hlp_vault.srlp_shares, m.quote_hlp_vault.srlp_shares];
    let supply = m.base_side.shares.srlp_supply;
    let ordinary = supply
        .checked_sub(shares[0])
        .and_then(|s| s.checked_sub(shares[1]))
        .ok_or(ErrorCode::BrokenInvariant)?;
    require!(ordinary > 0, ErrorCode::InsufficientLiquidity);
    require!(
        m.oracle.policy.lambda_bps == 0
            && m.amm.frozen_hlp_mask == 0
            && !m.hlp_funding_accrued()?
            && swap.quote.recovery.bonus_output == 0
            && m.amm.hlp_funding_base_pricing_offset_nad == 0
            && m.amm.hlp_funding_quote_pricing_offset_nad == 0,
        ErrorCode::HlpSettlementUnavailable
    );
    let input = req.asset_in;
    let output = input.opposite();
    let dir = match input {
        Base => ConcentratedCurveDirection::BaseToQuote,
        Quote => ConcentratedCurveDirection::QuoteToBase,
    };
    let dx = m.normalize_amount(
        u128::from(swap.quote.fee.amount_in_for_quote),
        m.side(input).asset_decimals,
    )?;
    let decimals = m.side(output).asset_decimals;
    let center = m.current_curve_center_price_e18()?;
    let start = m.ordinary_curve_point_nad()?;
    let native = m
        .current_concentrated_curve_geometry()?
        .ok_or(ErrorCode::BrokenInvariant)?;
    let mut solver = None;

    // Leg 1. Trade on the whole funded LP position. Scaling both axes
    // by the same share ratio preserves the starting mark across bands.
    let scaled = |v| mul_div_u128(v, u128::from(supply), u128::from(ordinary));
    let combined = ConcentratedCurvePoint {
        base_reserve: scaled(start.base_reserve)?,
        quote_reserve: scaled(start.quote_reserve)?,
    };
    let live = m.curve_reserves_nad()?;
    for (quoted, actual, a) in [
        (combined.base_reserve, live.base, Base),
        (combined.quote_reserve, live.quote, Quote),
    ] {
        require!(
            quoted.abs_diff(actual) <= m.normalize_amount(8, m.side(a).asset_decimals)?,
            ErrorCode::BrokenInvariant
        );
    }
    let (_, pooled) = m.fit_curve_with(&mut solver, combined, center)?;
    let passive = pooled.quote_exact_in_prevalidated(combined, dx, dir)?;
    let passive_price = pooled.spot_price_e18_prevalidated(passive.end)?;
    let passive_out = m.denormalize_amount_floor(passive.amount_out, decimals)?;
    // Independent simultaneous clearing with both hLP positions staying
    // in the pool throughout. Each has to resell its fraction of *all*
    // input, including its fraction of the hedge itself. Thus
    // gross = dx + gross * (supply - ordinary) / supply.
    // Only the portion of gross output left after replenishing both LP
    // claims can be paid to the trader. No ordinary quote is used here.
    let joint = pooled.quote_exact_in_prevalidated(combined, scaled(dx)?, dir)?;
    let external = mul_div_u128(joint.amount_out, ordinary.into(), supply.into())?;
    let simultaneous_out = m.denormalize_amount_floor(external, decimals)?;
    let simultaneous_price = pooled.spot_price_e18_prevalidated(joint.end)?;
    let mut returned = [0; 2];
    let mut owed = [0; 2];
    for j in 0..2 {
        returned[j] = mul_div_u128(dx, shares[j].into(), supply.into())?;
        owed[j] = mul_div_u128(passive.amount_out, shares[j].into(), supply.into())?;
    }
    // Leg 2. Both vaults accumulated input and gave up output. Take the
    // LP slices out for the hedge, leaving ordinary inventory precisely
    // where leg 1 ended. Clear both at one execution rate on this curve.
    let sell = returned[0] + returned[1];
    let deficit = owed[0] + owed[1];
    let mut point = start;
    advance(&mut point, input, dx - sell, passive.amount_out - deficit)?;
    let (bought, hedge_crossings) = if sell == 0 {
        (0, 0)
    } else {
        let h = native.quote_exact_in_prevalidated(point, sell, dir)?;
        (h.amount_out, h.boundary_crossings)
    };
    let charge = deficit.checked_sub(bought).ok_or(ErrorCode::BrokenInvariant)?;
    let base_charge = if sell == 0 {
        0
    } else {
        mul_div_u128(charge, returned[0], sell)?
    };
    let cost = [base_charge, charge - base_charge];
    for j in 0..2 {
        require!(cost[j] <= owed[j], ErrorCode::BrokenInvariant);
    }
    let provisional = m.denormalize_amount_floor(passive.amount_out - charge, decimals)?;

    // Independent inverse check. Never debit more than the ordinary
    // invariant permits for the trader's net input. Converting the two
    // rounded legs separately can cost a final output atom.
    let norm = |n: u64| m.normalize_amount(n.into(), decimals);
    let fits = |n: u64| -> Result<bool> { Ok(native.quote_exact_out(start, norm(n)?, dir)?.amount_in <= dx) };
    let rounding = u64::from(!fits(provisional)?);
    let out = provisional
        .checked_sub(rounding)
        .ok_or(ErrorCode::InsufficientOutputAmount)?;
    require!(out > 0 && (rounding == 0 || fits(out)?), ErrorCode::BrokenInvariant);
    require_gte!(
        m.side(output).reserves.cash_reserve,
        out,
        ErrorCode::InsufficientLiquidity
    );
    advance(&mut point, input, sell, bought)?;
    let mark = native.spot_price_e18_prevalidated(point)?;

    // Restore both positions at the new ownership ratio. Keep Dusk's
    // fractional curve endpoint and the carry when flooring both cash
    // paid and the remaining reserve borrows one atom from that endpoint.
    let mut end = m.integrated_curve_state_nad()?;
    let raw = passive.amount_out - charge - norm(rounding)?;
    let start_out = if output == Base {
        start.base_reserve
    } else {
        start.quote_reserve
    };
    let atom = norm(1)?;
    require!(raw / atom == out.into(), ErrorCode::BrokenInvariant);
    let carry = u64::from(start_out % atom < raw % atom);
    let (bc, qc) = if output == Base { (carry, 0) } else { (0, carry) };
    let mut inventory = start;
    advance(&mut inventory, input, dx, raw)?;
    end.ordinary_base = inventory.base_reserve;
    end.ordinary_quote = inventory.quote_reserve;
    let transition = prepare_concentrated_hlp_transition_from_end(m, end, false, mark, bc, qc)?;
    let installed = transition.final_ordinary_point_nad(m)?;
    // A fractional difference at a band boundary can change how one
    // debt atom rounds. Keep the existing ownership plan in that case
    // only if the cash payout is identical, both inventories agree
    // within one atom, and both independent marks agree with the plan.
    let ordinary_plan = swap
        .concentrated_transition
        .as_ref()
        .ok_or(ErrorCode::BrokenInvariant)?;
    let original = ordinary_plan.final_ordinary_point_nad(m)?;
    let native_rounding = installed != original;
    if native_rounding {
        require!(
            out == swap.quote.amount_out
                && installed.base_reserve.abs_diff(original.base_reserve)
                    < m.normalize_amount(1, m.base_side.asset_decimals)?
                && installed.quote_reserve.abs_diff(original.quote_reserve)
                    < m.normalize_amount(1, m.quote_side.asset_decimals)?
                && mark.abs_diff(swap.quote.end_price_e18) < EPS
                && simultaneous_price.abs_diff(swap.quote.end_price_e18) < EPS,
            ErrorCode::BrokenInvariant
        );
    } else {
        let (cache, geometry) = m.fit_curve_with(&mut solver, installed, center)?;
        let prices = m.execution_spot_prices_at(&geometry, installed)?;
        let q = &mut swap.quote;
        q.amount_out = out;
        q.gross_amount_out = out;
        q.fee.gross_amount_out = out;
        q.end_price_e18 = mark;
        q.reserve_end_price_e18 = prices.base_e18;
        q.reserve_end_quote_price_e18 = prices.quote_e18;
        q.post_success_volatility_nad = volatility_after_success_nad(
            q.decayed_volatility_nad,
            q.start_price_e18,
            prices.base_e18,
            m.config.amm.volatility_shock_cap_nad,
            m.config.amm.volatility_cap_nad,
        )?;
        swap.post_fee_curve_cache = Some(Box::new(cache));
        swap.concentrated_transition = Some(Box::new(transition));
    }
    Ok(HedgeQuote {
        swap,
        passive_out,
        passive_price,
        simultaneous_out,
        simultaneous_price,
        returned,
        cost,
        trader_crossings: passive.boundary_crossings,
        hedge_crossings,
        rounding,
        native_rounding,
    })
}
