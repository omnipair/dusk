use anchor_lang::prelude::*;

// GLOBAL CONSTANTS
/// NAD: Nine-decimal fixed point unit (1e9 scaling), similar to WAD (1e18) by Maker.
#[constant]
pub const NAD: u64 = 1_000_000_000;
#[constant]
pub const NAD_DECIMALS: u8 = 9;
/// Fixed-point scale of every price: quote units per base unit, both at the
/// market amount scale, as a `u128` with eighteen decimals (`*_e18`). Every
/// price conversion (`math::price`) reads it from here. Rates, ratios and
/// weights stay NAD.
#[constant]
pub const PRICE_SCALE: u128 = 1_000_000_000_000_000_000_u128;
#[constant]
pub const PRICE_DECIMALS: u8 = 18;
const _: () = assert!(10_u128.pow(PRICE_DECIMALS as u32) == PRICE_SCALE);
/// Lowest price a market may launch at: 1e-12 quote per whole base token, at
/// `PRICE_SCALE`. Market creation checks a bootstrap price and the first
/// deposit checks the price it seeds; later trades may leave this range.
#[constant]
pub const MIN_LAUNCH_PRICE_E18: u128 = 1_000_000;
/// Highest price a market may launch at: 1e12 quote per whole base token, at
/// `PRICE_SCALE`. Reciprocals of every launch price keep at least six
/// significant digits.
#[constant]
pub const MAX_LAUNCH_PRICE_E18: u128 = 1_000_000_000_000_000_000_000_000_000_000_u128;
const _: () = assert!(MIN_LAUNCH_PRICE_E18 * MAX_LAUNCH_PRICE_E18 == PRICE_SCALE * PRICE_SCALE);
/// Largest distance, in bps of the bootstrap price, between that price and
/// the price a first deposit seeds. The quote must also pay the base's cost
/// at the bootstrap price to the atom; for a dust deposit one atom is a large
/// share of that cost, and this bound refuses it.
pub const FIRST_DEPOSIT_PRICE_TOLERANCE_BPS: u16 = 10;
/// Largest distance, in bps of the oracle price, between that price and the
/// price a guided market's first deposit seeds. The preview sizes the deposit
/// at the oracle price with its quote rounded up to a whole atom; on a dust
/// deposit that atom can be many times its cost, and this bound refuses it.
/// Only that rounding moves the seeded price, so any deposit costing at least
/// 100 quote atoms passes.
pub const GUIDED_FIRST_DEPOSIT_PRICE_TOLERANCE_BPS: u16 = 100;
/// Fewest decimals a market counts token amounts in. A market's amount scale
/// is the largest of this, its base decimals and its quote decimals. Three
/// decimals beyond NAD give each atom of a nine-decimal token 1,000 internal
/// units, so payouts, which floor to whole atoms, absorb the few units of
/// rounding that rebuilding a concentrated curve from reserves can leave.
/// Rates and ratios remain NAD; prices use `PRICE_SCALE`.
#[constant]
pub const MIN_AMOUNT_DECIMALS: u8 = 12;
const _: () = assert!(MIN_AMOUNT_DECIMALS >= NAD_DECIMALS);
/// Most decimals a market's amount scale may exceed its lower-precision mint
/// by. `u64::MAX * 10^19` fits a u128, so every token amount of either mint
/// is exact at that scale. Wider gaps leave only a narrow band of usable
/// deposit sizes, and from 29 no first deposit can seed the market. Each
/// mint's own decimals are not capped.
pub const MAX_AMOUNT_SCALE_GAP: u8 = 19;
const _: () = assert!(MIN_AMOUNT_DECIMALS <= MAX_AMOUNT_SCALE_GAP);
const _: () = assert!((u64::MAX as u128)
    .checked_mul(10_u128.pow(MAX_AMOUNT_SCALE_GAP as u32))
    .is_some());
/// Fee/yield growth indexes use a full unsigned share-width fractional scale.
/// Because LP supply is `u64`, every distributor remainder is strictly below
/// one raw token atom: `remainder < supply < 2^64`.
pub const YIELD_GROWTH_SCALE_Q64: u128 = 1_u128 << 64;
pub const YIELD_GROWTH_FRACTION_MASK_Q64: u128 = YIELD_GROWTH_SCALE_Q64 - 1;
#[constant]
pub const BPS_DENOMINATOR: u16 = 10_000;
/// Initial DAO share of base swap fees and paid interest. Governance can
/// override both. The liquidation fee is wholly protocol revenue.
#[constant]
pub const DEFAULT_PROTOCOL_REVENUE_SHARE_BPS: u16 = 2_000;
const _: () = assert!(DEFAULT_PROTOCOL_REVENUE_SHARE_BPS <= BPS_DENOMINATOR);
/// Highest protocol share of a swap's base fee governance can set: below
/// half. A depth refill step gives away at most half of the base fee that
/// funds it, and never more than the LPs' share of it, so with the protocol
/// taking under half, the LPs keep more of every fee than its step can cost
/// them. Every writer of `RevenueShare::swap_bps` enforces it.
pub const MAX_PROTOCOL_SWAP_SHARE_BPS: u16 = 4_999;
const _: () = assert!(DEFAULT_PROTOCOL_REVENUE_SHARE_BPS <= MAX_PROTOCOL_SWAP_SHARE_BPS);
const _: () = assert!(2 * MAX_PROTOCOL_SWAP_SHARE_BPS < BPS_DENOMINATOR);
#[constant]
pub const MAX_COLLATERAL_FACTOR_BPS: u16 = 8_500;
#[constant]
pub const LTV_BUFFER_BPS: u16 = 500;
/// Absolute cap shared by the three configurable swap-fee components.
/// Their configured component caps must also sum to no more than this value.
#[constant]
pub const MAX_PARAMETER_FEE_BPS: u16 = 5_000;
/// Minimum base swap fee of a concentrated curve. On bands up to a 5,000 bps
/// core and a 10,000 bps fade it exceeds the round-trip excess that curve
/// reconstruction leaves at the minimum tail share once the smaller side holds
/// 10^8 atoms. Wider bands can return a few atoms past it: 11 on a trade of
/// 1,178,105 (0.09 bps) at a 47,662 bps core, with the fee on both legs.
#[constant]
pub const MIN_CONCENTRATED_SWAP_FEE_BPS: u16 = 1;
#[constant]
pub const MAX_REFERRAL_INTEREST_SHARE_BPS: u16 = BPS_DENOMINATOR;
#[constant]
pub const LIQUIDATION_CLOSE_FACTOR_BPS: u16 = 5_000;
#[constant]
pub const LIQUIDATION_INCENTIVE_BPS: u16 = 100;
#[constant]
pub const LIQUIDATION_MAX_INCENTIVE_BPS: u16 = 500;
/// Keeper reward of the removed permissionless lending-auction floor, kept
/// only for the benchmark and historical analyses; no instruction pays it.
#[constant]
pub const LIQUIDATION_BACKSTOP_CALLER_BPS: u16 = 50;
/// Caller reward for closing a terminal hLP vault, paid from recovered funding
/// interest so it cannot increase the bad-debt waterfall.
#[constant]
pub const HLP_TERMINAL_CALLER_BPS: u16 = LIQUIDATION_BACKSTOP_CALLER_BPS;
/// External bids have this fixed window before the permissionless internal
/// unwind becomes executable.
#[constant]
pub const LIQUIDATION_AUCTION_DURATION_SECONDS: i64 = 5 * 60;
/// How far an authenticated oracle publish time may run ahead of the cluster
/// clock and still be read as clock skew (at zero age) rather than rejected.
/// Kept small: Pyth sequences are publish times, so a forward time briefly
/// raises the replay floor for later observations.
#[constant]
pub const ORACLE_FUTURE_TIMESTAMP_TOLERANCE_SECONDS: i64 = 2;
#[constant]
pub const MARKET_CREATION_FEE_LAMPORTS: u64 = 200_000_000; // 0.2 SOL
/// Economic timers use a deterministic nominal slot cadence instead of the
/// leader-influenced `Clock.unix_timestamp`. Solana's 200 ms slot rollout is
/// separate from Alpenglow's finality change. Revisit this protocol constant
/// if the cluster's scheduled slot duration changes again.
#[constant]
pub const TARGET_MS_PER_SLOT: u64 = 200;
/// A proposal changes one to this many families, at most one update each.
pub const MAX_PARAMETER_UPDATES_PER_PROPOSAL: usize = 7;
#[constant]
pub const PARAMETER_EXECUTION_MAX_UTILIZATION_BPS: u64 = 8_000;

#[constant]
pub const DEFAULT_JUNIOR_INCOME_SHARE_BPS: u16 = 5_000;
#[constant]
pub const MIN_JUNIOR_INCOME_SHARE_BPS: u16 = 1_000;
#[constant]
pub const MAX_JUNIOR_INCOME_SHARE_BPS: u16 = 9_000;
#[constant]
pub const JUNIOR_EXIT_FEE_BPS: u16 = 50;
#[constant]
pub const LIQUIDATION_FEE_BPS: u16 = 300;

pub const PROPOSAL_METADATA_VERSION: u8 = 1;
pub const MAX_PROPOSAL_TITLE_BYTES: usize = 96;
pub const MAX_PROPOSAL_DESCRIPTION_URI_BYTES: usize = 200;
pub const MAX_PROPOSAL_DESCRIPTION_BYTES: u32 = 32_768;

pub const MIN_HALF_LIFE_MS: u64 = 60_000;
pub const MAX_HALF_LIFE_MS: u64 = 12 * 60 * 60 * 1_000;
/// Longest half-life a price EMA (risk, directional, AMM center) may use: a
/// slower average would lag a real price move by hours. The depth and
/// volatility EMAs keep `MAX_HALF_LIFE_MS`.
pub const MAX_PRICE_EMA_HALF_LIFE_MS: u64 = 3 * 60 * 60 * 1_000;
/// Half-life a new market's EMAs start at unless it sets its own: 10 minutes.
pub const DEFAULT_EMA_HALF_LIFE_MS: u64 = 10 * 60 * 1_000;
/// Slowest recovery the one-way admission depth (`Risk::admission_curve_depth_nad`)
/// may use: it climbs back with the longer of the depth EMA's half-life and this,
/// so liquidity held for a few minutes cannot buy back borrowing capacity. Six
/// hours, so depth held around an opening for an hour or less underwrites little
/// of it.
pub const ADMISSION_DEPTH_MIN_RECOVERY_HALF_LIFE_MS: u64 = 6 * 60 * 60 * 1_000;
/// Stop-rate orders observe a protocol-defined funding signal rather than an
/// instantaneous utilization spike. This is deliberately fixed, not governed,
/// so order semantics cannot change after a user signs an order.
pub const HLP_FUNDING_APR_EMA_HALF_LIFE_MS: u64 = 12 * 60 * 60 * 1_000;
pub const TAYLOR_TERMS: u64 = 5;
pub const NATURAL_LOG_OF_TWO_NAD: u64 = 693_147_180;
pub const MS_PER_DAY: u64 = 86_400_000;
pub const MS_PER_YEAR: u64 = 365 * MS_PER_DAY;
pub const MIN_LIQUIDITY: u64 = 1_000;
/// Minimum permanent receipts of every junior generation. Genesis pads a small
/// creator seed with virtual permanent receipts up to it, and a rolled-over
/// generation's first entry must exceed it and locks that many to the seed.
#[constant]
pub const JUNIOR_MIN_PERMANENT_RECEIPTS: u64 = 1_000;
/// Default starting APR for the active coverage-band borrow controller.
pub const DEFAULT_BORROW_APR_NAD: u128 = 4 * NAD as u128 / 100;

#[constant]
pub const MARKET_V2_SEED_PREFIX: &[u8] = b"market_v2";
/// Domain tag of the market parameters hash, the third market-address seed.
#[constant]
pub const MARKET_PARAMS_HASH_DOMAIN: &[u8] = b"dusk:market-params:v1";
#[constant]
pub const FUTARCHY_AUTHORITY_SEED_PREFIX: &[u8] = b"futarchy_authority";
#[constant]
pub const REFERRAL_PARTNER_SEED_PREFIX: &[u8] = b"referral_partner";
#[constant]
pub const REFERRAL_ACCRUAL_SEED_PREFIX: &[u8] = b"referral_accrual";
#[constant]
pub const MARKET_RESERVE_VAULT_SEED_PREFIX: &[u8] = b"market_reserve";
#[constant]
pub const MARKET_COLLATERAL_VAULT_SEED_PREFIX: &[u8] = b"market_collateral";
#[constant]
pub const BORROW_POSITION_SEED_PREFIX: &[u8] = b"borrow_position_v2";
#[constant]
pub const YIELD_ACCOUNT_SEED_PREFIX: &[u8] = b"yield";
pub const TRANSFER_HOOK_EXTRA_ACCOUNT_METAS_SEED_PREFIX: &[u8] = b"extra-account-metas";
#[constant]
// Stable PDA namespace; the srLP rename does not move existing vaults.
pub const HLP_SRLP_VAULT_SEED_PREFIX: &[u8] = b"hlp_ylp_vault";
pub const HLP_COHORT_SEED_PREFIX: &[u8] = b"hlp_cohort";
#[constant]
pub const METADATA_SEED_PREFIX: &[u8] = b"metadata";
#[constant]
pub const LEVERAGE_POSITION_SEED_PREFIX: &[u8] = b"leverage_position_v2";
#[constant]
pub const LEVERAGE_DELEGATION_SEED_PREFIX: &[u8] = b"leverage_delegation_v2";
#[constant]
pub const LEVERAGE_COLLATERAL_VAULT_SEED_PREFIX: &[u8] = b"leverage_collateral";
#[constant]
pub const LEVERAGE_MAX_MULTIPLIER_BPS: u64 = 200_000; // 20x circuit breaker
/// Serialized `Market` account layout discriminator, and the only layout the
/// program reads. An account at any other layout is rejected before any of
/// its quantities are read, never reinterpreted.
///
/// This layout counts token amounts in at least `MIN_AMOUNT_DECIMALS`
/// decimals and sets independent lower/upper utilization rate targets.
/// Aggregate virtual reserves use u128; physical token amounts remain u64.
/// Separate hLP funding offsets preserve pricing principal through payment.
/// Interest is credited at accrual through a per-asset interest ledger and
/// per-lane growth indexes. Directly burned srLP is tracked as forfeited
/// supply on each reserve side, and junior carries the value of rounded-up
/// loss burns. Every stored price, the price EMAs and the oracle observation
/// included, is a `u128` with eighteen decimals (`PRICE_SCALE`).
#[constant]
pub const MARKET_LAYOUT_VERSION: u8 = 25;

/// Guardian slots in `FutarchyAuthority`: up to this many keys may each
/// switch reduce-only and withdrawal pauses on.
#[constant]
pub const MAX_GUARDIANS: u8 = 5;

/// Maximum junior notice; operator changes wait this plus one protocol day.
#[constant]
pub const JUNIOR_MAX_NOTICE_SLOTS: u64 = 10 * MS_PER_DAY / TARGET_MS_PER_SLOT;

pub(crate) const DEVNET_JUNIOR_NOTICE_SLOTS: u64 = 2_500;
pub(crate) const DEVNET_OPERATOR_NOTICE_SLOTS: u64 = DEVNET_JUNIOR_NOTICE_SLOTS + 1_250;
