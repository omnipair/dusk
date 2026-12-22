use crate::transitions::amm::SwapRequest;
use anchor_lang::prelude::*;
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount},
};

use crate::{
    constants::*,
    errors::ErrorCode,
    events::{LeveragePositionUpdated, LeverageSwapReceipt, MarketEventMetadata, SwapExecuted, SwapOrigin},
    generate_market_seeds,
    state::{FutarchyAuthority, LeveragePosition, Market, MarketAsset, ReferralAccrual, ReferralPartner},
    token::{get_transfer_fee_for_epoch, transfer_checked_with_remaining_accounts},
    transitions::liquidity::SwapCashPolicy,
};

use super::settlement::{
    leverage_collateral_fee, leverage_swap_fee_credit, prepare_leverage_swap, record_interest_paid,
    settle_inline_leverage_hlp, validate_leverage_futarchy_pda, validate_leverage_market_pda, validate_leverage_mints,
    validate_leverage_reserve_accounts,
};
use crate::instructions::accounts::{
    require_reserve_custody, token_account_credit, token_program_for_mint, HlpSwapAccountLayout,
};
use crate::instructions::enforce_launch_same_transaction_guard;
use crate::instructions::referral::accounting::{referral_interest_accrued_event_at_slot, validate_referral_binding};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct DecreaseLeverageArgs {
    pub debt_asset: u8,
    pub collateral_amount: u64,
    pub min_repay_out: u64,
    /// Maximum gross debt-token remainder returned after repayment. Zero
    /// prevents wallet payouts; a bounded value permits final 1x rounding.
    pub max_surplus_out: u64,
    /// Minimum debt-token surplus the owner's account must be credited,
    /// measured after any transfer fee. Zero accepts any surplus.
    pub min_surplus_credit: u64,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(args: DecreaseLeverageArgs)]
pub struct DecreaseLeverage<'info> {
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,

    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    #[account(address = leverage_position.owner)]
    /// CHECK: Owner address bound by leverage_position.
    pub position_owner: AccountInfo<'info>,

    #[account(
        mut,
        seeds = [
            LEVERAGE_POSITION_SEED_PREFIX,
            market.key().as_ref(),
            leverage_position.owner.as_ref(),
            leverage_position.namespace_authority.as_ref(),
            leverage_position.position_id.as_ref(),
        ],
        bump = leverage_position.bump,
        constraint = leverage_position.market == market.key() @ ErrorCode::InvalidLeveragePosition,
        constraint = leverage_position.debt_asset == args.debt_asset @ ErrorCode::InvalidLeveragePosition,
    )]
    pub leverage_position: Box<Account<'info, LeveragePosition>>,

    pub debt_mint: Box<InterfaceAccount<'info, Mint>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut)]
    pub debt_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub collateral_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut, constraint = owner_debt_account.owner == leverage_position.owner @ ErrorCode::InvalidTokenAccount,
        constraint = owner_debt_account.mint == debt_mint.key() @ ErrorCode::InvalidTokenAccount)]
    pub owner_debt_account: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        seeds = [
            LEVERAGE_COLLATERAL_VAULT_SEED_PREFIX,
            market.key().as_ref(),
            collateral_mint.key().as_ref(),
        ],
        bump,
        constraint = leverage_collateral_vault.mint == collateral_mint.key() @ ErrorCode::InvalidVault,
        constraint = leverage_collateral_vault.owner == market.key() @ ErrorCode::InvalidVault
    )]
    pub leverage_collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    pub referral_partner: Option<Box<Account<'info, ReferralPartner>>>,

    #[account(mut)]
    pub referral_accrual: Option<Box<Account<'info, ReferralAccrual>>>,

    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: Canonical Instructions sysvar for the launch split guard.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> DecreaseLeverage<'info> {
    pub fn validate_at(&self, args: &DecreaseLeverageArgs, unix_timestamp: i64) -> Result<()> {
        validate_leverage_market_pda(&self.market, self.market.key())?;
        validate_leverage_futarchy_pda(self.futarchy_authority.bump, self.futarchy_authority.key())?;
        self.market.assert_started_at(unix_timestamp)?;
        require_keys_eq!(self.owner.key(), self.position_owner.key(), ErrorCode::InvalidSigner);
        require!(args.collateral_amount > 0, ErrorCode::AmountZero);
        let debt_asset = MarketAsset::try_from_code(args.debt_asset)?;
        enforce_launch_same_transaction_guard(
            &self.market,
            self.market.key(),
            debt_asset.opposite(),
            unix_timestamp,
            &self.instructions_sysvar.to_account_info(),
            false,
        )?;
        validate_leverage_mints(&self.market, debt_asset, &self.debt_mint, &self.collateral_mint)?;
        validate_leverage_reserve_accounts(
            &self.market,
            debt_asset,
            &self.debt_mint,
            &self.collateral_mint,
            &self.debt_reserve_vault,
            &self.collateral_reserve_vault,
        )?;
        self.leverage_position.require_open()?;
        validate_referral_binding(
            None,
            self.leverage_position.referral_partner,
            self.leverage_position.referral_interest_share_bps,
            true,
            &self.futarchy_authority,
            self.referral_partner.as_deref(),
            self.referral_accrual.as_deref(),
            self.market.key(),
            &self.debt_mint,
        )?;
        Ok(())
    }

    pub fn handle_decrease(
        ctx: Context<'_, '_, '_, 'info, Self>,
        args: DecreaseLeverageArgs,
        current_slot: u64,
        current_unix_timestamp: i64,
    ) -> Result<()> {
        let h_lp_accounts = {
            let market: &Market = &ctx.accounts.market;
            HlpSwapAccountLayout::try_from((market, ctx.remaining_accounts))?
        };
        let market_key = ctx.accounts.market.key();
        let owner_key = ctx.accounts.owner.key();
        let debt_asset = MarketAsset::try_from_code(args.debt_asset)?;
        let collateral_asset = debt_asset.opposite();
        let debt_mint_key = ctx.accounts.debt_mint.key();
        let collateral_mint_key = ctx.accounts.collateral_mint.key();
        let shares_before = ctx.accounts.leverage_position.debt_shares;
        let position_key = ctx.accounts.leverage_position.key();

        // Return position collateral to the reserve and measure its net credit.
        let collateral_token_program = token_program_for_mint(
            &ctx.accounts.collateral_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        let collateral_reserve_balance_before = ctx.accounts.collateral_reserve_vault.amount;
        transfer_checked_with_remaining_accounts(
            ctx.accounts.market.to_account_info(),
            ctx.accounts.leverage_collateral_vault.to_account_info(),
            ctx.accounts.collateral_reserve_vault.to_account_info(),
            ctx.accounts.collateral_mint.to_account_info(),
            collateral_token_program,
            args.collateral_amount,
            ctx.accounts.collateral_mint.decimals,
            &[&generate_market_seeds!(ctx.accounts.market)[..]],
            h_lp_accounts.hook_accounts(ctx.remaining_accounts),
        )?;
        ctx.accounts.collateral_reserve_vault.reload()?;
        let collateral_reserve_credit = token_account_credit(
            collateral_reserve_balance_before,
            &ctx.accounts.collateral_reserve_vault,
        )?;
        require!(collateral_reserve_credit > 0, ErrorCode::AmountZero);

        // Quote the credited collateral as a debt repayment.
        crate::instructions::accounting::accrue_market_interest(
            &mut ctx.accounts.market,
            current_slot,
            ctx.accounts.event_authority.to_account_info(),
            &ctx.accounts.futarchy_authority,
        )?;
        let mut prepared_swap = prepare_leverage_swap(
            &mut ctx.accounts.market,
            SwapRequest {
                current_slot,
                current_unix_timestamp,
                asset_in: collateral_asset,
                reserve_credit: collateral_reserve_credit,
                protocol_fee_bps: ctx.accounts.futarchy_authority.revenue_share.swap_bps,
            },
            SwapCashPolicy::Decrease {
                debt_asset,
                debt_shares: ctx.accounts.leverage_position.debt_shares,
                debt_principal: ctx.accounts.leverage_position.debt_principal,
            },
        )?;
        let swap = prepared_swap.leverage_quote();
        let swap_fee_credit = leverage_swap_fee_credit(&swap)?;

        // Commit position accounting and settle hLP exposure and interest.
        let receipt = ctx.accounts.market.decrease_leverage(
            &mut ctx.accounts.leverage_position,
            args.collateral_amount,
            args.min_repay_out,
            args.max_surplus_out,
            &mut prepared_swap,
            swap_fee_credit,
            ctx.accounts.futarchy_authority.revenue_share.swap_bps,
            ctx.accounts.futarchy_authority.protocol_auction_split,
            current_slot,
            current_unix_timestamp,
            leverage_collateral_fee(&ctx.accounts.collateral_mint, Clock::get()?.epoch)?,
        )?;

        settle_inline_leverage_hlp(
            &mut ctx.accounts.market,
            &ctx.accounts.token_2022_program,
            ctx.remaining_accounts,
            h_lp_accounts,
            receipt.base_hlp_rebalance,
            receipt.quote_hlp_rebalance,
            ctx.accounts.event_authority.to_account_info(),
        )?;
        let burned = shares_before
            .checked_sub(ctx.accounts.leverage_position.debt_shares)
            .ok_or(ErrorCode::DebtMathOverflow)?;
        let earned_protocol_q64 = ctx.accounts.leverage_position.referral_debt_basis.realize(
            burned,
            ctx.accounts
                .market
                .side(debt_asset)
                .fees
                .ledger
                .protocol_borrow_index_q64,
        )?;
        let referral_receipt = record_interest_paid(
            &mut ctx.accounts.market,
            debt_asset,
            &ctx.accounts.debt_mint,
            &ctx.accounts.futarchy_authority,
            ctx.accounts.leverage_position.referral_partner,
            ctx.accounts.leverage_position.referral_interest_share_bps,
            ctx.accounts.referral_partner.as_deref(),
            ctx.accounts.referral_accrual.as_deref_mut(),
            receipt.interest_paid,
            receipt.protocol_paid,
            earned_protocol_q64,
        )?;

        // Return output not needed to burn debt shares, including final 1x
        // rounding, within the outflow breaker's room; the rest is parked for
        // the owner, so a decrease never waits for the breaker.
        let room = ctx.accounts.market.close_payout_room(debt_asset, current_slot)?;
        let paid = receipt.owner_residual.min(room);
        let parked = receipt.owner_residual - paid;
        let owner_before = ctx.accounts.owner_debt_account.amount;
        if paid > 0 {
            transfer_checked_with_remaining_accounts(
                ctx.accounts.market.to_account_info(),
                ctx.accounts.debt_reserve_vault.to_account_info(),
                ctx.accounts.owner_debt_account.to_account_info(),
                ctx.accounts.debt_mint.to_account_info(),
                token_program_for_mint(
                    &ctx.accounts.debt_mint,
                    &ctx.accounts.token_program,
                    &ctx.accounts.token_2022_program,
                )?,
                paid,
                ctx.accounts.debt_mint.decimals,
                &[&generate_market_seeds!(ctx.accounts.market)[..]],
                h_lp_accounts.hook_accounts(ctx.remaining_accounts),
            )?;
        }
        ctx.accounts.owner_debt_account.reload()?;
        let owner_credit = token_account_credit(owner_before, &ctx.accounts.owner_debt_account)?;
        // The owner bounds the surplus leg independently of the repayment: what
        // it realized, paid now or parked, net of one transfer fee.
        let realized_credit = if parked == 0 {
            owner_credit
        } else {
            receipt
                .owner_residual
                .checked_sub(get_transfer_fee_for_epoch(
                    &ctx.accounts.debt_mint.to_account_info(),
                    receipt.owner_residual,
                    Clock::get()?.epoch,
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?
        };
        require_gte!(realized_credit, args.min_surplus_credit, ErrorCode::SlippageExceeded);
        ctx.accounts
            .market
            .park_payout(&mut ctx.accounts.leverage_position, parked)?;
        // Reconcile physical reserve custody after inline settlement.
        ctx.accounts.debt_reserve_vault.reload()?;
        ctx.accounts.collateral_reserve_vault.reload()?;
        require_reserve_custody(
            ctx.accounts.debt_reserve_vault.amount,
            ctx.accounts.market.side(debt_asset),
        )?;
        require_reserve_custody(
            ctx.accounts.collateral_reserve_vault.amount,
            ctx.accounts.market.side(collateral_asset),
        )?;

        crate::instructions::accounting::emit_interest_paid(
            &ctx.accounts.market,
            debt_asset,
            crate::events::DebtSource::Margin,
            Some(position_key),
            referral_receipt.quote,
            0,
            ctx.accounts.event_authority.to_account_info(),
        )?;
        if let Some(event) = referral_interest_accrued_event_at_slot(
            &referral_receipt,
            market_key,
            position_key,
            owner_key,
            owner_key,
            debt_mint_key,
            current_slot,
        )? {
            emit_cpi!(event);
        }

        // Emit the final position state.
        let swap_event = LeverageSwapReceipt::new(
            swap,
            swap_fee_credit,
            ctx.accounts.market.base_side.reserves.live_reserve,
            ctx.accounts.market.quote_side.reserves.live_reserve,
        )?;
        emit_cpi!(SwapExecuted::from_leverage(
            market_key,
            owner_key,
            owner_key,
            position_key,
            SwapOrigin::LeverageDecrease,
            current_slot,
            swap_event,
            swap.start_price_e18,
            &ctx.accounts.market,
        )?);
        emit_cpi!(LeveragePositionUpdated {
            market: market_key,
            position: position_key,
            owner: owner_key,
            debt_asset_mint: debt_mint_key,
            collateral_asset_mint: collateral_mint_key,
            owner_debit: 0,
            borrowed_amount: receipt.borrowed_amount,
            debt_delta: receipt.debt_delta,
            collateral_delta: receipt.collateral_delta,
            debt_amount: receipt.debt_amount,
            debt_shares: receipt.debt_shares,
            collateral_amount: receipt.collateral_amount,
            margin_terms: ctx.accounts.leverage_position.margin_terms,
            closeout_value: receipt.closeout_value,
            owner_credit,
            parked,
            interest_paid: receipt.interest_paid,
            swap: Some(swap_event),
            metadata: MarketEventMetadata::at_slot(owner_key, market_key, current_slot),
        });
        Ok(())
    }
}
