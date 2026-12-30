use anchor_lang::prelude::*;
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount},
};

use crate::{
    constants::*,
    errors::ErrorCode,
    events::{HlpClosed, OrphanedHlpClosed},
    generate_market_seeds,
    state::{FutarchyAuthority, Market, MarketAsset, YieldAccount, YieldTokenKind},
    token::{token_burn, transfer_checked_with_remaining_accounts},
};

use crate::instructions::accounts::{
    require_reserve_custody, require_supported_asset_mint, token_account_credit, token_program_for_mint,
    validate_lp_mint, validate_owner_asset_account, validate_owner_lp_account, validate_side_vault_accounts,
};

use super::{reconcile_live_hlp_supply, validate_hlp_authority_pdas, validate_hlp_yield_account_pda};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct WithdrawSingleSidedArgs {
    pub hlp_amount: u64,
    pub min_target_amount_out: u64,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(args: WithdrawSingleSidedArgs)]
pub struct WithdrawSingleSided<'info> {
    #[account(mut, constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,

    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    #[account(mut)]
    pub owner: Signer<'info>,

    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub srlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub target_hlp_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut)]
    pub base_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub quote_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut)]
    pub owner_target_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub owner_hlp_account: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        seeds = [
            HLP_SRLP_VAULT_SEED_PREFIX,
            market.key().as_ref(),
            target_hlp_mint.key().as_ref(),
            srlp_mint.key().as_ref(),
        ],
        bump,
        token::mint = srlp_mint,
        token::authority = market,
        token::token_program = token_2022_program,
    )]
    pub hlp_srlp_account: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(mut)]
    pub base_yield_account: Box<Account<'info, YieldAccount>>,

    #[account(mut)]
    pub quote_yield_account: Box<Account<'info, YieldAccount>>,

    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> WithdrawSingleSided<'info> {
    pub fn validate(&self, args: &WithdrawSingleSidedArgs) -> Result<()> {
        validate_hlp_authority_pdas(
            &self.market,
            self.market.key(),
            &self.futarchy_authority,
            self.futarchy_authority.key(),
        )?;
        self.market.assert_started()?;
        require!(args.hlp_amount > 0, ErrorCode::AmountZero);
        validate_side_vault_accounts(
            &self.market,
            MarketAsset::Base,
            &self.base_mint,
            &self.base_reserve_vault,
        )?;
        validate_side_vault_accounts(
            &self.market,
            MarketAsset::Quote,
            &self.quote_mint,
            &self.quote_reserve_vault,
        )?;
        require_keys_eq!(self.market.srlp_mint, self.srlp_mint.key(), ErrorCode::InvalidLpMintKey);
        let target_asset = self.market.asset_for_hlp_mint(self.target_hlp_mint.key())?;
        let target_mint = match target_asset {
            MarketAsset::Base => &self.base_mint,
            MarketAsset::Quote => &self.quote_mint,
        };
        require_keys_eq!(
            self.market.side(target_asset).hlp_mint,
            self.target_hlp_mint.key(),
            ErrorCode::InvalidMint
        );
        validate_owner_asset_account(self.owner.key(), target_mint, &self.owner_target_account)?;
        validate_owner_lp_account(self.owner.key(), &self.target_hlp_mint, &self.owner_hlp_account)?;
        if self.target_hlp_mint.supply == 0 {
            // Orphan close: a complete direct burn left no receipt to exit
            // with. Anyone may close the whole stored supply; the released
            // value is protocol revenue, so there is no owner minimum.
            let stored_supply = match target_asset {
                MarketAsset::Base => self.market.base_hlp_vault.hlp_supply,
                MarketAsset::Quote => self.market.quote_hlp_vault.hlp_supply,
            };
            require_eq!(args.hlp_amount, stored_supply, ErrorCode::InvalidArgument);
            require_eq!(args.min_target_amount_out, 0, ErrorCode::InvalidArgument);
        } else {
            require_gte!(
                self.owner_hlp_account.amount,
                args.hlp_amount,
                ErrorCode::InsufficientBalance
            );
        }
        validate_lp_mint(&self.target_hlp_mint, self.market.key(), target_mint.decimals)?;
        validate_lp_mint(&self.srlp_mint, self.market.key(), self.base_mint.decimals)?;
        validate_hlp_yield_account_pda(
            self.base_yield_account.key(),
            self.base_yield_account.bump,
            self.market.key(),
            self.owner.key(),
            self.target_hlp_mint.key(),
            self.base_mint.key(),
        )?;
        self.base_yield_account.assert_account(
            self.owner.key(),
            self.market.key(),
            self.target_hlp_mint.key(),
            self.base_mint.key(),
            YieldTokenKind::Hlp,
        )?;
        validate_hlp_yield_account_pda(
            self.quote_yield_account.key(),
            self.quote_yield_account.bump,
            self.market.key(),
            self.owner.key(),
            self.target_hlp_mint.key(),
            self.quote_mint.key(),
        )?;
        self.quote_yield_account.assert_account(
            self.owner.key(),
            self.market.key(),
            self.target_hlp_mint.key(),
            self.quote_mint.key(),
            YieldTokenKind::Hlp,
        )?;
        require_keys_eq!(
            self.hlp_srlp_account.mint,
            self.srlp_mint.key(),
            ErrorCode::InvalidTokenAccount
        );
        require_keys_eq!(self.hlp_srlp_account.owner, self.market.key(), ErrorCode::InvalidVault);
        require_supported_asset_mint(&self.base_mint)?;
        require_supported_asset_mint(&self.quote_mint)?;
        Ok(())
    }

    pub fn update_and_validate(&mut self, args: &WithdrawSingleSidedArgs) -> Result<()> {
        self.validate(args)?;
        let target_asset = self.market.asset_for_hlp_mint(self.target_hlp_mint.key())?;
        let orphan_close = self.target_hlp_mint.supply == 0;
        reconcile_live_hlp_supply(
            &mut self.market,
            target_asset,
            self.target_hlp_mint.supply,
            orphan_close,
        )?;
        if self.market.hlp_terminally_closed(target_asset) {
            // This operation only burns a retired receipt. It does not change
            // reserves or debt and must not depend on another vault's health.
            return Ok(());
        }
        let current_slot = Clock::get()?.slot;
        crate::instructions::accounting::accrue_market_interest(
            &mut self.market,
            current_slot,
            self.event_authority.to_account_info(),
            &self.futarchy_authority,
        )?;
        self.market.update_for_liquidity_change()?;
        Ok(())
    }

    pub fn handle_withdraw(ctx: Context<'_, '_, '_, 'info, Self>, args: WithdrawSingleSidedArgs) -> Result<()> {
        Self::withdraw(ctx, args, None)
    }

    pub(crate) fn withdraw(
        ctx: Context<'_, '_, '_, 'info, Self>,
        args: WithdrawSingleSidedArgs,
        min_opposite_net: Option<i128>,
    ) -> Result<()> {
        let market_key = ctx.accounts.market.key();
        let owner_key = ctx.accounts.owner.key();
        let target_asset = ctx
            .accounts
            .market
            .asset_for_hlp_mint(ctx.accounts.target_hlp_mint.key())?;
        let terminal_burn = ctx.accounts.market.hlp_terminally_closed(target_asset);
        require_eq!(
            ctx.accounts.market.base_side.shares.srlp_supply,
            ctx.accounts.market.quote_side.shares.srlp_supply,
            ErrorCode::BrokenInvariant
        );

        // With both vaults' srLP accounts ahead of the hook accounts (the
        // prefix a deposit takes), the exit first settles the funding the
        // vaults owe, as a swap does, so the vault's claim repays its debt with
        // no sale on the curve. A thin ordinary inventory may not take that
        // sale. Without them the exit pays by the sale, as before.
        let layout = crate::instructions::accounts::HlpSwapAccountLayout::exit_prefix(
            &ctx.accounts.market,
            ctx.remaining_accounts,
        )?;
        if min_opposite_net.is_some() {
            require!(layout.is_some(), ErrorCode::NotEnoughAccounts);
        }
        if let Some(layout) = layout {
            let settled = if terminal_burn || ctx.accounts.market.curve_wiped() {
                None
            } else {
                ctx.accounts.market.settle_hlp_funding()?
            };
            if let Some([base, quote]) = settled {
                crate::instructions::leverage::settlement::settle_inline_hlp_accounts(
                    &mut ctx.accounts.market,
                    &ctx.accounts.token_2022_program,
                    ctx.remaining_accounts,
                    layout,
                    base,
                    quote,
                    ctx.accounts.event_authority.to_account_info(),
                )?;
                ctx.accounts
                    .market
                    .book_protocol_interest(ctx.accounts.futarchy_authority.protocol_auction_split)?;
                crate::instructions::accounting::emit_hlp_rebalanced(
                    &ctx.accounts.market,
                    base,
                    quote,
                    Clock::get()?.slot,
                    ctx.accounts.event_authority.to_account_info(),
                )?;
            }
        }
        let hook_accounts = match layout {
            Some(layout) => layout.hook_accounts(ctx.remaining_accounts),
            None => ctx.remaining_accounts,
        };

        // An explicit opt-in and a signed bound are required before an exit
        // may spend the owner's other token. Old clients cannot authorize it.
        let (other_account, hook_accounts) = if min_opposite_net.is_some() {
            let (account, rest) = hook_accounts.split_first().ok_or(ErrorCode::NotEnoughAccounts)?;
            (Some(account), rest)
        } else {
            (None, hook_accounts)
        };

        // Checkpoint all yield earned before reducing the owner's hLP balance.
        ctx.accounts.market.checkpoint_hlp_yield_from_srlp(target_asset)?;
        let (base_swap_growth, base_interest_growth) = ctx
            .accounts
            .market
            .hlp_yield_growth_indexes(target_asset, MarketAsset::Base);
        let (quote_swap_growth, quote_interest_growth) = ctx
            .accounts
            .market
            .hlp_yield_growth_indexes(target_asset, MarketAsset::Quote);
        ctx.accounts.base_yield_account.accrue(
            ctx.accounts.owner_hlp_account.amount,
            base_swap_growth,
            base_interest_growth,
        )?;
        ctx.accounts.quote_yield_account.accrue(
            ctx.accounts.owner_hlp_account.amount,
            quote_swap_growth,
            quote_interest_growth,
        )?;

        let orphan_close = ctx.accounts.target_hlp_mint.supply == 0;
        if !orphan_close {
            let hlp_program = token_program_for_mint(
                &ctx.accounts.target_hlp_mint,
                &ctx.accounts.token_program,
                &ctx.accounts.token_2022_program,
            )?;
            token_burn(
                ctx.accounts.owner.to_account_info(),
                hlp_program,
                ctx.accounts.target_hlp_mint.to_account_info(),
                ctx.accounts.owner_hlp_account.to_account_info(),
                args.hlp_amount,
                &[],
            )?;
        }

        // Settle the hLP debt and credit its closing-period interest.
        let receipt = ctx
            .accounts
            .market
            .withdraw_single_sided(target_asset, args.hlp_amount)?;
        if receipt.interest_paid > 0 {
            // The funding interest stays in reserve cash; only its protocol
            // share left cash inside the settlement.
            crate::instructions::accounting::emit_interest_paid(
                &ctx.accounts.market,
                target_asset.opposite(),
                crate::events::DebtSource::Hlp,
                None,
                crate::state::ReferralInterestQuote::with_protocol_revenue(
                    receipt.interest_paid,
                    receipt.protocol_paid,
                    None,
                )?,
                0,
                ctx.accounts.event_authority.to_account_info(),
            )?;
        }
        ctx.accounts
            .market
            .book_protocol_interest(ctx.accounts.futarchy_authority.protocol_auction_split)?;
        if receipt.hlp_supply == 0 {
            ctx.accounts.market.drain_hlp_unallocated_yield(
                target_asset,
                &mut ctx.accounts.base_yield_account,
                &mut ctx.accounts.quote_yield_account,
            )?;
        }
        if terminal_burn {
            require!(
                receipt.srlp_amount == 0
                    && receipt.target_amount_out == 0
                    && receipt.debt_repaid == 0
                    && receipt.interest_paid == 0,
                ErrorCode::BrokenInvariant
            );
        } else {
            // Like an srLP exit, an hLP exit is not gated on market health.
            let current_slot = Clock::get()?.slot;
            ctx.accounts
                .market
                .finalize_amm_transition_and_observe_risk(current_slot)?;
        }

        // Burn backing srLP and transfer the released target asset to the owner.
        let srlp_program = token_program_for_mint(
            &ctx.accounts.srlp_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        if receipt.srlp_amount > 0 {
            token_burn(
                ctx.accounts.market.to_account_info(),
                srlp_program,
                ctx.accounts.srlp_mint.to_account_info(),
                ctx.accounts.hlp_srlp_account.to_account_info(),
                receipt.srlp_amount,
                &[&generate_market_seeds!(ctx.accounts.market)[..]],
            )?;
        }

        let target_balance_before = ctx.accounts.owner_target_account.amount;
        let (target_reserve_vault, target_mint, target_decimals) = match target_asset {
            MarketAsset::Base => (
                ctx.accounts.base_reserve_vault.to_account_info(),
                ctx.accounts.base_mint.to_account_info(),
                ctx.accounts.base_mint.decimals,
            ),
            MarketAsset::Quote => (
                ctx.accounts.quote_reserve_vault.to_account_info(),
                ctx.accounts.quote_mint.to_account_info(),
                ctx.accounts.quote_mint.decimals,
            ),
        };
        let target_token_program = token_program_for_mint(
            match target_asset {
                MarketAsset::Base => &ctx.accounts.base_mint,
                MarketAsset::Quote => &ctx.accounts.quote_mint,
            },
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        let protocol_revenue = receipt
            .forfeited_principal
            .checked_add(if orphan_close { receipt.target_amount_out } else { 0 })
            .ok_or(ErrorCode::MarketMathOverflow)?;
        if protocol_revenue > 0 {
            let srlp_supply = ctx.accounts.market.yield_eligible_srlp_supply()?;
            ctx.accounts.market.side_mut(target_asset).record_swap_fee_allocation(
                protocol_revenue,
                0,
                BPS_DENOMINATOR,
                ctx.accounts.futarchy_authority.protocol_auction_split,
                srlp_supply,
            )?;
        }
        if orphan_close {
            require!(receipt.opposite_amount_out >= 0, ErrorCode::HlpSettlementUnavailable);
        }
        let other_revenue = receipt
            .forfeited_opposite
            .checked_add(if orphan_close {
                receipt.opposite_amount_out as u64
            } else {
                0
            })
            .ok_or(ErrorCode::MarketMathOverflow)?;
        if other_revenue > 0 {
            let supply = ctx.accounts.market.yield_eligible_srlp_supply()?;
            ctx.accounts
                .market
                .side_mut(target_asset.opposite())
                .record_swap_fee_allocation(
                    other_revenue,
                    0,
                    BPS_DENOMINATOR,
                    ctx.accounts.futarchy_authority.protocol_auction_split,
                    supply,
                )?;
        }
        if !orphan_close {
            match (other_account, min_opposite_net) {
                (Some(account), Some(bound)) => {
                    ctx.accounts.settle_opposite(
                        target_asset.opposite(),
                        receipt.opposite_amount_out,
                        bound,
                        account,
                        hook_accounts,
                    )?;
                }
                _ => require_eq!(receipt.opposite_amount_out, 0, ErrorCode::HlpSettlementUnavailable),
            }
        }
        if !orphan_close && receipt.target_amount_out > 0 {
            transfer_checked_with_remaining_accounts(
                ctx.accounts.market.to_account_info(),
                target_reserve_vault,
                ctx.accounts.owner_target_account.to_account_info(),
                target_mint,
                target_token_program,
                receipt.target_amount_out,
                target_decimals,
                &[&generate_market_seeds!(ctx.accounts.market)[..]],
                hook_accounts,
            )?;
        }
        ctx.accounts.base_reserve_vault.reload()?;
        ctx.accounts.quote_reserve_vault.reload()?;
        ctx.accounts.owner_target_account.reload()?;
        require_reserve_custody(ctx.accounts.base_reserve_vault.amount, &ctx.accounts.market.base_side)?;
        require_reserve_custody(ctx.accounts.quote_reserve_vault.amount, &ctx.accounts.market.quote_side)?;
        let target_credit = token_account_credit(target_balance_before, &ctx.accounts.owner_target_account)?;
        require_gte!(target_credit, args.min_target_amount_out, ErrorCode::SlippageExceeded);

        if orphan_close {
            emit_cpi!(OrphanedHlpClosed {
                market: market_key,
                caller: owner_key,
                asset_side: target_asset.code(),
                hlp_amount: receipt.hlp_amount,
                srlp_amount: receipt.srlp_amount,
                protocol_revenue,
                debt_repaid: receipt.debt_repaid,
                interest_paid: receipt.interest_paid,
            });
            return Ok(());
        }
        emit_cpi!(HlpClosed {
            market: market_key,
            owner: owner_key,
            asset_side: target_asset.code(),
            hlp_amount: receipt.hlp_amount,
            srlp_amount: receipt.srlp_amount,
            amount_out: target_credit,
            forfeited_principal: receipt.forfeited_principal,
            debt_repaid: receipt.debt_repaid,
            interest_paid: receipt.interest_paid,
            srlp_supply: ctx.accounts.market.base_side.shares.srlp_supply,
            hlp_supply: receipt.hlp_supply,
            base_live_reserve: ctx.accounts.market.base_side.reserves.live_reserve,
            quote_live_reserve: ctx.accounts.market.quote_side.reserves.live_reserve,
        });

        Ok(())
    }
}

impl<'info> WithdrawSingleSided<'info> {
    #[inline(never)]
    fn settle_opposite(
        &self,
        asset: MarketAsset,
        delta: i128,
        min_net: i128,
        owner: &AccountInfo<'info>,
        hooks: &[AccountInfo<'info>],
    ) -> Result<()> {
        use crate::instructions::accounts::token_account_info_amount;
        let (mint, reserve) = match asset {
            MarketAsset::Base => (&self.base_mint, &self.base_reserve_vault),
            MarketAsset::Quote => (&self.quote_mint, &self.quote_reserve_vault),
        };
        require_keys_eq!(
            *owner.owner,
            *mint.to_account_info().owner,
            ErrorCode::InvalidTokenProgram
        );
        require!(owner.is_writable, ErrorCode::InvalidTokenAccount);
        let prior = {
            let data = owner.try_borrow_data()?;
            let token = TokenAccount::try_deserialize(&mut &data[..])?;
            require_keys_eq!(token.owner, self.owner.key(), ErrorCode::InvalidTokenAccount);
            require_keys_eq!(token.mint, mint.key(), ErrorCode::InvalidMint);
            token.amount
        };
        let program = token_program_for_mint(mint, &self.token_program, &self.token_2022_program)?;
        let reserve_info = reserve.to_account_info();
        let initial = token_account_info_amount(&reserve_info)?;
        let net = opposite_after_transfer(&mint.to_account_info(), delta, Clock::get()?.epoch)?;
        require!(net >= min_net, ErrorCode::SlippageExceeded);
        if delta < 0 {
            transfer_checked_with_remaining_accounts(
                self.owner.to_account_info(),
                owner.clone(),
                reserve_info.clone(),
                mint.to_account_info(),
                program,
                (-net) as u64,
                mint.decimals,
                &[],
                hooks,
            )?;
        } else if delta > 0 {
            transfer_checked_with_remaining_accounts(
                self.market.to_account_info(),
                reserve_info.clone(),
                owner.clone(),
                mint.to_account_info(),
                program,
                delta as u64,
                mint.decimals,
                &[&generate_market_seeds!(self.market)[..]],
                hooks,
            )?;
        }
        require_eq!(
            i128::from(token_account_info_amount(&reserve_info)?) + delta,
            i128::from(initial),
            ErrorCode::BrokenInvariant
        );
        require_eq!(
            i128::from(token_account_info_amount(owner)?) - i128::from(prior),
            net,
            ErrorCode::BrokenInvariant
        );
        Ok(())
    }
}

pub(crate) fn opposite_after_transfer(mint: &AccountInfo, delta: i128, epoch: u64) -> Result<i128> {
    use crate::token::{get_transfer_fee_for_epoch, get_transfer_inverse_fee_for_epoch};
    let n = u64::try_from(delta.unsigned_abs()).map_err(|_| ErrorCode::MarketMathOverflow)?;
    if delta < 0 {
        let debit = n
            .checked_add(get_transfer_inverse_fee_for_epoch(mint, n, epoch)?)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(-i128::from(debit))
    } else {
        Ok(delta - i128::from(get_transfer_fee_for_epoch(mint, n, epoch)?))
    }
}
