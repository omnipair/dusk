use super::*;
use crate::{
    constants::{BPS_DENOMINATOR, MIN_HALF_LIFE_MS, NAD},
    state::{MarketConfig, MarketSide},
};

#[test]
fn market_creation_seed_prefix_precedes_optional_oracle_and_metadata() {
    let policy = OraclePolicy {
        format: crate::oracle::NORMALIZED_ORACLE_V1,
        provider: Pubkey::new_unique(),
        base_account: Pubkey::new_unique(),
        base_feed_id: [7; 32],
        lambda_bps: 5000,
        adjustment_cap_nad: 2 * NAD,
        max_age_seconds: 30,
        max_age_slots: 20,
        max_confidence_bps: 100,
        ..Default::default()
    };
    for oracle in [None, Some(policy)] {
        let args = InitializeMarketArgs {
            params_hash: [9; 32],
            config: valid_config(),
            operator_interest_share_bps: 0,
            oracle,
            bootstrap_price_nad: 0,
            launch_fee_progress_offset: 0,
            srlp_metadata: valid_metadata(),
            base_hlp_metadata: valid_metadata(),
            quote_hlp_metadata: valid_metadata(),
        };
        let bytes = args.try_to_vec().unwrap();
        assert_eq!(&bytes[..32], &args.params_hash);
        assert_eq!(InitializeMarketArgs::try_from_slice(&bytes).unwrap().oracle, oracle);
    }
}

#[test]
fn market_params_hash_binds_the_creator_and_every_economic_argument() {
    let args = InitializeMarketArgs {
        params_hash: [0; 32],
        config: valid_config(),
        operator_interest_share_bps: 100,
        oracle: None,
        bootstrap_price_nad: 0,
        launch_fee_progress_offset: 0,
        srlp_metadata: valid_metadata(),
        base_hlp_metadata: valid_metadata(),
        quote_hlp_metadata: valid_metadata(),
    };
    let creator = Pubkey::new_unique();
    let hash = args.params_hash_for(&creator).unwrap();
    assert_eq!(args.params_hash_for(&creator).unwrap(), hash);
    assert_ne!(args.params_hash_for(&Pubkey::new_unique()).unwrap(), hash);

    let mut changed = args.clone();
    changed.config.swap_fee_bps = changed.config.swap_fee_bps.wrapping_add(1);
    assert_ne!(changed.params_hash_for(&creator).unwrap(), hash);
    let mut changed = args.clone();
    changed.operator_interest_share_bps += 1;
    assert_ne!(changed.params_hash_for(&creator).unwrap(), hash);
    let mut changed = args.clone();
    changed.oracle = Some(OraclePolicy::default());
    assert_ne!(changed.params_hash_for(&creator).unwrap(), hash);
    let mut changed = args.clone();
    changed.bootstrap_price_nad = NAD;
    assert_ne!(changed.params_hash_for(&creator).unwrap(), hash);
    let mut changed = args.clone();
    changed.launch_fee_progress_offset = 1;
    assert_ne!(changed.params_hash_for(&creator).unwrap(), hash);

    // LP metadata is cosmetic and updatable by the operator.
    let mut changed = args.clone();
    changed.srlp_metadata.name = "Renamed srLP".to_string();
    assert_eq!(changed.params_hash_for(&creator).unwrap(), hash);
}

fn valid_metadata() -> InitializeLpMetadataArgs {
    InitializeLpMetadataArgs {
        name: "Omnipair V2 (Dusk) srLP".to_string(),
        symbol: "srLP".to_string(),
        uri: "https://omnipair.fi/metadata/dusk/srlp.json".to_string(),
    }
}

fn valid_config() -> MarketConfig {
    MarketConfig {
        swap_fee_bps: 30,
        divergence_fee_share_cap_bps: 0,
        volatility_fee_share_cap_bps: 0,
        target_hlp_leverage_bps: BPS_DENOMINATOR * 2,
        settlement_divergence_bps: 500,
        ema_half_life_ms: MIN_HALF_LIFE_MS,
        directional_ema_half_life_ms: MIN_HALF_LIFE_MS,
        curve_depth_ema_half_life_ms: MIN_HALF_LIFE_MS,
        max_daily_borrow_bps: 2_000,
        global_health_contribution_cap_bps: 15_000,
        borrow_market_health_floor_bps: 11_000,
        amm: Default::default(),
        irm: Default::default(),
        start_time: 0,
    }
}

struct MetadataMarketFixture {
    market: Market,
    initial_liquidity_authority: Pubkey,
}

fn metadata_market() -> MetadataMarketFixture {
    let base_mint = Pubkey::new_unique();
    let quote_mint = Pubkey::new_unique();
    let srlp_mint = Pubkey::new_unique();
    let base_hlp_mint = Pubkey::new_unique();
    let quote_hlp_mint = Pubkey::new_unique();
    let initial_liquidity_authority = Pubkey::new_unique();
    let base_side = MarketSide {
        asset_mint: base_mint,
        asset_decimals: 6,
        hlp_mint: base_hlp_mint,
        ..MarketSide::default()
    };
    let quote_side = MarketSide {
        asset_mint: quote_mint,
        asset_decimals: 8,
        hlp_mint: quote_hlp_mint,
        ..MarketSide::default()
    };
    let mut market = Market::current_layout();
    market
        .initialize(
            srlp_mint,
            Box::new(base_side),
            Box::new(quote_side),
            valid_config(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            [7; 32],
            initial_liquidity_authority,
            0,
            0,
            1,
            255,
        )
        .unwrap();
    MetadataMarketFixture {
        market,
        initial_liquidity_authority,
    }
}

#[test]
fn first_liquidity_seed_is_authorized_price_bound_and_then_permissionless() {
    let mut fixture = metadata_market();
    assert!(fixture
        .market
        .require_initial_liquidity_authority(Pubkey::new_unique())
        .is_err());
    fixture
        .market
        .require_initial_liquidity_authority(fixture.initial_liquidity_authority)
        .unwrap();

    fixture.market.amm.launch_reference_price_nad = NAD;
    let receipt = fixture.market.add_liquidity(1_000_000, 100_000_000).unwrap();
    assert_eq!(receipt.base_reserve_credit, 1_000_000);
    assert_eq!(receipt.quote_reserve_credit, 100_000_000);
    assert_eq!(fixture.market.amm.launch_reference_price_nad, NAD);
    assert_eq!(fixture.market.initial_liquidity_authority, Pubkey::default());
    fixture
        .market
        .require_initial_liquidity_authority(Pubkey::new_unique())
        .unwrap();
}

#[test]
fn first_liquidity_seed_rejects_a_mismatched_graduation_price_without_mutation() {
    let mut fixture = metadata_market();
    fixture.market.amm.launch_reference_price_nad = 2 * NAD;
    assert!(fixture.market.add_liquidity(1_000_000, 100_000_000).is_err());
    assert_eq!(fixture.market.base_side.reserves.live_reserve, 0);
    assert_eq!(fixture.market.base_side.reserves.cash_reserve, 0);
    assert_eq!(fixture.market.quote_side.reserves.live_reserve, 0);
    assert_eq!(fixture.market.quote_side.reserves.cash_reserve, 0);
    assert_eq!(fixture.market.base_side.shares.srlp_supply, 0);
    assert_eq!(
        fixture.market.initial_liquidity_authority,
        fixture.initial_liquidity_authority
    );
}

#[test]
fn lp_metadata_validation_accepts_valid_bounds() {
    let mut metadata = valid_metadata();
    metadata.name = "n".repeat(32);
    metadata.symbol = "s".repeat(10);
    metadata.uri = format!("http{}", "u".repeat(196));

    assert!(validate_lp_metadata_args(&metadata).is_ok());
}

#[test]
fn lp_metadata_validation_rejects_oversized_or_non_ascii_values() {
    let mut metadata = valid_metadata();
    metadata.name = "n".repeat(33);
    assert!(validate_lp_metadata_args(&metadata).is_err());

    metadata = valid_metadata();
    metadata.name = "Omnipair Dusḱ".to_string();
    assert!(validate_lp_metadata_args(&metadata).is_err());

    metadata = valid_metadata();
    metadata.symbol = "srLPTOOLONG!".to_string();
    assert!(validate_lp_metadata_args(&metadata).is_err());

    metadata = valid_metadata();
    metadata.symbol = "γLP".to_string();
    assert!(validate_lp_metadata_args(&metadata).is_err());
}

#[test]
fn lp_metadata_validation_rejects_bad_or_oversized_uri() {
    let mut metadata = valid_metadata();
    metadata.uri = "ipfs://omnipair/dusk/srlp.json".to_string();
    assert!(validate_lp_metadata_args(&metadata).is_err());

    metadata = valid_metadata();
    metadata.uri = format!("https://{}", "u".repeat(193));
    assert!(metadata.uri.len() > 200);
    assert!(validate_lp_metadata_args(&metadata).is_err());
}

/// Junior receipts take deterministic metadata from the market's own srLP
/// record instead of a caller's (DUSK-011), within Metaplex length limits.
#[test]
fn junior_metadata_is_derived_from_the_srlp_record() {
    let srlp = |name: &str, symbol: &str| InitializeLpMetadataArgs {
        name: name.into(),
        symbol: symbol.into(),
        uri: "https://omnipair.fi/metadata/dusk/srlp.json".into(),
    };
    let short = junior_lp_metadata(srlp("Base/Quote srLP", "srBA/QU")).unwrap();
    assert_eq!((short.name.as_str(), short.symbol.as_str()), ("Base/Quote srLP Junior", "jsrBA/QU"));
    assert_eq!(short.uri, "https://omnipair.fi/metadata/dusk/srlp.json");
    let long = junior_lp_metadata(srlp(&"N".repeat(32), &"S".repeat(10))).unwrap();
    assert_eq!(long.name, format!("{} Junior", "N".repeat(25)));
    assert_eq!(long.symbol, format!("j{}", "S".repeat(9)));
    validate_lp_metadata_args(&long).unwrap();
}
