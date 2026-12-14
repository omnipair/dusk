use super::*;

#[derive(Accounts)]
#[instruction(args: HlpOrderIdArgs)]
pub struct SettleHlpOrderYield<'info> {
    #[account(
        mut,
        close = owner,
        seeds = [
            HLP_ORDER_SEED_PREFIX,
            market.key().as_ref(),
            order.owner.as_ref(),
            order.target_hlp_mint.as_ref(),
            &args.order_id.to_le_bytes(),
        ],
        bump = order.bump,
        constraint = order.market == market.key() @ LeverageDelegateError::InvalidOrder,
        constraint = order.status != HLP_ORDER_STATUS_ACTIVE @ LeverageDelegateError::InvalidOrder,
    )]
    pub order: Box<Account<'info, HlpOrder>>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(seeds=[dusk::constants::FUTARCHY_AUTHORITY_SEED_PREFIX],bump=futarchy_authority.bump,seeds::program=dusk::ID)]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    #[account(address = order.target_hlp_mint)]
    pub target_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        mut,
        address = order.custody_hlp_account,
        constraint = custody_hlp_account.owner == order.key() @ LeverageDelegateError::InvalidTokenAccount,
        constraint = custody_hlp_account.mint == target_hlp_mint.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub custody_hlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        constraint = owner_hlp_account.owner == order.owner @ LeverageDelegateError::InvalidTokenAccount,
        constraint = owner_hlp_account.key() == canonical_token_account(&order.owner, &target_hlp_mint.to_account_info()) @ LeverageDelegateError::InvalidTokenAccount,
        constraint = owner_hlp_account.mint == target_hlp_mint.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub owner_hlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub base_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub quote_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub base_yield_account: Box<Account<'info, YieldAccount>>,
    #[account(mut)]
    pub quote_yield_account: Box<Account<'info, YieldAccount>>,
    #[account(
        mut,
        constraint = owner_base_account.owner == order.owner @ LeverageDelegateError::InvalidTokenAccount,
        constraint = owner_base_account.key() == canonical_token_account(&order.owner, &base_mint.to_account_info()) @ LeverageDelegateError::InvalidTokenAccount,
        constraint = owner_base_account.mint == base_mint.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub owner_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        mut,
        constraint = owner_quote_account.owner == order.owner @ LeverageDelegateError::InvalidTokenAccount,
        constraint = owner_quote_account.key() == canonical_token_account(&order.owner, &quote_mint.to_account_info()) @ LeverageDelegateError::InvalidTokenAccount,
        constraint = owner_quote_account.mint == quote_mint.key() @ LeverageDelegateError::InvalidTokenAccount,
    )]
    pub owner_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    /// CHECK: Order owner receives account rent; yield recipients are checked by Dusk. Signs for transfer-fee assets.
    #[account(mut, address = order.owner)]
    pub owner: AccountInfo<'info>,
    /// CHECK: Canonical Dusk CPI-event authority.
    #[account(seeds = [b"__event_authority"], bump, seeds::program = dusk::ID)]
    pub dusk_event_authority: AccountInfo<'info>,
    pub dusk_program: Program<'info, Dusk>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> SettleHlpOrderYield<'info> {
    pub fn handle_settle(
        ctx: Context<'_, '_, '_, 'info, Self>,
        _args: HlpOrderIdArgs,
    ) -> Result<()> {
        // Settlement is otherwise permissionless and realizes the owner's
        // yield at whatever transfer fee the caller's epoch has. When an asset
        // carries the extension, even at a zero rate its authority can raise,
        // only the owner chooses when its yield pays that fee.
        require!(
            ctx.accounts.owner.is_signer
                || (dusk::token::is_fee_free_mint(&ctx.accounts.base_mint)?
                    && dusk::token::is_fee_free_mint(&ctx.accounts.quote_mint)?),
            LeverageDelegateError::OwnerSignatureRequired
        );
        // The skip-harvest rule reads each side's cash by mint, so the mints
        // must be in market order, as `create` requires (Nemesis N120-IF-03).
        require_keys_eq!(
            ctx.accounts.base_mint.key(),
            ctx.accounts.market.base_side.asset_mint,
            LeverageDelegateError::InvalidTokenAccount
        );
        require_keys_eq!(
            ctx.accounts.quote_mint.key(),
            ctx.accounts.market.quote_side.asset_mint,
            LeverageDelegateError::InvalidTokenAccount
        );
        validate_hlp_yield_account(
            &ctx.accounts.base_yield_account,
            ctx.accounts.order.key(),
            ctx.accounts.market.key(),
            ctx.accounts.target_hlp_mint.key(),
            ctx.accounts.base_mint.key(),
        )?;
        validate_hlp_yield_account(
            &ctx.accounts.quote_yield_account,
            ctx.accounts.order.key(),
            ctx.accounts.market.key(),
            ctx.accounts.target_hlp_mint.key(),
            ctx.accounts.quote_mint.key(),
        )?;
        require_keys_eq!(
            ctx.accounts.base_yield_account.recipient,
            ctx.accounts.order.owner,
            LeverageDelegateError::InvalidOrder
        );
        require_keys_eq!(
            ctx.accounts.quote_yield_account.recipient,
            ctx.accounts.order.owner,
            LeverageDelegateError::InvalidOrder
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

        if ctx.accounts.custody_hlp_account.amount > 0 {
            transfer_checked(
                ctx.accounts.token_2022_program.to_account_info(),
                ctx.accounts.custody_hlp_account.to_account_info(),
                ctx.accounts.target_hlp_mint.to_account_info(),
                ctx.accounts.owner_hlp_account.to_account_info(),
                ctx.accounts.order.to_account_info(),
                ctx.accounts.custody_hlp_account.amount,
                ctx.accounts.target_hlp_mint.decimals,
                signer,
                ctx.remaining_accounts,
            )?;
            ctx.accounts.custody_hlp_account.reload()?;
            require_eq!(
                ctx.accounts.custody_hlp_account.amount,
                0,
                LeverageDelegateError::InvalidTokenAccount
            );
            ctx.accounts.base_yield_account.reload()?;
            ctx.accounts.quote_yield_account.reload()?;
        }

        // The custody transfer's hook and each harvest accrue the market,
        // and accrual netting can take the protocol share from cash: read
        // cash after them.
        let (base_cash, _) = market_cash_reserves(&ctx.accounts.market.to_account_info())?;
        claim_hlp_yield_if_available(
            ctx.accounts.base_yield_account.accrued_swap_fee_amount,
            ctx.accounts.base_yield_account.accrued_interest_amount,
            base_cash,
            ctx.accounts.dusk_program.to_account_info(),
            ctx.accounts.dusk_event_authority.to_account_info(),
            ctx.accounts.market.to_account_info(),
            ctx.accounts.futarchy_authority.to_account_info(),
            ctx.accounts.order.to_account_info(),
            ctx.accounts.base_mint.to_account_info(),
            ctx.accounts.target_hlp_mint.to_account_info(),
            ctx.accounts.custody_hlp_account.to_account_info(),
            ctx.accounts.base_reserve_vault.to_account_info(),
            ctx.accounts.owner_base_account.to_account_info(),
            ctx.accounts.base_yield_account.to_account_info(),
            ctx.accounts.token_program.to_account_info(),
            ctx.accounts.token_2022_program.to_account_info(),
            signer,
            ctx.remaining_accounts,
        )?;
        ctx.accounts.quote_yield_account.reload()?;
        let (_, quote_cash) = market_cash_reserves(&ctx.accounts.market.to_account_info())?;
        claim_hlp_yield_if_available(
            ctx.accounts.quote_yield_account.accrued_swap_fee_amount,
            ctx.accounts.quote_yield_account.accrued_interest_amount,
            quote_cash,
            ctx.accounts.dusk_program.to_account_info(),
            ctx.accounts.dusk_event_authority.to_account_info(),
            ctx.accounts.market.to_account_info(),
            ctx.accounts.futarchy_authority.to_account_info(),
            ctx.accounts.order.to_account_info(),
            ctx.accounts.quote_mint.to_account_info(),
            ctx.accounts.target_hlp_mint.to_account_info(),
            ctx.accounts.custody_hlp_account.to_account_info(),
            ctx.accounts.quote_reserve_vault.to_account_info(),
            ctx.accounts.owner_quote_account.to_account_info(),
            ctx.accounts.quote_yield_account.to_account_info(),
            ctx.accounts.token_program.to_account_info(),
            ctx.accounts.token_2022_program.to_account_info(),
            signer,
            ctx.remaining_accounts,
        )?;
        ctx.accounts.custody_hlp_account.reload()?;
        require_eq!(
            ctx.accounts.custody_hlp_account.amount,
            0,
            LeverageDelegateError::InvalidTokenAccount
        );
        close_token_account(
            ctx.accounts.token_2022_program.to_account_info(),
            ctx.accounts.custody_hlp_account.to_account_info(),
            ctx.accounts.owner.to_account_info(),
            ctx.accounts.order.to_account_info(),
            signer,
        )?;
        Ok(())
    }
}

/// Both sides' cash after a CPI, read from the market's bytes. Decoding the
/// whole market here (`Account::reload`) overflowed a 4 KiB SBF stack frame
/// once prices widened to u128; this decodes only the fields up to the
/// sides, each in its own frame. The in-memory market is not written back
/// (the delegate does not own it), so nothing reads it stale.
#[inline(never)]
fn market_cash_reserves(market: &AccountInfo) -> Result<(u64, u64)> {
    Market::cash_reserves_from_account_bytes(&market.try_borrow_data()?)
}
