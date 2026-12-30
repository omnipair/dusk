use crate::{
    account::get_size_with_discriminator,
    errors::ErrorCode,
    instructions::market::{junior_lp_metadata, read_lp_metadata},
    state::{JuniorCohort, Market},
};
use anchor_lang::prelude::*;
use anchor_spl::metadata::Metadata;
use anchor_spl::token_interface::{Mint, Token2022};

#[event]
pub struct JuniorCohortInitialized {
    pub market: Pubkey,
    pub mint: Pubkey,
    pub generation: u64,
    pub previous_mint: Pubkey,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitializeJuniorArgs {
    pub generation: u64,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(args: InitializeJuniorArgs)]
pub struct InitializeJunior<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(seeds = [crate::constants::FUTARCHY_AUTHORITY_SEED_PREFIX], bump = futarchy_authority.bump)]
    pub futarchy_authority: Box<Account<'info, crate::state::FutarchyAuthority>>,
    #[account(init, payer = payer, seeds = [b"junior_mint", market.key().as_ref(), &args.generation.to_le_bytes()], bump,
        mint::decimals = market.base_side.asset_decimals, mint::authority = market,
        mint::token_program = token_2022_program, extensions::transfer_hook::program_id = crate::ID)]
    pub junior_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(init, payer = payer, space = get_size_with_discriminator::<JuniorCohort>(),
        seeds = [b"junior_cohort", market.key().as_ref(), junior_mint.key().as_ref()], bump)]
    pub cohort: Box<Account<'info, JuniorCohort>>,
    #[account(mut)]
    pub previous_cohort: Option<Box<Account<'info, JuniorCohort>>>,
    /// CHECK: The metadata program validates the canonical mint metadata PDA.
    #[account(mut)]
    pub token_metadata: UncheckedAccount<'info>,
    /// CHECK: The srLP mint's canonical Metaplex metadata, verified when read.
    /// Junior receipt metadata is derived from it, never from the caller.
    pub srlp_token_metadata: UncheckedAccount<'info>,
    /// CHECK: Fixed instructions sysvar, validated by the metadata program.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub sysvar_instructions: UncheckedAccount<'info>,
    pub token_metadata_program: Program<'info, Metadata>,
    pub token_2022_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
}

impl<'info> InitializeJunior<'info> {
    pub fn handle_initialize(ctx: Context<'_, '_, '_, 'info, Self>, args: InitializeJuniorArgs) -> Result<()> {
        let metadata = junior_lp_metadata(read_lp_metadata(
            &ctx.accounts.srlp_token_metadata.to_account_info(),
            ctx.accounts.market.srlp_mint,
        )?)?;
        let market = &mut ctx.accounts.market;
        market.assert_current_version()?;
        let previous_mint = market.junior_mint;
        if market.junior_mint != Pubkey::default() {
            // A wiped or hollow generation is archived.
            let slot = Clock::get()?.slot;
            // Close the elapsed interval with its accounting event, as every
            // other accrual path does.
            crate::instructions::accounting::accrue_market_interest(
                market,
                slot,
                ctx.accounts.event_authority.to_account_info(),
                &ctx.accounts.futarchy_authority,
            )?;
            // Authenticate the pre-redemption curve before changing its reserves and supply.
            if market.tranches.junior_reserve_shares > 0 && !market.curve_wiped() {
                market.bind_current_oracle(ctx.remaining_accounts)?;
            }
            // With the hLP prefix, a pending vault residual settles before the
            // redemption and after it, as around an srLP exit; without it the
            // redemption waits while one is pending.
            let layout =
                crate::instructions::accounts::HlpSwapAccountLayout::exit_prefix(market, ctx.remaining_accounts)?;
            let rebuild = |market: &mut Account<'info, Market>| -> Result<()> {
                if let Some(rebuild) = market.rebuild_for_share_move(layout.is_some())? {
                    crate::instructions::leverage::settlement::apply_hlp_rebuild(
                        market,
                        &ctx.accounts.token_2022_program,
                        ctx.remaining_accounts,
                        layout,
                        rebuild,
                        None,
                        ctx.accounts.event_authority.to_account_info(),
                    )?;
                }
                Ok(())
            };
            rebuild(market)?;
            if market.settle_junior_archive_residual_with(Some((slot, ctx.remaining_accounts)), layout.is_some())? > 0 {
                rebuild(market)?;
                market.finalize_amm_transition_and_observe_risk(slot)?;
            }
            let old = ctx
                .accounts
                .previous_cohort
                .as_mut()
                .ok_or(ErrorCode::InvalidArgument)?;
            require_keys_eq!(old.market, market.key(), ErrorCode::InvalidMarket);
            require_keys_eq!(old.mint, market.junior_mint, ErrorCode::InvalidLpMintKey);
            require!(!old.retired, ErrorCode::InvalidArgument);
            require_eq!(old.generation, market.tranches.generation, ErrorCode::InvalidArgument);
            let expected = Pubkey::find_program_address(
                &[b"junior_cohort", market.key().as_ref(), market.junior_mint.as_ref()],
                &crate::ID,
            )
            .0;
            require_keys_eq!(old.key(), expected, ErrorCode::InvalidArgument);
            market.checkpoint_junior_seed()?;
            old.final_income = [market.base_side.fees.junior, market.quote_side.fees.junior];
            old.retired = true;
            market.tranches.retire_wiped_generation()?;
            // Active reconciliation tracks only receipts of the replacement mint.
            // Retired receipt owners keep their original mint and harvest
            // credited interest from the frozen final indexes.

            let income_share_bps = market.tranche_policy.junior_income_share_bps;
            for asset in [crate::state::MarketAsset::Base, crate::state::MarketAsset::Quote] {
                let side = market.side_mut(asset);
                side.fees.junior = side.fees.junior.successor(income_share_bps);
            }
            market.synchronize_tranche_income();
        } else {
            require!(ctx.accounts.previous_cohort.is_none(), ErrorCode::InvalidArgument);
            let income_share_bps = market.tranche_policy.junior_income_share_bps;
            market.base_side.fees.junior.income_share_bps = income_share_bps;
            market.quote_side.fees.junior.income_share_bps = income_share_bps;
        }
        require_eq!(args.generation, market.tranches.generation, ErrorCode::InvalidArgument);
        market.junior_mint = ctx.accounts.junior_mint.key();
        let cohort = &mut ctx.accounts.cohort;
        cohort.market = market.key();
        cohort.mint = market.junior_mint;
        cohort.generation = args.generation;
        cohort.bump = ctx.bumps.cohort;
        crate::instructions::market::create_lp_metadata(
            market,
            &ctx.accounts.payer,
            &ctx.accounts.junior_mint,
            &ctx.accounts.token_metadata,
            &ctx.accounts.system_program,
            &ctx.accounts.sysvar_instructions,
            &ctx.accounts.token_2022_program,
            &ctx.accounts.token_metadata_program,
            metadata,
        )?;
        emit_cpi!(JuniorCohortInitialized {
            market: market.key(),
            mint: market.junior_mint,
            generation: args.generation,
            previous_mint,
        });
        Ok(())
    }
}
