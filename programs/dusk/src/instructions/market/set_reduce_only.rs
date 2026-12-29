use anchor_lang::prelude::*;

use crate::{
    constants::*,
    errors::ErrorCode,
    events::{MarketEventMetadata, MarketReduceOnlyUpdated, OutflowCapUpdated},
    state::{FutarchyAuthority, Market},
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct SetMarketReduceOnlyArgs {
    /// `None` leaves the flag as it is.
    pub reduce_only: Option<bool>,
    /// Stops every outflow that adds risk or removes assets; swaps and
    /// borrower liquidations keep running. `None` leaves it as it is.
    pub withdrawals_paused: Option<bool>,
    /// Futarchy authority only: clears the operator's absolute outflow cap,
    /// so the protocol share applies alone.
    pub clear_operator_cap: bool,
}

#[event_cpi]
#[derive(Accounts)]
pub struct SetMarketReduceOnly<'info> {
    #[account(
        mut,
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,

    #[account(
        seeds = [FUTARCHY_AUTHORITY_SEED_PREFIX],
        bump = futarchy_authority.bump
    )]
    pub futarchy_authority: Box<Account<'info, FutarchyAuthority>>,

    /// A guardian (may only switch guards on) or the futarchy authority.
    pub authority_signer: Signer<'info>,
}

/// Flags after a guard update: the futarchy authority sets them; a guardian
/// may only switch each one on, so a stolen guardian key can freeze, never
/// unfreeze.
pub(crate) fn guarded_flag(current: bool, requested: Option<bool>, is_authority: bool) -> bool {
    match requested {
        None => current,
        Some(requested) if is_authority => requested,
        Some(requested) => current || requested,
    }
}

/// `Some(true)` for the futarchy authority, `Some(false)` for a listed
/// guardian.
pub(crate) fn guard_role(signer: Pubkey, futarchy_authority: &FutarchyAuthority) -> Option<bool> {
    if signer == futarchy_authority.authority {
        Some(true)
    } else if futarchy_authority.is_guardian(signer) {
        Some(false)
    } else {
        None
    }
}

impl<'info> SetMarketReduceOnly<'info> {
    pub fn validate(&self) -> Result<()> {
        Ok(())
    }

    pub fn handle_set(ctx: Context<Self>, args: SetMarketReduceOnlyArgs) -> Result<()> {
        let SetMarketReduceOnly {
            market,
            futarchy_authority,
            authority_signer,
            ..
        } = ctx.accounts;
        let is_authority = guard_role(authority_signer.key(), futarchy_authority).ok_or(ErrorCode::InvalidGuardian)?;
        require!(is_authority || !args.clear_operator_cap, ErrorCode::InvalidGuardian);

        market.reduce_only = guarded_flag(market.reduce_only, args.reduce_only, is_authority);
        market.outflow.withdrawals_paused =
            guarded_flag(market.outflow.withdrawals_paused, args.withdrawals_paused, is_authority);
        if args.clear_operator_cap {
            market.advance_outflow_to(Clock::get()?.slot)?;
            market.invalidate_pending_outflow_caps()?;
            market.outflow.sides[0].operator_cap = 0;
            market.outflow.sides[1].operator_cap = 0;
            emit_cpi!(OutflowCapUpdated {
                market: market.key(),
                base_amount: 0,
                quote_amount: 0,
                metadata: MarketEventMetadata::new(authority_signer.key(), market.key())?,
            });
        }

        emit_cpi!(MarketReduceOnlyUpdated {
            market: market.key(),
            reduce_only: market.reduce_only,
            withdrawals_paused: market.outflow.withdrawals_paused,
            metadata: MarketEventMetadata::new(authority_signer.key(), market.key())?,
        });

        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct LowerOutflowCapArgs {
    pub base_amount: Option<u64>,
    pub quote_amount: Option<u64>,
}

/// The operator lowers its absolute daily outflow cap at once. Raising it
/// (or clearing it) is an `OutflowCap` parameter change with the operator
/// notice; the futarchy authority may also clear it.
#[event_cpi]
#[derive(Accounts)]
pub struct LowerOutflowCap<'info> {
    pub operator: Signer<'info>,
    #[account(
        mut,
        constraint = market.assert_current_version().is_ok() @ ErrorCode::InvalidVersion,
        seeds = [
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        bump = market.bump
    )]
    pub market: Box<Account<'info, Market>>,
}

impl LowerOutflowCap<'_> {
    pub fn handle(ctx: Context<Self>, args: LowerOutflowCapArgs) -> Result<()> {
        let market = &mut ctx.accounts.market;
        require!(
            market.operator.authority != Pubkey::default(),
            ErrorCode::InvalidOperator
        );
        require_keys_eq!(
            ctx.accounts.operator.key(),
            market.operator.authority,
            ErrorCode::InvalidOperator
        );
        market.lower_outflow_operator_caps([args.base_amount, args.quote_amount], Clock::get()?.slot)?;
        emit_cpi!(OutflowCapUpdated {
            market: market.key(),
            base_amount: market.outflow.sides[0].operator_cap,
            quote_amount: market.outflow.sides[1].operator_cap,
            metadata: MarketEventMetadata::new(ctx.accounts.operator.key(), market.key())?,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    include!("../../tests/instructions/market/set_reduce_only.rs");
}
