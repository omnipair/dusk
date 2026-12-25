use anchor_lang::prelude::*;

use crate::{constants::*, errors::ErrorCode, math::mul_div_u128, state::*, transitions::amm::*};

/// A market launches at a price from `MIN_LAUNCH_PRICE_E18` to
/// `MAX_LAUNCH_PRICE_E18`: a bootstrap price at creation, or the price the
/// first deposit seeds. Only the launch is checked; later trades may move the
/// price outside this range.
pub(crate) fn require_supported_launch_price(price_e18: u128) -> Result<()> {
    require!(
        (MIN_LAUNCH_PRICE_E18..=MAX_LAUNCH_PRICE_E18).contains(&price_e18),
        ErrorCode::LaunchPriceOutOfRange
    );
    Ok(())
}

impl FeeProfile {
    pub fn validate(&self) -> Result<()> {
        validate_fee_share_caps(
            self.base_fee_bps,
            self.divergence_fee_share_cap_bps,
            self.volatility_fee_share_cap_bps,
        )?;
        // Validate both derived runtime rates when admitting a profile. The
        // swap solver recomputes them from the live path, while operator admission
        // must reject any profile whose configured extrema are not safely
        // representable.
        fee_share_cap_to_marginal_rate_nad(self.divergence_fee_share_cap_bps)?;
        let maximum_volatility_rate = asymptotic_scaled_rate_nad(
            self.volatility_accumulator_cap_nad as u128,
            self.volatility_fee_coefficient_nad,
        )?;
        require!(maximum_volatility_rate < NAD, ErrorCode::InvalidSwapFeeBps);
        require!(
            self.divergence_fee_coefficient_nad <= MAX_AMM_FEE_COEFFICIENT_NAD
                && self.volatility_fee_coefficient_nad <= MAX_AMM_FEE_COEFFICIENT_NAD,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            (MIN_HALF_LIFE_MS..=MAX_HALF_LIFE_MS).contains(&self.volatility_half_life_ms),
            ErrorCode::InvalidHalfLife
        );
        let volatility_signal_disabled = self.volatility_shock_cap_nad == 0 && self.volatility_accumulator_cap_nad == 0;
        let volatility_signal_valid = self.volatility_shock_cap_nad > 0
            && self.volatility_shock_cap_nad <= self.volatility_accumulator_cap_nad
            && self.volatility_accumulator_cap_nad <= MAX_AMM_VOLATILITY_NAD;
        require!(
            volatility_signal_disabled || volatility_signal_valid,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            self.volatility_fee_coefficient_nad == 0 || volatility_signal_valid,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            matches!(
                self.swap_fee_collect_mode,
                SWAP_FEE_COLLECT_INPUT_ASSET | SWAP_FEE_COLLECT_BASE_ONLY | SWAP_FEE_COLLECT_QUOTE_ONLY
            ),
            ErrorCode::InvalidMarketConfig
        );
        require_gte!(
            BPS_DENOMINATOR,
            self.compounding_fee_bps,
            ErrorCode::InvalidMarketConfig
        );

        let launch_fee_disabled = self.launch_fee_start_bps == 0
            && self.launch_fee_duration_seconds == 0
            && self.launch_fee_decay_mode == LAUNCH_FEE_DECAY_DISABLED
            && self.launch_market_price_step_bps == 0
            && self.launch_market_number_of_periods == 0
            && self.launch_market_reduction_factor_bps == 0;
        if !launch_fee_disabled {
            require!(
                self.launch_fee_start_bps > self.base_fee_bps
                    && (1..=MAX_LAUNCH_FEE_DURATION_SECONDS).contains(&self.launch_fee_duration_seconds)
                    && matches!(
                        self.launch_fee_decay_mode,
                        LAUNCH_FEE_DECAY_LINEAR | LAUNCH_FEE_DECAY_EXPONENTIAL
                    ),
                ErrorCode::InvalidMarketConfig
            );
            validate_fee_share_caps(
                self.launch_fee_start_bps,
                self.divergence_fee_share_cap_bps,
                self.volatility_fee_share_cap_bps,
            )?;
            let market_schedule_disabled = self.launch_market_price_step_bps == 0
                && self.launch_market_number_of_periods == 0
                && self.launch_market_reduction_factor_bps == 0;
            let market_schedule_enabled = self.launch_market_price_step_bps > 0
                && self.launch_market_number_of_periods > 0
                && self.launch_market_number_of_periods <= 64
                && self.launch_market_reduction_factor_bps > 0
                && self.launch_market_reduction_factor_bps < BPS_DENOMINATOR;
            require!(
                market_schedule_disabled || market_schedule_enabled,
                ErrorCode::InvalidMarketConfig
            );
            if market_schedule_enabled {
                require!(
                    matches!(
                        self.swap_fee_collect_mode,
                        SWAP_FEE_COLLECT_BASE_ONLY | SWAP_FEE_COLLECT_QUOTE_ONLY
                    ),
                    ErrorCode::InvalidMarketConfig
                );
            }
        }

        let rate_limit_disabled = self.launch_rate_limit_asset == LAUNCH_RATE_LIMIT_ASSET_DISABLED
            && self.launch_rate_limit_reference_nad == 0
            && self.launch_rate_limit_increment_bps == 0
            && self.launch_rate_limit_max_fee_bps == 0
            && self.launch_rate_limit_duration_seconds == 0;
        if !rate_limit_disabled {
            let scheduled_peak = if launch_fee_disabled {
                self.base_fee_bps
            } else {
                self.launch_fee_start_bps
            };
            require!(
                matches!(
                    self.launch_rate_limit_asset,
                    LAUNCH_RATE_LIMIT_ASSET_BASE | LAUNCH_RATE_LIMIT_ASSET_QUOTE
                ) && self.launch_rate_limit_reference_nad > 0
                    && self.launch_rate_limit_increment_bps > 0
                    && self.launch_rate_limit_max_fee_bps > self.base_fee_bps
                    && self.launch_rate_limit_max_fee_bps >= scheduled_peak
                    && (1..=MAX_LAUNCH_FEE_DURATION_SECONDS).contains(&self.launch_rate_limit_duration_seconds),
                ErrorCode::InvalidMarketConfig
            );
            validate_fee_share_caps(
                self.launch_rate_limit_max_fee_bps,
                self.divergence_fee_share_cap_bps,
                self.volatility_fee_share_cap_bps,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod config_tests {
    include!("../tests/transitions/market_config.rs");
}

#[cfg(test)]
mod market_tests {
    include!("../tests/transitions/market_parameters.rs");
}

impl MarketConfig {
    pub fn swap_fee_asset(&self, asset_in: MarketAsset) -> Result<MarketAsset> {
        match self.amm.swap_fee_collect_mode {
            SWAP_FEE_COLLECT_INPUT_ASSET => Ok(asset_in),
            SWAP_FEE_COLLECT_BASE_ONLY => Ok(MarketAsset::Base),
            SWAP_FEE_COLLECT_QUOTE_ONLY => Ok(MarketAsset::Quote),
            _ => err!(ErrorCode::InvalidMarketConfig),
        }
    }

    pub const fn fee_profile(&self) -> FeeProfile {
        FeeProfile {
            base_fee_bps: self.swap_fee_bps,
            divergence_fee_share_cap_bps: self.divergence_fee_share_cap_bps,
            volatility_fee_share_cap_bps: self.volatility_fee_share_cap_bps,
            divergence_fee_coefficient_nad: self.amm.divergence_fee_coefficient_nad,
            volatility_fee_coefficient_nad: self.amm.volatility_fee_coefficient_nad,
            volatility_half_life_ms: self.amm.volatility_half_life_ms,
            volatility_shock_cap_nad: self.amm.volatility_shock_cap_nad,
            volatility_accumulator_cap_nad: self.amm.volatility_cap_nad,
            swap_fee_collect_mode: self.amm.swap_fee_collect_mode,
            compounding_fee_bps: self.amm.compounding_fee_bps,
            launch_fee_start_bps: self.amm.launch_fee_start_bps,
            launch_fee_duration_seconds: self.amm.launch_fee_duration_seconds,
            launch_fee_decay_mode: self.amm.launch_fee_decay_mode,
            launch_market_price_step_bps: self.amm.launch_market_price_step_bps,
            launch_market_number_of_periods: self.amm.launch_market_number_of_periods,
            launch_market_reduction_factor_bps: self.amm.launch_market_reduction_factor_bps,
            launch_rate_limit_asset: self.amm.launch_rate_limit_asset,
            launch_rate_limit_reference_nad: self.amm.launch_rate_limit_reference_nad,
            launch_rate_limit_increment_bps: self.amm.launch_rate_limit_increment_bps,
            launch_rate_limit_max_fee_bps: self.amm.launch_rate_limit_max_fee_bps,
            launch_rate_limit_duration_seconds: self.amm.launch_rate_limit_duration_seconds,
        }
    }

    /// Applies one validated fee profile atomically; an invalid profile leaves
    /// the market configuration unchanged.
    pub fn apply_fee_profile(&mut self, profile: FeeProfile) -> Result<()> {
        profile.validate()?;
        let mut next = *self;
        next.copy_fee_profile_fields(profile);
        next.validate()?;
        *self = next;
        Ok(())
    }

    pub(crate) fn copy_fee_profile_fields(&mut self, profile: FeeProfile) {
        self.swap_fee_bps = profile.base_fee_bps;
        self.divergence_fee_share_cap_bps = profile.divergence_fee_share_cap_bps;
        self.volatility_fee_share_cap_bps = profile.volatility_fee_share_cap_bps;
        self.amm.divergence_fee_coefficient_nad = profile.divergence_fee_coefficient_nad;
        self.amm.volatility_fee_coefficient_nad = profile.volatility_fee_coefficient_nad;
        self.amm.volatility_half_life_ms = profile.volatility_half_life_ms;
        self.amm.volatility_shock_cap_nad = profile.volatility_shock_cap_nad;
        self.amm.volatility_cap_nad = profile.volatility_accumulator_cap_nad;
        self.amm.swap_fee_collect_mode = profile.swap_fee_collect_mode;
        self.amm.compounding_fee_bps = profile.compounding_fee_bps;
        self.amm.launch_fee_start_bps = profile.launch_fee_start_bps;
        self.amm.launch_fee_duration_seconds = profile.launch_fee_duration_seconds;
        self.amm.launch_fee_decay_mode = profile.launch_fee_decay_mode;
        self.amm.launch_market_price_step_bps = profile.launch_market_price_step_bps;
        self.amm.launch_market_number_of_periods = profile.launch_market_number_of_periods;
        self.amm.launch_market_reduction_factor_bps = profile.launch_market_reduction_factor_bps;
        self.amm.launch_rate_limit_asset = profile.launch_rate_limit_asset;
        self.amm.launch_rate_limit_reference_nad = profile.launch_rate_limit_reference_nad;
        self.amm.launch_rate_limit_increment_bps = profile.launch_rate_limit_increment_bps;
        self.amm.launch_rate_limit_max_fee_bps = profile.launch_rate_limit_max_fee_bps;
        self.amm.launch_rate_limit_duration_seconds = profile.launch_rate_limit_duration_seconds;
    }

    /// Effective base fee for one swap. Launch protection is a bounded,
    /// clock-derived premium and therefore needs no keeper or mutable ramp
    /// state. Linear mode decays continuously by integer seconds;
    /// exponential mode uses sixteen deterministic halving periods.
    pub fn effective_base_fee_bps_at(&self, unix_timestamp: i64) -> Result<u16> {
        let amm = self.amm;
        if amm.launch_fee_decay_mode == LAUNCH_FEE_DECAY_DISABLED {
            return Ok(self.swap_fee_bps);
        }
        require!(
            amm.launch_fee_start_bps >= self.swap_fee_bps && amm.launch_fee_duration_seconds > 0,
            ErrorCode::InvalidMarketConfig
        );
        let elapsed = unix_timestamp.saturating_sub(self.start_time).max(0) as u64;
        if elapsed >= amm.launch_fee_duration_seconds {
            return Ok(self.swap_fee_bps);
        }
        let premium = u64::from(
            amm.launch_fee_start_bps
                .checked_sub(self.swap_fee_bps)
                .ok_or(ErrorCode::InvalidMarketConfig)?,
        );
        let remaining_premium = match amm.launch_fee_decay_mode {
            LAUNCH_FEE_DECAY_LINEAR => {
                let remaining = amm
                    .launch_fee_duration_seconds
                    .checked_sub(elapsed)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
                premium
                    .checked_mul(remaining)
                    .and_then(|value| value.checked_add(amm.launch_fee_duration_seconds - 1))
                    .and_then(|value| value.checked_div(amm.launch_fee_duration_seconds))
                    .ok_or(ErrorCode::MarketMathOverflow)?
            }
            LAUNCH_FEE_DECAY_EXPONENTIAL => {
                let period = elapsed
                    .checked_mul(LAUNCH_FEE_EXPONENTIAL_PERIODS)
                    .and_then(|value| value.checked_div(amm.launch_fee_duration_seconds))
                    .ok_or(ErrorCode::MarketMathOverflow)?
                    .min(LAUNCH_FEE_EXPONENTIAL_PERIODS - 1);
                let divisor = 1_u64.checked_shl(period as u32).ok_or(ErrorCode::MarketMathOverflow)?;
                premium
                    .checked_add(divisor - 1)
                    .and_then(|value| value.checked_div(divisor))
                    .ok_or(ErrorCode::MarketMathOverflow)?
            }
            _ => return err!(ErrorCode::InvalidMarketConfig),
        };
        u16::try_from(
            u64::from(self.swap_fee_bps)
                .checked_add(remaining_premium)
                .ok_or(ErrorCode::MarketMathOverflow)?,
        )
        .map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    fn effective_market_cap_fee_bps_at(
        &self,
        unix_timestamp: i64,
        current_base_price_e18: u128,
        reference_base_price_e18: u128,
        progress_offset: u16,
    ) -> Result<u16> {
        let amm = self.amm;
        require!(
            amm.launch_market_price_step_bps > 0
                && amm.launch_market_number_of_periods > 0
                && amm.launch_market_reduction_factor_bps > 0
                && reference_base_price_e18 > 0
                && current_base_price_e18 > 0,
            ErrorCode::InvalidMarketConfig
        );
        let elapsed = unix_timestamp.saturating_sub(self.start_time).max(0) as u64;
        if elapsed >= amm.launch_fee_duration_seconds {
            return Ok(self.swap_fee_bps);
        }
        let (current, reference) = match amm.swap_fee_collect_mode {
            // Quote-only fees identify Base as the launch asset. Its price is
            // already expressed as Quote per Base.
            SWAP_FEE_COLLECT_QUOTE_ONLY => (current_base_price_e18, reference_base_price_e18),
            // Base-only fees identify Quote as the launch asset, so compare
            // the reciprocal price without materializing a rounded inverse.
            SWAP_FEE_COLLECT_BASE_ONLY => (reference_base_price_e18, current_base_price_e18),
            _ => return err!(ErrorCode::InvalidMarketConfig),
        };
        let price_steps = if current <= reference {
            0
        } else {
            // floor((current - reference) * 10_000 / (reference * step)), in
            // two exact floors so no product of a price can overflow.
            mul_div_u128(current - reference, BPS_DENOMINATOR as u128, reference)?
                / u128::from(amm.launch_market_price_step_bps)
        };
        let periods = u128::from(progress_offset)
            .checked_add(price_steps)
            .ok_or(ErrorCode::MarketMathOverflow)?
            .min(u128::from(amm.launch_market_number_of_periods));
        let mut fee = u128::from(amm.launch_fee_start_bps);
        match amm.launch_fee_decay_mode {
            LAUNCH_FEE_DECAY_LINEAR => {
                fee = fee.saturating_sub(
                    periods
                        .checked_mul(u128::from(amm.launch_market_reduction_factor_bps))
                        .ok_or(ErrorCode::MarketMathOverflow)?,
                );
            }
            LAUNCH_FEE_DECAY_EXPONENTIAL => {
                let remaining_bps = u128::from(
                    BPS_DENOMINATOR
                        .checked_sub(amm.launch_market_reduction_factor_bps)
                        .ok_or(ErrorCode::InvalidMarketConfig)?,
                );
                for _ in 0..periods {
                    fee = fee
                        .checked_mul(remaining_bps)
                        .and_then(|value| value.checked_add(BPS_DENOMINATOR as u128 - 1))
                        .and_then(|value| value.checked_div(BPS_DENOMINATOR as u128))
                        .ok_or(ErrorCode::MarketMathOverflow)?;
                }
            }
            _ => return err!(ErrorCode::InvalidMarketConfig),
        }
        u16::try_from(fee.max(u128::from(self.swap_fee_bps))).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    /// Compose the time scheduler with the launch buy-size limiter. The time
    /// schedule protects *when* a swap executes and applies in both
    /// directions. The rate limiter protects *how much of the configured
    /// launch asset is bought* in one swap. It is stateless and therefore does
    /// not require an Alpha Vault, keeper, counter, or extra account.
    pub fn effective_base_fee_bps_for_swap_at(
        &self,
        asset_in: MarketAsset,
        gross_input_nad: u128,
        unix_timestamp: i64,
        current_base_price_e18: u128,
        launch_reference_price_e18: u128,
        launch_fee_progress_offset: u16,
    ) -> Result<u16> {
        let amm = self.amm;
        let market_cap_schedule = amm.launch_market_price_step_bps > 0;
        let scheduled_fee_bps = if market_cap_schedule {
            self.effective_market_cap_fee_bps_at(
                unix_timestamp,
                current_base_price_e18,
                launch_reference_price_e18,
                launch_fee_progress_offset,
            )?
        } else {
            self.effective_base_fee_bps_at(unix_timestamp)?
        };
        if amm.launch_rate_limit_asset == LAUNCH_RATE_LIMIT_ASSET_DISABLED {
            return Ok(scheduled_fee_bps);
        }

        let elapsed = unix_timestamp.saturating_sub(self.start_time).max(0) as u64;
        if elapsed >= amm.launch_rate_limit_duration_seconds {
            return Ok(scheduled_fee_bps);
        }
        let launch_asset = match amm.launch_rate_limit_asset {
            LAUNCH_RATE_LIMIT_ASSET_BASE => MarketAsset::Base,
            LAUNCH_RATE_LIMIT_ASSET_QUOTE => MarketAsset::Quote,
            _ => return err!(ErrorCode::InvalidMarketConfig),
        };
        if asset_in.opposite() != launch_asset || gross_input_nad == 0 {
            return Ok(scheduled_fee_bps);
        }

        let reference = u128::from(amm.launch_rate_limit_reference_nad);
        require!(reference > 0, ErrorCode::InvalidMarketConfig);
        let reference_units = gross_input_nad
            .checked_add(reference - 1)
            .and_then(|value| value.checked_div(reference))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let premium_steps = reference_units.saturating_sub(1);
        let size_premium_bps = premium_steps
            .checked_mul(u128::from(amm.launch_rate_limit_increment_bps))
            .ok_or(ErrorCode::MarketMathOverflow)?;
        let effective = u128::from(scheduled_fee_bps)
            .checked_add(size_premium_bps)
            .ok_or(ErrorCode::MarketMathOverflow)?
            .min(u128::from(amm.launch_rate_limit_max_fee_bps));
        u16::try_from(effective).map_err(|_| ErrorCode::MarketMathOverflow.into())
    }

    pub fn launch_rate_limit_active_for_swap(&self, asset_in: MarketAsset, unix_timestamp: i64) -> bool {
        let protected_asset = match self.amm.launch_rate_limit_asset {
            LAUNCH_RATE_LIMIT_ASSET_BASE => MarketAsset::Base,
            LAUNCH_RATE_LIMIT_ASSET_QUOTE => MarketAsset::Quote,
            _ => return false,
        };
        if asset_in.opposite() != protected_asset || unix_timestamp < self.start_time {
            return false;
        }
        let elapsed = unix_timestamp.saturating_sub(self.start_time) as u64;
        elapsed < self.amm.launch_rate_limit_duration_seconds
    }

    pub fn validate(&self) -> Result<()> {
        self.fee_profile().validate()?;
        require_eq!(
            self.target_hlp_leverage_bps,
            BPS_DENOMINATOR.checked_mul(2).ok_or(ErrorCode::InvalidMarketConfig)?,
            ErrorCode::InvalidMarketConfig
        );
        require!(
            self.max_daily_borrow_bps <= MAX_DAILY_BORROW_BPS
                && (1..=BPS_DENOMINATOR).contains(&self.settlement_divergence_bps),
            ErrorCode::InvalidMarketConfig
        );
        require!(
            price_half_life_in_bounds(self.ema_half_life_ms)
                && price_half_life_in_bounds(self.directional_ema_half_life_ms)
                && half_life_in_bounds(self.curve_depth_ema_half_life_ms),
            ErrorCode::InvalidMarketConfig
        );
        require!(
            self.global_health_contribution_cap_bps >= BPS_DENOMINATOR,
            ErrorCode::InvalidMarketConfig
        );
        self.irm.validate()?;
        self.amm.validate()?;
        let curve = self.amm.concentrated_curve_parameters()?;
        require!(
            curve.is_cpmm() || self.amm.adjustment_step_nad > 0,
            ErrorCode::InvalidMarketConfig
        );
        // A round trip across curve reconstruction can return slightly more
        // than its input. The base fee must exceed that excess.
        require!(
            curve.is_cpmm() || self.swap_fee_bps >= MIN_CONCENTRATED_SWAP_FEE_BPS,
            ErrorCode::ConcentratedSwapFeeBelowMinimum
        );
        Ok(())
    }

    /// Trading opens no earlier than the market exists. An unset start (0), or
    /// one that passed while the creator signed, becomes the creation time, so
    /// the launch fee and launch rate limit run their full course from launch.
    pub fn opening_no_earlier_than(mut self, unix_timestamp: i64) -> Self {
        self.start_time = self.start_time.max(unix_timestamp);
        self
    }
}

fn half_life_in_bounds(half_life_ms: u64) -> bool {
    (MIN_HALF_LIFE_MS..=MAX_HALF_LIFE_MS).contains(&half_life_ms)
}

fn price_half_life_in_bounds(half_life_ms: u64) -> bool {
    (MIN_HALF_LIFE_MS..=MAX_PRICE_EMA_HALF_LIFE_MS).contains(&half_life_ms)
}

impl Market {
    /// The same operator policy applies to every pool. There are no LP-owned
    /// approval baselines, movement budgets, or voting-based exceptions.
    pub fn validate_operator_updates(&self, updates: &[MarketParameterUpdate]) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        self.validate_parameter_updates(updates)?;
        Ok(())
    }

    // Keep the two side values and full state initialization in a separate
    // SBF frame from the instruction's metadata and vault account setup.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub fn initialize(
        &mut self,
        srlp_mint: Pubkey,
        base_side: Box<MarketSide>,
        quote_side: Box<MarketSide>,
        config: MarketConfig,
        base_hlp_srlp_vault: Pubkey,
        quote_hlp_srlp_vault: Pubkey,
        params_hash: [u8; 32],
        initial_liquidity_authority: Pubkey,
        bootstrap_price_e18: u128,
        launch_fee_progress_offset: u16,
        current_slot: u64,
        bump: u8,
    ) -> Result<()> {
        config.validate()?;
        require!(
            launch_fee_progress_offset <= config.amm.launch_market_number_of_periods,
            ErrorCode::InvalidMarketConfig
        );
        if bootstrap_price_e18 > 0 {
            require_supported_launch_price(bootstrap_price_e18)?;
        }
        Self::validate_mint_domain(
            base_side.asset_mint,
            quote_side.asset_mint,
            srlp_mint,
            base_side.hlp_mint,
            quote_side.hlp_mint,
        )?;
        self.version = MARKET_LAYOUT_VERSION;
        self.srlp_mint = srlp_mint;
        self.base_side = base_side;
        self.quote_side = quote_side;
        self.config = config;
        // Reserves are empty at market creation. The first balanced-liquidity
        // checkpoint initializes center, depth/share, and the applied parameters.
        *self.amm = AmmState::default();
        self.amm.launch_reference_price_e18 = bootstrap_price_e18;
        self.amm.launch_fee_progress_offset = launch_fee_progress_offset;
        self.debt = Debt {
            base_borrow_index_nad: NAD as u128,
            quote_borrow_index_nad: NAD as u128,
            base_borrow_apr_nad: config.irm.initial_apr_nad as u128,
            quote_borrow_apr_nad: config.irm.initial_apr_nad as u128,
            base_last_accrual_slot: current_slot,
            quote_last_accrual_slot: current_slot,
            ..Debt::default()
        };
        self.tranches = TrancheCapital::default();
        self.junior_exit_config = JuniorExitConfig::default();
        self.tranche_policy = crate::state::TranchePolicy::default();
        self.junior_mint = Pubkey::default();
        self.base_hlp_vault = {
            let mut vault = HlpVault::default();
            vault.initialize(base_hlp_srlp_vault);
            vault
        };
        self.quote_hlp_vault = {
            let mut vault = HlpVault::default();
            vault.initialize(quote_hlp_srlp_vault);
            vault
        };
        self.risk = Risk {
            last_snapshot_slot: current_slot,
            ..Risk::default()
        };
        self.params_hash = params_hash;
        self.initial_liquidity_authority = initial_liquidity_authority;
        self.operator = OperatorState::new(initial_liquidity_authority);
        self.parameter_revisions = [0; crate::state::PARAMETER_FAMILY_COUNT];
        self.last_marginal_observation_e18 = 0;
        self.curve_revision = 0;
        self.risk_revision = 0;
        self.last_update_slot = current_slot;
        self.reduce_only = false;
        self.bump = bump;
        Ok(())
    }

    pub(crate) fn require_initial_liquidity_authority(&self, signer: Pubkey) -> Result<()> {
        if self.base_side.shares.srlp_supply == 0 {
            require_keys_eq!(
                signer,
                self.initial_liquidity_authority,
                ErrorCode::InvalidInitialLiquidityAuthority
            );
        }
        Ok(())
    }

    pub fn assert_live_with_futarchy(&self, futarchy_authority: &FutarchyAuthority) -> Result<()> {
        self.assert_live_with_futarchy_at(futarchy_authority, Clock::get()?.unix_timestamp)
    }

    /// Allows ordinary srLP capital to be seeded before the configured trading
    /// start while preserving the same version and reduce-only guards used by
    /// live risk-increasing operations. Borrowing, opening or increasing
    /// leverage, and hLP funding remain gated by `assert_live_with_futarchy_at`.
    /// Spot trading and risk-reducing actions remain available in reduce-only.
    pub(crate) fn assert_liquidity_seeding_available_with_futarchy(
        &self,
        futarchy_authority: &FutarchyAuthority,
    ) -> Result<()> {
        self.assert_current_version()?;
        require!(
            !futarchy_authority.is_reduce_only(self.reduce_only),
            ErrorCode::ReduceOnlyMode
        );
        Ok(())
    }

    pub(crate) fn assert_live_with_futarchy_at(
        &self,
        futarchy_authority: &FutarchyAuthority,
        unix_timestamp: i64,
    ) -> Result<()> {
        self.assert_started_at(unix_timestamp)?;
        require!(
            !futarchy_authority.is_reduce_only(self.reduce_only),
            ErrorCode::ReduceOnlyMode
        );
        Ok(())
    }

    pub fn assert_launch_settings_unchanged_after_start(
        &self,
        updates: &[MarketParameterUpdate],
        now: i64,
    ) -> Result<()> {
        if now < self.config.start_time {
            return Ok(());
        }
        let old = self.config.fee_profile();
        // Launch settings are frozen only while they can still act. Once both
        // launch windows have ended, governance may clear them entirely, which
        // also lifts the constraints they put on later fee parameters.
        let launch_end = self.config.start_time.saturating_add(
            old.launch_fee_duration_seconds
                .max(old.launch_rate_limit_duration_seconds)
                .min(i64::MAX as u64) as i64,
        );
        for update in updates {
            if let MarketParameterUpdate::Fee(next) = update {
                let clears_launch = next.launch_fee_start_bps == 0
                    && next.launch_fee_duration_seconds == 0
                    && next.launch_fee_decay_mode == LAUNCH_FEE_DECAY_DISABLED
                    && next.launch_market_price_step_bps == 0
                    && next.launch_market_number_of_periods == 0
                    && next.launch_market_reduction_factor_bps == 0
                    && next.launch_rate_limit_asset == LAUNCH_RATE_LIMIT_ASSET_DISABLED
                    && next.launch_rate_limit_reference_nad == 0
                    && next.launch_rate_limit_increment_bps == 0
                    && next.launch_rate_limit_max_fee_bps == 0
                    && next.launch_rate_limit_duration_seconds == 0;
                if clears_launch && now >= launch_end {
                    continue;
                }
                require!(
                    old.launch_fee_start_bps == next.launch_fee_start_bps
                        && old.launch_fee_duration_seconds == next.launch_fee_duration_seconds
                        && old.launch_fee_decay_mode == next.launch_fee_decay_mode
                        && old.launch_market_price_step_bps == next.launch_market_price_step_bps
                        && old.launch_market_number_of_periods == next.launch_market_number_of_periods
                        && old.launch_market_reduction_factor_bps == next.launch_market_reduction_factor_bps
                        && old.launch_rate_limit_asset == next.launch_rate_limit_asset
                        && old.launch_rate_limit_reference_nad == next.launch_rate_limit_reference_nad
                        && old.launch_rate_limit_increment_bps == next.launch_rate_limit_increment_bps
                        && old.launch_rate_limit_max_fee_bps == next.launch_rate_limit_max_fee_bps
                        && old.launch_rate_limit_duration_seconds == next.launch_rate_limit_duration_seconds,
                    ErrorCode::LaunchSettingsImmutable
                );
            }
        }
        Ok(())
    }

    /// Validate a proposal's updates without permitting unrelated
    /// configuration fields to move with them: one to seven, at most one per
    /// family in ascending family order, each a real change within its own
    /// family's bounds, and the configuration they produce together valid as
    /// a whole. Returns that configuration.
    pub fn validate_parameter_updates(&self, updates: &[MarketParameterUpdate]) -> Result<MarketConfig> {
        validate_parameter_update_set(updates)?;
        let mut next = self.config;
        for update in updates {
            match update {
                MarketParameterUpdate::Fee(profile) => {
                    require!(
                        self.config.fee_profile() != *profile,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                    next.apply_fee_profile(*profile)?;
                }
                MarketParameterUpdate::Concentration {
                    peak_amplification_nad,
                    core_half_width_bps,
                    fade_width_bps,
                    ramp_duration_slots,
                } => {
                    let target = ConcentratedCurveParameters {
                        peak_amplification_nad: *peak_amplification_nad,
                        core_half_width_bps: *core_half_width_bps,
                        fade_width_bps: *fade_width_bps,
                    };
                    target.validate(MAX_AMM_AMPLIFICATION_NAD)?;
                    ConcentrationRamp::validate_target(
                        self.config.amm.concentrated_curve_parameters()?,
                        target,
                        *ramp_duration_slots,
                    )?;
                    require!(
                        self.config.amm.concentrated_curve_parameters()? != target
                            || self.amm.concentration_ramp.active,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                    next.amm.set_concentrated_curve_parameters(target)?;
                }
                MarketParameterUpdate::Irm(irm) => {
                    next.irm = irm.apply(self.config.irm)?;
                    require!(self.config.irm != next.irm, ErrorCode::ParameterUpdateNotMeaningful);
                }
                MarketParameterUpdate::EmaHalfLives {
                    price_ms,
                    directional_price_ms,
                    curve_depth_ms,
                    center_price_ms,
                } => {
                    require!(
                        price_half_life_in_bounds(*price_ms)
                            && price_half_life_in_bounds(*directional_price_ms)
                            && half_life_in_bounds(*curve_depth_ms)
                            && price_half_life_in_bounds(*center_price_ms),
                        ErrorCode::InvalidHalfLife
                    );
                    require!(
                        self.config.ema_half_life_ms != *price_ms
                            || self.config.directional_ema_half_life_ms != *directional_price_ms
                            || self.config.curve_depth_ema_half_life_ms != *curve_depth_ms
                            || self.config.amm.center_ema_half_life_ms != *center_price_ms,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                    next.ema_half_life_ms = *price_ms;
                    next.directional_ema_half_life_ms = *directional_price_ms;
                    next.curve_depth_ema_half_life_ms = *curve_depth_ms;
                    next.amm.center_ema_half_life_ms = *center_price_ms;
                }
                MarketParameterUpdate::DailyBorrowLimit { max_daily_borrow_bps } => {
                    require!(
                        *max_daily_borrow_bps <= MAX_DAILY_BORROW_BPS,
                        ErrorCode::InvalidParameterUpdate
                    );
                    require!(
                        self.config.max_daily_borrow_bps != *max_daily_borrow_bps,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                    next.max_daily_borrow_bps = *max_daily_borrow_bps;
                }
                MarketParameterUpdate::OutflowCap {
                    base_amount,
                    quote_amount,
                } => {
                    require!(
                        self.outflow.sides[0].operator_cap != *base_amount
                            || self.outflow.sides[1].operator_cap != *quote_amount,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                }
                MarketParameterUpdate::DailyHlpFundingLimit {
                    max_daily_hlp_funding_bps,
                } => {
                    require!(
                        *max_daily_hlp_funding_bps <= MAX_DAILY_BORROW_BPS,
                        ErrorCode::InvalidParameterUpdate
                    );
                    require!(
                        self.hlp_funding_limit.max_daily_bps != *max_daily_hlp_funding_bps,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                }
                MarketParameterUpdate::CenterController { adjustment_step_nad } => {
                    require!(
                        self.config.amm.adjustment_step_nad != *adjustment_step_nad,
                        ErrorCode::ParameterUpdateNotMeaningful
                    );
                    require!(*adjustment_step_nad > 0, ErrorCode::InvalidMarketConfig);
                    next.amm.adjustment_step_nad = *adjustment_step_nad;
                }
                MarketParameterUpdate::Tranche {
                    junior_income_share_bps,
                } => {
                    let policy = crate::state::TranchePolicy {
                        junior_income_share_bps: *junior_income_share_bps,
                    };
                    policy.validate()?;
                    require!(self.tranche_policy != policy, ErrorCode::ParameterUpdateNotMeaningful);
                }
            }
        }
        next.validate()?;
        Ok(next)
    }

    /// Authenticate the immutable creation-time oracle policy, then checkpoint
    /// the previous parameters before applying a timelocked operator bundle.
    pub(crate) fn execute_parameter_updates_authenticated(
        &mut self,
        updates: &[MarketParameterUpdate],
        clock: &Clock,
        accounts: &[AccountInfo],
    ) -> Result<()> {
        self.assert_launch_settings_unchanged_after_start(updates, clock.unix_timestamp)?;
        self.bind_oracle(accounts, clock)?;
        self.execute_parameter_updates_inner(updates, clock.slot)
    }

    #[inline(never)]
    fn execute_parameter_updates_inner(&mut self, updates: &[MarketParameterUpdate], current_slot: u64) -> Result<()> {
        self.assert_current_version()?;
        let next_config = self.validate_parameter_updates(updates)?;
        let previous_oracle = self.oracle.clone();
        let previous_config = self.config;
        let previous_base_side = self.base_side.clone();
        let previous_quote_side = self.quote_side.clone();
        let previous_amm = self.amm.clone();
        let previous_debt = self.debt;
        let previous_base_hlp_vault = self.base_hlp_vault;
        let previous_quote_hlp_vault = self.quote_hlp_vault;
        let previous_risk = self.risk;
        let previous_tranche_policy = self.tranche_policy;
        let previous_junior_exit_config = self.junior_exit_config;
        let previous_revisions = self.parameter_revisions;
        let previous_last_marginal_observation_nad = self.last_marginal_observation_e18;
        let previous_curve_revision = self.curve_revision;
        let previous_risk_revision = self.risk_revision;
        let previous_last_update_slot = self.last_update_slot;
        let previous_outflow = *self.outflow;
        let previous_hlp_funding_limit = self.hlp_funding_limit;
        let previous_oracle_ceiling_loss = self.oracle_ceiling_loss;

        let apply_result = (|| {
            // No elapsed interest, EMA decay, or risk integration may be
            // retroactively evaluated under the newly selected parameters.
            self.accrue_interest_to_slot(current_slot)?;
            if self.amm.initialized {
                self.amm
                    .observe_slot_from_validated_config(&previous_config.amm, current_slot)?;
            }
            self.refresh_risk_at_slot(current_slot)?;
            self.assert_parameter_execution_utilization()?;

            // Every family closes its elapsed windows under the old values
            // before any value moves, so one family's change never reaches
            // back into another's accounting.
            for update in updates {
                match update {
                    MarketParameterUpdate::DailyBorrowLimit { .. } => {
                        // Close elapsed refill under the old governed rate. The
                        // newly selected rate applies only from this slot onward.
                        let old_limit_bps = self.config.max_daily_borrow_bps;
                        let base_limit = self.daily_limit_for_side(MarketAsset::Base, old_limit_bps)?;
                        let quote_limit = self.daily_limit_for_side(MarketAsset::Quote, old_limit_bps)?;
                        self.base_side
                            .daily_borrow_bucket
                            .decay_to_slot(base_limit, current_slot)?;
                        self.quote_side
                            .daily_borrow_bucket
                            .decay_to_slot(quote_limit, current_slot)?;
                    }
                    MarketParameterUpdate::OutflowCap {
                        base_amount,
                        quote_amount,
                    } => {
                        // Close elapsed refill under the old caps first.
                        self.advance_outflow_to(current_slot)?;
                        self.outflow.sides[0].operator_cap = *base_amount;
                        self.outflow.sides[1].operator_cap = *quote_amount;
                    }
                    MarketParameterUpdate::DailyHlpFundingLimit {
                        max_daily_hlp_funding_bps,
                    } => {
                        // Close elapsed refill under the old rate first.
                        let old_limit_bps = self.hlp_funding_limit.max_daily_bps;
                        for asset in [MarketAsset::Base, MarketAsset::Quote] {
                            let limit = self.daily_limit_for_side(asset, old_limit_bps)?;
                            self.hlp_funding_limit
                                .bucket_mut(asset)
                                .decay_to_slot(limit, current_slot)?;
                        }
                        self.hlp_funding_limit.max_daily_bps = *max_daily_hlp_funding_bps;
                    }
                    MarketParameterUpdate::Tranche {
                        junior_income_share_bps,
                    } => {
                        self.tranche_policy = crate::state::TranchePolicy {
                            junior_income_share_bps: *junior_income_share_bps,
                        };
                        self.base_side.fees.junior.income_share_bps = *junior_income_share_bps;
                        self.quote_side.fees.junior.income_share_bps = *junior_income_share_bps;
                    }
                    _ => {}
                }
            }

            self.config = next_config;
            if let Some(duration) = updates.iter().find_map(|update| match update {
                MarketParameterUpdate::Concentration {
                    ramp_duration_slots, ..
                } => Some(*ramp_duration_slots),
                _ => None,
            }) {
                self.amm.concentration_ramp = ConcentrationRamp {
                    active: true,
                    start: previous_config.amm.concentrated_curve_parameters()?,
                    target: next_config.amm.concentrated_curve_parameters()?,
                    start_slot: current_slot,
                    end_slot: current_slot
                        .checked_add(duration)
                        .ok_or(ErrorCode::MarketMathOverflow)?,
                    last_attempt_slot: current_slot,
                };
                self.config
                    .amm
                    .set_concentrated_curve_parameters(previous_config.amm.concentrated_curve_parameters()?)?;
            }

            // Side effects read the final configuration, so a curve shape and
            // a center controller changed together each see the other's new
            // values.
            for update in updates {
                match update {
                    MarketParameterUpdate::Fee(_) if self.amm.initialized => {
                        self.amm.invalidate_deferred_controller_target();
                    }
                    MarketParameterUpdate::Concentration { .. } => {
                        self.amm.invalidate_deferred_controller_target();
                    }
                    MarketParameterUpdate::CenterController { .. } => {
                        if self.config.amm.adjustment_step_nad == 0
                            || self.config.amm.concentrated_curve_parameters()?.is_cpmm()
                        {
                            self.release_protected_recenter_reserves()?;
                        }
                        if self.amm.initialized {
                            self.amm.invalidate_deferred_controller_target();
                        }
                    }
                    _ => {}
                }
            }

            self.finalize_amm_transition(current_slot)?;

            self.refresh_risk_at_slot(current_slot)?;
            for update in updates {
                let family_index = update.family().code() as usize;
                self.parameter_revisions[family_index] = self.parameter_revisions[family_index]
                    .checked_add(1)
                    .ok_or(ErrorCode::MarketMathOverflow)?;
            }
            Ok(())
        })();

        if apply_result.is_err() {
            self.oracle = previous_oracle;
            self.config = previous_config;
            self.base_side = previous_base_side;
            self.quote_side = previous_quote_side;
            self.amm = previous_amm;
            self.debt = previous_debt;
            self.base_hlp_vault = previous_base_hlp_vault;
            self.quote_hlp_vault = previous_quote_hlp_vault;
            self.risk = previous_risk;
            self.tranche_policy = previous_tranche_policy;
            self.junior_exit_config = previous_junior_exit_config;
            self.parameter_revisions = previous_revisions;
            self.last_marginal_observation_e18 = previous_last_marginal_observation_nad;
            self.curve_revision = previous_curve_revision;
            self.risk_revision = previous_risk_revision;
            self.last_update_slot = previous_last_update_slot;
            *self.outflow = previous_outflow;
            self.hlp_funding_limit = previous_hlp_funding_limit;
            self.oracle_ceiling_loss = previous_oracle_ceiling_loss;
        }
        apply_result
    }

    pub fn assert_parameter_execution_utilization(&self) -> Result<()> {
        require!(
            self.lending_utilization_bps(MarketAsset::Base)? < PARAMETER_EXECUTION_MAX_UTILIZATION_BPS
                && self.lending_utilization_bps(MarketAsset::Quote)? < PARAMETER_EXECUTION_MAX_UTILIZATION_BPS,
            ErrorCode::UtilizationGuardExceeded
        );
        Ok(())
    }
}

#[cfg(test)]
include!("../tests/support/market_config.rs");
