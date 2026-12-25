//! Endpoint-valued fee compounding with distinct senior/junior ownership.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct CompoundedTrancheFee {
    pub asset: MarketAsset,
    pub amount: u64,
    pub claimable_lp: u64,
    pub price: u128,
}

impl Market {
    /// The price to share out a compounded fee at: `fee.price` is the price
    /// before it.
    ///
    /// The fee moves the price as it goes in, a lot where a fee kept from the
    /// output is larger than the reserve the trade leaves. Shared at the price
    /// before it, that move is a loss, and the ordinary LPs carry it for junior
    /// and for the vault that takes its part in the other token. So the fee is
    /// shared at the price the pool has with it: a first sharing at a price the
    /// fee has not passed ends at or beyond that price, and the second, at the
    /// price the first ended at, costs the ordinary LPs nothing.
    ///
    /// An input fee is a part of the reserve it joins, so its first sharing
    /// takes `fee.price`. An output fee can be many times its reserve, where a
    /// vault's part at `fee.price` can be more than the pool has. Its first
    /// sharing takes the price with the whole fee in the pool.
    #[inline(never)]
    pub(super) fn compounded_fee_price_e18(
        &self,
        state: &IntegratedCurveState,
        end: &IntegratedCurveState,
        mut fee: CompoundedTrancheFee,
        asset_in: MarketAsset,
        solver: &mut Option<ConcentratedCurveSolver>,
    ) -> Result<u128> {
        let mut trial = Box::new(*end);
        if fee.asset != asset_in {
            let amount = self.normalize_amount(u128::from(fee.amount), self.side(fee.asset).asset_decimals)?;
            let reserve = match fee.asset {
                MarketAsset::Base => &mut trial.ordinary_base,
                MarketAsset::Quote => &mut trial.ordinary_quote,
            };
            *reserve = reserve.checked_add(amount).ok_or(ErrorCode::ReserveOverflow)?;
            fee.price = self.fitted_spot_e18(&trial, solver)?;
            *trial = *end;
        }
        self.apply_compounded_tranche_fee(state, &mut trial, fee)?;
        self.fitted_spot_e18(&trial, solver)
    }

    /// Compounds a priced `fee` into the quoted trade endpoint, or returns
    /// `false` and leaves the endpoint as the trade certified it.
    ///
    /// On an oracle market the output was certified against the endpoint
    /// settled without the fee. With the fee in it, the vaults settle again in
    /// whole shares, debt steps and atoms, and that settlement can land up to
    /// a few atoms on the other side of the one certified: more than a fee of
    /// an atom or two adds. Where it would leave the priced point below the
    /// trade's bar, the fee is not compounded; the caller pays it out as a
    /// claimable fee instead, so the swap settles on its certified endpoint
    /// and no settlement rounding pays for its output. `certified` receives
    /// the compounded endpoint's priced point otherwise.
    #[inline(never)]
    pub(super) fn compound_quoted_fee(
        &self,
        state: &IntegratedCurveState,
        quote: &mut IntegratedFrozenFeeQuote,
        fee: CompoundedTrancheFee,
        mark: u128,
        certified: &mut Option<ConcentratedCurvePoint>,
    ) -> Result<bool> {
        let mut end = quote.executable.end;
        self.apply_compounded_tranche_fee(state, &mut end, fee)?;
        if let Some(curve) = self.bounded_curve()? {
            let Some((repriced, point)) =
                self.oracle_endpoint_within_certificate(&curve, &quote.executable, end, mark)?
            else {
                return Ok(false);
            };
            end = repriced;
            *certified = Some(point);
        }
        quote.executable.end = end;
        quote.refresh_hlp_endpoint(state)?;
        Ok(true)
    }

    /// Spot of the curve fitted through `state`'s priced point.
    fn fitted_spot_e18(
        &self,
        state: &IntegratedCurveState,
        solver: &mut Option<ConcentratedCurveSolver>,
    ) -> Result<u128> {
        let point = if state.uses_book_hedge() {
            state
                .reconstructed_curve_point()?
                .ok_or(ErrorCode::InsufficientLiquidity)?
        } else {
            ConcentratedCurvePoint {
                base_reserve: state.ordinary_base,
                quote_reserve: state.ordinary_quote,
            }
        };
        if let Some(curve) = self.bounded_curve()? {
            return curve.spot_price_e18(point);
        }
        let (_, geometry) = self.fit_curve_with(solver, point, self.current_curve_center_price_e18()?)?;
        geometry.spot_price_e18_prevalidated(point)
    }

    // Separate SBF frame: the swap evaluator already holds both curve quotes.
    #[inline(never)]
    pub(super) fn apply_compounded_tranche_fee(
        &self,
        state: &IntegratedCurveState,
        end: &mut IntegratedCurveState,
        input: CompoundedTrancheFee,
    ) -> Result<()> {
        let CompoundedTrancheFee {
            asset: fee_asset,
            amount: compounded_fee_debit,
            claimable_lp: claimable_lp_fee,
            price: end_price_e18,
        } = input;
        if !self.side(fee_asset).fees.junior.initialized {
            let amount = self.normalize_amount(compounded_fee_debit as u128, self.side(fee_asset).asset_decimals)?;
            apply_compounded_srlp_fee_to_end(
                *state,
                end,
                fee_asset == MarketAsset::Base,
                amount,
                end_price_e18,
                self.base_side.shares.srlp_supply,
                self.base_hlp_vault.srlp_shares,
                self.quote_hlp_vault.srlp_shares,
                amount,
            )?;
        } else {
            let mut carry = self.side(fee_asset).fees.junior.carry;

            // Settlement publishes claimable fees first, then compounds the
            // remaining LP allocation using the same indivisible-atom carry.
            carry.allocate(
                claimable_lp_fee,
                crate::transitions::tranches::TrancheRevenueSource::SwapFee,
                &self.tranches,
                self.tranche_policy.junior_income_share_bps,
            )?;
            let allocation = carry.allocate(
                compounded_fee_debit,
                crate::transitions::tranches::TrancheRevenueSource::SwapFee,
                &self.tranches,
                self.tranche_policy.junior_income_share_bps,
            )?;
            let capitalized_fee = compounded_fee_debit - allocation.rebuild_seed;
            let total = self.base_side.shares.srlp_supply;
            let senior = self.tranches.senior_reserve_shares(total)?;
            let active_hlp = (if state.frozen_hlp_mask & 1 == 0 {
                self.base_hlp_vault.srlp_shares
            } else {
                0
            })
            .checked_add(if state.frozen_hlp_mask & 2 == 0 {
                self.quote_hlp_vault.srlp_shares
            } else {
                0
            })
            .ok_or(ErrorCode::SupplyOverflow)?;
            let static_supply = total.checked_sub(active_hlp).ok_or(ErrorCode::SupplyUnderflow)?;
            let static_senior = static_supply
                .checked_sub(self.tranches.junior_reserve_shares)
                .ok_or(ErrorCode::SupplyUnderflow)?;
            let value = |state: &IntegratedCurveState| -> Result<u128> {
                let (base, quote) = state.book_ordinary()?;
                Price::value_at(base, end_price_e18, Rounding::Down)?
                    .checked_add(quote)
                    .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
            };
            let before = value(end)?;
            apply_compounded_srlp_fee_to_end(
                *state,
                end,
                fee_asset == MarketAsset::Base,
                self.normalize_amount(capitalized_fee as u128, self.side(fee_asset).asset_decimals)?,
                end_price_e18,
                senior,
                self.base_hlp_vault.srlp_shares,
                self.quote_hlp_vault.srlp_shares,
                self.normalize_amount(allocation.senior as u128, self.side(fee_asset).asset_decimals)?,
            )?;
            let after = value(end)?;
            let senior_fee = self.normalize_amount(allocation.senior as u128, self.side(fee_asset).asset_decimals)?;
            let senior_fee_value = if fee_asset == MarketAsset::Base {
                Price::value_at(senior_fee, end_price_e18, Rounding::Down)?
            } else {
                senior_fee
            };
            let carry_q64 = self.tranches.junior_compound_carry_q64;
            let (new_static, carry_q64) =
                if static_senior == 0 || self.tranches.junior_reserve_shares == 0 || capitalized_fee == 0 {
                    (static_supply, carry_q64)
                } else {
                    // Preserve sub-atom senior value before dividing. Flooring it to
                    // whole numeraire atoms on each swap also biases junior's price.
                    let precision = before
                        .max(after)
                        .max(senior_fee_value)
                        .leading_zeros()
                        .saturating_sub(1)
                        .min(64);
                    let senior_value = mul_div_u128(before << precision, static_senior as u128, static_supply as u128)?
                        .checked_add(mul_div_u128(
                            senior_fee_value << precision,
                            static_senior as u128,
                            senior as u128,
                        )?)
                        .ok_or(ErrorCode::MarketMathOverflow)?;
                    // Senior keeps its share count, so the rounding of the new
                    // static supply falls entirely on junior. Neither rounding
                    // direction may repeat per swap: a ceiling lets dust swaps
                    // move senior principal to junior, and a bare floor strips
                    // junior a share per swap. Floor the whole shares and carry
                    // the Q64 fraction, settling a share once it accumulates.
                    let exact_q64 = mul_div_u128(u128::from(static_senior) << 64, after << precision, senior_value)?;
                    let carried = u128::from(exact_q64 as u64) + u128::from(carry_q64);
                    let whole = (exact_q64 >> 64)
                        .checked_add(carried >> 64)
                        .ok_or(ErrorCode::SupplyOverflow)?;
                    (
                        u64::try_from(whole).map_err(|_| ErrorCode::SupplyOverflow)?,
                        carried as u64,
                    )
                };
            let new_junior = new_static
                .checked_sub(static_senior)
                .ok_or(ErrorCode::SupplyUnderflow)?;
            // At zero junior there is no receipt to compound into. The same
            // reserved seed custody lane used for collected fees holds its half.
            end.junior_compound = Some((
                self.tranches.junior_reserve_shares,
                new_junior,
                fee_asset.code(),
                carry.swap_remainder_bps,
                carry_q64,
            ));
            end.junior_seed_compound = allocation.rebuild_seed;
        }
        Ok(())
    }
}

impl Market {
    /// Reprice only ownership after the enclosing swap settled a loss or used
    /// reference inventory. The trader's already executed exchange is unchanged.
    #[inline(never)]
    pub(super) fn prepare_post_settlement_compounding(
        &mut self,
        asset: MarketAsset,
        amount: u64,
        asset_in: MarketAsset,
    ) -> Result<super::super::liquidity::ConcentratedHlpTransition> {
        let state = self.integrated_curve_state_nad()?;
        let mut end = state;
        let price = self
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::BrokenInvariant)?;
        let mut fee = CompoundedTrancheFee {
            asset,
            amount,
            claimable_lp: 0,
            price,
        };
        fee.price = self.compounded_fee_price_e18(&state, &end, fee, asset_in, &mut None)?;
        self.apply_compounded_tranche_fee(&state, &mut end, fee)?;
        self.side_mut(asset).credit_reserve(amount, true)?;
        super::super::liquidity::prepare_concentrated_hlp_transition_from_end(self, end, false, price, 0, 0)
    }
}

#[cfg(test)]
mod tests {
    include!("../../tests/transitions/amm_compounded_fees.rs");
}
