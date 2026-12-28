pub const ORDER_SEED_PREFIX: &[u8] = b"leverage_order";
pub const EXECUTOR_INCENTIVE_BPS: u64 = 500;
pub const ORDER_KIND_TAKE_PROFIT: u8 = 1;
pub const ORDER_KIND_STOP_LOSS: u8 = 2;
pub const HLP_ORDER_SEED_PREFIX: &[u8] = b"hlp_order";
pub const HLP_ORDER_KIND_STOP_LOSS: u8 = 1;
pub const HLP_ORDER_KIND_STOP_RATE: u8 = 2;
pub const HLP_ORDER_STATUS_ACTIVE: u8 = 0;
pub const HLP_ORDER_STATUS_CANCELLED: u8 = 1;
pub const HLP_ORDER_STATUS_EXECUTED: u8 = 2;
pub const ENTRY_ORDER_SEED_PREFIX: &[u8] = b"leverage_entry_order";
/// Additional protocol service fee on successful voluntary order execution.
pub const ORDER_PROTOCOL_FEE_BPS: u64 = 10;

pub const PROTECTION_ORDER_SEED_PREFIX: &[u8] = b"protection_order";

pub const FEE_ORDER_SEED_PREFIX: &[u8] = b"fee_order";
/// Claim the fees and add them back to the pool as the owner's srLP.
pub const FEE_ORDER_ACTION_REINVEST: u8 = 1;
/// Claim the fees, swap them into the market's base token and send it to the owner.
pub const FEE_ORDER_ACTION_CONVERT_TO_BASE: u8 = 2;
/// Claim the fees, swap them into the market's quote token and send it to the owner.
pub const FEE_ORDER_ACTION_CONVERT_TO_QUOTE: u8 = 3;
/// Largest executor share of each claimed token: 1%.
pub const MAX_FEE_ORDER_KEEPER_BPS: u16 = 100;
/// Largest slippage or spot/EMA gap an owner may allow: 10%.
pub const MAX_FEE_ORDER_TOLERANCE_BPS: u16 = 1_000;
/// Atoms of the coarser token a fee order's swap allows for Dusk's rounding:
/// one for the fee, up to four for each vault's settlement (an atom and three
/// valuation units when a token has the market's full amount precision), one
/// for the output, and two to spare. Twelve cover every price; eight fall
/// short on two 18-decimal tokens near parity.
pub const SWAP_ROUNDING_UNITS: u128 = 12;
