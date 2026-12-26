use anchor_lang::prelude::*;

/// An LP's standing rule for the swap fees their srLP earns. The order's own
/// address is the fee agent: the LP points both of their srLP yield accounts'
/// recipient at it. When the rule holds, a keeper has the agent claim the
/// fees and either add them back to the pool as srLP for the LP (reinvest) or
/// swap them into one of the market's tokens and send it to the LP (convert).
/// The LP's srLP never leaves their wallet. Pointing the recipient back at
/// themselves in Dusk stops the order without this program.
#[account]
#[derive(InitSpace)]
pub struct FeeOrder {
    pub owner: Pubkey,
    pub market: Pubkey,
    /// `FEE_ORDER_ACTION_*`.
    pub action: u8,
    /// Smallest claim worth executing, valued in quote atoms at the risk EMA
    /// price.
    pub min_claim_quote: u64,
    /// Slots that must pass between two executions.
    pub min_interval_slots: u64,
    pub last_executed_slot: u64,
    /// Executions only while the risk EMA price (quote per base, 1e18 scale)
    /// is inside this band; zero leaves a side open.
    pub min_price_e18: u128,
    pub max_price_e18: u128,
    /// The pool's latest marginal price may differ from the risk EMA price by
    /// at most this share, so a pushed pool cannot fill the order.
    pub max_spot_ema_gap_bps: u16,
    /// A swap must return at least its value at the risk EMA price less this
    /// share; a deposit must mint at least its proportional srLP less it.
    pub slippage_bps: u16,
    /// The executor's share of each claimed token, at most
    /// `MAX_FEE_ORDER_KEEPER_BPS`.
    pub keeper_fee_bps: u16,
    /// Unix time after which the order no longer executes; zero never expires.
    pub expires_at: i64,
    pub bump: u8,
}
