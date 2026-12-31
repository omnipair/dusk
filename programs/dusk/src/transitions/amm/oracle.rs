//! Oracle-adjusted execution over Dusk's existing ownership ledger.
//!
//! Quotes certify the rounded shares/debts that settlement will expose.

use super::*;
use crate::math::op_gamm::BoundedOracleCurve;
use crate::transitions::liquidity::{
    materialized_hlp_endpoint, prepare_concentrated_hlp_transition_from_end, reconstruct_hlp_endpoint,
    IntegratedExactInQuote,
};

impl Market {
    /// One marginal mark for swaps, credit and hLP valuation. Zero mode
    /// executes the native calculation without consulting a feed.
    #[inline(always)]
    pub(crate) fn execution_spot_at(
        &self,
        geometry: &ConcentratedCurveGeometry,
        point: ConcentratedCurvePoint,
    ) -> Result<u128> {
        match self.bounded_curve()? {
            Some(curve) => curve.spot_price_e18(point),
            None => geometry.spot_price_e18_prevalidated(point),
        }
    }

    /// `execution_spot_at` with the quote price from the same reserves.
    #[inline(always)]
    pub(crate) fn execution_spot_prices_at(
        &self,
        geometry: &ConcentratedCurveGeometry,
        point: ConcentratedCurvePoint,
    ) -> Result<SpotPrices> {
        match self.bounded_curve()? {
            Some(curve) => SpotPrices::from_base_mark(curve.spot_price_e18(point)?),
            None => geometry.spot_prices_e18_prevalidated(point),
        }
    }

    #[inline(never)]
    fn oracle_ownership_endpoint(
        &self,
        state: IntegratedCurveState,
        input: u128,
        output: u128,
        asset_in: MarketAsset,
        mark: u128,
    ) -> Result<(IntegratedCurveState, ConcentratedCurvePoint)> {
        let cash = Self::oracle_cash_endpoint(state, input, output, asset_in)?;
        self.reprice_oracle_endpoint(cash, mark)
    }

    #[inline(always)]
    fn oracle_cash_endpoint(
        state: IntegratedCurveState,
        input: u128,
        output: u128,
        asset_in: MarketAsset,
    ) -> Result<IntegratedCurveState> {
        let mut cash = state;
        match asset_in {
            MarketAsset::Base => {
                cash.ordinary_base = cash
                    .ordinary_base
                    .checked_add(input)
                    .ok_or(ErrorCode::ReserveOverflow)?;
                cash.ordinary_quote = cash
                    .ordinary_quote
                    .checked_sub(output)
                    .ok_or(ErrorCode::InsufficientLiquidity)?;
            }
            MarketAsset::Quote => {
                cash.ordinary_quote = cash
                    .ordinary_quote
                    .checked_add(input)
                    .ok_or(ErrorCode::ReserveOverflow)?;
                cash.ordinary_base = cash
                    .ordinary_base
                    .checked_sub(output)
                    .ok_or(ErrorCode::InsufficientLiquidity)?;
            }
        }
        Ok(cash)
    }

    #[inline(never)]
    pub(super) fn reprice_oracle_endpoint(
        &self,
        cash: IntegratedCurveState,
        mark: u128,
    ) -> Result<(IntegratedCurveState, ConcentratedCurvePoint)> {
        let mut end = cash;
        let endpoint = reconstruct_hlp_endpoint(end)?;
        end.base_hlp_quote_debt = endpoint.base_hlp_quote_debt;
        end.quote_hlp_base_debt = endpoint.quote_hlp_base_debt;
        let plan = prepare_concentrated_hlp_transition_from_end(self, end, false, mark, 0, 0)?;
        // Price the trade at the spot-preserving point; consume scales it
        // into inventory, as the native quote does.
        let point = plan.trade_pricing_point_nad(self, end)?;
        Ok((end, point))
    }

    /// `end` settled in whole atoms, shares and debt steps, with its priced
    /// point, if that point still clears the bar the trade's output was
    /// certified against: never below the start or the no-trade baseline.
    #[inline(never)]
    pub(super) fn oracle_endpoint_within_certificate(
        &self,
        curve: &BoundedOracleCurve,
        trade: &IntegratedExactInQuote,
        end: IntegratedCurveState,
        mark: u128,
    ) -> Result<Option<(IntegratedCurveState, ConcentratedCurvePoint)>> {
        let (end, point) = self.reprice_oracle_endpoint(end, mark)?;
        let movement = curve.invariant_delta_bounds(trade.pricing_end, point)?.0;
        let clears = movement
            .checked_add(trade.oracle_slack_q56)
            .ok_or(ErrorCode::MarketMathOverflow)?
            >= 0;
        Ok(clears.then_some((end, point)))
    }

    #[inline(never)]
    pub(super) fn quote_oracle_integrated(
        &self,
        curve: &BoundedOracleCurve,
        state: IntegratedCurveState,
        geometry: &ConcentratedCurveGeometry,
        gross_input: u128,
        frozen_fee: u128,
        asset_in: MarketAsset,
        reference: Option<(u128, &mut Option<Box<IntegratedFrozenFeeQuote>>)>,
    ) -> Result<IntegratedFrozenFeeQuote> {
        require!(frozen_fee < gross_input, ErrorCode::InvalidSwapFeeBps);
        let input = gross_input - frozen_fee;
        let start = self.ordinary_curve_point_nad()?;
        let mark = curve.spot_price_e18(start)?;
        // Preparation gains belong to LPs. Neither a continuous ownership
        // reset nor its integer rounding may subsidize the next trade.
        let (baseline, rounded_baseline) = self.oracle_ownership_endpoint(state, 0, 0, asset_in, mark)?;
        let continuous_baseline = baseline
            .reconstructed_curve_point()?
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        let required = curve
            .invariant_delta_bounds(start, rounded_baseline)?
            .1
            .max(0)
            .max(curve.invariant_delta_bounds(start, continuous_baseline)?.1);
        let (book_base, book_quote) = state.book_ordinary()?;
        let (limit, quantum) = match asset_in {
            MarketAsset::Base => (state.ordinary_quote.min(book_quote), state.quote_atom_nad),
            MarketAsset::Quote => (state.ordinary_base.min(book_base), state.base_atom_nad),
        };
        // The split and full order share a starting point, ownership
        // baseline and output bounds. Certify both endpoints independently.
        if let Some((net, slot)) = reference {
            *slot = Some(Box::new(self.solve_oracle_order(
                curve, state, geometry, net, frozen_fee, asset_in, start, mark, required, quantum, limit,
            )?));
        }
        self.solve_oracle_order(
            curve, state, geometry, input, frozen_fee, asset_in, start, mark, required, quantum, limit,
        )
    }

    #[inline(never)]
    fn solve_oracle_order(
        &self,
        curve: &BoundedOracleCurve,
        state: IntegratedCurveState,
        geometry: &ConcentratedCurveGeometry,
        input: u128,
        frozen_fee: u128,
        asset_in: MarketAsset,
        start: ConcentratedCurvePoint,
        mark: u128,
        required: i128,
        quantum: u128,
        limit: u128,
    ) -> Result<IntegratedFrozenFeeQuote> {
        // A nonzero pricing offset forces with_pricing_point on every
        // successful plan. Its trade point is the reconstructed point before
        // scaling into inventory. Use it only for trial outputs. The accepted
        // output must still pass full ownership and debt settlement below.
        let translated = state.base_pricing_offset_nad != 0 || state.quote_pricing_offset_nad != 0;
        let mut last_endpoint = None;
        let (output, pricing_end, oracle_slack_q56) = curve.solve_output(
            start,
            input,
            quantum,
            asset_in == MarketAsset::Base,
            limit,
            required,
            |output| {
                if translated {
                    let cash = Self::oracle_cash_endpoint(state, input, output, asset_in)?;
                    return cash
                        .reconstructed_curve_point()?
                        .ok_or_else(|| ErrorCode::InsufficientLiquidity.into());
                }
                let endpoint = self.oracle_ownership_endpoint(state, input, output, asset_in, mark)?;
                last_endpoint = Some((output, endpoint));
                Ok(endpoint.1)
            },
        )?;
        let (end, verified_point) = match last_endpoint {
            Some((last, endpoint)) if last == output => endpoint,
            _ => self.oracle_ownership_endpoint(state, input, output, asset_in, mark)?,
        };
        require!(pricing_end == verified_point, ErrorCode::BrokenInvariant);
        let hlp = materialized_hlp_endpoint(end)?;
        let difference = |a: u128, b: u128| -> Result<i128> {
            let a = i128::try_from(a).map_err(|_| ErrorCode::MarketMathOverflow)?;
            let b = i128::try_from(b).map_err(|_| ErrorCode::MarketMathOverflow)?;
            a.checked_sub(b).ok_or_else(|| ErrorCode::MarketMathOverflow.into())
        };
        Ok(IntegratedFrozenFeeQuote {
            total_fee: frozen_fee,
            amount_in_after_fee: input,
            executable: IntegratedExactInQuote {
                oracle_slack_q56,
                amount_out: output,
                end,
                hlp,
                base_hlp_quote_debt_delta: difference(hlp.base_hlp_quote_debt, state.base_hlp_quote_debt)?,
                quote_hlp_base_debt_delta: difference(hlp.quote_hlp_base_debt, state.quote_hlp_base_debt)?,
                pricing_end,
                curve: ConcentratedCurveQuote {
                    amount_in: input,
                    amount_out: output,
                    end: ConcentratedCurvePoint {
                        base_reserve: end.ordinary_base,
                        quote_reserve: end.ordinary_quote,
                    },
                    end_branch: geometry.branch(pricing_end),
                    // Native branch crossings are diagnostic only; the OP
                    // integrator independently traverses every shape boundary.
                    boundary_crossings: 0,
                },
            },
        })
    }
}
