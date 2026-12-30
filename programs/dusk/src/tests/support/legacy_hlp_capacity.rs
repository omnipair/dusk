// Frozen reference for historical admission comparisons. No instruction calls this.
impl Market {
    /// The funding a vault holds to hedge `amount` of its target asset at the
    /// symmetric EMA price. A vault hedges on the pool's ownership basis: the
    /// priced curve plus what lies off it (the unpriced remainder of paid
    /// funding and a frozen vault's carve-outs). That difference is stored and
    /// no swap moves it, so it is carried from the curve's point at the spot
    /// price to its point at the EMA, where the basis's ratio sizes the hedge.
    /// A swap in the same transaction moves neither the EMA nor the carry; at
    /// an EMA equal to the spot price this is the deposit's own sizing.
    pub(crate) fn hlp_funding_at_ema(&self, target: MarketAsset, amount: u64) -> Result<u64> {
        let basis = self.hlp_basis_at_ema(target)?;
        self.hlp_funding_on_basis(target, amount, basis)
    }

    /// The ownership basis `hlp_funding_at_ema` sizes a hedge on, as
    /// `(target, borrowed)` reserves in market amount units.
    pub(crate) fn hlp_basis_at_ema(&self, target: MarketAsset) -> Result<(u128, u128)> {
        if self.oracle.policy.lambda_bps > 0 {
            // An oracle-guided market: an oracle report moves its price
            // without moving reserves, which the curve's geometry would
            // magnify. Count the deposit at its value at the symmetric EMA
            // price instead (decided with the user, 2026-12-24).
            let price = match target {
                MarketAsset::Base => self.risk.base_price_ema_e18,
                MarketAsset::Quote => self.risk.quote_price_ema_e18,
            };
            require!(price > 0, ErrorCode::InvalidSettlementPrice);
            return Ok((crate::constants::PRICE_SCALE, price));
        }
        let ema = self.risk.base_price_ema_e18;
        let cache = self.amm.concentrated_curve_cache;
        let geometry = cache.geometry()?;
        let spot = self
            .current_concentrated_spot_price_e18()?
            .ok_or(ErrorCode::InsufficientLiquidity)?;
        let at_spot = geometry.point_at_price_e18_prevalidated(spot, cache.tail_liquidity)?;
        let at_ema = geometry.point_at_price_e18_prevalidated(ema, cache.tail_liquidity)?;
        let (basis_base, basis_quote) = self.integrated_curve_state_nad()?.ownership_basis()?;
        let carry = |ema: u128, basis: u128, spot: u128| -> Result<u128> {
            let signed = |value: u128| i128::try_from(value).map_err(|_| ErrorCode::MarketMathOverflow);
            let value = signed(ema)?
                .checked_add(signed(basis)?)
                .and_then(|value| value.checked_sub(signed(spot).ok()?))
                .ok_or(ErrorCode::MarketMathOverflow)?;
            u128::try_from(value).map_err(|_| ErrorCode::InsufficientLiquidity.into())
        };
        let base = carry(at_ema.base_reserve, basis_base, at_spot.base_reserve)?;
        let quote = carry(at_ema.quote_reserve, basis_quote, at_spot.quote_reserve)?;
        let (target_reserve, borrowed_reserve) = match target {
            MarketAsset::Base => (base, quote),
            MarketAsset::Quote => (quote, base),
        };
        require!(target_reserve > 0, ErrorCode::InsufficientLiquidity);
        Ok((target_reserve, borrowed_reserve))
    }

    /// The funding a hedge of `amount` takes on `basis` (see `hlp_basis_at_ema`).
    pub(crate) fn hlp_funding_on_basis(&self, target: MarketAsset, amount: u64, basis: (u128, u128)) -> Result<u64> {
        let (target_reserve, borrowed_reserve) = basis;
        let amount_nad = self.normalize_amount(u128::from(amount), self.side(target).asset_decimals)?;
        let funding_nad = mul_div_u128(amount_nad, borrowed_reserve, target_reserve)?;
        self.denormalize_amount_floor(funding_nad, self.side(target.opposite()).asset_decimals)
    }
}
