use super::*;

/// Replaces the owner's rule.
#[derive(Accounts)]
pub struct UpdateFeeOrder<'info> {
    pub owner: Signer<'info>,
    #[account(mut, has_one = owner @ LeverageDelegateError::InvalidOrder)]
    pub order: Box<Account<'info, FeeOrder>>,
}

impl<'info> UpdateFeeOrder<'info> {
    pub fn handle(ctx: Context<'_, '_, '_, 'info, Self>, rule: FeeOrderRule) -> Result<()> {
        rule.validate()?;
        rule.write(&mut ctx.accounts.order);
        Ok(())
    }
}
