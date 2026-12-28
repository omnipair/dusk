use super::*;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct ExecuteFeeOrderArgs {
    /// How many leading remaining accounts belong to the Dusk swap (its hLP
    /// prefix when the market has active vaults).
    pub swap_account_count: u8,
    /// How many remaining accounts after those are the market's oracle
    /// accounts, which an oracle-guided market's swaps and deposits read. The
    /// rest are the srLP transfer hook's accounts.
    pub oracle_account_count: u8,
}

/// Runs the owner's rule when it holds: the order claims the owner's srLP
/// fees as their yield recipient, pays the executor and the protocol their
/// shares, then reinvests or converts the rest. After it, the order's own
/// accounts are empty again: what it does not deposit or convert goes to the
/// owner.
#[derive(Accounts)]
pub struct ExecuteFeeOrder<'info> {
    #[account(
        mut,
        has_one = market @ LeverageDelegateError::InvalidOrder,
        seeds = [FEE_ORDER_SEED_PREFIX, market.key().as_ref(), order.owner.as_ref()],
        bump = order.bump
    )]
    pub order: Box<Account<'info, FeeOrder>>,
    #[account(mut)]
    pub market: Box<Account<'info, Market>>,
    #[account(seeds = [dusk::constants::FUTARCHY_AUTHORITY_SEED_PREFIX], bump = futarchy_authority.bump, seeds::program = dusk::ID)]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub srlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut)]
    pub base_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub quote_reserve_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    /// CHECK: the order's owner, the srLP holder; Dusk checks its yield accounts.
    #[account(address = order.owner)]
    pub owner: AccountInfo<'info>,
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
    #[account(mut)]
    pub agent_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub agent_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub agent_srlp_account: Box<InterfaceAccount<'info, TokenAccount>>,
    /// CHECK: the order's srLP yield account for base, created by Dusk.
    #[account(mut)]
    pub agent_base_yield_account: Box<Account<'info, YieldAccount>>,
    /// CHECK: the order's srLP yield account for quote, created by Dusk.
    #[account(mut)]
    pub agent_quote_yield_account: Box<Account<'info, YieldAccount>>,
    pub executor: Signer<'info>,
    #[account(mut, constraint = executor_base_account.owner == executor.key() @ LeverageDelegateError::InvalidTokenAccount)]
    pub executor_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, constraint = executor_quote_account.owner == executor.key() @ LeverageDelegateError::InvalidTokenAccount)]
    pub executor_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub treasury_base_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub treasury_quote_account: Box<InterfaceAccount<'info, TokenAccount>>,
    /// CHECK: Canonical Dusk CPI-event authority.
    #[account(seeds = [b"__event_authority"], bump, seeds::program = dusk::ID)]
    pub dusk_event_authority: AccountInfo<'info>,
    /// CHECK: the instructions sysvar Dusk swaps read.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub instructions_sysvar: AccountInfo<'info>,
    pub dusk_program: Program<'info, Dusk>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
}

impl<'info> ExecuteFeeOrder<'info> {
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>, args: ExecuteFeeOrderArgs) -> Result<()> {
        let clock = Clock::get()?;
        let swap_count = usize::from(args.swap_account_count);
        let oracle_count = usize::from(args.oracle_account_count);
        require_gte!(
            ctx.remaining_accounts.len(),
            swap_count + oracle_count,
            LeverageDelegateError::InvalidOrder
        );
        let hook_accounts = &ctx.remaining_accounts[swap_count + oracle_count..];
        // A swap takes its hLP prefix first and finds oracle accounts by key.
        let swap_accounts = &ctx.remaining_accounts[..swap_count + oracle_count];
        let a = ctx.accounts;
        a.validate(&clock)?;
        let price = a.price_in_band(clock.slot)?;
        let bump = [a.order.bump];
        let (market_key, owner_key) = (a.order.market, a.order.owner);
        let seeds: &[&[u8]] = &[
            FEE_ORDER_SEED_PREFIX,
            market_key.as_ref(),
            owner_key.as_ref(),
            &bump,
        ];
        let signer = &[seeds];

        a.claim(true, clock.slot, signer)?;
        a.claim(false, clock.slot, signer)?;
        a.agent_base_account.reload()?;
        a.agent_quote_account.reload()?;
        let (base, quote) = (a.agent_base_account.amount, a.agent_quote_account.amount);
        let (base_decimals, quote_decimals) = (a.base_mint.decimals, a.quote_mint.decimals);
        let claimed_value = quote_value(base, price, base_decimals, quote_decimals)?
            .checked_add(u128::from(quote))
            .ok_or(LeverageDelegateError::MathOverflow)?;
        require_gte!(
            claimed_value,
            u128::from(a.order.min_claim_quote),
            LeverageDelegateError::FeeOrderBelowMinimum
        );
        a.pay_shares(true, base, signer)?;
        a.pay_shares(false, quote, signer)?;

        match a.order.action {
            FEE_ORDER_ACTION_REINVEST => a.reinvest(price, signer, swap_accounts, hook_accounts)?,
            FEE_ORDER_ACTION_CONVERT_TO_BASE => a.convert(false, price, signer, swap_accounts)?,
            FEE_ORDER_ACTION_CONVERT_TO_QUOTE => a.convert(true, price, signer, swap_accounts)?,
            _ => return err!(LeverageDelegateError::InvalidFeeOrder),
        }
        a.sweep(signer)?;
        a.order.last_executed_slot = clock.slot;
        Ok(())
    }

    #[inline(never)]
    fn validate(&self, clock: &Clock) -> Result<()> {
        let order = &self.order;
        require!(
            (order.expires_at == 0 || clock.unix_timestamp <= order.expires_at)
                && (order.last_executed_slot == 0
                    || clock.slot
                        >= order
                            .last_executed_slot
                            .saturating_add(order.min_interval_slots)),
            LeverageDelegateError::FeeOrderNotDue
        );
        self.market.assert_current_version()?;
        require_market_tokens(
            &self.market,
            &self.base_mint,
            &self.quote_mint,
            &self.srlp_mint,
        )?;
        require!(
            self.base_reserve_vault.key() == self.market.base_side.reserve_vault
                && self.quote_reserve_vault.key() == self.market.quote_side.reserve_vault,
            LeverageDelegateError::InvalidTokenAccount
        );
        let (order_key, owner, market, srlp) = (
            self.order.key(),
            order.owner,
            self.market.key(),
            self.srlp_mint.key(),
        );
        for (account, holder, mint) in [
            (&self.owner_base_yield_account, owner, self.base_mint.key()),
            (
                &self.owner_quote_yield_account,
                owner,
                self.quote_mint.key(),
            ),
            (
                &self.agent_base_yield_account,
                order_key,
                self.base_mint.key(),
            ),
            (
                &self.agent_quote_yield_account,
                order_key,
                self.quote_mint.key(),
            ),
        ] {
            account.assert_account(holder, market, srlp, mint, YieldTokenKind::Srlp)?;
        }
        require!(
            self.owner_base_yield_account.recipient == order_key
                && self.owner_quote_yield_account.recipient == order_key,
            LeverageDelegateError::FeeOrderNotRecipient
        );
        require_agent_account(&self.agent_base_account, order_key, &self.base_mint)?;
        require_agent_account(&self.agent_quote_account, order_key, &self.quote_mint)?;
        require_agent_account(&self.agent_srlp_account, order_key, &self.srlp_mint)?;
        require_owner_account(&self.owner_base_account, owner, &self.base_mint)?;
        require_owner_account(&self.owner_quote_account, owner, &self.quote_mint)?;
        require_owner_account(&self.owner_srlp_account, owner, &self.srlp_mint)?;
        let treasury = self.futarchy_authority.recipients.futarchy_treasury;
        require_owner_account(&self.treasury_base_account, treasury, &self.base_mint)?;
        require_owner_account(&self.treasury_quote_account, treasury, &self.quote_mint)?;
        require!(
            self.executor_base_account.mint == self.base_mint.key()
                && self.executor_quote_account.mint == self.quote_mint.key(),
            LeverageDelegateError::InvalidTokenAccount
        );
        Ok(())
    }

    /// The risk EMA price, when the owner's band holds: inside the price
    /// limits, and the pool's latest marginal price within the allowed gap of
    /// it. The order runs only before anything changes the curve in its slot:
    /// otherwise a trade placed just before it in the same transaction or slot
    /// could push a pool that has moved away from a lagging EMA back towards
    /// it, and fill the order at the EMA's stale price. A push must then hold
    /// across a slot boundary, open to every arbitrageur.
    #[inline(never)]
    fn price_in_band(&self, slot: u64) -> Result<u128> {
        require!(
            self.market.last_update_slot < slot,
            LeverageDelegateError::FeeOrderCurveMovedThisSlot
        );
        let order = &self.order;
        let ema = self.market.risk.base_price_ema_e18;
        let spot = self.market.last_marginal_observation_e18;
        require!(
            ema > 0 && spot > 0,
            LeverageDelegateError::FeeOrderPriceOutOfBand
        );
        let gap_limit = mul_div_floor(
            ema,
            u128::from(order.max_spot_ema_gap_bps),
            u128::from(BPS_DENOMINATOR),
        )
        .ok_or(LeverageDelegateError::MathOverflow)?;
        require!(
            spot.abs_diff(ema) <= gap_limit
                && (order.min_price_e18 == 0 || ema >= order.min_price_e18)
                && (order.max_price_e18 == 0 || ema <= order.max_price_e18),
            LeverageDelegateError::FeeOrderPriceOutOfBand
        );
        Ok(ema)
    }

    /// Claims one side's fees and interest when the claim leaves at least
    /// half of that side's payout room under Dusk's outflow breaker, so
    /// automated claims never crowd out other exits. A side with nothing
    /// owed, no room, or paused withdrawals is skipped.
    #[inline(never)]
    fn claim(&self, base: bool, slot: u64, signer: &[&[&[u8]]]) -> Result<()> {
        let (yield_account, mint, reserve_vault, agent_account) = if base {
            (
                &self.owner_base_yield_account,
                &self.base_mint,
                &self.base_reserve_vault,
                &self.agent_base_account,
            )
        } else {
            (
                &self.owner_quote_yield_account,
                &self.quote_mint,
                &self.quote_reserve_vault,
                &self.agent_quote_account,
            )
        };
        let side = if base {
            &self.market.base_side
        } else {
            &self.market.quote_side
        };
        // Dusk refuses a harvest that would pay nothing.
        let payable = payable_to_holder(side, yield_account, self.owner_srlp_account.amount)?;
        if payable == 0 || self.market.outflow.withdrawals_paused {
            return Ok(());
        }
        // The breaker meters against the governance cap, as Dusk's own
        // outflow preview reads it.
        let room = self.market.outflow_available(
            slot,
            self.futarchy_authority.outflow_cap_bps,
            OutflowKind::Payout,
        )?[usize::from(!base)];
        let room = room[0].min(room[1]);
        if payable.saturating_mul(2) > u128::from(room) {
            return Ok(());
        }
        dusk::cpi::harvest(
            CpiContext::new_with_signer(
                self.dusk_program.to_account_info(),
                dusk::cpi::accounts::Harvest {
                    market: self.market.to_account_info(),
                    futarchy_authority: self.futarchy_authority.to_account_info(),
                    caller: self.order.to_account_info(),
                    owner: self.owner.to_account_info(),
                    asset_mint: mint.to_account_info(),
                    lp_mint: self.srlp_mint.to_account_info(),
                    owner_lp_account: self.owner_srlp_account.to_account_info(),
                    reserve_vault: reserve_vault.to_account_info(),
                    recipient_asset_account: agent_account.to_account_info(),
                    yield_account: yield_account.to_account_info(),
                    token_program: self.token_program.to_account_info(),
                    token_2022_program: self.token_2022_program.to_account_info(),
                    event_authority: self.dusk_event_authority.to_account_info(),
                    program: self.dusk_program.to_account_info(),
                },
                signer,
            ),
            HarvestArgs {
                token_kind: YieldTokenKind::Srlp,
            },
        )
    }

    /// Pays the executor its share and the protocol its order fee out of one
    /// claimed token.
    #[inline(never)]
    fn pay_shares(&self, base: bool, claimed: u64, signer: &[&[&[u8]]]) -> Result<()> {
        let (mint, agent, executor, treasury) = if base {
            (
                &self.base_mint,
                &self.agent_base_account,
                &self.executor_base_account,
                &self.treasury_base_account,
            )
        } else {
            (
                &self.quote_mint,
                &self.agent_quote_account,
                &self.executor_quote_account,
                &self.treasury_quote_account,
            )
        };
        let keeper = u64::try_from(
            u128::from(claimed) * u128::from(self.order.keeper_fee_bps)
                / u128::from(BPS_DENOMINATOR),
        )
        .map_err(|_| LeverageDelegateError::MathOverflow)?;
        let protocol = crate::instructions::order_protocol_fee(claimed).min(claimed - keeper);
        for (amount, destination) in [(keeper, executor), (protocol, treasury)] {
            if amount > 0 {
                self.move_tokens(
                    mint,
                    agent,
                    &destination.to_account_info(),
                    amount,
                    signer,
                    &[],
                )?;
            }
        }
        Ok(())
    }

    /// Sells the claimed surplus side down to the pool's reserve ratio, then
    /// deposits both tokens and sends the minted srLP to the owner.
    #[inline(never)]
    fn reinvest(
        &mut self,
        price: u128,
        signer: &[&[&[u8]]],
        swap_accounts: &[AccountInfo<'info>],
        hook_accounts: &[AccountInfo<'info>],
    ) -> Result<()> {
        self.agent_base_account.reload()?;
        self.agent_quote_account.reload()?;
        let (base_decimals, quote_decimals) = (self.base_mint.decimals, self.quote_mint.decimals);
        let (base_reserve, quote_reserve, _) =
            market_curve_after_cpi(&self.market.to_account_info())?;
        if let Some((sell_base, amount)) = rebalancing_swap(
            self.agent_base_account.amount,
            self.agent_quote_account.amount,
            base_reserve,
            quote_reserve,
            price,
            base_decimals,
            quote_decimals,
        )? {
            self.swap(sell_base, amount, price, signer, swap_accounts)?;
        }
        self.agent_base_account.reload()?;
        self.agent_quote_account.reload()?;
        let (base, quote) = (
            self.agent_base_account.amount,
            self.agent_quote_account.amount,
        );
        let (base_reserve, quote_reserve, supply) =
            market_curve_after_cpi(&self.market.to_account_info())?;
        let min_srlp = less_bps(
            proportional_srlp(base, quote, base_reserve, quote_reserve, supply),
            self.order.slippage_bps,
        );
        // Too little to mint an srLP atom: it goes to the owner as tokens.
        if min_srlp == 0 {
            return Ok(());
        }
        dusk::cpi::add_liquidity(
            CpiContext::new_with_signer(
                self.dusk_program.to_account_info(),
                dusk::cpi::accounts::AddLiquidity {
                    market: self.market.to_account_info(),
                    futarchy_authority: self.futarchy_authority.to_account_info(),
                    owner: self.order.to_account_info(),
                    base_mint: self.base_mint.to_account_info(),
                    quote_mint: self.quote_mint.to_account_info(),
                    srlp_mint: self.srlp_mint.to_account_info(),
                    base_reserve_vault: self.base_reserve_vault.to_account_info(),
                    quote_reserve_vault: self.quote_reserve_vault.to_account_info(),
                    owner_base_account: self.agent_base_account.to_account_info(),
                    owner_quote_account: self.agent_quote_account.to_account_info(),
                    owner_srlp_account: self.agent_srlp_account.to_account_info(),
                    base_yield_account: self.agent_base_yield_account.to_account_info(),
                    quote_yield_account: self.agent_quote_yield_account.to_account_info(),
                    token_program: self.token_program.to_account_info(),
                    token_2022_program: self.token_2022_program.to_account_info(),
                    system_program: self.system_program.to_account_info(),
                    event_authority: self.dusk_event_authority.to_account_info(),
                    program: self.dusk_program.to_account_info(),
                },
                signer,
            )
            // The swap accounts: the hLP prefix first, then the oracle
            // accounts. With the prefix the deposit settles a vault residual
            // first; without it Dusk refuses the deposit while one is pending.
            .with_remaining_accounts(swap_accounts.to_vec()),
            AddLiquidityArgs {
                base_deposit_amount: base,
                quote_deposit_amount: quote,
                min_srlp_amount: u64::try_from(min_srlp)
                    .map_err(|_| LeverageDelegateError::MathOverflow)?,
            },
        )?;
        self.agent_srlp_account.reload()?;
        let minted = self.agent_srlp_account.amount;
        self.move_tokens(
            &self.srlp_mint,
            &self.agent_srlp_account,
            &self.owner_srlp_account.to_account_info(),
            minted,
            signer,
            hook_accounts,
        )
    }

    /// Swaps the whole other token into the target one.
    #[inline(never)]
    fn convert(
        &mut self,
        to_quote: bool,
        price: u128,
        signer: &[&[&[u8]]],
        swap_accounts: &[AccountInfo<'info>],
    ) -> Result<()> {
        let source = if to_quote {
            &mut self.agent_base_account
        } else {
            &mut self.agent_quote_account
        };
        source.reload()?;
        let amount = source.amount;
        if amount > 0 {
            self.swap(to_quote, amount, price, signer, swap_accounts)?;
        }
        Ok(())
    }

    /// One Dusk swap by the order, which must return at least the input's
    /// value at the risk EMA price less the owner's slippage and Dusk's own
    /// rounding. Dusk rounds a swap against the trader: its fee up to an input
    /// atom, one hLP settlement for each vault (an atom of each token, rounded
    /// up into input atoms), and the output down. An input whose value cannot
    /// cover that is not swapped and goes to the owner, so a few atoms of fees,
    /// or dust sent to the order, never block an execution.
    #[inline(never)]
    fn swap(
        &self,
        sell_base: bool,
        amount: u64,
        price: u128,
        signer: &[&[&[u8]]],
        swap_accounts: &[AccountInfo<'info>],
    ) -> Result<()> {
        let (base_decimals, quote_decimals) = (self.base_mint.decimals, self.quote_mint.decimals);
        let value = |amount: u64| {
            if sell_base {
                quote_value(amount, price, base_decimals, quote_decimals)
            } else {
                base_value(amount, price, base_decimals, quote_decimals)
            }
        };
        // One input atom in output atoms, rounded up: the coarser of the two
        // tokens' atoms.
        let unit = value(1)?
            .checked_add(1)
            .ok_or(LeverageDelegateError::MathOverflow)?;
        let min_out = less_bps(value(amount)?, self.order.slippage_bps)
            .saturating_sub(unit.saturating_mul(SWAP_ROUNDING_UNITS));
        if min_out == 0 {
            return Ok(());
        }
        let (in_mint, out_mint, in_vault, out_vault, in_account, out_account) = if sell_base {
            (
                &self.base_mint,
                &self.quote_mint,
                &self.base_reserve_vault,
                &self.quote_reserve_vault,
                &self.agent_base_account,
                &self.agent_quote_account,
            )
        } else {
            (
                &self.quote_mint,
                &self.base_mint,
                &self.quote_reserve_vault,
                &self.base_reserve_vault,
                &self.agent_quote_account,
                &self.agent_base_account,
            )
        };
        dusk::cpi::swap(
            CpiContext::new_with_signer(
                self.dusk_program.to_account_info(),
                dusk::cpi::accounts::Swap {
                    market: self.market.to_account_info(),
                    futarchy_authority: self.futarchy_authority.to_account_info(),
                    trader: self.order.to_account_info(),
                    asset_in_mint: in_mint.to_account_info(),
                    asset_out_mint: out_mint.to_account_info(),
                    reserve_in_vault: in_vault.to_account_info(),
                    reserve_out_vault: out_vault.to_account_info(),
                    trader_asset_in_account: in_account.to_account_info(),
                    trader_asset_out_account: out_account.to_account_info(),
                    instructions_sysvar: self.instructions_sysvar.to_account_info(),
                    token_program: self.token_program.to_account_info(),
                    token_2022_program: self.token_2022_program.to_account_info(),
                    event_authority: self.dusk_event_authority.to_account_info(),
                    program: self.dusk_program.to_account_info(),
                },
                signer,
            )
            .with_remaining_accounts(swap_accounts.to_vec()),
            SwapArgs {
                exact_asset_in: amount,
                min_asset_out: u64::try_from(min_out)
                    .map_err(|_| LeverageDelegateError::MathOverflow)?,
            },
        )
    }

    /// Sends what the order still holds of base and quote to the owner, so
    /// its accounts are empty between executions.
    #[inline(never)]
    fn sweep(&mut self, signer: &[&[&[u8]]]) -> Result<()> {
        self.agent_base_account.reload()?;
        self.agent_quote_account.reload()?;
        for base in [true, false] {
            let (mint, agent, owner) = if base {
                (
                    &self.base_mint,
                    &self.agent_base_account,
                    &self.owner_base_account,
                )
            } else {
                (
                    &self.quote_mint,
                    &self.agent_quote_account,
                    &self.owner_quote_account,
                )
            };
            if agent.amount > 0 {
                self.move_tokens(
                    mint,
                    agent,
                    &owner.to_account_info(),
                    agent.amount,
                    signer,
                    &[],
                )?;
            }
        }
        Ok(())
    }

    fn move_tokens(
        &self,
        mint: &InterfaceAccount<'info, Mint>,
        from: &InterfaceAccount<'info, TokenAccount>,
        to: &AccountInfo<'info>,
        amount: u64,
        signer: &[&[&[u8]]],
        hook_accounts: &[AccountInfo<'info>],
    ) -> Result<()> {
        transfer_checked(
            token_program_for_mint(
                &mint.to_account_info(),
                &self.token_program.to_account_info(),
                &self.token_2022_program.to_account_info(),
            ),
            from.to_account_info(),
            mint.to_account_info(),
            to.clone(),
            self.order.to_account_info(),
            amount,
            mint.decimals,
            signer,
            hook_accounts,
        )
    }
}
