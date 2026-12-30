// Native implementation of leveraged spot depth for a fixed cohort.
// Keep this in the test harness while inventory and recovery policy are open.
use super::*;
use crate::transitions::liquidity::prepare_concentrated_hlp_transition_from_end;

pub(super) struct DepthSwap {
    pub prepared: Box<PreparedSwap>,
    /// Target atoms by vault. A negative loss recovers inventory on a reversal.
    pub losses: [i128; 2],
    pub crossings: u8,
    pub ordinary_out: u64,
    pub ordinary_end_price: u128,
}

/// Local to a series of swaps with unchanged receipt holders. This is
/// simulation state, never instruction data or a field in a market account.
pub(super) struct DepthCohort {
    revision: u64,
    receipts: [u64; 2],
    outstanding: [u64; 2],
}

impl DepthCohort {
    pub(super) fn new(m: &Market) -> Result<Self> {
        // Never attribute an earlier loss or funding offset to these vaults.
        require!(
            m.amm.hlp_funding_base_pricing_offset_nad == 0 && m.amm.hlp_funding_quote_pricing_offset_nad == 0,
            ErrorCode::HlpSettlementUnavailable
        );
        Ok(Self {
            revision: m.curve_revision,
            receipts: [m.base_hlp_vault.hlp_supply, m.quote_hlp_vault.hlp_supply],
            outstanding: [0; 2],
        })
    }

    pub(super) fn execute(&mut self, m: &mut Market, req: SwapRequest) -> Result<DepthSwap> {
        let mut route = req.prepare_with_hlp_depth(m, self)?;
        let mut remaining = self.outstanding;
        for (amount, loss) in remaining.iter_mut().zip(route.losses) {
            *amount = u64::try_from(i128::from(*amount) + loss).map_err(|_| ErrorCode::BrokenInvariant)?;
        }
        route
            .prepared
            .finalize_state(m, req.current_slot, req.protocol_fee_bps, Default::default())?;
        self.revision = m.curve_revision;
        self.outstanding = remaining;
        Ok(route)
    }
}

impl SwapRequest {
    /// Use the active vaults' actual LP shares for price movement. The
    /// ordinary holders keep the full value of their own curve execution.
    pub(super) fn prepare_with_hlp_depth(self, market: &mut Market, cohort: &DepthCohort) -> Result<DepthSwap> {
        require!(
            cohort.revision == market.curve_revision
                && cohort.receipts == [market.base_hlp_vault.hlp_supply, market.quote_hlp_vault.hlp_supply],
            ErrorCode::HlpSettlementUnavailable
        );
        let prepared = self.prepare_ordinary_reference(market)?;
        let mut result = DepthSwap {
            ordinary_out: prepared.quote.amount_out,
            ordinary_end_price: prepared.quote.reserve_end_price_e18,
            prepared,
            losses: [0; 2],
            crossings: 0,
        };
        let shares = [market.base_hlp_vault.srlp_shares, market.quote_hlp_vault.srlp_shares];
        let active = u128::from(shares[0]) + u128::from(shares[1]);
        if active == 0 {
            return Ok(result);
        }
        // Only native spot trades on healthy vaults in the first prototype.
        // Do not substitute this path for recovery, oracle or funding settlement.
        let current = &mut result.prepared;
        require!(
            market.oracle.policy.lambda_bps == 0
                && market.amm.frozen_hlp_mask == 0
                && !market.hlp_funding_accrued()?
                && current.quote.recovery.bonus_output == 0,
            ErrorCode::HlpSettlementUnavailable
        );
        let supply = u128::from(market.base_side.shares.srlp_supply);
        let ordinary = supply.checked_sub(active).ok_or(ErrorCode::BrokenInvariant)?;
        require!(ordinary > 0, ErrorCode::InsufficientLiquidity);
        let input = self.asset_in;
        let output = input.opposite();
        let i = usize::from(input == MarketAsset::Quote);
        let dir = if i == 0 {
            ConcentratedCurveDirection::BaseToQuote
        } else {
            ConcentratedCurveDirection::QuoteToBase
        };
        let in_dec = market.side(input).asset_decimals;
        let out_dec = market.side(output).asset_decimals;
        let net = market.normalize_amount(u128::from(current.quote.fee.amount_in_for_quote), in_dec)?;
        let point = market.ordinary_curve_point_nad()?;
        let geom = market.oracle.runtime.geometry(market.amm.concentrated_curve_cache)?;

        // Homogeneity lets all LPs trade in parallel on the prepared geometry.
        // Round the ordinary input up, then expand its output by the actual
        // input ratio. The same segment crossings price the entire trade.
        let mut end = market.integrated_curve_state_nad()?;
        let (mut base, mut quote) = end.book_ordinary()?;
        let mut part = mul_div_ceil_u128(net, ordinary, supply)?;
        let mut traded = geom.quote_exact_in_prevalidated(point, part, dir)?;
        // The active share can shrink substantially when the input vault
        // dominates. Predict its post-trade weight and how much of the
        // endpoint still fits the ordinary inventory. Take the shallower
        // estimate. This costs at most one more piecewise evaluation.
        let estimate = mul_div_u128(traded.amount_out, net, part)?;
        let (input_book, output_book, input_equity, output_equity, output_end) = if i == 0 {
            (
                base,
                quote,
                end.base_hlp_equity,
                end.quote_hlp_equity,
                traded.end.quote_reserve,
            )
        } else {
            (
                quote,
                base,
                end.quote_hlp_equity,
                end.base_hlp_equity,
                traded.end.base_reserve,
            )
        };
        let x = input_book.checked_add(net).ok_or(ErrorCode::MarketMathOverflow)?;
        let y = output_book
            .checked_sub(estimate)
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        require!(y > 0, ErrorCode::InsufficientLiquidity);
        let projected = ordinary
            .checked_add(mul_div_u128(ordinary, input_equity, x)?)
            .and_then(|v| v.checked_add(mul_div_u128(ordinary, output_equity, y).ok()?))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let backed = mul_div_u128(projected, y.min(output_end), output_end)?;
        if backed < supply {
            part = mul_div_ceil_u128(net, ordinary, backed.max(ordinary))?;
            traded = geom.quote_exact_in_prevalidated(point, part, dir)?;
        }
        let full = mul_div_u128(traded.amount_out, net, part)?;
        let out = market.denormalize_amount_floor(full, out_dec)?;
        if out <= result.ordinary_out {
            return Ok(result);
        }
        require!(
            out <= market.side(output).reserves.cash_reserve,
            ErrorCode::InsufficientLiquidity
        );
        result.crossings = traded.boundary_crossings;

        // Maintain the ordinary holders' invariant on *all* of their inventory.
        // Once the two points diverge, using the executable subset to cost
        // the hedge would ignore prior inventory when the direction reverses.
        let book = ConcentratedCurvePoint {
            base_reserve: base,
            quote_reserve: quote,
        };
        let (hedge, reference) = if point == book {
            (geom, result.ordinary_out)
        } else {
            let (_, g) = market.fit_curve_with(&mut None, book, market.current_curve_center_price_e18()?)?;
            let raw = g.quote_exact_in_prevalidated(book, net, dir)?.amount_out;
            (g, market.denormalize_amount_floor(raw, out_dec)?)
        };
        let weight = u128::from(shares[1 - i]);
        let gap = u128::from(out.abs_diff(reference));
        // Split the difference by each vault's actual participation. Debit
        // upward, credit downward. Ordinary LPs retain all rounding dust.
        let net_atoms = current.quote.fee.amount_in_for_quote;
        let floor_in = net_atoms.saturating_sub(cohort.outstanding[i]);
        let output_loss = if out >= reference {
            i128::try_from(mul_div_ceil_u128(gap, weight, active)?).map_err(|_| ErrorCode::MarketMathOverflow)?
        } else {
            // A reversal can return at most each vault's own prior debits.
            // If the input vault needs less, let the output vault recover
            // the rest up to its own limit. Leave any surplus to ordinary LPs.
            let cap = u128::from(cohort.outstanding[1 - i]).min(gap);
            let mut refund = mul_div_u128(gap, weight, active)?.min(cap);
            if refund < cap && floor_in > 0 {
                let min_input = market.normalize_amount(u128::from(floor_in), in_dec)?;
                let released = hedge.quote_exact_in_prevalidated(book, min_input, dir)?.amount_out;
                let available = market.denormalize_amount_floor(released, out_dec)?.saturating_sub(out);
                refund = refund.max(u128::from(available).min(cap));
            }
            -i128::try_from(refund).map_err(|_| ErrorCode::MarketMathOverflow)?
        };
        let ordinary_out = u128::from(out)
            .checked_add_signed(-output_loss)
            .ok_or(ErrorCode::BrokenInvariant)?;
        let curve_out = market.normalize_amount(ordinary_out, out_dec)?;
        let paid_in = if ordinary_out == u128::from(reference) {
            net_atoms
        } else {
            let needed = hedge.quote_exact_out(book, curve_out, dir)?.amount_in;
            market.denormalize_amount_ceil(needed, in_dec)?.max(floor_in)
        };
        let book_in = market.normalize_amount(u128::from(paid_in), in_dec)?;
        result.losses[i] = i128::from(paid_in) - i128::from(net_atoms);
        result.losses[1 - i] = output_loss;
        let cash_out = market.normalize_amount(u128::from(out), out_dec)?;
        let (bin, bout, ein, eout) = if i == 0 {
            (
                &mut base,
                &mut quote,
                &mut end.base_hlp_equity,
                &mut end.quote_hlp_equity,
            )
        } else {
            (
                &mut quote,
                &mut base,
                &mut end.quote_hlp_equity,
                &mut end.base_hlp_equity,
            )
        };
        *bin = bin.checked_add(book_in).ok_or(ErrorCode::MarketMathOverflow)?;
        *bout = bout.checked_sub(curve_out).ok_or(ErrorCode::InsufficientLiquidity)?;
        *ein = ein
            .checked_add(net)
            .and_then(|v| v.checked_sub(book_in))
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        *eout = eout
            .checked_add(curve_out)
            .and_then(|v| v.checked_sub(cash_out))
            .ok_or(ErrorCode::InsufficientLiquidity)?;

        // Separate the actual inventory from its executable subset. Never
        // price more than either real balance. The excess remains owned and
        // redeemable by ordinary LPs. The existing refill rule remains active.
        let inventory = ConcentratedCurvePoint {
            base_reserve: base,
            quote_reserve: quote,
        };
        let priced = traded.end.within_inventory(inventory)?;
        end.ordinary_base = base;
        end.ordinary_quote = quote;
        end.ordinary_base_book_offset = 0;
        end.ordinary_quote_book_offset = 0;
        (end.base_pricing_offset_nad, end.quote_pricing_offset_nad) = pricing_offsets_within(priced, inventory)?;
        let mark = market.execution_spot_prices_at(&geom, traded.end)?.base_e18;
        let transition = prepare_concentrated_hlp_transition_from_end(market, end, false, mark, 0, 0)?;
        let installed = transition.final_ordinary_point_nad(market)?;
        let (cache, geometry) =
            market.fit_curve_with(&mut None, installed, market.current_curve_center_price_e18()?)?;
        let prices = market.execution_spot_prices_at(&geometry, installed)?;
        let q = &mut current.quote;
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
            market.config.amm.volatility_shock_cap_nad,
            market.config.amm.volatility_cap_nad,
        )?;
        current.post_fee_curve_cache = Some(Box::new(cache));
        current.concentrated_transition = Some(Box::new(transition));
        Ok(result)
    }
}
