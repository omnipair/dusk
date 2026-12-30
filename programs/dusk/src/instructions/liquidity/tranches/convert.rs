use crate::{
    account::get_size_with_discriminator,
    constants::{MARKET_V2_SEED_PREFIX, YIELD_ACCOUNT_SEED_PREFIX},
    errors::ErrorCode,
    generate_market_seeds,
    instructions::accounts::validate_owner_lp_account,
    state::{JuniorExitAccount, JuniorExitConfig, Market, MarketAsset, YieldAccount, YieldTokenKind},
    token::{token_burn, token_mint_to},
};
use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, Token2022, TokenAccount};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub enum TrancheAction {
    Enter { senior_amount: u64, minimum_junior: u64 },
    RequestExit { junior_amount: u64 },
    ConvertExit { minimum_senior: u64 },
    CancelExit,
}

#[event]
pub struct TrancheConverted {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub action: u8,
    pub senior_amount: u64,
    pub junior_amount: u64,
    pub junior_fee: u64,
    pub ready_at: u64,
    pub expires_at: u64,
}

#[event_cpi]
#[derive(Accounts)]
pub struct ConvertTranche<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(mut, constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(seeds=[crate::constants::FUTARCHY_AUTHORITY_SEED_PREFIX],bump=futarchy_authority.bump)]
    pub futarchy_authority: Box<Account<'info, crate::state::FutarchyAuthority>>,

    #[account(mut, address = market.srlp_mint)]
    pub senior_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, address = market.junior_mint)]
    pub junior_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub owner_senior: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub owner_junior: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(init_if_needed, payer = owner, space = get_size_with_discriminator::<JuniorExitAccount>(),
        seeds = [b"junior_exit", market.key().as_ref(), owner.key().as_ref(), junior_mint.key().as_ref()], bump)]
    pub exit: Box<Account<'info, JuniorExitAccount>>,
    #[account(init_if_needed, payer = owner, space = get_size_with_discriminator::<YieldAccount>(),
        seeds = [YIELD_ACCOUNT_SEED_PREFIX, market.key().as_ref(), owner.key().as_ref(), senior_mint.key().as_ref(), market.base_side.asset_mint.as_ref(), &[YieldTokenKind::Srlp.code()]], bump)]
    pub senior_base_yield: Box<Account<'info, YieldAccount>>,
    #[account(init_if_needed, payer = owner, space = get_size_with_discriminator::<YieldAccount>(),
        seeds = [YIELD_ACCOUNT_SEED_PREFIX, market.key().as_ref(), owner.key().as_ref(), senior_mint.key().as_ref(), market.quote_side.asset_mint.as_ref(), &[YieldTokenKind::Srlp.code()]], bump)]
    pub senior_quote_yield: Box<Account<'info, YieldAccount>>,
    #[account(init_if_needed, payer = owner, space = get_size_with_discriminator::<YieldAccount>(),
        seeds = [YIELD_ACCOUNT_SEED_PREFIX, market.key().as_ref(), owner.key().as_ref(), junior_mint.key().as_ref(), market.base_side.asset_mint.as_ref(), &[YieldTokenKind::Junior.code()]], bump)]
    pub junior_base_yield: Box<Account<'info, YieldAccount>>,
    #[account(init_if_needed, payer = owner, space = get_size_with_discriminator::<YieldAccount>(),
        seeds = [YIELD_ACCOUNT_SEED_PREFIX, market.key().as_ref(), owner.key().as_ref(), junior_mint.key().as_ref(), market.quote_side.asset_mint.as_ref(), &[YieldTokenKind::Junior.code()]], bump)]
    pub junior_quote_yield: Box<Account<'info, YieldAccount>>,
    pub token_2022_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
}

impl<'info> ConvertTranche<'info> {
    pub fn handle_convert(ctx: Context<'_, '_, '_, 'info, Self>, action: TrancheAction) -> Result<()> {
        let a = &mut *ctx.accounts;
        let owner = a.owner.key();
        let market_key = a.market.key();
        a.market.assert_current_version()?;
        validate_owner_lp_account(owner, &a.senior_mint, &a.owner_senior)?;
        validate_owner_lp_account(owner, &a.junior_mint, &a.owner_junior)?;
        let slot = Clock::get()?.slot;
        crate::instructions::accounting::accrue_market_interest(
            &mut a.market,
            slot,
            a.event_authority.to_account_info(),
            &a.futarchy_authority,
        )?;
        a.market.reconcile_live_srlp_supply(a.senior_mint.supply)?;
        a.market.reconcile_junior_receipts(a.junior_mint.supply)?;
        a.market.checkpoint_junior_seed()?;
        // No fee flush is needed first: swap-fee allocation carries forward
        // whenever srLP supply is positive. Conversion reclassifies existing
        // srLP between the senior and junior lanes and mints none, so the
        // retained recenter surcharge needs no entry pricing here either.
        if a.exit.owner == Pubkey::default() {
            a.exit.owner = owner;
            a.exit.market = market_key;
            a.exit.mint = a.junior_mint.key();
            a.exit.bump = ctx.bumps.exit;
        }
        require_keys_eq!(a.exit.owner, owner, ErrorCode::InvalidSigner);
        require_keys_eq!(a.exit.market, market_key, ErrorCode::InvalidMarket);
        require_keys_eq!(a.exit.mint, a.junior_mint.key(), ErrorCode::InvalidLpMintKey);
        super::super::initialize_or_validate_yield_account(
            &mut a.senior_base_yield,
            owner,
            market_key,
            a.senior_mint.key(),
            a.market.base_side.asset_mint,
            YieldTokenKind::Srlp,
            ctx.bumps.senior_base_yield,
        )?;
        super::super::initialize_or_validate_yield_account(
            &mut a.senior_quote_yield,
            owner,
            market_key,
            a.senior_mint.key(),
            a.market.quote_side.asset_mint,
            YieldTokenKind::Srlp,
            ctx.bumps.senior_quote_yield,
        )?;
        super::super::initialize_or_validate_yield_account(
            &mut a.junior_base_yield,
            owner,
            market_key,
            a.junior_mint.key(),
            a.market.base_side.asset_mint,
            YieldTokenKind::Junior,
            ctx.bumps.junior_base_yield,
        )?;
        super::super::initialize_or_validate_yield_account(
            &mut a.junior_quote_yield,
            owner,
            market_key,
            a.junior_mint.key(),
            a.market.quote_side.asset_mint,
            YieldTokenKind::Junior,
            ctx.bumps.junior_quote_yield,
        )?;
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let (senior, junior) = if asset == MarketAsset::Base {
                (&mut a.senior_base_yield, &mut a.junior_base_yield)
            } else {
                (&mut a.senior_quote_yield, &mut a.junior_quote_yield)
            };
            require_gte!(
                junior.escrow_balance,
                a.exit.ticket.receipts,
                ErrorCode::BrokenInvariant
            );
            let fees = &a.market.side(asset).fees;
            senior.accrue(
                a.owner_senior.amount,
                fees.swap_fee_growth_index_q64,
                fees.interest_growth_index_q64,
            )?;
            junior.accrue(
                a.owner_junior.amount,
                fees.junior.swap_growth_q64,
                fees.junior.interest_growth_q64,
            )?;
        }
        let previous_exit_receipts = a.exit.ticket.receipts;
        let mut receipt = TrancheConverted {
            market: market_key,
            owner,
            action: 0,
            senior_amount: 0,
            junior_amount: 0,
            junior_fee: 0,
            ready_at: 0,
            expires_at: 0,
        };
        match action {
            TrancheAction::Enter {
                senior_amount,
                minimum_junior,
            } => {
                require_gte!(a.owner_senior.amount, senior_amount, ErrorCode::InsufficientBalance);
                let supply = a.market.base_side.shares.srlp_supply;
                let junior_amount = a.market.tranches.enter(senior_amount, supply)?;
                require_gte!(junior_amount, minimum_junior, ErrorCode::InsufficientOutputAmount);
                token_burn(
                    a.owner.to_account_info(),
                    a.token_2022_program.to_account_info(),
                    a.senior_mint.to_account_info(),
                    a.owner_senior.to_account_info(),
                    senior_amount,
                    &[],
                )?;
                token_mint_to(
                    a.market.to_account_info(),
                    a.token_2022_program.to_account_info(),
                    a.junior_mint.to_account_info(),
                    a.owner_junior.to_account_info(),
                    junior_amount,
                    &[&generate_market_seeds!(a.market)[..]],
                )?;
                receipt.senior_amount = senior_amount;
                receipt.junior_amount = junior_amount;
            }
            TrancheAction::RequestExit { junior_amount } => {
                require_gte!(a.owner_junior.amount, junior_amount, ErrorCode::InsufficientBalance);
                let config = JuniorExitConfig::default();
                receipt.junior_fee = a
                    .exit
                    .ticket
                    .request(&mut a.market.tranches, &config, junior_amount, slot)?;
                token_burn(
                    a.owner.to_account_info(),
                    a.token_2022_program.to_account_info(),
                    a.junior_mint.to_account_info(),
                    a.owner_junior.to_account_info(),
                    junior_amount,
                    &[],
                )?;
                a.market.junior_exit_config = config;
                receipt.action = 1;
                receipt.junior_amount = junior_amount;
            }
            TrancheAction::ConvertExit { minimum_senior } => {
                // A pending hLP loss blocks conversion, so a holder cannot
                // take senior receipts ahead of its write-off. The exercise
                // window does not run during recorded loss restrictions since
                // the request; it can exceed the slots since ready_at only by
                // restriction during notice, so it is capped there.
                let blocked = a
                    .market
                    .junior_conversion_blocked(Some((slot, ctx.remaining_accounts)))?;
                let ticket = a.exit.ticket;
                let restricted = a
                    .market
                    .tranches
                    .restricted_slots_at(slot)?
                    .saturating_sub(ticket.restricted_slots_at_request)
                    .min(slot.saturating_sub(ticket.ready_at));
                receipt.junior_amount = ticket.receipts;
                let senior_amount = a
                    .exit
                    .ticket
                    .convert(&mut a.market.tranches, slot, restricted, blocked)?;
                require_gte!(senior_amount, minimum_senior, ErrorCode::InsufficientOutputAmount);
                token_mint_to(
                    a.market.to_account_info(),
                    a.token_2022_program.to_account_info(),
                    a.senior_mint.to_account_info(),
                    a.owner_senior.to_account_info(),
                    senior_amount,
                    &[&generate_market_seeds!(a.market)[..]],
                )?;
                receipt.action = 2;
                receipt.senior_amount = senior_amount;
            }
            TrancheAction::CancelExit => {
                let junior_amount = a.exit.ticket.cancel(&mut a.market.tranches)?;
                token_mint_to(
                    a.market.to_account_info(),
                    a.token_2022_program.to_account_info(),
                    a.junior_mint.to_account_info(),
                    a.owner_junior.to_account_info(),
                    junior_amount,
                    &[&generate_market_seeds!(a.market)[..]],
                )?;
                receipt.action = 3;
                receipt.junior_amount = junior_amount;
            }
        }
        a.market.sync_junior_restriction(slot)?;
        let next_exit_receipts = a.exit.ticket.receipts;
        a.junior_base_yield.escrow_balance = a
            .junior_base_yield
            .escrow_balance
            .checked_sub(previous_exit_receipts)
            .and_then(|value| value.checked_add(next_exit_receipts))
            .ok_or(ErrorCode::BrokenInvariant)?;
        a.junior_quote_yield.escrow_balance = a
            .junior_quote_yield
            .escrow_balance
            .checked_sub(previous_exit_receipts)
            .and_then(|value| value.checked_add(next_exit_receipts))
            .ok_or(ErrorCode::BrokenInvariant)?;
        a.market.synchronize_tranche_income();
        a.market.assert_market_invariants()?;
        receipt.ready_at = a.exit.ticket.ready_at;
        receipt.expires_at = a.exit.ticket.expires_at;
        emit_cpi!(receipt);
        Ok(())
    }
}
