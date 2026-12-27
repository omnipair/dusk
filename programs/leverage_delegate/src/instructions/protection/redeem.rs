use super::*;

impl<'info> ExecuteProtectionOrder<'info> {
    #[inline(never)]
    pub(super) fn redeem_lp(
        &self,
        lp_amount: u64,
        payment_asset: MarketAsset,
        min_payment_out: u64,
        signer: &[&[&[u8]]],
        remaining: &[AccountInfo<'info>],
    ) -> Result<()> {
        if self.lp_mint.key() == self.market.srlp_mint {
            // The remaining accounts pass through whole: with the hLP prefix
            // first (the SDK passes it) the exit settles a vault residual
            // before it pays; without it Dusk refuses the exit while one is
            // pending, until a swap.
            dusk::cpi::remove_liquidity(
                CpiContext::new_with_signer(
                    self.dusk_program.to_account_info(),
                    dusk::cpi::accounts::RemoveLiquidity {
                        market: self.market.to_account_info(),
                        futarchy_authority: self.futarchy_authority.to_account_info(),
                        owner: self.order.to_account_info(),
                        base_mint: self.base_mint.to_account_info(),
                        quote_mint: self.quote_mint.to_account_info(),
                        srlp_mint: self.srlp_mint.to_account_info(),
                        base_reserve_vault: self.base_reserve_vault.to_account_info(),
                        quote_reserve_vault: self.quote_reserve_vault.to_account_info(),
                        owner_base_account: self.custody_base_account.to_account_info(),
                        owner_quote_account: self.custody_quote_account.to_account_info(),
                        owner_srlp_account: self.custody_lp_account.to_account_info(),
                        base_yield_account: self.base_yield_account.to_account_info(),
                        quote_yield_account: self.quote_yield_account.to_account_info(),
                        token_program: self.token_program.to_account_info(),
                        token_2022_program: self.token_2022_program.to_account_info(),
                        event_authority: self.dusk_event_authority.to_account_info(),
                        program: self.dusk_program.to_account_info(),
                    },
                    signer,
                )
                .with_remaining_accounts(remaining.to_vec()),
                dusk::instructions::RemoveLiquidityArgs {
                    srlp_amount: lp_amount,
                    min_base_amount_out: if payment_asset == MarketAsset::Base {
                        min_payment_out
                    } else {
                        0
                    },
                    min_quote_amount_out: if payment_asset == MarketAsset::Quote {
                        min_payment_out
                    } else {
                        0
                    },
                },
            )
        } else {
            require!(
                self.market.asset_for_hlp_mint(self.lp_mint.key())? == payment_asset,
                LeverageDelegateError::InvalidOrder
            );
            // The exit takes both vaults' srLP accounts first, which the
            // executor must pass (the SDK does): with them it settles the
            // vaults' funding before it pays, as a swap does, so it never sells
            // on the curve for that funding at the sponsor's cost.
            let prefix = [
                self.market.srlp_mint,
                self.market.base_hlp_vault.srlp_vault,
                self.market.quote_hlp_vault.srlp_vault,
            ];
            require!(
                remaining.len() >= prefix.len()
                    && remaining
                        .iter()
                        .zip(prefix)
                        .all(|(account, key)| *account.key == key),
                LeverageDelegateError::HlpSettlementAccountsRequired
            );
            let accounts = dusk::cpi::accounts::WithdrawSingleSided {
                market: self.market.to_account_info(),
                futarchy_authority: self.futarchy_authority.to_account_info(),
                owner: self.order.to_account_info(),
                base_mint: self.base_mint.to_account_info(),
                quote_mint: self.quote_mint.to_account_info(),
                srlp_mint: self.srlp_mint.to_account_info(),
                target_hlp_mint: self.lp_mint.to_account_info(),
                base_reserve_vault: self.base_reserve_vault.to_account_info(),
                quote_reserve_vault: self.quote_reserve_vault.to_account_info(),
                owner_target_account: if payment_asset == MarketAsset::Base {
                    self.custody_base_account.to_account_info()
                } else {
                    self.custody_quote_account.to_account_info()
                },
                owner_hlp_account: self.custody_lp_account.to_account_info(),
                hlp_srlp_account: self
                    .hlp_srlp_account
                    .as_ref()
                    .ok_or(LeverageDelegateError::InvalidOrder)?
                    .to_account_info(),
                base_yield_account: self.base_yield_account.to_account_info(),
                quote_yield_account: self.quote_yield_account.to_account_info(),
                token_program: self.token_program.to_account_info(),
                token_2022_program: self.token_2022_program.to_account_info(),
                event_authority: self.dusk_event_authority.to_account_info(),
                program: self.dusk_program.to_account_info(),
            };
            // Keep one exact-sized CPI buffer. Anchor's generated adapter builds
            // a temporary Vec per fixed account, which exhausts composite routes.
            let fixed = [
                accounts.market.clone(),
                accounts.futarchy_authority.clone(),
                accounts.owner.clone(),
                accounts.base_mint.clone(),
                accounts.quote_mint.clone(),
                accounts.srlp_mint.clone(),
                accounts.target_hlp_mint.clone(),
                accounts.base_reserve_vault.clone(),
                accounts.quote_reserve_vault.clone(),
                accounts.owner_target_account.clone(),
                accounts.owner_hlp_account.clone(),
                accounts.hlp_srlp_account.clone(),
                accounts.base_yield_account.clone(),
                accounts.quote_yield_account.clone(),
                accounts.token_program.clone(),
                accounts.token_2022_program.clone(),
                accounts.event_authority.clone(),
                accounts.program.clone(),
            ];
            invoke_dusk_with_remaining(
                &fixed,
                accounts.to_account_metas(None),
                remaining,
                dusk::instruction::WithdrawSingleSided {
                    args: dusk::instructions::WithdrawSingleSidedArgs {
                        hlp_amount: lp_amount,
                        min_target_amount_out: min_payment_out,
                    },
                }
                .data(),
                signer,
            )
        }
    }
}
