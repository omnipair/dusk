// Included only in the pinned historical spot instructions' test builds.
// Both SPL transfers have zero transfer fee. The runner splices in the
// historical charge_fee calculation, leaving out the mint-account reads.
#[cfg(test)]
pub(crate) fn replay_spot(
    market: &mut Market,
    asset: MarketAsset,
    reserve_credit: u64,
    slot: u64,
) -> Result<(u64, u64, u64, u64, u64, u64, u64, u64)> {
    // HISTORICAL_BASE_FEE
    let charged = ChargedSwapInput {
        reserve_credit,
        // HISTORICAL_FEE_FIELD
        fee_credit: total_fee,
        amount_in_after_fee: reserve_credit - total_fee,
    };
    let pre = maybe_rebalance_hlp_before_quote(market, asset, charged.amount_in_after_fee, slot)?;
    let x = market.base_side.reserves.live_reserve;
    let y = market.quote_side.reserves.live_reserve;
    let supply = pre.fee_eligible_ylp_supply;
    let eligible = |vault: u64, receipt: &HlpRebalanceReceipt| {
        if receipt.ylp_mint_amount + receipt.ylp_burn_amount > 0 {
            receipt.current_swap_fee_eligible_ylp_shares
        } else {
            vault
        }
    };
    let b = eligible(market.base_hlp_vault.ylp_shares, &pre.receipts.base);
    let q = eligible(market.quote_hlp_vault.ylp_shares, &pre.receipts.quote);
    let out = quote(market, asset, charged.amount_in_after_fee)?;
    let config = SwapFeeConfig {
        protocol_fee_bps: 0,
        manager_fee_bps: 0,
        protocol_auction_split: Default::default(),
    };
    record_swap(market, asset, &charged, out, config, supply)?;
    // Use the instruction's actual post-swap function at each revision.
    // HISTORICAL_POST_SWAP
    if receipts.executes_token_changes() {
        for r in [&receipts.base, &receipts.quote] {
            if r.interest_paid > 0 {
                market
                    .side_mut(r.target_asset.opposite())?
                    .record_interest_credit(r.interest_paid, 0, 0, Default::default())?;
            }
        }
    } else {
        market.refresh_risk()?;
    }
    Ok((
        x,
        y,
        out,
        supply,
        b,
        q,
        receipts.base.interest_paid,
        receipts.quote.interest_paid,
    ))
}
