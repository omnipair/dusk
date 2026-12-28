use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable::UpgradeableLoaderState;
use bincode::Options;

use crate::{
    account::get_size_with_discriminator,
    constants::{FUTARCHY_AUTHORITY_SEED_PREFIX, MAX_REFERRAL_INTEREST_SHARE_BPS},
    errors::ErrorCode,
    state::FutarchyAuthority,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitFutarchyAuthorityArgs {
    pub authority: Pubkey,
    /// None uses DEFAULT_PROTOCOL_REVENUE_SHARE_BPS; Some(0) explicitly disables the share.
    pub swap_bps: Option<u16>,
    /// Global additive interest markup. None uses the protocol default; Some(0) disables markup.
    pub interest_bps: Option<u16>,
    pub max_referral_interest_share_bps: u16,
    /// Also the fee auction lane's treasury.
    pub futarchy_treasury: Pubkey,
    /// Also the buyback auction lane's treasury.
    pub buybacks_vault: Pubkey,
    pub team_treasury: Pubkey,
    pub staking_vault: Pubkey,
    pub fee_auction_accepted_mint: Pubkey,
    pub buyback_auction_accepted_mint: Pubkey,
}

#[derive(Accounts)]
pub struct InitFutarchyAuthority<'info> {
    #[account(mut)]
    pub deployer: Signer<'info>,

    #[account(
        init,
        payer = deployer,
        space = get_size_with_discriminator::<FutarchyAuthority>(),
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    /// CHECK: PDA derivation is enforced by seeds and owner is validated below.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = anchor_lang::solana_program::bpf_loader_upgradeable::ID
    )]
    pub program_data: AccountInfo<'info>,

    pub system_program: Program<'info, System>,
}

impl<'info> InitFutarchyAuthority<'info> {
    pub fn handle_init(ctx: Context<Self>, args: InitFutarchyAuthorityArgs) -> Result<()> {
        let InitFutarchyAuthority {
            deployer,
            futarchy_authority,
            program_data,
            ..
        } = ctx.accounts;

        // Validate the deployer against the program's upgrade authority.
        require_keys_eq!(
            *program_data.owner,
            anchor_lang::solana_program::bpf_loader_upgradeable::ID,
            ErrorCode::InvalidDeployer
        );

        let data = program_data.try_borrow_data()?;
        let loader_state: UpgradeableLoaderState = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .deserialize(&data)
            .map_err(|_| ErrorCode::InvalidDeployer)?;

        let upgrade_authority = match loader_state {
            UpgradeableLoaderState::ProgramData {
                upgrade_authority_address,
                ..
            } => upgrade_authority_address.ok_or(ErrorCode::InvalidDeployer)?,
            _ => return Err(ErrorCode::InvalidDeployer.into()),
        };
        require_keys_eq!(deployer.key(), upgrade_authority, ErrorCode::InvalidDeployer);

        require_gte!(
            MAX_REFERRAL_INTEREST_SHARE_BPS,
            args.max_referral_interest_share_bps,
            ErrorCode::InvalidReferralInterestShareBps
        );

        let authority = FutarchyAuthority::initialize(
            args.authority,
            args.swap_bps,
            args.interest_bps,
            args.max_referral_interest_share_bps,
            args.futarchy_treasury,
            args.buybacks_vault,
            args.team_treasury,
            args.staking_vault,
            args.fee_auction_accepted_mint,
            args.buyback_auction_accepted_mint,
            ctx.bumps.futarchy_authority,
            // The verified deployer is the first guardian; the futarchy
            // authority replaces the list with configure_outflow_breaker.
            deployer.key(),
        )?;
        futarchy_authority.set_inner(authority);

        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct UpdateFutarchyAuthorityArgs {
    pub new_authority: Pubkey,
}

#[derive(Accounts)]
pub struct UpdateFutarchyAuthority<'info> {
    #[account(
        mut,
        address = futarchy_authority.authority @ ErrorCode::InvalidFutarchyAuthority
    )]
    pub authority_signer: Signer<'info>,

    /// The incoming authority co-signs the handover, proving the key is
    /// controlled. A mistyped or default key can never sign, so a single
    /// bad update cannot strand governance.
    pub new_authority_signer: Signer<'info>,

    #[account(
        mut,
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

impl<'info> UpdateFutarchyAuthority<'info> {
    pub fn handle_update(ctx: Context<Self>, args: UpdateFutarchyAuthorityArgs) -> Result<()> {
        require_keys_eq!(
            args.new_authority,
            ctx.accounts.new_authority_signer.key(),
            ErrorCode::InvalidFutarchyAuthority
        );
        require_keys_neq!(
            args.new_authority,
            Pubkey::default(),
            ErrorCode::InvalidFutarchyAuthority
        );
        let futarchy_authority = &mut ctx.accounts.futarchy_authority;
        futarchy_authority.authority = args.new_authority;

        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct SetGlobalReduceOnlyArgs {
    pub reduce_only: bool,
}

#[derive(Accounts)]
pub struct SetGlobalReduceOnly<'info> {
    /// A guardian (may only switch it on) or the futarchy authority.
    pub authority_signer: Signer<'info>,

    #[account(
        mut,
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

impl<'info> SetGlobalReduceOnly<'info> {
    pub fn handle_set_global_reduce_only(ctx: Context<Self>, args: SetGlobalReduceOnlyArgs) -> Result<()> {
        let futarchy_authority = &mut ctx.accounts.futarchy_authority;
        let is_authority = crate::instructions::guard_role(ctx.accounts.authority_signer.key(), futarchy_authority)
            .ok_or(ErrorCode::InvalidGuardian)?;
        futarchy_authority.global_reduce_only = crate::instructions::guarded_flag(
            futarchy_authority.global_reduce_only,
            Some(args.reduce_only),
            is_authority,
        );
        msg!(
            "Global reduce-only mode set to: {}",
            futarchy_authority.global_reduce_only
        );

        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct ConfigureOutflowBreakerArgs {
    /// The whole guardian list: 1 to `MAX_GUARDIANS` distinct keys.
    pub guardians: Vec<Pubkey>,
    /// Optional emergency ceiling on burst and daily refill. Zero clears it.
    pub outflow_cap_bps: u16,
}

/// Futarchy replaces the guardian list and sets or clears the emergency
/// ceiling. Markets mirror it at their next interest accrual.
#[derive(Accounts)]
pub struct ConfigureOutflowBreaker<'info> {
    #[account(address = futarchy_authority.authority @ ErrorCode::InvalidFutarchyAuthority)]
    pub authority_signer: Signer<'info>,

    #[account(
        mut,
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,
}

impl ConfigureOutflowBreaker<'_> {
    pub fn handle(ctx: Context<Self>, args: ConfigureOutflowBreakerArgs) -> Result<()> {
        let futarchy_authority = &mut ctx.accounts.futarchy_authority;
        futarchy_authority.guardians = FutarchyAuthority::guardian_slots(&args.guardians)?;
        futarchy_authority.outflow_cap_bps = args.outflow_cap_bps;
        futarchy_authority.validate()?;
        msg!(
            "Outflow breaker: {} guardians, daily share {} bps",
            args.guardians.len(),
            args.outflow_cap_bps
        );
        Ok(())
    }
}
