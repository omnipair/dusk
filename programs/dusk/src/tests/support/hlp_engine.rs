#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HlpTrackingReference {
    pub(crate) principal_nav_nad: i128,
    pub(crate) loss_budget_nad: u128,
    /// Frozen public-borrow interest only; never an hLP-funding claim.
    pub(crate) base_unrealized_interest: u64,
    /// Frozen public-borrow interest only; never an hLP-funding claim.
    pub(crate) quote_unrealized_interest: u64,
    pub(crate) start_srlp_shares: u64,
    pub(crate) start_srlp_supply: u64,
}

pub(crate) fn hlp_end_to_end_tracking_delta(
    market: &Market,
    receipt: HlpRebalanceReceipt,
    final_prices: HlpCurvePrices,
) -> Result<i128> {
    let tracking = HlpTrackingReference {
        principal_nav_nad: receipt.tracking_start_nav_nad,
        loss_budget_nad: receipt.tracking_loss_budget_nad,
        base_unrealized_interest: receipt.tracking_base_unrealized_interest,
        quote_unrealized_interest: receipt.tracking_quote_unrealized_interest,
        start_srlp_shares: receipt.tracking_start_srlp_shares,
        start_srlp_supply: receipt.tracking_start_srlp_supply,
    };
    let values = current_hlp_inventory_values_nad_with_prices(market, receipt.target_asset, final_prices)?;
    let collateral = values
        .target_inventory_value_nad
        .checked_add(values.opposite_inventory_value_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let final_principal_nav_nad = signed_value_difference(collateral, values.debt_value_nad)?;
    let (_, _, tracking_delta_nad) = hlp_tracking_deltas_nad(
        market,
        receipt.target_asset,
        final_prices,
        final_principal_nav_nad,
        tracking,
    )?;
    tracking_delta_nad
        .checked_sub(receipt.tracking_retained_contribution_nad)
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

fn hlp_interest_claims_for_shares(
    base_unrealized_interest: u64,
    quote_unrealized_interest: u64,
    srlp_shares: u64,
    srlp_supply: u64,
) -> Result<(u64, u64)> {
    if srlp_shares == 0 {
        return Ok((0, 0));
    }
    require!(srlp_supply > 0, ErrorCode::BrokenInvariant);
    if base_unrealized_interest == 0 && quote_unrealized_interest == 0 {
        return Ok((0, 0));
    }
    let base_claim = u64::try_from(mul_div_u128(
        base_unrealized_interest as u128,
        srlp_shares as u128,
        srlp_supply as u128,
    )?)
    .map_err(|_| ErrorCode::MarketMathOverflow)?;
    let quote_claim = u64::try_from(mul_div_u128(
        quote_unrealized_interest as u128,
        srlp_shares as u128,
        srlp_supply as u128,
    )?)
    .map_err(|_| ErrorCode::MarketMathOverflow)?;
    Ok((base_claim, quote_claim))
}

fn signed_asset_value_in_target_nad_with_prices(
    market: &Market,
    prices: HlpCurvePrices,
    asset: MarketAsset,
    amount: i128,
    target_asset: MarketAsset,
) -> Result<i128> {
    let magnitude = u64::try_from(amount.unsigned_abs()).map_err(|_| ErrorCode::MarketMathOverflow)?;
    let value = i128::try_from(asset_value_in_target_nad_with_prices(
        market,
        prices,
        asset,
        magnitude,
        target_asset,
    )?)
    .map_err(|_| ErrorCode::MarketMathOverflow)?;
    if amount < 0 {
        value.checked_neg().ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    } else {
        Ok(value)
    }
}

fn hlp_frozen_interest_claim_delta_value_nad(
    market: &Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
    tracking: HlpTrackingReference,
) -> Result<i128> {
    let vault = match target_asset {
        MarketAsset::Base => &market.base_hlp_vault,
        MarketAsset::Quote => &market.quote_hlp_vault,
    };
    let final_srlp_supply = market.base_side.shares.srlp_supply;
    require_eq!(
        final_srlp_supply,
        market.quote_side.shares.srlp_supply,
        ErrorCode::BrokenInvariant
    );
    let (base_public_claim, quote_public_claim) = hlp_interest_claims_for_shares(
        tracking.base_unrealized_interest,
        tracking.quote_unrealized_interest,
        vault.srlp_shares,
        final_srlp_supply,
    )?;
    let (start_base_public_claim, start_quote_public_claim) = hlp_interest_claims_for_shares(
        tracking.base_unrealized_interest,
        tracking.quote_unrealized_interest,
        tracking.start_srlp_shares,
        tracking.start_srlp_supply,
    )?;
    let base_delta = i128::from(base_public_claim)
        .checked_sub(i128::from(start_base_public_claim))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let quote_delta = i128::from(quote_public_claim)
        .checked_sub(i128::from(start_quote_public_claim))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    signed_asset_value_in_target_nad_with_prices(market, prices, MarketAsset::Base, base_delta, target_asset)?
        .checked_add(signed_asset_value_in_target_nad_with_prices(
            market,
            prices,
            MarketAsset::Quote,
            quote_delta,
            target_asset,
        )?)
        .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
}

fn hlp_tracking_deltas_nad(
    market: &Market,
    target_asset: MarketAsset,
    prices: HlpCurvePrices,
    final_principal_nav_nad: i128,
    tracking: HlpTrackingReference,
) -> Result<(i128, i128, i128)> {
    let principal_delta = final_principal_nav_nad
        .checked_sub(tracking.principal_nav_nad)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let claim_delta = hlp_frozen_interest_claim_delta_value_nad(market, target_asset, prices, tracking)?;
    let combined_delta = principal_delta
        .checked_add(claim_delta)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    Ok((principal_delta, claim_delta, combined_delta))
}

impl HlpTerminalWaterfallPlan {
    pub(crate) fn reference_recovery(self) -> u64 {
        self.reference_recovery_in_borrowed
    }
}

impl Market {
    pub(crate) fn quote_hlp_flash_recovery(
        &self,
        target: MarketAsset,
        collateral_fee: crate::transitions::LeverageCollateralFee,
        payment_fee: crate::transitions::LeverageCollateralFee,
    ) -> Result<HlpFlashQuote> {
        self.price_hlp_flash_recovery(target, collateral_fee, payment_fee).map(|(quote, _)| quote)
    }

    /// Deposits `backing` and the settlement rounding an entry pays on top, so
    /// a fixture's vault is backed by exactly `backing`.
    pub(crate) fn deposit_hlp_backing(&mut self, target_asset: MarketAsset, backing: u64) -> Result<SingleSidedLiquidityReceipt> {
        let rounding = self.entry_rounding(target_asset, current_hlp_curve_prices(self)?)?.total();
        self.deposit_single_sided(target_asset, backing + rounding, 1)
    }

    /// A vault residual is pending and the next swap could settle it.
    pub(crate) fn share_move_needs_rebuild(&self) -> Result<bool> {
        Ok(self.hlp_residual_pending()? && self.ordinary_book()?.is_some())
    }

    /// The entry preview without the hLP prefix.
    pub(crate) fn preview_add_liquidity(&self, base: u64, quote: u64) -> Result<crate::transitions::AddLiquidityReceipt> {
        self.preview_add_liquidity_with(base, quote, false)
    }

    /// The seed compound without the hLP prefix.
    pub(crate) fn compound_junior_seed(&mut self) -> Result<crate::transitions::AddLiquidityReceipt> {
        self.compound_junior_seed_with(false)
    }

    /// The junior archive's redemption without the hLP prefix.
    pub(crate) fn settle_junior_archive_residual(&mut self, observation: Option<(u64, &[AccountInfo])>) -> Result<u64> {
        self.settle_junior_archive_residual_with(observation, false)
    }

    /// An srLP entry as the handler runs it given the hLP prefix: a pending
    /// vault residual settles before the entry and after it.
    pub(crate) fn add_liquidity_with_prefix(&mut self, base: u64, quote: u64) -> Result<crate::transitions::AddLiquidityReceipt> {
        self.rebuild_for_share_move(true)?;
        let receipt = self.add_liquidity_with(base, quote, true)?;
        self.rebuild_for_share_move(true)?;
        Ok(receipt)
    }

    /// An srLP exit as the handler runs it given the hLP prefix.
    pub(crate) fn remove_liquidity_with_prefix(&mut self, srlp_amount: u64) -> Result<crate::transitions::RemoveLiquidityReceipt> {
        self.rebuild_for_share_move(true)?;
        let receipt = self.remove_liquidity_with(srlp_amount, true)?;
        self.rebuild_for_share_move(true)?;
        Ok(receipt)
    }
}

pub(crate) use installed_hedge::observe_hedge;

impl ConcentratedHlpTransition {
    pub(crate) fn assert_installed(&self, market: &Market) {
        assert_eq!(market.base_hlp_vault.srlp_shares, self.final_base_srlp_shares);
        assert_eq!(market.quote_hlp_vault.srlp_shares, self.final_quote_srlp_shares);
        assert_eq!(market.base_hlp_vault.debt_shares, self.final_base_debt_shares);
        assert_eq!(market.quote_hlp_vault.debt_shares, self.final_quote_debt_shares);
    }
}

fn hlp_exact_nav(market: &Market, target_asset: MarketAsset, prices: HlpCurvePrices) -> Result<u128> {
    Ok(hlp_nav_bounds(market, target_asset, prices)?.0)
}
