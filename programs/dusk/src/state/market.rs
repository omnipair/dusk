use anchor_lang::prelude::*;

use crate::{constants::*, errors::ErrorCode, state::OperatorState};

/// Maximum center amplification admitted by the protocol. Only the narrowest
/// bands reach it. Past about an 8 bps core with no fade, the minimum
/// full-range tail share below binds first; any fade lowers that width.
pub const MAX_AMM_AMPLIFICATION_NAD: u64 = 2_000 * NAD;
/// Minimum share of a concentrated curve's peak liquidity held by its
/// full-range tail, in NAD: 0.01%. Every transition rebuilds the curve from
/// rounded reserves, and a round trip across that rebuild can return slightly
/// more than its input. The excess grows as the tail thins and falls as the
/// pool grows. At this floor the largest excess found is under 1 bps of the
/// trade, on pools of 10^8 to 10^9 atoms a side, and never more than the fee
/// at `MIN_CONCENTRATED_SWAP_FEE_BPS`; from 10^9 atoms it is under 0.03 bps.
pub const MIN_AMM_TAIL_SHARE_NAD: u64 = NAD / 10_000;
pub const MIN_AMM_ADJUSTMENT_NAD: u64 = NAD / 1_000_000;
pub const MAX_AMM_ADJUSTMENT_NAD: u64 = NAD / 10;
pub const MAX_AMM_VOLATILITY_NAD: u64 = 10 * NAD;
/// Protocol/arithmetic bound on signal sensitivity. Separate fee-share caps
/// bound the Huberized divergence marginal and the volatility debit.
pub const MAX_AMM_FEE_COEFFICIENT_NAD: u64 = 100 * NAD;
/// Fixed configuration extension room retained for future typed AMM controls.
///
/// Keep this wire-carried reserve compact: the complete `MarketConfig` is also
/// an initialize/update instruction argument, and 64 bytes made the
/// initialize transaction exceed Solana's 1,232-byte limit. Layout v1 keeps
/// this wire reserve for future configuration fields. Launch-fee configuration
/// consumes eleven bytes from the original 33-byte reserve and the launch
/// buy-size limiter consumes another twenty-one. The remaining byte is used
/// by the fee-denomination mode.
pub const AMM_CONFIG_RESERVED_BYTES: usize = 0;
pub const SWAP_FEE_COLLECT_INPUT_ASSET: u8 = 0;
pub const SWAP_FEE_COLLECT_BASE_ONLY: u8 = 1;
pub const SWAP_FEE_COLLECT_QUOTE_ONLY: u8 = 2;
pub const LAUNCH_FEE_DECAY_DISABLED: u8 = 0;
pub const LAUNCH_FEE_DECAY_LINEAR: u8 = 1;
pub const LAUNCH_FEE_DECAY_EXPONENTIAL: u8 = 2;
pub const LAUNCH_FEE_EXPONENTIAL_PERIODS: u64 = 16;
pub const MAX_LAUNCH_FEE_DURATION_SECONDS: u64 = 30 * 24 * 60 * 60;
pub const LAUNCH_RATE_LIMIT_ASSET_DISABLED: u8 = 0;
pub const LAUNCH_RATE_LIMIT_ASSET_BASE: u8 = 1;
pub const LAUNCH_RATE_LIMIT_ASSET_QUOTE: u8 = 2;
/// One serialized byte records that retained principal changed the exact
/// reserves after the last forward-target solve.
pub const AMM_RETENTION_TARGET_STALE_BYTES: usize = core::mem::size_of::<bool>();
/// A controller target is frozen when its full scheduled move is not yet
/// funded. Real swap-like operations retry this exact target; there is no
/// auxiliary instruction or keeper dependency.
pub const AMM_DEFERRED_CONTROLLER_TARGET_BYTES: usize = core::mem::size_of::<u8>()
    + 2 * core::mem::size_of::<u64>()
    + 4 * core::mem::size_of::<u128>()
    + core::mem::size_of::<bool>();
/// Layout v2 also binds launch graduation price/progress and the one-shot
/// initial-liquidity authority alongside the concentrated-curve state.
/// Pessimistic lending shapes are intentionally reconstructed only by
/// risk-sensitive operations instead of being persisted in every market.
/// The account-only expansion reserve is fully allocated to keep Anchor's
/// generated SBF deserializer inside Solana's 4 KiB stack frame.
/// Future account or configuration fields require another explicit layout
/// revision; all previously reserved bytes are now allocated.
pub const AMM_STATE_RESERVED_BYTES: usize = 0;

/// Protocol constants for the retained-surcharge safety budget.
pub const PROTECTED_LIQUIDITY_COVERAGE_BPS: u16 = 12_500;
pub const PROTECTED_LIQUIDITY_GUARD_BPS: u16 = 1;
pub const PROTECTED_LIQUIDITY_CAP_BPS: u16 = 100;
pub const PROTECTED_LIQUIDITY_HYSTERESIS_BPS: u16 = 1_000;

/// AMM controls. One-times peak amplification with zero widths selects the
/// full-range CPMM branch of the same concentrated implementation.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct AmmConfig {
    pub peak_amplification_nad: u64,
    pub core_half_width_bps: u16,
    pub fade_width_bps: u16,
    pub center_ema_half_life_ms: u64,
    pub volatility_half_life_ms: u64,
    pub adjustment_step_nad: u64,
    pub volatility_shock_cap_nad: u64,
    pub volatility_cap_nad: u64,
    pub divergence_fee_coefficient_nad: u64,
    pub volatility_fee_coefficient_nad: u64,
    /// Asset in which swap, toxicity, volatility, and retained-recenter fees
    /// are denominated. Lending and hLP funding interest remain in the
    /// borrowed asset and are not affected by this setting.
    pub swap_fee_collect_mode: u8,
    /// Share of the LP-owned swap fee which becomes ordinary reserve
    /// principal instead of a claimable fee liability. Zero disables native
    /// compounding; `BPS_DENOMINATOR` compounds the complete LP share.
    pub compounding_fee_bps: u16,
    /// Optional launch-only base fee. The premium above `swap_fee_bps`
    /// decays from `start_time` and is zero after the configured duration.
    pub launch_fee_start_bps: u16,
    pub launch_fee_duration_seconds: u64,
    pub launch_fee_decay_mode: u8,
    /// When all three values are zero, the launch fee follows the time
    /// schedule above. A fully nonzero tuple selects a price-milestone
    /// scheduler whose reference price is bound by the first liquidity seed.
    pub launch_market_price_step_bps: u16,
    pub launch_market_number_of_periods: u16,
    pub launch_market_reduction_factor_bps: u16,
    /// Optional launch buy-size limiter. The configured asset is the asset
    /// being bought, not the input asset. Each full/partial reference amount
    /// after the first adds `launch_rate_limit_increment_bps`, capped by
    /// `launch_rate_limit_max_fee_bps`.
    pub launch_rate_limit_asset: u8,
    pub launch_rate_limit_reference_nad: u64,
    pub launch_rate_limit_increment_bps: u16,
    pub launch_rate_limit_max_fee_bps: u16,
    pub launch_rate_limit_duration_seconds: u64,
    pub reserved: [u8; AMM_CONFIG_RESERVED_BYTES],
}

/// Operator configuration surface for the concentrated curve.
///
/// `peak_amplification_nad` is center liquidity depth relative to a CPMM with
/// the same center reserves. `core_half_width_bps` keeps that complete depth
/// active around the sticky center. `fade_width_bps` adds one deterministic
/// half-depth shoulder before the nonzero full-range CPMM tail. One-times
/// amplification with zero widths is exact CPMM.
#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConcentratedCurveParameters {
    pub peak_amplification_nad: u64,
    pub core_half_width_bps: u16,
    pub fade_width_bps: u16,
}

/// Coverage-and-utilization controller configuration. Initial APR is creation-only.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct RiskRateConfig {
    pub lower_signal_nad: u64,
    pub upper_signal_nad: u64,
    pub lower_utilization_bps: u16,
    pub upper_utilization_bps: u16,
    pub half_life_ms: u64,
    pub initial_apr_nad: u64,
}

/// Creation-only overrides. Missing fields use defaults; explicit zero values
/// are preserved and validated rather than treated as missing.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace)]
pub struct RiskRateOverrides {
    pub lower_signal_nad: Option<u64>,
    pub upper_signal_nad: Option<u64>,
    pub lower_utilization_bps: Option<u16>,
    pub upper_utilization_bps: Option<u16>,
    pub half_life_ms: Option<u64>,
    pub initial_apr_nad: Option<u64>,
}

/// Prospective controller settings. Initial APR and the protocol-wide floor
/// cannot be changed after pool creation.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct RiskRateUpdate {
    pub lower_signal_nad: u64,
    pub upper_signal_nad: u64,
    pub lower_utilization_bps: u16,
    pub upper_utilization_bps: u16,
    pub half_life_ms: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct RiskRateSide {
    pub apr_e18: u128,
    pub borrow_index_nad: u128,
    pub borrow_index_remainder: u128,
}

/// Both sides accrue from the same pre-operation coverage snapshot. Computing
/// quote coverage after base accrual would otherwise make asset ordering change
/// the common debt denominator and therefore the quote-side interest charge.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct RiskRateBook {
    pub config: RiskRateConfig,
    pub sides: [RiskRateSide; 2],
    pub last_accrual_slot: u64,
}

/// Operator-configured junior income allocation. Exit timing and the request and
/// liquidation fees remain fixed by the protocol.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct TranchePolicy {
    pub junior_income_share_bps: u16,
}

impl Default for TranchePolicy {
    fn default() -> Self {
        Self {
            junior_income_share_bps: DEFAULT_JUNIOR_INCOME_SHARE_BPS,
        }
    }
}

impl TranchePolicy {
    pub fn validate(&self) -> Result<()> {
        require!(
            (MIN_JUNIOR_INCOME_SHARE_BPS..=MAX_JUNIOR_INCOME_SHARE_BPS).contains(&self.junior_income_share_bps),
            ErrorCode::InvalidParameterUpdate
        );
        Ok(())
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct JuniorExitConfig {
    pub minimum_notice_slots: u64,
    pub maximum_notice_slots: u64,
    pub exercise_window_slots: u64,
}

/// Junior's portion of the AMM's existing reserve shares. Senior receipts stay
/// one-for-one with the remaining reserve shares, including hLP-held receipts.
/// Junior receipts have their own exchange rate after income, losses and fees.
#[derive(Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
#[cfg_attr(feature = "idl-build", derive(AnchorSerialize, AnchorDeserialize))]
pub struct TrancheCapital {
    pub junior_reserve_shares: u64,
    pub junior_receipt_supply: u64,
    /// Funded, nonredeemable protocol receipts; included in junior supply.
    pub permanent_receipts: u64,
    /// Escrow remains junior until a successful conversion or cancellation.
    pub queued_receipts: u64,
    pub generation: u64,
    /// Value, in the shared market numeraire, by which earlier rounded-up
    /// loss burns exceeded the losses they covered. It offsets later losses
    /// so partitioning one loss into many events cannot over-burn junior.
    pub overburned_loss_value: u128,
    /// Fraction of one reserve share (Q64) that compounded swap fees owe
    /// junior beyond `junior_reserve_shares`. Compounding floors junior's
    /// whole shares and settles the carry once it crosses a share, so how a
    /// fee stream is split across swaps cannot move senior principal.
    pub junior_compound_carry_q64: u64,
    /// Slots, summed over closed intervals, during which a pending hLP loss
    /// restricted queued junior exits. Junior exit conversion is
    /// blocked then, and a ticket's exercise window does not run.
    pub restricted_slots: u64,
    /// One plus the slot at which the current restriction began; zero when
    /// no restriction is active.
    pub restricted_since: u64,
    /// Unfunded portion of the opening 1,000 receipts, used to normalize the archive threshold.
    pub opening_receipt_padding: u16,
}

/// Carry sub-basis-point atoms across credits so splitting a payment into many
/// small transfers cannot change either tranche's governed allocation.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct TrancheRevenueCarry {
    pub interest_remainder_bps: u16,
    pub swap_remainder_bps: u16,
}

/// Custody-backed junior income. Cached ownership is synchronized by every
/// capital transition; the market invariant checks it against the shared book.
#[derive(Clone, Copy, Debug, InitSpace)]
#[cfg_attr(feature = "idl-build", derive(AnchorSerialize, AnchorDeserialize))]
pub struct TrancheIncome {
    pub initialized: bool,
    pub income_share_bps: u16,
    pub reserve_shares: u64,
    pub receipt_supply: u64,
    pub swap_growth_q64: u128,
    pub interest_growth_q64: u128,
    pub swap_remainder: u64,
    pub interest_remainder: u64,
    pub seed_swap_amount: u64,
    pub seed_interest_amount: u128,
    pub seed_swap_checkpoint: u128,
    pub seed_interest_checkpoint: u128,
    pub seed_swap_remainder: u64,
    pub seed_interest_remainder: u64,
    pub carry: TrancheRevenueCarry,
}

/// Per-asset interest ledger. Interest is credited to holders when it
/// accrues; claims are paid from reserve cash.
///
/// With `C = cash_reserve + flash_receivable`, `D` borrower principal,
/// `I = public_recognized + funding_recognized`, `Q = credited`,
/// `Pu = protocol_unpaid` and `Δ = deficit`, every instruction preserves
/// `C + D + I + Δ = curve_reserve + Q + Pu`.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct InterestLedger {
    /// Cumulative protocol interest per concurrently outstanding debt share.
    pub protocol_borrow_index_q64: u128,
    pub protocol_index_fraction_q64: u64,
    /// Public fixed and isolated interest outstanding (debt minus principal,
    /// clamped as in `public_unpaid_interest`) as last recognized.
    pub public_recognized: u128,
    /// The opposite hLP vault's indexed funding debt in this asset minus its
    /// `debt_principal` (including carried funding) as last recognized.
    pub funding_recognized: u128,
    /// Credited, unclaimed interest of every holder lane, the junior seed,
    /// both hLP holder indexes, checkpointed holder balances, the operator,
    /// and index rounding dust. Includes `operator_claimable`.
    pub credited: u128,
    /// Protocol share of recognized interest not yet paid or written off.
    pub protocol_unpaid: u128,
    /// Current operator recipient's credited, unclaimed share.
    pub operator_claimable: u128,
    /// Q64 sub-atom carries of the accrual split.
    pub protocol_fraction_q64: u64,
    pub operator_fraction_q64: u64,
    /// Protocol share already removed from `cash_reserve`, still in the
    /// reserve vault, awaiting `book_protocol_interest`.
    pub protocol_pending: u64,
    /// Pool loss that LP capital could not absorb: the amount by which
    /// credited interest and the protocol's unpaid share exceed everything
    /// the pool holds or is owed. `curve_reserve` is zero while it is
    /// nonzero. Credited claims are not reduced; they are paid from cash as
    /// it allows. It never decreases.
    pub deficit: u128,
}

impl Default for AmmConfig {
    fn default() -> Self {
        Self {
            peak_amplification_nad: NAD,
            core_half_width_bps: 0,
            fade_width_bps: 0,
            center_ema_half_life_ms: DEFAULT_EMA_HALF_LIFE_MS,
            volatility_half_life_ms: DEFAULT_EMA_HALF_LIFE_MS,
            adjustment_step_nad: NAD / 1_000,
            volatility_shock_cap_nad: 0,
            volatility_cap_nad: 0,
            divergence_fee_coefficient_nad: 0,
            volatility_fee_coefficient_nad: 0,
            swap_fee_collect_mode: SWAP_FEE_COLLECT_INPUT_ASSET,
            compounding_fee_bps: 0,
            launch_fee_start_bps: 0,
            launch_fee_duration_seconds: 0,
            launch_fee_decay_mode: LAUNCH_FEE_DECAY_DISABLED,
            launch_market_price_step_bps: 0,
            launch_market_number_of_periods: 0,
            launch_market_reduction_factor_bps: 0,
            launch_rate_limit_asset: LAUNCH_RATE_LIMIT_ASSET_DISABLED,
            launch_rate_limit_reference_nad: 0,
            launch_rate_limit_increment_bps: 0,
            launch_rate_limit_max_fee_bps: 0,
            launch_rate_limit_duration_seconds: 0,
            reserved: [0; AMM_CONFIG_RESERVED_BYTES],
        }
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct DeferredControllerTarget {
    /// 0 = none, 2 = center move.
    pub kind: u8,
    pub center_price_e18: u128,
    pub required_nad: u128,
    pub evaluated_base_reserve_nad: u128,
    pub evaluated_quote_reserve_nad: u128,
    pub created_slot: u64,
    pub saturated: bool,
}

// Serialized concentrated-curve cache embedded in the Market PDA.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct ConcentratedCurveCache {
    pub math_revision: u8,
    pub peak_amplification_nad: u64,
    pub core_half_width_bps: u16,
    pub fade_width_bps: u16,
    pub tail_liquidity: u128,
    pub concentrated_liquidity: u128,
    /// Band bounds on the curve's square-root price coordinate,
    /// `sqrt(price) * 1e18` floored, the price in quote per base at the
    /// market amount scale: the core's lower and upper bound, then the
    /// shoulder's.
    pub core_lower_sqrt_price_e18: u128,
    pub core_upper_sqrt_price_e18: u128,
    pub outer_lower_sqrt_price_e18: u128,
    pub outer_upper_sqrt_price_e18: u128,
}

/// Embedded mutable state for the concentrated curve, internal signals, and
/// protected recenter liquidity.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, InitSpace, PartialEq, Eq)]
pub struct AmmState {
    pub initialized: bool,
    pub concentration_ramp: super::ConcentrationRamp,
    /// Concentrated CPMM-tail/band geometry. CPMM is represented by zero
    /// concentrated liquidity in this same cache.
    pub concentrated_curve_cache: ConcentratedCurveCache,
    /// Pricing-only translations between the ordinary ownership books and
    /// trading coordinates. Funding payments settle cash and liabilities;
    /// these non-redeemable offsets keep them outside trading principal.
    pub hlp_funding_base_pricing_offset_nad: i128,
    pub hlp_funding_quote_pricing_offset_nad: i128,
    pub center_price_e18: u128,
    pub price_ema_e18: u128,
    /// Signed remainder of `price_ema_e18`, which is the nearest whole unit,
    /// in billionths of a unit within [-NAD/2, NAD/2): the EMA is
    /// `price_ema_e18 + price_ema_remainder_nad / NAD`.
    pub price_ema_remainder_nad: i32,
    /// Price printed by the last executed trade: the input to the AMM price EMA.
    /// It is historical by design; controller commits, ramp steps, loss rebases
    /// and bucket releases change the curve without a trade and leave it as is.
    /// Readers that need the current executable mark use the curve spot
    /// (`PreviewSide::spot_price_e18`), not this field.
    pub last_trade_price_e18: u128,
    pub last_observation_slot: u64,
    pub last_adjustment_slot: u64,
    /// Immutable launch price reference bound by the first fully-backed
    /// liquidity seed. Zero is allowed only before that seed.
    pub launch_reference_price_e18: u128,
    /// Fee-schedule progress already completed by a bootstrap adapter before
    /// the market graduates into GAMM.
    pub launch_fee_progress_offset: u16,
    pub volatility_accumulator_nad: u64,
    pub curve_depth_per_share_nad: u128,
    /// srLP principal floor protected from funded recenter/ramp impairment.
    pub protected_floor_per_share_nad: u128,
    /// Fresh protected-profit target that arms retained surcharge routing.
    /// This is a principal-budget target, never a cap on trader fees.
    pub retention_required_nad: u128,
    /// A retained-reserve movement awaits an integrated curve rebuild.
    pub bucket_price_anchor: bool,
    /// Hysteresis threshold below which retention remains armed.
    pub retention_stop_nad: u128,
    /// Maximum protected principal one controller target may request/spend.
    /// It does not clip divergence or volatility surcharge amounts.
    pub retention_hard_cap_nad: u128,
    /// When true, dynamic surcharge is locked in the non-quoteable protected
    /// recenter bucket; when false, the identical trader charge is routed to
    /// claimable srLP fee accounting.
    pub retain_dynamic_surcharge: bool,
    /// The requested protection target exceeded its principal-budget cap.
    pub retention_target_saturated: bool,
    /// The protected bucket changed after the last exact forward-target solve.
    /// While stale, retention stays on until a decision point refreshes the
    /// target or executes a funded recenter.
    pub retention_target_stale: bool,
    /// Exact unfunded controller target retried by later real operations.
    pub deferred_controller_target: DeferredControllerTarget,
    /// A distressed hLP cannot be reconstructed as positive one-sided equity.
    /// Each bit freezes only that vault's share/debt hedge during swaps.
    pub frozen_hlp_mask: u8,
    /// Fixed virtual-coordinate adjustment captured when the vault freezes.
    /// It preserves the pre-freeze executable price without treating the
    /// vault's negative equity as spendable token inventory.
    pub frozen_base_vault_base_offset_nad: i128,
    pub frozen_base_vault_quote_offset_nad: i128,
    pub frozen_quote_vault_base_offset_nad: i128,
    pub frozen_quote_vault_quote_offset_nad: i128,
    pub _reserved: [u8; AMM_STATE_RESERVED_BYTES],
}

impl Default for AmmState {
    fn default() -> Self {
        Self {
            bucket_price_anchor: false,
            initialized: false,
            concentration_ramp: Default::default(),
            concentrated_curve_cache: ConcentratedCurveCache::default(),
            hlp_funding_base_pricing_offset_nad: 0,
            hlp_funding_quote_pricing_offset_nad: 0,
            center_price_e18: 0,
            price_ema_e18: 0,
            price_ema_remainder_nad: 0,
            last_trade_price_e18: 0,
            last_observation_slot: 0,
            last_adjustment_slot: 0,
            launch_reference_price_e18: 0,
            launch_fee_progress_offset: 0,
            volatility_accumulator_nad: 0,
            curve_depth_per_share_nad: 0,
            protected_floor_per_share_nad: 0,
            retention_required_nad: 0,
            retention_stop_nad: 0,
            retention_hard_cap_nad: 0,
            retain_dynamic_surcharge: false,
            retention_target_saturated: false,
            retention_target_stale: false,
            deferred_controller_target: DeferredControllerTarget::default(),
            frozen_hlp_mask: 0,
            frozen_base_vault_base_offset_nad: 0,
            frozen_base_vault_quote_offset_nad: 0,
            frozen_quote_vault_base_offset_nad: 0,
            frozen_quote_vault_quote_offset_nad: 0,
            _reserved: [0; AMM_STATE_RESERVED_BYTES],
        }
    }
}

pub const DEFAULT_DAILY_BORROW_BPS: u16 = 2_000;
pub const MAX_DAILY_BORROW_BPS: u16 = 3_000;

/// Complete mutable fee surface. The fields remain embedded in their existing
/// `MarketConfig`/`AmmConfig` locations so this view can be used by typed
/// operator updates without duplicating fee state.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct FeeProfile {
    pub base_fee_bps: u16,
    pub divergence_fee_share_cap_bps: u16,
    pub volatility_fee_share_cap_bps: u16,
    pub divergence_fee_coefficient_nad: u64,
    pub volatility_fee_coefficient_nad: u64,
    pub volatility_half_life_ms: u64,
    pub volatility_shock_cap_nad: u64,
    pub volatility_accumulator_cap_nad: u64,
    pub swap_fee_collect_mode: u8,
    pub compounding_fee_bps: u16,
    pub launch_fee_start_bps: u16,
    pub launch_fee_duration_seconds: u64,
    pub launch_fee_decay_mode: u8,
    pub launch_market_price_step_bps: u16,
    pub launch_market_number_of_periods: u16,
    pub launch_market_reduction_factor_bps: u16,
    pub launch_rate_limit_asset: u8,
    pub launch_rate_limit_reference_nad: u64,
    pub launch_rate_limit_increment_bps: u16,
    pub launch_rate_limit_max_fee_bps: u16,
    pub launch_rate_limit_duration_seconds: u64,
}

pub use RiskRateConfig as IrmConfig;
pub use RiskRateUpdate as IrmUpdate;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct MarketConfig {
    pub swap_fee_bps: u16,
    pub divergence_fee_share_cap_bps: u16,
    pub volatility_fee_share_cap_bps: u16,
    pub target_hlp_leverage_bps: u16,
    pub settlement_divergence_bps: u16,
    pub ema_half_life_ms: u64,
    pub directional_ema_half_life_ms: u64,
    pub curve_depth_ema_half_life_ms: u64,
    pub max_daily_borrow_bps: u16,
    pub global_health_contribution_cap_bps: u16,
    pub amm: AmmConfig,
    pub irm: IrmConfig,
    pub start_time: i64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct Debt {
    pub fixed_base_shares: u128,
    pub fixed_quote_shares: u128,
    pub base_borrow_index_nad: u128,
    pub quote_borrow_index_nad: u128,
    /// Fractional index growth carried across checkpoints. Denominator is
    /// `NAD * MS_PER_YEAR`, so frequent checkpoints cannot discard interest.
    pub base_borrow_index_remainder: u128,
    pub quote_borrow_index_remainder: u128,
    pub base_borrow_apr_nad: u128,
    pub quote_borrow_apr_nad: u128,
    /// Fractional NAD APR carried by the exponential controller (scale 1e9).
    pub base_borrow_apr_fraction_e18: u64,
    pub quote_borrow_apr_fraction_e18: u64,
    pub global_health_base_contribution_for_quote_debt: u64,
    pub global_health_quote_contribution_for_base_debt: u64,
    /// Sum of the positions' contribution values, in debt nad.
    pub global_health_base_value_for_quote_debt_nad: u128,
    pub global_health_quote_value_for_base_debt_nad: u128,
    pub base_last_accrual_slot: u64,
    pub quote_last_accrual_slot: u64,
    // Debt tracking (r_debt)
    /// Aggregate outstanding *principal* (borrowed token amount, excluding
    /// accrued interest) backing fixed margin debt on each side. Accrued
    /// interest is `fixed_*_debt - fixed_*_principal`; tracked so interest is
    /// credited to holders instead of compounding into reserves. Principal is
    /// a raw token-atom balance and is therefore bounded by the corresponding
    /// `u64` reserve custody domain.
    pub fixed_base_principal: u64,
    pub fixed_quote_principal: u64,
    /// Aggregate isolated leverage debt. This debt contributes to utilization
    /// and interest, but is intentionally not utilized as normal margin debt.
    /// Shares remain `u128`; raw principal remains in the token account's
    /// `u64` amount domain.
    pub isolated_base_shares: u128,
    pub isolated_quote_shares: u128,
    pub isolated_base_principal: u64,
    pub isolated_quote_principal: u64,
    /// Gross collateral atoms in debt-bearing leverage positions. Counts all
    /// owners and namespaces; custody donations cannot create exposure credit.
    pub leverage_base_collateral: u64,
    pub leverage_quote_collateral: u64,
    /// Each side's outstanding principal (fixed plus isolated) at the slot's
    /// first interest accrual, plus principal borrowed since. Its excess over
    /// current principal is the principal repaid within the slot, which the
    /// leverage reference takes off cash, so cash a transaction raises by
    /// repaying debt cannot raise the reference a position stores.
    pub slot_base_principal: u64,
    pub slot_quote_principal: u64,
    /// Slot the slot principal was recorded at; 0 before the first accrual.
    pub slot_principal_slot: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct Fees {
    pub junior: TrancheIncome,
    pub ledger: InterestLedger,
    pub swap_fee_growth_index_q64: u128,
    /// Ordinary srLP interest lane. Its denominator is srLP supply less junior
    /// reserve shares and both hLP vaults' srLP.
    pub interest_growth_index_q64: u128,
    /// Scaled fee entitlement not yet representable by the integer growth
    /// index. The corresponding whole-token backing already sits in
    /// `swap_fee_liability`; it must never be redistributed as unallocated
    /// revenue.
    pub swap_fee_growth_remainder_scaled: u64,
    /// Interest counterpart of `swap_fee_growth_remainder_scaled`.
    pub interest_growth_remainder_scaled: u64,
    /// Claimable swap fees physically held in the reserve vault but excluded
    /// from executable cash and live reserves.
    pub swap_fee_custody_balance: u64,
    pub swap_fee_liability: u64,
    pub unallocated_swap_fee_liability: u64,
    pub swap_protocol_fee_liability: u64,
    pub swap_buyback_fee_liability: u64,
    /// Booked protocol interest, liquidation-fee revenue and the leftover of an
    /// emptied pool, sold through the interest auction lanes. Its atoms sit in
    /// the reserve vault outside `cash_reserve`.
    pub interest_protocol_fee_liability: u64,
    pub interest_buyback_remainder_bps: u16,
    pub swap_buyback_remainder_bps: u16,
    /// Public senior interest first splits between vault-held and ordinary shares, then between vaults.
    pub hlp_interest_fraction_q64: u64,
    pub base_hlp_interest_fraction_q64: u64,
    pub interest_buyback_fee_liability: u64,
    pub referral_interest_liability: u64,
    pub fee_swap_auction: ProtocolAuctionState,
    pub fee_interest_auction: ProtocolAuctionState,
    pub buyback_swap_auction: ProtocolAuctionState,
    pub buyback_interest_auction: ProtocolAuctionState,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, PartialEq, Eq, InitSpace)]
pub struct ProtocolAuctionState {
    /// A configured curve binds raw payment reserves to this specific mint.
    pub accepted_mint: Pubkey,
    pub virtual_sold_reserve: u128,
    pub virtual_payment_reserve: u128,
    pub sold_rate_per_day: u64,
    /// Initialized by governance, then advanced only by successful settlements.
    /// Fee arrivals and exhaustion of actual inventory never restart this clock.
    pub last_update_slot: u64,
    /// Fractional streamed atoms, with a denominator of nominal slots per day.
    pub stream_remainder: u64,
    /// Fractional staking-vault share of past payments, in basis points of one
    /// accepted-token atom, paid with the next settlement.
    pub staking_remainder_bps: u16,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct HlpVault {
    /// Collateral committed to one atomic flash recovery. Receipt supply is
    /// fixed until settlement; retail operations on other positions may run.
    pub flash_collateral_debit: u64,
    pub srlp_vault: Pubkey,
    pub srlp_shares: u64,
    /// hLP-owned live reserve depth that is not backed by reserve cash or
    /// normal cash-backed debt. This is the explicit synthetic live component
    /// in `r_virtual = r_cash + r_cash_backed_debt + r_hlp_live`.
    pub base_hlp_live_reserve: u64,
    pub quote_hlp_live_reserve: u64,
    /// Indexed hLP funding debt counts toward junior coverage. Only public
    /// loans and isolated leverage enter cash utilization.
    pub debt_shares: u128,
    /// Raw borrowed token atoms; products and indexed shares stay `u128`.
    pub debt_principal: u64,
    /// Reconciled Token-2022 receipt supply.
    pub hlp_supply: u64,
    /// Principal units forfeited by direct burns. These units retain their
    /// backing until the cohort closes. Only live receipts earn holder yield.
    pub forfeited_hlp_supply: u64,
    pub residual_exposure: i128,
    pub base_swap_fee_growth_index_q64: u128,
    /// Holder index of interest credited to this vault at accrual.
    pub base_interest_growth_index_q64: u128,
    pub quote_swap_fee_growth_index_q64: u128,
    pub quote_interest_growth_index_q64: u128,
    pub base_swap_fee_checkpoint_q64: u128,
    pub quote_swap_fee_checkpoint_q64: u128,
    /// Aggregate sub-atom srLP swap-fee entitlement carried across hLP
    /// checkpoints. Distinct from each holder YieldAccount remainder: this
    /// layer converts vault-owned srLP growth into hLP growth without
    /// double-flooring.
    pub base_swap_fee_remainder_q64: u64,
    pub quote_swap_fee_remainder_q64: u64,
    /// Sub-index distribution carry for the second, srLP-to-hLP allocation
    /// layer. Whole-token backing represented here has already left the
    /// corresponding `unallocated_*` bucket.
    pub base_swap_fee_growth_remainder_scaled: u64,
    pub base_interest_growth_remainder_scaled: u64,
    pub quote_swap_fee_growth_remainder_scaled: u64,
    pub quote_interest_growth_remainder_scaled: u64,
    pub unallocated_base_swap_fee_amount: u64,
    pub unallocated_base_interest_amount: u64,
    pub unallocated_quote_swap_fee_amount: u64,
    pub unallocated_quote_interest_amount: u64,
    pub last_nav_nad: u128,
    /// Base price in quote at `PRICE_SCALE`, for either target asset; zero means unset.
    pub cached_settlement_price_e18: u128,
    /// Smoothed APR of the opposite asset borrowed by this target-asset hLP.
    /// The fixed twelve-hour half-life gives Stop Rate orders stable semantics.
    pub funding_apr_ema_nad: u128,
    pub funding_apr_ema_last_slot: u64,
    /// Public interest credited to the vault's srLP while it was frozen,
    /// net of funding netting. It stays in `credited` for the vault's
    /// creditors: a terminal close applies it to the vault's debt, and a
    /// recovery that unfreezes the vault publishes it to the holders.
    pub held_base_interest: u64,
    pub held_quote_interest: u64,
    /// Funding gap, in borrowed atoms, opened by an external write-off that
    /// did not rebuild this vault. It earns no swap recovery bonus; the next
    /// swap that rebuilds the vault clears it.
    pub write_off_recovery_exempt: u64,
    /// Set only by a terminal settlement (native close or full flash). A vault
    /// a swap merely rounded to zero shares is not settled, so its cohort
    /// cannot be rotated away while its receipts are outstanding.
    pub terminal_settled: bool,
    /// Slot of the vault's last yield checkpoint. Swap fees the vault earns
    /// in a slot wait in `unallocated_*_swap_fee_amount` until its first
    /// checkpoint in a later slot.
    pub fee_slot: u64,
    /// Lowest receipt supply the vault's checkpoints saw in `fee_slot`. In
    /// that slot its srLP earns swap fees only for this many receipts.
    pub fee_slot_supply: u64,
}

/// Daily limits on the funding hLP deposits add, one bucket per borrowed asset.
/// Kept apart from the public borrow buckets, so vault deposits and borrowers
/// never compete for one day's capacity.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct HlpFundingLimit {
    /// Share of the borrowed asset's borrow depth that hLP deposits may add as
    /// funding per 24 hours. It starts at the market's daily borrow limit.
    pub max_daily_bps: u16,
    /// Base funding added by the quote vault's deposits.
    pub base: DailyBorrowBucket,
    /// Quote funding added by the base vault's deposits.
    pub quote: DailyBorrowBucket,
    /// Room for later fields without another resize.
    pub _reserved: [u64; 8],
}

impl HlpFundingLimit {
    pub(crate) fn bucket_mut(&mut self, borrowed: MarketAsset) -> &mut DailyBorrowBucket {
        match borrowed {
            MarketAsset::Base => &mut self.base,
            MarketAsset::Quote => &mut self.quote,
        }
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct DailyBorrowBucket {
    /// Principal lent out through the public borrow path, net of principal
    /// repaid through the public repay path. Internal hLP funding and isolated
    /// leverage do not consume this capacity. This is a 24-hour leaky/token
    /// bucket, not an exact trailing-window sum: it permits a full burst after
    /// idle and then refills at the configured daily rate.
    pub borrowed_bucket: u64,
    pub last_decay_slot: u64,
    /// Numerator remainder from `limit * elapsed_ms / MS_PER_DAY`. For a fixed
    /// absolute limit, carrying it makes refill independent of how often the
    /// bucket is checkpointed. The bps-derived absolute limit can still move
    /// when conservative market depth changes.
    pub decay_remainder_ms: u64,
}

/// Token amounts stored in reserves, positions, and shares are raw atoms.
/// Internal curve quantities, risk depths, hLP NAV/exposure, and normalized
/// debt/collateral values use `max(MIN_AMOUNT_DECIMALS, base_side.asset_decimals,
/// quote_side.asset_decimals)` decimal places, twelve or more, including
/// quantity fields with the historical `_nad` suffix. Prices (`*_e18`) are
/// `u128` at `PRICE_SCALE`; rates and per-share ratios retain nine-decimal
/// NAD scaling. The quantity scale is immutable per market.
#[account]
#[derive(InitSpace, Default)]
pub struct Market {
    pub oracle: Box<super::OracleState>,
    pub version: u8,
    pub srlp_mint: Pubkey,
    pub base_side: Box<MarketSide>,
    pub quote_side: Box<MarketSide>,
    pub config: MarketConfig,
    pub amm: Box<AmmState>,
    pub debt: Debt,
    /// One shared junior capital budget across both reserve/debt books.
    pub tranches: TrancheCapital,
    pub junior_exit_config: JuniorExitConfig,
    pub tranche_policy: TranchePolicy,
    pub junior_mint: Pubkey,
    pub base_hlp_vault: HlpVault,
    pub quote_hlp_vault: HlpVault,
    pub risk: Risk,
    pub params_hash: [u8; 32],
    /// One-shot signer allowed to provide the first fully-backed Base/Quote
    /// seed. It is cleared permanently once srLP supply becomes nonzero.
    pub initial_liquidity_authority: Pubkey,
    /// Sole per-market authority; token ownership carries no configuration rights.
    pub operator: OperatorState,
    /// Internal mirror of the global FutarchyAuthority markup, never an operator parameter.
    pub protocol_interest_markup_bps: u16,
    /// Independent monotone revisions for fee, concentration, IRM, EMA,
    /// daily-borrow-limit, center-controller, and tranche parameter families.
    pub parameter_revisions: [u64; crate::state::PARAMETER_FAMILY_COUNT],
    /// Latest trader-visible marginal price committed by a curve mutation.
    pub last_marginal_observation_e18: u128,
    /// Monotone revision for executable-curve mutations.
    pub curve_revision: u64,
    /// Curve revision represented by the materialized lending-risk snapshot.
    pub risk_revision: u64,
    pub last_update_slot: u64,
    pub reduce_only: bool,
    pub bump: u8,
    /// Outflow circuit breaker (see `state/outflow.rs`).
    pub outflow: Box<OutflowState>,
    /// Daily limit on the funding hLP deposits add. It and the field after it
    /// end the account, so every earlier field keeps its offset;
    /// `extend_market` appends both to a market created before them.
    pub hlp_funding_limit: HlpFundingLimit,
    /// Recognized oracle tail that losses took from the ceiling, held at
    /// `oracle.recognized_ordinary_supply` as the ceiling is. A depth refill
    /// step gives the ceiling back at most this much, so the ceiling never
    /// ends above its level before the losses. After `hlp_funding_limit`;
    /// `extend_market` appends both, this one at zero.
    pub oracle_ceiling_loss: u128,
}

// Separate frames keep the largest fixed Borsh value off the caller's stack.
#[inline(never)]
fn reload_field<T: AnchorDeserialize>(target: &mut T, cursor: &mut &[u8]) -> Result<()> {
    *target = T::deserialize(cursor)?;
    Ok(())
}

#[inline(never)]
fn skip_field<T: AnchorDeserialize>(cursor: &mut &[u8]) -> Result<()> {
    T::deserialize(cursor)?;
    Ok(())
}

#[inline(never)]
fn side_cash_reserve(cursor: &mut &[u8]) -> Result<u64> {
    Ok(MarketSide::deserialize(cursor)?.reserves.cash_reserve)
}

impl Market {
    /// Refresh a previously decoded market after CPI, reusing its large boxed
    /// fields. A failed decode must abort the instruction: this copy may then
    /// contain a partial refresh. The caller must bind the account owner/key.
    #[inline(never)]
    pub fn reload_from_account_bytes(&mut self, data: &[u8]) -> Result<()> {
        use anchor_lang::Discriminator;
        require!(data.starts_with(Self::DISCRIMINATOR), ErrorCode::BrokenInvariant);
        let mut cursor = &data[Self::DISCRIMINATOR.len()..];
        reload_field(&mut *self.oracle, &mut cursor)?;
        reload_field(&mut self.version, &mut cursor)?;
        reload_field(&mut self.srlp_mint, &mut cursor)?;
        reload_field(&mut *self.base_side, &mut cursor)?;
        reload_field(&mut *self.quote_side, &mut cursor)?;
        reload_field(&mut self.config, &mut cursor)?;
        reload_field(&mut *self.amm, &mut cursor)?;
        reload_field(&mut self.debt, &mut cursor)?;
        reload_field(&mut self.tranches, &mut cursor)?;
        reload_field(&mut self.junior_exit_config, &mut cursor)?;
        reload_field(&mut self.tranche_policy, &mut cursor)?;
        reload_field(&mut self.junior_mint, &mut cursor)?;
        reload_field(&mut self.base_hlp_vault, &mut cursor)?;
        reload_field(&mut self.quote_hlp_vault, &mut cursor)?;
        reload_field(&mut self.risk, &mut cursor)?;
        reload_field(&mut self.params_hash, &mut cursor)?;
        reload_field(&mut self.initial_liquidity_authority, &mut cursor)?;
        reload_field(&mut self.operator, &mut cursor)?;
        reload_field(&mut self.protocol_interest_markup_bps, &mut cursor)?;

        reload_field(&mut self.parameter_revisions, &mut cursor)?;
        reload_field(&mut self.last_marginal_observation_e18, &mut cursor)?;
        reload_field(&mut self.curve_revision, &mut cursor)?;
        reload_field(&mut self.risk_revision, &mut cursor)?;
        reload_field(&mut self.last_update_slot, &mut cursor)?;
        reload_field(&mut self.reduce_only, &mut cursor)?;
        reload_field(&mut self.bump, &mut cursor)?;
        reload_field(&mut *self.outflow, &mut cursor)?;
        reload_field(&mut self.hlp_funding_limit, &mut cursor)?;
        reload_field(&mut self.oracle_ceiling_loss, &mut cursor)?;
        Ok(())
    }

    /// The fields `extend_market` appends to an account laid out before them:
    /// the hLP funding limit, at the market's daily borrow limit, and the
    /// oracle ceiling's loss record, at zero. That limit is
    /// read without decoding the whole market: the fields before it are
    /// skipped one at a time, each in its own frame.
    /// Bytes `extend_market` appends.
    pub const APPENDED_SPACE: usize = HlpFundingLimit::INIT_SPACE + core::mem::size_of::<u128>();

    #[inline(never)]
    pub fn appended_fields(data: &[u8]) -> Result<HlpFundingLimit> {
        use anchor_lang::Discriminator;
        require!(
            data.starts_with(Self::DISCRIMINATOR),
            anchor_lang::error::ErrorCode::AccountDiscriminatorMismatch
        );
        require_eq!(
            data.len(),
            8 + Self::INIT_SPACE - Self::APPENDED_SPACE,
            ErrorCode::MarketAlreadyExtended
        );
        let mut cursor = &data[Self::DISCRIMINATOR.len()..];
        skip_field::<super::OracleState>(&mut cursor)?;
        skip_field::<u8>(&mut cursor)?;
        skip_field::<Pubkey>(&mut cursor)?;
        skip_field::<MarketSide>(&mut cursor)?;
        skip_field::<MarketSide>(&mut cursor)?;
        Ok(HlpFundingLimit {
            max_daily_bps: MarketConfig::deserialize(&mut cursor)?.max_daily_borrow_bps,
            ..HlpFundingLimit::default()
        })
    }

    /// Both sides' `cash_reserve`, read from account bytes after a CPI
    /// without decoding the whole market: only the fields that precede them
    /// (the oracle state, version and srLP mint), then each side, each in its
    /// own frame. A whole decode holds the market's 2 KB inline part and its
    /// boxed fields' temporaries at once, which overflowed a 4 KiB SBF frame
    /// in the leverage delegate; the largest value here is one 1 KB side.
    /// The caller must bind the account owner/key.
    #[inline(never)]
    pub fn cash_reserves_from_account_bytes(data: &[u8]) -> Result<(u64, u64)> {
        use anchor_lang::Discriminator;
        require!(data.starts_with(Self::DISCRIMINATOR), ErrorCode::BrokenInvariant);
        let mut cursor = &data[Self::DISCRIMINATOR.len()..];
        skip_field::<super::OracleState>(&mut cursor)?;
        skip_field::<u8>(&mut cursor)?;
        skip_field::<Pubkey>(&mut cursor)?;
        let base = side_cash_reserve(&mut cursor)?;
        let quote = side_cash_reserve(&mut cursor)?;
        Ok((base, quote))
    }

    pub(crate) fn validate_mint_domain(
        base_asset_mint: Pubkey,
        quote_asset_mint: Pubkey,
        srlp_mint: Pubkey,
        base_hlp_mint: Pubkey,
        quote_hlp_mint: Pubkey,
    ) -> Result<()> {
        require_keys_neq!(base_asset_mint, quote_asset_mint, ErrorCode::InvalidMint);
        require_keys_neq!(srlp_mint, base_asset_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(srlp_mint, quote_asset_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(base_hlp_mint, base_asset_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(base_hlp_mint, quote_asset_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(base_hlp_mint, srlp_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(quote_hlp_mint, base_asset_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(quote_hlp_mint, quote_asset_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(quote_hlp_mint, srlp_mint, ErrorCode::InvalidLpMintKey);
        require_keys_neq!(quote_hlp_mint, base_hlp_mint, ErrorCode::InvalidLpMintKey);
        Ok(())
    }

    /// The program reads one market layout. Every other version, including
    /// earlier layouts with identical bytes, is rejected rather than read at
    /// this layout's amount scale.
    pub fn assert_current_version(&self) -> Result<()> {
        require_eq!(self.version, MARKET_LAYOUT_VERSION, ErrorCode::InvalidVersion);
        Ok(())
    }

    pub fn assert_started(&self) -> Result<()> {
        self.assert_started_at(Clock::get()?.unix_timestamp)
    }

    pub(crate) fn assert_started_at(&self, unix_timestamp: i64) -> Result<()> {
        self.assert_current_version()?;
        require!(unix_timestamp >= self.config.start_time, ErrorCode::MarketNotStarted);
        Ok(())
    }

    pub fn side(&self, market_asset: MarketAsset) -> &MarketSide {
        match market_asset {
            MarketAsset::Base => &self.base_side,
            MarketAsset::Quote => &self.quote_side,
        }
    }

    pub fn side_mut(&mut self, market_asset: MarketAsset) -> &mut MarketSide {
        match market_asset {
            MarketAsset::Base => &mut self.base_side,
            MarketAsset::Quote => &mut self.quote_side,
        }
    }

    pub fn asset_for_mint(&self, mint: Pubkey) -> Result<MarketAsset> {
        if mint == self.base_side.asset_mint {
            return Ok(MarketAsset::Base);
        }
        if mint == self.quote_side.asset_mint {
            return Ok(MarketAsset::Quote);
        }
        err!(ErrorCode::InvalidMint)
    }

    pub fn asset_for_hlp_mint(&self, mint: Pubkey) -> Result<MarketAsset> {
        if mint == self.base_side.hlp_mint {
            return Ok(MarketAsset::Base);
        }
        if mint == self.quote_side.hlp_mint {
            return Ok(MarketAsset::Quote);
        }
        err!(ErrorCode::InvalidLpMintKey)
    }

    pub fn swap_sides(&self, asset_in: MarketAsset) -> (&MarketSide, &MarketSide) {
        match asset_in {
            MarketAsset::Base => (&self.base_side, &self.quote_side),
            MarketAsset::Quote => (&self.quote_side, &self.base_side),
        }
    }

    pub fn swap_sides_mut(&mut self, asset_in: MarketAsset) -> (&mut MarketSide, &mut MarketSide) {
        match asset_in {
            MarketAsset::Base => (&mut self.base_side, &mut self.quote_side),
            MarketAsset::Quote => (&mut self.quote_side, &mut self.base_side),
        }
    }
}

#[macro_export]
macro_rules! generate_market_seeds {
    ($market:expr) => {
        [
            MARKET_V2_SEED_PREFIX,
            $market.base_side.asset_mint.as_ref(),
            $market.quote_side.asset_mint.as_ref(),
            $market.params_hash.as_ref(),
            &[$market.bump],
        ]
    };
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct Risk {
    pub base_price_ema_e18: u128,
    pub quote_price_ema_e18: u128,
    pub directional_base_price_ema_e18: u128,
    pub directional_quote_price_ema_e18: u128,
    /// Signed remainders of the four price EMAs above, each the nearest whole
    /// unit, in billionths of a unit within [-NAD/2, NAD/2).
    pub base_price_ema_remainder_nad: i32,
    pub quote_price_ema_remainder_nad: i32,
    pub directional_base_price_ema_remainder_nad: i32,
    pub directional_quote_price_ema_remainder_nad: i32,
    pub cached_spot_base_price_e18: u128,
    pub cached_spot_quote_price_e18: u128,
    /// Last observed total active curve depth in market amount units (see Market).
    pub observed_curve_depth_nad: u128,
    /// EMA of total active curve depth in market amount units (see Market).
    pub curve_depth_ema_nad: u128,
    /// One-way depth for admitting new debt: it falls at once to the lowest
    /// observed depth and recovers with the longer of the depth EMA's half-life
    /// and six hours, so depth added and removed around a borrow cannot
    /// underwrite it. Zero before the first observation.
    pub admission_curve_depth_nad: u128,
    pub last_snapshot_slot: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct ReserveShares {
    pub srlp_supply: u64,
    /// srLP units burned directly through Token-2022 instead of through
    /// `remove_liquidity`. Their principal is forfeited and stays in
    /// `srlp_supply`, like `MIN_LIQUIDITY`, but they are excluded from the
    /// swap-fee and interest denominators so no new yield accrues to them.
    pub forfeited_srlp_supply: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct Reserves {
    /// Same-transaction collateral receivable. Included in backing, excluded
    /// from cash available to swaps, loans and withdrawals.
    pub flash_receivable: u64,
    // Virtual Reserves (r_virtual = r_cash + r_cash_backed_debt + r_hlp_live)
    /// Wider than SPL custody: includes cash, indexed public debt and synthetic
    /// hLP backing. Unpaid interest never becomes executable curve inventory.
    pub live_reserve: u128,
    // Cash Reserves (r_cash)
    pub cash_reserve: u64,
    /// Physical reserve-vault atoms removed from executable AMM inventory by
    /// base-hLP deleveraging. They are conservation-only bookkeeping, excluded
    /// from hLP NAV and exit output, and return to executable cash pro rata as
    /// base hLP exits.
    pub base_hlp_backing_inventory: u64,
    /// Quote-hLP counterpart of `base_hlp_backing_inventory`; never a second
    /// hLP NAV or withdrawal claim.
    pub quote_hlp_backing_inventory: u64,
    /// Physical reserve-vault atoms retained from toxicity surcharge for a
    /// future protected recenter. They are custody-backed but excluded from
    /// executable cash/live reserves, srLP NAV, and every withdrawal claim.
    pub protected_recenter_reserve: u64,
    /// Reserve-vault atoms owed to leverage positions from closes and
    /// decreases the outflow breaker could not pay at once: the sum of their
    /// `parked_payout`. Custody-backed, outside cash and live reserves, and
    /// paid out only by `withdraw_parked_payout`.
    pub parked_payout_liability: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketAsset {
    Base,
    Quote,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Default, InitSpace)]
pub struct MarketSide {
    pub asset_mint: Pubkey,
    pub asset_decimals: u8,
    pub hlp_mint: Pubkey,
    pub reserve_vault: Pubkey,
    pub collateral_vault: Pubkey,
    pub reserves: Reserves,
    pub shares: ReserveShares,
    pub fees: Fees,
    pub daily_borrow_bucket: DailyBorrowBucket,
}

// Boxing changes only in-memory placement; Borsh retains the same wire layout.
impl anchor_lang::Space for Box<AmmState> {
    const INIT_SPACE: usize = AmmState::INIT_SPACE;
}
impl anchor_lang::Space for Box<MarketSide> {
    const INIT_SPACE: usize = MarketSide::INIT_SPACE;
}

// Outflow circuit breaker state. Every instruction that moves an asset into or
// out of market custody, except swaps, liquidations and hLP rescues, is
// metered by the physical balance change of the market's canonical vaults
// (reserve, lending collateral and leverage collateral, per side). Two meters
// per side bound what can leave within a day, measured against a pessimistic
// balance that falls quickly and rises slowly: the cash meter watches the
// reserve and leverage collateral vaults, the custody meter all three. Inflows
// never add room, and no meter reads a price. See `transitions/outflow.rs` and
// `docs/OUTFLOW_BREAKER.md`.
/// Default share of a meter's floor that may leave per 24 hours (10%). The
/// futarchy authority may change the protocol-wide share; each market mirrors
/// it in `OutflowState::cap_bps`.
pub const DEFAULT_OUTFLOW_CAP_BPS: u16 = 1_000;
/// Borrows and payouts that no deposit refunds (claims, repaid leverage
/// withdrawals) may fill at most this share of a meter's cap, so LP exits and
/// collateral withdrawals always keep at least the rest of each day's capacity.
pub const OUTFLOW_LANE_SHARE_BPS: u16 = BPS_DENOMINATOR / 4 * 3;
/// However low the operator sets its absolute cap, each meter keeps at least
/// this share of its floor per 24 hours (unless the protocol share is lower),
/// so an operator can slow exits but never freeze them.
pub const OUTFLOW_OPERATOR_FLOOR_BPS: u16 = 500;
/// The floor follows a lower balance with this half-life ...
pub const OUTFLOW_FLOOR_FALL_HALF_LIFE_MS: u64 = 12 * 60 * 60 * 1_000;
/// ... and a higher one with this half-life (87.5% of a rise in 3 days), twice
/// as slowly as it falls.
pub const OUTFLOW_FLOOR_RISE_HALF_LIFE_MS: u64 = MS_PER_DAY;
/// For this long after the floor is first set it falls instantly to any lower
/// balance, so a seed held for one slot and then removed cannot leave a cap
/// sized on it.
pub const OUTFLOW_FLOOR_WARMUP_MS: u64 = MS_PER_DAY;

pub const OUTFLOW_CASH_METER: usize = 0;
pub const OUTFLOW_CUSTODY_METER: usize = 1;
pub const OUTFLOW_RESERVE_VAULT: usize = 0;
pub const OUTFLOW_COLLATERAL_VAULT: usize = 1;
pub const OUTFLOW_LEVERAGE_VAULT: usize = 2;

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct OutflowMeter {
    /// Used capacity in billionths of a raw token atom: raised by every metered
    /// outflow, lowered only by the linear refill, never by an inflow.
    pub level_nad: u128,
    /// Pessimistic balance of the vaults this meter watches, in billionths of
    /// a raw token atom.
    pub floor_nad: u128,
    /// One plus the slot at which the floor was first set; zero while unset.
    pub floor_init_slot: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
pub struct OutflowSide {
    /// `[cash, custody]`.
    pub meters: [OutflowMeter; 2],
    /// Balances of `[reserve, collateral, leverage]` vaults at the end of the
    /// last metered instruction that included each.
    pub observed: [u64; 3],
    /// Canonical leverage collateral vault, `["leverage_collateral", market,
    /// mint]`, fixed at market creation. The other two keys live in
    /// `MarketSide`.
    pub leverage_vault: Pubkey,
    /// Operator's absolute daily cap in raw atoms; zero means none. The
    /// effective cap of each meter is the smaller of this and the share cap.
    pub operator_cap: u64,
}

#[derive(Clone, Copy, Debug, Default, InitSpace, PartialEq, Eq)]
#[cfg_attr(feature = "idl-build", derive(AnchorSerialize, AnchorDeserialize))]
pub struct OutflowState {
    /// Guardian or futarchy pause: every metered outflow that adds risk or
    /// removes assets reverts, and so does every hLP rescue; liquidations and
    /// swaps keep running.
    pub withdrawals_paused: bool,
    /// Mirror of `FutarchyAuthority::outflow_cap_bps`.
    pub cap_bps: u16,
    pub last_slot: u64,
    /// `[base, quote]`.
    pub sides: [OutflowSide; 2],
}

impl anchor_lang::Space for Box<OutflowState> {
    const INIT_SPACE: usize = OutflowState::INIT_SPACE;
}

/// What an instruction is, for the breaker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutflowKind {
    /// Not metered: moves no custody, or is a swap, which the breaker
    /// excludes (checked by a test of the entry-point list).
    None,
    /// May fill a meter to `OUTFLOW_LANE_SHARE_BPS` of its cap.
    Borrow,
    /// A payout no deposit refunds: a claim (harvest, referral, operator
    /// revenue, protocol auction) or a repaid leverage withdrawal. May fill a
    /// meter to `OUTFLOW_LANE_SHARE_BPS` of its cap, so a stream of payouts can
    /// never take the room LP exits and collateral withdrawals need.
    Payout,
    /// May fill a meter to its cap.
    Outflow,
    /// Borrower or leverage liquidation, either half of a flash liquidation
    /// included: not metered and not stopped by the pause.
    Liquidation,
    /// hLP rescue, either half of an hLP flash included: not metered, but
    /// stopped by the pause.
    HlpRescue,
}

#[cfg(test)]
mod reload_tests {
    include!("../tests/state/market_reload.rs");
}

#[cfg(test)]
mod tranche_policy_tests {
    include!("../tests/transitions/tranches/policy.rs");
}
