use anchor_lang::prelude::*;

/// A prepaid, recurring authorization. Future debt on this position is covered
/// until expiry or cancellation, subject to the remaining LP budget.
#[account]
#[derive(InitSpace)]
pub struct ProtectionOrder {
    pub owner: Pubkey,
    pub market: Pubkey,
    pub position: Pubkey,
    pub position_owner: Pubkey,
    pub lp_mint: Pubkey,
    pub custody_lp_account: Pubkey,
    pub order_id: u64,
    /// 0: borrow repayment; 1: borrow collateral donation; 2: leverage repayment.
    pub action: u8,
    pub debt_asset: u8,
    pub active: bool,
    pub remaining_lp: u64,
    pub max_lp_per_execution: u64,
    pub max_payment_per_execution: u64,
    pub trigger_health_bps: u64,
    pub target_health_bps: u64,
    /// Minimum gross payment per LP smallest unit, scaled by 1e9.
    pub min_payment_per_lp_nad: u64,
    pub keeper_fee_bps: u16,
    pub expires_at: i64,
    pub bump: u8,
}

impl ProtectionOrder {
    /// Whether an execution that moved health from `before` to `after` may
    /// settle. Health must improve and reach the target, except that an
    /// execution spending a whole per-execution allowance only has to improve
    /// it: the maximum payment, or the most LP the order may burn now. In a
    /// large price move one capped payment cannot restore the target, and
    /// refusing it would leave the funded position to liquidation.
    /// `remaining_lp` must still be the budget from before this execution.
    /// `payment_amount` is the measured debit, not the keeper's request: a
    /// repayment CPI can debit less than requested, and an unspent allowance
    /// must not count as spending the per-execution cap. `payment_slack` is
    /// how far below the cap a whole-allowance debit can land: Dusk burns
    /// whole debt shares, so repaying the cap can debit up to one share less
    /// (Nemesis R4-LEV-04).
    pub fn accepts_health(
        &self,
        before: u64,
        after: u64,
        lp_amount: u64,
        payment_amount: u64,
        payment_slack: u64,
    ) -> bool {
        let spends_cap = payment_amount.saturating_add(payment_slack)
            >= self.max_payment_per_execution
            || lp_amount == self.max_lp_per_execution.min(self.remaining_lp);
        after > before && (after >= self.target_health_bps || spends_cap)
    }
}
