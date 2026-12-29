mod burn_retired_receipt;
mod deposit_single_sided;
mod rotate_cohort;
mod withdraw_single_sided;

use anchor_lang::prelude::*;

use crate::{
    constants::{FUTARCHY_AUTHORITY_SEED_PREFIX, MARKET_V2_SEED_PREFIX, YIELD_ACCOUNT_SEED_PREFIX},
    errors::ErrorCode,
    state::{FutarchyAuthority, Market, MarketAsset, YieldTokenKind},
};

pub use burn_retired_receipt::*;
pub use deposit_single_sided::*;
pub use rotate_cohort::*;
pub use withdraw_single_sided::*;

/// Validate the two program authorities outside Anchor's generated account
/// parser. Constructing Market-derived seed arrays while the large Market
/// deserialization frame is live can exceed SBF's 4 KiB stack limit.
pub(crate) fn validate_hlp_authority_pdas(
    market: &Market,
    market_key: Pubkey,
    futarchy_authority: &FutarchyAuthority,
    futarchy_authority_key: Pubkey,
) -> Result<()> {
    let market_bump = [market.bump];
    let expected_market = Pubkey::create_program_address(
        &[
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
            &market_bump,
        ],
        &crate::ID,
    )
    .map_err(|_| error!(ErrorCode::InvalidMarket))?;
    require_keys_eq!(market_key, expected_market, ErrorCode::InvalidMarket);

    let futarchy_authority_bump = [futarchy_authority.bump];
    let expected_futarchy =
        Pubkey::create_program_address(&[FUTARCHY_AUTHORITY_SEED_PREFIX, &futarchy_authority_bump], &crate::ID)
            .map_err(|_| error!(ErrorCode::InvalidFutarchyAuthority))?;
    require_keys_eq!(
        futarchy_authority_key,
        expected_futarchy,
        ErrorCode::InvalidFutarchyAuthority
    );
    Ok(())
}

pub(crate) fn validate_hlp_yield_account_pda(
    account_key: Pubkey,
    bump: u8,
    market_key: Pubkey,
    owner_key: Pubkey,
    hlp_mint: Pubkey,
    asset_mint: Pubkey,
) -> Result<()> {
    let bump_seed = [bump];
    let expected_account = Pubkey::create_program_address(
        &[
            YIELD_ACCOUNT_SEED_PREFIX,
            market_key.as_ref(),
            owner_key.as_ref(),
            hlp_mint.as_ref(),
            asset_mint.as_ref(),
            &[YieldTokenKind::Hlp.code()],
            &bump_seed,
        ],
        &crate::ID,
    )
    .map_err(|_| error!(ErrorCode::InvalidYieldAccount))?;
    require_keys_eq!(account_key, expected_account, ErrorCode::InvalidYieldAccount);
    Ok(())
}

// A deposit settles both vaults, including the side that does not mint.
// Keep the order and complete-burn policy identical in simulation and execution.
pub(crate) fn reconcile_hlp_entry_supplies(
    market: &mut Market,
    target: MarketAsset,
    live_supply: u64,
    opposite_supply: u64,
) -> Result<()> {
    reconcile_live_hlp_supply(market, target, live_supply, false)?;
    reconcile_live_hlp_supply(market, target.opposite(), opposite_supply, false)
}

/// Checkpoint holder yield before recognizing a direct burn. Burned receipts
/// forfeit principal, so their backed units stay in the principal denominator.
/// A complete burn of a backed cohort is settled by the orphan close.
pub(crate) fn reconcile_live_hlp_supply(
    market: &mut Market,
    target_asset: MarketAsset,
    live_mint_supply: u64,
    orphan_close: bool,
) -> Result<()> {
    market.checkpoint_hlp_yield_from_srlp(target_asset)?;
    let terminal = market.hlp_terminally_closed(target_asset);
    let vault = match target_asset {
        MarketAsset::Base => &mut market.base_hlp_vault,
        MarketAsset::Quote => &mut market.quote_hlp_vault,
    };
    let burned = vault
        .hlp_supply
        .checked_sub(live_mint_supply)
        .ok_or(ErrorCode::InvalidHlpMintSupply)?;
    if vault.hlp_supply > 0 && live_mint_supply == 0 {
        require!(terminal || orphan_close, ErrorCode::InvalidHlpMintSupply);
        if orphan_close {
            return Ok(());
        }
    }
    if terminal {
        vault.forfeited_hlp_supply = 0;
    } else {
        vault.forfeited_hlp_supply = vault
            .forfeited_hlp_supply
            .checked_add(burned)
            .ok_or(ErrorCode::SupplyOverflow)?;
    }
    vault.hlp_supply = live_mint_supply;
    Ok(())
}

#[cfg(test)]
mod tests {
    include!("../../../tests/instructions/liquidity/hlp/mod.rs");
}
