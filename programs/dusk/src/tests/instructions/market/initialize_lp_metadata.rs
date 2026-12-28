use super::*;
use crate::{
    constants::{BPS_DENOMINATOR, MAX_LAUNCH_PRICE_E18, MIN_HALF_LIFE_MS, MIN_LAUNCH_PRICE_E18, NAD, PRICE_SCALE},
    errors::ErrorCode,
    oracle::{OracleObservation, RuntimePricing},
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
            bootstrap_price_e18: 0,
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
        bootstrap_price_e18: 0,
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
    changed.bootstrap_price_e18 = PRICE_SCALE;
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
        reserved: Default::default(),
        global_health_contribution_cap_bps: 15_000,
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
    metadata_market_at(0).unwrap()
}

/// A market of a six-decimal base and an eight-decimal quote, created with
/// `bootstrap_price_e18` as its launch reference (zero for none).
fn metadata_market_at(bootstrap_price_e18: u128) -> Result<MetadataMarketFixture> {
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
            bootstrap_price_e18,
            0,
            1,
            255,
        )?;
    Ok(MetadataMarketFixture {
        market,
        initial_liquidity_authority,
    })
}

fn assert_unseeded(fixture: &MetadataMarketFixture) {
    assert_eq!(fixture.market.base_side.reserves.live_reserve, 0);
    assert_eq!(fixture.market.quote_side.reserves.live_reserve, 0);
    assert_eq!(fixture.market.base_side.shares.srlp_supply, 0);
    assert_eq!(
        fixture.market.initial_liquidity_authority,
        fixture.initial_liquidity_authority
    );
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

    fixture.market.amm.launch_reference_price_e18 = PRICE_SCALE;
    let receipt = fixture.market.add_liquidity(1_000_000, 100_000_000).unwrap();
    assert_eq!(receipt.base_reserve_credit, 1_000_000);
    assert_eq!(receipt.quote_reserve_credit, 100_000_000);
    assert_eq!(fixture.market.amm.launch_reference_price_e18, PRICE_SCALE);
    assert_eq!(fixture.market.initial_liquidity_authority, Pubkey::default());
    fixture
        .market
        .require_initial_liquidity_authority(Pubkey::new_unique())
        .unwrap();
}

#[test]
fn first_liquidity_seed_rejects_a_mismatched_graduation_price_without_mutation() {
    let mut fixture = metadata_market();
    fixture.market.amm.launch_reference_price_e18 = 2 * PRICE_SCALE;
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

/// The first deposit buys its base at the launch price: one whole base token
/// at a third of a quote token costs 33_333_333.33 quote atoms, so the seed
/// takes 33_333_334, or 33_333_333 from a caller who rounded down, and
/// nothing less.
#[test]
fn first_liquidity_seed_pays_the_rounded_up_quote_or_one_atom_less() {
    let launch_price = PRICE_SCALE / 3;
    let fixture = metadata_market_at(launch_price).unwrap();
    // The quote cap above the cost: the preview returns the exact cost.
    let preview = fixture.market.preview_add_liquidity(1_000_000, u64::MAX).unwrap();
    assert_eq!(
        (preview.base_reserve_credit, preview.quote_reserve_credit),
        (1_000_000, 33_333_334)
    );
    for quote_cap in [u64::MAX, 33_333_334, 33_333_333] {
        let mut market = fixture.market.clone();
        let receipt = market.add_liquidity(1_000_000, quote_cap).unwrap();
        assert_eq!(receipt.base_reserve_credit, 1_000_000);
        assert_eq!(receipt.quote_reserve_credit, quote_cap.min(33_333_334));
        assert_eq!(market.quote_side.reserves.cash_reserve, quote_cap.min(33_333_334));
        assert_eq!(market.amm.launch_reference_price_e18, launch_price);
        assert_eq!(market.initial_liquidity_authority, Pubkey::default());
    }
    let mut short = metadata_market_at(launch_price).unwrap();
    // The preview rejects what the deposit would.
    assert_eq!(
        short.market.preview_add_liquidity(1_000_000, 33_333_332).err().unwrap(),
        error!(ErrorCode::InvalidSettlementPrice)
    );
    assert_eq!(
        short.market.add_liquidity(1_000_000, 33_333_332).err().unwrap(),
        error!(ErrorCode::InvalidSettlementPrice)
    );
    assert_unseeded(&short);
    // At a whole-atom cost there is no remainder to round.
    let exact = metadata_market_at(2 * PRICE_SCALE).unwrap();
    let preview = exact.market.preview_add_liquidity(1_000_000, u64::MAX).unwrap();
    assert_eq!(preview.quote_reserve_credit, 200_000_000);
    short = exact;
    assert!(short.market.clone().add_liquidity(1_000_000, 199_999_999).is_ok());
    assert_eq!(
        short.market.add_liquidity(1_000_000, 199_999_998).err().unwrap(),
        error!(ErrorCode::InvalidSettlementPrice)
    );
}

/// A market launches at a price from 1e-12 to 1e12 quote per whole base token.
/// Creation checks a bootstrap price; zero leaves the price to the first
/// deposit.
#[test]
fn market_creation_rejects_a_bootstrap_price_outside_the_supported_range() {
    assert_eq!(MIN_LAUNCH_PRICE_E18, PRICE_SCALE / 1_000_000_000_000);
    assert_eq!(MAX_LAUNCH_PRICE_E18, PRICE_SCALE * 1_000_000_000_000);
    for inside in [0, MIN_LAUNCH_PRICE_E18, MAX_LAUNCH_PRICE_E18] {
        let fixture = metadata_market_at(inside).unwrap();
        assert_eq!(fixture.market.amm.launch_reference_price_e18, inside);
    }
    for outside in [1, MIN_LAUNCH_PRICE_E18 - 1, MAX_LAUNCH_PRICE_E18 + 1, u128::MAX] {
        assert_eq!(
            metadata_market_at(outside).err().unwrap(),
            error!(ErrorCode::LaunchPriceOutOfRange)
        );
    }
}

/// Without a launch reference the first deposit sets the price, and it must
/// fall in the supported range. Base has six decimals and quote eight, so
/// `10^16` base atoms (`10^10` tokens) for `10^6` quote atoms (0.01 token) is
/// exactly 1e-12, and one base atom for `10^14` quote atoms is exactly 1e12.
#[test]
fn first_liquidity_seed_rejects_a_price_outside_the_supported_range() {
    for (base, quote, price) in [(10_u64.pow(16), 1_000_000, MIN_LAUNCH_PRICE_E18), (1, 10_u64.pow(14), MAX_LAUNCH_PRICE_E18)] {
        let mut fixture = metadata_market();
        fixture.market.add_liquidity(base, quote).unwrap();
        assert_eq!(fixture.market.amm.launch_reference_price_e18, price);
    }
    for (base, quote) in [(10_u64.pow(16), 999_999), (1, 10_u64.pow(14) + 1)] {
        let mut fixture = metadata_market();
        assert_eq!(
            fixture.market.preview_add_liquidity(base, quote).err().unwrap(),
            error!(ErrorCode::LaunchPriceOutOfRange)
        );
        assert_eq!(
            fixture.market.add_liquidity(base, quote).err().unwrap(),
            error!(ErrorCode::LaunchPriceOutOfRange)
        );
        assert_unseeded(&fixture);
    }
}

/// An oracle-guided market is created without a bootstrap price; its first
/// deposit launches at the oracle price, which must be in range.
#[test]
fn oracle_guided_first_liquidity_rejects_an_oracle_price_outside_the_supported_range() {
    let guided = |price_e18: u128| {
        let mut fixture = metadata_market();
        fixture.market.oracle.policy = OraclePolicy {
            lambda_bps: 9_000,
            adjustment_cap_nad: 2 * NAD,
            ..OraclePolicy::default()
        };
        fixture.market.oracle.runtime = RuntimePricing::bind(
            fixture.market.oracle.policy,
            OracleObservation {
                price_e18,
                ..OracleObservation::default()
            },
        );
        fixture
    };
    for (price, base) in [(MIN_LAUNCH_PRICE_E18, 10_u64.pow(16)), (MAX_LAUNCH_PRICE_E18, 1)] {
        let mut fixture = guided(price);
        let receipt = fixture.market.add_liquidity(base, u64::MAX).unwrap();
        assert_eq!(receipt.base_reserve_credit, base);
        assert_eq!(fixture.market.amm.launch_reference_price_e18, price);
    }
    for (price, base) in [(MIN_LAUNCH_PRICE_E18 - 1, 10_u64.pow(16)), (MAX_LAUNCH_PRICE_E18 + 1, 1)] {
        let mut fixture = guided(price);
        assert_eq!(
            fixture.market.add_liquidity(base, u64::MAX).err().unwrap(),
            error!(ErrorCode::LaunchPriceOutOfRange)
        );
        assert_unseeded(&fixture);
    }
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
/// record instead of a caller's, within Metaplex length limits.
#[test]
fn junior_metadata_is_derived_from_the_srlp_record() {
    let srlp = |name: &str, symbol: &str| InitializeLpMetadataArgs {
        name: name.into(),
        symbol: symbol.into(),
        uri: "https://omnipair.fi/metadata/dusk/srlp.json".into(),
    };
    for (name, symbol, junior_name, junior_symbol) in [
        ("META/USDC Senior LP", "srME/US", "META/USDC Junior LP", "jrME/US"),
        ("LONGBASE/LONGQUOTE srLP", "srLO/LO", "LONGBASE/LONGQUOTE jrLP", "jrLO/LO"),
        // Exactly 32 and 10 bytes keep their length.
        ("ABCDEFGHIJK/ABCDEFGHIJ Senior LP", "srABCD/EFG", "ABCDEFGHIJK/ABCDEFGHIJ Junior LP", "jrABCD/EFG"),
        // Only the suffix changes, and only as a whole word.
        ("Senior LP srLP", "SRX", "Senior LP jrLP", "jSRX"),
        ("BasesrLP", "sr", "BasesrLP Junior", "jr"),
        ("Dusk pool", "DUSK", "Dusk pool Junior", "jDUSK"),
    ] {
        let junior = junior_lp_metadata(srlp(name, symbol)).unwrap();
        assert_eq!((junior.name.as_str(), junior.symbol.as_str()), (junior_name, junior_symbol));
        assert_eq!(junior.uri, "https://omnipair.fi/metadata/dusk/srlp.json");
    }
    let long = junior_lp_metadata(srlp(&"N".repeat(32), &"S".repeat(10))).unwrap();
    assert_eq!(long.name, format!("{} Junior", "N".repeat(25)));
    assert_eq!(long.symbol, format!("j{}", "S".repeat(9)));
    validate_lp_metadata_args(&long).unwrap();
}

/// The one-atom rule alone let a dust first deposit seed far from its launch
/// price (a bootstrap price of 1.3e-9 seeded 48.7% low).
/// At a launch price of a third of a millionth, one whole base token costs
/// 33.33 quote atoms, so 34 seeds 2% high and 33 seeds 1% low. The seeded
/// price must also lie within 10 bps of the launch price, in the preview and
/// the deposit alike; ordinary deposits are far inside it.
#[test]
fn first_liquidity_seed_stays_within_ten_bps_of_the_launch_price() {
    let launch_price = PRICE_SCALE / 3_000_000;
    for quote in [u64::MAX, 34, 33] {
        let mut dust = metadata_market_at(launch_price).unwrap();
        assert_eq!(
            dust.market.preview_add_liquidity(1_000_000, quote).err().unwrap(),
            error!(ErrorCode::InvalidSettlementPrice)
        );
        assert_eq!(
            dust.market.add_liquidity(1_000_000, quote).err().unwrap(),
            error!(ErrorCode::InvalidSettlementPrice)
        );
        assert_unseeded(&dust);
    }
    // Ten tokens cost 333.33 atoms: 334 is 20 bps high.
    let mut short = metadata_market_at(launch_price).unwrap();
    assert_eq!(
        short.market.add_liquidity(10_000_000, 334).err().unwrap(),
        error!(ErrorCode::InvalidSettlementPrice)
    );
    assert_unseeded(&short);
    // A hundred tokens cost 3,333.33 atoms: 3,334 and 3,333 are 2 bps high
    // and 1 bp low; a thousand tokens take 33,334 at a quote cap above it.
    let fixture = metadata_market_at(launch_price).unwrap();
    for (base, quote_cap, quote) in [
        (100_000_000, 3_334, 3_334),
        (100_000_000, 3_333, 3_333),
        (1_000_000_000, u64::MAX, 33_334),
    ] {
        let mut market = fixture.market.clone();
        let receipt = market.add_liquidity(base, quote_cap).unwrap();
        assert_eq!((receipt.base_reserve_credit, receipt.quote_reserve_credit), (base, quote));
        assert_eq!(market.amm.launch_reference_price_e18, launch_price);
    }
}

/// A guided first deposit is sized at the oracle price with its quote rounded
/// up to a whole atom, and that atom let a dust deposit seed the market about
/// 1e8 times the oracle price. The seeded price must lie
/// within 1% of the oracle price, in the preview and the deposit alike. At an
/// oracle price of a third of a millionth one whole base token costs 33.33
/// quote atoms: one token takes 34 (2% high), and ten take 334 (20 bps high,
/// inside the guided bound though outside the bootstrap one).
#[test]
fn guided_first_liquidity_seed_stays_within_one_percent_of_the_oracle_price() {
    let oracle_price = PRICE_SCALE / 3_000_000;
    let guided = || {
        let mut fixture = metadata_market();
        fixture.market.oracle.policy = OraclePolicy {
            lambda_bps: 9_000,
            adjustment_cap_nad: 2 * NAD,
            ..OraclePolicy::default()
        };
        fixture.market.oracle.runtime = RuntimePricing::bind(
            fixture.market.oracle.policy,
            OracleObservation {
                price_e18: oracle_price,
                ..OracleObservation::default()
            },
        );
        fixture
    };
    let mut dust = guided();
    assert_eq!(
        dust.market.preview_add_liquidity(1_000_000, u64::MAX).err().unwrap(),
        error!(ErrorCode::InvalidSettlementPrice)
    );
    assert_eq!(
        dust.market.add_liquidity(1_000_000, u64::MAX).err().unwrap(),
        error!(ErrorCode::InvalidSettlementPrice)
    );
    assert_unseeded(&dust);
    // Two tokens take 67 atoms (50 bps high); a thousand take 33,334.
    for (base, quote) in [(2_000_000, 67), (10_000_000, 334), (1_000_000_000, 33_334)] {
        let mut fixture = guided();
        let receipt = fixture.market.add_liquidity(base, u64::MAX).unwrap();
        assert_eq!((receipt.base_reserve_credit, receipt.quote_reserve_credit), (base, quote));
        let seeded = fixture.market.amm.launch_reference_price_e18;
        assert!(seeded >= oracle_price && seeded - oracle_price <= oracle_price / 100);
    }
}
