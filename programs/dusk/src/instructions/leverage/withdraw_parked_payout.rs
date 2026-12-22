use crate::{
    constants::*,
    errors::ErrorCode,
    events::{MarketEventMetadata, ParkedPayoutWithdrawn},
    generate_market_seeds,
    instructions::accounts::{require_supported_asset_mint, token_program_for_mint},
    state::{LeveragePosition, Market, MarketAsset},
    token::transfer_checked_with_remaining_accounts,
};
use anchor_lang::prelude::*;
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct WithdrawParkedPayoutArgs {
    pub min_debt_out: u64,
}

/// Pays a leverage position's parked payout, what the outflow breaker's
/// payout room allows now; the rest stays parked for a later call. Owner
/// only: the owner chooses when and in what size it leaves, so no third party
/// can split it into transfers that each pay a transfer fee.
#[event_cpi]
#[derive(Accounts)]
pub struct WithdrawParkedPayout<'info> {
    #[account(mut, constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion, seeds = [MARKET_V2_SEED_PREFIX, market.base_side.asset_mint.as_ref(), market.quote_side.asset_mint.as_ref(), market.params_hash.as_ref()], bump = market.bump)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(mut, seeds = [LEVERAGE_POSITION_SEED_PREFIX, market.key().as_ref(), leverage_position.owner.as_ref(), leverage_position.namespace_authority.as_ref(), leverage_position.position_id.as_ref()], bump = leverage_position.bump,
        constraint = leverage_position.owner == owner.key() @ ErrorCode::InvalidSigner,
        constraint = leverage_position.market == market.key() @ ErrorCode::InvalidLeveragePosition)]
    pub leverage_position: Box<Account<'info, LeveragePosition>>,
    pub debt_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut,
        constraint = debt_reserve_vault.owner == market.key() @ ErrorCode::InvalidVault,
        constraint = debt_reserve_vault.mint == debt_mint.key() @ ErrorCode::InvalidVault)]
    pub debt_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, constraint = owner_debt_account.owner == owner.key() @ ErrorCode::InvalidTokenAccount,
        constraint = owner_debt_account.mint == debt_mint.key() @ ErrorCode::InvalidTokenAccount)]
    pub owner_debt_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> WithdrawParkedPayout<'info> {
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>, args: WithdrawParkedPayoutArgs) -> Result<()> {
        ctx.accounts.market.assert_started()?;
        let parked = ctx.accounts.leverage_position.parked_payout;
        require!(parked > 0, ErrorCode::InsufficientAmount);
        let asset = MarketAsset::try_from_code(ctx.accounts.leverage_position.debt_asset)?;
        let side = ctx.accounts.market.side(asset);
        require_keys_eq!(side.asset_mint, ctx.accounts.debt_mint.key(), ErrorCode::InvalidMint);
        require_keys_eq!(
            side.reserve_vault,
            ctx.accounts.debt_reserve_vault.key(),
            ErrorCode::InvalidVault
        );
        require_supported_asset_mint(&ctx.accounts.debt_mint)?;
        let amount = parked.min(ctx.accounts.market.payout_room(asset, Clock::get()?.slot)?);
        let balance_before = ctx.accounts.owner_debt_account.amount;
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
            amount,
            ctx.accounts.debt_mint.decimals,
            &[&generate_market_seeds!(ctx.accounts.market)[..]],
            ctx.remaining_accounts,
        )?;
        ctx.accounts.owner_debt_account.reload()?;
        let received = ctx
            .accounts
            .owner_debt_account
            .amount
            .checked_sub(balance_before)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(received, args.min_debt_out, ErrorCode::SlippageExceeded);
        ctx.accounts
            .market
            .release_parked_payout(&mut ctx.accounts.leverage_position, amount)?;
        let position = &ctx.accounts.leverage_position;
        // Closes only an account with nothing left: no parked payout, no
        // collateral, no debt and no liquidation in progress.
        let closed = position.parked_payout == 0
            && position.collateral_amount == 0
            && position.debt_shares == 0
            && position.debt_principal == 0
            && position.require_idle().is_ok();
        emit_cpi!(ParkedPayoutWithdrawn {
            market: ctx.accounts.market.key(),
            position: position.key(),
            owner: ctx.accounts.owner.key(),
            debt_asset_mint: ctx.accounts.debt_mint.key(),
            received,
            remaining: position.parked_payout,
            closed,
            metadata: MarketEventMetadata::new(ctx.accounts.owner.key(), ctx.accounts.market.key())?,
        });
        if closed {
            ctx.accounts
                .leverage_position
                .close(ctx.accounts.owner.to_account_info())?;
        }
        Ok(())
    }
}
