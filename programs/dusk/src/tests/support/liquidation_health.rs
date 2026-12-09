impl LiquidationHealth {
    /// The former emergency band (equity at most 70% of maintenance). Emergency
    /// settlement now opens only at EMA insolvency (Nemesis R2-LEV-01); the
    /// band remains for the liquidation economics analyses.
    pub fn emergency_allowed(&self) -> Result<bool> {
        self.validate()?;
        Ok(self.debt > 0
            && (self.debt >= self.collateral_value
                || u128::from(self.collateral_value - self.debt) * u128::from(BPS_DENOMINATOR) * 100
                    <= u128::from(self.collateral_value) * u128::from(self.maintenance_bps) * 70))
    }
}
