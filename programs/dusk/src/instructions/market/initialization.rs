use anchor_lang::{
    prelude::*,
    solana_program::{program::invoke, system_instruction, sysvar::instructions as sysvar_instructions},
};
use anchor_spl::{
    metadata::{
        mpl_token_metadata::{
            instructions::{CreateV1Cpi, CreateV1CpiAccounts, CreateV1InstructionArgs},
            types::TokenStandard,
            ID as MPL_TOKEN_METADATA_PROGRAM_ID,
        },
        Metadata,
    },
    token::{spl_token, Token, TokenAccount},
    token_interface::{Mint, Token2022},
};

use crate::{
    account::get_size_with_discriminator,
    constants::*,
    errors::ErrorCode,
    events::{MarketCreated, MarketEventMetadata},
    generate_market_seeds,
    state::{FutarchyAuthority, Market, MarketConfig, MarketSide, OraclePolicy},
    token::create_token_account,
};

use crate::instructions::accounts::{
    derive_hlp_srlp_vault_address, require_supported_asset_mint, token_program_for_mint, validate_lp_mint,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitializeMarketArgs {
    /// First in the wire payload so account validation reads only the PDA seed.
    pub params_hash: [u8; 32],
    pub config: MarketConfig,
    /// Operator share of base interest; protocol markup is global and additive.
    pub operator_interest_share_bps: u16,
    /// Initial oracle policy, installed atomically with the market. None uses
    /// native pricing. First liquidity authenticates a current report when
    /// the selected weight is positive. Oracle sources/policy are creation-only.
    pub oracle: Option<OraclePolicy>,
    /// Optional final bootstrap price imported by a permissionless launch
    /// adapter. Zero binds the reference to the first fully-backed seed.
    pub bootstrap_price_e18: u128,
    /// Number of price-fee periods already completed before graduation.
    pub launch_fee_progress_offset: u16,
    /// Metadata for the three LP mints, created atomically with the market.
    pub srlp_metadata: InitializeLpMetadataArgs,
    pub base_hlp_metadata: InitializeLpMetadataArgs,
    pub quote_hlp_metadata: InitializeLpMetadataArgs,
}

impl InitializeMarketArgs {
    /// The market-address seed for these arguments from this creator:
    /// SHA-256 over a domain tag, the creator (who becomes operator and
    /// initial liquidity authority) and the Borsh encoding of every economic
    /// creation argument. LP metadata is cosmetic and excluded. Binding the
    /// creator and configuration stops a third party from creating a market
    /// at the address another creator prepared mints for.
    pub fn params_hash_for(&self, creator: &Pubkey) -> Result<[u8; 32]> {
        let config = self.config.try_to_vec().map_err(|_| ErrorCode::InvalidParamsHash)?;
        let oracle = self.oracle.try_to_vec().map_err(|_| ErrorCode::InvalidParamsHash)?;
        Ok(anchor_lang::solana_program::hash::hashv(&[
            MARKET_PARAMS_HASH_DOMAIN,
            creator.as_ref(),
            &config,
            &self.operator_interest_share_bps.to_le_bytes(),
            &oracle,
            &self.bootstrap_price_e18.to_le_bytes(),
            &self.launch_fee_progress_offset.to_le_bytes(),
        ])
        .to_bytes())
    }
}

// Decode only the fixed-size seed prefix in account validation. Keep the same
// `args.params_hash` path as the public payload so IDL PDA resolution works.
#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitializeMarketSeed {
    pub params_hash: [u8; 32],
}

#[event_cpi]
#[derive(Accounts)]
// Account validation needs only the seed prefix, not metadata or oracle data.
#[instruction(args: InitializeMarketSeed)]
pub struct InitializeMarket<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    pub base_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        constraint = quote_mint.key() != base_mint.key() @ ErrorCode::InvalidMint
    )]
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        constraint = srlp_mint.key() != base_mint.key() @ ErrorCode::InvalidLpMintKey,
        constraint = srlp_mint.key() != quote_mint.key() @ ErrorCode::InvalidLpMintKey,
    )]
    #[account(mut)]
    pub srlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        constraint = base_hlp_mint.key() != base_mint.key() @ ErrorCode::InvalidLpMintKey,
        constraint = base_hlp_mint.key() != quote_mint.key() @ ErrorCode::InvalidLpMintKey,
        constraint = base_hlp_mint.key() != srlp_mint.key() @ ErrorCode::InvalidLpMintKey,
    )]
    #[account(mut)]
    pub base_hlp_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        constraint = quote_hlp_mint.key() != base_mint.key() @ ErrorCode::InvalidLpMintKey,
        constraint = quote_hlp_mint.key() != quote_mint.key() @ ErrorCode::InvalidLpMintKey,
        constraint = quote_hlp_mint.key() != srlp_mint.key() @ ErrorCode::InvalidLpMintKey,
        constraint = quote_hlp_mint.key() != base_hlp_mint.key() @ ErrorCode::InvalidLpMintKey,
    )]
    #[account(mut)]
    pub quote_hlp_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        mut,
        seeds = [METADATA_SEED_PREFIX, MPL_TOKEN_METADATA_PROGRAM_ID.as_ref(), srlp_mint.key().as_ref()],
        seeds::program = MPL_TOKEN_METADATA_PROGRAM_ID,
        bump
    )]
    /// CHECK: Metaplex metadata PDA for the srLP mint.
    pub srlp_token_metadata: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [METADATA_SEED_PREFIX, MPL_TOKEN_METADATA_PROGRAM_ID.as_ref(), base_hlp_mint.key().as_ref()],
        seeds::program = MPL_TOKEN_METADATA_PROGRAM_ID,
        bump
    )]
    /// CHECK: Metaplex metadata PDA for the base hLP mint.
    pub base_hlp_token_metadata: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [METADATA_SEED_PREFIX, MPL_TOKEN_METADATA_PROGRAM_ID.as_ref(), quote_hlp_mint.key().as_ref()],
        seeds::program = MPL_TOKEN_METADATA_PROGRAM_ID,
        bump
    )]
    /// CHECK: Metaplex metadata PDA for the quote hLP mint.
    pub quote_hlp_token_metadata: UncheckedAccount<'info>,

    #[account(
        init,
        payer = payer,
        space = get_size_with_discriminator::<Market>(),
        seeds = [
            MARKET_V2_SEED_PREFIX,
            base_mint.key().as_ref(),
            quote_mint.key().as_ref(),
            args.params_hash.as_ref(),
        ],
        bump
    )]
    pub market: Box<Account<'info, Market>>,

    #[account(
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    /// CHECK: Reserve vault PDA for the base asset.
    #[account(
        mut,
        seeds = [
            MARKET_RESERVE_VAULT_SEED_PREFIX,
            market.key().as_ref(),
            base_mint.key().as_ref(),
        ],
        bump
    )]
    pub base_reserve_vault: UncheckedAccount<'info>,
    /// CHECK: Reserve vault PDA for the quote asset.
    #[account(
        mut,
        seeds = [
            MARKET_RESERVE_VAULT_SEED_PREFIX,
            market.key().as_ref(),
            quote_mint.key().as_ref(),
        ],
        bump
    )]
    pub quote_reserve_vault: UncheckedAccount<'info>,
    /// CHECK: Collateral vault PDA for the base asset.
    #[account(
        mut,
        seeds = [
            MARKET_COLLATERAL_VAULT_SEED_PREFIX,
            market.key().as_ref(),
            base_mint.key().as_ref(),
        ],
        bump
    )]
    pub base_collateral_vault: UncheckedAccount<'info>,
    /// CHECK: Collateral vault PDA for the quote asset.
    #[account(
        mut,
        seeds = [
            MARKET_COLLATERAL_VAULT_SEED_PREFIX,
            market.key().as_ref(),
            quote_mint.key().as_ref(),
        ],
        bump
    )]
    pub quote_collateral_vault: UncheckedAccount<'info>,

    /// CHECK: Validated against futarchy_authority.recipients.team_treasury.
    #[account(address = futarchy_authority.recipients.team_treasury @ ErrorCode::InvalidRecipient)]
    pub team_treasury: AccountInfo<'info>,

    #[account(
        mut,
        constraint = team_treasury_wsol_account.mint == spl_token::native_mint::id(),
        constraint = team_treasury_wsol_account.owner == futarchy_authority.recipients.team_treasury @ ErrorCode::InvalidRecipient,
        constraint = *team_treasury_wsol_account.to_account_info().owner == token_program.key() @ ErrorCode::InvalidTokenProgram,
    )]
    pub team_treasury_wsol_account: Box<Account<'info, TokenAccount>>,

    pub system_program: Program<'info, System>,
    pub token_program: Program<'info, Token>,
    pub token_2022_program: Program<'info, Token2022>,
    #[account(address = sysvar_instructions::ID)]
    /// CHECK: Required by Metaplex CreateV1.
    pub sysvar_instructions: UncheckedAccount<'info>,
    pub token_metadata_program: Program<'info, Metadata>,
}

impl<'info> InitializeMarket<'info> {
    pub fn validate(&self, args: &InitializeMarketArgs) -> Result<()> {
        Market::validate_mint_domain(
            self.base_mint.key(),
            self.quote_mint.key(),
            self.srlp_mint.key(),
            self.base_hlp_mint.key(),
            self.quote_hlp_mint.key(),
        )?;
        require_supported_asset_mint(&self.base_mint)?;
        require_supported_asset_mint(&self.quote_mint)?;
        Market::validate_amount_scale(self.base_mint.decimals, self.quote_mint.decimals)?;
        require!(
            args.params_hash == args.params_hash_for(&self.payer.key())?,
            ErrorCode::InvalidParamsHash
        );

        let market = self.market.key();
        validate_lp_mint(&self.srlp_mint, market, self.base_mint.decimals)?;
        validate_lp_mint(&self.base_hlp_mint, market, self.base_mint.decimals)?;
        validate_lp_mint(&self.quote_hlp_mint, market, self.quote_mint.decimals)?;

        require_vanity_suffix(&self.srlp_mint, "srLP")?;
        require_vanity_suffix(&self.base_hlp_mint, "hLP")?;
        require_vanity_suffix(&self.quote_hlp_mint, "hLP")?;

        require!(self.srlp_mint.supply == 0, ErrorCode::NonZeroSupply);
        require!(self.base_hlp_mint.supply == 0, ErrorCode::NonZeroSupply);
        require!(self.quote_hlp_mint.supply == 0, ErrorCode::NonZeroSupply);

        validate_lp_metadata_args(&args.srlp_metadata)?;
        validate_lp_metadata_args(&args.base_hlp_metadata)?;
        validate_lp_metadata_args(&args.quote_hlp_metadata)?;

        args.config.validate()?;
        // Reserved configuration bytes start at zero, so a later field placed
        // there starts unset.
        require!(
            args.config.reserved == [0; crate::state::MARKET_CONFIG_RESERVED_BYTES]
                && args.config.amm.reserved == [0; crate::state::AMM_CONFIG_RESERVED_BYTES],
            ErrorCode::InvalidMarketConfig
        );
        require!(
            args.operator_interest_share_bps <= crate::state::MAX_OPERATOR_INTEREST_SHARE_BPS,
            ErrorCode::OperatorPolicyExceeded
        );
        args.oracle.unwrap_or_default().validate()?;
        require!(
            args.oracle.unwrap_or_default().lambda_bps == 0 || args.bootstrap_price_e18 == 0,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            args.launch_fee_progress_offset <= args.config.amm.launch_market_number_of_periods,
            ErrorCode::InvalidMarketConfig
        );
        Ok(())
    }

    pub fn handle_initialize(ctx: Context<Self>, args: InitializeMarketArgs) -> Result<()> {
        let clock = Clock::get()?;
        let current_slot = clock.slot;
        let config = args.config.opening_no_earlier_than(clock.unix_timestamp);
        let market_key = ctx.accounts.market.key();
        let payer_key = ctx.accounts.payer.key();
        let base_mint = ctx.accounts.base_mint.key();
        let quote_mint = ctx.accounts.quote_mint.key();
        let srlp_mint = ctx.accounts.srlp_mint.key();
        let base_hlp_mint = ctx.accounts.base_hlp_mint.key();
        let quote_hlp_mint = ctx.accounts.quote_hlp_mint.key();
        let base_collateral_vault = ctx.accounts.base_collateral_vault.key();
        let quote_collateral_vault = ctx.accounts.quote_collateral_vault.key();

        // Create reserve and collateral vaults for both assets.
        let base_token_program = token_program_for_mint(
            &ctx.accounts.base_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        let quote_token_program = token_program_for_mint(
            &ctx.accounts.quote_mint,
            &ctx.accounts.token_program,
            &ctx.accounts.token_2022_program,
        )?;
        create_vault_token_account(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.base_reserve_vault,
            &ctx.accounts.base_mint,
            &ctx.accounts.system_program,
            &base_token_program,
            MARKET_RESERVE_VAULT_SEED_PREFIX,
            ctx.bumps.base_reserve_vault,
        )?;
        create_vault_token_account(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.quote_reserve_vault,
            &ctx.accounts.quote_mint,
            &ctx.accounts.system_program,
            &quote_token_program,
            MARKET_RESERVE_VAULT_SEED_PREFIX,
            ctx.bumps.quote_reserve_vault,
        )?;
        create_vault_token_account(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.base_collateral_vault,
            &ctx.accounts.base_mint,
            &ctx.accounts.system_program,
            &base_token_program,
            MARKET_COLLATERAL_VAULT_SEED_PREFIX,
            ctx.bumps.base_collateral_vault,
        )?;
        create_vault_token_account(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.quote_collateral_vault,
            &ctx.accounts.quote_mint,
            &ctx.accounts.system_program,
            &quote_token_program,
            MARKET_COLLATERAL_VAULT_SEED_PREFIX,
            ctx.bumps.quote_collateral_vault,
        )?;

        // Collect the market-creation fee in the treasury's native-token account.
        invoke(
            &system_instruction::transfer(
                ctx.accounts.payer.key,
                &ctx.accounts.team_treasury_wsol_account.key(),
                MARKET_CREATION_FEE_LAMPORTS,
            ),
            &[
                ctx.accounts.payer.to_account_info(),
                ctx.accounts.team_treasury_wsol_account.to_account_info(),
                ctx.accounts.system_program.to_account_info(),
            ],
        )?;
        invoke(
            &spl_token::instruction::sync_native(
                ctx.accounts.token_program.key,
                &ctx.accounts.team_treasury_wsol_account.key(),
            )?,
            &[
                ctx.accounts.token_program.to_account_info(),
                ctx.accounts.team_treasury_wsol_account.to_account_info(),
            ],
        )?;

        let base_side = Box::new(MarketSide {
            asset_mint: base_mint,
            asset_decimals: ctx.accounts.base_mint.decimals,
            hlp_mint: base_hlp_mint,
            reserve_vault: ctx.accounts.base_reserve_vault.key(),
            collateral_vault: base_collateral_vault,
            ..MarketSide::default()
        });
        let quote_side = Box::new(MarketSide {
            asset_mint: quote_mint,
            asset_decimals: ctx.accounts.quote_mint.decimals,
            hlp_mint: quote_hlp_mint,
            reserve_vault: ctx.accounts.quote_reserve_vault.key(),
            collateral_vault: quote_collateral_vault,
            ..MarketSide::default()
        });
        let base_hlp_srlp_vault = derive_hlp_srlp_vault_address(market_key, base_hlp_mint, srlp_mint).0;
        let quote_hlp_srlp_vault = derive_hlp_srlp_vault_address(market_key, quote_hlp_mint, srlp_mint).0;

        // Initialize all market state only after every external account is ready.
        ctx.accounts.market.initialize(
            srlp_mint,
            base_side,
            quote_side,
            config,
            base_hlp_srlp_vault,
            quote_hlp_srlp_vault,
            args.params_hash,
            payer_key,
            args.bootstrap_price_e18,
            args.launch_fee_progress_offset,
            current_slot,
            ctx.bumps.market,
        )?;
        ctx.accounts.market.oracle.policy = args.oracle.unwrap_or_default();
        ctx.accounts.market.operator.interest_share_bps = args.operator_interest_share_bps;
        ctx.accounts.market.protocol_interest_markup_bps = ctx.accounts.futarchy_authority.revenue_share.interest_bps;
        let base_leverage_vault = crate::instructions::leverage::settlement::leverage_collateral_vault_pda(
            market_key,
            ctx.accounts.market.base_side.asset_mint,
        )?
        .0;
        let quote_leverage_vault = crate::instructions::leverage::settlement::leverage_collateral_vault_pda(
            market_key,
            ctx.accounts.market.quote_side.asset_mint,
        )?
        .0;
        // Vault deposits start at the largest daily funding share; the
        // operator can lower it.
        ctx.accounts.market.hlp_funding_limit.max_daily_bps = crate::state::MAX_DAILY_HLP_FUNDING_BPS;
        *ctx.accounts.market.outflow = crate::state::OutflowState {
            cap_bps: ctx.accounts.futarchy_authority.outflow_cap_bps,
            sides: [
                crate::state::OutflowSide {
                    leverage_vault: base_leverage_vault,
                    ..Default::default()
                },
                crate::state::OutflowSide {
                    leverage_vault: quote_leverage_vault,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        emit_cpi!(crate::instructions::OperatorChanged {
            market: market_key,
            operator: payer_key,
            epoch: 0,
        });

        // Either all three LP metadata accounts exist with the market or none
        // of them do. No caller can assign branding after the first LP mint.
        create_lp_metadata(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.srlp_mint,
            &ctx.accounts.srlp_token_metadata,
            &ctx.accounts.system_program,
            &ctx.accounts.sysvar_instructions,
            &ctx.accounts.token_2022_program,
            &ctx.accounts.token_metadata_program,
            args.srlp_metadata,
        )?;
        create_lp_metadata(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.base_hlp_mint,
            &ctx.accounts.base_hlp_token_metadata,
            &ctx.accounts.system_program,
            &ctx.accounts.sysvar_instructions,
            &ctx.accounts.token_2022_program,
            &ctx.accounts.token_metadata_program,
            args.base_hlp_metadata,
        )?;
        create_lp_metadata(
            &ctx.accounts.market,
            &ctx.accounts.payer,
            &ctx.accounts.quote_hlp_mint,
            &ctx.accounts.quote_hlp_token_metadata,
            &ctx.accounts.system_program,
            &ctx.accounts.sysvar_instructions,
            &ctx.accounts.token_2022_program,
            &ctx.accounts.token_metadata_program,
            args.quote_hlp_metadata,
        )?;

        // Emit the complete immutable market identity and initial configuration.
        emit_cpi!(MarketCreated {
            market: market_key,
            base_mint,
            quote_mint,
            srlp_mint,
            base_collateral_vault,
            quote_collateral_vault,
            base_hlp_mint,
            quote_hlp_mint,
            target_hlp_leverage_bps: config.target_hlp_leverage_bps,
            swap_fee_bps: config.swap_fee_bps,
            config,
            operator: payer_key,
            operator_revenue_recipient: payer_key,
            operator_interest_share_bps: args.operator_interest_share_bps,
            protocol_interest_markup_bps: ctx.accounts.market.protocol_interest_markup_bps,
            oracle: ctx.accounts.market.oracle.policy,
            params_hash: args.params_hash,
            initial_liquidity_authority: payer_key,
            launch_reference_price_e18: args.bootstrap_price_e18,
            launch_fee_progress_offset: args.launch_fee_progress_offset,
            version: MARKET_LAYOUT_VERSION,
            metadata: MarketEventMetadata::new(payer_key, market_key)?,
            base_decimals: ctx.accounts.base_mint.decimals,
            quote_decimals: ctx.accounts.quote_mint.decimals,
        });

        Ok(())
    }
}

#[cfg(feature = "production")]
pub(crate) fn require_vanity_suffix(mint: &InterfaceAccount<Mint>, suffix: &str) -> Result<()> {
    let mint_key = mint.key().to_string();
    let start_idx = mint_key
        .len()
        .checked_sub(suffix.len())
        .ok_or(ErrorCode::InvalidLpMintKey)?;
    require_eq!(suffix, &mint_key[start_idx..], ErrorCode::InvalidLpMintKey);
    Ok(())
}

#[cfg(not(feature = "production"))]
pub(crate) fn require_vanity_suffix(_mint: &InterfaceAccount<Mint>, _suffix: &str) -> Result<()> {
    Ok(())
}

fn create_vault_token_account<'info>(
    market: &Account<'info, Market>,
    payer: &Signer<'info>,
    vault: &UncheckedAccount<'info>,
    mint: &InterfaceAccount<'info, Mint>,
    system_program: &Program<'info, System>,
    token_program: &AccountInfo<'info>,
    seed_prefix: &[u8],
    bump: u8,
) -> Result<()> {
    let market_key = market.key();
    let mint_key = mint.key();
    let bump_seed = [bump];
    create_token_account(
        &market.to_account_info(),
        &payer.to_account_info(),
        &vault.to_account_info(),
        &mint.to_account_info(),
        &system_program.to_account_info(),
        token_program,
        &[seed_prefix, market_key.as_ref(), mint_key.as_ref(), &bump_seed],
    )
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitializeLpMetadataArgs {
    pub name: String,
    pub symbol: String,
    pub uri: String,
}

pub(crate) fn validate_lp_metadata_args(args: &InitializeLpMetadataArgs) -> Result<()> {
    require!(!args.name.is_empty() && args.name.len() <= 32, ErrorCode::InvalidLpName);
    require!(
        args.name.bytes().all(|byte| (0x20..=0x7e).contains(&byte)),
        ErrorCode::InvalidLpName
    );
    require!(
        !args.symbol.is_empty() && args.symbol.len() <= 10,
        ErrorCode::InvalidLpSymbol
    );
    require!(
        args.symbol.bytes().all(|byte| (0x21..=0x7e).contains(&byte)),
        ErrorCode::InvalidLpSymbol
    );
    require!(
        args.uri.len() <= 200
            && args.uri.starts_with("http")
            && args.uri.is_ascii()
            && !args
                .uri
                .bytes()
                .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control()),
        ErrorCode::InvalidLpUri
    );
    Ok(())
}

/// Name, symbol and URI recorded in `mint`'s canonical Metaplex metadata,
/// which the market wrote when it issued that receipt. Permissionless
/// cohort transitions copy authorized branding from here rather than take
/// it from the caller.
pub(crate) fn read_lp_metadata(metadata: &AccountInfo, mint: Pubkey) -> Result<InitializeLpMetadataArgs> {
    use anchor_spl::metadata::mpl_token_metadata::accounts::Metadata as MetadataAccount;
    require_keys_eq!(
        *metadata.key,
        MetadataAccount::find_pda(&mint).0,
        ErrorCode::InvalidLpMintKey
    );
    require_keys_eq!(
        *metadata.owner,
        MPL_TOKEN_METADATA_PROGRAM_ID,
        ErrorCode::InvalidLpMintKey
    );
    let data = metadata.try_borrow_data()?;
    let parsed = MetadataAccount::from_bytes(&data).map_err(|_| ErrorCode::InvalidLpMintKey)?;
    require_keys_eq!(parsed.mint, mint, ErrorCode::InvalidLpMintKey);
    // Metaplex pads each string with NUL bytes to its fixed width.
    let trim = |value: String| value.trim_end_matches('\0').to_string();
    let args = InitializeLpMetadataArgs {
        name: trim(parsed.name),
        symbol: trim(parsed.symbol),
        uri: trim(parsed.uri),
    };
    validate_lp_metadata_args(&args)?;
    Ok(args)
}

/// Junior receipt metadata derived from the market's srLP metadata: a name
/// ending in " Senior LP" or " srLP" ends in " Junior LP" or " jrLP" instead,
/// and an "sr" symbol prefix becomes "jr". Any other name gains " Junior" and
/// any other symbol a "j". The URI is the srLP's.
pub(crate) fn junior_lp_metadata(srlp: InitializeLpMetadataArgs) -> Result<InitializeLpMetadataArgs> {
    let prefix = |value: &str, length: usize| value.chars().take(length).collect::<String>();
    let senior_name = srlp.name.trim_end();
    let args = InitializeLpMetadataArgs {
        name: if let Some(pair) = senior_name.strip_suffix(" Senior LP") {
            format!("{pair} Junior LP")
        } else if let Some(pair) = senior_name.strip_suffix(" srLP") {
            format!("{pair} jrLP")
        } else {
            format!("{} Junior", prefix(senior_name, 25))
        },
        symbol: match srlp.symbol.strip_prefix("sr") {
            Some(pair) => format!("jr{pair}"),
            None => format!("j{}", prefix(&srlp.symbol, 9)),
        },
        uri: srlp.uri,
    };
    validate_lp_metadata_args(&args)?;
    Ok(args)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn create_lp_metadata<'info>(
    market: &Account<'info, Market>,
    payer: &Signer<'info>,
    lp_mint: &InterfaceAccount<'info, Mint>,
    lp_token_metadata: &UncheckedAccount<'info>,
    system_program: &Program<'info, System>,
    sysvar_instructions: &UncheckedAccount<'info>,
    token_2022_program: &Program<'info, Token2022>,
    token_metadata_program: &Program<'info, Metadata>,
    args: InitializeLpMetadataArgs,
) -> Result<()> {
    let token_metadata_program = token_metadata_program.to_account_info();
    let metadata = lp_token_metadata.to_account_info();
    let mint = lp_mint.to_account_info();
    let authority = market.to_account_info();
    let payer = payer.to_account_info();
    let system_program = system_program.to_account_info();
    let instructions_sysvar = sysvar_instructions.to_account_info();
    let token_2022_program = token_2022_program.to_account_info();
    let cpi_accounts = CreateV1CpiAccounts {
        metadata: &metadata,
        master_edition: None,
        mint: (&mint, false),
        authority: &authority,
        payer: &payer,
        update_authority: (&authority, true),
        system_program: &system_program,
        sysvar_instructions: &instructions_sysvar,
        spl_token_program: Some(&token_2022_program),
    };
    let cpi_args = CreateV1InstructionArgs {
        name: args.name,
        symbol: args.symbol,
        uri: args.uri,
        seller_fee_basis_points: 0,
        creators: None,
        primary_sale_happened: false,
        is_mutable: true,
        token_standard: TokenStandard::Fungible,
        collection: None,
        uses: None,
        collection_details: None,
        rule_set: None,
        decimals: None,
        print_supply: None,
    };

    CreateV1Cpi::new(&token_metadata_program, cpi_accounts, cpi_args)
        .invoke_signed(&[&generate_market_seeds!(market)[..]])
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    include!("../../tests/instructions/market/initialize_lp_metadata.rs");
}
