use crate::{
    errors::ErrorCode,
    state::{Market, MarketAsset},
    transitions::AddLiquidityReceipt,
};
use anchor_lang::prelude::*;

/// Seed reinvestment is permissionless, so it cannot accept a caller-selected
/// slippage bound. Keep the executable AMM ratio within one basis point of its
/// time-weighted center before turning accumulated custody into LP principal.
const SEED_COMPOUND_MAX_PRICE_DISTANCE_NAD: u128 = crate::constants::NAD as u128 / 10_000;

impl Market {
    /// Move the seed's credited interest that reserve cash can pay into
    /// swap-fee custody, where `compound_junior_seed` reinvests it. The atoms
    /// stay in the reserve vault; no token transfer is involved. Returns the
    /// amount moved.
    pub fn fund_junior_seed(&mut self, asset: MarketAsset) -> Result<u64> {
        self.checkpoint_junior_seed()?;
        let side = self.side_mut(asset);
        let credit = side.pay_interest(u64::try_from(side.fees.junior.seed_interest_amount).unwrap_or(u64::MAX))?;
        let fees = &mut side.fees;
        fees.junior.seed_interest_amount = fees
            .junior
            .seed_interest_amount
            .checked_sub(u128::from(credit))
            .ok_or(ErrorCode::UnbackedFeeLiability)?;
        fees.junior.seed_swap_amount = fees
            .junior
            .seed_swap_amount
            .checked_add(credit)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        fees.swap_fee_liability = fees
            .swap_fee_liability
            .checked_add(credit)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        fees.swap_fee_custody_balance = fees
            .swap_fee_custody_balance
            .checked_add(credit)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        fees.assert_backed()?;
        Ok(credit)
    }

    /// Reinvest a balanced slice without granting any senior tokens. The
    /// unused asset stays a seed-only custody claim until its pair is available.
    /// `prefix` as in `add_liquidity_with`.
    pub fn compound_junior_seed_with(&mut self, prefix: bool) -> Result<AddLiquidityReceipt> {
        // A pool that awaits its first deposit takes its price from that
        // deposit; the seed's custody would set it at its own ratio.
        require!(
            self.base_side.shares.srlp_supply > 0 && !self.awaits_first_liquidity(),
            ErrorCode::InsufficientLiquidity
        );
        require!(
            self.tranches.junior_reserve_shares > 0 || self.tranches.junior_receipt_supply == 0,
            ErrorCode::InvalidArgument
        );
        if self.amm.initialized {
            let spot = self
                .current_concentrated_spot_price_e18()?
                .ok_or(ErrorCode::InvalidSettlementPrice)?;
            let reference = self.amm.price_ema_e18;
            require!(reference > 0, ErrorCode::InvalidSettlementPrice);
            let high = spot.max(reference);
            let low = spot.min(reference);
            // A ratio of two prices, so NAD here is the ratio scale.
            let distance = (low > 0)
                .then(|| crate::math::mul_div_ceil_u128(high, crate::constants::NAD as u128, low).ok())
                .flatten()
                .and_then(|ratio| ratio.checked_sub(crate::constants::NAD as u128))
                .ok_or(ErrorCode::MarketMathOverflow)?;
            require!(
                distance <= SEED_COMPOUND_MAX_PRICE_DISTANCE_NAD,
                ErrorCode::SlippageExceeded
            );
        }
        self.checkpoint_junior_seed()?;
        let receipt = self.preview_add_liquidity_with(
            self.base_side.fees.junior.seed_swap_amount,
            self.quote_side.fees.junior.seed_swap_amount,
            prefix,
        )?;
        // A rolled-over generation's first entry brings more than
        // `JUNIOR_MIN_PERMANENT_RECEIPTS` shares, as `enter` requires, so it
        // opens unpadded at one receipt per share.
        if self.tranches.junior_receipt_supply == 0 && self.tranches.generation > 0 {
            require_gt!(
                receipt.srlp_amount,
                crate::constants::JUNIOR_MIN_PERMANENT_RECEIPTS,
                ErrorCode::InsufficientLiquidity
            );
        }
        for (asset, amount) in [
            (MarketAsset::Base, receipt.base_reserve_credit),
            (MarketAsset::Quote, receipt.quote_reserve_credit),
        ] {
            let fees = &mut self.side_mut(asset).fees;
            fees.junior.seed_swap_amount = fees
                .junior
                .seed_swap_amount
                .checked_sub(amount)
                .ok_or(ErrorCode::UnbackedFeeLiability)?;
            fees.swap_fee_liability = fees
                .swap_fee_liability
                .checked_sub(amount)
                .ok_or(ErrorCode::UnbackedFeeLiability)?;
            fees.swap_fee_custody_balance = fees
                .swap_fee_custody_balance
                .checked_sub(amount)
                .ok_or(ErrorCode::UnbackedFeeLiability)?;
        }
        let funded = self.add_liquidity_with(receipt.base_reserve_credit, receipt.quote_reserve_credit, prefix)?;
        require_eq!(funded.srlp_amount, receipt.srlp_amount, ErrorCode::BrokenInvariant);
        self.tranches.enter_permanent(funded.srlp_amount, funded.srlp_supply)?;
        self.synchronize_tranche_income();
        Ok(funded)
    }
}
