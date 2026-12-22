use anchor_lang::prelude::*;
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount},
};

use crate::{
    account::get_size_with_discriminator,
    constants::{MARKET_V2_SEED_PREFIX, REFERRAL_ACCRUAL_SEED_PREFIX, REFERRAL_PARTNER_SEED_PREFIX},
    errors::ErrorCode,
    events::{MarketEventMetadata, ReferralInterestClaimed},
    generate_market_seeds,
    instructions::accounts::{
        require_reserve_custody, require_supported_asset_mint, token_account_credit, token_account_debit,
        token_program_for_mint, validate_swap_fee_custody_accounts,
    },
    state::{Market, ReferralAccrual, ReferralPartner},
    token::transfer_checked_with_remaining_accounts,
};

#[derive(Accounts)]
pub struct InitializeReferralAccrual<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(
        seeds = [REFERRAL_PARTNER_SEED_PREFIX, referral_partner.authority.as_ref()],
        bump = referral_partner.bump
    )]
    pub referral_partner: Box<Account<'info, ReferralPartner>>,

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

    pub asset_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        init_if_needed,
        payer = payer,
        space = get_size_with_discriminator::<ReferralAccrual>(),
        seeds = [
            REFERRAL_ACCRUAL_SEED_PREFIX,
            referral_partner.key().as_ref(),
            market.key().as_ref(),
            asset_mint.key().as_ref(),
        ],
        bump
    )]
    pub referral_accrual: Box<Account<'info, ReferralAccrual>>,

    pub system_program: Program<'info, System>,
}

impl<'info> InitializeReferralAccrual<'info> {
    pub fn handle_initialize(ctx: Context<Self>) -> Result<()> {
        let InitializeReferralAccrual {
            referral_partner,
            market,
            asset_mint,
            referral_accrual,
            ..
        } = ctx.accounts;
        let referral_partner_key = referral_partner.key();
        let market_key = market.key();
        let asset_mint_key = asset_mint.key();

        market.asset_for_mint(asset_mint_key)?;

        // Initialize once, then require exact identity on idempotent calls.
        let accrual = referral_accrual;
        if accrual.referral_partner == Pubkey::default() {
            accrual.initialize(
                referral_partner_key,
                market_key,
                asset_mint_key,
                ctx.bumps.referral_accrual,
            )?;
        } else {
            require_keys_eq!(
                accrual.referral_partner,
                referral_partner_key,
                ErrorCode::InvalidReferralAccrual
            );
            require_keys_eq!(accrual.market, market_key, ErrorCode::InvalidReferralAccrual);
            require_keys_eq!(accrual.asset_mint, asset_mint_key, ErrorCode::InvalidReferralAccrual);
        }
        Ok(())
    }
}

#[event_cpi]
#[derive(Accounts)]
pub struct ClaimReferralInterest<'info> {
    #[account(
        mut,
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

    #[account(mut)]
    pub authority: Signer<'info>,

    #[account(
        seeds = [REFERRAL_PARTNER_SEED_PREFIX, authority.key().as_ref()],
        bump = referral_partner.bump,
        constraint = referral_partner.authority == authority.key() @ ErrorCode::InvalidReferralPartner
    )]
    pub referral_partner: Box<Account<'info, ReferralPartner>>,

    pub asset_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        mut,
        seeds = [
            REFERRAL_ACCRUAL_SEED_PREFIX,
            referral_partner.key().as_ref(),
            market.key().as_ref(),
            asset_mint.key().as_ref(),
        ],
        bump = referral_accrual.bump,
        constraint = referral_accrual.referral_partner == referral_partner.key() @ ErrorCode::InvalidReferralAccrual,
        constraint = referral_accrual.market == market.key() @ ErrorCode::InvalidReferralAccrual,
        constraint = referral_accrual.asset_mint == asset_mint.key() @ ErrorCode::InvalidReferralAccrual
    )]
    pub referral_accrual: Box<Account<'info, ReferralAccrual>>,

    #[account(mut)]
    pub reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut)]
    pub recipient_token_account: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> ClaimReferralInterest<'info> {
    pub fn validate(&self) -> Result<()> {
        require_supported_asset_mint(&self.asset_mint)?;
        validate_swap_fee_custody_accounts(&self.market, &self.asset_mint, &self.reserve_vault)?;

        // Bind the claim destination to the partner's configured recipient.
        require_keys_eq!(
            self.recipient_token_account.owner,
            self.referral_partner.recipient,
            ErrorCode::InvalidRecipient
        );
        require_keys_eq!(
            self.recipient_token_account.mint,
            self.asset_mint.key(),
            ErrorCode::InvalidTokenAccount
        );
        require_keys_eq!(
            *self.recipient_token_account.to_account_info().owner,
            *self.asset_mint.to_account_info().owner,
            ErrorCode::InvalidTokenProgram
        );
        require!(self.referral_accrual.amount > 0, ErrorCode::AmountZero);
        Ok(())
    }

    pub fn handle_claim(ctx: Context<'_, '_, '_, 'info, Self>) -> Result<()> {
        // At most the outflow breaker's room; the rest stays accrued.
        let asset = ctx.accounts.market.asset_for_mint(ctx.accounts.asset_mint.key())?;
        let room = ctx.accounts.market.payout_room(asset, Clock::get()?.slot)?;
        let amount = ctx.accounts.referral_accrual.amount.min(room);
        // Snapshot both token accounts so transfer effects are measured exactly.
        let vault_balance_before = ctx.accounts.reserve_vault.amount;
        let recipient_balance_before = ctx.accounts.recipient_token_account.amount;
        let token_program = token_program_for_mint(
            &ctx.accounts.asset_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        transfer_checked_with_remaining_accounts(
            ctx.accounts.market.to_account_info(),
            ctx.accounts.reserve_vault.to_account_info(),
            ctx.accounts.recipient_token_account.to_account_info(),
            ctx.accounts.asset_mint.to_account_info(),
            token_program,
            amount,
            ctx.accounts.asset_mint.decimals,
            &[&generate_market_seeds!(ctx.accounts.market)[..]],
            ctx.remaining_accounts,
        )?;
        ctx.accounts.reserve_vault.reload()?;
        ctx.accounts.recipient_token_account.reload()?;

        // Verify the vault debit before retiring accrual and market liabilities.
        let vault_debit = token_account_debit(vault_balance_before, &ctx.accounts.reserve_vault)?;
        let recipient_credit = token_account_credit(recipient_balance_before, &ctx.accounts.recipient_token_account)?;
        require_eq!(vault_debit, amount, ErrorCode::InvalidReferralAccrual);
        ctx.accounts.referral_accrual.claim(vault_debit)?;
        ctx.accounts
            .market
            .side_mut(asset)
            .settle_referral_interest_claim(vault_debit)?;
        require_reserve_custody(ctx.accounts.reserve_vault.amount, ctx.accounts.market.side(asset))?;

        emit_cpi!(ReferralInterestClaimed {
            market: ctx.accounts.market.key(),
            referral_partner: ctx.accounts.referral_partner.key(),
            referral_accrual: ctx.accounts.referral_accrual.key(),
            authority: ctx.accounts.referral_partner.authority,
            recipient: ctx.accounts.referral_partner.recipient,
            asset_mint: ctx.accounts.asset_mint.key(),
            vault_debit,
            recipient_credit,
            remaining_accrual: ctx.accounts.referral_accrual.amount,
            metadata: MarketEventMetadata::new(ctx.accounts.authority.key(), ctx.accounts.market.key())?,
        });
        Ok(())
    }
}
