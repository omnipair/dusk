use anchor_lang::prelude::*;
use anchor_spl::{
    metadata::{mpl_token_metadata::ID as MPL_TOKEN_METADATA_PROGRAM_ID, Metadata},
    token_interface::{Mint, Token2022},
};

use crate::{
    constants::{HLP_COHORT_SEED_PREFIX, METADATA_SEED_PREFIX},
    errors::ErrorCode,
    events::HlpCohortRotated,
    instructions::{
        accounts::{derive_hlp_srlp_vault_address, validate_lp_mint},
        market::{create_lp_metadata, read_lp_metadata, require_vanity_suffix},
    },
    state::{HlpCohort, Market, MarketAsset},
};

use super::reconcile_live_hlp_supply;

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct RotateHlpCohortArgs {
    pub target_asset: u8,
}

#[event_cpi]
#[derive(Accounts)]
#[instruction(args: RotateHlpCohortArgs)]
pub struct RotateHlpCohort<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    pub old_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    /// CHECK: The retiring mint's canonical Metaplex metadata, verified when read.
    /// The replacement receipt copies its name, symbol and URI.
    pub old_token_metadata: UncheckedAccount<'info>,
    #[account(mut)]
    pub new_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        mut,
        seeds = [HLP_COHORT_SEED_PREFIX, market.key().as_ref(), old_hlp_mint.key().as_ref()],
        bump = old_cohort.bump
    )]
    pub old_cohort: Box<Account<'info, HlpCohort>>,
    /// CHECK: The new mint's cohort record. It must not exist: every hLP mint
    /// this market has ever used (current or retired) has one, so an empty
    /// record proves the mint is new to the market's receipt domain.
    #[account(
        seeds = [HLP_COHORT_SEED_PREFIX, market.key().as_ref(), new_hlp_mint.key().as_ref()],
        bump,
        constraint = new_cohort.data_is_empty() @ ErrorCode::InvalidLpMintKey
    )]
    pub new_cohort: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [METADATA_SEED_PREFIX, MPL_TOKEN_METADATA_PROGRAM_ID.as_ref(), new_hlp_mint.key().as_ref()],
        seeds::program = MPL_TOKEN_METADATA_PROGRAM_ID,
        bump
    )]
    /// CHECK: Canonical Metaplex metadata PDA for the new hLP mint.
    pub new_token_metadata: UncheckedAccount<'info>,
    /// CHECK: The Metaplex CPI validates this canonical sysvar account.
    #[account(address = anchor_lang::solana_program::sysvar::instructions::ID)]
    pub sysvar_instructions: UncheckedAccount<'info>,
    pub token_2022_program: Program<'info, Token2022>,
    pub token_metadata_program: Program<'info, Metadata>,
    pub system_program: Program<'info, System>,
}

impl<'info> RotateHlpCohort<'info> {
    pub fn handle_rotate(ctx: Context<Self>, args: RotateHlpCohortArgs) -> Result<()> {
        let target_asset = MarketAsset::try_from_code(args.target_asset)?;
        let market = &mut ctx.accounts.market;
        market.assert_current_version()?;
        let market_key = market.key();
        let old_mint = ctx.accounts.old_hlp_mint.key();
        let new_mint = ctx.accounts.new_hlp_mint.key();
        require_keys_eq!(
            market.side(target_asset).hlp_mint,
            old_mint,
            ErrorCode::InvalidLpMintKey
        );
        require_keys_neq!(new_mint, old_mint, ErrorCode::InvalidLpMintKey);
        // Keep receipt domains disjoint from the junior mint too; retired hLP
        // mints are excluded by the empty `new_cohort` record.
        require_keys_neq!(new_mint, market.junior_mint, ErrorCode::InvalidLpMintKey);
        market.asset_for_hlp_mint(old_mint)?;
        ctx.accounts
            .old_cohort
            .assert_identity(market_key, old_mint, target_asset)?;
        require!(!ctx.accounts.old_cohort.retired, ErrorCode::InvalidArgument);
        require_eq!(ctx.accounts.new_hlp_mint.supply, 0, ErrorCode::NonZeroSupply);
        let decimals = market.side(target_asset).asset_decimals;
        validate_lp_mint(&ctx.accounts.new_hlp_mint, market_key, decimals)?;
        require_vanity_suffix(&ctx.accounts.new_hlp_mint, "hLP")?;
        // A permissionless rotation must not carry caller-written branding.
        // Embedded Token-2022 metadata shows ahead of the Metaplex record, so
        // a replacement mint may carry only the transfer hook.
        {
            let mint_info = ctx.accounts.new_hlp_mint.to_account_info();
            let mint_data = mint_info.try_borrow_data()?;
            let mint_state =
                spl_token_2022::extension::StateWithExtensions::<spl_token_2022::state::Mint>::unpack(&mint_data)?;
            use spl_token_2022::extension::BaseStateWithExtensions;
            require!(
                mint_state
                    .get_extension_types()?
                    .iter()
                    .all(|extension| *extension == spl_token_2022::extension::ExtensionType::TransferHook),
                ErrorCode::InvalidLpMintKey
            );
        }
        let metadata = read_lp_metadata(&ctx.accounts.old_token_metadata.to_account_info(), old_mint)?;
        match target_asset {
            MarketAsset::Base => Market::validate_mint_domain(
                market.base_side.asset_mint,
                market.quote_side.asset_mint,
                market.srlp_mint,
                new_mint,
                market.quote_side.hlp_mint,
            )?,
            MarketAsset::Quote => Market::validate_mint_domain(
                market.base_side.asset_mint,
                market.quote_side.asset_mint,
                market.srlp_mint,
                market.base_side.hlp_mint,
                new_mint,
            )?,
        }
        // Reconciling a complete direct burn of a terminal cohort zeroes its
        // stored supply, so read the supply on record first.
        let recorded_supply = match target_asset {
            MarketAsset::Base => market.base_hlp_vault.hlp_supply,
            MarketAsset::Quote => market.quote_hlp_vault.hlp_supply,
        };
        reconcile_live_hlp_supply(market, target_asset, ctx.accounts.old_hlp_mint.supply, false)?;
        let new_srlp_vault = derive_hlp_srlp_vault_address(market_key, new_mint, market.srlp_mint).0;
        let retired_vault = market.retire_hlp_cohort(target_asset, recorded_supply, new_srlp_vault)?;
        market.side_mut(target_asset).hlp_mint = new_mint;
        ctx.accounts.old_cohort.final_vault = retired_vault;
        ctx.accounts.old_cohort.retired = true;

        create_lp_metadata(
            market,
            &ctx.accounts.payer,
            &ctx.accounts.new_hlp_mint,
            &ctx.accounts.new_token_metadata,
            &ctx.accounts.system_program,
            &ctx.accounts.sysvar_instructions,
            &ctx.accounts.token_2022_program,
            &ctx.accounts.token_metadata_program,
            metadata,
        )?;
        emit_cpi!(HlpCohortRotated {
            market: market_key,
            target_asset: args.target_asset,
            retired_mint: old_mint,
            new_mint,
            retired_supply: retired_vault.hlp_supply,
        });
        Ok(())
    }
}
