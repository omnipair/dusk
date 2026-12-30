impl SwapRequest {
    // Counterfactual models supply their own hLP legs and fees. They must
    // start with the original ordinary execution, without a second route.
    pub(crate) fn prepare_ordinary_reference(self, market: &mut Market) -> Result<Box<PreparedSwap>> {
        self.prepare_book(market, SwapCashPolicy::Spot, false)
    }
}
