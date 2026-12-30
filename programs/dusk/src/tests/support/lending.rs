pub(crate) use preview::NewPositionPreviewContext;

impl Market {
    /// Records `collateral` as one debt side's aggregate contribution, valued
    /// at the current symmetric EMA as positions written at
    /// that price would be.
    pub fn set_global_health_contribution_at_current_price(&mut self, debt_asset: MarketAsset, collateral: u64) {
        let collateral_asset = debt_asset.opposite();
        let collateral_nad = self
            .normalize_amount(collateral as u128, self.side(collateral_asset).asset_decimals)
            .unwrap();
        let price_e18 = self.pessimistic_collateral_price_e18(collateral_asset, &self.risk, false);
        let value_nad = crate::math::Price::value_at(collateral_nad, price_e18, crate::math::Rounding::Down).unwrap();
        match debt_asset {
            MarketAsset::Base => {
                self.debt.global_health_quote_contribution_for_base_debt = collateral;
                self.debt.global_health_quote_value_for_base_debt_nad = value_nad;
            }
            MarketAsset::Quote => {
                self.debt.global_health_base_contribution_for_quote_debt = collateral;
                self.debt.global_health_base_value_for_quote_debt_nad = value_nad;
            }
        }
    }

    /// Liquidation capacity divided by debt, in basis points, for protection
    /// orders. Uses the same linear collateral valuation as borrow liquidation.
    /// Debt-free sides return u64::MAX. Call update before observing this value.
    pub fn borrow_protection_health_bps(&self, position: &BorrowPosition, asset: MarketAsset) -> Result<u64> {
        self.borrow_protection_health_bps_with_credit(position, asset, position.collateral(asset.opposite()))
    }

    pub fn is_position_liquidatable(&self, borrow_position: &BorrowPosition, debt_asset: MarketAsset) -> Result<bool> {
        self.is_position_liquidatable_with_risk_and_credit(
            borrow_position,
            debt_asset,
            borrow_position.collateral(debt_asset.opposite()),
            &self.current_risk()?,
        )
    }

    pub fn deposit_collateral(
        &mut self,
        borrow_position: &mut BorrowPosition,
        market_asset: MarketAsset,
        collateral_credit: u64,
    ) -> Result<CollateralReceipt> {
        self.deposit_collateral_with_fee(
            borrow_position,
            market_asset,
            collateral_credit,
            LeverageCollateralFee::default(),
        )
    }

    pub fn repay(
        &mut self,
        borrow_position: &mut BorrowPosition,
        repay_asset: MarketAsset,
        repay_credit: u64,
    ) -> Result<DebtReceipt> {
        self.repay_with_finalization_and_fee(
            borrow_position,
            repay_asset,
            repay_credit,
            LeverageCollateralFee::default(),
            None,
        )
    }

    pub(crate) fn is_position_liquidatable_with_risk(
        &self,
        borrow_position: &BorrowPosition,
        debt_asset: MarketAsset,
        risk: &Risk,
    ) -> Result<bool> {
        self.is_position_liquidatable_with_risk_and_credit(
            borrow_position,
            debt_asset,
            borrow_position.collateral(debt_asset.opposite()),
            risk,
        )
    }

    pub(crate) fn liquidation_collateral_value_nad(
        &self,
        collateral_asset: MarketAsset,
        collateral_amount: u64,
        risk: &Risk,
    ) -> Result<u128> {
        if collateral_amount == 0 {
            return Ok(0);
        }
        let collateral_amount_nad =
            self.normalize_amount(collateral_amount as u128, self.side(collateral_asset).asset_decimals)?;
        let (geometry, point, direction) = self
            .pessimistic_concentrated_curve(collateral_asset, risk, false)?
            .ok_or(ErrorCode::BrokenInvariant)?;
        geometry
            .quote_exact_in(point, collateral_amount_nad, direction)
            .map(|quote| quote.amount_out)
    }
}

// Legacy bucket vectors are retained for accounting replay.
impl DailyBorrowBucket {
    pub fn record_borrow(&mut self, amount: u64, limit: u64, current_slot: u64, period_ms: u64) -> Result<()> {
        self.decay_to_slot(limit, current_slot, period_ms)?;
        let next_bucket = self
            .borrowed_bucket
            .checked_add(amount)
            .ok_or(ErrorCode::MarketMathOverflow)?;
        require_gte!(limit, next_bucket, ErrorCode::DailyLimitExceeded);
        self.borrowed_bucket = next_bucket;
        Ok(())
    }

    /// Repaid funding frees today's capacity again. Subtracting before the
    /// next decay gives the same bucket as decaying first: both equal
    /// max(0, bucket - released - repaid).
    pub fn record_repayment(&mut self, principal: u64) {
        self.borrowed_bucket = self.borrowed_bucket.saturating_sub(principal);
    }

    pub fn remaining(&self, limit: u64, current_slot: u64, period_ms: u64) -> Result<u64> {
        let mut decayed = *self;
        decayed.decay_to_slot(limit, current_slot, period_ms)?;
        Ok(limit.saturating_sub(decayed.borrowed_bucket))
    }
}
