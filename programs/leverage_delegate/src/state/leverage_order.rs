use anchor_lang::prelude::*;

#[account]
#[derive(InitSpace)]
pub struct LeverageOrder {
    pub owner: Pubkey,
    pub market: Pubkey,
    pub position: Pubkey,
    pub open_curve_revision: u64,
    pub order_id: u64,
    pub kind: u8,
    /// Symmetric EMA threshold in whole debt tokens per collateral token, scaled by NAD.
    pub trigger_price_nad: u64,
    pub close_bps: u16,
    /// Minimum owner credit in debt-token atoms. Zero marks an order awaiting
    /// owner reauthorization. This occupies the former staged margin field.
    pub min_owner_payout: u64,
    pub staged_collateral_amount: u64,
    pub staged_remaining_collateral_amount: u64,
    pub staged_remaining_debt_shares: u128,
    pub staged_remaining_debt_principal: u128,
    pub staged_owner_token_account: Pubkey,
    pub staged_owner_balance: u64,
    pub staged_fee_recipient: Pubkey,
    pub staged_fee_balance: u64,
    pub staged_executor_token_account: Pubkey,
    pub staged_executor_balance: u64,
    pub staged_output_mint: Pubkey,
    pub staged_output_amount: u64,
    pub staged_protocol_fee_debit: u64,
    pub staged_protocol_fee_credit: u64,
    pub staged_executor_credit: u64,
    /// Executed collateral-sale value in debt tokens, before debt repayment.
    pub staged_execution_value: u64,
    pub bump: u8,
    /// Slot of the owner's latest create or update. Execution requires it to
    /// be no earlier than the Dusk delegation's `granted_slot`.
    pub authorized_slot: u64,
}

impl LeverageOrder {
    pub fn assert_position_generation(
        &self,
        position: &dusk::state::LeveragePosition,
    ) -> Result<()> {
        require_eq!(
            self.open_curve_revision,
            position.open_curve_revision,
            crate::errors::LeverageDelegateError::InvalidOrder
        );
        Ok(())
    }

    /// Reject an order authorized under an earlier delegation grant.
    pub fn assert_current_grant(&self, delegation: &dusk::state::LeverageDelegation) -> Result<()> {
        require_gte!(
            self.authorized_slot,
            delegation.granted_slot,
            crate::errors::LeverageDelegateError::InvalidOrder
        );
        Ok(())
    }
}
