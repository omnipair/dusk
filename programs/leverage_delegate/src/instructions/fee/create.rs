use super::*;

/// Opens the owner's fee order on one market. The owner's client first
/// points both of the owner's srLP yield accounts' recipient at the order's
/// address (Dusk `set_yield_recipient`), creates the order's own srLP yield
/// accounts (Dusk `initialize_yield_accounts`) and its canonical base, quote
/// and srLP token accounts. This checks all of it.
#[derive(Accounts)]
pub struct CreateFeeOrder<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    pub market: Box<Account<'info, Market>>,
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    pub srlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        init,
        payer = owner,
        space = 8 + FeeOrder::INIT_SPACE,
        seeds = [FEE_ORDER_SEED_PREFIX, market.key().as_ref(), owner.key().as_ref()],
        bump
    )]
    pub order: Box<Account<'info, FeeOrder>>,
    pub agent_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub agent_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub agent_srlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    pub owner_base_yield_account: Box<Account<'info, YieldAccount>>,
    pub owner_quote_yield_account: Box<Account<'info, YieldAccount>>,
    pub agent_base_yield_account: Box<Account<'info, YieldAccount>>,
    pub agent_quote_yield_account: Box<Account<'info, YieldAccount>>,
    pub system_program: Program<'info, System>,
}

impl<'info> CreateFeeOrder<'info> {
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>, rule: FeeOrderRule) -> Result<()> {
        let a = ctx.accounts;
        a.market.assert_current_version()?;
        rule.validate()?;
        require_market_tokens(&a.market, &a.base_mint, &a.quote_mint, &a.srlp_mint)?;
        // The keeper chooses when an execution pays a token's transfer fee,
        // three times a token here; such tokens are left out.
        require!(
            dusk::token::is_fee_free_mint(&a.base_mint)?
                && dusk::token::is_fee_free_mint(&a.quote_mint)?,
            LeverageDelegateError::FeeOrderTransferFeeMint
        );
        let (order, owner, market) = (a.order.key(), a.owner.key(), a.market.key());
        require_agent_account(&a.agent_base_account, order, &a.base_mint)?;
        require_agent_account(&a.agent_quote_account, order, &a.quote_mint)?;
        require_agent_account(&a.agent_srlp_account, order, &a.srlp_mint)?;
        let srlp = a.srlp_mint.key();
        for (account, holder, mint) in [
            (&a.owner_base_yield_account, owner, a.base_mint.key()),
            (&a.owner_quote_yield_account, owner, a.quote_mint.key()),
            (&a.agent_base_yield_account, order, a.base_mint.key()),
            (&a.agent_quote_yield_account, order, a.quote_mint.key()),
        ] {
            account.assert_account(holder, market, srlp, mint, YieldTokenKind::Srlp)?;
        }
        require!(
            a.owner_base_yield_account.recipient == order
                && a.owner_quote_yield_account.recipient == order,
            LeverageDelegateError::FeeOrderNotRecipient
        );
        let fee_order = &mut a.order;
        fee_order.owner = owner;
        fee_order.market = market;
        fee_order.last_executed_slot = 0;
        fee_order.bump = ctx.bumps.order;
        rule.write(fee_order);
        Ok(())
    }
}
