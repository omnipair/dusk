use crate::transitions::amm::SwapRequest;
use anchor_lang::{prelude::*, solana_program::instruction::Instruction};
use anchor_spl::{
    token::Token,
    token_interface::{Mint, Token2022, TokenAccount},
};

use super::settlement::{
    invoke_delegated_approval_callback, leverage_collateral_admission_fee, leverage_collateral_credit,
    leverage_collateral_fee, leverage_swap_fee_credit, prepare_leverage_swap, record_interest_paid,
    settle_inline_leverage_hlp, split_delegated_accounts, validate_leverage_futarchy_pda, validate_leverage_market_pda,
    validate_leverage_mints, validate_leverage_reserve_accounts, DelegatedCallbackBuffers, DelegatedCpiArgs,
    LEVERAGE_DELEGATE_CLOSE, LEVERAGE_DELEGATE_CLOSE_SETTLED,
};
use crate::{
    constants::*,
    errors::ErrorCode,
    events::{
        LeveragePositionClosed, LeveragePositionUpdated, LeverageSwapReceipt, MarketEventMetadata, SwapExecuted,
        SwapOrigin,
    },
    generate_market_seeds,
    instructions::{
        accounts::{require_reserve_custody, token_account_credit, token_program_for_mint, HlpSwapAccountLayout},
        enforce_launch_same_transaction_guard,
        referral::accounting::{referral_interest_accrued_event_at_slot, validate_referral_binding},
    },
    state::{
        FutarchyAuthority, LeverageDelegation, LeveragePosition, Market, MarketAsset, ReferralAccrual, ReferralPartner,
    },
    token::{
        get_transfer_fee_for_epoch, get_transfer_inverse_fee_for_epoch,
        transfer_checked_with_remaining_accounts_and_instruction,
    },
    transitions::liquidity::SwapCashPolicy,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct CloseLeverageArgs {
    pub debt_asset: u8,
    pub min_amount_out: u64,
    /// Percentage of current collateral and debt to close, in basis points.
    pub close_bps: u16,
}

#[inline(never)]
fn account_list_contains(accounts: &[AccountInfo<'_>], key: Pubkey) -> bool {
    accounts.iter().any(|account| account.key() == key)
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct DelegatedCloseLeverageArgs {
    pub debt_asset: u8,
    pub min_amount_out: u64,
    /// Proportion of the current position to close. `10_000` preserves the
    /// existing full-close behavior.
    pub close_bps: u16,
    pub delegated: DelegatedCpiArgs,
}

/// The order fee schedule is enforced by Dusk so a delegate cannot redirect
/// close proceeds or demand an unbounded payment from the owner's position.
pub const DELEGATED_CLOSE_PROTOCOL_FEE_BPS: u64 = 10;
pub const DELEGATED_CLOSE_EXECUTOR_INCENTIVE_BPS: u64 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegatedClosePayoutQuote {
    pub protocol_debit: u64,
    pub protocol_credit: u64,
    pub executor_debit: u64,
    pub executor_credit: u64,
    pub owner_debit: u64,
    pub owner_credit: u64,
    /// Residual the payout room could not take now: owed to the owner as a
    /// parked payout, unpaid fees included.
    pub parked: u64,
    /// What the owner realizes, paid now plus parked, net of one transfer
    /// fee on the sum: the amount an order's minimum payout is checked on.
    pub owner_realized_credit: u64,
}

/// Split only the realized residual. Protocol and executor payments are capped
/// by the available proceeds, so a thin but otherwise valid close can settle.
/// All of it is paid within `payout_room`, the outflow breaker's room for the
/// close: the protocol fee first, then the executor incentive, then the owner.
/// Whatever does not fit is parked for the owner, so a close never waits for
/// the breaker.
pub fn quote_delegated_close_payout(
    mint_info: &AccountInfo,
    residual: u64,
    execution_value: u64,
    incentive_basis: u64,
    epoch: u64,
    payout_room: u64,
) -> Result<DelegatedClosePayoutQuote> {
    let protocol_target = u64::try_from(
        (execution_value as u128 * DELEGATED_CLOSE_PROTOCOL_FEE_BPS as u128).div_ceil(BPS_DENOMINATOR as u128),
    )
    .map_err(|_| error!(ErrorCode::Overflow))?;
    let inverse_fee = if protocol_target == 0 {
        0
    } else {
        get_transfer_inverse_fee_for_epoch(mint_info, protocol_target, epoch)?
    };
    let protocol_debit = protocol_target
        .saturating_add(inverse_fee)
        .min(residual)
        .min(payout_room);
    let protocol_credit = protocol_debit
        .checked_sub(get_transfer_fee_for_epoch(mint_info, protocol_debit, epoch)?)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let after_protocol = residual - protocol_debit;
    let room_after_protocol = payout_room - protocol_debit;
    let executor_target = u64::try_from(
        (incentive_basis as u128 * DELEGATED_CLOSE_EXECUTOR_INCENTIVE_BPS as u128).div_ceil(BPS_DENOMINATOR as u128),
    )
    .map_err(|_| error!(ErrorCode::Overflow))?;
    // Like the protocol fee, the incentive is a net amount: gross it up for
    // the transfer fee so the executor receives the advertised 5% when the
    // residual can fund it.
    let executor_inverse_fee = if executor_target == 0 {
        0
    } else {
        get_transfer_inverse_fee_for_epoch(mint_info, executor_target, epoch)?
    };
    let executor_debit = executor_target
        .saturating_add(executor_inverse_fee)
        .min(after_protocol)
        .min(room_after_protocol);
    let executor_credit = executor_debit
        .checked_sub(get_transfer_fee_for_epoch(mint_info, executor_debit, epoch)?)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let owner_share = after_protocol - executor_debit;
    let owner_debit = owner_share.min(room_after_protocol - executor_debit);
    let owner_credit = owner_debit
        .checked_sub(get_transfer_fee_for_epoch(mint_info, owner_debit, epoch)?)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let parked = owner_share - owner_debit;
    let owner_realized = owner_share;
    let owner_realized_credit = owner_realized
        .checked_sub(get_transfer_fee_for_epoch(mint_info, owner_realized, epoch)?)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    Ok(DelegatedClosePayoutQuote {
        protocol_debit,
        protocol_credit,
        executor_debit,
        executor_credit,
        owner_debit,
        owner_credit,
        parked,
        owner_realized_credit,
    })
}

#[derive(Clone, Copy)]
enum CloseMode {
    Owner,
    Delegate,
}

#[event_cpi]
#[derive(Accounts)]
pub struct CloseLeverage<'info> {
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,

    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    /// CHECK: Receives closed account rent.
    #[account(mut, address = leverage_position.owner)]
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
    )]
    pub leverage_position: Box<Account<'info, LeveragePosition>>,

    pub debt_mint: Box<InterfaceAccount<'info, Mint>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut)]
    pub debt_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub collateral_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,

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

    #[account(mut)]
    pub owner_debt_account: Box<InterfaceAccount<'info, TokenAccount>>,

    /// Protocol treasury token account for delegated close order fees.
    #[account(mut)]
    pub delegate_fee_recipient: Option<Box<InterfaceAccount<'info, TokenAccount>>>,

    /// Executor-owned token account for delegated close incentives.
    #[account(mut)]
    pub delegate_executor_account: Option<Box<InterfaceAccount<'info, TokenAccount>>>,

    pub referral_partner: Option<Box<Account<'info, ReferralPartner>>>,

    #[account(mut)]
    pub referral_accrual: Option<Box<Account<'info, ReferralAccrual>>>,

    pub leverage_delegation: Option<Box<Account<'info, LeverageDelegation>>>,

    /// CHECK: Optional delegated program, validated in delegated mode.
    pub delegated_program: Option<UncheckedAccount<'info>>,

    #[account(mut)]
    pub authority: Signer<'info>,
    /// CHECK: Canonical Instructions sysvar for the launch split guard.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub instructions_sysvar: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> CloseLeverage<'info> {
    fn validate_common(&self, args: &CloseLeverageArgs, unix_timestamp: i64) -> Result<MarketAsset> {
        validate_leverage_market_pda(&self.market, self.market.key())?;
        validate_leverage_futarchy_pda(self.futarchy_authority.bump, self.futarchy_authority.key())?;
        self.market.assert_started_at(unix_timestamp)?;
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
        require_keys_eq!(
            self.owner_debt_account.mint,
            self.debt_mint.key(),
            ErrorCode::InvalidTokenAccount
        );
        require_keys_eq!(
            self.owner_debt_account.owner,
            self.position_owner.key(),
            ErrorCode::InvalidTokenAccount
        );
        self.leverage_position.require_collateral()?;
        require!(
            args.close_bps > 0 && args.close_bps <= BPS_DENOMINATOR,
            ErrorCode::InvalidArgument
        );
        self.leverage_position
            .assert_position(self.position_owner.key(), self.market.key(), debt_asset)?;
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
        Ok(debt_asset)
    }

    pub fn validate_at(&self, args: &CloseLeverageArgs, unix_timestamp: i64) -> Result<()> {
        self.validate_common(args, unix_timestamp)?;
        require_keys_eq!(
            self.authority.key(),
            self.position_owner.key(),
            ErrorCode::InvalidSigner
        );
        Ok(())
    }

    pub fn validate_delegated_at(&self, args: &DelegatedCloseLeverageArgs, unix_timestamp: i64) -> Result<()> {
        let debt_asset = self.validate_common(
            &CloseLeverageArgs {
                debt_asset: args.debt_asset,
                min_amount_out: args.min_amount_out,
                close_bps: args.close_bps,
            },
            unix_timestamp,
        )?;
        self.leverage_position.require_open()?;
        require!(
            args.close_bps > 0 && args.close_bps <= BPS_DENOMINATOR,
            ErrorCode::InvalidArgument
        );
        let delegation = self
            .leverage_delegation
            .as_ref()
            .ok_or(ErrorCode::InvalidLeverageDelegation)?;
        let delegated_program = self
            .delegated_program
            .as_ref()
            .ok_or(ErrorCode::InvalidLeverageDelegation)?;
        delegation.assert_delegation(
            self.position_owner.key(),
            self.market.key(),
            self.leverage_position.key(),
            debt_asset,
            self.leverage_position.open_curve_revision,
        )?;
        require_keys_eq!(
            delegation.delegated_program,
            delegated_program.key(),
            ErrorCode::InvalidLeverageDelegation
        );
        require!(
            delegation.approved_actions & LEVERAGE_DELEGATE_CLOSE == LEVERAGE_DELEGATE_CLOSE,
            ErrorCode::InvalidLeverageDelegation
        );
        let fee_recipient = self
            .delegate_fee_recipient
            .as_ref()
            .ok_or(ErrorCode::InvalidTokenAccount)?;
        let executor_account = self
            .delegate_executor_account
            .as_ref()
            .ok_or(ErrorCode::InvalidTokenAccount)?;
        require_keys_eq!(
            fee_recipient.owner,
            self.futarchy_authority.recipients.futarchy_treasury,
            ErrorCode::InvalidTokenAccount
        );
        require_keys_eq!(fee_recipient.mint, self.debt_mint.key(), ErrorCode::InvalidTokenAccount);
        require_keys_eq!(
            executor_account.owner,
            self.authority.key(),
            ErrorCode::InvalidTokenAccount
        );
        require_keys_eq!(
            executor_account.mint,
            self.debt_mint.key(),
            ErrorCode::InvalidTokenAccount
        );
        require_keys_neq!(
            fee_recipient.key(),
            executor_account.key(),
            ErrorCode::InvalidTokenAccount
        );
        require_keys_neq!(
            executor_account.key(),
            self.owner_debt_account.key(),
            ErrorCode::InvalidTokenAccount
        );
        Ok(())
    }

    pub fn handle_close(
        ctx: Context<'_, '_, '_, 'info, Self>,
        args: CloseLeverageArgs,
        current_slot: u64,
        current_epoch: u64,
        current_unix_timestamp: i64,
    ) -> Result<()> {
        let close_bps = args.close_bps;
        Self::execute(
            ctx,
            args,
            None,
            CloseMode::Owner,
            close_bps,
            current_slot,
            current_epoch,
            current_unix_timestamp,
        )
    }

    pub fn handle_delegated_close(
        ctx: Context<'_, '_, '_, 'info, Self>,
        args: DelegatedCloseLeverageArgs,
        current_slot: u64,
        current_epoch: u64,
        current_unix_timestamp: i64,
    ) -> Result<()> {
        Self::execute(
            ctx,
            CloseLeverageArgs {
                debt_asset: args.debt_asset,
                min_amount_out: args.min_amount_out,
                close_bps: args.close_bps,
            },
            Some(args.delegated),
            CloseMode::Delegate,
            args.close_bps,
            current_slot,
            current_epoch,
            current_unix_timestamp,
        )
    }

    fn execute(
        ctx: Context<'_, '_, '_, 'info, Self>,
        args: CloseLeverageArgs,
        delegated: Option<DelegatedCpiArgs>,
        mode: CloseMode,
        close_bps: u16,
        current_slot: u64,
        current_epoch: u64,
        current_unix_timestamp: i64,
    ) -> Result<()> {
        let remaining_accounts = ctx.remaining_accounts;
        let market_key = ctx.accounts.market.key();
        let h_lp_accounts = {
            let market: &Market = &ctx.accounts.market;
            HlpSwapAccountLayout::try_from((market, remaining_accounts))?
        };
        let mut delegated = match mode {
            CloseMode::Owner => DelegatedCpiArgs::default(),
            CloseMode::Delegate => delegated.ok_or(ErrorCode::InvalidLeverageDelegation)?,
        };
        let owner_key = ctx.accounts.position_owner.key();
        let authority_key = ctx.accounts.authority.key();
        let debt_asset = MarketAsset::try_from_code(args.debt_asset)?;
        let collateral_asset = debt_asset.opposite();
        let debt_mint_key = ctx.accounts.debt_mint.key();
        let collateral_mint_key = ctx.accounts.collateral_mint.key();
        let position_key = ctx.accounts.leverage_position.key();
        let expected_referral_partner = ctx.accounts.leverage_position.referral_partner;

        // Freeze debt indexes before deriving the exact proportional slice so
        // the delegate callback and committed lifecycle share one basis.
        crate::instructions::accounting::accrue_market_interest(
            &mut ctx.accounts.market,
            current_slot,
            ctx.accounts.event_authority.to_account_info(),
            &ctx.accounts.futarchy_authority,
        )?;
        let shares_before = ctx.accounts.leverage_position.debt_shares;
        let close_slice = ctx
            .accounts
            .market
            .leverage_close_slice(&ctx.accounts.leverage_position, close_bps)?;
        ctx.accounts.market.prepare_amm_for_swap(current_slot)?;
        ctx.accounts.market.advance_one_amm_controller_target(current_slot)?;
        ctx.accounts.market.observe_current_risk(current_slot)?;
        let collateral_sold = close_slice.collateral_amount;
        let is_full_close = close_bps == BPS_DENOMINATOR;
        // Price the selected close before an optional delegated approval callback.
        let debt_amount = if close_slice.debt_shares > 0 {
            ctx.accounts
                .market
                .debt
                .isolated_repayment_for_max(debt_asset, close_slice.debt_shares, u64::MAX)?
                .cash_repaid
        } else {
            0
        };
        let expected_collateral_reserve_credit =
            leverage_collateral_credit(&ctx.accounts.collateral_mint, collateral_sold, current_epoch)?;
        let request = SwapRequest {
            current_slot,
            current_unix_timestamp,
            asset_in: collateral_asset,
            reserve_credit: expected_collateral_reserve_credit,
            protocol_fee_bps: ctx.accounts.futarchy_authority.revenue_share.swap_bps,
        };
        let policy = SwapCashPolicy::Close {
            debt_asset,
            debt_shares: ctx.accounts.leverage_position.debt_shares,
            debt_principal: ctx.accounts.leverage_position.debt_principal,
            shares_to_burn: close_slice.debt_shares,
            full: is_full_close,
        };
        let mut approved_swap = None;
        // A delegate needs a payout quote before its approval callback. An
        // owner close validates debt coverage and the net minimum against the
        // measured-input settlement below, so a second curve quote is redundant.
        let (expected_residual, expected_payout) = if matches!(mode, CloseMode::Delegate) {
            let prepared = prepare_leverage_swap(&mut ctx.accounts.market, request, policy)?;
            let close_quote = prepared.leverage_quote();
            require!(
                ctx.accounts.leverage_position.close_approval == Default::default(),
                ErrorCode::InvalidLeverageDelegation
            );
            // The breaker state does not change before this instruction's
            // commit, so the room the delegate splits by is the room paid in.
            let payout_room = ctx.accounts.market.close_payout_room(debt_asset, current_slot)?;
            ctx.accounts.leverage_position.close_approval = crate::state::CloseApprovalQuote {
                slot: current_slot,
                close_bps,
                collateral_credit: expected_collateral_reserve_credit,
                selected_output: close_quote.amount_out,
                payout_room,
            };
            approved_swap = Some(prepared);
            require_gte!(close_quote.amount_out, debt_amount, ErrorCode::InsufficientAmount);
            let expected_residual = close_quote
                .amount_out
                .checked_sub(debt_amount)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let expected_residual_net = expected_residual
                .checked_sub(get_transfer_fee_for_epoch(
                    &ctx.accounts.debt_mint.to_account_info(),
                    expected_residual,
                    current_epoch,
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?;
            let incentive_basis = if is_full_close {
                ctx.accounts.leverage_position.margin_amount
            } else {
                expected_residual_net
            };
            let payout = quote_delegated_close_payout(
                &ctx.accounts.debt_mint.to_account_info(),
                expected_residual,
                close_quote.amount_out,
                incentive_basis,
                current_epoch,
                payout_room,
            )?;
            (expected_residual, Some(payout))
        } else {
            (0, None)
        };

        // Keep this collection on the heap: 24 public keys consume 768 bytes,
        // which is large enough to push this already-wide SBF handler over its
        // verifier-enforced stack frame limit.
        let shared_payout = ctx
            .accounts
            .delegate_fee_recipient
            .as_ref()
            .is_some_and(|fee| fee.key() == ctx.accounts.owner_debt_account.key());
        let mut protected_accounts = Vec::with_capacity(24);
        let hook_account_count = h_lp_accounts.hook_accounts(remaining_accounts).len();
        let before_account_count = usize::from(delegated.before_accounts_len);
        let callback_account_capacity = if matches!(mode, CloseMode::Delegate) {
            before_account_count.max(hook_account_count.saturating_sub(before_account_count))
        } else {
            0
        };
        let mut callback_buffers = DelegatedCallbackBuffers::with_account_capacity(callback_account_capacity);
        if matches!(mode, CloseMode::Delegate) {
            // Bind the delegate approval to the owner's exact net payout.
            let delegation = ctx
                .accounts
                .leverage_delegation
                .as_ref()
                .ok_or(ErrorCode::InvalidLeverageDelegation)?;
            let delegated_program = ctx
                .accounts
                .delegated_program
                .as_ref()
                .ok_or(ErrorCode::InvalidLeverageDelegation)?;
            let (before_accounts, _) = split_delegated_accounts(
                h_lp_accounts.hook_accounts(remaining_accounts),
                delegated.before_accounts_len,
            )?;
            protected_accounts.extend([
                market_key,
                ctx.accounts.leverage_position.key(),
                delegation.key(),
                ctx.accounts.debt_reserve_vault.key(),
                ctx.accounts.collateral_reserve_vault.key(),
                ctx.accounts.leverage_collateral_vault.key(),
                ctx.accounts.owner_debt_account.key(),
                ctx.accounts.position_owner.key(),
                ctx.accounts.authority.key(),
                ctx.accounts.futarchy_authority.key(),
                ctx.accounts.debt_mint.key(),
                ctx.accounts.collateral_mint.key(),
                ctx.accounts.instructions_sysvar.key(),
                ctx.accounts.token_program.key(),
                ctx.accounts.token_2022_program.key(),
            ]);
            // The approved price context must also survive the callback.
            // Pin both source accounts read-only even if a caller supplied
            // them writable in the outer transaction.
            protected_accounts.push(ctx.accounts.market.oracle.policy.base_account);
            protected_accounts.push(ctx.accounts.market.oracle.policy.quote_account);
            if let Some(account) = ctx.accounts.delegate_fee_recipient.as_ref() {
                protected_accounts.push(account.key());
            }
            if let Some(account) = ctx.accounts.delegate_executor_account.as_ref() {
                protected_accounts.push(account.key());
            }
            if let Some(partner) = ctx.accounts.referral_partner.as_ref() {
                protected_accounts.push(partner.key());
            }
            if let Some(accrual) = ctx.accounts.referral_accrual.as_ref() {
                protected_accounts.push(accrual.key());
            }
            ctx.accounts.market.exit(&crate::ID)?;
            ctx.accounts.leverage_position.exit(&crate::ID)?;
            invoke_delegated_approval_callback(
                &mut callback_buffers,
                delegated_program,
                core::mem::take(&mut delegated.before_ix_data),
                before_accounts,
                &protected_accounts,
                shared_payout,
                &[],
                LEVERAGE_DELEGATE_CLOSE,
                market_key,
                owner_key,
                position_key,
                delegation.key(),
                debt_asset,
                ctx.accounts.owner_debt_account.key(),
                debt_mint_key,
                collateral_sold,
                expected_payout
                    .ok_or(ErrorCode::InvalidLeverageDelegation)?
                    .owner_credit,
            )?;
        }

        // Approval never survives this callback or becomes a replayable report.
        ctx.accounts.leverage_position.close_approval = Default::default();
        if approved_swap.is_some() {
            // Token transfer hooks run below. Remove the capability from the
            // serialized account as well as the in-memory Anchor wrapper before
            // another program can inspect the position during settlement.
            ctx.accounts.leverage_position.exit(&crate::ID)?;
        }

        let event_data_capacity = 16
            + core::mem::size_of::<LeveragePositionUpdated>()
                .max(core::mem::size_of::<LeveragePositionClosed>())
                .max(core::mem::size_of::<SwapExecuted>())
            + 64;
        let mut transfer_instruction = Instruction {
            program_id: Pubkey::default(),
            accounts: Vec::with_capacity(4),
            data: Vec::with_capacity(event_data_capacity),
        };

        // Return collateral to the reserve and measure the swap's actual input.
        let collateral_token_program = token_program_for_mint(
            &ctx.accounts.collateral_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        let collateral_reserve_balance_before = ctx.accounts.collateral_reserve_vault.amount;
        transfer_checked_with_remaining_accounts_and_instruction(
            &mut transfer_instruction,
            ctx.accounts.market.to_account_info(),
            ctx.accounts.leverage_collateral_vault.to_account_info(),
            ctx.accounts.collateral_reserve_vault.to_account_info(),
            ctx.accounts.collateral_mint.to_account_info(),
            collateral_token_program.clone(),
            collateral_sold,
            ctx.accounts.collateral_mint.decimals,
            &[&generate_market_seeds!(ctx.accounts.market)[..]],
            h_lp_accounts.hook_accounts(remaining_accounts),
        )?;
        ctx.accounts.collateral_reserve_vault.reload()?;
        ctx.accounts.leverage_collateral_vault.reload()?;
        let collateral_reserve_credit = token_account_credit(
            collateral_reserve_balance_before,
            &ctx.accounts.collateral_reserve_vault,
        )?;
        require_eq!(
            collateral_reserve_credit,
            expected_collateral_reserve_credit,
            ErrorCode::BrokenInvariant
        );

        // Reuse the delegated settlement only after exact reserve credit
        // agrees. Market, position, mints, reserves and feed accounts were
        // read-only across approval; no callback can change this price basis.
        let prepared_swap = match approved_swap {
            Some(prepared) => prepared,
            None => prepare_leverage_swap(&mut ctx.accounts.market, request, policy)?,
        };

        let swap = prepared_swap.leverage_quote();
        let swap_fee_credit = leverage_swap_fee_credit(&swap)?;

        // Commit the close and settle the resulting hLP exposure.
        let receipt = if is_full_close {
            ctx.accounts.market.close_leverage(
                &mut ctx.accounts.leverage_position,
                args.min_amount_out,
                prepared_swap,
                swap_fee_credit,
                ctx.accounts.futarchy_authority.revenue_share.swap_bps,
                ctx.accounts.futarchy_authority.protocol_auction_split,
                current_slot,
                leverage_collateral_fee(&ctx.accounts.collateral_mint, current_epoch)?,
            )?
        } else {
            ctx.accounts.market.partial_close_leverage(
                &mut ctx.accounts.leverage_position,
                close_bps,
                args.min_amount_out,
                prepared_swap,
                swap_fee_credit,
                ctx.accounts.futarchy_authority.revenue_share.swap_bps,
                ctx.accounts.futarchy_authority.protocol_auction_split,
                current_slot,
                current_unix_timestamp,
                // The residual paid out is checked against any announced fee.
                leverage_collateral_admission_fee(&ctx.accounts.collateral_mint, current_epoch)?,
            )?
        };

        settle_inline_leverage_hlp(
            &mut ctx.accounts.market,
            &ctx.accounts.token_2022_program,
            remaining_accounts,
            h_lp_accounts,
            receipt.base_hlp_rebalance,
            receipt.quote_hlp_rebalance,
            ctx.accounts.event_authority.to_account_info(),
        )?;
        // Inline hLP funding settlement may have credited this same vault.
        // Refresh before measuring the position-interest transfer so the
        // referral split cannot count the earlier hLP credit a second time.

        // Pay bounded order fees from the realized residual, then the owner, all
        // within the outflow breaker's room; the rest is parked for the owner.
        let debt_token_program = token_program_for_mint(
            &ctx.accounts.debt_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        let (owner_debit, parked) = match expected_payout {
            Some(payout) => (payout.owner_debit, payout.parked),
            None => {
                let room = ctx.accounts.market.close_payout_room(debt_asset, current_slot)?;
                let paid = receipt.residual.min(room);
                (paid, receipt.residual - paid)
            }
        };
        if let Some(payout) = expected_payout {
            require_eq!(receipt.residual, expected_residual, ErrorCode::BrokenInvariant);
            let fee_recipient = ctx
                .accounts
                .delegate_fee_recipient
                .as_deref_mut()
                .ok_or(ErrorCode::InvalidTokenAccount)?;
            let fee_before = fee_recipient.amount;
            if payout.protocol_debit > 0 {
                transfer_checked_with_remaining_accounts_and_instruction(
                    &mut transfer_instruction,
                    ctx.accounts.market.to_account_info(),
                    ctx.accounts.debt_reserve_vault.to_account_info(),
                    fee_recipient.to_account_info(),
                    ctx.accounts.debt_mint.to_account_info(),
                    debt_token_program.clone(),
                    payout.protocol_debit,
                    ctx.accounts.debt_mint.decimals,
                    &[&generate_market_seeds!(ctx.accounts.market)[..]],
                    h_lp_accounts.hook_accounts(ctx.remaining_accounts),
                )?;
            }
            fee_recipient.reload()?;
            require_eq!(
                token_account_credit(fee_before, fee_recipient)?,
                payout.protocol_credit,
                ErrorCode::BrokenInvariant
            );
            let executor_account = ctx
                .accounts
                .delegate_executor_account
                .as_deref_mut()
                .ok_or(ErrorCode::InvalidTokenAccount)?;
            let executor_before = executor_account.amount;
            if payout.executor_debit > 0 {
                transfer_checked_with_remaining_accounts_and_instruction(
                    &mut transfer_instruction,
                    ctx.accounts.market.to_account_info(),
                    ctx.accounts.debt_reserve_vault.to_account_info(),
                    executor_account.to_account_info(),
                    ctx.accounts.debt_mint.to_account_info(),
                    debt_token_program.clone(),
                    payout.executor_debit,
                    ctx.accounts.debt_mint.decimals,
                    &[&generate_market_seeds!(ctx.accounts.market)[..]],
                    h_lp_accounts.hook_accounts(ctx.remaining_accounts),
                )?;
            }
            executor_account.reload()?;
            require_eq!(
                token_account_credit(executor_before, executor_account)?,
                payout.executor_credit,
                ErrorCode::BrokenInvariant
            );
        }
        if shared_payout {
            ctx.accounts.owner_debt_account.reload()?;
        }
        let owner_balance_before = ctx.accounts.owner_debt_account.amount;
        if owner_debit > 0 {
            transfer_checked_with_remaining_accounts_and_instruction(
                &mut transfer_instruction,
                ctx.accounts.market.to_account_info(),
                ctx.accounts.debt_reserve_vault.to_account_info(),
                ctx.accounts.owner_debt_account.to_account_info(),
                ctx.accounts.debt_mint.to_account_info(),
                debt_token_program,
                owner_debit,
                ctx.accounts.debt_mint.decimals,
                &[&generate_market_seeds!(ctx.accounts.market)[..]],
                h_lp_accounts.hook_accounts(remaining_accounts),
            )?;
        }
        ctx.accounts.owner_debt_account.reload()?;
        let residual_credit = token_account_credit(owner_balance_before, &ctx.accounts.owner_debt_account)?;
        if let Some(payout) = expected_payout {
            require_eq!(residual_credit, payout.owner_credit, ErrorCode::BrokenInvariant);
        }
        // The minimum bounds what the close realized, paid now or parked: the
        // breaker only times the payout. One transfer fee on the whole.
        let realized_credit = match expected_payout {
            Some(payout) => payout.owner_realized_credit,
            None if parked == 0 => residual_credit,
            None => receipt
                .residual
                .checked_sub(get_transfer_fee_for_epoch(
                    &ctx.accounts.debt_mint.to_account_info(),
                    receipt.residual,
                    current_epoch,
                )?)
                .ok_or(ErrorCode::MarketMathOverflow)?,
        };
        require_gte!(realized_credit, args.min_amount_out, ErrorCode::SlippageExceeded);
        ctx.accounts
            .market
            .park_payout(&mut ctx.accounts.leverage_position, parked)?;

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
            expected_referral_partner,
            ctx.accounts.leverage_position.referral_interest_share_bps,
            ctx.accounts.referral_partner.as_deref(),
            ctx.accounts.referral_accrual.as_deref_mut(),
            receipt.interest_paid,
            receipt.protocol_paid,
            earned_protocol_q64,
        )?;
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

        // Emit referral accrual before the final close event.
        crate::instructions::accounting::emit_interest_paid_with_instruction(
            &ctx.accounts.market,
            debt_asset,
            crate::events::DebtSource::Margin,
            Some(position_key),
            referral_receipt.quote,
            0,
            ctx.accounts.event_authority.to_account_info(),
            &mut transfer_instruction,
        )?;
        if let Some(event) = referral_interest_accrued_event_at_slot(
            &referral_receipt,
            market_key,
            position_key,
            owner_key,
            authority_key,
            debt_mint_key,
            current_slot,
        )? {
            crate::instructions::accounting::emit_cpi_event_with_instruction(
                &event,
                ctx.accounts.event_authority.to_account_info(),
                &mut transfer_instruction,
            )?;
        }

        let swap_event = LeverageSwapReceipt::new(
            receipt.swap,
            swap_fee_credit,
            ctx.accounts.market.base_side.reserves.live_reserve,
            ctx.accounts.market.quote_side.reserves.live_reserve,
        )?;
        crate::instructions::accounting::emit_cpi_event_with_instruction(
            &SwapExecuted::from_leverage(
                market_key,
                owner_key,
                authority_key,
                position_key,
                SwapOrigin::LeverageClose,
                current_slot,
                swap_event,
                receipt.swap.start_price_e18,
                &ctx.accounts.market,
            )?,
            ctx.accounts.event_authority.to_account_info(),
            &mut transfer_instruction,
        )?;
        if is_full_close {
            crate::instructions::accounting::emit_cpi_event_with_instruction(
                &LeveragePositionClosed {
                    market: market_key,
                    position: position_key,
                    owner: owner_key,
                    debt_asset_mint: debt_mint_key,
                    collateral_asset_mint: collateral_mint_key,
                    debt_repaid: receipt.debt_repaid,
                    interest_paid: receipt.interest_paid,
                    collateral_sold: receipt.collateral_sold,
                    closeout_value: receipt.closeout_value,
                    residual: residual_credit,
                    parked,
                    swap: swap_event,
                    metadata: MarketEventMetadata::at_slot(authority_key, market_key, current_slot),
                },
                ctx.accounts.event_authority.to_account_info(),
                &mut transfer_instruction,
            )?;
        } else {
            crate::instructions::accounting::emit_cpi_event_with_instruction(
                &LeveragePositionUpdated {
                    market: market_key,
                    position: position_key,
                    owner: owner_key,
                    debt_asset_mint: debt_mint_key,
                    collateral_asset_mint: collateral_mint_key,
                    borrowed_amount: 0,
                    owner_debit: 0,
                    debt_delta: -i128::from(receipt.debt_reduced),
                    collateral_delta: -i128::from(receipt.collateral_sold),
                    debt_amount: receipt.remaining_debt_amount,
                    debt_shares: receipt.remaining_debt_shares,
                    collateral_amount: receipt.remaining_collateral_amount,
                    margin_terms: ctx.accounts.leverage_position.margin_terms,
                    closeout_value: receipt.remaining_closeout_value,
                    owner_credit: residual_credit,
                    parked,
                    interest_paid: receipt.interest_paid,
                    swap: Some(swap_event),
                    metadata: MarketEventMetadata::at_slot(authority_key, market_key, current_slot),
                },
                ctx.accounts.event_authority.to_account_info(),
                &mut transfer_instruction,
            )?;
        }

        if matches!(mode, CloseMode::Delegate) {
            // Notify the delegate only after settlement and protect the owner's payout.
            let delegation = ctx
                .accounts
                .leverage_delegation
                .as_ref()
                .ok_or(ErrorCode::InvalidLeverageDelegation)?;
            let delegated_program = ctx
                .accounts
                .delegated_program
                .as_ref()
                .ok_or(ErrorCode::InvalidLeverageDelegation)?;
            let (_, after_accounts) = split_delegated_accounts(
                h_lp_accounts.hook_accounts(remaining_accounts),
                delegated.before_accounts_len,
            )?;
            // Reuse the same protected identities after settlement. Only the
            // explicit payout/owner exceptions gain writability below.
            let writable_protected_accounts =
                [ctx.accounts.owner_debt_account.key(), ctx.accounts.position_owner.key()];
            // Serialize only state the callback can actually observe. Anchor
            // exits both accounts again after this handler returns; writing a
            // large Market here when it is absent from `after_accounts` wastes
            // the final compute budget without changing callback visibility.
            if account_list_contains(after_accounts, market_key) {
                ctx.accounts.market.exit(&crate::ID)?;
            }
            if account_list_contains(after_accounts, position_key) {
                ctx.accounts.leverage_position.exit(&crate::ID)?;
            }
            invoke_delegated_approval_callback(
                &mut callback_buffers,
                delegated_program,
                delegated.after_ix_data,
                after_accounts,
                &protected_accounts,
                shared_payout,
                &writable_protected_accounts,
                LEVERAGE_DELEGATE_CLOSE_SETTLED,
                market_key,
                owner_key,
                position_key,
                delegation.key(),
                debt_asset,
                ctx.accounts.owner_debt_account.key(),
                debt_mint_key,
                collateral_sold,
                residual_credit,
            )?;
        }
        // A parked payout keeps the account open until the owner withdraws it.
        if is_full_close && ctx.accounts.leverage_position.parked_payout == 0 {
            ctx.accounts
                .leverage_position
                .close(ctx.accounts.position_owner.to_account_info())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    include!("../../tests/instructions/leverage/close_leverage.rs");
}
