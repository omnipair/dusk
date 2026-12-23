use super::swap::InventorySettlement;
use crate::{
    errors::ErrorCode,
    state::*,
    transitions::{
        amm::{
            ConcentratedCurveGeometry, ConcentratedCurvePoint, ConcentratedIntegratedAmmQuote, PreparedSwap,
            SwapRequest,
        },
        flash_liquidation::LiquidationReads,
        lending::collateral_curve_base_price_e18,
        liquidity::{prepare_concentrated_hlp_transition_at_current_state, IntegratedCurveState, SwapCashPolicy},
        AmmSwapQuote, HlpRebalanceReceipt,
    },
};
use anchor_lang::prelude::*;

impl Market {
    // Only the EMA price, the settlement depth (`Risk::settlement_depth_nad`:
    // the depth EMA, never above the live depth) and the configured shape
    // define these coordinates, on the native curve: the EMA already observes any oracle adjustment of
    // the live market, so the reference never applies the oracle again. hLP
    // cash, claims and debt belong to real settlement, never this quote.
    // `scratch` holds the reference; a previous reference is refreshed in place.
    // The curve's geometry is returned with it, since the reference runtime
    // memoizes none.
    #[inline(never)]
    pub(crate) fn ema_liquidation_curve<'s>(
        &self,
        collateral_asset: MarketAsset,
        current_slot: u64,
        scratch: &'s mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
    ) -> Result<(&'s Market, IntegratedCurveState, ConcentratedCurveGeometry)> {
        let risk = reads.risk_at_slot(self, current_slot)?;
        let collateral_price = self.pessimistic_collateral_price_e18(collateral_asset, &risk, false);
        require_gt!(collateral_price, 0, ErrorCode::InvalidSettlementPrice);
        // The two symmetric EMAs are averaged independently; they are not
        // generally reciprocals. Use the same collateral direction as health,
        // and the lending curve's rounded-up reciprocal, so quote collateral
        // never executes above its health mark.
        let price = collateral_curve_base_price_e18(collateral_asset, collateral_price)?;
        let curve = reads.ema_curve(price, risk.settlement_depth_nad(), self.curve_policy()?)?;
        let (cache, point, geometry) = (curve.cache, curve.center, curve.geometry);
        let reference = self.liquidation_scratch(scratch);
        reference.oracle.policy.lambda_bps = 0;
        reference.oracle.runtime = self.oracle.runtime.native_reference();
        reference.amm.initialized = true;
        reference.amm.center_price_e18 = price;
        reference.amm.concentrated_curve_cache = cache;
        // These shares only affect the discarded virtual fee-compounding end.
        // The real prepared swap separately captures all fee/yield ownership.
        reference.base_hlp_vault.srlp_shares = 0;
        reference.quote_hlp_vault.srlp_shares = 0;
        let state = IntegratedCurveState {
            ordinary_base: point.base_reserve,
            ordinary_quote: point.quote_reserve,
            base_hlp_equity: 0,
            quote_hlp_equity: 0,
            base_hlp_quote_debt: 0,
            quote_hlp_base_debt: 0,
            ..IntegratedCurveState::default()
        };
        Ok((&*reference, state, geometry))
    }
}

impl SwapRequest {
    /// Quote only the synthetic EMA-price, settlement-depth liquidation curve.
    /// This deliberately avoids constructing the real hLP transition, so an
    /// insolvent hLP vault cannot block pricing its own terminal close.
    pub(crate) fn quote_ema_liquidation(
        self,
        market: &Market,
        scratch: &mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
    ) -> Result<AmmSwapQuote> {
        self.evaluate_ema_liquidation(market, scratch, reads, true)?
            .1
            .ok_or_else(|| ErrorCode::BrokenInvariant.into())
            .map(|quote| quote.as_swap_quote(self.asset_in))
    }

    /// The output of `quote_ema_liquidation`, for checks that only value the
    /// sale. The reference market is discarded, so the curve the sale would
    /// leave behind is not built. A sale far past the reserve, whose end has no
    /// representable price or cannot hold the configured shape, is worth what
    /// the curve pays for it instead of failing.
    pub(crate) fn ema_liquidation_output(
        self,
        market: &Market,
        scratch: &mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
    ) -> Result<u64> {
        Ok(self.evaluate_ema_liquidation(market, scratch, reads, false)?.0)
    }

    #[inline(never)]
    fn evaluate_ema_liquidation(
        self,
        market: &Market,
        scratch: &mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
        materialize_transition: bool,
    ) -> Result<(u64, Option<Box<ConcentratedIntegratedAmmQuote>>)> {
        let (reference, state, geometry) =
            market.ema_liquidation_curve(self.asset_in, self.current_slot, scratch, reads)?;
        let preliminary = reference.preliminary_swap_inputs_at_reference_price(
            self.asset_in,
            self.reserve_credit,
            self.current_slot,
            self.current_unix_timestamp,
            reference.dynamic_fee_pre_state(self.current_slot)?,
            reference.amm.center_price_e18,
        )?;
        let start = ConcentratedCurvePoint {
            base_reserve: state.ordinary_base,
            quote_reserve: state.ordinary_quote,
        };
        let start_price_e18 = reference.execution_spot_at(&geometry, start)?;
        reference.evaluate_concentrated_swap_with_mark(
            self.asset_in,
            self.reserve_credit,
            preliminary,
            &state,
            self.protocol_fee_bps,
            materialize_transition,
            Some((geometry, start_price_e18)),
        )
    }

    // This is an inventory settlement. Its virtual hLP endpoint/cache must
    // never be applied to the real pool. PreparedSwap enforces that distinction.
    pub(crate) fn prepare_ema_liquidation(
        self,
        market: &mut Market,
        scratch: &mut Option<Box<Market>>,
        reads: &mut LiquidationReads,
    ) -> Result<Box<PreparedSwap>> {
        market.accrue_interest_to_slot(self.current_slot)?;
        market.prepare_amm_for_swap(self.current_slot)?;
        // Same order as an ordinary swap: apply at most one earlier center
        // target before freezing the curve this liquidation trades on.
        market.advance_one_amm_controller_target(self.current_slot)?;
        reads.market_changed();
        let quote = self.quote_ema_liquidation(market, scratch, reads)?;
        let (eligibility, _) = market.swap_fee_eligibility(self.current_slot)?;
        Ok(Box::new(PreparedSwap {
            quoted_slot: self.current_slot,
            quote,
            base_pre_rebalance: HlpRebalanceReceipt {
                target_asset: MarketAsset::Base,
                ..Default::default()
            },
            quote_pre_rebalance: HlpRebalanceReceipt {
                target_asset: MarketAsset::Quote,
                ..Default::default()
            },
            fee_eligible_srlp_supply: eligibility.srlp_supply,
            interest_eligibility: eligibility,
            cash_policy: SwapCashPolicy::LiquidationQuote,
            funds_depth_refill: false,
            post_fee_curve_cache: None,
            // Real funding cash floors only; apply reconstructs after settlement.
            concentrated_transition: Some(Box::new(prepare_concentrated_hlp_transition_at_current_state(market)?)),
            inventory_settlement: Some(InventorySettlement {
                curve_revision: market.curve_revision,
                actual_start_price_e18: market
                    .current_concentrated_spot_price_e18()?
                    .ok_or(ErrorCode::BrokenInvariant)?,
            }),
        }))
    }
}
