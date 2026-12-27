mod add_liquidity;
mod remove_liquidity;

use anchor_lang::prelude::*;
use anchor_spl::token_interface::Token2022;

use crate::{
    constants::{MARKET_V2_SEED_PREFIX, YIELD_ACCOUNT_SEED_PREFIX},
    errors::ErrorCode,
    instructions::{accounts::HlpSwapAccountLayout, leverage::settlement::apply_hlp_rebuild},
    state::{Market, ProtocolAuctionSplit, YieldTokenKind},
};

pub use add_liquidity::*;
pub use remove_liquidity::*;

/// Around an srLP move: with the hLP prefix (the srLP mint and both vaults'
/// srLP accounts first in the remaining accounts), settles a pending vault
/// residual as the next swap would (`Market::rebuild_for_share_move`), so the
/// move is priced pro rata; run before the move and again after it. Without
/// the prefix the move is refused while such a residual is pending. Returns
/// the prefix, if given.
pub(crate) fn rebuild_for_share_move<'info>(
    market: &mut Account<'info, Market>,
    token_2022_program: &Program<'info, Token2022>,
    remaining_accounts: &[AccountInfo<'info>],
    protocol_auction_split: ProtocolAuctionSplit,
    event_authority: AccountInfo<'info>,
) -> Result<Option<HlpSwapAccountLayout>> {
    let layout = HlpSwapAccountLayout::exit_prefix(market, remaining_accounts)?;
    if let Some(rebuild) = market.rebuild_for_share_move(layout.is_some())? {
        apply_hlp_rebuild(
            market,
            token_2022_program,
            remaining_accounts,
            layout,
            rebuild,
            Some(protocol_auction_split),
            event_authority,
        )?;
    }
    Ok(layout)
}

pub(crate) fn validate_srlp_market_pda(market: &Market, market_key: Pubkey) -> Result<()> {
    let bump = [market.bump];
    let expected = Pubkey::create_program_address(
        &[
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
            &bump,
        ],
        &crate::ID,
    )
    .map_err(|_| error!(ErrorCode::InvalidMarket))?;
    require_keys_eq!(market_key, expected, ErrorCode::InvalidMarket);
    Ok(())
}

pub(crate) fn srlp_yield_account_pda(
    market_key: Pubkey,
    owner_key: Pubkey,
    srlp_mint: Pubkey,
    asset_mint: Pubkey,
) -> Result<(Pubkey, u8)> {
    Pubkey::try_find_program_address(
        &[
            YIELD_ACCOUNT_SEED_PREFIX,
            market_key.as_ref(),
            owner_key.as_ref(),
            srlp_mint.as_ref(),
            asset_mint.as_ref(),
            &[YieldTokenKind::Srlp.code()],
        ],
        &crate::ID,
    )
    .ok_or_else(|| error!(ErrorCode::InvalidYieldAccount))
}
