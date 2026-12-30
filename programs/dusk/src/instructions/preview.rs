use crate::transitions::amm::{geometric_mean_floor, split_claimable_fee_credit, SwapRequest};
use anchor_lang::prelude::*;
use anchor_spl::token_interface::Mint;

use super::{
    accounts::{require_supported_asset_mint, validate_lp_mint},
    leverage_collateral_fee, leverage_collateral_liquidation_fee, reconcile_hlp_entry_supplies,
    validate_hlp_authority_pdas,
};

use crate::{
    constants::*,
    errors::ErrorCode,
    state::{
        leverage_position::{leverage_crowding_rate_nad, leverage_equity_potential},
        BorrowPosition, FlashAmmLiquidationQuote, FlashLiquidationQuote, FutarchyAuthority, LeveragePosition,
        LiquidationHealth, Market, MarketAsset,
    },
    token::{
        get_transfer_fee, get_transfer_fee_for_epoch, get_transfer_inverse_fee, get_transfer_inverse_fee_for_epoch,
    },
    transitions::{
        flash_liquidation::LiquidationPositionRef,
        liquidity::{
            current_hlp_curve_prices, current_hlp_entry_state_with_prices,
            prepare_concentrated_hlp_transition_at_current_state, HlpEntryDisposition, HlpFlashQuote,
        },
        MarketHealth,
    },
};

// Most preview instructions update and return serialized market state. Swap
// preview is deliberately pure: all clock/ramp/hLP simulation runs on a clone
// so submitting a preview cannot alter fee routing or create a curve/Risk
// freshness mismatch.

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewAddLiquidityArgs {
    pub base_deposit_amount: u64,
    pub quote_deposit_amount: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewSwapArgs {
    pub exact_asset_in: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewBorrowCapacityArgs {
    /// Net deposit credit in the collateral vault. Capacity also accounts
    /// for the current fee when that collateral later exits the vault.
    pub collateral_amount: u64,
    pub projected_borrow_amount: Option<u64>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorrowPositionCapacityKind {
    #[default]
    Borrow,
    Withdraw,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewBorrowPositionCapacityArgs {
    pub capacity_kind: BorrowPositionCapacityKind,
    /// Net collateral credit (positive) or vault debit (negative), in raw mint units.
    pub collateral_change: i128,
    /// Additional debt to draw. None quotes the maximum additional draw.
    pub projected_borrow_amount: Option<u64>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewHlpOrderTriggerArgs {
    pub target_asset: u8,
    pub hlp_amount: u64,
}

#[derive(Accounts)]
pub struct PreviewMarket<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,
}

#[derive(Accounts)]
pub struct PreviewHlpOrderTrigger<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,
}

#[derive(Accounts)]
pub struct PreviewAddLiquidity<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,

    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(Accounts)]
pub struct PreviewSwap<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,

    #[account(
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    pub asset_in_mint: Box<InterfaceAccount<'info, Mint>>,
    pub asset_out_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(Accounts)]
pub struct PreviewBorrowCapacity<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,

    /// Borrowing is disabled in global or market reduce-only mode.
    #[account(seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX], bump = futarchy_authority.bump)]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    pub collateral_asset_mint: Box<InterfaceAccount<'info, Mint>>,
    pub debt_asset_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(Accounts)]
pub struct PreviewBorrowPosition<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,

    #[account(
        seeds = [
            BORROW_POSITION_SEED_PREFIX,
            market.key().as_ref(),
            borrow_position.owner.as_ref(),
            borrow_position.position_id.as_ref(),
        ],
        bump = borrow_position.bump,
        constraint = borrow_position.market == market.key() @ ErrorCode::InvalidPositionMarket
    )]
    pub borrow_position: Box<Account<'info, BorrowPosition>>,

    /// Liquidation values each side's collateral after its mint's current
    /// transfer fee, so the preview reads both mints.
    #[account(address = market.base_side.asset_mint @ ErrorCode::InvalidMint)]
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(address = market.quote_side.asset_mint @ ErrorCode::InvalidMint)]
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(Accounts)]
pub struct PreviewBorrowPositionCapacity<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [MARKET_V2_SEED_PREFIX, market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(), market.params_hash.as_ref()],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,
    #[account(
        seeds = [BORROW_POSITION_SEED_PREFIX, market.key().as_ref(), borrow_position.owner.as_ref(), borrow_position.position_id.as_ref()],
        bump = borrow_position.bump,
        constraint = borrow_position.market == market.key() @ ErrorCode::InvalidPositionMarket
    )]
    pub borrow_position: Box<Account<'info, BorrowPosition>>,
    /// Borrowing is disabled in global or market reduce-only mode.
    #[account(seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX], bump = futarchy_authority.bump)]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    pub collateral_asset_mint: Box<InterfaceAccount<'info, Mint>>,
    pub debt_asset_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewSide {
    pub live_reserve: u128,
    pub cash_reserve: u64,
    pub base_hlp_backing_inventory: u64,
    pub quote_hlp_backing_inventory: u64,
    pub srlp_supply: u64,
    pub srlp_exchange_rate_nad: u128,
    pub spot_price_e18: u128,
    pub price_ema_e18: u128,
    pub directional_price_ema_e18: u128,
    pub conservative_depth_nad: u128,
    pub borrow_index_nad: u128,
    pub borrow_apr_nad: u128,
    /// Indexed fixed and isolated debt divided by that debt plus reserve cash, in basis points.
    pub utilization_bps: u64,
    pub fixed_debt: u128,
    pub isolated_debt: u128,
    pub hlp_funding_debt: u128,
    pub total_debt: u128,
    /// Always `u64::MAX`: borrows have no daily limit (the outflow breaker
    /// limits them). Kept so the preview layout does not change.
    pub daily_borrow_limit: u64,
    /// Always `u64::MAX`, as `daily_borrow_limit`.
    pub daily_borrow_remaining: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default)]
pub struct MarketPreview {
    pub slot: u64,
    pub base: PreviewSide,
    pub quote: PreviewSide,
    pub liquidity_nad: u128,
    pub health: MarketHealth,
    pub amm: PreviewAmm,
    pub leverage: PreviewLeverage,
}

/// Outflow circuit breaker room now, in raw atoms per side. An outflow from
/// the reserve or leverage vault must fit both its side's `cash` and
/// `custody` room; a collateral withdrawal only `custody`. Borrows fit
/// `borrow`. Larger requests revert; take what fits and retry as it refills.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewOutflow {
    pub withdrawals_paused: bool,
    pub base_cash: u64,
    pub base_custody: u64,
    pub base_borrow: u64,
    pub quote_cash: u64,
    pub quote_custody: u64,
    pub quote_borrow: u64,
    /// Each side's cash-meter burst cap. The refill period can vary by market.
    pub base_daily_cap: u64,
    pub quote_daily_cap: u64,
}

/// What a new leverage position on each collateral asset is admitted
/// against, from the same functions admission calls.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewLeverage {
    pub base_collateral: PreviewLeverageCollateral,
    pub quote_collateral: PreviewLeverageCollateral,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewLeverageCollateral {
    /// `Market::leverage_reference_depth`, in collateral atoms. 0 where
    /// it fails (no cash or no curve depth): leverage admission fails there
    /// too, and the other two fields read 0.
    pub reference_depth: u64,
    /// The crowding curve's equity per collateral atom at the current
    /// exposure, in NAD: 10% plus a tenth of the exposure's excess over 20%
    /// of the reference depth.
    pub crowding_rate_nad: u128,
    /// `Market::leverage_admission_potential`: cumulative equity in
    /// collateral atoms times NAD at the current exposure.
    pub equity_potential_nad: u128,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HlpOrderTriggerPreview {
    pub principal_nav_per_token_nad: u64,
    pub funding_apr_ema_nad: u128,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewAmm {
    pub initialized: bool,
    pub executable_base_reserve: u64,
    pub executable_quote_reserve: u64,
    pub center_price_e18: u128,
    pub price_ema_e18: u128,
    pub last_observation_slot: u64,
    pub last_adjustment_slot: u64,
    pub volatility_accumulator_nad: u64,
    pub decayed_volatility_nad: u64,
    pub curve_depth_nad: u128,
    pub curve_depth_per_share_nad: u128,
    pub protected_floor_per_share_nad: u128,
    pub protected_profit_per_share_nad: u128,
    pub retention_required_nad: u128,
    pub retention_stop_nad: u128,
    pub retention_hard_cap_nad: u128,
    pub retention_active: bool,
    pub retention_target_saturated: bool,
    pub retention_target_stale: bool,
    pub protected_recenter_base_reserve: u64,
    pub protected_recenter_quote_reserve: u64,
    pub peak_amplification_nad: u64,
    pub core_half_width_bps: u16,
    pub fade_width_bps: u16,
    pub lower_range_price_e18: u128,
    pub upper_range_price_e18: u128,
    pub concentrated_curve_branch: u8,
    pub ordinary_base_reserve_nad: u128,
    pub ordinary_quote_reserve_nad: u128,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddLiquidityPreview {
    pub requested_base_amount: u64,
    pub requested_quote_amount: u64,
    pub max_base_reserve_credit: u64,
    pub max_quote_reserve_credit: u64,
    pub base_transfer_amount: u64,
    pub quote_transfer_amount: u64,
    pub base_transfer_fee: u64,
    pub quote_transfer_fee: u64,
    pub base_reserve_credit: u64,
    pub quote_reserve_credit: u64,
    pub unused_base_amount: u64,
    pub unused_quote_amount: u64,
    pub srlp_amount: u64,
    pub srlp_supply: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwapPreview {
    pub asset_in: MarketAsset,
    pub asset_out: MarketAsset,
    pub exact_asset_in: u64,
    pub transfer_fee: u64,
    /// Actual credit received by the reserve vault from the user transfer.
    pub reserve_credit: u64,
    pub fee_asset: MarketAsset,
    /// Output reserve vault debit after Dusk trading fees, before the output mint transfer fee.
    pub amount_out: u64,
    /// Curve output before Dusk trading fees.
    pub gross_amount_out: u64,
    pub reserve_in_live_reserve: u128,
    pub reserve_out_live_reserve: u128,
    pub base_fee_debit: u64,
    pub divergence_surcharge_debit: u64,
    pub volatility_surcharge_debit: u64,
    pub dynamic_surcharge_debit: u64,
    pub total_fee_debit: u64,
    pub retained_surcharge: u64,
    pub distributed_surcharge_debit: u64,
    pub claimable_fee_debit: u64,
    /// Always zero: swap fees no longer compound. Kept, with the field after
    /// it, so the preview layout does not change.
    pub compounded_fee_debit: u64,
    /// Always zero.
    pub compounding_fee_bps: u16,
    pub amount_in_for_quote: u64,
    pub reserve_input_credit: u64,
    pub base_fee_credit: u64,
    pub distributed_surcharge_credit: u64,
    pub claimable_fee_credit: u64,
    pub base_fee_rate_nad: u64,
    pub divergence_fee_rate_nad: u64,
    pub volatility_fee_rate_nad: u64,
    pub total_fee_rate_nad: u64,
    pub start_price_e18: u128,
    /// Invariant-preserving executable trade endpoint.
    pub trade_end_price_e18: u128,
    /// Final executable marginal price. A protected retained surcharge is
    /// non-quoteable, so it does not change this value.
    pub reserve_end_price_e18: u128,
    pub center_price_e18: u128,
    pub price_ema_e18: u128,
    pub decayed_volatility_nad: u64,
    pub post_success_volatility_nad: u64,
    pub retention_active: bool,
    pub retention_target_saturated: bool,
    pub protected_recenter_base_reserve: u64,
    pub protected_recenter_quote_reserve: u64,
    pub protected_profit_per_share_nad: u128,
    pub projected_protected_profit_per_share_nad: u128,
    pub retention_required_nad: u128,
    pub retention_stop_nad: u128,
    pub retention_hard_cap_nad: u128,
    /// Concentrated range metadata. Zeroes mean the curve has no concentrated
    /// ranges: a CPMM curve, or an AMM that is not yet initialized.
    pub lower_range_price_e18: u128,
    pub upper_range_price_e18: u128,
    /// 0=lower tail, 1=lower shoulder, 2=inner band,
    /// 3=upper shoulder, 4=upper tail.
    pub concentrated_curve_branch: u8,
    pub ordinary_base_reserve_nad: u128,
    pub ordinary_quote_reserve_nad: u128,
    pub final_spot_price_e18: u128,
    pub base_hlp_quote_debt_delta: i128,
    pub quote_hlp_base_debt_delta: i128,
    /// Funding recovery funded exclusively by the stressed hLP.
    pub hlp_recovery_target_asset: u8,
    pub hlp_recovery_funding_gap: u64,
    pub hlp_recovery_matched_input: u64,
    pub hlp_recovery_bonus_output: u64,
    pub hlp_recovery_discount_bps: u16,
    pub hlp_recovery_critical: bool,
    /// Token-2022 fee withheld when the output vault transfers `amount_out`.
    pub output_transfer_fee: u64,
    /// Spendable output credited to the recipient; the value checked by `min_asset_out`.
    pub net_amount_out: u64,
    /// Included in the divergence and total input debits. Paid to LPs.
    pub maturity_fee_debit: u64,
    /// Base and quote vault input charged for new risk. Included in the
    /// divergence and total input debits, credited only to the owning vault.
    pub inventory_fee_debit: [u64; 2],
    pub hlp_input: [u64; 2],
    pub hlp_output: [u64; 2],
    pub hlp_carry_output: [u64; 2],
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorrowCapacityPreview {
    pub collateral_asset: MarketAsset,
    pub debt_asset: MarketAsset,
    pub collateral_amount: u64,
    pub collateral_value_nad: u128,
    pub max_debt_by_health: u64,
    pub max_debt_by_cash: u64,
    /// Always `u64::MAX`: borrows have no daily limit. Kept so the preview
    /// layout does not change.
    pub max_debt_by_daily_limit: u64,
    pub max_debt: u64,
    pub max_borrow_amount: u64,
    pub global_health_contribution_cap_bps: u16,
    pub projected_borrow_amount: u64,
    pub projected_debt_amount: u64,
    pub projected_health_bps: u64,
    pub projected_global_market_health_bps: u64,
    pub projected_global_health_contribution: u64,
    pub projected_effective_existing_debt_nad: u128,
    pub max_cf_bps: u16,
    pub liquidation_cf_bps: u16,
    pub liquidation_debt_per_collateral_price_e18: u128,
    /// Global or market reduce-only mode: `max_debt` and `max_borrow_amount`
    /// are zero because every borrow would revert.
    pub reduce_only: bool,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionDebtSidePreview {
    pub debt_asset: MarketAsset,
    pub collateral_asset: MarketAsset,
    pub fixed_debt: u128,
    pub collateral_amount: u64,
    pub global_health_contribution: u64,
    pub collateral_value_nad: u128,
    pub health_bps: u64,
    pub max_cf_bps: u16,
    pub liquidation_cf_bps: u16,
    pub liquidation_reference_price_e18: u128,
    pub liquidation_health_bps: u64,
    pub is_liquidatable: bool,
    /// Debt-token repayment of the flash liquidation this position allows
    /// now: a full close's when one is allowed (below the debt when the
    /// collateral cannot cover it), otherwise the close-factor partial's.
    /// Zero when the position cannot be liquidated.
    pub max_repay_amount: u64,
    pub liquidation_health: crate::state::LiquidationHealth,
    pub liquidation_rates: Option<crate::state::LiquidationRates>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorrowPositionPreview {
    pub owner: Pubkey,
    pub market: Pubkey,
    pub position_id: Pubkey,
    pub base_collateral: u64,
    pub quote_collateral: u64,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    pub base_liquidation_cf_bps: u16,
    pub quote_liquidation_cf_bps: u16,
    pub fixed_base_debt: u128,
    pub fixed_quote_debt: u128,
    pub base_debt: PositionDebtSidePreview,
    pub quote_debt: PositionDebtSidePreview,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorrowPositionCapacityPreview {
    pub owner: Pubkey,
    pub market: Pubkey,
    pub position_id: Pubkey,
    pub collateral_asset: MarketAsset,
    pub debt_asset: MarketAsset,
    pub current_collateral_amount: u64,
    pub collateral_amount: u64,
    pub existing_debt_amount: u128,
    pub max_borrow_amount: Option<u64>,
    pub max_withdraw_amount: Option<u64>,
    pub projected_borrow_amount: u64,
    pub projected_debt_amount: u128,
    pub collateral_value_nad: u128,
    pub max_cf_bps: u16,
    pub liquidation_cf_bps: u16,
    pub liquidation_debt_per_collateral_price_e18: u128,
    pub borrow_allowed: bool,
    /// Global or market reduce-only mode: borrowing is disabled, and
    /// collateral can leave only once the position has no debt.
    pub reduce_only: bool,
}

impl<'info> PreviewBorrowPositionCapacity<'info> {
    pub fn handle_preview(
        ctx: Context<Self>,
        args: PreviewBorrowPositionCapacityArgs,
    ) -> Result<BorrowPositionCapacityPreview> {
        require_supported_asset_mint(&ctx.accounts.collateral_asset_mint)?;
        require_supported_asset_mint(&ctx.accounts.debt_asset_mint)?;
        let market_key = ctx.accounts.market.key();
        // Both accounts are read-only: updates only affect this preview's
        // deserialized storage, even if someone submits the instruction.
        let market: &mut Market = &mut ctx.accounts.market;
        let position: &mut BorrowPosition = &mut ctx.accounts.borrow_position;
        let collateral_asset = market.asset_for_mint(ctx.accounts.collateral_asset_mint.key())?;
        let debt_asset = market.asset_for_mint(ctx.accounts.debt_asset_mint.key())?;
        require!(debt_asset == collateral_asset.opposite(), ErrorCode::InvalidMint);
        let borrow_capacity = args.capacity_kind == BorrowPositionCapacityKind::Borrow;
        require!(
            borrow_capacity || args.projected_borrow_amount.unwrap_or(0) == 0,
            ErrorCode::InvalidArgument
        );
        market.update()?;
        let reduce_only = ctx.accounts.futarchy_authority.is_reduce_only(market.reduce_only);
        let has_debt = position.fixed_base_debt(&market.debt)? > 0 || position.fixed_quote_debt(&market.debt)? > 0;
        let current_collateral_amount = position.collateral(collateral_asset);
        let epoch = Clock::get()?.epoch;
        let change = u64::try_from(args.collateral_change.unsigned_abs()).map_err(|_| ErrorCode::MarketMathOverflow)?;
        if args.collateral_change > 0 {
            market.deposit_collateral_with_fee(
                position,
                collateral_asset,
                change,
                crate::instructions::leverage_collateral_fee(&ctx.accounts.collateral_asset_mint, epoch)?,
            )?;
        } else if args.collateral_change < 0 {
            require!(!reduce_only || !has_debt, ErrorCode::ReduceOnlyHasDebt);
            market.withdraw_collateral_with_fee(
                position,
                collateral_asset,
                change,
                crate::instructions::leverage_collateral_admission_fee(&ctx.accounts.collateral_asset_mint, epoch)?,
                0,
            )?;
        }
        // Borrow and withdrawal capacity mirror execution, which admits
        // both at the worse of the effective and any scheduled fee.
        let fees = match collateral_asset {
            MarketAsset::Base => crate::instructions::lending_market_admission_fees(
                market,
                &ctx.accounts.collateral_asset_mint,
                &ctx.accounts.debt_asset_mint,
                epoch,
            )?,
            MarketAsset::Quote => crate::instructions::lending_market_admission_fees(
                market,
                &ctx.accounts.debt_asset_mint,
                &ctx.accounts.collateral_asset_mint,
                epoch,
            )?,
        };
        let quote = market.position_capacity_quote_with_market_fees(
            position,
            collateral_asset,
            args.projected_borrow_amount.or(reduce_only.then_some(0)),
            borrow_capacity,
            fees,
        )?;
        // Execution rejects every borrow in reduce-only mode and lets
        // collateral leave only a debt-free position.

        let (max_borrow_amount, borrow_allowed) = if reduce_only {
            (quote.max_borrow_amount.map(|_| 0), false)
        } else {
            (quote.max_borrow_amount, quote.borrow_allowed)
        };
        let max_withdraw_amount = if reduce_only && has_debt {
            quote.max_withdraw_amount.map(|_| 0)
        } else {
            quote.max_withdraw_amount
        };
        Ok(BorrowPositionCapacityPreview {
            owner: position.owner,
            market: market_key,
            position_id: position.position_id,
            collateral_asset,
            debt_asset,
            current_collateral_amount,
            collateral_amount: position.collateral(collateral_asset),
            existing_debt_amount: quote.existing_debt,
            max_borrow_amount,
            max_withdraw_amount,
            projected_borrow_amount: quote.projected_borrow_amount,
            projected_debt_amount: quote.projected_debt_amount,
            collateral_value_nad: quote.collateral_value_nad,
            max_cf_bps: quote.max_cf_bps,
            liquidation_cf_bps: quote.liquidation_cf_bps,
            liquidation_debt_per_collateral_price_e18: quote.liquidation_price_e18,
            borrow_allowed,
            reduce_only,
        })
    }
}

#[derive(Accounts)]
pub struct PreviewOutflowRoom<'info> {
    #[account(
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,
    /// Holds the global cap share the market mirrors at its next accrual.
    #[account(seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX], bump = futarchy_authority.bump)]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

impl<'info> PreviewOutflowRoom<'info> {
    /// Outflow circuit breaker room now, under the market terms and ceiling the next
    /// metered instruction applies. Reads only the breaker state, so it needs
    /// no oracle.
    pub fn handle(ctx: Context<Self>) -> Result<PreviewOutflow> {
        let market: &Market = &ctx.accounts.market;
        let cap_bps = ctx.accounts.futarchy_authority.outflow_cap_bps;
        let slot = Clock::get()?.slot;
        let outflow = market.outflow_available(slot, cap_bps, crate::state::OutflowKind::Outflow)?;
        let borrow = market.outflow_available(slot, cap_bps, crate::state::OutflowKind::Borrow)?;
        let mut state = *market.outflow;
        let risk = &market.hlp_funding_limit.risk;
        state.advance(slot, risk)?;
        state.cap_bps = cap_bps;
        let daily_cap = |side: usize| u64::try_from(state.cap_nad(0, side, risk) / u128::from(NAD)).unwrap_or(u64::MAX);
        Ok(PreviewOutflow {
            withdrawals_paused: market.outflow.withdrawals_paused,
            base_cash: outflow[0][0],
            base_custody: outflow[0][1],
            base_borrow: borrow[0][0].min(borrow[0][1]),
            quote_cash: outflow[1][0],
            quote_custody: outflow[1][1],
            quote_borrow: borrow[1][0].min(borrow[1][1]),
            base_daily_cap: daily_cap(0),
            quote_daily_cap: daily_cap(1),
        })
    }
}

impl<'info> PreviewMarket<'info> {
    pub fn handle_preview(ctx: Context<Self>) -> Result<MarketPreview> {
        ctx.accounts.market.update()?;
        let market: &Market = &ctx.accounts.market;
        let clock = Clock::get()?;
        let slot = clock.slot;
        let amm = {
            let state = &market.amm;
            let concentrated_parameters = market.config.amm.concentrated_curve_parameters()?;
            let metrics = market.amm_preview_metrics(0)?;

            PreviewAmm {
                initialized: state.initialized,
                executable_base_reserve: metrics.executable_base_reserve,
                executable_quote_reserve: metrics.executable_quote_reserve,
                center_price_e18: state.center_price_e18,
                price_ema_e18: state.price_ema_e18,
                last_observation_slot: state.last_observation_slot,
                last_adjustment_slot: state.last_adjustment_slot,
                volatility_accumulator_nad: state.volatility_accumulator_nad,
                decayed_volatility_nad: if state.initialized {
                    state.decayed_volatility(&market.config.amm, slot)?
                } else {
                    0
                },
                curve_depth_nad: metrics.curve_depth_nad,
                curve_depth_per_share_nad: state.curve_depth_per_share_nad,
                protected_floor_per_share_nad: state.protected_floor_per_share_nad,
                protected_profit_per_share_nad: state.spendable_protected_profit_nad(),
                retention_required_nad: state.retention_required_nad,
                retention_stop_nad: state.retention_stop_nad,
                retention_hard_cap_nad: state.retention_hard_cap_nad,
                retention_active: state.retain_dynamic_surcharge,
                retention_target_saturated: state.retention_target_saturated,
                retention_target_stale: state.retention_target_stale,
                protected_recenter_base_reserve: market.base_side.reserves.protected_recenter_reserve,
                protected_recenter_quote_reserve: market.quote_side.reserves.protected_recenter_reserve,
                peak_amplification_nad: concentrated_parameters.peak_amplification_nad,
                core_half_width_bps: concentrated_parameters.core_half_width_bps,
                fade_width_bps: concentrated_parameters.fade_width_bps,
                lower_range_price_e18: metrics.lower_range_price_e18,
                upper_range_price_e18: metrics.upper_range_price_e18,
                concentrated_curve_branch: metrics.concentrated_curve_branch,
                ordinary_base_reserve_nad: metrics.ordinary_base_reserve_nad,
                ordinary_quote_reserve_nad: metrics.ordinary_quote_reserve_nad,
            }
        };
        Ok(MarketPreview {
            slot,
            base: preview_side(market, MarketAsset::Base)?,
            quote: preview_side(market, MarketAsset::Quote)?,
            liquidity_nad: geometric_mean_floor(
                market.normalize_amount(market.base_side.reserves.live_reserve, market.base_side.asset_decimals)?,
                market.normalize_amount(
                    market.quote_side.reserves.live_reserve,
                    market.quote_side.asset_decimals,
                )?,
            )?,
            health: market.market_health()?,
            amm,
            leverage: PreviewLeverage {
                base_collateral: preview_leverage_collateral(market, MarketAsset::Base)?,
                quote_collateral: preview_leverage_collateral(market, MarketAsset::Quote)?,
            },
        })
    }
}

fn preview_leverage_collateral(market: &Market, asset: MarketAsset) -> Result<PreviewLeverageCollateral> {
    // Admission fails wherever the reference depth does, so the preview
    // reports zeros there rather than failing the whole market preview.
    let Ok(reference_depth) = market.leverage_reference_depth(asset) else {
        return Ok(PreviewLeverageCollateral::default());
    };
    let exposure = market.leverage_collateral_exposure(asset);
    Ok(PreviewLeverageCollateral {
        reference_depth,
        crowding_rate_nad: leverage_crowding_rate_nad(exposure, reference_depth)?,
        equity_potential_nad: leverage_equity_potential(exposure, reference_depth)?,
    })
}

impl<'info> PreviewHlpOrderTrigger<'info> {
    pub fn handle_preview(ctx: Context<Self>, args: PreviewHlpOrderTriggerArgs) -> Result<HlpOrderTriggerPreview> {
        require!(args.hlp_amount > 0, ErrorCode::AmountZero);
        // The same update the exit makes first: accrual, a due funded
        // recenter and the controller's step.
        ctx.accounts.market.update_for_liquidity_change()?;
        let target_asset = MarketAsset::try_from_code(args.target_asset)?;
        // The trigger reads the exit the order then makes with the same
        // accounts: given the hLP prefix, that exit settles the vaults'
        // funding first, so the preview does too.
        if crate::instructions::accounts::HlpSwapAccountLayout::exit_prefix(
            &ctx.accounts.market,
            ctx.remaining_accounts,
        )?
        .is_some()
            && !ctx.accounts.market.hlp_terminally_closed(target_asset)
            && !ctx.accounts.market.curve_wiped()
        {
            ctx.accounts.market.settle_hlp_funding()?;
        }
        Ok(HlpOrderTriggerPreview {
            principal_nav_per_token_nad: ctx
                .accounts
                .market
                .hlp_principal_nav_per_token_nad(target_asset, args.hlp_amount)?,
            funding_apr_ema_nad: ctx.accounts.market.hlp_funding_apr_ema_nad(target_asset)?,
        })
    }
}

impl<'info> PreviewAddLiquidity<'info> {
    pub fn handle_preview(ctx: Context<Self>, args: PreviewAddLiquidityArgs) -> Result<AddLiquidityPreview> {
        require!(args.base_deposit_amount > 0, ErrorCode::AmountZero);
        require!(args.quote_deposit_amount > 0, ErrorCode::AmountZero);
        require_supported_asset_mint(&ctx.accounts.base_mint)?;
        require_supported_asset_mint(&ctx.accounts.quote_mint)?;

        ctx.accounts.market.update_for_liquidity_change()?;
        // Given the hLP prefix, the deposit settles a pending vault residual
        // first; so does its preview.
        let prefix = crate::instructions::accounts::HlpSwapAccountLayout::exit_prefix(
            &ctx.accounts.market,
            ctx.remaining_accounts,
        )?
        .is_some();
        ctx.accounts.market.rebuild_for_share_move(prefix)?;
        let market: &Market = &ctx.accounts.market;
        require_keys_eq!(
            market.base_side.asset_mint,
            ctx.accounts.base_mint.key(),
            ErrorCode::InvalidMint
        );
        require_keys_eq!(
            market.quote_side.asset_mint,
            ctx.accounts.quote_mint.key(),
            ErrorCode::InvalidMint
        );

        let requested_base_amount = args.base_deposit_amount;
        let requested_quote_amount = args.quote_deposit_amount;
        let max_base_transfer_fee = get_transfer_fee(&ctx.accounts.base_mint.to_account_info(), requested_base_amount)?;
        let max_quote_transfer_fee =
            get_transfer_fee(&ctx.accounts.quote_mint.to_account_info(), requested_quote_amount)?;
        let max_base_reserve_credit = requested_base_amount
            .checked_sub(max_base_transfer_fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let max_quote_reserve_credit = requested_quote_amount
            .checked_sub(max_quote_transfer_fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        // Validate the same reserve/share transition and curve finalization as
        // execution. Only the clock update above may persist: hypothetical
        // deposits, LP supply, and first-liquidity authority stay on this copy.
        let mut projected = Box::new(market.clone());
        let receipt = projected.add_liquidity_with(max_base_reserve_credit, max_quote_reserve_credit, prefix)?;
        projected.finalize_amm_transition_and_observe_risk(Clock::get()?.slot)?;
        let base_transfer_fee =
            get_transfer_inverse_fee(&ctx.accounts.base_mint.to_account_info(), receipt.base_reserve_credit)?;
        let quote_transfer_fee =
            get_transfer_inverse_fee(&ctx.accounts.quote_mint.to_account_info(), receipt.quote_reserve_credit)?;
        let base_transfer_amount = receipt
            .base_reserve_credit
            .checked_add(base_transfer_fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let quote_transfer_amount = receipt
            .quote_reserve_credit
            .checked_add(quote_transfer_fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(requested_base_amount, base_transfer_amount, ErrorCode::SlippageExceeded);
        require_gte!(
            requested_quote_amount,
            quote_transfer_amount,
            ErrorCode::SlippageExceeded
        );

        Ok(AddLiquidityPreview {
            requested_base_amount,
            requested_quote_amount,
            max_base_reserve_credit,
            max_quote_reserve_credit,
            base_transfer_amount,
            quote_transfer_amount,
            base_transfer_fee,
            quote_transfer_fee,
            base_reserve_credit: receipt.base_reserve_credit,
            quote_reserve_credit: receipt.quote_reserve_credit,
            unused_base_amount: requested_base_amount
                .checked_sub(base_transfer_amount)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            unused_quote_amount: requested_quote_amount
                .checked_sub(quote_transfer_amount)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            srlp_amount: receipt.srlp_amount,
            srlp_supply: receipt.srlp_supply,
        })
    }
}

impl<'info> PreviewSwap<'info> {
    pub fn handle_preview(ctx: Context<Self>, args: PreviewSwapArgs) -> Result<SwapPreview> {
        require!(args.exact_asset_in > 0, ErrorCode::AmountZero);
        require_supported_asset_mint(&ctx.accounts.asset_in_mint)?;
        require_supported_asset_mint(&ctx.accounts.asset_out_mint)?;

        let clock = Clock::get()?;
        let slot = clock.slot;
        // This account is intentionally read-only, so Anchor will not persist
        // the in-memory simulation. Reusing its already-deserialized storage
        // avoids allocating a second full Market solely for preview.
        let quote_market: &mut Market = &mut ctx.accounts.market;
        let asset_in = quote_market.asset_for_mint(ctx.accounts.asset_in_mint.key())?;
        let asset_out = quote_market.asset_for_mint(ctx.accounts.asset_out_mint.key())?;
        require!(asset_out == asset_in.opposite(), ErrorCode::InvalidMint);

        let transfer_fee = get_transfer_fee(&ctx.accounts.asset_in_mint.to_account_info(), args.exact_asset_in)?;
        let reserve_credit = args
            .exact_asset_in
            .checked_sub(transfer_fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: clock.unix_timestamp,
            asset_in,
            reserve_credit,
            protocol_fee_bps: ctx.accounts.futarchy_authority.revenue_share.swap_bps,
        }
        .prepare(quote_market)?;
        let quote = prepared.quote;
        let output_transfer_fee = get_transfer_fee_for_epoch(
            &ctx.accounts.asset_out_mint.to_account_info(),
            quote.amount_out,
            clock.epoch,
        )?;
        let net_amount_out = quote
            .amount_out
            .checked_sub(output_transfer_fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        // The one user-to-reserve transfer fee was already removed when
        // deriving `reserve_credit`. Claimable fees stay in that reserve vault,
        // so they must not pay a fictitious second Token-2022 transfer fee.
        let claimable_fee_credit = quote.fee.claimable_fee_debit;
        let (base_fee_credit, distributed_surcharge_credit) =
            split_claimable_fee_credit(&quote.fee, claimable_fee_credit)?;
        let settled = prepared.finalize_state(
            quote_market,
            slot,
            ctx.accounts.futarchy_authority.revenue_share.swap_bps,
            ctx.accounts.futarchy_authority.protocol_auction_split,
        )?;
        let concentrated_debt_deltas = (settled.base_rebalance.debt_delta, settled.quote_rebalance.debt_delta);
        let projected_protected_profit_per_share_nad = quote_market.amm.spendable_protected_profit_nad();
        let market: &Market = quote_market;
        let concentrated_metadata = market.amm_preview_metrics(quote.reserve_end_price_e18)?;
        let (market_side_in, market_side_out) = market.swap_sides(asset_in);
        Ok(SwapPreview {
            asset_in,
            asset_out,
            exact_asset_in: args.exact_asset_in,
            transfer_fee,
            reserve_credit,
            fee_asset: MarketAsset::try_from_code(quote.fee.fee_asset)?,
            amount_out: quote.amount_out,
            gross_amount_out: quote.gross_amount_out,
            reserve_in_live_reserve: market_side_in.reserves.live_reserve,
            reserve_out_live_reserve: market_side_out.reserves.live_reserve,
            base_fee_debit: quote.fee.base_fee_debit,
            divergence_surcharge_debit: quote.fee.divergence_surcharge_debit,
            volatility_surcharge_debit: quote.fee.volatility_surcharge_debit,
            dynamic_surcharge_debit: quote.fee.dynamic_surcharge_debit,
            total_fee_debit: quote.fee.total_fee_debit,
            retained_surcharge: quote.fee.retained_surcharge,
            distributed_surcharge_debit: quote.fee.distributed_surcharge_debit,
            claimable_fee_debit: quote.fee.claimable_fee_debit,
            compounded_fee_debit: 0,
            compounding_fee_bps: 0,
            amount_in_for_quote: quote.fee.amount_in_for_quote,
            reserve_input_credit: quote.fee.reserve_input_credit,
            base_fee_credit,
            distributed_surcharge_credit,
            claimable_fee_credit,
            base_fee_rate_nad: quote.fee.base_fee_rate_nad,
            divergence_fee_rate_nad: quote.fee.divergence_fee_rate_nad,
            volatility_fee_rate_nad: quote.fee.volatility_fee_rate_nad,
            total_fee_rate_nad: quote.fee.total_fee_rate_nad,
            start_price_e18: quote.start_price_e18,
            trade_end_price_e18: quote.end_price_e18,
            reserve_end_price_e18: quote.reserve_end_price_e18,
            center_price_e18: market.amm.center_price_e18,
            price_ema_e18: market.amm.price_ema_e18,
            decayed_volatility_nad: quote.decayed_volatility_nad,
            post_success_volatility_nad: quote.post_success_volatility_nad,
            retention_active: market.amm.retain_dynamic_surcharge,
            retention_target_saturated: market.amm.retention_target_saturated,
            protected_recenter_base_reserve: market.base_side.reserves.protected_recenter_reserve,
            protected_recenter_quote_reserve: market.quote_side.reserves.protected_recenter_reserve,
            protected_profit_per_share_nad: market.amm.spendable_protected_profit_nad(),
            projected_protected_profit_per_share_nad,
            retention_required_nad: market.amm.retention_required_nad,
            retention_stop_nad: market.amm.retention_stop_nad,
            retention_hard_cap_nad: market.amm.retention_hard_cap_nad,
            lower_range_price_e18: concentrated_metadata.lower_range_price_e18,
            upper_range_price_e18: concentrated_metadata.upper_range_price_e18,
            concentrated_curve_branch: concentrated_metadata.concentrated_curve_branch,
            ordinary_base_reserve_nad: concentrated_metadata.ordinary_base_reserve_nad,
            ordinary_quote_reserve_nad: concentrated_metadata.ordinary_quote_reserve_nad,
            final_spot_price_e18: concentrated_metadata.final_spot_price_e18,
            base_hlp_quote_debt_delta: concentrated_debt_deltas.0,
            quote_hlp_base_debt_delta: concentrated_debt_deltas.1,
            hlp_recovery_target_asset: quote.recovery.target_asset,
            hlp_recovery_funding_gap: quote.recovery.funding_gap,
            hlp_recovery_matched_input: quote.recovery.matched_input,
            hlp_recovery_bonus_output: quote.recovery.bonus_output,
            hlp_recovery_discount_bps: quote.recovery.discount_bps,
            hlp_recovery_critical: quote.recovery.critical,
            output_transfer_fee,
            net_amount_out,
            maturity_fee_debit: quote.fee.maturity_debit,
            inventory_fee_debit: quote.fee.spot_fills.premium,
            hlp_input: quote.fee.spot_fills.input,
            hlp_output: quote.fee.spot_fills.output,
            // Retain the wire field. Existing positions no longer charge subsequent orders.
            hlp_carry_output: [0; 2],
        })
    }
}

impl<'info> PreviewBorrowCapacity<'info> {
    pub fn handle_preview(ctx: Context<Self>, args: PreviewBorrowCapacityArgs) -> Result<BorrowCapacityPreview> {
        require!(args.collateral_amount > 0, ErrorCode::AmountZero);
        require_supported_asset_mint(&ctx.accounts.collateral_asset_mint)?;
        require_supported_asset_mint(&ctx.accounts.debt_asset_mint)?;
        ctx.accounts.market.update()?;
        let market: &Market = &ctx.accounts.market;
        let collateral_asset = market.asset_for_mint(ctx.accounts.collateral_asset_mint.key())?;
        let debt_asset = market.asset_for_mint(ctx.accounts.debt_asset_mint.key())?;
        require!(debt_asset == collateral_asset.opposite(), ErrorCode::InvalidMint);
        let fees = match collateral_asset {
            MarketAsset::Base => crate::instructions::lending_market_admission_fees(
                market,
                &ctx.accounts.collateral_asset_mint,
                &ctx.accounts.debt_asset_mint,
                Clock::get()?.epoch,
            )?,
            MarketAsset::Quote => crate::instructions::lending_market_admission_fees(
                market,
                &ctx.accounts.debt_asset_mint,
                &ctx.accounts.collateral_asset_mint,
                Clock::get()?.epoch,
            )?,
        };
        let reduce_only = ctx.accounts.futarchy_authority.is_reduce_only(market.reduce_only);
        // `borrow` also reverts before the market starts.
        let closed = reduce_only || Clock::get()?.unix_timestamp < market.config.start_time;
        let quote = market.borrow_capacity_quote_with_market_fees(
            collateral_asset,
            args.collateral_amount,
            fees,
            args.projected_borrow_amount.or(closed.then_some(0)),
        )?;
        let max_debt = if closed { 0 } else { quote.max_debt };

        Ok(BorrowCapacityPreview {
            collateral_asset,
            debt_asset,
            collateral_amount: args.collateral_amount,
            collateral_value_nad: quote.collateral_value_nad,
            max_debt_by_health: quote.max_debt_by_health,
            max_debt_by_cash: quote.max_debt_by_cash,
            max_debt_by_daily_limit: u64::MAX,
            max_debt,
            max_borrow_amount: max_debt,
            global_health_contribution_cap_bps: market.config.global_health_contribution_cap_bps,
            projected_borrow_amount: quote.projected_debt_amount,
            projected_debt_amount: quote.projected_debt,
            projected_health_bps: quote.projected_health_bps,
            projected_global_market_health_bps: quote.projected_terms.projected_market_health_bps,
            projected_global_health_contribution: quote.projected_global_health_contribution,
            projected_effective_existing_debt_nad: quote.projected_terms.effective_existing_debt_nad,
            max_cf_bps: quote.projected_terms.max_cf_bps,
            liquidation_cf_bps: quote.projected_terms.liquidation_cf_bps,
            liquidation_debt_per_collateral_price_e18: quote.liquidation_debt_per_collateral_price_e18,
            reduce_only,
        })
    }
}

impl<'info> PreviewBorrowPosition<'info> {
    pub fn handle_preview(ctx: Context<Self>) -> Result<BorrowPositionPreview> {
        ctx.accounts.market.update()?;
        let clock = Clock::get()?;
        let epoch = clock.epoch;
        let market: &Market = &ctx.accounts.market;
        let borrow_position = &ctx.accounts.borrow_position;

        Ok(BorrowPositionPreview {
            owner: borrow_position.owner,
            market: borrow_position.market,
            position_id: borrow_position.position_id,
            base_collateral: borrow_position.base_collateral,
            quote_collateral: borrow_position.quote_collateral,
            global_health_base_contribution_for_quote_debt: borrow_position
                .global_health_base_contribution_for_quote_debt,
            global_health_quote_contribution_for_base_debt: borrow_position
                .global_health_quote_contribution_for_base_debt,
            base_liquidation_cf_bps: borrow_position.base_liquidation_cf_bps,
            quote_liquidation_cf_bps: borrow_position.quote_liquidation_cf_bps,
            fixed_base_debt: borrow_position.fixed_base_debt(&market.debt)?,
            fixed_quote_debt: borrow_position.fixed_quote_debt(&market.debt)?,
            base_debt: preview_position_debt_side(
                market,
                borrow_position,
                MarketAsset::Base,
                crate::instructions::leverage_collateral_liquidation_fee(&ctx.accounts.quote_mint, epoch)?,
                crate::instructions::leverage_collateral_fee(&ctx.accounts.quote_mint, epoch)?,
            )?,
            quote_debt: preview_position_debt_side(
                market,
                borrow_position,
                MarketAsset::Quote,
                crate::instructions::leverage_collateral_liquidation_fee(&ctx.accounts.base_mint, epoch)?,
                crate::instructions::leverage_collateral_fee(&ctx.accounts.base_mint, epoch)?,
            )?,
        })
    }
}

fn preview_side(market: &Market, asset: MarketAsset) -> Result<PreviewSide> {
    let side = market.side(asset);
    let price_ema_e18 = match asset {
        MarketAsset::Base => market.risk.base_price_ema_e18,
        MarketAsset::Quote => market.risk.quote_price_ema_e18,
    };
    let directional_price_ema_e18 = match asset {
        MarketAsset::Base => market.risk.directional_base_price_ema_e18,
        MarketAsset::Quote => market.risk.directional_quote_price_ema_e18,
    };
    if !market.amm.initialized
        && market.base_side.shares.srlp_supply == market.quote_side.shares.srlp_supply
        && market.base_side.shares.srlp_supply <= MIN_LIQUIDITY
    {
        return Ok(PreviewSide {
            live_reserve: side.reserves.live_reserve,
            cash_reserve: side.reserves.cash_reserve,
            srlp_supply: side.shares.srlp_supply,
            srlp_exchange_rate_nad: if side.shares.srlp_supply == 0 {
                0
            } else {
                side.srlp_exchange_rate_nad()?
            },
            borrow_index_nad: market.debt.borrow_index(asset),
            borrow_apr_nad: match asset {
                MarketAsset::Base => market.debt.base_borrow_apr_nad,
                MarketAsset::Quote => market.debt.quote_borrow_apr_nad,
            },
            price_ema_e18,
            directional_price_ema_e18,
            ..PreviewSide::default()
        });
    }
    let lending = market.lending_side_preview(asset)?;
    let spot = market
        .current_concentrated_spot_prices_e18()?
        .ok_or(ErrorCode::BrokenInvariant)?;
    let prices = market.side_prices_at(asset, spot)?;

    Ok(PreviewSide {
        live_reserve: side.reserves.live_reserve,
        cash_reserve: side.reserves.cash_reserve,
        base_hlp_backing_inventory: side.reserves.base_hlp_backing_inventory,
        quote_hlp_backing_inventory: side.reserves.quote_hlp_backing_inventory,
        srlp_supply: side.shares.srlp_supply,
        srlp_exchange_rate_nad: market.srlp_exchange_rate_nad(asset)?,
        spot_price_e18: prices.spot_price_e18,
        price_ema_e18: prices.price_ema_e18,
        directional_price_ema_e18,
        conservative_depth_nad: lending.conservative_depth_nad,
        borrow_index_nad: lending.borrow_index_nad,
        borrow_apr_nad: lending.borrow_apr_nad,
        utilization_bps: lending.utilization_bps,
        fixed_debt: lending.fixed_debt,
        isolated_debt: lending.isolated_debt,
        hlp_funding_debt: lending.hlp_funding_debt,
        total_debt: lending.total_debt,
        daily_borrow_limit: u64::MAX,
        daily_borrow_remaining: u64::MAX,
    })
}

/// `collateral_fee` values the collateral for eligibility, as a liquidation
/// does; `transfer_fee` is the fee the collateral transfer itself pays.
fn preview_position_debt_side(
    market: &Market,
    borrow_position: &BorrowPosition,
    debt_asset: MarketAsset,
    collateral_fee: crate::transitions::LeverageCollateralFee,
    transfer_fee: crate::transitions::LeverageCollateralFee,
) -> Result<PositionDebtSidePreview> {
    let quote = market.position_debt_side_quote(borrow_position, debt_asset, collateral_fee)?;

    let position = crate::transitions::flash_liquidation::LiquidationPositionRef::Borrow(borrow_position);
    let health = market.flash_liquidation_health(&position, debt_asset, collateral_fee)?;

    let eligible = health.eligible()?;
    // The repayment the flash liquidation would execute now, quoted as
    // `begin_flash_liquidation` quotes it: the full close's when one is
    // allowed, otherwise the close-factor partial's. The debt fee changes
    // only the payment, not the repayment.
    let max_repay_amount = if eligible {
        let quote = |full| {
            market.quote_flash_liquidation(
                &position,
                debt_asset,
                u64::MAX,
                full,
                transfer_fee,
                collateral_fee,
                crate::transitions::LeverageCollateralFee::default(),
            )
        };
        quote(true).or_else(|_| quote(false)).map_or(0, |quote| quote.repayment)
    } else {
        0
    };
    Ok(PositionDebtSidePreview {
        debt_asset: quote.debt_asset,
        collateral_asset: quote.collateral_asset,
        fixed_debt: quote.fixed_debt,
        collateral_amount: quote.collateral_amount,
        global_health_contribution: quote.global_health_contribution,
        collateral_value_nad: quote.collateral_value_nad,
        health_bps: quote.health_bps,
        max_cf_bps: quote.max_cf_bps,
        liquidation_cf_bps: quote.liquidation_cf_bps,
        liquidation_reference_price_e18: quote.liquidation_reference_price_e18,
        liquidation_health_bps: quote.liquidation_health_bps,
        is_liquidatable: eligible,
        max_repay_amount,
        liquidation_health: health,
        liquidation_rates: if eligible { Some(health.rates()?) } else { None },
    })
}

// hLP admission previews

/// Every account is read-only. Admission checks and interest accrual affect
/// only deserialized memory, including when this instruction is submitted.
#[derive(Accounts)]
pub struct PreviewHlpDepositCapacity<'info> {
    #[account(constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    pub target_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    pub opposite_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HlpDepositStatus {
    Ready,
    NotStarted,
    ReduceOnly,
    NoLiquidity,
    RebalanceRequired,
    CashConstrained,
    Unhedgeable,
    NoFundingCapacity,
    NoNetDeposit,
    Frozen,
    /// The day's hLP funding limit for the borrowed asset is used up.
    DailyLimitUsed,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HlpDepositCapacityPreview {
    pub market: Pubkey,
    pub target_asset: MarketAsset,
    pub hlp_mint: Pubkey,
    pub slot: u64,
    pub epoch: u64,
    pub status: HlpDepositStatus,
    /// Exact funding ceiling, NOT a promise that all smaller amounts execute.
    /// Actual deposits still enforce rounding, settlement, custody and slippage.
    /// Gross wallet debit, including the current epoch's transfer fee.
    pub funding_limit_gross: u64,
    /// Greatest net target reserve credit supported by opposite-asset funding.
    pub funding_limit_net: u64,
    /// Net first deposit that opens this side's empty vault; zero once the
    /// side has receipts. A first deposit must borrow at least one atom of
    /// the opposite asset or it fails `HlpFirstDepositTooSmall`. This quotes
    /// two atoms' worth at the reserve ratio behind `funding_limit_net`,
    /// after the recenter-bucket premium, so somewhat smaller first deposits
    /// can still pass; simulate the deposit for the exact boundary.
    pub min_first_deposit_net: u64,
    /// `min_first_deposit_net` as a wallet debit at the current epoch's
    /// transfer fee.
    pub min_first_deposit_gross: u64,
}

impl<'info> PreviewHlpDepositCapacity<'info> {
    pub fn handle_preview(ctx: Context<Self>) -> Result<HlpDepositCapacityPreview> {
        let accounts = ctx.accounts;
        let market_key = accounts.market.key();
        validate_hlp_authority_pdas(
            &accounts.market,
            market_key,
            &accounts.futarchy_authority,
            accounts.futarchy_authority.key(),
        )?;
        require_keys_eq!(
            accounts.base_mint.key(),
            accounts.market.base_side.asset_mint,
            ErrorCode::InvalidMint
        );
        require_keys_eq!(
            accounts.quote_mint.key(),
            accounts.market.quote_side.asset_mint,
            ErrorCode::InvalidMint
        );
        require_supported_asset_mint(&accounts.base_mint)?;
        require_supported_asset_mint(&accounts.quote_mint)?;
        let target = accounts.market.asset_for_hlp_mint(accounts.target_hlp_mint.key())?;
        let target_mint = match target {
            MarketAsset::Base => &accounts.base_mint,
            MarketAsset::Quote => &accounts.quote_mint,
        };
        validate_lp_mint(&accounts.target_hlp_mint, market_key, target_mint.decimals)?;
        let opposite = accounts.market.side(target.opposite());
        require_keys_eq!(
            accounts.opposite_hlp_mint.key(),
            opposite.hlp_mint,
            ErrorCode::InvalidLpMintKey
        );
        validate_lp_mint(&accounts.opposite_hlp_mint, market_key, opposite.asset_decimals)?;
        let clock = Clock::get()?;
        let (mut status, mut funding_limit_net, min_first_deposit_net) = preview_hlp_funding_limit(
            &mut accounts.market,
            target,
            accounts.target_hlp_mint.supply,
            accounts.opposite_hlp_mint.supply,
            accounts.futarchy_authority.global_reduce_only,
            &clock,
        )?;
        let funding_limit_gross = if funding_limit_net == 0 {
            0
        } else {
            // Net credit is monotone, including capped and 100% Token-2022
            // transfer fees. Inverse-fee helpers find the *smallest* gross
            // debit for a net value; this finds the exact upper boundary.
            gross_funding_limit(funding_limit_net, |amount| {
                get_transfer_fee_for_epoch(&target_mint.to_account_info(), amount, clock.epoch)
            })?
        };
        if status == HlpDepositStatus::Ready && funding_limit_gross == 0 {
            status = HlpDepositStatus::NoNetDeposit;
            funding_limit_net = 0;
        }
        let min_first_deposit_gross = if min_first_deposit_net == 0 {
            0
        } else {
            min_first_deposit_net
                .checked_add(get_transfer_inverse_fee_for_epoch(
                    &target_mint.to_account_info(),
                    min_first_deposit_net,
                    clock.epoch,
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?
        };
        Ok(HlpDepositCapacityPreview {
            market: market_key,
            target_asset: target,
            hlp_mint: accounts.target_hlp_mint.key(),
            slot: clock.slot,
            epoch: clock.epoch,
            status,
            funding_limit_gross,
            funding_limit_net,
            min_first_deposit_net,
            min_first_deposit_gross,
        })
    }
}

fn gross_funding_limit(limit: u64, fee: impl Fn(u64) -> Result<u64>) -> Result<u64> {
    let net = |gross: u64| -> Result<u64> {
        gross
            .checked_sub(fee(gross)?)
            .ok_or_else(|| error!(ErrorCode::MarketMathOverflow))
    };
    let mut low = 0_u64;
    let mut high = u64::MAX;
    while low < high {
        let mid = low + (high - low) / 2 + 1;
        if net(mid)? <= limit {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    Ok(if net(low)? == 0 { 0 } else { low })
}

fn preview_hlp_funding_limit(
    market: &mut Market,
    target: MarketAsset,
    live_supply: u64,
    opposite_supply: u64,
    global_reduce_only: bool,
    clock: &Clock,
) -> Result<(HlpDepositStatus, u64, u64)> {
    market.assert_current_version()?;
    market.require_hlp_flash_idle(target)?;
    market.require_hlp_flash_idle(target.opposite())?;
    if clock.unix_timestamp < market.config.start_time {
        return Ok((HlpDepositStatus::NotStarted, 0, 0));
    }
    if global_reduce_only || market.reduce_only {
        return Ok((HlpDepositStatus::ReduceOnly, 0, 0));
    }
    market.accrue_interest_to_slot(clock.slot)?;
    reconcile_hlp_entry_supplies(market, target, live_supply, opposite_supply)?;
    if market.base_side.reserves.live_reserve == 0 || market.quote_side.reserves.live_reserve == 0 {
        return Ok((HlpDepositStatus::NoLiquidity, 0, 0));
    }
    // Entry applies a due, funded recenter first; preview the same state.
    market.prepare_amm_for_swap(clock.slot)?;
    market.advance_one_amm_controller_target(clock.slot)?;
    market.freeze_negative_hlp_vaults()?;
    if market.hlp_frozen(target) {
        return Ok((HlpDepositStatus::Frozen, 0, 0));
    }
    if market.side(target.opposite()).reserves.cash_reserve == 0 {
        return Ok((HlpDepositStatus::NoFundingCapacity, 0, 0));
    }
    // Entry sizes the *combined* vault before settling accrued funding.
    // Preserve that ownership ratio and equity. A refit of just the old
    // cohort below can round down an atom of debt, overstating capacity.
    let initial = market.integrated_curve_state_nad()?;
    let (base_basis, quote_basis) = initial.ownership_basis()?;
    let (own, other, equity) = match target {
        MarketAsset::Base => (base_basis, quote_basis, initial.base_hlp_equity),
        MarketAsset::Quote => (quote_basis, base_basis, initial.quote_hlp_equity),
    };
    // Entry settles the existing hedge atomically. Preview the same endpoint
    // and cash before classifying readiness and calculating the remaining
    // budget.
    let (base, quote) = prepare_concentrated_hlp_transition_at_current_state(market)?
        .consume(market, crate::transitions::ProtocolCash::Required)?;
    if (base.interest_paid > 0 || quote.interest_paid > 0) && !market.curve_wiped() {
        // Paid funding kept the priced point; refit, as the deposit's final
        // curve is, so the headroom calculation uses the final reserves.
        market.checkpoint_amm_neutral_inventory_raw(clock.slot, None)?;
    }
    market.checkpoint_hlp_vaults()?;
    let prices = current_hlp_curve_prices(market)?;
    let entry = current_hlp_entry_state_with_prices(market, target, prices)?;
    let status = match entry.disposition {
        HlpEntryDisposition::Settled | HlpEntryDisposition::ControllerGranularityLimited => HlpDepositStatus::Ready,
        HlpEntryDisposition::Actionable => HlpDepositStatus::RebalanceRequired,
        HlpEntryDisposition::CashConstrained => HlpDepositStatus::CashConstrained,
        HlpEntryDisposition::Unhedgeable => HlpDepositStatus::Unhedgeable,
    };
    if status != HlpDepositStatus::Ready {
        return Ok((status, 0, 0));
    }
    market.observe_current_risk(clock.slot)?;
    // Entry borrows against LP principal. Paid funding and credited
    // interest sit in the live reserve outside it.
    let target_reserve = u128::from(market.curve_reserve(target)?);
    let opposite_reserve = u128::from(market.curve_reserve(target.opposite())?);
    if target_reserve == 0 || opposite_reserve == 0 {
        return Ok((HlpDepositStatus::NoLiquidity, 0, 0));
    }
    let headroom = market.hlp_funding_headroom(target.opposite())?;
    // floor(deposit * opposite / target) <= headroom. Compare ratios first:
    // wider virtual reserves can overflow a u128 numerator even when the
    // final raw-token limit fits u64.
    let full_domain_fits = !crate::math::ratio_lte_full_width(
        u128::from(headroom) + 1,
        opposite_reserve,
        u64::MAX as u128,
        target_reserve,
    )?;
    let limit = if full_domain_fits {
        u64::MAX
    } else {
        let ceiling = crate::math::mul_div_ceil_u128(u128::from(headroom) + 1, target_reserve, opposite_reserve)?;
        u64::try_from(ceiling.saturating_sub(1)).map_err(|_| ErrorCode::MarketMathOverflow)?
    };
    // The rounded debt never exceeds floor(total equity * other / own).
    // Bound the final debt as well as the incremental share headroom.
    let borrowed = market.side(target.opposite());
    let cash = market.normalize_amount(u128::from(borrowed.reserves.cash_reserve) + 1, borrowed.asset_decimals)?;
    let limit = if other == 0 || own == 0 {
        0
    } else if crate::math::ratio_lte_full_width(cash, other, u128::MAX, own)? {
        let total = crate::math::mul_div_ceil_u128(cash, own, other)?.saturating_sub(1);
        let atom = market.normalize_amount(1, market.side(target).asset_decimals)?;
        limit.min(u64::try_from(total.saturating_sub(equity) / atom).unwrap_or(u64::MAX))
    } else {
        limit
    };
    if headroom == 0 || crate::math::mul_div_u128(u128::from(limit), opposite_reserve, target_reserve)? == 0 {
        return Ok((HlpDepositStatus::NoFundingCapacity, 0, 0));
    }
    let open_supply = match target {
        MarketAsset::Base => market.base_hlp_vault.hlp_supply,
        MarketAsset::Quote => market.quote_hlp_vault.hlp_supply,
    };
    let min_first_deposit = if open_supply > 0 {
        0
    } else {
        // The first cohort must borrow a debt atom. Back two atoms of the
        // opposite asset, and two srLP shares, at the reserve ratio the
        // funding limit uses, then add the slice the entry pays into the
        // recenter bucket and the settlement rounding it pays for.
        let srlp_supply = u128::from(market.base_side.shares.srlp_supply);
        let backing = crate::math::mul_div_ceil_u128(2, target_reserve, opposite_reserve)?
            .max(crate::math::mul_div_ceil_u128(2, target_reserve, srlp_supply)?)
            .checked_add(2)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let net = match market.protected_recenter_value(target, false)? {
            Some((reserve_value, bucket_value)) => crate::math::mul_div_ceil_u128(
                backing + 1,
                reserve_value
                    .checked_add(bucket_value)
                    .ok_or(ErrorCode::MarketMathOverflow)?,
                reserve_value,
            )?,
            None => backing,
        };
        let net = net
            .checked_add(market.entry_rounding(target, prices)?.total().into())
            .ok_or(ErrorCode::MarketMathOverflow)?;
        u64::try_from(net).map_err(|_| ErrorCode::MarketMathOverflow)?
    };
    Ok((HlpDepositStatus::Ready, limit, min_first_deposit))
}

// Atomic liquidation previews

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct PreviewFlashLiquidationArgs {
    pub debt_asset: u8,
    pub max_repayment: u64,
    pub full: bool,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct PreviewFlashAmmLiquidationArgs {
    pub debt_asset: u8,
    pub max_repayment: u64,
    pub full: bool,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct PreviewEmergencyLiquidationArgs {
    pub debt_asset: u8,
    pub collateral_debit: u64,
    pub full: bool,
}

#[derive(Accounts)]
pub struct PreviewFlashLiquidation<'info> {
    #[account(constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion, seeds = [MARKET_V2_SEED_PREFIX, market.base_side.asset_mint.as_ref(), market.quote_side.asset_mint.as_ref(), market.params_hash.as_ref()], bump = market.bump)]
    pub market: Box<Account<'info, Market>>,
    pub borrow_position: Option<Box<Account<'info, BorrowPosition>>>,
    pub leverage_position: Option<Box<Account<'info, LeveragePosition>>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    pub debt_mint: Box<InterfaceAccount<'info, Mint>>,
}

#[derive(Accounts)]
pub struct PreviewEmergencyLiquidation<'info> {
    pub preview: PreviewFlashLiquidation<'info>,
    #[account(seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX], bump = futarchy_authority.bump)]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

fn validate_position<'a>(
    market: &Account<Market>,
    borrow: &'a Option<Box<Account<BorrowPosition>>>,
    leverage: &'a Option<Box<Account<LeveragePosition>>>,
    asset: MarketAsset,
    collateral_mint: &InterfaceAccount<Mint>,
    debt_mint: &InterfaceAccount<Mint>,
) -> Result<LiquidationPositionRef<'a>> {
    market.assert_started()?;
    require_supported_asset_mint(collateral_mint)?;
    require_supported_asset_mint(debt_mint)?;
    require_keys_eq!(debt_mint.key(), market.side(asset).asset_mint, ErrorCode::InvalidMint);
    require_keys_eq!(
        collateral_mint.key(),
        market.side(asset.opposite()).asset_mint,
        ErrorCode::InvalidMint
    );
    let result = match (borrow, leverage) {
        (Some(p), None) => {
            require_keys_eq!(p.market, market.key(), ErrorCode::InvalidBorrowPosition);
            let key = Pubkey::create_program_address(
                &[
                    BORROW_POSITION_SEED_PREFIX,
                    p.market.as_ref(),
                    p.owner.as_ref(),
                    p.position_id.as_ref(),
                    &[p.bump],
                ],
                &crate::ID,
            )
            .map_err(|_| ErrorCode::InvalidBorrowPosition)?;
            require_keys_eq!(key, p.key(), ErrorCode::InvalidBorrowPosition);
            LiquidationPositionRef::Borrow(p)
        }
        (None, Some(p)) => {
            require_keys_eq!(p.market, market.key(), ErrorCode::InvalidLeveragePosition);
            require!(p.debt_asset()? == asset, ErrorCode::InvalidLeveragePosition);
            let key = Pubkey::create_program_address(
                &[
                    LEVERAGE_POSITION_SEED_PREFIX,
                    p.market.as_ref(),
                    p.owner.as_ref(),
                    p.namespace_authority.as_ref(),
                    p.position_id.as_ref(),
                    &[p.bump],
                ],
                &crate::ID,
            )
            .map_err(|_| ErrorCode::InvalidLeveragePosition)?;
            require_keys_eq!(key, p.key(), ErrorCode::InvalidLeveragePosition);
            LiquidationPositionRef::Leverage(p)
        }
        _ => return err!(ErrorCode::InvalidLiquidationSession),
    };
    result.require_idle()?;
    Ok(result)
}

impl PreviewEmergencyLiquidation<'_> {
    pub fn handle_flash_amm(
        ctx: Context<Self>,
        args: PreviewFlashAmmLiquidationArgs,
    ) -> Result<FlashAmmLiquidationQuote> {
        let clock = Clock::get()?;
        let a = &mut ctx.accounts.preview;
        let asset = MarketAsset::try_from_code(args.debt_asset)?;
        a.market.accrue_interest()?;
        a.market.update()?;
        let position = validate_position(
            &a.market,
            &a.borrow_position,
            &a.leverage_position,
            asset,
            &a.collateral_mint,
            &a.debt_mint,
        )?;
        let collateral_fee = leverage_collateral_fee(&a.collateral_mint, clock.epoch)?;
        let debt_fee = leverage_collateral_fee(&a.debt_mint, clock.epoch)?;
        let quote = a.market.quote_flash_liquidation(
            &position,
            asset,
            args.max_repayment,
            args.full,
            collateral_fee,
            leverage_collateral_liquidation_fee(&a.collateral_mint, clock.epoch)?,
            debt_fee,
        )?;
        a.market.quote_flash_amm_liquidation(
            &position,
            asset,
            quote,
            collateral_fee,
            debt_fee,
            clock.unix_timestamp,
            clock.slot,
            ctx.accounts.futarchy_authority.revenue_share.swap_bps,
        )
    }

    pub fn handle(
        ctx: Context<Self>,
        args: PreviewEmergencyLiquidationArgs,
    ) -> Result<crate::transitions::amm_liquidation::EmergencyLiquidationQuote> {
        let clock = Clock::get()?;
        let a = &mut ctx.accounts.preview;
        let asset = MarketAsset::try_from_code(args.debt_asset)?;
        a.market.accrue_interest()?;
        a.market.update()?;
        validate_position(
            &a.market,
            &a.borrow_position,
            &a.leverage_position,
            asset,
            &a.collateral_mint,
            &a.debt_mint,
        )?;
        let position = match (&a.borrow_position, &a.leverage_position) {
            (Some(p), None) => LiquidationPositionRef::Borrow(p),
            (None, Some(p)) => LiquidationPositionRef::Leverage(p),
            _ => return err!(ErrorCode::InvalidLiquidationSession),
        };
        Ok(a.market
            .prepare_emergency_liquidation(
                &position,
                asset,
                args.collateral_debit,
                args.full,
                leverage_collateral_fee(&a.collateral_mint, clock.epoch)?,
                leverage_collateral_liquidation_fee(&a.collateral_mint, clock.epoch)?,
                leverage_collateral_fee(&a.debt_mint, clock.epoch)?,
                clock.unix_timestamp,
                clock.slot,
                ctx.accounts.futarchy_authority.revenue_share.swap_bps,
            )?
            .quote)
    }
}

impl PreviewFlashLiquidation<'_> {
    pub fn handle_health(ctx: Context<Self>, debt_asset: u8) -> Result<LiquidationHealth> {
        let clock = Clock::get()?;
        let a = &mut *ctx.accounts;
        let asset = MarketAsset::try_from_code(debt_asset)?;
        a.market.accrue_interest()?;
        a.market.update()?;
        let position = validate_position(
            &a.market,
            &a.borrow_position,
            &a.leverage_position,
            asset,
            &a.collateral_mint,
            &a.debt_mint,
        )?;
        a.market.flash_liquidation_health(
            &position,
            asset,
            leverage_collateral_liquidation_fee(&a.collateral_mint, clock.epoch)?,
        )
    }

    pub fn handle(ctx: Context<Self>, args: PreviewFlashLiquidationArgs) -> Result<FlashLiquidationQuote> {
        let clock = Clock::get()?;
        let a = &mut *ctx.accounts;
        let asset = MarketAsset::try_from_code(args.debt_asset)?;
        // Risk and interest refresh only this disposable read-only snapshot.
        a.market.accrue_interest()?;
        a.market.update()?;
        let position = validate_position(
            &a.market,
            &a.borrow_position,
            &a.leverage_position,
            asset,
            &a.collateral_mint,
            &a.debt_mint,
        )?;
        a.market.quote_flash_liquidation(
            &position,
            asset,
            args.max_repayment,
            args.full,
            leverage_collateral_fee(&a.collateral_mint, clock.epoch)?,
            leverage_collateral_liquidation_fee(&a.collateral_mint, clock.epoch)?,
            leverage_collateral_fee(&a.debt_mint, clock.epoch)?,
        )
    }
}

// Atomic hLP recovery preview

#[derive(Accounts)]
pub struct PreviewHlpFlash<'info> {
    #[account(constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    pub target_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    pub target_mint: Box<InterfaceAccount<'info, Mint>>,
    pub borrowed_mint: Box<InterfaceAccount<'info, Mint>>,
}
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct HlpExitPreview {
    pub target_net: u64,
    pub opposite_net: i128,
    pub target_debit: u64,
    pub opposite_debit: i128,
    pub debt_repaid: u64,
}

impl PreviewHlpFlash<'_> {
    pub fn exit(ctx: Context<Self>, target_asset: u8, hlp_amount: u64) -> Result<HlpExitPreview> {
        let a = ctx.accounts;
        let target = MarketAsset::try_from_code(target_asset)?;
        validate_hlp_authority_pdas(
            &a.market,
            a.market.key(),
            &a.futarchy_authority,
            a.futarchy_authority.key(),
        )?;
        a.market.assert_current_version()?;
        a.market.assert_started()?;
        require_keys_eq!(
            a.target_hlp_mint.key(),
            a.market.side(target).hlp_mint,
            ErrorCode::InvalidLpMintKey
        );
        require_keys_eq!(
            a.target_mint.key(),
            a.market.side(target).asset_mint,
            ErrorCode::InvalidMint
        );
        require_keys_eq!(
            a.borrowed_mint.key(),
            a.market.side(target.opposite()).asset_mint,
            ErrorCode::InvalidMint
        );
        require_supported_asset_mint(&a.target_mint)?;
        require_supported_asset_mint(&a.borrowed_mint)?;
        require!(a.target_hlp_mint.supply > 0, ErrorCode::InsufficientLiquidity);
        let clock = Clock::get()?;
        crate::instructions::reconcile_live_hlp_supply(&mut a.market, target, a.target_hlp_mint.supply, false)?;
        if !a.market.hlp_terminally_closed(target) {
            a.market.accrue_interest_to_slot(clock.slot)?;
            a.market.update_for_liquidity_change()?;
            a.market.settle_hlp_funding()?;
        }
        let receipt = a.market.withdraw_single_sided(target, hlp_amount)?;
        let fee = crate::token::get_transfer_fee_for_epoch(
            &a.target_mint.to_account_info(),
            receipt.target_amount_out,
            clock.epoch,
        )?;
        let opposite_net = crate::instructions::opposite_after_transfer(
            &a.borrowed_mint.to_account_info(),
            receipt.opposite_amount_out,
            clock.epoch,
        )?;
        Ok(HlpExitPreview {
            target_net: receipt
                .target_amount_out
                .checked_sub(fee)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            opposite_net,
            target_debit: receipt.target_amount_out,
            opposite_debit: receipt.opposite_amount_out,
            debt_repaid: receipt.debt_repaid,
        })
    }

    pub fn handle(ctx: Context<Self>, target_asset: u8) -> Result<HlpFlashQuote> {
        let a = ctx.accounts;
        let target = MarketAsset::try_from_code(target_asset)?;
        validate_hlp_authority_pdas(
            &a.market,
            a.market.key(),
            &a.futarchy_authority,
            a.futarchy_authority.key(),
        )?;
        a.market.assert_current_version()?;
        a.market.assert_started()?;
        require_keys_eq!(
            a.target_mint.key(),
            a.market.side(target).asset_mint,
            ErrorCode::InvalidMint
        );
        require_keys_eq!(
            a.borrowed_mint.key(),
            a.market.side(target.opposite()).asset_mint,
            ErrorCode::InvalidMint
        );
        require_supported_asset_mint(&a.target_mint)?;
        require_supported_asset_mint(&a.borrowed_mint)?;
        let clock = Clock::get()?;
        a.market.accrue_interest_to_slot(clock.slot)?;
        a.market.prepare_amm_for_swap(clock.slot)?;
        a.market.advance_one_amm_controller_target(clock.slot)?;
        require_keys_eq!(
            a.target_hlp_mint.key(),
            a.market.side(target).hlp_mint,
            ErrorCode::InvalidLpMintKey
        );
        require!(
            a.target_hlp_mint.supply > 0
                || a.market
                    .hlp_funding_limit
                    .spot_position(target.opposite())
                    .amount(target)
                    > 0,
            ErrorCode::InsufficientLiquidity
        );
        crate::instructions::reconcile_live_hlp_supply(&mut a.market, target, a.target_hlp_mint.supply, false)?;
        a.market
            .price_hlp_flash_recovery(
                target,
                leverage_collateral_fee(&a.target_mint, clock.epoch)?,
                leverage_collateral_fee(&a.borrowed_mint, clock.epoch)?,
            )
            .map(|(quote, _)| quote)
    }
}
#[cfg(test)]
mod tests {
    include!("../tests/instructions/preview.rs");
}
