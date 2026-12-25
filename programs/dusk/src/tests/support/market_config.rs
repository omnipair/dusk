impl Market {
    /// A zeroed market at the current layout, the only layout the program
    /// reads. Fixtures start here: `Market::default()` has version 0, which
    /// every amount conversion rejects.
    /// A market captured before the hLP funding limit, with the fields
    /// `extend_market` appends: the limit, and a zero oracle ceiling loss.
    pub(crate) fn from_capture(bytes: &[u8]) -> Self {
        let mut data = bytes.to_vec();
        data.extend(Self::appended_fields(&data).unwrap().try_to_vec().unwrap());
        data.extend([0_u8; 16]);
        Self::try_deserialize(&mut data.as_slice()).unwrap()
    }

    pub(crate) fn current_layout() -> Self {
        Self { version: crate::constants::MARKET_LAYOUT_VERSION, ..Self::default() }
    }

    /// Checkpoint all elapsed state under the old parameters, apply every
    /// family as one atomic change, enforce available liquidity, and then
    /// advance the revision of each family that changed.
    /// Any failure leaves the market untouched.
    pub(crate) fn execute_parameter_updates(
        &mut self,
        updates: &[MarketParameterUpdate],
        current_slot: u64,
    ) -> Result<()> {
        self.execute_parameter_updates_inner(updates, current_slot)
    }

    /// Attempts the announced ramp once per slot from `slot` until it
    /// completes, requiring every step to be admitted, and returns the slot
    /// of the final step. Each attempt applies at most
    /// `MAX_CONCENTRATION_RAMP_STEP_SLOTS` of schedule progress, so a ramp
    /// whose window has already elapsed still takes several attempts.
    pub(crate) fn complete_concentration_ramp(&mut self, mut slot: u64) -> u64 {
        loop {
            assert!(
                self.advance_concentration_ramp(slot).unwrap(),
                "ramp step rejected at slot {slot}"
            );
            if !self.amm.concentration_ramp.active {
                return slot;
            }
            slot += 1;
        }
    }
}
