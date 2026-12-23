use anchor_lang::prelude::*;

use crate::{
    constants::*,
    errors::ErrorCode,
    math::{distribute_growth_q64, mul_div_ceil_u128},
    state::*,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProtocolAuctionSettlementQuote {
    pub next_state: ProtocolAuctionState,
    pub payment_amount: u64,
    pub treasury_amount: u64,
    pub staking_vault_amount: u64,
}

pub(crate) fn quote_protocol_auction_settlement(
    state: ProtocolAuctionState,
    sold_amount: u64,
    current_slot: u64,
    staking_vault_bps: u16,
) -> Result<ProtocolAuctionSettlementQuote> {
    require!(sold_amount > 0, ErrorCode::AmountZero);
    require_keys_neq!(state.accepted_mint, Pubkey::default(), ErrorCode::InvalidAuctionConfig);
    require!(
        state.virtual_sold_reserve > 0 && state.virtual_payment_reserve > 0,
        ErrorCode::InvalidAuctionConfig
    );
    let elapsed_slots = current_slot
        .checked_sub(state.last_update_slot)
        .ok_or(ErrorCode::InvalidAuctionClock)?;
    let slots_per_day = MS_PER_DAY / TARGET_MS_PER_SLOT;
    require!(state.stream_remainder < slots_per_day, ErrorCode::InvalidAuctionConfig);
    require!(
        state.staking_remainder_bps < BPS_DENOMINATOR,
        ErrorCode::InvalidAuctionConfig
    );
    let streamed = (state.sold_rate_per_day as u128)
        .checked_mul(elapsed_slots as u128)
        .and_then(|value| value.checked_add(state.stream_remainder as u128))
        .ok_or(ErrorCode::MarketMathOverflow)?;
    let virtual_sold = state
        .virtual_sold_reserve
        .checked_add(streamed / slots_per_day as u128)
        .ok_or(ErrorCode::MarketMathOverflow)?;
    // Inverse's streaming virtual inventory preserves x*y. Round the payment
    // reserve up so finite token precision never permits a free purchase.
    let virtual_payment = mul_div_ceil_u128(state.virtual_payment_reserve, state.virtual_sold_reserve, virtual_sold)?;
    let remaining_sold = virtual_sold
        .checked_sub(sold_amount as u128)
        .ok_or(ErrorCode::InsufficientAmount)?;
    require!(remaining_sold > 0, ErrorCode::InsufficientAmount);
    let payment_amount = u64::try_from(mul_div_ceil_u128(virtual_payment, sold_amount as u128, remaining_sold)?)
        .map_err(|_| ErrorCode::MarketMathOverflow)?;
    let mut next_state = ProtocolAuctionState {
        virtual_sold_reserve: remaining_sold,
        virtual_payment_reserve: virtual_payment
            .checked_add(payment_amount as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?,
        last_update_slot: current_slot,
        stream_remainder: (streamed % slots_per_day as u128) as u64,
        ..state
    };

    require_gte!(BPS_DENOMINATOR, staking_vault_bps, ErrorCode::InvalidDistribution);
    // The staking share's fraction carries to the next settlement, so
    // splitting a purchase never moves staking proceeds to treasury.
    let staking_vault_amount =
        carry_bps_share(payment_amount, staking_vault_bps, &mut next_state.staking_remainder_bps);
    let treasury_amount = payment_amount
        .checked_sub(staking_vault_amount)
        .ok_or(ErrorCode::MarketMathOverflow)?;

    Ok(ProtocolAuctionSettlementQuote {
        next_state,
        payment_amount,
        treasury_amount,
        staking_vault_amount,
    })
}

impl Fees {
    pub(crate) fn credit_protocol_interest_revenue(
        &mut self,
        protocol: u64,
        split: ProtocolAuctionSplit,
        referral: u64,
    ) -> Result<()> {
        require_gte!(protocol, referral, ErrorCode::FeeMathOverflow);
        let (fee, buyback) =
            split_protocol_auction_fee(protocol - referral, &split, &mut self.interest_buyback_remainder_bps)?;
        self.referral_interest_liability = self
            .referral_interest_liability
            .checked_add(referral)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.interest_protocol_fee_liability = self
            .interest_protocol_fee_liability
            .checked_add(fee)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.interest_buyback_fee_liability = self
            .interest_buyback_fee_liability
            .checked_add(buyback)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        Ok(())
    }

    pub fn protocol_auction(&self, lane: ProtocolAuctionLane, source: ProtocolRevenueSource) -> ProtocolAuctionState {
        match (lane, source) {
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Swap) => self.fee_swap_auction,
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Interest) => self.fee_interest_auction,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Swap) => self.buyback_swap_auction,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Interest) => self.buyback_interest_auction,
        }
    }

    pub fn protocol_auction_mut(
        &mut self,
        lane: ProtocolAuctionLane,
        source: ProtocolRevenueSource,
    ) -> &mut ProtocolAuctionState {
        match (lane, source) {
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Swap) => &mut self.fee_swap_auction,
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Interest) => &mut self.fee_interest_auction,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Swap) => &mut self.buyback_swap_auction,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Interest) => &mut self.buyback_interest_auction,
        }
    }

    /// Swap fee paid to senior srLP alone, spread over `common_supply` less
    /// junior's reserve: junior takes no part of it.
    pub(crate) fn credit_senior_swap_fee(&mut self, amount: u64, common_supply: u64) -> Result<()> {
        let supply = self.junior.senior_supply(common_supply)?;
        let (growth, remainder) = distribute_growth_q64(amount, supply, self.swap_fee_growth_remainder_scaled)?;
        self.swap_fee_growth_index_q64 = self
            .swap_fee_growth_index_q64
            .checked_add(growth)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.swap_fee_growth_remainder_scaled = remainder;
        self.credit_class_swap_fee(amount)
    }

    /// Custody and liability of a swap fee paid to one class of LP alone. It is
    /// owed at once, as any allocated LP fee is.
    pub(crate) fn credit_class_swap_fee(&mut self, amount: u64) -> Result<()> {
        self.swap_fee_custody_balance = self
            .swap_fee_custody_balance
            .checked_add(amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.swap_fee_liability = self
            .swap_fee_liability
            .checked_add(amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        self.assert_backed()
    }

    pub fn assert_backed(&self) -> Result<()> {
        let swap_liability = self
            .swap_fee_liability
            .checked_add(self.unallocated_swap_fee_liability)
            .and_then(|value| value.checked_add(self.swap_protocol_fee_liability))
            .and_then(|value| value.checked_add(self.swap_buyback_fee_liability))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(
            self.swap_fee_custody_balance,
            swap_liability,
            ErrorCode::UnbackedFeeLiability
        );
        Ok(())
    }

    pub fn protocol_auction_liability(&self, lane: ProtocolAuctionLane, source: ProtocolRevenueSource) -> u64 {
        match (lane, source) {
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Swap) => self.swap_protocol_fee_liability,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Swap) => self.swap_buyback_fee_liability,
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Interest) => self.interest_protocol_fee_liability,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Interest) => self.interest_buyback_fee_liability,
        }
    }

    pub fn settle_protocol_auction_liability(
        &mut self,
        lane: ProtocolAuctionLane,
        source: ProtocolRevenueSource,
        amount: u64,
    ) -> Result<()> {
        require!(amount > 0, ErrorCode::AmountZero);
        let liability = match (lane, source) {
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Swap) => &mut self.swap_protocol_fee_liability,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Swap) => &mut self.swap_buyback_fee_liability,
            (ProtocolAuctionLane::Fee, ProtocolRevenueSource::Interest) => &mut self.interest_protocol_fee_liability,
            (ProtocolAuctionLane::Buyback, ProtocolRevenueSource::Interest) => &mut self.interest_buyback_fee_liability,
        };
        *liability = liability.checked_sub(amount).ok_or(ErrorCode::MarketMathOverflow)?;
        if source == ProtocolRevenueSource::Swap {
            self.swap_fee_custody_balance = self
                .swap_fee_custody_balance
                .checked_sub(amount)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        }
        Ok(())
    }

    pub fn protocol_fee_liability(&self) -> Result<u64> {
        self.swap_protocol_fee_liability
            .checked_add(self.interest_protocol_fee_liability)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }

    pub fn buyback_fee_liability(&self) -> Result<u64> {
        self.swap_buyback_fee_liability
            .checked_add(self.interest_buyback_fee_liability)
            .ok_or_else(|| ErrorCode::MarketMathOverflow.into())
    }
}

/// Carry the fractional buyback entitlement across credits, independently of auction settlement.
pub(crate) fn split_protocol_auction_fee(
    protocol_fee: u64,
    split: &ProtocolAuctionSplit,
    remainder_bps: &mut u16,
) -> Result<(u64, u64)> {
    require!(split.is_valid(), ErrorCode::InvalidDistribution);
    let buyback = carry_bps_share(protocol_fee, split.buyback_auction_bps, remainder_bps);
    Ok((protocol_fee - buyback, buyback))
}

/// `amount * bps / 10_000`, rounded down, with the fraction carried in
/// `remainder_bps` and added to the next call. Callers keep `bps` at most
/// 10_000 and `remainder_bps` under 10_000, so the share never exceeds `amount`.
fn carry_bps_share(amount: u64, bps: u16, remainder_bps: &mut u16) -> u64 {
    let denominator = u128::from(BPS_DENOMINATOR);
    let scaled = u128::from(amount) * u128::from(bps) + u128::from(*remainder_bps);
    *remainder_bps = (scaled % denominator) as u16;
    (scaled / denominator) as u64
}

#[cfg(test)]
include!("../tests/support/revenue.rs");

#[cfg(test)]
mod split_tests {
    include!("../tests/transitions/revenue_split.rs");
}
