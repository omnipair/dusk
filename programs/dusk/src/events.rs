use crate::{
    errors::ErrorCode,
    state::{Debt, Market, MarketAsset, MarketConfig},
    transitions::{lending::SidePrices, AmmSwapQuote, HlpRebalanceReceipt, LeverageSwapFeeCredit, LeverageSwapQuote},
};
use anchor_lang::prelude::*;

#[derive(AnchorSerialize, AnchorDeserialize)]
pub struct MarketEventMetadata {
    pub signer: Pubkey,
    pub market: Pubkey,
    pub slot: u64,
}

impl MarketEventMetadata {
    pub fn new(signer: Pubkey, market: Pubkey) -> Result<Self> {
        Ok(Self::at_slot(signer, market, Clock::get()?.slot))
    }

    pub const fn at_slot(signer: Pubkey, market: Pubkey, slot: u64) -> Self {
        Self { signer, market, slot }
    }
}

#[event]
pub struct MarketCreated {
    pub market: Pubkey,
    pub base_mint: Pubkey,
    pub quote_mint: Pubkey,
    pub srlp_mint: Pubkey,
    pub base_collateral_vault: Pubkey,
    pub quote_collateral_vault: Pubkey,
    pub base_hlp_mint: Pubkey,
    pub quote_hlp_mint: Pubkey,
    pub target_hlp_leverage_bps: u16,
    pub swap_fee_bps: u16,
    pub config: MarketConfig,
    pub operator: Pubkey,
    pub operator_revenue_recipient: Pubkey,
    pub operator_interest_share_bps: u16,
    pub protocol_interest_markup_bps: u16,
    /// Initial policy; an empty policy identifies an oracleless launch.
    pub oracle: crate::state::OraclePolicy,
    pub params_hash: [u8; 32],
    pub initial_liquidity_authority: Pubkey,
    pub launch_reference_price_e18: u128,
    pub launch_fee_progress_offset: u16,
    pub version: u8,
    pub metadata: MarketEventMetadata,
    /// Asset mint decimals, which scale every price and amount of the market.
    pub base_decimals: u8,
    pub quote_decimals: u8,
}

/// The operator's absolute daily outflow cap per side; zero means none.
#[event]
pub struct OutflowCapUpdated {
    pub market: Pubkey,
    pub base_amount: u64,
    pub quote_amount: u64,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct MarketReduceOnlyUpdated {
    pub market: Pubkey,
    pub reduce_only: bool,
    pub withdrawals_paused: bool,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct MarketHealthUpdated {
    pub market: Pubkey,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub effective_base_debt_nad: u128,
    pub effective_quote_debt_nad: u128,
    pub base_debt_health_bps: u64,
    pub quote_debt_health_bps: u64,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct LiquidityAdded {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub base_reserve_credit: u64,
    pub quote_reserve_credit: u64,
    pub srlp_amount: u64,
    pub srlp_supply: u64,
    pub base_live_reserve: u128,
    pub quote_live_reserve: u128,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct LiquidityRemoved {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub srlp_amount: u64,
    /// Gross amounts debited from the reserve vaults.
    pub base_reserve_debit: u64,
    pub quote_reserve_debit: u64,
    /// Net amounts credited to the owner after any Token-2022 transfer fee.
    pub base_owner_credit: u64,
    pub quote_owner_credit: u64,
    pub srlp_supply: u64,
    pub base_live_reserve: u128,
    pub quote_live_reserve: u128,
    pub metadata: MarketEventMetadata,
}

/// Internal vault-owned srLP changes from one completed hLP hedge transition.
/// Ordinary srLP deposits and exits continue to use `LiquidityAdded` and
/// `LiquidityRemoved`. This event includes both vaults because one operation
/// can burn shares in one vault and mint them in the other. Debt changes are
/// indexed-debt changes; funding interest is also reported by the canonical
/// `BorrowInterestPaid` event and must not be counted twice as revenue.
#[event]
pub struct HlpRebalanced {
    pub market: Pubkey,
    pub slot: u64,
    pub base_hlp_srlp_minted: u64,
    pub base_hlp_srlp_burned: u64,
    pub quote_hlp_srlp_minted: u64,
    pub quote_hlp_srlp_burned: u64,
    pub base_hlp_srlp_shares_after: u64,
    pub quote_hlp_srlp_shares_after: u64,
    pub srlp_supply_after: u64,
    /// Quote-token debt of the base-target hLP.
    pub base_hlp_debt_increase: u64,
    pub base_hlp_debt_decrease: u64,
    pub base_hlp_debt_after: u64,
    /// Base-token debt of the quote-target hLP.
    pub quote_hlp_debt_increase: u64,
    pub quote_hlp_debt_decrease: u64,
    pub quote_hlp_debt_after: u64,
    /// Quote funding interest the base-target hLP paid. Only its protocol
    /// share leaves reserve cash.
    pub base_hlp_funding_interest_paid: u64,
    /// Base funding interest the quote-target hLP paid.
    pub quote_hlp_funding_interest_paid: u64,
}

/// A terminal hLP cohort retains its funded yield rights while a new mint
/// becomes the receipt for future single-sided deposits on the same market.
#[event]
pub struct HlpCohortRotated {
    pub market: Pubkey,
    pub target_asset: u8,
    pub retired_mint: Pubkey,
    pub new_mint: Pubkey,
    pub retired_supply: u64,
}

#[event]
pub struct HlpRetiredReceiptBurned {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub mint: Pubkey,
    pub amount: u64,
    pub remaining_supply: u64,
}

impl HlpRebalanced {
    pub(crate) fn from_receipts(
        market_key: Pubkey,
        market: &Market,
        base: HlpRebalanceReceipt,
        quote: HlpRebalanceReceipt,
        slot: u64,
    ) -> Result<Option<Self>> {
        require!(
            base.target_asset == MarketAsset::Base && quote.target_asset == MarketAsset::Quote,
            ErrorCode::BrokenInvariant
        );
        let changed = |receipt: HlpRebalanceReceipt| {
            receipt.srlp_mint_amount > 0
                || receipt.srlp_burn_amount > 0
                || receipt.debt_delta != 0
                || receipt.interest_paid > 0
        };
        if !changed(base) && !changed(quote) {
            return Ok(None);
        }
        let split_debt_delta = |delta: i128| -> Result<(u64, u64)> {
            if delta >= 0 {
                Ok((u64::try_from(delta).map_err(|_| ErrorCode::DebtMathOverflow)?, 0))
            } else {
                Ok((
                    0,
                    u64::try_from(delta.unsigned_abs()).map_err(|_| ErrorCode::DebtMathOverflow)?,
                ))
            }
        };
        let (base_hlp_debt_increase, base_hlp_debt_decrease) = split_debt_delta(base.debt_delta)?;
        let (quote_hlp_debt_increase, quote_hlp_debt_decrease) = split_debt_delta(quote.debt_delta)?;
        let base_hlp_debt_after = u64::try_from(Debt::shares_to_debt(
            market.base_hlp_vault.debt_shares,
            market.debt.quote_borrow_index_nad,
        )?)
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        let quote_hlp_debt_after = u64::try_from(Debt::shares_to_debt(
            market.quote_hlp_vault.debt_shares,
            market.debt.base_borrow_index_nad,
        )?)
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        Ok(Some(Self {
            market: market_key,
            slot,
            base_hlp_srlp_minted: base.srlp_mint_amount,
            base_hlp_srlp_burned: base.srlp_burn_amount,
            quote_hlp_srlp_minted: quote.srlp_mint_amount,
            quote_hlp_srlp_burned: quote.srlp_burn_amount,
            base_hlp_srlp_shares_after: market.base_hlp_vault.srlp_shares,
            quote_hlp_srlp_shares_after: market.quote_hlp_vault.srlp_shares,
            srlp_supply_after: market.base_side.shares.srlp_supply,
            base_hlp_debt_increase,
            base_hlp_debt_decrease,
            base_hlp_debt_after,
            quote_hlp_debt_increase,
            quote_hlp_debt_decrease,
            quote_hlp_debt_after,
            base_hlp_funding_interest_paid: base.interest_paid,
            quote_hlp_funding_interest_paid: quote.interest_paid,
        }))
    }
}

/// One LP transfer checkpointed by the Dusk Token-2022 transfer hook. Every LP
/// mint's extra-account list includes the event authority and Dusk program,
/// so every LP transfer publishes it.
#[event]
pub struct LpTransferred {
    pub market: Pubkey,
    pub lp_mint: Pubkey,
    /// `0` for srLP and `1` for hLP.
    pub token_kind: u8,
    pub source_owner: Pubkey,
    pub destination_owner: Pubkey,
    pub amount: u64,
}

#[event]
pub struct YieldRecipientUpdated {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub lp_mint: Pubkey,
    pub asset_mint: Pubkey,
    pub token_kind: u8,
    pub recipient: Pubkey,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct HarvestAuthorityUpdated {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub lp_mint: Pubkey,
    pub asset_mint: Pubkey,
    pub token_kind: u8,
    pub harvest_authority: Option<Pubkey>,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct YieldClaimed {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub lp_mint: Pubkey,
    pub asset_mint: Pubkey,
    pub token_kind: u8,
    pub recipient: Pubkey,
    pub swap_fee_amount: u64,
    /// Interest paid now, limited by reserve cash.
    pub interest_amount: u64,
    /// Credited interest still claimable by the holder after this claim.
    pub interest_remaining: u64,
    /// Total amount credited to the recipient after transfer fees.
    pub recipient_credit: u64,
    pub metadata: MarketEventMetadata,
    /// Swap fees still claimable by the holder after this claim: a harvest
    /// pays at most the outflow breaker's room, swap fees first.
    pub swap_fee_remaining: u64,
}

#[event]
pub struct ProtocolAuctionConfigUpdated {
    pub authority: Pubkey,
    pub lane: u8,
    pub accepted_mint: Pubkey,
    pub signer: Pubkey,
}

#[event]
pub struct ProtocolAuctionRecipientsUpdated {
    pub authority: Pubkey,
    pub lane: u8,
    pub treasury: Pubkey,
    pub staking_vault: Pubkey,
    pub treasury_bps: u16,
    pub staking_vault_bps: u16,
    pub signer: Pubkey,
}

#[event]
pub struct ProtocolAuctionConfigured {
    pub authority: Pubkey,
    pub market: Pubkey,
    pub lane: u8,
    pub source: u8,
    pub side: u8,
    pub sold_mint: Pubkey,
    pub accepted_mint: Pubkey,
    pub virtual_sold_reserve: u64,
    pub virtual_payment_reserve: u64,
    pub sold_rate_per_day: u64,
    pub start_slot: u64,
    pub signer: Pubkey,
}

#[event]
pub struct ProtocolAuctionSplitUpdated {
    pub authority: Pubkey,
    pub fee_auction_bps: u16,
    pub buyback_auction_bps: u16,
    pub signer: Pubkey,
}

#[event]
pub struct ReferralInterestShareCapUpdated {
    pub authority: Pubkey,
    pub max_referral_interest_share_bps: u16,
    pub signer: Pubkey,
}

#[event]
pub struct ReferralPartnerConfigured {
    pub referral_partner: Pubkey,
    pub authority: Pubkey,
    pub recipient: Pubkey,
    pub interest_share_bps: u16,
    pub active: bool,
    pub signer: Pubkey,
}

#[event]
pub struct ReferralRecipientUpdated {
    pub referral_partner: Pubkey,
    pub authority: Pubkey,
    pub recipient: Pubkey,
}

#[event]
pub struct ReferralInterestClaimed {
    pub market: Pubkey,
    pub referral_partner: Pubkey,
    pub referral_accrual: Pubkey,
    pub authority: Pubkey,
    pub recipient: Pubkey,
    pub asset_mint: Pubkey,
    pub vault_debit: u64,
    pub recipient_credit: u64,
    pub remaining_accrual: u64,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct ReferralInterestAccrued {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub referrer: Pubkey,
    pub referral_partner: Pubkey,
    pub referral_accrual: Pubkey,
    pub asset_mint: Pubkey,
    pub interest_paid: u64,
    pub protocol_interest_revenue: u64,
    pub interest_share_bps: u16,
    pub accrued_amount: u64,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct ReferralBound {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub referrer: Pubkey,
    pub referral_partner: Pubkey,
    pub asset_mint: Pubkey,
    pub interest_share_bps: u16,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct ProtocolAuctionSettled {
    pub market: Pubkey,
    pub lane: u8,
    pub source: u8,
    pub side: u8,
    pub bidder: Pubkey,
    pub sold_mint: Pubkey,
    pub accepted_mint: Pubkey,
    pub sold_amount: u64,
    pub sold_net_amount: u64,
    pub payment_amount: u64,
    pub treasury_amount: u64,
    pub staking_vault_amount: u64,
    pub virtual_sold_reserve: u128,
    pub virtual_payment_reserve: u128,
    pub remaining_fee_liability: u64,
    pub remaining_buyback_liability: u64,
    pub metadata: MarketEventMetadata,
}

/// Instruction that caused an actual AMM execution. Fee attribution follows
/// this origin; borrowing interest is reported separately by debt source.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapOrigin {
    Spot,
    LeverageOpen,
    LeverageIncrease,
    LeverageDecrease,
    LeverageClose,
    LeverageLiquidation,
    CreditLiquidation,
}

#[event]
pub struct SwapExecuted {
    pub market: Pubkey,
    /// Beneficial owner of the trade, including delegated leverage actions.
    pub trader: Pubkey,
    pub actor: Pubkey,
    pub position: Option<Pubkey>,
    pub origin: SwapOrigin,
    pub slot: u64,
    /// `0` for base input and `1` for quote input.
    pub asset_in_side: u8,
    /// AMM input before trading fees, after any input transfer fee. Includes
    /// internally borrowed principal; this is not the owner's wallet debit.
    pub amount_in: u64,
    /// AMM output after trading fees, before any output transfer fee.
    pub amount_out: u64,
    /// Curve output before any output transfer fee. Fees are paid in the
    /// input, so this equals `amount_out`.
    pub gross_amount_out: u64,
    /// `0` for Base and `1` for Quote.
    pub fee_asset_side: u8,
    /// Input applied to the invariant after all swap fees.
    pub amount_in_after_fee: u64,
    pub base_fee: u64,
    pub divergence_fee: u64,
    pub volatility_fee: u64,
    /// Dynamic surcharge retained outside executable/srLP inventory until an
    /// admitted center move deploys it.
    pub retained_fee: u64,
    /// Always zero: swap fees no longer compound. Kept so the event layout
    /// does not change.
    pub compounded_fee: u64,
    /// Extra output funded by deleveraging the stressed hLP.
    pub hlp_recovery_target_asset: u8,
    pub hlp_recovery_funding_gap: u64,
    pub hlp_recovery_matched_input: u64,
    pub hlp_recovery_bonus_output: u64,
    pub hlp_recovery_discount_bps: u16,
    pub hlp_recovery_critical: bool,
    /// Final executable reserves after retention and inline hLP correction.
    pub base_live_reserve: u128,
    pub quote_live_reserve: u128,
    /// Internal srLP share supply after the swap.
    pub srlp_supply: u64,
    /// Base price used to quote this execution, after any deferred controller step.
    pub start_price_e18: u128,
    /// Each side's price, price EMA, and srLP growth indexes after the swap.
    pub base: MarketSideSnapshot,
    pub quote: MarketSideSnapshot,
}

/// One side of the market after a swap. Prices quote this side's asset in
/// the opposite asset and equal `preview_market` for the same state and slot.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarketSideSnapshot {
    /// Marginal price at this post-swap state. A later controller step or
    /// market update can change it before another trade is quoted.
    pub spot_price_e18: u128,
    /// Symmetric risk EMA of the spot price.
    pub price_ema_e18: u128,
    /// Per-srLP-share swap-fee growth, scaled by 2^64.
    pub swap_fee_growth_index_q64: u128,
    /// Per-srLP-share interest growth, scaled by 2^64.
    pub interest_growth_index_q64: u128,
}

impl MarketSideSnapshot {
    /// Both sides of the market's current state, pricing the curve once. The
    /// swap's own risk observation records the quote's endpoint price, which
    /// can differ from the executable price after the swap, so it is not reused.
    #[inline(always)]
    pub(crate) fn pair(market: &Market) -> Result<(Self, Self)> {
        let spot = market
            .current_concentrated_spot_prices_e18()?
            .ok_or(crate::errors::ErrorCode::BrokenInvariant)?;
        let side = |asset: MarketAsset| -> Result<Self> {
            let prices: SidePrices = market.side_prices_at(asset, spot)?;
            let fees = &market.side(asset).fees;
            Ok(Self {
                spot_price_e18: prices.spot_price_e18,
                price_ema_e18: prices.price_ema_e18,
                swap_fee_growth_index_q64: fees.swap_fee_growth_index_q64,
                interest_growth_index_q64: fees.interest_growth_index_q64,
            })
        };
        Ok((side(MarketAsset::Base)?, side(MarketAsset::Quote)?))
    }
}

impl SwapExecuted {
    /// `state` is the market after the swap's final state change.
    #[inline(always)]
    pub(crate) fn from_amm(
        market: Pubkey,
        trader: Pubkey,
        actor: Pubkey,
        position: Option<Pubkey>,
        origin: SwapOrigin,
        slot: u64,
        swap: AmmSwapQuote,
        state: &Market,
    ) -> Result<Self> {
        let (base, quote) = MarketSideSnapshot::pair(state)?;
        Ok(Self {
            market,
            trader,
            actor,
            position,
            origin,
            slot,
            asset_in_side: swap.asset_in.code(),
            amount_in: swap.amount_in(),
            amount_out: swap.amount_out,
            gross_amount_out: swap.gross_amount_out,
            fee_asset_side: swap.fee.fee_asset,
            amount_in_after_fee: swap.fee.amount_in_for_quote,
            base_fee: swap.fee.base_fee_debit,
            divergence_fee: swap.fee.divergence_surcharge_debit,
            volatility_fee: swap.fee.volatility_surcharge_debit,
            retained_fee: swap.fee.retained_surcharge,
            compounded_fee: 0,
            hlp_recovery_target_asset: swap.recovery.target_asset,
            hlp_recovery_funding_gap: swap.recovery.funding_gap,
            hlp_recovery_matched_input: swap.recovery.matched_input,
            hlp_recovery_bonus_output: swap.recovery.bonus_output,
            hlp_recovery_discount_bps: swap.recovery.discount_bps,
            hlp_recovery_critical: swap.recovery.critical,
            base_live_reserve: state.base_side.reserves.live_reserve,
            quote_live_reserve: state.quote_side.reserves.live_reserve,
            srlp_supply: state.base_side.shares.srlp_supply,
            start_price_e18: swap.start_price_e18,
            base,
            quote,
        })
    }

    /// `state` is the market after the swap's final state change.
    pub(crate) fn from_leverage(
        market: Pubkey,
        trader: Pubkey,
        actor: Pubkey,
        position: Pubkey,
        origin: SwapOrigin,
        slot: u64,
        swap: LeverageSwapReceipt,
        start_price_e18: u128,
        state: &Market,
    ) -> Result<Self> {
        let (base, quote) = MarketSideSnapshot::pair(state)?;
        Ok(Self {
            market,
            trader,
            actor,
            position: Some(position),
            origin,
            slot,
            asset_in_side: swap.asset_in_side,
            amount_in: swap.amount_in,
            amount_out: swap.amount_out,
            gross_amount_out: swap.gross_amount_out,
            fee_asset_side: swap.fee_asset_side,
            amount_in_after_fee: swap.amount_in_after_fee,
            base_fee: swap.base_fee,
            divergence_fee: swap.divergence_fee,
            volatility_fee: swap.volatility_fee,
            retained_fee: swap.retained_fee,
            compounded_fee: swap.compounded_fee,
            hlp_recovery_target_asset: 0,
            hlp_recovery_funding_gap: 0,
            hlp_recovery_matched_input: 0,
            hlp_recovery_bonus_output: 0,
            hlp_recovery_discount_bps: 0,
            hlp_recovery_critical: false,
            base_live_reserve: swap.base_live_reserve,
            quote_live_reserve: swap.quote_live_reserve,
            srlp_supply: state.base_side.shares.srlp_supply,
            start_price_e18,
            base,
            quote,
        })
    }
}

/// Interest recognized by one committed borrow-index checkpoint. Amounts are
/// raw atoms of `asset_mint`, separately floored in each debt-share bucket.
/// This is accrued interest, not a payment or a protocol-revenue allocation.
#[event]
pub struct BorrowInterestAccrued {
    pub market: Pubkey,
    pub asset_mint: Pubkey,
    pub asset_side: u8,
    pub from_slot: u64,
    pub to_slot: u64,
    pub borrow_index_before_nad: u128,
    pub borrow_index_after_nad: u128,
    pub credit_interest: u128,
    pub margin_interest: u128,
    pub hlp_interest: u128,
    /// Split of the interest recognized by this accrual: protocol share
    /// (paid only), operator and LP credits, and hLP vault public interest
    /// netted against its funding debt. Exact `u128` totals: one accrual can
    /// recognize more than `u64::MAX` atoms.
    pub protocol_credit: u128,
    pub operator_credit: u128,
    pub lp_credit: u128,
    pub vault_netted: u128,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebtSource {
    Credit,
    Margin,
    Hlp,
}

/// Canonical interest-payment record. Lifecycle and referral events may
/// repeat these amounts for context and must not be summed a second time.
#[event]
pub struct BorrowInterestPaid {
    pub market: Pubkey,
    pub asset_mint: Pubkey,
    pub asset_side: u8,
    pub source: DebtSource,
    /// None for aggregate hLP funding debt; `asset_side` identifies its vault.
    pub position: Option<Pubkey>,
    /// Interest collected. It stays in reserve cash, credited to holders at
    /// accrual; only the protocol share leaves cash.
    pub interest_paid: u64,
    /// Protocol share of `interest_paid`, before the referral allocation.
    pub protocol_interest_revenue: u64,
    pub referral_amount: u64,
    /// Gross terminal hLP caller bounty; zero for ordinary payments.
    pub caller_bounty: u64,
    pub slot: u64,
}

/// Supporting AMM receipt embedded in a leverage action. `SwapExecuted` is
/// the authoritative swap/fee record; do not count this receipt again.
/// `None` on `LeveragePositionUpdated` means the action was margin-only.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeverageSwapReceipt {
    pub asset_in_side: u8,
    pub fee_asset_side: u8,
    pub amount_in: u64,
    pub amount_out: u64,
    pub gross_amount_out: u64,
    pub amount_in_after_fee: u64,
    pub base_fee: u64,
    pub divergence_fee: u64,
    pub volatility_fee: u64,
    pub retained_fee: u64,
    /// Always zero: swap fees no longer compound. Kept so the event layout
    /// does not change.
    pub compounded_fee: u64,
    /// Actual reserve-vault credit after any Token-2022 transfer fee.
    pub claimable_fee_credit: u64,
    /// Final executable reserves after retention and inline hLP correction.
    pub base_live_reserve: u128,
    pub quote_live_reserve: u128,
}

impl LeverageSwapReceipt {
    pub fn new(
        quote: LeverageSwapQuote,
        credit: LeverageSwapFeeCredit,
        base_live_reserve: u128,
        quote_live_reserve: u128,
    ) -> Result<Self> {
        Ok(Self {
            asset_in_side: quote.asset_in,
            fee_asset_side: quote.fee_breakdown.fee_asset,
            amount_in: quote.amount_in,
            amount_out: quote.amount_out,
            gross_amount_out: quote.gross_amount_out,
            amount_in_after_fee: quote.amount_in_after_fee,
            base_fee: quote.fee_breakdown.base_fee_debit,
            divergence_fee: quote.fee_breakdown.divergence_surcharge_debit,
            volatility_fee: quote.fee_breakdown.volatility_surcharge_debit,
            retained_fee: quote.fee_breakdown.retained_surcharge,
            compounded_fee: 0,
            claimable_fee_credit: credit
                .base
                .checked_add(credit.distributed_surcharge)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            base_live_reserve,
            quote_live_reserve,
        })
    }
}

#[event]
pub struct LeveragePositionOpened {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub debt_asset_mint: Pubkey,
    pub collateral_asset_mint: Pubkey,
    pub margin_amount: u64,
    pub borrowed_amount: u64,
    pub debt_amount: u64,
    pub debt_shares: u128,
    pub collateral_amount: u64,
    pub margin_terms: crate::state::LeverageMarginTerms,
    pub closeout_value: u64,
    pub equity: u64,
    pub multiplier_bps: u64,
    pub swap: LeverageSwapReceipt,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct LeveragePositionClosed {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub debt_asset_mint: Pubkey,
    pub collateral_asset_mint: Pubkey,
    pub debt_repaid: u64,
    pub interest_paid: u64,
    pub collateral_sold: u64,
    pub closeout_value: u64,
    /// Net debt-token atoms paid to the owner now.
    pub residual: u64,
    /// Debt-token atoms realized but parked by the outflow breaker, owed to
    /// the owner through `withdraw_parked_payout` (before its transfer fee).
    pub parked: u64,
    pub swap: LeverageSwapReceipt,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct LeveragePositionUpdated {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub debt_asset_mint: Pubkey,
    pub collateral_asset_mint: Pubkey,
    /// Gross debt-token payment from the wallet, including any transfer fee.
    pub owner_debit: u64,
    pub borrowed_amount: u64,
    pub debt_delta: i128,
    pub collateral_delta: i128,
    pub debt_amount: u64,
    pub debt_shares: u128,
    pub collateral_amount: u64,
    pub margin_terms: crate::state::LeverageMarginTerms,
    /// Closeout at the admitted depth (the value the risk check used) after an
    /// increase, decrease or partial close; the live quote after added margin;
    /// zero when unquoted by repayment or an operation leaving debt-free
    /// collateral. Zero is not a collateral valuation.
    pub closeout_value: u64,
    /// Net tokens paid to the owner by this update, if any.
    pub owner_credit: u64,
    /// Debt-token atoms this update realized for the owner but parked by the
    /// outflow breaker, withdrawn later with `withdraw_parked_payout`.
    pub parked: u64,
    /// Interest actually repaid by this action, in debt-token atoms.
    pub interest_paid: u64,
    pub swap: Option<LeverageSwapReceipt>,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct LeveragePositionLiquidated {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub liquidator: Pubkey,
    pub debt_asset_mint: Pubkey,
    pub collateral_asset_mint: Pubkey,
    pub debt_repaid: u64,
    pub socialized_loss: u64,
    pub interest_paid: u64,
    pub principal_written_off: u64,
    pub collateral_sold: u64,
    pub closeout_value: u64,
    pub liquidator_amount: u64,
    pub owner_residual: u64,
    pub swap: LeverageSwapReceipt,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct LeverageDelegationUpdated {
    pub market: Pubkey,
    pub delegation: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub delegated_program: Pubkey,
    pub approved_actions: u32,
    pub metadata: MarketEventMetadata,
}

#[event]
pub struct MarketCollateralDeposited {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub asset_mint: Pubkey,
    pub collateral_credit: u64,
    pub base_collateral: u64,
    pub quote_collateral: u64,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub base_liquidation_cf_bps: u16,
    pub quote_liquidation_cf_bps: u16,
    pub metadata: MarketEventMetadata,
    /// Borrow position written by this deposit; the first deposit creates it.
    pub position: Pubkey,
    pub position_id: Pubkey,
    /// Post-deposit auction side, `255` when none is active. A deposit that
    /// restores health cancels an active auction.
    pub auction_debt_asset: u8,
}

#[event]
pub struct MarketCollateralWithdrawn {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub asset_mint: Pubkey,
    pub collateral_debit: u64,
    pub asset_credit: u64,
    pub base_collateral: u64,
    pub quote_collateral: u64,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub base_liquidation_cf_bps: u16,
    pub quote_liquidation_cf_bps: u16,
    pub metadata: MarketEventMetadata,
    pub position: Pubkey,
    /// The withdrawal emptied the position and closed its account.
    pub closed: bool,
}

#[event]
pub struct MarketDebtUpdated {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub debt_asset_mint: Pubkey,
    pub debt_delta: i128,
    /// Gross source-account debit and net destination-account credit.
    pub cash_debit: u64,
    pub cash_credit: u64,
    pub interest_paid: u64,
    /// Market-wide fixed debt after the update, not this position's debt.
    pub fixed_base_debt: u128,
    pub fixed_quote_debt: u128,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub base_liquidation_cf_bps: u16,
    pub quote_liquidation_cf_bps: u16,
    pub base_debt_health_bps: u64,
    pub quote_debt_health_bps: u64,
    pub metadata: MarketEventMetadata,
    /// The position's fixed debt shares after the update.
    pub fixed_base_shares: u128,
    pub fixed_quote_shares: u128,
    /// Post-update auction side, `255` when none is active. A repayment that
    /// restores health cancels an active auction.
    pub auction_debt_asset: u8,
}

#[event]
pub struct BorrowPositionLiquidated {
    pub market: Pubkey,
    pub borrow_position: Pubkey,
    pub borrower: Pubkey,
    pub liquidator: Pubkey,
    /// `0` for base debt and `1` for quote debt. The collateral is the other side.
    pub debt_asset_side: u8,
    pub repaid_amount: u64,
    pub collateral_seized: u64,
    /// Gross collateral debited for the liquidator's transfer. Token-2022 may
    /// reduce the liquidator's net account credit.
    pub collateral_to_liquidator: u64,
    /// Net collateral credited to the liquidator after any transfer fee.
    pub collateral_credit: u64,
    pub socialized_loss: u64,
    pub remaining_debt: u128,
    /// The position's state after the liquidation.
    pub base_collateral: u64,
    pub quote_collateral: u64,
    pub fixed_base_shares: u128,
    pub fixed_quote_shares: u128,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub base_liquidation_cf_bps: u16,
    pub quote_liquidation_cf_bps: u16,
    /// `255` once the auction is cleared.
    pub auction_debt_asset: u8,
    /// The liquidation emptied the position and closed its account.
    pub closed: bool,
}

/// A fill or backstop found the position healthy again and cleared its
/// auction without liquidating anything.
#[event]
pub struct LiquidationAuctionCancelled {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    /// Debt side of the cancelled auction: `0` for base and `1` for quote.
    pub debt_asset_side: u8,
}

#[event]
pub struct HlpOpened {
    pub market: Pubkey,
    pub owner: Pubkey,
    /// `0` for base hLP and `1` for quote hLP.
    pub asset_side: u8,
    /// Net reserve-vault credit after any input transfer fee.
    pub deposit_amount: u64,
    pub borrowed_amount: u64,
    pub srlp_amount: u64,
    pub hlp_amount: u64,
    pub srlp_supply: u64,
    pub hlp_supply: u64,
    pub base_live_reserve: u128,
    pub quote_live_reserve: u128,
}

/// A complete direct burn left an hLP side with value but no receipts; anyone
/// unwound it through `withdraw_single_sided` for the whole stored supply. The
/// vault's debt was repaid from its srLP backing and the released target-asset
/// value was booked as protocol revenue.
#[event]
pub struct OrphanedHlpClosed {
    pub market: Pubkey,
    pub caller: Pubkey,
    /// `0` for base hLP and `1` for quote hLP.
    pub asset_side: u8,
    pub hlp_amount: u64,
    pub srlp_amount: u64,
    pub protocol_revenue: u64,
    pub debt_repaid: u64,
    pub interest_paid: u64,
}

#[event]
pub struct HlpClosed {
    pub market: Pubkey,
    pub owner: Pubkey,
    /// `0` for base hLP and `1` for quote hLP.
    pub asset_side: u8,
    pub hlp_amount: u64,
    pub srlp_amount: u64,
    /// Amount credited to the owner after any output transfer fee.
    pub amount_out: u64,
    pub debt_repaid: u64,
    pub interest_paid: u64,
    pub srlp_supply: u64,
    pub hlp_supply: u64,
    pub base_live_reserve: u128,
    pub quote_live_reserve: u128,
    /// Principal forfeited by direct burns and booked as protocol revenue.
    pub forfeited_principal: u64,
}

#[event]
pub struct HlpTerminalLiquidated {
    pub market: Pubkey,
    pub caller: Pubkey,
    pub target_asset: u8,
    pub debt_closed: u64,
    pub srlp_burned: u64,
    /// Borrowed-asset funding interest the waterfall recovered, gross, as in
    /// `BorrowInterestPaid.interest_paid`. The caller bounty is not deducted:
    /// the waterfall pays it from pool cash and counts it in `socialized_loss`.
    pub interest_paid: u64,
    /// Borrowed-asset amount credited to the caller after transfer fees.
    pub caller_bounty: u64,
    /// Funded capital loss passed to the credit waterfall: principal written
    /// off, the LP share of canceled interest and any caller bounty paid from
    /// pool cash. All canceled interest is reported separately.
    pub socialized_loss: u64,
    pub interest_canceled: u64,
    /// Existing holder tokens remain burnable for zero principal while their
    /// already-checkpointed fee claims remain independently claimable.
    pub remaining_hlp_supply: u64,
}

#[cfg(test)]
mod tests {
    include!("tests/events.rs");
}

#[event]
pub struct DebtFreePositionClosed {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub leverage: bool,
    pub base_received: u64,
    pub quote_received: u64,
    pub metadata: MarketEventMetadata,
}

/// A repaid leverage position paid out the part of its collateral the outflow
/// breaker's room allowed; the rest stays in the open position until a later
/// withdrawal empties and closes it.
#[event]
pub struct RepaidLeveragePartlyWithdrawn {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub base_received: u64,
    pub quote_received: u64,
    pub collateral_remaining: u64,
    pub metadata: MarketEventMetadata,
}

/// Part or all of a leverage position's parked payout was paid. The account
/// closes once nothing is parked, held or owed.
#[event]
pub struct ParkedPayoutWithdrawn {
    pub market: Pubkey,
    pub position: Pubkey,
    pub owner: Pubkey,
    pub debt_asset_mint: Pubkey,
    /// Net debt-token atoms the owner received.
    pub received: u64,
    /// Debt-token atoms still parked.
    pub remaining: u64,
    pub closed: bool,
    pub metadata: MarketEventMetadata,
}

/// A global markup change becomes prospective after the market closes its
/// elapsed interest under the prior setting.
#[event]
pub struct ProtocolInterestMarkupCheckpointed {
    pub market: Pubkey,
    pub previous_bps: u16,
    pub markup_bps: u16,
    pub slot: u64,
}
