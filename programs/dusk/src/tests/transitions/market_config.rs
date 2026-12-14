use super::*;
use crate::constants::MAX_PARAMETER_FEE_BPS;

fn valid_config() -> MarketConfig {
    MarketConfig {
        swap_fee_bps: 30,
        divergence_fee_share_cap_bps: 2_000,
        volatility_fee_share_cap_bps: 2_000,
        target_hlp_leverage_bps: 20_000,
        settlement_divergence_bps: 500,
        ema_half_life_ms: 60_000,
        directional_ema_half_life_ms: 60_000,
        curve_depth_ema_half_life_ms: 60_000,
        max_daily_borrow_bps: 2_000,
        global_health_contribution_cap_bps: 15_000,
        amm: Default::default(),
        irm: IrmConfig::default(),
        start_time: 0,
    }
}

#[test]
fn fee_caps_accept_the_5000_bps_edge_and_reject_any_excess() {
    let mut config = valid_config();
    config.swap_fee_bps = 1_000;
    config.divergence_fee_share_cap_bps = 2_000;
    config.volatility_fee_share_cap_bps = 2_000;
    config.validate().unwrap();

    config.volatility_fee_share_cap_bps += 1;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidSwapFeeBps)
    );

    let mut individually_too_large = valid_config();
    individually_too_large.swap_fee_bps = MAX_PARAMETER_FEE_BPS + 1;
    individually_too_large.divergence_fee_share_cap_bps = 0;
    individually_too_large.volatility_fee_share_cap_bps = 0;
    assert_eq!(
        individually_too_large.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidSwapFeeBps)
    );
}

#[test]
fn fee_profile_round_trips_and_invalid_apply_is_atomic() {
    let mut config = valid_config();
    let original = config;
    let mut profile = config.fee_profile();
    profile.base_fee_bps = 100;
    profile.divergence_fee_share_cap_bps = 1_500;
    profile.volatility_fee_share_cap_bps = 1_000;
    profile.divergence_fee_coefficient_nad = NAD;
    profile.volatility_fee_coefficient_nad = NAD / 2;
    profile.volatility_shock_cap_nad = NAD / 10;
    profile.volatility_accumulator_cap_nad = NAD;
    config.apply_fee_profile(profile).unwrap();
    assert_eq!(config.fee_profile(), profile);

    let before_invalid = config;
    profile.base_fee_bps = 5_000;
    assert!(config.apply_fee_profile(profile).is_err());
    assert_eq!(config, before_invalid);
    assert_ne!(config, original);
}

#[test]
fn standalone_fee_profile_validation_covers_signal_and_coefficient_bounds() {
    let mut profile = valid_config().fee_profile();
    profile.divergence_fee_coefficient_nad = MAX_AMM_FEE_COEFFICIENT_NAD + 1;
    assert!(profile.validate().is_err());

    profile = valid_config().fee_profile();
    profile.volatility_fee_coefficient_nad = 1;
    assert!(profile.validate().is_err());

    profile.volatility_shock_cap_nad = 1;
    profile.volatility_accumulator_cap_nad = MAX_AMM_VOLATILITY_NAD;
    assert!(profile.validate().is_ok());

    profile.volatility_half_life_ms = MAX_HALF_LIFE_MS + 1;
    assert!(profile.validate().is_err());
}

#[test]
fn irm_defaults_and_inclusive_bounds_validate() {
    let config = IrmConfig::default();
    assert_eq!(config.lower_signal_nad, NAD / 20);
    assert_eq!(config.upper_signal_nad, NAD / 16);
    assert_eq!(config.lower_utilization_bps, 7_500);
    assert_eq!(config.upper_utilization_bps, 8_000);
    assert_eq!(config.half_life_ms, 14 * MS_PER_DAY);
    assert_eq!(config.initial_apr_nad, 4 * NAD / 100);
    for half in [MS_PER_DAY / 2, 30 * MS_PER_DAY] {
        IrmConfig {
            half_life_ms: half,
            ..config
        }
        .validate()
        .unwrap();
    }
    assert!(IrmConfig {
        lower_signal_nad: 0,
        ..config
    }
    .validate()
    .is_err());
    assert!(IrmConfig {
        half_life_ms: 30 * MS_PER_DAY + 1,
        ..config
    }
    .validate()
    .is_err());
    assert!(IrmConfig {
        lower_utilization_bps: 8_000,
        upper_utilization_bps: 8_000,
        ..config
    }
    .validate()
    .is_err());
    assert!(IrmConfig {
        upper_utilization_bps: 10_000,
        ..config
    }
    .validate()
    .is_err());
}

#[test]
fn market_config_rejects_contribution_cap_below_debt() {
    let mut config = valid_config();
    config.global_health_contribution_cap_bps = 9_999;

    let err = config.validate().unwrap_err();

    assert_eq!(err, anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig));
}

/// Nemesis N120R2-IF-01: the divergence band gates the hollow junior
/// rollover, and zero would refuse every rollover on a market that trades.
#[test]
fn market_config_rejects_a_zero_settlement_divergence() {
    let mut config = valid_config();
    config.settlement_divergence_bps = 0;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
    );
    config.settlement_divergence_bps = 1;
    config.validate().unwrap();
    config.settlement_divergence_bps = BPS_DENOMINATOR + 1;
    assert!(config.validate().is_err());
}

#[test]
fn market_config_rejects_inert_ema_half_lives() {
    let mut config = valid_config();
    config.ema_half_life_ms = 0;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
    );

    let mut config = valid_config();
    config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS - 1;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
    );

    let mut config = valid_config();
    config.curve_depth_ema_half_life_ms = MAX_HALF_LIFE_MS + 1;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
    );
}

#[test]
fn price_ema_half_lives_stop_at_three_hours_while_depth_keeps_twelve() {
    let mut config = valid_config();
    config.ema_half_life_ms = MAX_PRICE_EMA_HALF_LIFE_MS;
    config.directional_ema_half_life_ms = MAX_PRICE_EMA_HALF_LIFE_MS;
    config.curve_depth_ema_half_life_ms = MAX_HALF_LIFE_MS;
    config.amm.center_ema_half_life_ms = MAX_PRICE_EMA_HALF_LIFE_MS;
    config.amm.volatility_half_life_ms = MAX_HALF_LIFE_MS;
    config.validate().unwrap();
    config.amm.validate().unwrap();

    for field in 0..2 {
        let mut slow = config;
        match field {
            0 => slow.ema_half_life_ms += 1,
            _ => slow.directional_ema_half_life_ms += 1,
        }
        assert_eq!(
            slow.validate().unwrap_err(),
            anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
        );
    }
    let mut slow = config.amm;
    slow.center_ema_half_life_ms += 1;
    assert_eq!(
        slow.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidHalfLife)
    );
}

#[test]
fn market_config_rejects_invalid_hlp_leverage() {
    let mut config = valid_config();
    config.target_hlp_leverage_bps = 19_999;

    let err = config.validate().unwrap_err();

    assert_eq!(err, anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig));
}

#[test]
fn market_config_caps_daily_borrow_at_3000_bps() {
    let mut config = valid_config();
    config.max_daily_borrow_bps = MAX_DAILY_BORROW_BPS;
    config.validate().unwrap();

    config.max_daily_borrow_bps += 1;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
    );
}

#[test]
fn market_config_validates_embedded_amm_config() {
    let mut config = valid_config();
    config.amm.peak_amplification_nad = 2 * NAD;
    config.amm.core_half_width_bps = 0;

    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidMarketConfig)
    );
}

#[test]
fn launch_fee_schedule_is_bounded_and_reaches_the_normal_fee_exactly() {
    let mut config = valid_config();
    config.start_time = 1_000;
    config.amm.launch_fee_start_bps = 1_000;
    config.amm.launch_fee_duration_seconds = 100;
    config.amm.launch_fee_decay_mode = LAUNCH_FEE_DECAY_LINEAR;
    config.amm.swap_fee_collect_mode = SWAP_FEE_COLLECT_QUOTE_ONLY;
    config.validate().unwrap();

    assert_eq!(config.effective_base_fee_bps_at(999).unwrap(), 1_000);
    assert_eq!(config.effective_base_fee_bps_at(1_000).unwrap(), 1_000);
    assert_eq!(config.effective_base_fee_bps_at(1_050).unwrap(), 515);
    assert_eq!(config.effective_base_fee_bps_at(1_100).unwrap(), 30);

    config.amm.launch_fee_decay_mode = LAUNCH_FEE_DECAY_EXPONENTIAL;
    assert_eq!(config.effective_base_fee_bps_at(1_050).unwrap(), 34);
    assert_eq!(config.effective_base_fee_bps_at(1_100).unwrap(), 30);
}

#[test]
fn launch_fee_configuration_rejects_partial_or_over_budget_schedules() {
    let mut config = valid_config();
    config.amm.launch_fee_start_bps = 1_000;
    assert!(config.validate().is_err());

    config.amm.launch_fee_duration_seconds = 100;
    config.amm.launch_fee_decay_mode = LAUNCH_FEE_DECAY_LINEAR;
    config.amm.launch_fee_start_bps = 1_001;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidSwapFeeBps)
    );
}

#[test]
fn launch_buy_size_limiter_composes_with_time_scheduler_and_only_charges_buys() {
    let mut config = valid_config();
    config.start_time = 1_000;
    config.divergence_fee_share_cap_bps = 1_500;
    config.volatility_fee_share_cap_bps = 1_500;
    config.amm.launch_fee_start_bps = 500;
    config.amm.launch_fee_duration_seconds = 50;
    config.amm.launch_fee_decay_mode = LAUNCH_FEE_DECAY_LINEAR;
    config.amm.launch_rate_limit_asset = LAUNCH_RATE_LIMIT_ASSET_BASE;
    config.amm.launch_rate_limit_reference_nad = 100 * NAD;
    config.amm.launch_rate_limit_increment_bps = 100;
    config.amm.launch_rate_limit_max_fee_bps = 1_000;
    config.amm.launch_rate_limit_duration_seconds = 100;
    config.validate().unwrap();

    // Quote input buys the configured launch asset (Base). The first
    // reference amount pays only the scheduled fee; 250 NAD spans three
    // reference units and therefore adds two increments.
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Quote, 100 * NAD as u128, 1_000, PRICE_SCALE, PRICE_SCALE, 0,)
            .unwrap(),
        500
    );
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Quote, 250 * NAD as u128, 1_000, PRICE_SCALE, PRICE_SCALE, 0,)
            .unwrap(),
        700
    );

    // Selling Base is not a buy of the protected launch asset.
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Base, 250 * NAD as u128, 1_000, PRICE_SCALE, PRICE_SCALE, 0)
            .unwrap(),
        500
    );

    // The time premium has ended, while the size limiter remains active.
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Quote, 250 * NAD as u128, 1_050, PRICE_SCALE, PRICE_SCALE, 0,)
            .unwrap(),
        230
    );
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Quote, 250 * NAD as u128, 1_100, PRICE_SCALE, PRICE_SCALE, 0,)
            .unwrap(),
        30
    );
}

#[test]
fn launch_buy_size_limiter_rejects_partial_or_over_budget_configuration() {
    let mut config = valid_config();
    config.amm.launch_rate_limit_asset = LAUNCH_RATE_LIMIT_ASSET_BASE;
    assert!(config.validate().is_err());

    config.amm.launch_rate_limit_reference_nad = NAD;
    config.amm.launch_rate_limit_increment_bps = 100;
    config.amm.launch_rate_limit_max_fee_bps = 1_000;
    config.amm.launch_rate_limit_duration_seconds = 100;
    config.validate().unwrap();

    config.amm.launch_rate_limit_max_fee_bps = 1_001;
    assert_eq!(
        config.validate().unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidSwapFeeBps)
    );
}

#[test]
fn launch_market_cap_fee_scheduler_uses_bound_price_and_imported_progress() {
    let mut config = valid_config();
    config.start_time = 1_000;
    config.amm.swap_fee_collect_mode = SWAP_FEE_COLLECT_QUOTE_ONLY;
    config.amm.launch_fee_start_bps = 1_000;
    config.amm.launch_fee_duration_seconds = 1_000;
    config.amm.launch_fee_decay_mode = LAUNCH_FEE_DECAY_LINEAR;
    config.amm.launch_market_price_step_bps = 1_000;
    config.amm.launch_market_number_of_periods = 4;
    config.amm.launch_market_reduction_factor_bps = 200;
    config.validate().unwrap();

    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Base, NAD as u128, 1_000, PRICE_SCALE, PRICE_SCALE, 0)
            .unwrap(),
        1_000
    );
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Base, NAD as u128, 1_000, PRICE_SCALE + PRICE_SCALE / 10, PRICE_SCALE, 0,)
            .unwrap(),
        800
    );
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Base, NAD as u128, 1_000, PRICE_SCALE + PRICE_SCALE / 10, PRICE_SCALE, 2,)
            .unwrap(),
        400
    );
    assert_eq!(
        config
            .effective_base_fee_bps_for_swap_at(MarketAsset::Base, NAD as u128, 2_000, PRICE_SCALE + PRICE_SCALE / 10, PRICE_SCALE, 2,)
            .unwrap(),
        config.swap_fee_bps
    );
}

#[test]
fn an_unset_or_passed_start_opens_trading_at_creation() {
    let mut config = valid_config();
    config.amm.launch_fee_start_bps = 1_000;
    config.amm.launch_fee_duration_seconds = 100;
    config.amm.launch_fee_decay_mode = LAUNCH_FEE_DECAY_LINEAR;
    config.amm.swap_fee_collect_mode = SWAP_FEE_COLLECT_QUOTE_ONLY;
    config.validate().unwrap();
    let created_at = 1_762_700_000;

    // Unset: before this rule, 0 put the start in 1970 and the launch fee had
    // already decayed to the normal fee when the market was created.
    config.start_time = 0;
    assert_eq!(config.effective_base_fee_bps_at(created_at).unwrap(), config.swap_fee_bps);
    let opened = config.opening_no_earlier_than(created_at);
    assert_eq!(opened.start_time, created_at);
    assert_eq!(opened.effective_base_fee_bps_at(created_at).unwrap(), 1_000);

    // A scheduled start that passed while the creator signed opens now.
    config.start_time = created_at - 30;
    assert_eq!(config.opening_no_earlier_than(created_at).start_time, created_at);

    // A future start is kept as scheduled.
    config.start_time = created_at + 3_600;
    assert_eq!(config.opening_no_earlier_than(created_at).start_time, created_at + 3_600);
}
