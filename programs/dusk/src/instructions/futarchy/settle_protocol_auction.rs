use anchor_lang::prelude::*;
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount},
};

use crate::{
    constants::*,
    errors::ErrorCode,
    events::{MarketEventMetadata, ProtocolAuctionSettled},
    generate_market_seeds,
    state::{FutarchyAuthority, Market, ProtocolAuctionLane, ProtocolRevenueSource},
    token::{get_transfer_fee_for_epoch, is_fee_free_mint, transfer_checked_with_remaining_accounts},
    transitions::revenue::quote_protocol_auction_settlement,
};

use crate::instructions::accounts::{
    require_reserve_custody, require_supported_asset_mint, token_program_for_mint, validate_owner_asset_account,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct SettleProtocolAuctionArgs {
    pub lane: ProtocolAuctionLane,
    pub source: ProtocolRevenueSource,
    pub sold_amount: u64,
    pub max_payment_amount: u64,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(args: SettleProtocolAuctionArgs)]
pub struct SettleProtocolAuction<'info> {
    #[account(mut)]
    pub bidder: Signer<'info>,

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

    #[account(
        mut,
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    pub sold_mint: Box<InterfaceAccount<'info, Mint>>,
    pub accepted_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut)]
    pub sold_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub bidder_payment_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub bidder_receive_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub treasury_payment_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub staking_vault_payment_account: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> SettleProtocolAuction<'info> {
    /// Protocol interest paid since the last booking joins the liabilities
    /// before any auction reads them.
    pub fn book_pending_interest(&mut self) -> Result<()> {
        let split = self.futarchy_authority.protocol_auction_split;
        self.market.book_protocol_interest(split)
    }

    pub fn validate(&self, args: &SettleProtocolAuctionArgs) -> Result<()> {
        self.market.assert_started()?;
        self.futarchy_authority.validate()?;
        require!(args.sold_amount > 0, ErrorCode::AmountZero);
        require!(args.max_payment_amount > 0, ErrorCode::InsufficientAuctionPayment);

        // Bind the settlement to the configured auction and payment asset.
        let auction = self.futarchy_authority.auction_config(args.lane);
        require!(is_fee_free_mint(&self.accepted_mint)?, ErrorCode::InvalidMint);

        // Both revenue sources sit in the reserve vault.
        let sold_side = self.market.asset_for_mint(self.sold_mint.key())?;
        let market_side = self.market.side(sold_side);
        market_side.fees.assert_backed()?;
        require_keys_eq!(self.sold_mint.key(), market_side.asset_mint, ErrorCode::InvalidMint);
        require_keys_eq!(
            self.sold_vault.key(),
            market_side.reserve_vault,
            ErrorCode::InvalidVault
        );
        require_keys_eq!(self.sold_vault.mint, self.sold_mint.key(), ErrorCode::InvalidVault);
        require_keys_eq!(self.sold_vault.owner, self.market.key(), ErrorCode::InvalidVault);
        require_gte!(
            market_side.fees.protocol_auction_liability(args.lane, args.source),
            args.sold_amount,
            ErrorCode::UnbackedFeeLiability
        );
        require_reserve_custody(self.sold_vault.amount, market_side)?;

        let curve = market_side.fees.protocol_auction(args.lane, args.source);
        require_keys_eq!(self.accepted_mint.key(), curve.accepted_mint, ErrorCode::InvalidMint);

        // Validate the bidder and both revenue-recipient token accounts.
        // A paid recipient cannot bid: its payment would partly or wholly go
        // to itself, and a transfer into the same account moves nothing
        // (DUSK-104). Distinct owners also mean distinct token accounts.
        for owner in auction.recipients.paid_owners() {
            require_keys_neq!(self.bidder.key(), owner, ErrorCode::InvalidRecipient);
        }
        validate_owner_asset_account(self.bidder.key(), &self.accepted_mint, &self.bidder_payment_account)?;
        validate_owner_asset_account(self.bidder.key(), &self.sold_mint, &self.bidder_receive_account)?;
        validate_recipient_payment_account(
            &self.treasury_payment_account,
            auction.recipients.treasury,
            self.accepted_mint.key(),
        )?;
        // An unpaid staking vault may be the default key (DUSK-113), which
        // owns no usable token account. Its zero share then lands in any
        // account of the accepted mint (Nemesis R2-REV-04).
        if auction.recipients.staking_vault_bps > 0 {
            validate_recipient_payment_account(
                &self.staking_vault_payment_account,
                auction.recipients.staking_vault,
                self.accepted_mint.key(),
            )?;
        }
        require_supported_asset_mint(&self.sold_mint)?;
        require_supported_asset_mint(&self.accepted_mint)?;
        Ok(())
    }

    pub fn handle_settle(ctx: Context<'_, '_, '_, 'info, Self>, args: SettleProtocolAuctionArgs) -> Result<()> {
        // Freeze the configured curve and recipients before token CPIs.
        let clock = Clock::get()?;
        let sold_mint = ctx.accounts.sold_mint.key();
        let accepted_mint = ctx.accounts.accepted_mint.key();
        let sold_side = ctx.accounts.market.asset_for_mint(sold_mint)?;
        let auction_state = ctx
            .accounts
            .market
            .side(sold_side)
            .fees
            .protocol_auction(args.lane, args.source);
        let staking_vault_bps = ctx
            .accounts
            .futarchy_authority
            .auction_config(args.lane)
            .recipients
            .staking_vault_bps;

        // The bidder pays for atoms actually received. The auction liability
        // and custody debit remain denominated in the gross sold amount.
        let sold_net_amount = args
            .sold_amount
            .checked_sub(get_transfer_fee_for_epoch(
                &ctx.accounts.sold_mint.to_account_info(),
                args.sold_amount,
                clock.epoch,
            )?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require!(sold_net_amount > 0, ErrorCode::InsufficientAmount);
        let quote = quote_protocol_auction_settlement(auction_state, sold_net_amount, clock.slot, staking_vault_bps)?;
        let payment_amount = quote.payment_amount;
        require!(
            payment_amount <= args.max_payment_amount,
            ErrorCode::InsufficientAuctionPayment
        );
        require_gte!(
            ctx.accounts.bidder_payment_account.amount,
            payment_amount,
            ErrorCode::InsufficientBalance
        );

        let staking_vault_amount = quote.staking_vault_amount;
        let treasury_amount = quote.treasury_amount;

        // Collect both payment shares from the bidder.
        let accepted_token_program = token_program_for_mint(
            &ctx.accounts.accepted_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        transfer_checked_with_remaining_accounts(
            ctx.accounts.bidder.to_account_info(),
            ctx.accounts.bidder_payment_account.to_account_info(),
            ctx.accounts.treasury_payment_account.to_account_info(),
            ctx.accounts.accepted_mint.to_account_info(),
            accepted_token_program.clone(),
            treasury_amount,
            ctx.accounts.accepted_mint.decimals,
            &[],
            ctx.remaining_accounts,
        )?;
        transfer_checked_with_remaining_accounts(
            ctx.accounts.bidder.to_account_info(),
            ctx.accounts.bidder_payment_account.to_account_info(),
            ctx.accounts.staking_vault_payment_account.to_account_info(),
            ctx.accounts.accepted_mint.to_account_info(),
            accepted_token_program,
            staking_vault_amount,
            ctx.accounts.accepted_mint.decimals,
            &[],
            ctx.remaining_accounts,
        )?;

        // Deliver the sold protocol revenue from its custody vault.
        let sold_token_program = token_program_for_mint(
            &ctx.accounts.sold_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        let bidder_receive_before = ctx.accounts.bidder_receive_account.amount;
        transfer_checked_with_remaining_accounts(
            ctx.accounts.market.to_account_info(),
            ctx.accounts.sold_vault.to_account_info(),
            ctx.accounts.bidder_receive_account.to_account_info(),
            ctx.accounts.sold_mint.to_account_info(),
            sold_token_program,
            args.sold_amount,
            ctx.accounts.sold_mint.decimals,
            &[&generate_market_seeds!(ctx.accounts.market)[..]],
            ctx.remaining_accounts,
        )?;
        ctx.accounts.bidder_receive_account.reload()?;
        require_eq!(
            ctx.accounts
                .bidder_receive_account
                .amount
                .checked_sub(bidder_receive_before)
                .ok_or(ErrorCode::MarketMathOverflow)?,
            sold_net_amount,
            ErrorCode::BrokenInvariant
        );

        // Retire the liability only after every token transfer succeeds.
        ctx.accounts.sold_vault.reload()?;
        let market_side = ctx.accounts.market.side_mut(sold_side);
        market_side
            .fees
            .settle_protocol_auction_liability(args.lane, args.source, args.sold_amount)?;
        *market_side.fees.protocol_auction_mut(args.lane, args.source) = quote.next_state;
        market_side.fees.assert_backed()?;
        require_reserve_custody(ctx.accounts.sold_vault.amount, market_side)?;
        let remaining_fee_liability = market_side
            .fees
            .protocol_auction_liability(ProtocolAuctionLane::Fee, args.source);
        let remaining_buyback_liability = market_side
            .fees
            .protocol_auction_liability(ProtocolAuctionLane::Buyback, args.source);
        let market_key = ctx.accounts.market.key();
        let bidder_key = ctx.accounts.bidder.key();
        emit_cpi!(ProtocolAuctionSettled {
            market: market_key,
            lane: args.lane.code(),
            source: args.source.code(),
            side: sold_side.code(),
            bidder: bidder_key,
            sold_mint,
            accepted_mint,
            sold_amount: args.sold_amount,
            sold_net_amount,
            payment_amount,
            treasury_amount,
            staking_vault_amount,
            virtual_sold_reserve: quote.next_state.virtual_sold_reserve,
            virtual_payment_reserve: quote.next_state.virtual_payment_reserve,
            remaining_fee_liability,
            remaining_buyback_liability,
            metadata: MarketEventMetadata::new(bidder_key, market_key)?,
        });
        Ok(())
    }
}

fn validate_recipient_payment_account(
    token_account: &InterfaceAccount<TokenAccount>,
    expected_owner: Pubkey,
    expected_mint: Pubkey,
) -> Result<()> {
    require_keys_eq!(token_account.owner, expected_owner, ErrorCode::InvalidRecipient);
    require_keys_eq!(token_account.mint, expected_mint, ErrorCode::InvalidMint);
    Ok(())
}

#[cfg(test)]
mod tests {
    include!("../../tests/instructions/futarchy/settle_protocol_auction.rs");
}
