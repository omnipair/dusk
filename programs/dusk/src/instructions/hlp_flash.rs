use crate::{
    constants::*,
    errors::ErrorCode,
    generate_market_seeds,
    instructions::{
        accounts::{
            require_reserve_custody, require_supported_asset_mint, token_account_credit, token_account_info_amount,
            token_program_for_mint, validate_owner_asset_account, validate_side_vault_accounts, HlpSwapAccountLayout,
        },
        leverage::settlement::settle_inline_hlp_accounts,
        leverage_collateral_fee, validate_hlp_authority_pdas,
    },
    state::*,
    token::{create_token_account, transfer_checked_with_remaining_accounts},
    transitions::liquidity::HlpFlashQuote,
};
use anchor_lang::{
    prelude::*,
    solana_program::{
        instruction::{get_stack_height, TRANSACTION_LEVEL_STACK_HEIGHT},
        sysvar::instructions::{load_current_index_checked, load_instruction_at_checked},
    },
    InstructionData,
};
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount, TokenInterface},
};

pub const HLP_FLASH_SESSION_SEED: &[u8] = b"hlp-flash-session";
pub const HLP_FLASH_PAYMENT_SEED: &[u8] = b"hlp-flash-payment";

#[account]
#[derive(InitSpace)]
pub struct HlpFlashSession {
    pub market: Pubkey,
    pub buyer: Pubkey,
    pub quote: HlpFlashQuote,
    /// Equity a partially rescued vault resumes with, in market units. Zero for
    /// a full close.
    pub resumed_equity_nad: u128,
    pub max_socialized_loss: u64,
    pub payment_balance_before: u64,
    pub hlp_supply: u64,
    pub begin_index: u16,
    pub settle_index: u16,
    pub slot: u64,
    pub bump: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct BeginHlpFlashArgs {
    pub target_asset: u8,
    pub max_payment: u64,
    pub allow_full: bool,
    pub max_socialized_loss: u64,
    pub max_collateral_debit: u64,
    pub min_collateral_credit: u64,
    pub settle_index: u16,
}

#[event]
pub struct HlpFlashStarted {
    pub market: Pubkey,
    pub buyer: Pubkey,
    pub quote: HlpFlashQuote,
}
#[event]
pub struct HlpFlashSettled {
    pub market: Pubkey,
    pub buyer: Pubkey,
    pub quote: HlpFlashQuote,
    /// Internal srLP changes made by this flash recovery. They are not user
    /// liquidity deposits or exits and are included here to avoid a second
    /// event CPI on the compute-constrained atomic settlement path.
    pub base_hlp_srlp_minted: u64,
    pub base_hlp_srlp_burned: u64,
    pub quote_hlp_srlp_minted: u64,
    pub quote_hlp_srlp_burned: u64,
    pub funding_interest_paid: [u64; 2],
    pub loss: LiquidationLossAllocation,
    pub surplus_credit: u64,
}

#[derive(Accounts)]
pub struct HlpFlashAccounts<'info> {
    #[account(mut, constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    #[account(mut)]
    pub buyer: Signer<'info>,
    pub target_mint: Box<InterfaceAccount<'info, Mint>>,
    pub borrowed_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub target_reserve: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub borrowed_reserve: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub buyer_collateral_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub buyer_refund_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
    pub borrowed_token_program: Interface<'info, TokenInterface>,
    /// The target vault's current hLP receipt mint, read for its live supply
    /// so a direct Token-2022 burn is recognized before the session prices
    /// recovery and cannot go unnoticed during it.
    pub target_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
}
impl HlpFlashAccounts<'_> {
    fn validate(&self, target: MarketAsset) -> Result<()> {
        validate_hlp_authority_pdas(
            &self.market,
            self.market.key(),
            &self.futarchy_authority,
            self.futarchy_authority.key(),
        )?;
        self.market.assert_current_version()?;
        self.market.assert_started()?;
        require_keys_eq!(
            self.market.side(target).hlp_mint,
            self.target_hlp_mint.key(),
            ErrorCode::InvalidLpMintKey
        );
        require_supported_asset_mint(&self.target_mint)?;
        require_supported_asset_mint(&self.borrowed_mint)?;
        validate_side_vault_accounts(&self.market, target, &self.target_mint, &self.target_reserve)?;
        validate_side_vault_accounts(
            &self.market,
            target.opposite(),
            &self.borrowed_mint,
            &self.borrowed_reserve,
        )?;
        require_keys_eq!(self.target_reserve.owner, self.market.key(), ErrorCode::InvalidVault);
        require_keys_eq!(self.borrowed_reserve.owner, self.market.key(), ErrorCode::InvalidVault);

        require_keys_eq!(
            self.borrowed_token_program.key(),
            *self.borrowed_mint.to_account_info().owner,
            ErrorCode::InvalidTokenProgram
        );
        validate_owner_asset_account(self.buyer.key(), &self.target_mint, &self.buyer_collateral_account)?;
        validate_owner_asset_account(self.buyer.key(), &self.borrowed_mint, &self.buyer_refund_account)
    }
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(args: BeginHlpFlashArgs)]
pub struct BeginHlpFlash<'info> {
    pub accounts: HlpFlashAccounts<'info>,
    #[account(init, payer = accounts.buyer, space = 8 + HlpFlashSession::INIT_SPACE,
        seeds = [HLP_FLASH_SESSION_SEED, accounts.market.key().as_ref(), &[args.target_asset]], bump)]
    pub session: Box<Account<'info, HlpFlashSession>>,
    /// CHECK: PDA checked here; the handler initializes or validates its mint,
    /// session authority and token-program owner with the extension-aware helper.
    #[account(mut, seeds = [HLP_FLASH_PAYMENT_SEED, session.key().as_ref()], bump)]
    pub repayment_vault: UncheckedAccount<'info>,
    /// CHECK: Canonical instructions sysvar.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub instructions: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[event_cpi]
#[derive(Accounts)]
pub struct SettleHlpFlash<'info> {
    pub accounts: HlpFlashAccounts<'info>,
    #[account(mut,
        seeds = [HLP_FLASH_SESSION_SEED, accounts.market.key().as_ref(), &[session.quote.target_asset]], bump = session.bump)]
    pub session: Box<Account<'info, HlpFlashSession>>,
    #[account(mut, seeds = [HLP_FLASH_PAYMENT_SEED, session.key().as_ref()], bump,
        token::mint = accounts.borrowed_mint, token::authority = session,
        token::token_program = accounts.borrowed_token_program)]
    pub repayment_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    /// CHECK: Canonical instructions sysvar.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub instructions: UncheckedAccount<'info>,
}

impl<'info> BeginHlpFlash<'info> {
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>, args: BeginHlpFlashArgs) -> Result<()> {
        require_eq!(
            get_stack_height(),
            TRANSACTION_LEVEL_STACK_HEIGHT,
            ErrorCode::InvalidLiquidationSession
        );
        let a = &mut ctx.accounts.accounts;
        let target = MarketAsset::try_from_code(args.target_asset)?;
        a.validate(target)?;
        let clock = Clock::get()?;
        crate::instructions::accounting::accrue_market_interest(
            &mut a.market,
            clock.slot,
            ctx.accounts.event_authority.to_account_info(),
            &a.futarchy_authority,
        )?;
        // The slot's curve decisions come first, as for every operation: a
        // center move or ramp step cannot then happen inside the rescue, nor
        // wait until after it settles and act at a price pushed inside it.
        a.market.prepare_amm_for_swap(clock.slot)?;
        a.market.advance_one_amm_controller_target(clock.slot)?;
        // Price recovery over live receipts only.
        let live_hlp_supply = a.target_hlp_mint.supply;
        require!(
            live_hlp_supply > 0
                || a.market
                    .hlp_funding_limit
                    .spot_position(target.opposite())
                    .amount(target)
                    > 0,
            ErrorCode::InsufficientLiquidity
        );
        crate::instructions::reconcile_live_hlp_supply(&mut a.market, target, live_hlp_supply, false)?;
        let (quote, resumed_equity_nad) = a.market.price_hlp_flash_recovery(
            target,
            leverage_collateral_fee(&a.target_mint, clock.epoch)?,
            leverage_collateral_fee(&a.borrowed_mint, clock.epoch)?,
        )?;
        require!(!quote.full || args.allow_full, ErrorCode::SlippageExceeded);
        require_gte!(args.max_payment, quote.payment, ErrorCode::SlippageExceeded);
        require_gte!(
            args.max_collateral_debit,
            quote.collateral_debit,
            ErrorCode::SlippageExceeded
        );
        require_gte!(
            quote.collateral_credit,
            args.min_collateral_credit,
            ErrorCode::SlippageExceeded
        );
        let begin_index = load_current_index_checked(&ctx.accounts.instructions)?;
        require_gt!(args.settle_index, begin_index, ErrorCode::InvalidLiquidationSession);
        let settle = load_instruction_at_checked(usize::from(args.settle_index), &ctx.accounts.instructions)?;
        require_keys_eq!(settle.program_id, crate::ID, ErrorCode::InvalidLiquidationSession);
        require!(
            settle.data == crate::instruction::SettleHlpFlash {}.data(),
            ErrorCode::InvalidLiquidationSession
        );
        let begin = load_instruction_at_checked(usize::from(begin_index), &ctx.accounts.instructions)?;
        let count = a.to_account_metas(None).len() + 2;
        require!(
            settle.accounts.len() >= count && begin.accounts.len() >= count,
            ErrorCode::InvalidLiquidationSession
        );
        for i in 0..count {
            require_keys_eq!(
                begin.accounts[i].pubkey,
                settle.accounts[i].pubkey,
                ErrorCode::InvalidLiquidationSession
            );
        }
        let hlp_supply = if target == MarketAsset::Base {
            a.market.base_hlp_vault.hlp_supply
        } else {
            a.market.quote_hlp_vault.hlp_supply
        };
        let session_key = ctx.accounts.session.key();
        let repayment_bump = [ctx.bumps.repayment_vault];
        create_token_account(
            &ctx.accounts.session.to_account_info(),
            &a.buyer.to_account_info(),
            &ctx.accounts.repayment_vault.to_account_info(),
            &a.borrowed_mint.to_account_info(),
            &ctx.accounts.system_program.to_account_info(),
            &a.borrowed_token_program.to_account_info(),
            &[HLP_FLASH_PAYMENT_SEED, session_key.as_ref(), &repayment_bump],
        )?;
        a.market.begin_hlp_flash_recovery(quote)?;
        ctx.accounts.session.set_inner(HlpFlashSession {
            market: a.market.key(),
            buyer: a.buyer.key(),
            quote,
            resumed_equity_nad,
            max_socialized_loss: args.max_socialized_loss,
            payment_balance_before: token_account_info_amount(&ctx.accounts.repayment_vault.to_account_info())?,
            hlp_supply,
            begin_index,
            settle_index: args.settle_index,
            slot: clock.slot,
            bump: ctx.bumps.session,
        });
        let before = a.buyer_collateral_account.amount;
        transfer_checked_with_remaining_accounts(
            a.market.to_account_info(),
            a.target_reserve.to_account_info(),
            a.buyer_collateral_account.to_account_info(),
            a.target_mint.to_account_info(),
            token_program_for_mint(&a.target_mint, &a.token_program, &a.token_2022_program)?,
            quote.collateral_debit,
            a.target_mint.decimals,
            &[&generate_market_seeds!(a.market)[..]],
            ctx.remaining_accounts,
        )?;
        a.buyer_collateral_account.reload()?;
        a.target_reserve.reload()?;
        require_eq!(
            token_account_credit(before, &a.buyer_collateral_account)?,
            quote.collateral_credit,
            ErrorCode::BrokenInvariant
        );
        require_reserve_custody(a.target_reserve.amount, a.market.side(target))?;
        crate::instructions::accounting::emit_accounting_event(
            &HlpFlashStarted {
                market: a.market.key(),
                buyer: a.buyer.key(),
                quote,
            },
            ctx.accounts.event_authority.to_account_info(),
        )
    }
}

impl<'info> SettleHlpFlash<'info> {
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>) -> Result<()> {
        require_eq!(
            get_stack_height(),
            TRANSACTION_LEVEL_STACK_HEIGHT,
            ErrorCode::InvalidLiquidationSession
        );
        let a = &mut ctx.accounts.accounts;
        let session = &ctx.accounts.session;
        let q = session.quote;
        let target = MarketAsset::try_from_code(q.target_asset)?;
        a.validate(target)?;
        require_keys_eq!(session.market, a.market.key(), ErrorCode::InvalidLiquidationSession);
        require_keys_eq!(session.buyer, a.buyer.key(), ErrorCode::InvalidLiquidationSession);
        require_eq!(
            load_current_index_checked(&ctx.accounts.instructions)?,
            session.settle_index,
            ErrorCode::InvalidLiquidationSession
        );
        let clock = Clock::get()?;
        require_eq!(clock.slot, session.slot, ErrorCode::InvalidLiquidationSession);
        let vault = if target == MarketAsset::Base {
            a.market.base_hlp_vault
        } else {
            a.market.quote_hlp_vault
        };
        require_eq!(
            vault.hlp_supply,
            session.hlp_supply,
            ErrorCode::InvalidLiquidationSession
        );
        // Receipt supply is fixed for the session; a direct burn by any route
        // instruction would change every holder's terminal share.
        require_eq!(
            a.target_hlp_mint.supply,
            session.hlp_supply,
            ErrorCode::InvalidLiquidationSession
        );
        let received = ctx
            .accounts
            .repayment_vault
            .amount
            .checked_sub(session.payment_balance_before)
            .ok_or(ErrorCode::InsufficientAmount)?;
        require_gte!(received, q.payment, ErrorCode::InsufficientAmount);
        let seeds: &[&[u8]] = &[
            HLP_FLASH_SESSION_SEED,
            session.market.as_ref(),
            &[q.target_asset],
            &[session.bump],
        ];
        let before = a.borrowed_reserve.amount;
        transfer_checked_with_remaining_accounts(
            session.to_account_info(),
            ctx.accounts.repayment_vault.to_account_info(),
            a.borrowed_reserve.to_account_info(),
            a.borrowed_mint.to_account_info(),
            a.borrowed_token_program.to_account_info(),
            q.payment,
            a.borrowed_mint.decimals,
            &[seeds],
            ctx.remaining_accounts,
        )?;
        a.borrowed_reserve.reload()?;
        require_eq!(
            token_account_credit(before, &a.borrowed_reserve)?,
            q.reserve_credit,
            ErrorCode::BrokenInvariant
        );
        let layout = HlpSwapAccountLayout::try_from((&**a.market, ctx.remaining_accounts))?;
        let terminal = if q.full {
            a.market
                .settle_terminal_hlp_flash(q, session.max_socialized_loss, clock.slot)?
        } else {
            let (base, quote) = a
                .market
                .settle_hlp_flash_recovery(q, session.resumed_equity_nad, clock.slot)?;
            crate::transitions::liquidity::HlpFlashTerminalSettlement {
                base,
                quote,
                ..Default::default()
            }
        };
        let (base, quote) = (terminal.base, terminal.quote);
        settle_inline_hlp_accounts(
            &mut a.market,
            &a.token_2022_program,
            ctx.remaining_accounts,
            layout,
            base,
            quote,
            ctx.accounts.event_authority.to_account_info(),
        )?;
        a.market
            .book_protocol_interest(a.futarchy_authority.protocol_auction_split)?;
        // Return the whole balance. Tokens that reached the vault outside a
        // session never count as payment and have no other way out.
        ctx.accounts.repayment_vault.reload()?;
        let refund = ctx.accounts.repayment_vault.amount;
        if refund > 0 {
            transfer_checked_with_remaining_accounts(
                session.to_account_info(),
                ctx.accounts.repayment_vault.to_account_info(),
                a.buyer_refund_account.to_account_info(),
                a.borrowed_mint.to_account_info(),
                a.borrowed_token_program.to_account_info(),
                refund,
                a.borrowed_mint.decimals,
                &[seeds],
                ctx.remaining_accounts,
            )?;
        }
        // The vault's job ends with the session; the next one recreates it.
        crate::token::close_settled_payment_vault(
            &ctx.accounts.repayment_vault.to_account_info(),
            &a.borrowed_mint.to_account_info(),
            &a.buyer.to_account_info(),
            &session.to_account_info(),
            &a.borrowed_token_program.to_account_info(),
            seeds,
        )?;
        a.target_reserve.reload()?;
        a.borrowed_reserve.reload()?;
        require_reserve_custody(a.target_reserve.amount, a.market.side(target))?;
        require_reserve_custody(a.borrowed_reserve.amount, a.market.side(target.opposite()))?;
        crate::instructions::accounting::emit_accounting_event(
            &HlpFlashSettled {
                market: a.market.key(),
                buyer: a.buyer.key(),
                quote: q,
                base_hlp_srlp_minted: base.srlp_mint_amount,
                base_hlp_srlp_burned: base.srlp_burn_amount,
                quote_hlp_srlp_minted: quote.srlp_mint_amount,
                quote_hlp_srlp_burned: quote.srlp_burn_amount,
                funding_interest_paid: [base.interest_paid, quote.interest_paid],
                loss: terminal.loss,
                surplus_credit: terminal.surplus,
            },
            ctx.accounts.event_authority.to_account_info(),
        )?;
        ctx.accounts.session.close(a.buyer.to_account_info())
    }
}
