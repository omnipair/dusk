use super::*;

/// Ends the order: points the owner's fee recipient back at the owner, sends
/// whatever the order's accounts hold to the owner, and closes them. The
/// owner can also stop an order without this program, by pointing the
/// recipient back themselves in Dusk; the order then claims nothing.
#[derive(Accounts)]
pub struct CancelFeeOrder<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        mut,
        close = owner,
        has_one = owner @ LeverageDelegateError::InvalidOrder,
        has_one = market @ LeverageDelegateError::InvalidOrder,
        seeds = [FEE_ORDER_SEED_PREFIX, market.key().as_ref(), owner.key().as_ref()],
        bump = order.bump
    )]
    pub order: Box<Account<'info, FeeOrder>>,
    pub market: Box<Account<'info, Market>>,
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    pub srlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub agent_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub agent_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub agent_srlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub owner_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub owner_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub owner_srlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub owner_base_yield_account: Box<Account<'info, YieldAccount>>,
    #[account(mut)]
    pub owner_quote_yield_account: Box<Account<'info, YieldAccount>>,
    /// CHECK: Canonical Dusk CPI-event authority.
    #[account(seeds = [b"__event_authority"], bump, seeds::program = dusk::ID)]
    pub dusk_event_authority: AccountInfo<'info>,
    pub dusk_program: Program<'info, Dusk>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
}

impl<'info> CancelFeeOrder<'info> {
    /// `remaining_accounts` are the srLP transfer hook's accounts.
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>) -> Result<()> {
        let a = &ctx.accounts;
        require_market_tokens(&a.market, &a.base_mint, &a.quote_mint, &a.srlp_mint)?;
        let (order, owner, market, srlp) = (
            a.order.key(),
            a.owner.key(),
            a.market.key(),
            a.srlp_mint.key(),
        );
        require_agent_account(&a.agent_base_account, order, &a.base_mint)?;
        require_agent_account(&a.agent_quote_account, order, &a.quote_mint)?;
        require_agent_account(&a.agent_srlp_account, order, &a.srlp_mint)?;
        require_owner_account(&a.owner_base_account, owner, &a.base_mint)?;
        require_owner_account(&a.owner_quote_account, owner, &a.quote_mint)?;
        require_owner_account(&a.owner_srlp_account, owner, &a.srlp_mint)?;
        for (yield_account, mint) in [
            (&a.owner_base_yield_account, &a.base_mint),
            (&a.owner_quote_yield_account, &a.quote_mint),
        ] {
            yield_account.assert_account(owner, market, srlp, mint.key(), YieldTokenKind::Srlp)?;
            if yield_account.recipient == order {
                dusk::cpi::set_yield_recipient(
                    CpiContext::new(
                        a.dusk_program.to_account_info(),
                        dusk::cpi::accounts::SetYieldRecipient {
                            market: a.market.to_account_info(),
                            owner: a.owner.to_account_info(),
                            asset_mint: mint.to_account_info(),
                            lp_mint: a.srlp_mint.to_account_info(),
                            yield_account: yield_account.to_account_info(),
                            event_authority: a.dusk_event_authority.to_account_info(),
                            program: a.dusk_program.to_account_info(),
                        },
                    ),
                    SetYieldRecipientArgs {
                        token_kind: YieldTokenKind::Srlp,
                        recipient: owner,
                    },
                )?;
            }
        }
        let bump = [a.order.bump];
        let seeds: &[&[u8]] = &[
            FEE_ORDER_SEED_PREFIX,
            market.as_ref(),
            owner.as_ref(),
            &bump,
        ];
        let signer = &[seeds];
        for (agent, destination, mint) in [
            (&a.agent_base_account, &a.owner_base_account, &a.base_mint),
            (
                &a.agent_quote_account,
                &a.owner_quote_account,
                &a.quote_mint,
            ),
            (&a.agent_srlp_account, &a.owner_srlp_account, &a.srlp_mint),
        ] {
            let token_program = token_program_for_mint(
                &mint.to_account_info(),
                &a.token_program.to_account_info(),
                &a.token_2022_program.to_account_info(),
            );
            if agent.amount > 0 {
                transfer_checked(
                    token_program.clone(),
                    agent.to_account_info(),
                    mint.to_account_info(),
                    destination.to_account_info(),
                    a.order.to_account_info(),
                    agent.amount,
                    mint.decimals,
                    signer,
                    ctx.remaining_accounts,
                )?;
            }
            close_token_account(
                token_program,
                agent.to_account_info(),
                a.owner.to_account_info(),
                a.order.to_account_info(),
                signer,
            )?;
        }
        Ok(())
    }
}
