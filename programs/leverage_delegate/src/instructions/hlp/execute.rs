use super::*;
use crate::instructions::{fees::*, fetch_hlp_order_trigger_preview};

#[derive(Accounts)]
#[instruction(args: HlpOrderIdArgs)]
pub struct ExecuteHlpOrder<'info> {
    #[account(
        mut,
        seeds = [
            HLP_ORDER_SEED_PREFIX,
            market.key().as_ref(),
            order.owner.as_ref(),
            order.target_hlp_mint.as_ref(),
            &args.order_id.to_le_bytes(),
        ],
        bump = order.bump,
        constraint = order.market == market.key() @ LeverageDelegateError::InvalidOrder,
        constraint = order.status == HLP_ORDER_STATUS_ACTIVE @ LeverageDelegateError::InvalidOrder,
    )]
    pub order: Box<Account<'info, HlpOrder>>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    #[account(mut)]
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub srlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, address = order.target_hlp_mint)]
    pub target_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub base_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub quote_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        constraint = custody_target_account.owner == order.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub custody_target_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        address = order.custody_hlp_account,
        constraint = custody_hlp_account.owner == order.key() @ LeverageDelegateError::InvalidTokenAccount,
        constraint = custody_hlp_account.mint == target_hlp_mint.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub custody_hlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub hlp_srlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub base_yield_account: Box<Account<'info, YieldAccount>>,
    #[account(mut)]
    pub quote_yield_account: Box<Account<'info, YieldAccount>>,
    #[account(
        mut,
        constraint = owner_target_account.owner == order.owner @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub owner_target_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        constraint = executor_target_account.owner == executor.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub executor_target_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub executor: Signer<'info>,
    /// CHECK: Order owner receives custody-account rent.
    #[account(mut, address = order.owner)]
    pub order_owner: AccountInfo<'info>,
    /// CHECK: Canonical Dusk CPI-event authority.
    #[account(seeds = [b"__event_authority"], bump, seeds::program = dusk::ID)]
    pub dusk_event_authority: AccountInfo<'info>,
    pub dusk_program: Program<'info, Dusk>,
    pub protocol_fee: OrderFeePayment<'info>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> ExecuteHlpOrder<'info> {
    pub fn handle_execute(
        ctx: Context<'_, '_, '_, 'info, Self>,
        _args: HlpOrderIdArgs,
    ) -> Result<()> {
        require!(
            ctx.accounts.market.assert_current_version().is_ok(),
            LeverageDelegateError::InvalidMarketVersion
        );
        let target_asset =
            current_hlp_asset(&ctx.accounts.market, ctx.accounts.order.target_hlp_mint)?;
        require_gte!(
            ctx.accounts.custody_hlp_account.amount,
            ctx.accounts.order.hlp_amount,
            LeverageDelegateError::InvalidTokenAccount
        );

        // The trigger and the exit read the same exit. Given both vaults' srLP
        // accounts first, both settle the funding the vaults owe, as a swap
        // does, so the order reads its vault's settled value. Without them both
        // would price a sale for that funding, lower, and an executor could
        // choose it to fire a stop early.
        let prefix = [
            ctx.accounts.market.srlp_mint,
            ctx.accounts.market.base_hlp_vault.srlp_vault,
            ctx.accounts.market.quote_hlp_vault.srlp_vault,
        ];
        require!(
            ctx.remaining_accounts.len() >= prefix.len()
                && ctx
                    .remaining_accounts
                    .iter()
                    .zip(prefix)
                    .all(|(account, key)| *account.key == key),
            LeverageDelegateError::HlpSettlementAccountsRequired
        );

        let trigger_preview = fetch_hlp_order_trigger_preview(
            ctx.accounts,
            ctx.remaining_accounts,
            target_asset,
            ctx.accounts.order.hlp_amount,
        )?;

        let target_mint = match target_asset {
            MarketAsset::Base => ctx.accounts.base_mint.key(),
            MarketAsset::Quote => ctx.accounts.quote_mint.key(),
        };
        require_keys_eq!(
            ctx.accounts.custody_target_account.mint,
            target_mint,
            LeverageDelegateError::InvalidTokenAccount
        );
        require_keys_eq!(
            ctx.accounts.owner_target_account.mint,
            target_mint,
            LeverageDelegateError::InvalidTokenAccount
        );
        let target_mint_info = match target_asset {
            MarketAsset::Base => ctx.accounts.base_mint.to_account_info(),
            MarketAsset::Quote => ctx.accounts.quote_mint.to_account_info(),
        };
        require_keys_eq!(
            ctx.accounts.owner_target_account.key(),
            canonical_token_account(&ctx.accounts.order.owner, &target_mint_info),
            LeverageDelegateError::InvalidTokenAccount
        );
        require_keys_eq!(
            ctx.accounts.executor_target_account.mint,
            target_mint,
            LeverageDelegateError::InvalidTokenAccount
        );

        let trigger_met = match ctx.accounts.order.kind {
            HLP_ORDER_KIND_STOP_LOSS => {
                trigger_preview.principal_nav_per_token_nad <= ctx.accounts.order.trigger_nad
            }
            HLP_ORDER_KIND_STOP_RATE => {
                trigger_preview.funding_apr_ema_nad >= u128::from(ctx.accounts.order.trigger_nad)
            }
            _ => return err!(LeverageDelegateError::InvalidOrder),
        };
        require!(trigger_met, LeverageDelegateError::TriggerNotMet);

        // Anyone can transfer into the custody account. Measure the
        // withdrawal as a balance delta so an earlier balance neither blocks
        // execution nor counts as proceeds; the owner receives it on close.
        let custody_before = ctx.accounts.custody_target_account.amount;
        withdraw_hlp_order_position(ctx.accounts, ctx.remaining_accounts)?;
        ctx.accounts.custody_target_account.reload()?;
        let output = ctx
            .accounts
            .custody_target_account
            .amount
            .checked_sub(custody_before)
            .ok_or(LeverageDelegateError::MathOverflow)?;
        require_gte!(
            output,
            ctx.accounts.order.min_target_amount_out,
            LeverageDelegateError::InvalidOrder
        );
        let incentive_net = min(
            output,
            ceil_div(
                (output as u128)
                    .checked_mul(EXECUTOR_INCENTIVE_BPS as u128)
                    .ok_or(LeverageDelegateError::MathOverflow)?,
                BPS_DENOMINATOR as u128,
            )
            .ok_or(LeverageDelegateError::MathOverflow)? as u64,
        );
        let market_key = ctx.accounts.order.market;
        let owner_key = ctx.accounts.order.owner;
        let target_hlp_mint_key = ctx.accounts.order.target_hlp_mint;
        let order_id_bytes = ctx.accounts.order.order_id.to_le_bytes();
        let bump_seed = [ctx.accounts.order.bump];
        let authority_seeds = &[
            HLP_ORDER_SEED_PREFIX,
            market_key.as_ref(),
            owner_key.as_ref(),
            target_hlp_mint_key.as_ref(),
            &order_id_bytes,
            &bump_seed,
        ];
        let signer = &[&authority_seeds[..]];
        let fee_mint = match target_asset {
            MarketAsset::Base => &ctx.accounts.base_mint,
            MarketAsset::Quote => &ctx.accounts.quote_mint,
        };
        let epoch = Clock::get()?.epoch;
        let incentive_debit =
            gross_debit_for_net(&fee_mint.to_account_info(), incentive_net, epoch)?;
        let owner_min_debit = gross_debit_for_net(
            &fee_mint.to_account_info(),
            ctx.accounts.order.min_target_amount_out,
            epoch,
        )?;
        let protected_debit = incentive_debit
            .checked_add(owner_min_debit)
            .ok_or(LeverageDelegateError::MathOverflow)?;
        let fee_budget = output
            .checked_sub(protected_debit)
            .ok_or(LeverageDelegateError::InvalidOrder)?;
        let protocol_debit = ctx.accounts.protocol_fee.collect_with_budget(
            owner_key,
            ctx.accounts.order.key(),
            fee_mint,
            &ctx.accounts.futarchy_authority,
            output,
            fee_budget,
            ctx.accounts.custody_target_account.to_account_info(),
            ctx.accounts.order.to_account_info(),
            signer,
            &ctx.accounts.token_program.to_account_info(),
            &ctx.accounts.token_2022_program.to_account_info(),
            ctx.remaining_accounts,
        )?;
        let owner_amount = output
            .checked_sub(incentive_debit)
            .and_then(|remaining| remaining.checked_sub(protocol_debit))
            .ok_or(LeverageDelegateError::InvalidOrder)?;
        require_gte!(
            owner_amount,
            ctx.accounts.order.min_target_amount_out,
            LeverageDelegateError::InvalidOrder
        );

        let target_mint_account = match target_asset {
            MarketAsset::Base => ctx.accounts.base_mint.to_account_info(),
            MarketAsset::Quote => ctx.accounts.quote_mint.to_account_info(),
        };
        let target_decimals = match target_asset {
            MarketAsset::Base => ctx.accounts.base_mint.decimals,
            MarketAsset::Quote => ctx.accounts.quote_mint.decimals,
        };
        ctx.accounts.executor_target_account.reload()?;
        let executor_balance_before = ctx.accounts.executor_target_account.amount;
        if incentive_debit > 0 {
            transfer_checked(
                token_program_for_mint(
                    &target_mint_account,
                    &ctx.accounts.token_program.to_account_info(),
                    &ctx.accounts.token_2022_program.to_account_info(),
                ),
                ctx.accounts.custody_target_account.to_account_info(),
                target_mint_account.clone(),
                ctx.accounts.executor_target_account.to_account_info(),
                ctx.accounts.order.to_account_info(),
                incentive_debit,
                target_decimals,
                signer,
                ctx.remaining_accounts,
            )?;
        }
        ctx.accounts.executor_target_account.reload()?;
        let executor_credit = ctx
            .accounts
            .executor_target_account
            .amount
            .checked_sub(executor_balance_before)
            .ok_or(LeverageDelegateError::MathOverflow)?;
        require_gte!(
            executor_credit,
            incentive_net,
            LeverageDelegateError::InvalidOrder
        );
        // The owner receives the whole remaining balance: its share of this
        // withdrawal plus anything the account held before it.
        ctx.accounts.custody_target_account.reload()?;
        let owner_transfer = ctx.accounts.custody_target_account.amount;
        ctx.accounts.owner_target_account.reload()?;
        let owner_balance_before = ctx.accounts.owner_target_account.amount;
        if owner_transfer > 0 {
            transfer_checked(
                token_program_for_mint(
                    &target_mint_account,
                    &ctx.accounts.token_program.to_account_info(),
                    &ctx.accounts.token_2022_program.to_account_info(),
                ),
                ctx.accounts.custody_target_account.to_account_info(),
                target_mint_account,
                ctx.accounts.owner_target_account.to_account_info(),
                ctx.accounts.order.to_account_info(),
                owner_transfer,
                target_decimals,
                signer,
                ctx.remaining_accounts,
            )?;
        }
        ctx.accounts.owner_target_account.reload()?;
        let owner_credit = ctx
            .accounts
            .owner_target_account
            .amount
            .checked_sub(owner_balance_before)
            .ok_or(LeverageDelegateError::MathOverflow)?;
        require_gte!(
            owner_credit,
            ctx.accounts.order.min_target_amount_out,
            LeverageDelegateError::InvalidOrder
        );
        ctx.accounts.custody_target_account.reload()?;
        require_eq!(
            ctx.accounts.custody_target_account.amount,
            0,
            LeverageDelegateError::InvalidTokenAccount
        );
        close_token_account_with_fee_harvest(
            token_program_for_mint(
                &match target_asset {
                    MarketAsset::Base => ctx.accounts.base_mint.to_account_info(),
                    MarketAsset::Quote => ctx.accounts.quote_mint.to_account_info(),
                },
                &ctx.accounts.token_program.to_account_info(),
                &ctx.accounts.token_2022_program.to_account_info(),
            ),
            ctx.accounts.custody_target_account.to_account_info(),
            match target_asset {
                MarketAsset::Base => ctx.accounts.base_mint.to_account_info(),
                MarketAsset::Quote => ctx.accounts.quote_mint.to_account_info(),
            },
            ctx.accounts.order_owner.to_account_info(),
            ctx.accounts.order.to_account_info(),
            signer,
        )?;
        ctx.accounts.order.status = HLP_ORDER_STATUS_EXECUTED;
        Ok(())
    }
}
