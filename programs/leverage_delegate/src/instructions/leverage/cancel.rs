use super::*;

#[derive(Accounts)]
#[instruction(args: CancelLeverageOrderArgs)]
pub struct CancelLeverageOrder<'info> {
    #[account(
        mut,
        close = owner,
        seeds = [
            ORDER_SEED_PREFIX,
            order.position.as_ref(),
            owner.key().as_ref(),
            &args.order_id.to_le_bytes(),
        ],
        bump = order.bump,
        constraint = order.owner == owner.key() @ LeverageDelegateError::InvalidOrder,
    )]
    pub order: Box<Account<'info, LeverageOrder>>,
    #[account(mut)]
    pub owner: Signer<'info>,
}

impl<'info> CancelLeverageOrder<'info> {
    pub fn handle_cancel(_ctx: Context<Self>) -> Result<()> {
        Ok(())
    }
}

/// Closes an exit order whose position no longer exists. Anyone may call it:
/// the order can never execute, and its rent returns to its owner.
#[derive(Accounts)]
pub struct CloseOrphanedLeverageOrder<'info> {
    #[account(mut, close = owner)]
    pub order: Box<Account<'info, LeverageOrder>>,
    /// CHECK: The order's owner, who receives its rent.
    #[account(mut, address = order.owner @ LeverageDelegateError::InvalidOrder)]
    pub owner: UncheckedAccount<'info>,
    /// CHECK: The order's position. Dusk owns every open position, parked
    /// payouts included, and closing one returns the address to the system
    /// program.
    #[account(
        address = order.position @ LeverageDelegateError::InvalidOrder,
        constraint = *leverage_position.owner == anchor_lang::system_program::ID
            && leverage_position.data_is_empty() @ LeverageDelegateError::PositionStillOpen,
    )]
    pub leverage_position: UncheckedAccount<'info>,
}

impl<'info> CloseOrphanedLeverageOrder<'info> {
    pub fn handle_close(_ctx: Context<Self>) -> Result<()> {
        Ok(())
    }
}
