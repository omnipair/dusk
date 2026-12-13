const LIQUIDATION_RESERVATION_FEE_BPS: u128 = 20;

/// Opening and floor prices of a simulated liquidation auction.
/// No instruction opens an auction, so the account does not store them: the
/// benchmark keeps them beside the position for historical analyses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiquidationAuctionPrices {
    pub start_price_e18: u128,
    pub floor_price_e18: u128,
}

impl BorrowPosition {
    pub fn assert_liquidation_auction(&self, debt_asset: MarketAsset) -> Result<()> {
        require!(
            self.active_liquidation_auction_asset()? == Some(debt_asset),
            ErrorCode::PositionNotLiquidatable
        );
        Ok(())
    }

    pub fn liquidation_auction_expired(&self, now: i64) -> Result<bool> {
        require!(
            self.has_active_liquidation_auction(),
            ErrorCode::PositionNotLiquidatable
        );
        require!(now >= self.auction_start_time, ErrorCode::MarketMathOverflow);
        Ok(now.saturating_sub(self.auction_start_time)
            >= crate::constants::LIQUIDATION_AUCTION_DURATION_SECONDS)
    }

    /// Applies the remaining opening premium to the current liquidation reference.
    /// The start and floor prices define the premium, not a fixed fill quote.
    /// The quote saturates at the largest price instead of failing.
    pub fn liquidation_auction_price_e18(
        &self,
        prices: LiquidationAuctionPrices,
        now: i64,
        current_reference_price_e18: u128,
    ) -> Result<u128> {
        require!(
            self.has_active_liquidation_auction(),
            ErrorCode::PositionNotLiquidatable
        );
        require!(now >= self.auction_start_time, ErrorCode::MarketMathOverflow);
        require!(current_reference_price_e18 > 0, ErrorCode::InvalidSettlementPrice);
        require!(
            prices.start_price_e18 >= prices.floor_price_e18 && prices.floor_price_e18 > 0,
            ErrorCode::BrokenInvariant
        );
        let duration = crate::constants::LIQUIDATION_AUCTION_DURATION_SECONDS;
        let elapsed = now.saturating_sub(self.auction_start_time).min(duration);
        let remaining = duration.checked_sub(elapsed).ok_or(ErrorCode::MarketMathOverflow)?;
        let premium = prices
            .start_price_e18
            .checked_sub(prices.floor_price_e18)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let premium_numerator = premium
            .checked_mul(remaining as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let premium_denominator = prices
            .floor_price_e18
            .checked_mul(duration as u128)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let remaining_premium = crate::math::arithmetic::mul_div_ceil_u128(
            current_reference_price_e18,
            premium_numerator,
            premium_denominator,
        )?;
        Ok(current_reference_price_e18.saturating_add(remaining_premium))
    }

    /// Adds the fixed LP reservation fee to the current auction quote.
    pub fn liquidation_auction_bid_price_e18(
        &self,
        prices: LiquidationAuctionPrices,
        now: i64,
        current_reference_price_e18: u128,
    ) -> Result<u128> {
        let price = self.liquidation_auction_price_e18(prices, now, current_reference_price_e18)?;
        let reservation_fee = crate::math::arithmetic::mul_div_u128(
            price,
            LIQUIDATION_RESERVATION_FEE_BPS,
            crate::constants::BPS_DENOMINATOR as u128,
        )?;
        Ok(price.saturating_add(reservation_fee))
    }

    pub fn start_liquidation_auction(&mut self, debt_asset: MarketAsset, start_time: i64) {
        self.auction_debt_asset = debt_asset.code();
        self.auction_start_time = start_time;
    }
}
