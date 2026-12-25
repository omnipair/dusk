use anchor_lang::{prelude::*, system_program};

use crate::state::Market;

/// Appends to a market account the fields added after it was created: the
/// daily hLP funding limit, which starts at the market's daily borrow limit,
/// and the oracle ceiling's loss record, which starts at zero.
/// Anyone may call it, once per market; the payer funds the extra rent. This
/// program cannot read an older market until it runs.
#[derive(Accounts)]
pub struct ExtendMarket<'info> {
    /// CHECK: a market account laid out before `hlp_funding_limit`. The owner
    /// is this program; the handler checks the discriminator and length.
    #[account(mut, owner = crate::ID)]
    pub market: UncheckedAccount<'info>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub system_program: Program<'info, System>,
}

impl ExtendMarket<'_> {
    pub fn handle(ctx: Context<Self>) -> Result<()> {
        let market = ctx.accounts.market.to_account_info();
        let new_len = 8 + Market::INIT_SPACE;
        let old_len = new_len - Market::APPENDED_SPACE;
        let appended = Market::appended_fields(&market.try_borrow_data()?)?;
        let rent = Rent::get()?.minimum_balance(new_len).saturating_sub(market.lamports());
        if rent > 0 {
            system_program::transfer(
                CpiContext::new(
                    ctx.accounts.system_program.to_account_info(),
                    system_program::Transfer {
                        from: ctx.accounts.payer.to_account_info(),
                        to: market.clone(),
                    },
                ),
                rent,
            )?;
        }
        market.realloc(new_len, true)?;
        let mut data = market.try_borrow_mut_data()?;
        // The loss record after it stays at the zeroes `realloc` wrote.
        appended.serialize(&mut &mut data[old_len..])?;
        Ok(())
    }
}
