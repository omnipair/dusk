//! Fee orders: an LP's standing rule to reinvest or convert the swap fees
//! their srLP earns. See `FeeOrder`.
use anchor_lang::prelude::*;
use anchor_spl::{
    token::Token,
    token_2022::Token2022,
    token_interface::{Mint, TokenAccount},
};
use dusk::{
    constants::{BPS_DENOMINATOR, PRICE_SCALE},
    instructions::{AddLiquidityArgs, HarvestArgs, SetYieldRecipientArgs, SwapArgs},
    program::Dusk,
    state::{
        FutarchyAuthority, Market, MarketSide, OracleState, OutflowKind, YieldAccount,
        YieldTokenKind,
    },
};

use crate::{constants::*, errors::*, state::*, token::*};

mod cancel;
mod create;
mod execute;
mod math;
mod update;

pub use cancel::*;
pub use create::*;
pub use execute::*;
pub(crate) use math::*;
pub use update::*;

/// The owner's rule, as created or updated.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeeOrderRule {
    pub action: u8,
    pub min_claim_quote: u64,
    pub min_interval_slots: u64,
    pub min_price_e18: u128,
    pub max_price_e18: u128,
    pub max_spot_ema_gap_bps: u16,
    pub slippage_bps: u16,
    pub keeper_fee_bps: u16,
    pub expires_at: i64,
}

impl FeeOrderRule {
    pub(crate) fn validate(&self) -> Result<()> {
        require!(
            matches!(
                self.action,
                FEE_ORDER_ACTION_REINVEST
                    | FEE_ORDER_ACTION_CONVERT_TO_BASE
                    | FEE_ORDER_ACTION_CONVERT_TO_QUOTE
            ) && self.min_claim_quote > 0
                && self.max_spot_ema_gap_bps <= MAX_FEE_ORDER_TOLERANCE_BPS
                && self.slippage_bps <= MAX_FEE_ORDER_TOLERANCE_BPS
                && self.keeper_fee_bps <= MAX_FEE_ORDER_KEEPER_BPS
                && (self.max_price_e18 == 0 || self.max_price_e18 >= self.min_price_e18),
            LeverageDelegateError::InvalidFeeOrder
        );
        Ok(())
    }

    pub(crate) fn write(&self, order: &mut FeeOrder) {
        order.action = self.action;
        order.min_claim_quote = self.min_claim_quote;
        order.min_interval_slots = self.min_interval_slots;
        order.min_price_e18 = self.min_price_e18;
        order.max_price_e18 = self.max_price_e18;
        order.max_spot_ema_gap_bps = self.max_spot_ema_gap_bps;
        order.slippage_bps = self.slippage_bps;
        order.keeper_fee_bps = self.keeper_fee_bps;
        order.expires_at = self.expires_at;
    }
}

/// An account of the order's own: the canonical token account of the order's
/// address, with no delegate and no close authority, so only the order moves
/// its tokens.
pub(crate) fn require_agent_account(
    account: &InterfaceAccount<TokenAccount>,
    order: Pubkey,
    mint: &InterfaceAccount<Mint>,
) -> Result<()> {
    require!(
        account.owner == order
            && account.mint == mint.key()
            && account.key() == canonical_token_account(&order, &mint.to_account_info())
            && account.delegate.is_none()
            && account.close_authority.is_none(),
        LeverageDelegateError::InvalidTokenAccount
    );
    Ok(())
}

/// The owner's canonical token account for `mint`.
pub(crate) fn require_owner_account(
    account: &InterfaceAccount<TokenAccount>,
    owner: Pubkey,
    mint: &InterfaceAccount<Mint>,
) -> Result<()> {
    require!(
        account.owner == owner
            && account.mint == mint.key()
            && account.key() == canonical_token_account(&owner, &mint.to_account_info()),
        LeverageDelegateError::InvalidTokenAccount
    );
    Ok(())
}

/// The market's mints and reserve vaults, in market order.
pub(crate) fn require_market_tokens(
    market: &Market,
    base_mint: &InterfaceAccount<Mint>,
    quote_mint: &InterfaceAccount<Mint>,
    srlp_mint: &InterfaceAccount<Mint>,
) -> Result<()> {
    require!(
        base_mint.key() == market.base_side.asset_mint
            && quote_mint.key() == market.quote_side.asset_mint
            && srlp_mint.key() == market.srlp_mint,
        LeverageDelegateError::InvalidTokenAccount
    );
    Ok(())
}

/// What a harvest of one of the holder's yield accounts would pay now: its
/// swap fees brought up to the side's growth indexes, plus its credited
/// interest as far as the side's cash covers it (Dusk pays interest only from
/// cash and leaves the rest claimable). Computed on copies, as Dusk's harvest
/// would before paying.
#[inline(never)]
pub(crate) fn payable_to_holder(
    side: &MarketSide,
    yield_account: &YieldAccount,
    holder_balance: u64,
) -> Result<u128> {
    let mut side = *side;
    let mut account = yield_account.clone();
    side.prepare_yield_claim(&mut account, holder_balance)?;
    let interest = account
        .accrued_interest_amount
        .min(u128::from(side.reserves.cash_reserve));
    Ok(u128::from(account.accrued_swap_fee_amount).saturating_add(interest))
}

/// Each side's curve reserve and the srLP supply, read from the market's
/// bytes after a CPI: one side at a time, each in its own frame, as the hLP
/// orders read cash.
#[inline(never)]
pub(crate) fn market_curve_after_cpi(market: &AccountInfo) -> Result<(u64, u64, u64)> {
    use anchor_lang::Discriminator;
    let data = market.try_borrow_data()?;
    require!(
        data.starts_with(Market::DISCRIMINATOR),
        LeverageDelegateError::InvalidMarketVersion
    );
    let mut cursor = &data[Market::DISCRIMINATOR.len()..];
    skip::<OracleState>(&mut cursor)?;
    skip::<u8>(&mut cursor)?;
    skip::<Pubkey>(&mut cursor)?;
    let (base_reserve, supply) = side_curve(&mut cursor)?;
    let (quote_reserve, _) = side_curve(&mut cursor)?;
    Ok((base_reserve, quote_reserve, supply))
}

#[inline(never)]
fn skip<T: AnchorDeserialize>(cursor: &mut &[u8]) -> Result<()> {
    T::deserialize(cursor)?;
    Ok(())
}

#[inline(never)]
fn side_curve(cursor: &mut &[u8]) -> Result<(u64, u64)> {
    let side = MarketSide::deserialize(cursor)?;
    Ok((side.curve_reserve()?, side.shares.srlp_supply))
}

#[cfg(test)]
mod tests {
    include!("../../tests/instructions/fee.rs");
}
