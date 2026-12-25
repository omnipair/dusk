use super::*;
use crate::state::{Market, OracleObservation, OraclePolicy, RuntimePricing};
use crate::state::{SWAP_FEE_COLLECT_BASE_ONLY, SWAP_FEE_COLLECT_INPUT_ASSET, SWAP_FEE_COLLECT_QUOTE_ONLY};
use crate::transitions::ProtocolCash;
use MarketAsset::{Base, Quote};

const POOL: u64 = 1_000_000_000_000;
const SLOT: u64 = 3;

#[derive(Clone, Copy, Debug)]
struct Fees {
    collect: u8,
    base_bps: u16,
    /// Cap of each dynamic surcharge.
    surcharge_bps: u16,
    amplification: u64,
    oracle_bps: u16,
    /// Junior's part of each fee.
    junior_income_bps: u16,
}

/// A six-decimal pool at a price of one whose fees all compound: every atom of
/// value is in the reserves. Junior holds a tenth and each vault a fifth.
fn pool(fees: Fees) -> Market {
    let mut market = Market::current_layout();
    [market.base_side.asset_decimals, market.quote_side.asset_decimals] = [6, 6];
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.add_liquidity(POOL, POOL).unwrap();
    market.finalize_amm_transition_and_observe_risk(1).unwrap();
    market.config.swap_fee_bps = fees.base_bps;
    market.config.divergence_fee_share_cap_bps = fees.surcharge_bps;
    market.config.volatility_fee_share_cap_bps = fees.surcharge_bps;
    market.config.ema_half_life_ms = 60_000;
    market.config.curve_depth_ema_half_life_ms = 60_000;
    let coefficient = if fees.surcharge_bps > 0 { NAD } else { 0 };
    market.config.amm = AmmConfig {
        compounding_fee_bps: BPS_DENOMINATOR,
        swap_fee_collect_mode: fees.collect,
        divergence_fee_coefficient_nad: coefficient,
        volatility_fee_coefficient_nad: coefficient,
        volatility_shock_cap_nad: NAD,
        volatility_cap_nad: 2 * NAD,
        center_ema_half_life_ms: 60_000,
        volatility_half_life_ms: 60_000,
        peak_amplification_nad: fees.amplification * NAD,
        core_half_width_bps: if fees.amplification > 1 { 150 } else { 0 },
        fade_width_bps: if fees.amplification > 1 { 475 } else { 0 },
        ..AmmConfig::default()
    };
    let supply = market.base_side.shares.srlp_supply;
    market.tranches.enter(supply / 10, supply).unwrap();
    market.synchronize_tranche_income();
    market.tranche_policy.junior_income_share_bps = fees.junior_income_bps;
    for side in [&mut market.base_side, &mut market.quote_side] {
        side.fees.junior.income_share_bps = fees.junior_income_bps;
    }
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    let price = spot(&market);
    if fees.oracle_bps > 0 {
        market.oracle.policy = OraclePolicy {
            lambda_bps: fees.oracle_bps,
            adjustment_cap_nad: 2 * NAD,
            ..OraclePolicy::default()
        };
        market.oracle.runtime = RuntimePricing::bind(
            market.oracle.policy,
            OracleObservation { price_e18: price, ..OracleObservation::default() },
        );
    }
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    for target in [Base, Quote] {
        market.deposit_single_sided(target, POOL / 5, 1).unwrap();
        market.finalize_amm_transition_and_observe_risk(1).unwrap();
    }
    market
}

fn spot(market: &Market) -> u128 {
    market.current_concentrated_spot_price_e18().unwrap().unwrap()
}

fn trade(market: &mut Market, asset_in: MarketAsset, amount: u64) -> Option<u64> {
    let mut next = market.clone();
    next.accrue_interest_to_slot(SLOT).ok()?;
    next.prepare_amm_for_swap(SLOT).ok()?;
    next.checkpoint_hlp_vaults().ok()?;
    let request = SwapRequest {
        current_slot: SLOT,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    };
    let mut prepared = request.prepare(&mut next).ok()?;
    let out = prepared.quote.amount_out;
    prepared.finalize_state(&mut next, SLOT, 0, Default::default()).ok()?;
    next.assert_market_invariants().unwrap();
    *market = next;
    Some(out)
}

/// Trades spot back to `price`, to within a ten-thousandth.
fn bring_back(market: &mut Market, price: u128) -> bool {
    for _ in 0..3 {
        let off = spot(market) as f64 / price as f64;
        if (off - 1.0).abs() < 1e-4 {
            return true;
        }
        let asset = if off > 1.0 { Base } else { Quote };
        let past = |market: &Market| if asset == Base { spot(market) < price } else { spot(market) > price };
        let mut high = (market.curve_reserve(asset).unwrap() as f64 * off.max(1.0 / off).sqrt() * 4.0).min(9e18);
        let (mut low, mut best) = (0.0, None);
        for _ in 0..36 {
            let amount = (low + high) / 2.0;
            let mut trial = market.clone();
            if trade(&mut trial, asset, amount as u64).is_some() && !past(&trial) {
                low = amount;
                best = Some(trial);
            } else {
                high = amount;
            }
        }
        let Some(next) = best else { return false };
        *market = next;
    }
    (spot(market) as f64 / price as f64 - 1.0).abs() < 1e-3
}

/// What the senior shares outside the vaults claim, at `price`.
fn senior_value(market: &Market, price: u128) -> u128 {
    let supply = u128::from(market.base_side.shares.srlp_supply);
    let shares = supply
        - u128::from(market.base_hlp_vault.srlp_shares)
        - u128::from(market.quote_hlp_vault.srlp_shares)
        - u128::from(market.tranches.junior_reserve_shares);
    let claim = |asset| mul_div_u128(u128::from(market.curve_reserve(asset).unwrap()), shares, supply).unwrap();
    Price::value_at(claim(Base), price, Rounding::Down).unwrap() + claim(Quote)
}

const COLLECT: [u8; 3] = [
    SWAP_FEE_COLLECT_INPUT_ASSET,
    SWAP_FEE_COLLECT_BASE_ONLY,
    SWAP_FEE_COLLECT_QUOTE_ONLY,
];

/// A push of many times the pool and the way back pays its fees to the LPs. The
/// fee of one leg can be larger than the reserve that leg leaves, and no part
/// of it, junior's or a vault's, may come out of what senior had.
#[test]
fn a_push_never_costs_the_senior_lps() {
    let mut trips = 0;
    let mut losses = Vec::new();
    for collect in COLLECT {
        for (base_bps, surcharge_bps) in [(25, 0), (1_000, 0), (25, 1_000)] {
            for (amplification, oracle_bps) in [(1, 0), (10, 0), (10, 9_000)] {
                for junior_income_bps in [5_000, 9_000] {
                    let fees = Fees { collect, base_bps, surcharge_bps, amplification, oracle_bps, junior_income_bps };
                    let start = pool(fees);
                    let price = spot(&start);
                    let had = senior_value(&start, price);
                    for push in [Base, Quote] {
                        for times in [5, 60, 400] {
                            let mut market = start.clone();
                            let Some(out) = trade(&mut market, push, POOL * times) else { continue };
                            if trade(&mut market, push.opposite(), out).is_none() || !bring_back(&mut market, price) {
                                continue;
                            }
                            trips += 1;
                            let has = senior_value(&market, price);
                            // A thousandth of spot is what `bring_back` can leave.
                            if has + had / 1_000 < had {
                                losses.push(format!("{fees:?} push {push:?} x{times}: {had} -> {has}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(losses.is_empty(), "{} of {trips} trips:\n{}", losses.len(), losses.join("\n"));
    assert!(trips > 250, "only {trips} trips settled");
}

/// Liquidity of the curve through the ordinary reserves, per share that owns
/// them, in parts of a trillion.
fn ordinary_depth_per_share(market: &Market) -> u128 {
    let state = market.integrated_curve_state_nad().unwrap();
    let point = ConcentratedCurvePoint { base_reserve: state.ordinary_base, quote_reserve: state.ordinary_quote };
    let cache = market.fit_curve(point, market.current_curve_center_price_e18().unwrap()).unwrap();
    let shares = market.base_side.shares.srlp_supply
        - market.base_hlp_vault.srlp_shares
        - market.quote_hlp_vault.srlp_shares;
    mul_div_u128(cache.tail_liquidity + cache.concentrated_liquidity, 1_000_000_000_000, u128::from(shares)).unwrap()
}

/// A fee of any size compounded after a settlement leaves every ordinary share
/// at least the depth it had, so at any later price it is worth no less.
#[test]
fn a_fee_compounded_after_a_settlement_keeps_every_share_whole() {
    for collect in COLLECT {
        for amplification in [1, 10] {
            for junior_income_bps in [0, 5_000, 10_000] {
                let fees = Fees { collect, base_bps: 25, surcharge_bps: 0, amplification, oracle_bps: 0, junior_income_bps };
                for asset in [Base, Quote] {
                    for (parts, asset_in) in [(1, asset), (300, asset), (1, asset.opposite()), (1_000, asset.opposite()), (30_000, asset.opposite())] {
                        let mut market = pool(fees);
                        let had = ordinary_depth_per_share(&market);
                        let transition = market
                            .prepare_post_settlement_compounding(asset, POOL / 1_000 * parts, asset_in)
                            .unwrap();
                        transition.consume(&mut market, ProtocolCash::IfCashAllows).unwrap();
                        let has = ordinary_depth_per_share(&market);
                        assert!(has + 1_000 >= had, "{fees:?} {asset:?} x{parts} in {asset_in:?}: {had} -> {has}");
                    }
                }
            }
        }
    }
}

/// A launched six-decimal market of 1,000 tokens a side at a price of one,
/// with a base vault of half that and a quote vault of a fifth, then guided by
/// an oracle at its own price.
fn guided_pool(collect: u8, compounding_fee_bps: u16) -> Market {
    use crate::state::{MarketConfig, MarketSide, MAX_DAILY_BORROW_BPS};
    let side = || MarketSide {
        asset_mint: Pubkey::new_unique(),
        hlp_mint: Pubkey::new_unique(),
        reserve_vault: Pubkey::new_unique(),
        collateral_vault: Pubkey::new_unique(),
        asset_decimals: 6,
        ..MarketSide::default()
    };
    let config = MarketConfig {
        swap_fee_bps: 25,
        divergence_fee_share_cap_bps: 30,
        volatility_fee_share_cap_bps: 20,
        target_hlp_leverage_bps: 20_000,
        settlement_divergence_bps: 1_000,
        ema_half_life_ms: 60_000,
        directional_ema_half_life_ms: 60_000,
        curve_depth_ema_half_life_ms: 60_000,
        max_daily_borrow_bps: MAX_DAILY_BORROW_BPS,
        global_health_contribution_cap_bps: 15_000,
        amm: AmmConfig {
            peak_amplification_nad: 10 * NAD,
            core_half_width_bps: 150,
            fade_width_bps: 475,
            center_ema_half_life_ms: 60_000,
            volatility_half_life_ms: 60_000,
            adjustment_step_nad: NAD / 1_000,
            volatility_shock_cap_nad: NAD / 10,
            volatility_cap_nad: NAD / 5,
            divergence_fee_coefficient_nad: 10 * NAD,
            volatility_fee_coefficient_nad: NAD / 10,
            compounding_fee_bps,
            swap_fee_collect_mode: collect,
            ..AmmConfig::default()
        },
        ..MarketConfig::default()
    };
    let mut market = Market::current_layout();
    market
        .initialize(
            Pubkey::new_unique(),
            Box::new(side()),
            Box::new(side()),
            config,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            [0; 32],
            Pubkey::new_unique(),
            PRICE_SCALE,
            0,
            1,
            255,
        )
        .unwrap();
    market.add_liquidity(1_000_000_000, 1_000_000_000).unwrap();
    market.finalize_amm_transition_and_observe_risk(1).unwrap();
    for (target, amount) in [(Base, 500_000_000), (Quote, 200_000_000)] {
        market.deposit_single_sided(target, amount, 1).unwrap();
        market.finalize_amm_transition_and_observe_risk(1).unwrap();
    }
    let price_e18 = spot(&market);
    market.oracle.policy = OraclePolicy {
        lambda_bps: 5_000,
        adjustment_cap_nad: 2 * NAD,
        ..OraclePolicy::default()
    };
    market.oracle.runtime = RuntimePricing::bind(
        market.oracle.policy,
        OracleObservation { price_e18, ..OracleObservation::default() },
    );
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    market.checkpoint_oracle_risk_depth(false).unwrap();
    market
}

/// `trade`, reporting the fee and any refusal.
fn trade_with_fee(market: &mut Market, asset_in: MarketAsset, amount: u64) -> Result<(u64, SwapFeeBreakdown)> {
    let mut next = market.clone();
    next.accrue_interest_to_slot(SLOT)?;
    let request = SwapRequest {
        current_slot: SLOT,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    };
    let mut prepared = request.prepare(&mut next)?;
    let (out, fee) = (prepared.quote.amount_out, prepared.quote.fee);
    prepared.finalize_state(&mut next, SLOT, 0, Default::default())?;
    next.assert_market_invariants()?;
    *market = next;
    Ok((out, fee))
}

/// On an oracle market a swap's output is certified against its endpoint
/// settled without the compounded fee. With the fee in, the vaults settle
/// again in whole shares, debt steps and atoms, which can land a few atoms
/// lower than a fee of an atom or two adds. Such a swap still settles, on the
/// endpoint it was certified against, with its fee paid out as claimable in
/// full; the priced point it leaves is no lower than the one it found, and the
/// way back returns no more than went in.
#[test]
fn a_guided_swap_whose_compounded_fee_misses_its_certificate_settles() {
    let mut claimable = 0;
    let mut swaps = 0;
    for collect in COLLECT {
        for compounding_bps in [2_500, 5_000] {
            let start = guided_pool(collect, compounding_bps);
            let mut before = start.clone();
            before.accrue_interest_to_slot(SLOT).unwrap();
            let curve = before.bounded_curve().unwrap().unwrap();
            let from = before.ordinary_curve_point_nad().unwrap();
            for asset_in in [Base, Quote] {
                for amount in 1_000..2_600 {
                    let mut market = start.clone();
                    let (out, fee) = trade_with_fee(&mut market, asset_in, amount)
                        .unwrap_or_else(|e| panic!("collect {collect} at {compounding_bps} bps, {amount} {asset_in:?} in: {e}"));
                    swaps += 1;
                    let compounds = |amount: u64| amount * u64::from(compounding_bps) / u64::from(BPS_DENOMINATOR);
                    if fee.compounded_fee_debit > 0
                        || compounds(fee.base_fee_debit) + compounds(fee.distributed_surcharge_debit) == 0
                    {
                        continue;
                    }
                    claimable += 1;
                    // The whole LP fee is paid out, none of it lost.
                    assert_eq!(fee.claimable_fee_debit, fee.base_fee_debit + fee.distributed_surcharge_debit);
                    let to = market.ordinary_curve_point_nad().unwrap();
                    assert!(curve.invariant_delta_bounds(from, to).unwrap().0 >= 0, "{amount} {asset_in:?} in");
                    let back = trade_with_fee(&mut market, asset_in.opposite(), out).unwrap().0;
                    assert!(back <= amount, "collect {collect}, {amount} {asset_in:?} in came back as {back}");
                }
            }
        }
    }
    assert!(claimable > 0, "no swap of {swaps} paid its compounded fee as claimable");
}
