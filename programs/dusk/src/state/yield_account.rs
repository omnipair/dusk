use anchor_lang::prelude::*;

use crate::{
    constants::YIELD_GROWTH_FRACTION_MASK_Q64,
    errors::ErrorCode,
    math::{accrue_fee_liability_with_remainder, accrue_fee_liability_with_remainder_wide},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum YieldTokenKind {
    Srlp,
    Hlp,
    Junior,
}

impl YieldTokenKind {
    pub fn code(self) -> u8 {
        match self {
            Self::Srlp => 0,
            Self::Hlp => 1,
            Self::Junior => 2,
        }
    }
}

#[account]
#[derive(InitSpace, Default)]
pub struct YieldAccount {
    pub owner: Pubkey,
    pub market: Pubkey,
    /// LP mint whose balance earns this account's revenue stream. This keeps
    /// base-hLP, quote-hLP, and srLP entitlements in disjoint PDA namespaces.
    pub lp_mint: Pubkey,
    pub asset_mint: Pubkey,
    pub token_kind: u8,
    pub recipient: Pubkey,
    pub swap_fee_checkpoint_q64: u128,
    pub interest_checkpoint_q64: u128,
    /// Bounded by the market's u64 swap-fee liability.
    pub accrued_swap_fee_amount: u64,
    /// Credited interest is tracked in u128 market-wide, so a holder that
    /// stays uncheckpointed can accrue more than u64::MAX atoms. Harvest pays
    /// it in u64-sized slices.
    pub accrued_interest_amount: u128,
    /// Sub-token fixed-point entitlement carried across checkpoints. Keeping
    /// this remainder prevents transfer/checkpoint frequency from destroying
    /// holder yield through repeated flooring.
    pub swap_fee_remainder_q64: u64,
    pub interest_remainder_q64: u64,
    pub bump: u8,
    /// Optional caller allowed to harvest to the recipient without controlling
    /// the LP or changing either yield permission. Only the owner may set it.
    pub harvest_authority: Option<Pubkey>,
    /// Owner's junior exit escrow receipts. They keep earning junior interest
    /// and are checkpointed alongside the liquid balance.
    pub escrow_balance: u64,
}

impl YieldAccount {
    pub fn initialize(
        &mut self,
        owner: Pubkey,
        market: Pubkey,
        lp_mint: Pubkey,
        asset_mint: Pubkey,
        token_kind: YieldTokenKind,
        recipient: Pubkey,
        bump: u8,
    ) {
        self.escrow_balance = 0;
        self.owner = owner;
        self.market = market;
        self.lp_mint = lp_mint;
        self.asset_mint = asset_mint;
        self.token_kind = token_kind.code();
        self.recipient = recipient;
        self.harvest_authority = None;
        self.swap_fee_remainder_q64 = 0;
        self.interest_remainder_q64 = 0;
        self.bump = bump;
    }

    pub fn assert_account(
        &self,
        owner: Pubkey,
        market: Pubkey,
        lp_mint: Pubkey,
        asset_mint: Pubkey,
        token_kind: YieldTokenKind,
    ) -> Result<()> {
        require_keys_eq!(self.owner, owner, ErrorCode::InvalidYieldAccount);
        require_keys_eq!(self.market, market, ErrorCode::InvalidYieldAccount);
        require_keys_eq!(self.lp_mint, lp_mint, ErrorCode::InvalidYieldAccount);
        require_keys_eq!(self.asset_mint, asset_mint, ErrorCode::InvalidYieldAccount);
        require_eq!(self.token_kind, token_kind.code(), ErrorCode::InvalidYieldAccount);
        Ok(())
    }

    pub fn accrue(
        &mut self,
        balance: u64,
        swap_fee_growth_index_q64: u128,
        interest_growth_index_q64: u128,
    ) -> Result<()> {
        let escrow = if self.token_kind == YieldTokenKind::Junior.code() {
            self.escrow_balance
        } else {
            0
        };
        let balance = balance.checked_add(escrow).ok_or(ErrorCode::MarketMathOverflow)?;
        let (swap_fee_amount, swap_fee_remainder_q64) = accrue_fee_liability_with_remainder(
            balance,
            swap_fee_growth_index_q64,
            self.swap_fee_checkpoint_q64,
            self.swap_fee_remainder_q64,
        )?;
        let (interest_amount, interest_remainder_q64) = accrue_fee_liability_with_remainder_wide(
            balance,
            interest_growth_index_q64,
            self.interest_checkpoint_q64,
            self.interest_remainder_q64,
        )?;
        self.accrued_interest_amount = self
            .accrued_interest_amount
            .checked_add(interest_amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.interest_remainder_q64 = interest_remainder_q64;
        self.accrued_swap_fee_amount = self
            .accrued_swap_fee_amount
            .checked_add(swap_fee_amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.swap_fee_remainder_q64 = swap_fee_remainder_q64;
        self.swap_fee_checkpoint_q64 = swap_fee_growth_index_q64;
        self.interest_checkpoint_q64 = interest_growth_index_q64;
        Ok(())
    }

    /// Clear what a harvest paid; the rest stays claimable.
    pub fn clear_claimed(&mut self, swap_fee_paid: u64, interest_paid: u64) -> Result<()> {
        self.accrued_swap_fee_amount = self
            .accrued_swap_fee_amount
            .checked_sub(swap_fee_paid)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.accrued_interest_amount = self
            .accrued_interest_amount
            .checked_sub(u128::from(interest_paid))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
    }

    /// Move whole-atom and scaled hLP cohort remainder into the final holder
    /// before a vault's supply reaches zero. Each persisted Q64 remainder is
    /// below one atom; their temporary sum can cross an atom boundary.
    pub fn credit_unallocated(
        &mut self,
        swap_fee_amount: u64,
        interest_amount: u64,
        swap_fee_remainder_scaled: u128,
        interest_remainder_scaled: u128,
    ) -> Result<()> {
        let swap_scaled = (self.swap_fee_remainder_q64 as u128)
            .checked_add(swap_fee_remainder_scaled)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let interest_scaled = (self.interest_remainder_q64 as u128)
            .checked_add(interest_remainder_scaled)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let swap_carry = u64::try_from(swap_scaled >> 64).map_err(|_| ErrorCode::MarketMathOverflow)?;
        let interest_carry = u64::try_from(interest_scaled >> 64).map_err(|_| ErrorCode::MarketMathOverflow)?;
        self.accrued_swap_fee_amount = self
            .accrued_swap_fee_amount
            .checked_add(swap_fee_amount)
            .and_then(|value| value.checked_add(swap_carry))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.accrued_interest_amount = self
            .accrued_interest_amount
            .checked_add(u128::from(interest_amount))
            .and_then(|value| value.checked_add(u128::from(interest_carry)))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.swap_fee_remainder_q64 =
            u64::try_from(swap_scaled & YIELD_GROWTH_FRACTION_MASK_Q64).map_err(|_| ErrorCode::MarketMathOverflow)?;
        self.interest_remainder_q64 = u64::try_from(interest_scaled & YIELD_GROWTH_FRACTION_MASK_Q64)
            .map_err(|_| ErrorCode::MarketMathOverflow)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    include!("../tests/state/yield_account.rs");
}
