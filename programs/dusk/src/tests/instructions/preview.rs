use super::*;
use spl_token_2022::extension::transfer_fee::TransferFee;
use crate::constants::PRICE_SCALE;
use crate::state::AmmConfig;
use crate::transitions::amm::PreparedSwap;
use crate::{
    math::mul_div_u128,
    state::{ConcentratedCurveParameters, Debt, HealthContribution, Risk},
    transitions::{
        lending::NewPositionPreviewContext, HlpRebalanceReceipt, LeverageCollateralFee, SwapFeeBreakdown,
    },
};
use proptest::prelude::*;

fn daily_borrow_remaining(market: &Market, asset: MarketAsset, slot: u64) -> Result<u64> {
    Ok(market.lending_side_preview(asset, slot)?.daily_borrow_remaining)
}

fn hlp_receipt_mutates_curve_inventory(receipt: &HlpRebalanceReceipt) -> bool {
    receipt.executed_delta != 0
        || receipt.srlp_mint_amount != 0
        || receipt.srlp_burn_amount != 0
        || receipt.debt_delta != 0
        || receipt.interest_paid != 0
}

impl<'a> NewPositionPreviewContext<'a> {
    fn new(market: &'a Market, debt_asset: MarketAsset, collateral_amount: u64, risk: &'a Risk) -> Result<Self> {
        Ok(Self {
            market,
            debt_asset,
            collateral_amount,
            collateral_fee: LeverageCollateralFee::default(),
            risk,
            existing_total_debt_nad: market.total_fixed_debt_nad(debt_asset)?,
            current_aggregate_contribution: market.debt.global_health_contribution(debt_asset),
        })
    }

    fn is_accepted(&self, projected_debt_amount: u64) -> Result<bool> {
        let (terms, _, projected_debt) = self.terms(projected_debt_amount)?;
        Ok(terms.max_debt as u128 >= projected_debt)
    }
}

fn max_new_position_debt_by_dynamic_health(context: &NewPositionPreviewContext<'_>, upper_bound: u64) -> Result<u64> {
    let mut low = 0_u64;
    let mut high = upper_bound;
    while low < high {
        let midpoint = low + (high - low) / 2 + 1;
        let (terms, _, projected_debt) = context.terms(midpoint)?;
        if terms.max_debt as u128 >= projected_debt {
            low = midpoint;
        } else {
            high = midpoint - 1;
        }
    }
    Ok(low)
}

fn preview_test_market(existing_base_debt: u64, aggregate_quote_contribution: u64) -> Market {
    let mut market = Market::current_layout();
    market.base_side.asset_decimals = 0;
    market.quote_side.asset_decimals = 0;
    market.base_side.reserves.live_reserve = 1_000_000;
    market.base_side.reserves.cash_reserve = 1_000_000;
    market.quote_side.reserves.live_reserve = 1_000_000;
    market.quote_side.reserves.cash_reserve = 1_000_000;
    // Every tradable market has a nonzero ordinary srLP supply. The concentrated
    // curve derives ordinary versus hLP ownership from this canonical supply.
    market.base_side.shares.srlp_supply = 1_000_000;
    market.quote_side.shares.srlp_supply = 1_000_000;
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.debt.fixed_base_shares = existing_base_debt as u128;
    market.config.global_health_contribution_cap_bps = 15_000;
    let curve_depth_ema_nad = market.normalize_amount(1_000_000, 0).unwrap();
    market.risk = Risk {
        base_price_ema_e18: PRICE_SCALE,
        quote_price_ema_e18: PRICE_SCALE,
        directional_base_price_ema_e18: PRICE_SCALE,
        directional_quote_price_ema_e18: PRICE_SCALE,
        curve_depth_ema_nad,
        ..Risk::default()
    };
    market.prepare_amm_for_swap(0).unwrap();
    market.set_global_health_contribution_at_current_price(MarketAsset::Base, aggregate_quote_contribution);
    market
}

#[test]
fn unseeded_market_has_a_zero_spot_preview() {
    let market = Market::current_layout();
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let side = preview_side(&market, asset, 0).unwrap();
        assert_eq!(side.srlp_supply, 0);
        assert_eq!(side.spot_price_e18, 0);
        assert_eq!(side.borrow_index_nad, market.debt.borrow_index(asset));
    }
    market.market_health().unwrap();
}

#[test]
fn drained_market_previews_locked_dust_without_reconstructing_a_trade_curve() {
    let mut market = Market::current_layout();
    market.base_side.shares.srlp_supply = MIN_LIQUIDITY;
    market.quote_side.shares.srlp_supply = MIN_LIQUIDITY;
    market.base_side.reserves.live_reserve = 1884;
    market.base_side.reserves.cash_reserve = 1884;
    market.quote_side.reserves.live_reserve = 490;
    market.quote_side.reserves.cash_reserve = 490;
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let preview = preview_side(&market, asset, 0).unwrap();
        assert_eq!(preview.srlp_supply, MIN_LIQUIDITY);
        assert_eq!(preview.live_reserve, market.side(asset).reserves.live_reserve);
        assert!(preview.srlp_exchange_rate_nad > 0);
        assert_eq!(preview.spot_price_e18, 0);
        assert_eq!(preview.conservative_depth_nad, 0);
        assert_eq!(preview.daily_borrow_remaining, 0);
    }
    market.market_health().unwrap();
}

#[test]
fn indexed_hlp_debt_gap_does_not_block_swap_settlement() {
    use crate::{
        constants::{DEFAULT_BORROW_APR_NAD, TARGET_MS_PER_SLOT},
        transitions::{lending::accrue_side, liquidity::SwapCashPolicy},
    };

    // Obtain the reported index through four legal full-utilization accruals.
    // Reuse that index in a liquid, fully hedged market after refinancing.
    let mut accrued = Market::current_layout();
    accrued.debt.quote_borrow_index_nad = NAD as u128;
    accrued.debt.quote_borrow_apr_nad = DEFAULT_BORROW_APR_NAD;
    accrued.base_hlp_vault.debt_shares = 1_000;
    accrued.base_hlp_vault.quote_hlp_live_reserve = 1_000;
    accrued.quote_side.reserves.live_reserve = 1_000;
    accrued.base_side.shares.srlp_supply = MIN_LIQUIDITY;
    accrued.quote_side.shares.srlp_supply = MIN_LIQUIDITY;
    let half_life_ms=accrued.config.irm.half_life_ms;
    for year in 1..=4 {
        accrue_side::<false>(
            &mut accrued,
            MarketAsset::Quote,
            year * half_life_ms / TARGET_MS_PER_SLOT,
            crate::math::borrow_controller::RiskRateInput {
                signal_nad: Some(0),
                utilization_bps: 10_000,
            },
        )
        .unwrap();
    }
    assert!(accrued.debt.quote_borrow_index_nad > NAD as u128);
    // Replay the historical regression at its captured debt index.
    let index = 6_989_199_360;

    for decimals in [9, 18] {
        for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = preview_test_market(0, 0);
            for side in [&mut market.base_side, &mut market.quote_side] {
                side.asset_decimals = decimals;
                side.reserves.cash_reserve = 13_978;
                side.reserves.live_reserve = 13_978;
                side.shares.srlp_supply = 13_976;
            }
            market.side_mut(asset_in).reserves.cash_reserve = 6_989;
            let vault = if asset_in == MarketAsset::Quote {
                market.debt.quote_borrow_index_nad = index;
                market.base_hlp_vault.quote_hlp_live_reserve = 6_989;
                &mut market.base_hlp_vault
            } else {
                market.debt.base_borrow_index_nad = index;
                market.quote_hlp_vault.base_hlp_live_reserve = 6_989;
                &mut market.quote_hlp_vault
            };
            vault.srlp_shares = 6_988;
            vault.hlp_supply = 6_989;
            vault.debt_shares = 1_000;
            vault.debt_principal = 6_989;
            market.config.swap_fee_bps = 0;
            market.config.divergence_fee_share_cap_bps = 0;
            market.config.volatility_fee_share_cap_bps = 0;
            *market.amm = crate::state::AmmState::default();
            market.risk = Risk::default();
            market.prepare_amm_for_swap(0).unwrap();
            market.refresh_risk().unwrap();
            market.assert_market_invariants().unwrap();

            let request = SwapRequest {
                current_slot: 0,
                current_unix_timestamp: 0,
                asset_in,
                reserve_credit: 2,
                protocol_fee_bps: 0,
            };
            // Two atoms trade; settlement rounding, large at this index, is
            // paid on top of them.
            let price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
            let (eligible, _) = market.swap_fee_eligibility(0).unwrap();
            let on_top = |policy: SwapCashPolicy| SwapRequest {
                reserve_credit: 2 + market
                    .trade_rounding(asset_in, 2, policy.settlements_paid(), 0, price, eligible)
                    .unwrap()
                    .total(),
                ..request
            };
            let borrow = SwapCashPolicy::Borrow { asset: asset_in, amount: 2 };
            let (leveraged_request, request) = (on_top(borrow), on_top(SwapCashPolicy::Spot));
            assert!(leveraged_request.reserve_credit > request.reserve_credit && request.reserve_credit > 2);
            // Open/increase leverage use this same planner with a Borrow
            // cash policy; its quote must also survive the indexed gap.
            let leveraged = leveraged_request
                .prepare_with_cash_policy(&mut market, borrow)
                .unwrap();
            let mut prepared = request.prepare(&mut market).unwrap();
            assert!(prepared.quote.amount_out > 0);
            assert_eq!(leveraged.quote.amount_out, prepared.quote.amount_out);
            let cash_in_before = market.side(asset_in).reserves.cash_reserve;
            let cash_out_before = market.side(asset_in.opposite()).reserves.cash_reserve;
            let amount_out = prepared.quote.amount_out;
            prepared
                .finalize_state(&mut market, 0, 0, crate::state::ProtocolAuctionSplit::default())
                .unwrap();
            market.assert_market_invariants().unwrap();
            assert_eq!(market.side(asset_in).reserves.cash_reserve, cash_in_before + 2);
            assert_eq!(
                market.side(asset_in.opposite()).reserves.cash_reserve,
                cash_out_before - amount_out
            );
            let vault = if asset_in == MarketAsset::Quote {
                &market.base_hlp_vault
            } else {
                &market.quote_hlp_vault
            };
            let debt = Debt::shares_to_debt(vault.debt_shares, index).unwrap();
            let claim = mul_div_u128(
                market.side(asset_in).reserves.live_reserve as u128,
                vault.srlp_shares as u128,
                market.side(asset_in).shares.srlp_supply as u128,
            )
            .unwrap();
            assert!(debt.abs_diff(claim) <= (index / NAD as u128).max(1));
            assert_eq!(vault.debt_principal as u128, debt);
        }
    }
}

fn active_concentrated_preview_market() -> Market {
    let mut market = preview_test_market(0, 0);
    market.quote_side.reserves.live_reserve = 2_000_000;
    market.quote_side.reserves.cash_reserve = 2_000_000;
    market.base_side.shares.srlp_supply = 1_000_000;
    market.quote_side.shares.srlp_supply = 1_000_000;
    market.config.swap_fee_bps = 30;
    market.config.target_hlp_leverage_bps = 20_000;
    market.config.settlement_divergence_bps = 10_000;
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    market.deposit_hlp_backing(MarketAsset::Base, 100_000).unwrap();
    market.deposit_hlp_backing(MarketAsset::Quote, 200_000).unwrap();
    market.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        ..AmmConfig::default()
    };
    *market.amm = crate::state::AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    assert!(market.has_active_hlp());
    market
}

fn active_reconfigured_concentrated_preview_market() -> Market {
    let mut market = active_concentrated_preview_market();
    market.config.amm.peak_amplification_nad = NAD;
    market.config.amm.core_half_width_bps = 0;
    market.config.amm.fade_width_bps = 0;
    market
        .config
        .amm
        .set_concentrated_curve_parameters(ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        })
        .unwrap();
    *market.amm = crate::state::AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    market
}

fn assert_prepared_swaps_equal(preview: &PreparedSwap, execution: &PreparedSwap) {
    assert_eq!(preview.quote, execution.quote);
    assert_eq!(preview.base_pre_rebalance, execution.base_pre_rebalance);
    assert_eq!(preview.quote_pre_rebalance, execution.quote_pre_rebalance);
    assert_eq!(preview.fee_eligible_srlp_supply, execution.fee_eligible_srlp_supply);
    assert_eq!(preview.interest_eligibility, execution.interest_eligibility);
    assert_eq!(preview.post_fee_curve_cache, execution.post_fee_curve_cache);
}

#[test]
fn dynamic_health_binary_search_matches_brute_force() {
    let market = preview_test_market(50_000, 75_000);
    let upper_bound = 5_000;
    let context = NewPositionPreviewContext::new(&market, MarketAsset::Base, 5_000, &market.risk).unwrap();
    let binary = max_new_position_debt_by_dynamic_health(&context, upper_bound).unwrap();
    let brute = (0..=upper_bound)
        .filter(|candidate| context.is_accepted(*candidate).unwrap())
        .max()
        .unwrap();

    assert_eq!(binary, brute);
}

#[test]
fn new_position_preview_uses_executable_debt_share_rounding() {
    let mut market = preview_test_market(100, 150);
    market.debt.base_borrow_index_nad = (NAD as u128) * 3 / 2;
    let position = BorrowPosition::default();
    let context = NewPositionPreviewContext::new(&market, MarketAsset::Base, 5_000, &market.risk).unwrap();

    for requested in [1, 2, 3, 101, 1_001] {
        let (terms, contribution, preview_debt) = context.terms(requested).unwrap();
        let execution = market
            .position_borrow_projection(&position, MarketAsset::Base, requested, 5_000, LeverageCollateralFee::default(), &market.risk)
            .unwrap();
        assert_eq!(preview_debt, execution.projected_position_debt);
        assert_eq!(contribution, execution.target_contribution);
        assert_eq!(terms, execution.terms);
    }
}

#[test]
fn reserve_custodied_fee_split_does_not_apply_a_second_transfer_fee() {
    let fee = SwapFeeBreakdown {
        base_fee_debit: 60,
        distributed_surcharge_debit: 40,
        claimable_fee_debit: 100,
        retained_surcharge: 25,
        ..SwapFeeBreakdown::default()
    };

    let (base_credit, distributed_credit) = split_claimable_fee_credit(&fee, 100).unwrap();

    assert_eq!(base_credit, 60);
    assert_eq!(distributed_credit, 40);
    assert_eq!(base_credit + distributed_credit, fee.claimable_fee_debit);
}

#[test]
fn preview_and_execution_use_identical_state_plans() {
    let mut preview_market = preview_test_market(0, 0);
    preview_market.base_side.shares.srlp_supply = 1_000_000;
    preview_market.quote_side.shares.srlp_supply = 1_000_000;
    let mut execution_market = preview_market.clone();
    let context = SwapRequest {
        current_slot: 7,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 50_000,
        protocol_fee_bps: 0,
    };

    let preview = context.prepare(&mut preview_market).unwrap();
    let execution = context.prepare(&mut execution_market).unwrap();

    assert_eq!(preview.quote, execution.quote);
    assert_eq!(preview.base_pre_rebalance, execution.base_pre_rebalance);
    assert_eq!(preview.quote_pre_rebalance, execution.quote_pre_rebalance);
    assert_eq!(preview.fee_eligible_srlp_supply, execution.fee_eligible_srlp_supply);
    assert_eq!(preview_market.amm, execution_market.amm);
}

#[test]
fn launch_fee_is_applied_to_the_real_quote_and_decays_to_the_normal_fee() {
    let mut market = active_reconfigured_concentrated_preview_market();
    market.config.start_time = 1_000;
    market.config.swap_fee_bps = 30;
    market.config.amm.launch_fee_start_bps = 1_000;
    market.config.amm.launch_fee_duration_seconds = 100;
    market.config.amm.launch_fee_decay_mode = crate::state::LAUNCH_FEE_DECAY_LINEAR;

    let at_launch = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 1_000,
        asset_in: MarketAsset::Base,
        reserve_credit: 35_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market.clone())
    .unwrap();
    let after_launch = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 1_100,
        asset_in: MarketAsset::Base,
        reserve_credit: 35_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();

    assert!(at_launch.quote.fee.base_fee_debit > after_launch.quote.fee.base_fee_debit);
    assert!(at_launch.quote.amount_out < after_launch.quote.amount_out);
}

#[test]
fn launch_buy_size_limiter_charges_only_the_configured_buy_direction() {
    let mut market = active_reconfigured_concentrated_preview_market();
    market.config.start_time = 1_000;
    market.config.amm.launch_rate_limit_asset = crate::state::LAUNCH_RATE_LIMIT_ASSET_BASE;
    market.config.amm.launch_rate_limit_reference_nad = 10_000_000;
    market.config.amm.launch_rate_limit_increment_bps = 100;
    market.config.amm.launch_rate_limit_max_fee_bps = 1_000;
    market.config.amm.launch_rate_limit_duration_seconds = 100;

    let buy_base = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 1_000,
        asset_in: MarketAsset::Quote,
        reserve_credit: 35_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market.clone())
    .unwrap();
    let sell_base = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 1_000,
        asset_in: MarketAsset::Base,
        reserve_credit: 35_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();

    assert!(buy_base.quote.fee.base_fee_debit > sell_base.quote.fee.base_fee_debit);
}

#[test]
fn preview_daily_remaining_uses_the_authoritative_bucket_decay() {
    let mut market = preview_test_market(0, 0);
    market.config.max_daily_borrow_bps = 2_000;
    let limit = market
        .daily_limit_for_side(MarketAsset::Base, market.config.max_daily_borrow_bps)
        .unwrap();
    market
        .side_mut(MarketAsset::Base)
        .daily_borrow_bucket
        .record_borrow(limit / 2, limit, 0)
        .unwrap();
    let slot = crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT / 4;

    assert_eq!(
        daily_borrow_remaining(&market, MarketAsset::Base, slot).unwrap(),
        market.base_side.daily_borrow_bucket.remaining(limit, slot).unwrap()
    );
}

#[test]
fn concentrated_hlp_preview_and_execution_share_the_same_accepted_plan_in_both_directions() {
    let market = active_concentrated_preview_market();
    let protocol_split = crate::state::ProtocolAuctionSplit {
        fee_auction_bps: 6_000,
        buyback_auction_bps: 4_000,
    };

    for (asset_in, reserve_credit) in [(MarketAsset::Base, 350_000), (MarketAsset::Quote, 350_000)] {
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit,
            protocol_fee_bps: 2_500,
        };
        let mut preview_market = market.clone();
        let mut preview = request.prepare(&mut preview_market).unwrap();
        let mut execution_market = market.clone();
        let mut execution = request.prepare(&mut execution_market).unwrap();

        assert_prepared_swaps_equal(&preview, &execution);
        assert_eq!(
            preview_market.try_to_vec().unwrap(),
            execution_market.try_to_vec().unwrap()
        );
        assert!(preview.quote.amount_out > 0);
        let fast = preview
            .finalize_state(&mut preview_market, request.current_slot, 2_500, protocol_split)
            .unwrap();
        let execution_receipt = execution
            .finalize_state(&mut execution_market, request.current_slot, 2_500, protocol_split)
            .unwrap();
        assert_eq!(fast, execution_receipt, "receipt mismatch for {asset_in:?}");
        assert!(
            hlp_receipt_mutates_curve_inventory(&fast.base_rebalance)
                || hlp_receipt_mutates_curve_inventory(&fast.quote_rebalance),
            "the integrated endpoint must reconstruct hLP ownership for {asset_in:?}"
        );
        assert_eq!(
            preview_market.try_to_vec().unwrap(),
            execution_market.try_to_vec().unwrap(),
            "terminal/legacy market mismatch for {asset_in:?}"
        );
    }
}

#[test]
/// A plain swap must survive accrued hLP interest.
///
/// The recovery test above bumps the borrow index and swaps the side that
/// triggers hLP recovery, so the proportional claim is certified. This covers
/// the same accrued interest on the side that does *not* recover — the
/// ordinary path, which nothing else exercised with interest outstanding.
///
/// Written while chasing the devnet `BrokenInvariant` and kept because it
/// **disproved** the hypothesis it was written to confirm. Removing the
/// second interest subtraction, or guarding it on claim certification, makes
/// this case drift by a whole interest tranche: the second subtraction is
/// load-bearing on the ordinary path too. Whatever is wrong on devnet is not
/// that, and this test is the cheapest way to rule it out again.
fn a_plain_swap_survives_accrued_hlp_interest() {
    let mut market = active_concentrated_preview_market();
    // Accrue interest on the Base hLP's borrowed asset, exactly as the
    // recovery test does.
    market.debt.quote_borrow_index_nad = mul_div_u128(market.debt.quote_borrow_index_nad, 17, 16).unwrap();

    // Base input does not supply the asset the Base hLP borrowed, so this
    // swap takes the ordinary path and certifies no proportional claim.
    let request = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 350_000,
        protocol_fee_bps: 2_500,
    };

    let mut prepared = request.prepare(&mut market).unwrap();
    assert_eq!(
        prepared.quote.recovery.bonus_output, 0,
        "this case exists to cover the uncertified path; recovery would defeat it",
    );

    // The assertion is simply that it completes.
    prepared
        .finalize_state(
            &mut market,
            request.current_slot,
            2_500,
            crate::state::ProtocolAuctionSplit {
                fee_auction_bps: 6_000,
                buyback_auction_bps: 4_000,
            },
        )
        .unwrap();
    market.assert_market_invariants().unwrap();
}

#[test]
fn swaps_preserve_cash_backed_unrealized_interest_outside_the_hlp_endpoint() {
    for (debt_asset, isolated) in [
        (MarketAsset::Base, false),
        (MarketAsset::Base, true),
        (MarketAsset::Quote, false),
        (MarketAsset::Quote, true),
    ] {
        let mut market = active_concentrated_preview_market();
        // Model a 400-atom public borrow which has accrued 25 atoms of
        // unrealized interest. Public interest is part of `live_reserve`, but
        // is deliberately excluded from the executable curve and hLP equity.
        match (debt_asset, isolated) {
            (MarketAsset::Base, false) => {
                market.debt.fixed_base_shares = 400;
                market.debt.fixed_base_principal = 400;
                market.debt.base_borrow_index_nad = mul_div_u128(NAD as u128, 17, 16).unwrap();
                market.debt.base_last_accrual_slot = 1;
            }
            (MarketAsset::Base, true) => {
                market.debt.isolated_base_shares = 400;
                market.debt.isolated_base_principal = 400;
                market.debt.base_borrow_index_nad = mul_div_u128(NAD as u128, 17, 16).unwrap();
                market.debt.base_last_accrual_slot = 1;
            }
            (MarketAsset::Quote, false) => {
                market.debt.fixed_quote_shares = 400;
                market.debt.fixed_quote_principal = 400;
                market.debt.quote_borrow_index_nad = mul_div_u128(NAD as u128, 17, 16).unwrap();
                market.debt.quote_last_accrual_slot = 1;
            }
            (MarketAsset::Quote, true) => {
                market.debt.isolated_quote_shares = 400;
                market.debt.isolated_quote_principal = 400;
                market.debt.quote_borrow_index_nad = mul_div_u128(NAD as u128, 17, 16).unwrap();
                market.debt.quote_last_accrual_slot = 1;
            }
        }
        market.side_mut(debt_asset).reserves.cash_reserve -= 400;
        market.side_mut(debt_asset).reserves.live_reserve += 25;
        market.recognize_interest(debt_asset).unwrap();
        assert_eq!(market.public_unpaid_interest(debt_asset).unwrap(), 25);
        market.assert_virtual_reserve_invariant(debt_asset).unwrap();

        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in: debt_asset.opposite(),
            reserve_credit: 350_000,
            protocol_fee_bps: 2_500,
        };
        let mut prepared = request.prepare(&mut market).unwrap();
        prepared
            .finalize_state(
                &mut market,
                request.current_slot,
                2_500,
                crate::state::ProtocolAuctionSplit {
                    fee_auction_bps: 6_000,
                    buyback_auction_bps: 4_000,
                },
            )
            .unwrap();

        // The swap leaves the public interest credited and outside the curve;
        // any hLP funding it paid left the curve but stayed in reserve cash.
        assert_eq!(market.public_unpaid_interest(debt_asset).unwrap(), 25);
        assert_eq!(market.side(debt_asset).fees.ledger.public_recognized, 25);
        assert_eq!(
            market.side(debt_asset).reserves.live_reserve as i128
                - i128::from(market.curve_reserve(debt_asset).unwrap()),
            market.curve_exclusion(debt_asset).unwrap(),
        );
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn stressed_hlp_recovery_improves_the_matching_swap_and_restores_the_hedge() {
    let healthy = active_concentrated_preview_market();
    let mut stressed = healthy.clone();
    stressed.debt.quote_borrow_index_nad = mul_div_u128(stressed.debt.quote_borrow_index_nad, 17, 16).unwrap();

    // Quote input supplies the asset borrowed by the Base hLP, so the Base hLP
    // pays the incremental Base output and deleverages in the same transition.
    let request = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote,
        reserve_credit: 350_000,
        protocol_fee_bps: 2_500,
    };
    let mut healthy_quote_market = healthy;
    let healthy_prepared = request.prepare(&mut healthy_quote_market).unwrap();

    let ordinary_srlp_shares_before = stressed
        .base_side
        .shares
        .srlp_supply
        .checked_sub(stressed.base_hlp_vault.srlp_shares)
        .unwrap()
        .checked_sub(stressed.quote_hlp_vault.srlp_shares)
        .unwrap();
    let mut prepared = request.prepare(&mut stressed).unwrap();
    assert_eq!(prepared.quote.recovery.target_asset, MarketAsset::Base.code());
    assert!(prepared.quote.recovery.funding_gap > 0);
    assert!(prepared.quote.recovery.matched_input > 0);
    assert!(prepared.quote.recovery.bonus_output > 0);
    assert!(prepared.quote.recovery.discount_bps > 0);
    assert!(prepared.quote.amount_out > healthy_prepared.quote.amount_out);

    let receipt = prepared
        .finalize_state(
            &mut stressed,
            request.current_slot,
            2_500,
            crate::state::ProtocolAuctionSplit {
                fee_auction_bps: 6_000,
                buyback_auction_bps: 4_000,
            },
        )
        .unwrap();
    assert!(receipt.base_rebalance.interest_paid > 0);
    stressed.assert_market_invariants().unwrap();

    let supply = stressed.base_side.shares.srlp_supply as u128;
    let curve_reserves = stressed.curve_reserves_nad().unwrap();
    let opposite_claim =
        mul_div_u128(curve_reserves.quote, stressed.base_hlp_vault.srlp_shares as u128, supply).unwrap();
    let debt = Debt::shares_to_debt(
        stressed.base_hlp_vault.debt_shares,
        stressed.debt.quote_borrow_index_nad,
    )
    .unwrap();
    let debt_nad = stressed.normalize_amount(debt, stressed.quote_side.asset_decimals).unwrap();
    let atom_nad = stressed.normalize_amount(1, stressed.quote_side.asset_decimals).unwrap();
    assert!(
        opposite_claim.abs_diff(debt_nad) <= 2 * atom_nad,
        "opposite_claim={opposite_claim} debt_nad={debt_nad} delta={}",
        opposite_claim.abs_diff(debt_nad)
    );

    // Recovery may burn hLP-owned srLP, but it must not confiscate ordinary
    // srLP ownership to finance the trader improvement.
    let ordinary_srlp_shares_after = stressed
        .base_side
        .shares
        .srlp_supply
        .checked_sub(stressed.base_hlp_vault.srlp_shares)
        .unwrap()
        .checked_sub(stressed.quote_hlp_vault.srlp_shares)
        .unwrap();
    assert_eq!(ordinary_srlp_shares_after, ordinary_srlp_shares_before);
}

/// hLP receipts minted before a swap and burned after it,
/// in one slot, earn none of its fee. Ordinary srLP earns as if they were
/// never minted, and the earlier holders are paid in the next slot.
#[test]
fn same_slot_hlp_entry_and_exit_earn_no_swap_fee() {
    let slot = 5;
    let swap = |market: &mut Market| {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Base,
            reserve_credit: 35_000,
            protocol_fee_bps: 2_500,
        }
        .prepare(market)
        .unwrap();
        let fee_eligible = prepared.fee_eligible_srlp_supply;
        let split = crate::state::ProtocolAuctionSplit {
            fee_auction_bps: 6_000,
            buyback_auction_bps: 4_000,
        };
        prepared.finalize_state(market, slot, 2_500, split).unwrap();
        fee_eligible
    };
    let holder_index = |market: &Market| {
        (
            market.base_hlp_vault.base_swap_fee_growth_index_q64,
            market.base_hlp_vault.quote_swap_fee_growth_index_q64,
        )
    };
    let mut honest = active_reconfigured_concentrated_preview_market();
    honest.last_update_slot = slot;
    honest.checkpoint_hlp_vaults().unwrap();
    let mut jit = honest.clone();
    let holders = honest.base_hlp_vault.hlp_supply;
    let index_before = holder_index(&honest);

    let honest_eligible = swap(&mut honest);
    let honest_growth = honest.base_side.fees.swap_fee_growth_index_q64;

    // About ten times the vault's receipts enter, the swap trades, they exit.
    let entry = jit.deposit_hlp_backing(MarketAsset::Base, 1_000_000).unwrap();
    assert!(entry.hlp_amount >= 9 * holders);
    let (_, left_out) = jit.swap_fee_eligibility(slot).unwrap();
    assert!(left_out > 0);
    // The entry can move the vault by a share.
    assert!(swap(&mut jit).abs_diff(honest_eligible) <= 1);
    jit.withdraw_single_sided(MarketAsset::Base, entry.hlp_amount).unwrap();
    assert_eq!(jit.base_hlp_vault.hlp_supply, holders);
    // The entrant's receipts were held while the holder index stood still,
    // and the swap paid ordinary srLP exactly what it pays without them.
    assert_eq!(holder_index(&jit), index_before);
    let growth = jit.base_side.fees.swap_fee_growth_index_q64;
    assert!(growth.abs_diff(honest_growth) <= honest_growth / 1_000_000, "{growth} vs {honest_growth}");

    // Next slot: the earlier holders receive the whole fee in both runs.
    for market in [&mut honest, &mut jit] {
        market.last_update_slot = slot + 1;
        market.checkpoint_hlp_vaults().unwrap();
        assert!(holder_index(market) > index_before);
    }
    assert_eq!(holder_index(&jit), holder_index(&honest));
}

/// hLP receipts minted after a swap, in its slot, pay for
/// their share of its waiting fee. An entrant that leaves in the next slot
/// ends no better than a round trip without the swap, and the earlier
/// holders keep the whole fee.
#[test]
fn hlp_entry_after_a_swap_pays_for_its_share_of_the_waiting_fee() {
    let slot = 5;
    let deposit = 1_000_000;
    let swap = |market: &mut Market| {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Base,
            reserve_credit: 200_000,
            protocol_fee_bps: 2_500,
        }
        .prepare(market)
        .unwrap();
        let split = crate::state::ProtocolAuctionSplit {
            fee_auction_bps: 6_000,
            buyback_auction_bps: 4_000,
        };
        prepared.finalize_state(market, slot, 2_500, split).unwrap();
    };
    let fee_since = |market: &Market, receipts: u64, index: u128| {
        (u128::from(receipts) * (market.base_hlp_vault.base_swap_fee_growth_index_q64 - index)) >> 64
    };
    let mut start = active_reconfigured_concentrated_preview_market();
    start.last_update_slot = slot;
    start.checkpoint_hlp_vaults().unwrap();
    let holders = start.base_hlp_vault.hlp_supply;
    let index_before = start.base_hlp_vault.base_swap_fee_growth_index_q64;

    // Without a swap: the entrant's own cost of entering and leaving.
    let mut control = start.clone();
    let receipts = control.deposit_single_sided(MarketAsset::Base, deposit, 1).unwrap().hlp_amount;
    control.last_update_slot = slot + 1;
    let control_out = control
        .withdraw_single_sided(MarketAsset::Base, receipts)
        .unwrap()
        .target_amount_out;

    // The swap lands and nobody enters.
    let mut honest = start.clone();
    swap(&mut honest);
    assert!(honest.base_hlp_vault.unallocated_base_swap_fee_amount > 0);
    honest.last_update_slot = slot + 1;
    honest.checkpoint_hlp_vaults().unwrap();
    let honest_value = u128::from(honest.quote_hlp_withdrawal(MarketAsset::Base, holders).unwrap())
        + fee_since(&honest, holders, index_before);

    // An entrant joins after the swap and leaves first thing in the next slot.
    let mut attack = start.clone();
    swap(&mut attack);
    let entry = attack.deposit_single_sided(MarketAsset::Base, deposit, 1).unwrap();
    let index_at_entry = attack.base_hlp_vault.base_swap_fee_growth_index_q64;
    attack.last_update_slot = slot + 1;
    let out = attack
        .withdraw_single_sided(MarketAsset::Base, entry.hlp_amount)
        .unwrap()
        .target_amount_out;
    let entrant_fee = fee_since(&attack, entry.hlp_amount, index_at_entry);
    let holders_value = u128::from(attack.quote_hlp_withdrawal(MarketAsset::Base, holders).unwrap())
        + fee_since(&attack, holders, index_before);
    // The payout shares the fee with the entrant, which paid that much on
    // entry. The two runs floor at different states: over a few hundred
    // deposit sizes they differ by at most two atoms, either way.
    assert!(entrant_fee > 0);
    assert!(u128::from(out) + entrant_fee <= u128::from(control_out) + 2);
    assert!(u128::from(out) + entrant_fee < u128::from(deposit));
    assert!(holders_value >= honest_value);
}

#[test]
fn concentrated_spot_reconstructs_both_hlps_without_solver_cells() {
    let mut market = active_reconfigured_concentrated_preview_market();
    let old_base_vault = market.base_hlp_vault;
    let old_quote_vault = market.quote_hlp_vault;
    let mut prepared = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 35_000,
        protocol_fee_bps: 2_500,
    }
    .prepare(&mut market)
    .unwrap();
    let finalized = prepared
        .finalize_state(
            &mut market,
            1,
            2_500,
            crate::state::ProtocolAuctionSplit {
                fee_auction_bps: 6_000,
                buyback_auction_bps: 4_000,
            },
        )
        .unwrap();
    assert!(finalized.base_rebalance.srlp_mint_amount > 0 || finalized.base_rebalance.srlp_burn_amount > 0);
    assert!(finalized.quote_rebalance.srlp_mint_amount > 0 || finalized.quote_rebalance.srlp_burn_amount > 0);
    for (old_vault, actual_vault) in [
        (old_base_vault, market.base_hlp_vault),
        (old_quote_vault, market.quote_hlp_vault),
    ] {
        let mut expected = old_vault;
        expected
            .checkpoint_yield_from_srlp_shares(
                [
                    market.base_side.fees.swap_fee_growth_index_q64,
                    market.quote_side.fees.swap_fee_growth_index_q64,
                ],
                old_vault.srlp_shares,
                // The swap's slot: its first activity there pays the fee at once.
                1,
            )
            .unwrap();
        assert!(
            expected.base_swap_fee_growth_index_q64 > old_vault.base_swap_fee_growth_index_q64
                || expected.quote_swap_fee_growth_index_q64 > old_vault.quote_swap_fee_growth_index_q64
        );
        assert_eq!(actual_vault.base_swap_fee_growth_index_q64, expected.base_swap_fee_growth_index_q64);
        assert_eq!(actual_vault.quote_swap_fee_growth_index_q64, expected.quote_swap_fee_growth_index_q64);
    }
    market.assert_market_invariants().unwrap();

    let supply = market.base_side.shares.srlp_supply as u128;
    let base_hlp_quote_claim = mul_div_u128(
        market.quote_side.reserves.live_reserve as u128,
        market.base_hlp_vault.srlp_shares as u128,
        supply,
    )
    .unwrap();
    let quote_hlp_base_claim = mul_div_u128(
        market.base_side.reserves.live_reserve as u128,
        market.quote_hlp_vault.srlp_shares as u128,
        supply,
    )
    .unwrap();
    let base_hlp_quote_debt =
        Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad).unwrap();
    let quote_hlp_base_debt =
        Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad).unwrap();
    assert!(base_hlp_quote_claim.abs_diff(base_hlp_quote_debt) <= 1);
    assert!(quote_hlp_base_claim.abs_diff(quote_hlp_base_debt) <= 1);
}

#[test]
fn forty_percent_fee_compounding_is_native_to_cpmm_and_concentrated_swaps() {
    let protocol_split = crate::state::ProtocolAuctionSplit {
        fee_auction_bps: 6_000,
        buyback_auction_bps: 4_000,
    };
    let curve_parameters = [
        ConcentratedCurveParameters::cpmm(),
        ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        },
    ];

    for parameters in curve_parameters {
        for fee_mode in [
            crate::state::SWAP_FEE_COLLECT_INPUT_ASSET,
            crate::state::SWAP_FEE_COLLECT_QUOTE_ONLY,
        ] {
            let mut baseline = active_concentrated_preview_market();
            baseline
                .config
                .amm
                .set_concentrated_curve_parameters(parameters)
                .unwrap();
            baseline.config.amm.swap_fee_collect_mode = fee_mode;
            baseline.config.amm.compounding_fee_bps = 0;
            *baseline.amm = crate::state::AmmState::default();
            baseline.prepare_amm_for_swap(1).unwrap();
            let mut compounded = baseline.clone();
            compounded.config.amm.compounding_fee_bps = 4_000;
            let request = SwapRequest {
                current_slot: 1,
                current_unix_timestamp: 0,
                asset_in: MarketAsset::Base,
                reserve_credit: 350_000,
                protocol_fee_bps: 2_500,
            };

            let mut baseline_prepared = request.prepare(&mut baseline).unwrap();
            let mut compounded_prepared = request.prepare(&mut compounded).unwrap();
            assert!(baseline_prepared.post_fee_curve_cache.is_none());
            let prepared_compounded_cache = *compounded_prepared.post_fee_curve_cache.as_deref().unwrap();
            let baseline_quote = baseline_prepared.quote;
            let compounded_quote = compounded_prepared.quote;
            assert_eq!(compounded_quote.amount_out, baseline_quote.amount_out);
            assert_eq!(compounded_quote.gross_amount_out, baseline_quote.gross_amount_out);
            assert_eq!(compounded_quote.fee.base_fee_debit, baseline_quote.fee.base_fee_debit);
            assert_eq!(
                compounded_quote.fee.dynamic_surcharge_debit,
                baseline_quote.fee.dynamic_surcharge_debit
            );

            let protocol_fee = baseline_quote.fee.base_fee_debit as u128 * 2_500 / BPS_DENOMINATOR as u128;
            let lp_base_fee = baseline_quote.fee.base_fee_debit as u128 - protocol_fee;
            let expected_compounded_base = lp_base_fee * 4_000 / BPS_DENOMINATOR as u128;
            let expected_compounded_dynamic =
                baseline_quote.fee.distributed_surcharge_debit as u128 * 4_000 / BPS_DENOMINATOR as u128;
            let expected_compounded = u64::try_from(expected_compounded_base + expected_compounded_dynamic).unwrap();
            assert!(expected_compounded > 0);
            assert_eq!(compounded_quote.fee.compounded_fee_debit, expected_compounded);
            assert_eq!(
                baseline_quote.fee.claimable_fee_debit - compounded_quote.fee.claimable_fee_debit,
                expected_compounded
            );

            baseline_prepared
                .finalize_state(&mut baseline, 1, 2_500, protocol_split)
                .unwrap();
            compounded_prepared
                .finalize_state(&mut compounded, 1, 2_500, protocol_split)
                .unwrap();
            assert_eq!(compounded.amm.concentrated_curve_cache, prepared_compounded_cache);
            let fee_asset = MarketAsset::try_from_code(compounded_quote.fee.fee_asset).unwrap();
            let seed_held = compounded.side(fee_asset).fees.junior.seed_swap_amount
                .saturating_sub(baseline.side(fee_asset).fees.junior.seed_swap_amount);
            let funded_compounded = expected_compounded - seed_held;
            // An atom a rebuild leaves over goes to a vault as interest, on
            // either side, and is no part of the fee.
            let fee_liability = |market: &Market| {
                let fees = &market.side(fee_asset).fees;
                u128::from(fees.total_liability().unwrap()) - fees.ledger.credited
            };
            assert_eq!(
                fee_liability(&baseline) - fee_liability(&compounded),
                u128::from(funded_compounded)
            );
            assert_eq!(
                compounded.side(fee_asset).reserves.cash_reserve - baseline.side(fee_asset).reserves.cash_reserve,
                funded_compounded
            );
            assert!(compounded.base_hlp_vault.last_nav_nad > baseline.base_hlp_vault.last_nav_nad);
            assert!(compounded.quote_hlp_vault.last_nav_nad > baseline.quote_hlp_vault.last_nav_nad);
            compounded.assert_market_invariants().unwrap();

            let supply = compounded.base_side.shares.srlp_supply as u128;
            let base_hlp_quote_claim = mul_div_u128(
                compounded.quote_side.reserves.live_reserve as u128,
                compounded.base_hlp_vault.srlp_shares as u128,
                supply,
            )
            .unwrap();
            let quote_hlp_base_claim = mul_div_u128(
                compounded.base_side.reserves.live_reserve as u128,
                compounded.quote_hlp_vault.srlp_shares as u128,
                supply,
            )
            .unwrap();
            let base_hlp_quote_debt = Debt::shares_to_debt(
                compounded.base_hlp_vault.debt_shares,
                compounded.debt.quote_borrow_index_nad,
            )
            .unwrap();
            let quote_hlp_base_debt = Debt::shares_to_debt(
                compounded.quote_hlp_vault.debt_shares,
                compounded.debt.base_borrow_index_nad,
            )
            .unwrap();
            assert!(base_hlp_quote_claim.abs_diff(base_hlp_quote_debt) <= 1);
            assert!(quote_hlp_base_claim.abs_diff(quote_hlp_base_debt) <= 1);
        }
    }
}

#[test]
fn compounded_swap_observes_final_reserves_for_volatility_and_next_slot_ema() {
    use crate::math::{ema_decay_nad, price_ema};
    use crate::transitions::amm::volatility_after_success_nad;

    for parameters in [
        ConcentratedCurveParameters::cpmm(),
        ConcentratedCurveParameters {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
        },
    ] {
        for fee_mode in [
            crate::state::SWAP_FEE_COLLECT_INPUT_ASSET,
            crate::state::SWAP_FEE_COLLECT_QUOTE_ONLY,
        ] {
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let mut market = preview_test_market(0, 0);
                market.config.swap_fee_bps = 1_000;
                market.config.volatility_fee_share_cap_bps = 2_000;
                market.config.amm = AmmConfig {
                    swap_fee_collect_mode: fee_mode,
                    compounding_fee_bps: 10_000,
                    center_ema_half_life_ms: MIN_HALF_LIFE_MS,
                    volatility_half_life_ms: MIN_HALF_LIFE_MS,
                    volatility_shock_cap_nad: NAD,
                    volatility_cap_nad: NAD,
                    volatility_fee_coefficient_nad: NAD,
                    ..AmmConfig::default()
                };
                market.config.amm.set_concentrated_curve_parameters(parameters).unwrap();
                *market.amm = crate::state::AmmState::default();
                market.prepare_amm_for_swap(1).unwrap();
                let ema_before = (market.amm.price_ema_e18, market.amm.price_ema_remainder_nad);
                let request = SwapRequest {
                    current_slot: 1,
                    current_unix_timestamp: 0,
                    asset_in,
                    reserve_credit: 100_000,
                    protocol_fee_bps: 0,
                };
                let mut prepared = request.prepare(&mut market).unwrap();
                let quote = prepared.quote;
                assert_ne!(quote.end_price_e18, quote.reserve_end_price_e18);
                let expected_volatility = volatility_after_success_nad(
                    quote.decayed_volatility_nad,
                    quote.start_price_e18,
                    quote.reserve_end_price_e18,
                    NAD,
                    NAD,
                )
                .unwrap();
                prepared
                    .finalize_state(&mut market, 1, 0, crate::state::ProtocolAuctionSplit::default())
                    .unwrap();
                assert_eq!(market.amm.last_trade_price_e18, quote.reserve_end_price_e18);
                assert_eq!(market.amm.volatility_accumulator_nad, expected_volatility);
                assert_eq!(quote.post_success_volatility_nad, expected_volatility);
                assert_eq!(market.risk.cached_spot_base_price_e18, quote.reserve_end_price_e18);
                assert_eq!((market.amm.price_ema_e18, market.amm.price_ema_remainder_nad), ema_before);

                let next_slot = 1 + MIN_HALF_LIFE_MS / crate::constants::TARGET_MS_PER_SLOT;
                let alpha = ema_decay_nad(1, next_slot, MIN_HALF_LIFE_MS);
                let expected_ema = price_ema(ema_before, quote.reserve_end_price_e18, alpha);
                let expected_decay = market.amm.decayed_volatility(&market.config.amm, next_slot).unwrap();
                let next = SwapRequest {
                    current_slot: next_slot,
                    ..request
                }
                .prepare(&mut market)
                .unwrap();
                assert_eq!((market.amm.price_ema_e18, market.amm.price_ema_remainder_nad), expected_ema);
                assert_eq!(next.quote.decayed_volatility_nad, expected_decay);
                assert!(next.quote.fee.volatility_surcharge_debit > 0);
            }
        }
    }
}

#[test]
fn concentrated_swap_preserves_preexisting_fee_and_hlp_yield_state() {
    let mut market = active_concentrated_preview_market();
    let protocol_split = crate::state::ProtocolAuctionSplit {
        fee_auction_bps: 6_000,
        buyback_auction_bps: 4_000,
    };
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let eligible_srlp_supply = market.side(asset).shares.srlp_supply;
        let side = market.side_mut(asset);
        side.record_claimable_swap_fees(137, 41, 2_500, protocol_split, eligible_srlp_supply)
            .unwrap();
        side.record_interest_credit(113, 2_500, protocol_split, 0).unwrap();
    }
    market.checkpoint_hlp_yield_from_srlp(MarketAsset::Base).unwrap();
    market.checkpoint_hlp_yield_from_srlp(MarketAsset::Quote).unwrap();

    let seeded_base_swap_index = market.base_side.fees.swap_fee_growth_index_q64;
    let seeded_quote_interest_index = market.quote_side.fees.interest_growth_index_q64;
    let seeded_base_hlp_swap_checkpoint = market.base_hlp_vault.base_swap_fee_checkpoint_q64;
    let seeded_quote_hlp_swap_checkpoint = market.quote_hlp_vault.quote_swap_fee_checkpoint_q64;
    assert!(seeded_base_swap_index > 0);
    assert!(seeded_quote_interest_index > 0);
    assert!(seeded_base_hlp_swap_checkpoint > 0);
    assert!(seeded_quote_hlp_swap_checkpoint > 0);

    for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: 350_000,
            protocol_fee_bps: 2_500,
        };
        let mut terminal_market = market.clone();
        let mut terminal = request.prepare(&mut terminal_market).unwrap();
        let mut replay_market = market.clone();
        let mut replay = request.prepare(&mut replay_market).unwrap();

        let terminal_receipt = terminal
            .finalize_state(&mut terminal_market, request.current_slot, 2_500, protocol_split)
            .unwrap();
        let replay_receipt = replay
            .finalize_state(&mut replay_market, request.current_slot, 2_500, protocol_split)
            .unwrap();

        assert_eq!(terminal_receipt, replay_receipt, "receipt mismatch for {asset_in:?}");
        assert_eq!(
            terminal_market.try_to_vec().unwrap(),
            replay_market.try_to_vec().unwrap(),
            "deterministic market mismatch for {asset_in:?}"
        );
        assert!(terminal_market.base_side.fees.swap_fee_growth_index_q64 >= seeded_base_swap_index);
        assert!(terminal_market.quote_side.fees.interest_growth_index_q64 >= seeded_quote_interest_index);
        assert!(terminal_market.base_hlp_vault.base_swap_fee_checkpoint_q64 >= seeded_base_hlp_swap_checkpoint);
        assert!(terminal_market.quote_hlp_vault.quote_swap_fee_checkpoint_q64 >= seeded_quote_hlp_swap_checkpoint);
    }
}

#[test]
fn preview_and_spot_share_the_exact_post_quote_state_lifecycle() {
    let mut market = preview_test_market(0, 0);
    market.quote_side.reserves.live_reserve = 2_000_000;
    market.quote_side.reserves.cash_reserve = 2_000_000;
    market.base_side.shares.srlp_supply = 1_000_000;
    market.quote_side.shares.srlp_supply = 1_000_000;
    market.config.swap_fee_bps = 30;
    market.config.target_hlp_leverage_bps = 20_000;
    market.config.settlement_divergence_bps = 10_000;
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    market.deposit_hlp_backing(MarketAsset::Base, 100_000).unwrap();
    market.deposit_hlp_backing(MarketAsset::Quote, 200_000).unwrap();
    market.config.divergence_fee_share_cap_bps = 2_000;
    market.config.amm.divergence_fee_coefficient_nad = 10 * NAD;
    market.checkpoint_amm_neutral_inventory_raw(1, None).unwrap();
    let request = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 350_000,
        protocol_fee_bps: 2_500,
    };
    let protocol_split = crate::state::ProtocolAuctionSplit {
        fee_auction_bps: 6_000,
        buyback_auction_bps: 4_000,
    };

    let mut preview_market = market.clone();
    let mut preview = request.prepare(&mut preview_market).unwrap();
    let mut execution_market = market;
    let mut execution = request.prepare(&mut execution_market).unwrap();
    assert_prepared_swaps_equal(&preview, &execution);

    let preview_finalized = preview
        .finalize_state(&mut preview_market, request.current_slot, 2_500, protocol_split)
        .unwrap();
    let execution_finalized = execution
        .finalize_state(&mut execution_market, request.current_slot, 2_500, protocol_split)
        .unwrap();

    assert_eq!(preview_finalized, execution_finalized);
    assert_eq!(preview_market.amm, execution_market.amm);
    assert_eq!(preview_market.risk, execution_market.risk);
    assert_eq!(
        preview_market.base_hlp_vault.try_to_vec().unwrap(),
        execution_market.base_hlp_vault.try_to_vec().unwrap()
    );
    assert_eq!(
        preview_market.quote_hlp_vault.try_to_vec().unwrap(),
        execution_market.quote_hlp_vault.try_to_vec().unwrap()
    );
    assert_eq!(
        preview_market.try_to_vec().unwrap(),
        execution_market.try_to_vec().unwrap()
    );
    assert!(preview_market.amm.concentrated_curve_cache.tail_liquidity > 0);
    assert!(preview_market.amm.curve_depth_per_share_nad > 0);
    assert!(preview_market.risk.observed_curve_depth_nad > 0);

    // Retention is armed by a concentrated trade while a center move is
    // pending, then the following quote commits the surcharge as protected
    // principal through the same path.
    let mut retained_market = preview_test_market(0, 0);
    retained_market.quote_side.reserves.live_reserve = 2_000_000;
    retained_market.quote_side.reserves.cash_reserve = 2_000_000;
    retained_market.base_side.shares.srlp_supply = 1_000_000;
    retained_market.quote_side.shares.srlp_supply = 1_000_000;
    retained_market.config.swap_fee_bps = 0;
    retained_market.config.divergence_fee_share_cap_bps = 5_000;
    retained_market.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        adjustment_step_nad: NAD / 100,
        divergence_fee_coefficient_nad: 10 * NAD,
        ..AmmConfig::default()
    };
    *retained_market.amm = crate::state::AmmState::default();
    retained_market.prepare_amm_for_swap(1).unwrap();
    // The EMA is far below the center and the first trade sells base, moving
    // spot toward it, so a move is wanted; none can be applied in the
    // initialization slot, which keeps the target stale.
    retained_market.amm.price_ema_e18 = retained_market.amm.center_price_e18 / 2;
    let mut first = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 50_000,
        protocol_fee_bps: 2_500,
    }
    .prepare(&mut retained_market)
    .unwrap();
    first
        .finalize_state(&mut retained_market, 1, 2_500, protocol_split)
        .unwrap();
    assert!(retained_market.amm.retain_dynamic_surcharge);

    let retained_request = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 10_000,
        protocol_fee_bps: 2_500,
    };
    let mut retained_preview_market = retained_market.clone();
    let mut retained_preview = retained_request.prepare(&mut retained_preview_market).unwrap();
    let mut retained_execution_market = retained_market;
    let mut retained_execution = retained_request.prepare(&mut retained_execution_market).unwrap();
    assert_prepared_swaps_equal(&retained_preview, &retained_execution);
    assert!(retained_preview.quote.fee.retained_surcharge > 0);
    let protected_before = retained_preview_market.base_side.reserves.protected_recenter_reserve;
    let curve_before = retained_preview_market.amm.concentrated_curve_cache;
    let depth_before = retained_preview_market.amm.curve_depth_per_share_nad;
    let retained_preview_finalized = retained_preview
        .finalize_state(&mut retained_preview_market, 1, 2_500, protocol_split)
        .unwrap();
    let retained_execution_finalized = retained_execution
        .finalize_state(&mut retained_execution_market, 1, 2_500, protocol_split)
        .unwrap();
    assert_eq!(retained_preview_finalized, retained_execution_finalized);
    assert_eq!(retained_preview_market.amm, retained_execution_market.amm);
    assert_eq!(retained_preview_market.risk, retained_execution_market.risk);
    assert_eq!(
        retained_preview_market.try_to_vec().unwrap(),
        retained_execution_market.try_to_vec().unwrap()
    );
    // Retained atoms are physically funded after the endpoint but remain
    // outside executable reserves, srLP NAV, and withdrawal claims. The current
    // quote never moves or rebuilds its own curve.
    assert!(retained_preview_market.amm.retention_target_stale);
    assert_eq!(retained_preview_market.amm.concentrated_curve_cache, curve_before);
    assert_eq!(retained_preview_market.amm.curve_depth_per_share_nad, depth_before);
    assert_eq!(
        retained_preview_market.base_side.reserves.protected_recenter_reserve,
        protected_before + retained_preview.quote.fee.retained_surcharge
    );
    assert_eq!(
        retained_preview_market.quote_side.reserves.protected_recenter_reserve,
        0
    );

    let protected_after = retained_preview_market.base_side.reserves.protected_recenter_reserve;
    let live_before_withdraw = retained_preview_market.base_side.reserves.live_reserve;
    let supply_before_withdraw = retained_preview_market.base_side.shares.srlp_supply;
    let burn = 1_000;
    let withdrawal = retained_preview_market.remove_liquidity(burn).unwrap();
    assert_eq!(
        retained_preview_market.base_side.reserves.protected_recenter_reserve,
        protected_after
    );
    assert_eq!(
        withdrawal.base_amount_out,
        (live_before_withdraw as u128 * burn as u128 / supply_before_withdraw as u128) as u64
    );
    assert!(withdrawal.base_amount_out < protected_after.saturating_add(withdrawal.base_amount_out));
}

/// A collateral withdrawal is limited by the position's own liquidation CF
/// alone, by design: market health does not gate it, so it may lower market
/// health. The capacity preview reports the same limit execution enforces.
#[test]
fn a_withdrawal_is_limited_by_the_position_alone() {
    /// Largest withdrawal the position's own health admits.
    fn own_limit(market: &Market, position: &BorrowPosition) -> u64 {
        let collateral = position.collateral(MarketAsset::Base);
        let (mut low, mut high) = (0_u64, collateral);
        while low < high {
            let mid = low + (high - low) / 2 + 1;
            let projection = market
                .position_withdrawal_projection(
                    position,
                    MarketAsset::Base,
                    collateral - mid,
                    LeverageCollateralFee::default(),
                )
                .unwrap();
            if projection.max_debt as u128 >= projection.position_debt {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low
    }

    let mut market = preview_test_market(0, 0);
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 300_000).unwrap();
    market.borrow(&mut position, MarketAsset::Quote, 60_000, 0, 0).unwrap();
    let slot = 1;
    market.refresh_risk_at_slot(slot).unwrap();
    let health_before = market.market_health().unwrap().quote_debt_health_bps;
    let limit = own_limit(&market, &position);
    let preview = market
        .position_capacity_quote(&position, MarketAsset::Base, Some(0), false, slot, LeverageCollateralFee::default())
        .unwrap()
        .max_withdraw_amount
        .unwrap();
    assert_eq!(preview, limit);
    let mut withdrawn = market.clone();
    withdrawn
        .withdraw_collateral(&mut position.clone(), MarketAsset::Base, limit, 0)
        .unwrap();
    assert!(withdrawn.market_health().unwrap().quote_debt_health_bps < health_before);
    assert!(market
        .clone()
        .withdraw_collateral(&mut position.clone(), MarketAsset::Base, limit + 1, 0)
        .is_err());
}


const R2_UNIT: u64 = 1_000_000;

/// A 1M/1M CPMM market at 6 decimals with one-minute EMAs and the default
/// 150% contribution cap.
fn r2_contribution_market() -> Market {
    let mut market = Market::current_layout();
    market.base_side.asset_decimals = 6;
    market.quote_side.asset_decimals = 6;
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.add_liquidity(1_000_000 * R2_UNIT, 1_000_000 * R2_UNIT).unwrap();
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    market.config.global_health_contribution_cap_bps = 15_000;
    market.config.ema_half_life_ms = 60_000;
    market.config.directional_ema_half_life_ms = 60_000;
    market.config.curve_depth_ema_half_life_ms = 60_000;
    *market.amm = crate::state::AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    market.risk.base_price_ema_e18 = PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE;
    market.observe_current_risk(1).unwrap();
    market
}

fn r2_swap(market: &mut Market, asset_in: MarketAsset, reserve_credit: u64, slot: u64) {
    let mut prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit,
        protocol_fee_bps: 0,
    }
    .prepare(market)
    .unwrap();
    prepared
        .finalize_state(market, slot, 0, crate::state::ProtocolAuctionSplit::default())
        .unwrap();
}

/// Largest base withdrawal `withdraw_collateral` accepts.
fn r2_max_withdraw(market: &Market, position: &BorrowPosition) -> u64 {
    let (mut low, mut high) = (0_u64, position.collateral(MarketAsset::Base));
    while low < high {
        let mid = low + (high - low) / 2 + 1;
        if market
            .clone()
            .withdraw_collateral(&mut position.clone(), MarketAsset::Base, mid, 0)
            .is_ok()
        {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

/// After the collateral appreciated, the read-time
/// contribution cap priced at the directional EMA, so a same-slot sale raised
/// the counted collateral and the market health new borrowers' terms are
/// priced on.
/// The cap now reads the symmetric EMA, which a same-slot sale cannot move.
#[test]
fn a_same_slot_push_does_not_move_the_contribution_cap() {
    let mut market = r2_contribution_market();
    let mut passive = BorrowPosition::default();
    passive.clear_liquidation_auction();
    market.deposit_collateral(&mut passive, MarketAsset::Base, 400_000 * R2_UNIT).unwrap();
    market.borrow(&mut passive, MarketAsset::Quote, 40_000 * R2_UNIT, 0, 1).unwrap();
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 100_000 * R2_UNIT).unwrap();
    market.side_mut(MarketAsset::Quote).daily_borrow_bucket = Default::default();
    market.borrow(&mut position, MarketAsset::Quote, 20_000 * R2_UNIT, 0, 1).unwrap();
    // Base appreciates about 25% and the EMAs follow over an hour.
    r2_swap(&mut market, MarketAsset::Quote, 118_000 * R2_UNIT, 2);
    market.update_at_slot(2).unwrap();
    let slot = 2 + 60 * (60_000 / crate::constants::TARGET_MS_PER_SLOT);
    market.update_at_slot(slot).unwrap();
    // Hold the shadow curve fixed so only the cap's price read can move health.
    let total = market.total_fixed_debt_nad(MarketAsset::Quote).unwrap();
    let aggregate = market.debt.global_health_contribution(MarketAsset::Quote);
    let (collateral_reserve, debt_reserve) = market
        .pessimistic_virtual_reserves_nad(MarketAsset::Base, &market.risk, true)
        .unwrap();
    let health_at = |at: &Market| {
        market
            .global_side_health_with_virtual_reserves(
                MarketAsset::Quote,
                total,
                total,
                aggregate,
                &at.risk,
                collateral_reserve,
                debt_reserve,
            )
            .unwrap()
            .health_bps
    };
    let honest = health_at(&market);
    for push in [10_000, 20_000, 40_000] {
        let mut pushed = market.clone();
        r2_swap(&mut pushed, MarketAsset::Base, push * R2_UNIT, slot);
        pushed.update_at_slot(slot).unwrap();
        assert!(pushed.risk.directional_base_price_ema_e18 < market.risk.directional_base_price_ema_e18);
        assert!(health_at(&pushed) <= honest, "push {push}");
    }
}

/// A third party's one-atom donation in a slot where it
/// had pushed the price down re-recorded an under-cap position at the
/// directional price. After the push was reversed the recorded value stayed
/// low, so market health stayed low (116.88% against 128.86%) and crowded
/// honest borrowers' terms. The value is now recorded at the symmetric EMA,
/// which a same-slot sale cannot move.
#[test]
fn a_donation_at_a_pushed_price_does_not_lower_market_health() {
    let mut market = r2_contribution_market();
    // Under its cap: 75k collateral against 1.5 x 55k debt.
    let mut victim = BorrowPosition::default();
    victim.clear_liquidation_auction();
    market.deposit_collateral(&mut victim, MarketAsset::Base, 75_000 * R2_UNIT).unwrap();
    market.borrow(&mut victim, MarketAsset::Quote, 55_000 * R2_UNIT, 0, 1).unwrap();
    let mut borrower = BorrowPosition::default();
    borrower.clear_liquidation_auction();
    market.deposit_collateral(&mut borrower, MarketAsset::Base, 200_000 * R2_UNIT).unwrap();
    market.side_mut(MarketAsset::Quote).daily_borrow_bucket = Default::default();
    market.borrow(&mut borrower, MarketAsset::Quote, 40_000 * R2_UNIT, 0, 1).unwrap();
    market.update_at_slot(1_000).unwrap();
    let recorded = market.debt.global_health_base_value_for_quote_debt_nad;

    // One slot: sell base, donate one atom to the victim, buy the base back.
    let slot = 1_001;
    let mut attacked = market.clone();
    attacked.update_at_slot(slot).unwrap();
    let base_before = attacked.curve_reserve(MarketAsset::Base).unwrap();
    r2_swap(&mut attacked, MarketAsset::Base, 50_000 * R2_UNIT, slot);
    attacked.update_at_slot(slot).unwrap();
    assert!(attacked.risk.directional_base_price_ema_e18 < attacked.risk.base_price_ema_e18);
    attacked.deposit_collateral(&mut victim, MarketAsset::Base, 1).unwrap();
    assert!(attacked.debt.global_health_base_value_for_quote_debt_nad >= recorded);
    let (mut low, mut high) = (0_u64, 200_000 * R2_UNIT);
    while low < high {
        let mid = low + (high - low) / 2 + 1;
        let mut trial = attacked.clone();
        r2_swap(&mut trial, MarketAsset::Quote, mid, slot);
        if trial.curve_reserve(MarketAsset::Base).unwrap() >= base_before {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    r2_swap(&mut attacked, MarketAsset::Quote, low, slot);

    // Later, with the prices back, the market reads as if nothing happened.
    let later = slot + 3_000;
    attacked.update_at_slot(later).unwrap();
    let mut control = market.clone();
    control.update_at_slot(later).unwrap();
    let attacked_health = attacked.market_health().unwrap().quote_debt_health_bps;
    let control_health = control.market_health().unwrap().quote_debt_health_bps;
    // The buy-back restores the reserves to the atom, not the last basis point.
    assert!(attacked_health + 1 >= control_health, "{attacked_health} < {control_health}");
    let mut newcomer = BorrowPosition::default();
    newcomer.clear_liquidation_auction();
    attacked.deposit_collateral(&mut newcomer, MarketAsset::Base, 10_000 * R2_UNIT).unwrap();
    attacked
        .borrow(&mut newcomer, MarketAsset::Quote, 1_000 * R2_UNIT, 0, later)
        .unwrap();
}

/// The dynamic surcharge funds the recenter bucket only while the controller
/// has a center move pending. With no move pending it is LP fee income.
#[test]
fn dynamic_surcharge_is_retained_only_while_a_recenter_is_pending() {
    // Returns the fee and whether the target was stale when quoted.
    fn swap(market: &mut Market, asset_in: MarketAsset, reserve_credit: u64, slot: u64) -> (SwapFeeBreakdown, bool) {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit,
            protocol_fee_bps: 0,
        }
        .prepare(market)
        .unwrap();
        let stale = market.amm.retention_target_stale;
        assert_eq!(
            market.amm.retain_dynamic_surcharge,
            stale || market.amm.deferred_controller_target.is_active()
        );
        let fee = prepared.quote.fee;
        prepared
            .finalize_state(market, slot, 0, crate::state::ProtocolAuctionSplit::default())
            .unwrap();
        (fee, stale)
    }

    let mut market = preview_test_market(0, 0);
    market.quote_side.reserves.live_reserve = 2_000_000;
    market.quote_side.reserves.cash_reserve = 2_000_000;
    market.config.swap_fee_bps = 0;
    market.config.divergence_fee_share_cap_bps = 5_000;
    market.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        adjustment_step_nad: NAD / 100,
        divergence_fee_coefficient_nad: 10 * NAD,
        ..AmmConfig::default()
    };
    *market.amm = crate::state::AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    let center = market.amm.center_price_e18;

    // Two-way flow that keeps the EMA within one step of the center: every
    // surcharge is distributed and the bucket stays empty.
    let (mut slot, mut surcharged) = (1_u64, 0_u64);
    for i in 0..200_u64 {
        slot += if i < 100 { 1 } else { 150 };
        for (asset_in, amount) in [(MarketAsset::Base, 20_000), (MarketAsset::Quote, 40_000)] {
            let (fee, stale) = swap(&mut market, asset_in, amount, slot);
            if fee.dynamic_surcharge_debit > 0 {
                surcharged += 1;
            }
            assert!(!stale && !market.amm.deferred_controller_target.is_active());
            assert_eq!(fee.retained_surcharge, 0, "swap {i} {asset_in:?}");
            assert_eq!(fee.distributed_surcharge_debit, fee.dynamic_surcharge_debit);
        }
    }
    assert!(surcharged >= 300, "only {surcharged} surcharged swaps");
    assert_eq!(market.amm.center_price_e18, center);
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, 0);

    // The price moves 4% above the center and the EMA follows it. Moving the
    // center toward the EMA lowers srLP curve depth per share and the empty
    // bucket cannot fund that, so the controller defers the move and the
    // surcharge is retained to fund it.
    slot += 1;
    swap(&mut market, MarketAsset::Quote, 100_000, slot);
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert!(spot > center + center / 25);
    market.amm.price_ema_e18 = spot;
    market.amm.last_trade_price_e18 = spot;
    slot += 1;
    let (fee, stale) = swap(&mut market, MarketAsset::Quote, 10_000, slot);
    assert!(!stale);
    assert!(market.amm.deferred_controller_target.is_active());
    assert!(market.amm.retention_required_nad > 0);
    assert!(fee.dynamic_surcharge_debit > 0);
    assert_eq!(fee.retained_surcharge, fee.dynamic_surcharge_debit);
    assert_eq!(fee.distributed_surcharge_debit, 0);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, fee.retained_surcharge);
    assert_eq!(market.amm.center_price_e18, center);

    // Next slot the bucket funds the move: it is deployed and the center
    // steps toward the EMA. The EMA is still more than a step away, so the
    // surcharge keeps funding a fresh bucket for the following step.
    slot += 1;
    let (fee, stale) = swap(&mut market, MarketAsset::Quote, 10_000, slot);
    assert!(stale);
    let moved_center = market.amm.center_price_e18;
    assert!(moved_center > center);
    assert_eq!(market.amm.last_adjustment_slot, slot);
    assert!(fee.dynamic_surcharge_debit > 0);
    assert_eq!(fee.retained_surcharge, fee.dynamic_surcharge_debit);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, fee.retained_surcharge);
    let retained = fee.retained_surcharge;

    // The EMA settles within one step of the center: no move is pending and
    // the surcharge is distributed again. The last retained atoms stay in the
    // bucket until a later recenter deploys them.
    market.amm.price_ema_e18 = moved_center;
    market.amm.last_trade_price_e18 = moved_center;
    slot += 1;
    let (fee, stale) = swap(&mut market, MarketAsset::Quote, 10_000, slot);
    assert!(!stale);
    assert!(!market.amm.deferred_controller_target.is_active());
    assert_eq!(market.amm.retention_required_nad, 0);
    assert!(fee.dynamic_surcharge_debit > 0);
    assert_eq!(fee.retained_surcharge, 0);
    assert_eq!(fee.distributed_surcharge_debit, fee.dynamic_surcharge_debit);
    assert_eq!(market.amm.center_price_e18, moved_center);
    assert_eq!(market.quote_side.reserves.protected_recenter_reserve, retained);
    assert_eq!(market.base_side.reserves.protected_recenter_reserve, 0);
}

proptest! {
    #[test]
    fn dynamic_health_acceptance_is_monotonic(
        existing_debt in 0_u64..100_000,
        existing_contribution_bps in 13_000_u64..=15_000,
        collateral_amount in 1_u64..500_000,
        lower_candidate in 0_u64..300_000,
        candidate_delta in 0_u64..300_000,
    ) {
        let aggregate_contribution = existing_debt
            .saturating_mul(existing_contribution_bps)
            / BPS_DENOMINATOR as u64;
        let market = preview_test_market(existing_debt, aggregate_contribution);
        let context = NewPositionPreviewContext::new(
            &market,
            MarketAsset::Base,
            collateral_amount,
            &market.risk,
        )
        .unwrap();
        let higher_candidate = lower_candidate.saturating_add(candidate_delta);
        let lower_accepted = context.is_accepted(lower_candidate).unwrap();
        let higher_accepted = context.is_accepted(higher_candidate).unwrap();

        let (cached_terms, cached_contribution, _) = context.terms(lower_candidate).unwrap();
        let projected_debt_nad = market.normalize_amount(lower_candidate as u128, 0).unwrap();
        let existing_debt_nad = market.normalize_amount(existing_debt as u128, 0).unwrap();
        let projected_aggregate = market
            .debt
            .global_health_contribution(MarketAsset::Base)
            .replacing(HealthContribution::default(), cached_contribution)
            .unwrap();
        let full_terms = market
            .dynamic_borrow_terms(
                MarketAsset::Base,
                collateral_amount,
                existing_debt_nad,
                existing_debt_nad + projected_debt_nad,
                projected_aggregate,
                &market.risk,
                None,
            )
            .unwrap();

        prop_assert!(!higher_accepted || lower_accepted);
        prop_assert_eq!(cached_terms, full_terms);

        let upper_bound = 600_000;
        let maximum = max_new_position_debt_by_dynamic_health(&context, upper_bound).unwrap();
        if maximum > 0 {
            prop_assert!(context.is_accepted(maximum).unwrap());
        }
        if maximum < upper_bound {
            prop_assert!(!context.is_accepted(maximum + 1).unwrap());
        }
    }
}

fn existing_position_capacity_fixture(debt_asset: MarketAsset) -> (Market, BorrowPosition) {
    let mut market = preview_test_market(0, 0);
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    // Fractional indices exercise share rounding in both new and existing draws.
    market.debt.base_borrow_index_nad = 1_234_567_890;
    market.debt.quote_borrow_index_nad = 1_345_678_901;
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, debt_asset.opposite(), 50_000).unwrap();
    market.borrow(&mut position, debt_asset, 10_000, 0, 0).unwrap();
    (market, position)
}

/// `max_repay_amount` is the repayment the flash liquidation
/// executes now, not the legacy restore-to-floor rule. Debt grows from
/// healthy through partial-only to full-close states; at every step the
/// preview reports the full close's repayment when one is allowed, the
/// close-factor partial's otherwise, and zero only when the position cannot
/// be liquidated.
#[test]
fn position_preview_repayment_cap_is_the_executable_flash_liquidation() {
    use crate::transitions::flash_liquidation::LiquidationPositionRef;
    let fee = LeverageCollateralFee::default();
    let (mut healthy, mut partials, mut fulls) = (0, 0, 0);
    for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
        let (mut market, position) = existing_position_capacity_fixture(debt_asset);
        let index = market.debt.borrow_index(debt_asset);
        for growth_pct in (100..=600_u128).step_by(2) {
            let grown = index * growth_pct / 100;
            match debt_asset {
                MarketAsset::Base => market.debt.base_borrow_index_nad = grown,
                MarketAsset::Quote => market.debt.quote_borrow_index_nad = grown,
            }
            let p = LiquidationPositionRef::Borrow(&position);
            let quote = |full| market.quote_flash_liquidation(&p, debt_asset, u64::MAX, full, fee, fee, fee);
            let expected = match (quote(true), quote(false)) {
                (Ok(full), _) => {
                    fulls += 1;
                    full.repayment
                }
                (Err(_), Ok(partial)) => {
                    // The close factor caps the partial at half the shares.
                    assert_eq!(
                        partial.debt_shares_to_burn,
                        crate::state::liquidation_close_factor_cap(p.shares(debt_asset))
                    );
                    partials += 1;
                    partial.repayment
                }
                (Err(_), Err(_)) => {
                    healthy += 1;
                    0
                }
            };
            let preview = preview_position_debt_side(&market, &position, debt_asset, fee, fee).unwrap();
            let case = format!("{debt_asset:?} at {growth_pct}% of the index");
            assert_eq!(preview.max_repay_amount, expected, "{case}");
            // A liquidatable position always has an executable repayment.
            assert_eq!(preview.is_liquidatable, expected > 0, "{case}");
        }
    }
    assert!(healthy > 0 && partials > 0 && fulls > 0, "{healthy} {partials} {fulls}");
}

#[test]
fn mutable_transfer_fee_reduces_existing_borrow_capacity_and_withdrawal_room() {
    let (market, position) = existing_position_capacity_fixture(MarketAsset::Base);
    let gross_borrow = market.position_capacity_quote(&position, MarketAsset::Quote, None, true, 0, LeverageCollateralFee::default()).unwrap();
    let gross_withdraw = market.position_capacity_quote(&position, MarketAsset::Quote, Some(0), false, 0, LeverageCollateralFee::default()).unwrap();
    let fee = LeverageCollateralFee::new(Some(TransferFee {
        epoch: 0_u64.into(),
        maximum_fee: u64::MAX.into(),
        transfer_fee_basis_points: 5_000_u16.into(),
    }));
    let net_borrow = market.position_capacity_quote(&position, MarketAsset::Quote, None, true, 0, fee).unwrap();
    let net_withdraw = market.position_capacity_quote(&position, MarketAsset::Quote, Some(0), false, 0, fee).unwrap();
    assert!(net_borrow.max_borrow_amount.unwrap() < gross_borrow.max_borrow_amount.unwrap());
    assert!(net_withdraw.max_withdraw_amount.unwrap() < gross_withdraw.max_withdraw_amount.unwrap());
    assert!(net_borrow.collateral_value_nad < gross_borrow.collateral_value_nad);
    let confiscatory_fee = LeverageCollateralFee::new(Some(TransferFee {
        epoch: 0_u64.into(),
        maximum_fee: u64::MAX.into(),
        transfer_fee_basis_points: 10_000_u16.into(),
    }));
    let zero_credit = market
        .position_capacity_quote(&position, MarketAsset::Quote, None, true, 0, confiscatory_fee)
        .unwrap();
    assert_eq!(zero_credit.max_borrow_amount, Some(0));
    assert_eq!(zero_credit.collateral_value_nad, 0);
}

#[test]
fn zero_exit_credit_quotes_no_new_borrow_capacity() {
    let market = preview_test_market(0, 0);
    let quote = market.borrow_capacity_quote(MarketAsset::Quote, 0, LeverageCollateralFee::default(), Some(1), 0).unwrap();
    assert_eq!(quote.max_debt, 0);
    assert_eq!(quote.collateral_value_nad, 0);
}

#[test]
fn existing_position_capacity_matches_actual_draw_and_withdrawal_boundaries() {
    for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
        let (market, position) = existing_position_capacity_fixture(debt_asset);
        let collateral_asset = debt_asset.opposite();
        let quote = market.position_capacity_quote(&position, collateral_asset, None, true, 0, LeverageCollateralFee::default()).unwrap();
        assert!(quote.max_borrow_amount.unwrap() > 0);
        let max_withdraw = market.position_capacity_quote(&position, collateral_asset, Some(0), false, 0, LeverageCollateralFee::default())
            .unwrap().max_withdraw_amount.unwrap();
        assert!(quote.max_withdraw_amount.is_none());
        assert!(max_withdraw > 0);
        assert!(quote.borrow_allowed);
        let mut actual_market = market.clone();
        let mut actual_position = position.clone();
        actual_market.borrow(&mut actual_position, debt_asset, quote.max_borrow_amount.unwrap(), quote.liquidation_cf_bps, 0).unwrap();
        assert_eq!(actual_position.liquidation_cf_bps(debt_asset), quote.liquidation_cf_bps);
        let actual_debt = match debt_asset {
            MarketAsset::Base => actual_position.fixed_base_debt(&actual_market.debt).unwrap(),
            MarketAsset::Quote => actual_position.fixed_quote_debt(&actual_market.debt).unwrap(),
        };
        assert_eq!(actual_debt, quote.projected_debt_amount);
        assert!(market.clone().borrow(&mut position.clone(), debt_asset, quote.max_borrow_amount.unwrap() + 1, 0, 0).is_err());
        market.clone().withdraw_collateral(&mut position.clone(), collateral_asset, max_withdraw, position.liquidation_cf_bps(debt_asset)).unwrap();
        assert!(market.clone().withdraw_collateral(&mut position.clone(), collateral_asset, max_withdraw + 1, 0).is_err());
        let too_large = market.position_capacity_quote(&position, collateral_asset, Some(quote.max_borrow_amount.unwrap() + 1), true, 0, LeverageCollateralFee::default()).unwrap();
        assert!(!too_large.borrow_allowed);
    }
}

#[test]
fn existing_position_capacity_keeps_cash_and_daily_limits_on_additional_debt() {
    let (mut market, position) = existing_position_capacity_fixture(MarketAsset::Base);
    market.base_side.reserves.cash_reserve = 100;
    let quote = market.position_capacity_quote(&position, MarketAsset::Quote, None, true, 0, LeverageCollateralFee::default()).unwrap();
    assert!(quote.existing_debt > 100);
    assert!(quote.max_borrow_amount.unwrap() <= 100);
    market.base_side.reserves.cash_reserve=100_000;
    market.base_side.reserves.live_reserve=u128::from(100_000 + Debt::shares_to_debt(market.debt.fixed_base_shares,market.debt.base_borrow_index_nad).unwrap() as u64);
    let daily_limit = market.daily_limit_for_side(MarketAsset::Base, market.config.max_daily_borrow_bps).unwrap();
    let remaining = market.base_side.daily_borrow_bucket.remaining(daily_limit, 0).unwrap();
    market.base_side.daily_borrow_bucket.record_borrow(remaining - 7, daily_limit, 0).unwrap();
    let quote = market.position_capacity_quote(&position, MarketAsset::Quote, None, true, 0, LeverageCollateralFee::default()).unwrap();
    assert_eq!(quote.max_borrow_amount.unwrap(), 7);
    market.borrow(&mut position.clone(), MarketAsset::Base, 7, 0, 0).unwrap();
}

#[test]
fn collateral_only_preview_preserves_issued_terms_and_reconciles_contributions() {
    let (mut market, mut position) = existing_position_capacity_fixture(MarketAsset::Quote);
    let stored_cf = position.liquidation_cf_bps(MarketAsset::Quote);
    let before = market.position_capacity_quote(&position, MarketAsset::Base, Some(0), true, 0, LeverageCollateralFee::default()).unwrap();
    market.deposit_collateral(&mut position, MarketAsset::Base, 100_000).unwrap();
    let after = market.position_capacity_quote(&position, MarketAsset::Base, Some(0), true, 0, LeverageCollateralFee::default()).unwrap();
    assert_eq!(after.liquidation_cf_bps, stored_cf);
    assert_eq!(after.projected_debt_amount, before.existing_debt);
    assert!(after.max_borrow_amount.unwrap() > before.max_borrow_amount.unwrap());
    assert_eq!(position.global_health_base_contribution_for_quote_debt, market.debt.global_health_base_contribution_for_quote_debt);
    let max_withdraw = market.position_capacity_quote(&position, MarketAsset::Base, Some(0), false, 0, LeverageCollateralFee::default()).unwrap().max_withdraw_amount.unwrap();
    market.withdraw_collateral(&mut position, MarketAsset::Base, max_withdraw, stored_cf).unwrap();
    let after_withdrawal = market.position_capacity_quote(&position, MarketAsset::Base, Some(0), false, 0, LeverageCollateralFee::default()).unwrap();
    assert!(after_withdrawal.liquidation_cf_bps >= stored_cf);
    assert_eq!(after_withdrawal.max_withdraw_amount, Some(0));
}

/// A market where another borrower's 150,000 quote debt crowds the curve, so
/// a position's liquidation CF depends on its own collateral size.
fn crowded_quote_debt_market() -> Market {
    let mut market = preview_test_market(0, 0);
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    let mut other = BorrowPosition::default();
    other.clear_liquidation_auction();
    market.deposit_collateral(&mut other, MarketAsset::Base, 500_000).unwrap();
    market.borrow(&mut other, MarketAsset::Quote, 150_000, 0, 0).unwrap();
    market
}

/// An existing loan cannot keep a CF issued for transient
/// collateral. A withdrawal never raises the stored CF;
/// a borrow against a large transient deposit does, and withdrawing that
/// deposit re-issues the CF of the collateral that remains.
#[test]
fn withdrawal_stores_the_cf_of_the_remaining_collateral() {
    let mut market = crowded_quote_debt_market();
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 100_000).unwrap();
    market.borrow(&mut position, MarketAsset::Quote, 50_000, 0, 0).unwrap();
    let issued = position.liquidation_cf_bps(MarketAsset::Quote);
    assert!(issued < crate::constants::MAX_COLLATERAL_FACTOR_BPS, "{issued}");

    market.deposit_collateral(&mut position, MarketAsset::Base, 10_000_000).unwrap();
    market.withdraw_collateral(&mut position, MarketAsset::Base, 1, 0).unwrap();
    assert_eq!(position.liquidation_cf_bps(MarketAsset::Quote), issued);
    market.borrow(&mut position, MarketAsset::Quote, 1, 0, 0).unwrap();
    let transient = position.liquidation_cf_bps(MarketAsset::Quote);
    assert!(transient > issued, "{transient} vs {issued}");

    market
        .withdraw_collateral(&mut position, MarketAsset::Base, 10_000_000 - 1, 0)
        .unwrap();
    assert_eq!(position.base_collateral, 100_000);
    let reissued = position.liquidation_cf_bps(MarketAsset::Quote);
    assert!(reissued.abs_diff(issued) <= 1, "{reissued} vs {issued}");
}

/// An LP exits half the pool and the same depth returns in the same slot, as
/// a flash-funded `add_liquidity` around a borrow would return it. Returns
/// the market after the exit and after the re-entry.
fn exit_then_same_slot_reentry(mut market: Market) -> (Market, Market) {
    market.config.curve_depth_ema_half_life_ms = 3_600_000;
    let slot = 1;
    market.observe_current_risk(slot).unwrap();
    let exit = market.remove_liquidity(market.base_side.shares.srlp_supply / 2).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    let after_exit = market.clone();
    market.add_liquidity(exit.base_amount_out, exit.quote_amount_out).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    assert!(market.risk.observed_curve_depth_nad > after_exit.risk.observed_curve_depth_nad);
    (after_exit, market)
}

fn new_position_borrow_capacity(market: &Market, collateral: u64) -> u64 {
    let mut market = market.clone();
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, collateral).unwrap();
    market
        .position_capacity_quote(&position, MarketAsset::Base, None, true, 0, LeverageCollateralFee::default())
        .unwrap()
        .max_borrow_amount
        .unwrap()
}

/// Depth that left cannot be restored for the
/// length of a transaction to underwrite new debt. Borrow capacity and market
/// health stay where the exit left them, then recover at the depth EMA rate.
#[test]
fn depth_restored_in_the_same_slot_does_not_underwrite_new_debt() {
    let (after_exit, reentered) = exit_then_same_slot_reentry(crowded_quote_debt_market());
    let honest = new_position_borrow_capacity(&after_exit, 300_000);
    assert_eq!(new_position_borrow_capacity(&reentered, 300_000), honest);
    assert_eq!(
        reentered.market_health().unwrap().quote_debt_health_bps,
        after_exit.market_health().unwrap().quote_debt_health_bps
    );

    // Depth that stays is underwriting again after it has been observed for
    // a while.
    let mut later = reentered.clone();
    // Four depth half-lives later.
    later
        .observe_current_risk(1 + crate::constants::MS_PER_DAY / 6 / crate::constants::TARGET_MS_PER_SLOT)
        .unwrap();
    assert!(new_position_borrow_capacity(&later, 300_000) > honest);
}

/// Holding the restored depth for a few minutes does not buy it
/// back. Admission depth recovers with at least a six-hour half-life, even
/// when the depth EMA uses the one-minute minimum.
#[test]
fn admission_depth_recovers_no_faster_than_a_six_hour_half_life() {
    let (after_exit, reentered) = exit_then_same_slot_reentry(crowded_quote_debt_market());
    let restored = reentered.risk.observed_curve_depth_nad;
    let floor = after_exit.risk.admission_curve_depth_nad;
    assert_eq!(reentered.risk.admission_curve_depth_nad, floor);

    let mut held = reentered.clone();
    held.config.curve_depth_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    // Four minutes later: four half-lives of the depth EMA, 1/90 of six hours.
    held
        .observe_current_risk(1 + 4 * 60 * 1_000 / crate::constants::TARGET_MS_PER_SLOT)
        .unwrap();
    let recovered = held.risk.admission_curve_depth_nad - floor;
    let gap = restored - floor;
    // A six-hour half-life recovers 1 - 2^(-1/90), about 0.8%, of the gap.
    // The depth EMA's own half-life would have recovered 15/16 of it.
    assert!(recovered > 0);
    assert!(recovered * 100 < gap, "{recovered} of {gap}");
    // An hour of holding recovers 1 - 2^(-1/6), about 10.9%, where a one-hour
    // floor recovered half.
    let mut hour = reentered.clone();
    hour.config.curve_depth_ema_half_life_ms = crate::constants::MIN_HALF_LIFE_MS;
    hour.observe_current_risk(1 + 60 * 60 * 1_000 / crate::constants::TARGET_MS_PER_SLOT)
        .unwrap();
    let recovered_hour = hour.risk.admission_curve_depth_nad - floor;
    assert!(
        recovered_hour * 100 > gap * 10 && recovered_hour * 100 < gap * 12,
        "{recovered_hour} of {gap}"
    );
    // The borrower who held it is priced on the recovered depth alone, far
    // below what the restored depth would underwrite.
    let mut restored_admission = held.clone();
    restored_admission.risk.admission_curve_depth_nad = restored;
    let held_capacity = new_position_borrow_capacity(&held, 300_000);
    let restored_capacity = new_position_borrow_capacity(&restored_admission, 300_000);
    let exit_capacity = new_position_borrow_capacity(&after_exit, 300_000);
    assert!(held_capacity >= exit_capacity);
    assert!(held_capacity * 20 < restored_capacity, "{held_capacity} of {restored_capacity}");
}

/// Restored depth does not let a borrower take
/// out collateral the depth that remains does not support.
#[test]
fn depth_restored_in_the_same_slot_does_not_free_collateral() {
    let mut market = crowded_quote_debt_market();
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 300_000).unwrap();
    market.borrow(&mut position, MarketAsset::Quote, 60_000, 0, 0).unwrap();
    let (after_exit, reentered) = exit_then_same_slot_reentry(market);
    let withdrawable = |market: &Market| {
        market
            .position_capacity_quote(&position, MarketAsset::Base, Some(0), false, 0, LeverageCollateralFee::default())
            .unwrap()
            .max_withdraw_amount
            .unwrap()
    };
    assert_eq!(withdrawable(&reentered), withdrawable(&after_exit));
}

/// A loan drawn against transient collateral cannot withdraw that
/// collateral once the debt exceeds what the remaining collateral supports.
#[test]
fn transient_collateral_does_not_carry_its_cf_to_a_smaller_position() {
    let mut market = crowded_quote_debt_market();
    // The most a position that only ever held 100,000 of collateral can draw.
    let supported = {
        let mut reference_market = market.clone();
        let mut reference = BorrowPosition::default();
        reference.clear_liquidation_auction();
        reference_market.deposit_collateral(&mut reference, MarketAsset::Base, 100_000).unwrap();
        reference_market
            .position_capacity_quote(&reference, MarketAsset::Base, None, true, 0, LeverageCollateralFee::default())
            .unwrap()
            .max_borrow_amount
            .unwrap()
    };
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 10_100_000).unwrap();
    // Just above what 100,000 of collateral supports, well inside what
    // 10,100,000 does.
    market.borrow(&mut position, MarketAsset::Quote, supported + 1_000, 0, 0).unwrap();

    let err = market
        .clone()
        .withdraw_collateral(&mut position.clone(), MarketAsset::Base, 10_000_000, 0)
        .unwrap_err();
    assert_eq!(err, anchor_lang::prelude::error!(ErrorCode::InsufficientMarketHealth));
}

#[test]
fn debt_free_position_can_withdraw_all_and_zero_draw_remains_zero() {
    let (mut market, _) = existing_position_capacity_fixture(MarketAsset::Quote);
    // Use a separate debt-free account without altering the original aggregate debt.
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 15_000).unwrap();
    let quote = market.position_capacity_quote(&position, MarketAsset::Base, Some(0), false, 0, LeverageCollateralFee::default()).unwrap();
    assert_eq!(quote.max_withdraw_amount, Some(15_000));
    assert_eq!(quote.projected_borrow_amount, 0);
    assert_eq!(quote.existing_debt, 0);
    assert_eq!(quote.liquidation_cf_bps, 0);
    assert_eq!(quote.liquidation_price_e18, 0);
}

#[test]
fn debt_free_withdrawal_capacity_does_not_require_borrow_depth() {
    let mut market = Market::current_layout();
    market.version = crate::constants::MARKET_LAYOUT_VERSION;
    market.base_side.asset_decimals = 0;
    market.quote_side.asset_decimals = 0;
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.risk.base_price_ema_e18 = PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE;
    market.risk.directional_base_price_ema_e18 = PRICE_SCALE;
    market.risk.directional_quote_price_ema_e18 = PRICE_SCALE;
    market.assert_started_at(0).unwrap();

    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 15_000).unwrap();

    let quote = market
        .position_capacity_quote(&position, MarketAsset::Base, Some(0), false, 0, LeverageCollateralFee::default())
        .unwrap();
    assert_eq!(quote.max_withdraw_amount, Some(15_000));
    assert_eq!(quote.projected_borrow_amount, 0);
    assert_eq!(quote.projected_debt_amount, 0);

    let mut executable_market = market;
    executable_market
        .withdraw_collateral(&mut position, MarketAsset::Base, quote.max_withdraw_amount.unwrap(), 0)
        .unwrap();
    assert_eq!(position.base_collateral, 0);
}

proptest! {
    #[test]
    fn existing_position_capacity_matches_transitions_with_external_debt(
        own_collateral in 100_u64..50_000,
        external_collateral in 100_u64..50_000,
        debt_is_base in any::<bool>(),
        borrow_index in 1_000_000_000_u128..8_000_000_000,
    ) {
        let debt_asset = if debt_is_base { MarketAsset::Base } else { MarketAsset::Quote };
        let collateral_asset = debt_asset.opposite();
        let mut market = preview_test_market(0, 0);
        market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
        market.debt.base_borrow_index_nad = borrow_index;
        market.debt.quote_borrow_index_nad = borrow_index;
        let mut external = BorrowPosition::default();
        external.clear_liquidation_auction();
        market.deposit_collateral(&mut external, collateral_asset, external_collateral).unwrap();
        market.borrow(&mut external, debt_asset, external_collateral / 4, 0, 0).unwrap();
        let mut position = BorrowPosition::default();
        position.clear_liquidation_auction();
        market.deposit_collateral(&mut position, collateral_asset, own_collateral).unwrap();
        market.borrow(&mut position, debt_asset, own_collateral / 4, 0, 0).unwrap();
        let quote = market.position_capacity_quote(&position, collateral_asset, None, true, 0, LeverageCollateralFee::default()).unwrap();
        prop_assert!(quote.max_borrow_amount.unwrap() > 0);
        prop_assert!(market.clone().borrow(
            &mut position.clone(), debt_asset, quote.max_borrow_amount.unwrap(), quote.liquidation_cf_bps, 0,
        ).is_ok());
        prop_assert!(market.clone().borrow(
            &mut position.clone(), debt_asset, quote.max_borrow_amount.unwrap() + 1, 0, 0,
        ).is_err());
        let max_withdraw = market.position_capacity_quote(&position, collateral_asset, Some(0), false, 0, LeverageCollateralFee::default())
            .unwrap().max_withdraw_amount.unwrap();
        if max_withdraw > 0 {
            prop_assert!(market.clone().withdraw_collateral(
                &mut position.clone(), collateral_asset, max_withdraw, 0,
            ).is_ok());
        }
        prop_assert!(market.clone().withdraw_collateral(
            &mut position.clone(), collateral_asset, max_withdraw + 1, 0,
        ).is_err());
    }
}

#[test]
fn exhausted_hlp_waterfall_cancels_unpaid_interest_and_keeps_zero_value_receipts_burnable() {
    let target_asset = MarketAsset::Base;
    let mut market = active_concentrated_preview_market();
    let vault_shares = market.base_hlp_vault.srlp_shares;
    let srlp_supply_before = market.base_side.shares.srlp_supply;
    let target_claim = u64::try_from(
        (market.base_side.reserves.live_reserve as u128) * (vault_shares as u128) / (srlp_supply_before as u128),
    )
    .unwrap();
    let borrowed_claim = u64::try_from(
        (market.quote_side.reserves.live_reserve as u128) * (vault_shares as u128) / (srlp_supply_before as u128),
    )
    .unwrap();
    let eligibility_collateral = market
        .hlp_ema_collateral_value_in_borrowed(target_asset, target_claim, borrowed_claim, Some(1))
        .unwrap();
    let reference_swap_output = crate::transitions::amm::SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: target_asset,
        reserve_credit: target_claim,
        protocol_fee_bps: 0,
    }
    .quote_ema_liquidation(&market, &mut None, &mut Default::default())
    .unwrap()
    .amount_out;
    let reference_recovery = borrowed_claim.checked_add(reference_swap_output).unwrap();
    let desired_debt = eligibility_collateral.max(reference_recovery).checked_add(1_000).unwrap();
    market.debt.quote_borrow_index_nad =
        crate::math::mul_div_ceil_u128(desired_debt as u128, NAD as u128, market.base_hlp_vault.debt_shares).unwrap();
    market.recognize_interest(MarketAsset::Quote).unwrap();
    let actual_debt = u64::try_from(
        Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad).unwrap(),
    )
    .unwrap();
    let shortfall = actual_debt.saturating_sub(reference_recovery);
    assert!(shortfall > 600);
    assert!(shortfall <= actual_debt.saturating_sub(market.base_hlp_vault.debt_principal));
    market.advance_amm_clock(1).unwrap();
    let plan = market.prepare_terminal_hlp_waterfall(
        target_asset,
        1,
        0,
        0,
    ).unwrap();
    assert_eq!(plan.reference_recovery(), reference_recovery);
    let expected_interest = plan
        .reference_recovery()
        .saturating_sub(market.base_hlp_vault.debt_principal)
        .min(market.quote_side.reserves.cash_reserve);
    let principal = market.base_hlp_vault.debt_principal;
    // Recovery covers principal; only canceled interest and the unfunded
    // bounty reach the waterfall.
    let receipt = plan.consume(&mut market, u64::MAX).unwrap();
    assert!(receipt.socialized_loss <= receipt.interest_canceled + receipt.caller_bounty);
    assert_eq!(receipt.interest_canceled, actual_debt - principal - expected_interest);
    assert_eq!(receipt.debt_closed, actual_debt);
    assert_eq!(receipt.srlp_burn_amount, vault_shares);
    assert_eq!(market.base_hlp_vault.srlp_shares, 0);
    assert_eq!(market.base_hlp_vault.debt_shares, 0);
    assert_eq!(market.base_hlp_vault.debt_principal, 0);
    assert_eq!(market.base_side.shares.srlp_supply, srlp_supply_before - vault_shares);
    assert_eq!(market.quote_side.shares.srlp_supply, srlp_supply_before - vault_shares);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();

    let closed_supply = market.base_hlp_vault.hlp_supply;
    let first_burn = closed_supply / 2;
    let first = market.withdraw_single_sided(target_asset, first_burn).unwrap();
    assert_eq!(first.target_amount_out, 0);
    assert_eq!(first.srlp_amount, 0);
    assert_eq!(first.hlp_supply, closed_supply - first_burn);
    let final_receipt = market.withdraw_single_sided(target_asset, first.hlp_supply).unwrap();
    assert_eq!(final_receipt.target_amount_out, 0);
    assert_eq!(final_receipt.hlp_supply, 0);
}

fn snapshot() -> (Market, Clock) {
    // Derived from the immutable devnet capture and encoded directly with the
    // current layout. No old-account conversion runs in this regression test.
    let market = Market::from_capture(include_bytes!("../fixtures/hlp-entry-layout25.bin"));
    let clock = Clock {
        slot: 500_291_305,
        unix_timestamp: market.config.start_time + 1,
        ..Clock::default()
    };
    (market, clock)
}

#[test]
fn gross_limit_includes_transfer_fee_plateaus_and_caps() {
    assert_eq!(gross_funding_limit(100, |_| Ok(0)).unwrap(), 100);
    // A 1% rounded-up fee: 102 sends 100, 103 sends 101.
    assert_eq!(
        gross_funding_limit(100, |a| Ok(a / 100 + u64::from(a % 100 != 0))).unwrap(),
        102
    );
    assert_eq!(gross_funding_limit(100, |a| Ok(a.min(7))).unwrap(), 107);
    assert_eq!(gross_funding_limit(100, Ok).unwrap(), 0);
    assert_eq!(gross_funding_limit(u64::MAX, |_| Ok(0)).unwrap(), u64::MAX);
}

/// The preview's ceiling stops where the day's hLP funding limit does, at the
/// funding the deposit instruction counts, and reports a used-up day.
#[test]
fn preview_caps_hlp_deposits_at_what_the_day_has_left() {
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        let borrowed = target.opposite();
        // The captured market's live hLP receipts.
        let supply = if target == MarketAsset::Base { 10_000_000 } else { 0 };
        let (mut market, clock) = snapshot();
        market.hlp_funding_limit.max_daily_bps = 100;
        let (status, limit, _) = preview_hlp_funding_limit(&mut market, target, supply, false, &clock).unwrap();
        assert_eq!(status, HlpDepositStatus::Ready);
        let daily = market.daily_limit_for_side(borrowed, 100).unwrap();
        // One count atom inside the day, for the instruction's own final curve.
        assert!(limit > 0 && market.hlp_funding_at_ema(target, limit).unwrap() < daily);
        assert!(market.hlp_funding_at_ema(target, limit + 1).unwrap() >= daily);
        let mut at_limit = market.clone();
        at_limit.deposit_single_sided(target, limit, 1).unwrap();
        at_limit.finalize_amm_transition_and_observe_risk(clock.slot).unwrap();
        at_limit.record_hlp_deposit_funding(target, limit, clock.slot, daily).unwrap();
        let mut above = market.clone();
        let over = limit + limit / 100;
        above.deposit_single_sided(target, over, 1).unwrap();
        above.finalize_amm_transition_and_observe_risk(clock.slot).unwrap();
        assert_eq!(
            above.record_hlp_deposit_funding(target, over, clock.slot, daily).unwrap_err(),
            ErrorCode::HlpDailyLimitExceeded.into()
        );
        // A used-up day.
        let (mut market, clock) = snapshot();
        market.hlp_funding_limit.max_daily_bps = 100;
        let daily = {
            let mut probe = market.clone();
            preview_hlp_funding_limit(&mut probe, target, supply, false, &clock).unwrap();
            probe.daily_limit_for_side(borrowed, 100).unwrap()
        };
        let bucket = market.hlp_funding_limit.bucket_mut(borrowed);
        bucket.borrowed_bucket = daily * 2;
        bucket.last_decay_slot = clock.slot;
        let (status, limit, _) = preview_hlp_funding_limit(&mut market, target, supply, false, &clock).unwrap();
        assert_eq!((status, limit), (HlpDepositStatus::DailyLimitUsed, 0));
    }
}

#[test]
fn native_preview_uses_full_value_hedge_and_quotes_both_funding_limits() {
    let (mut market, clock) = snapshot();
    let (status, limit, _) =
        preview_hlp_funding_limit(&mut market, MarketAsset::Base, 10_000_000, false, &clock).unwrap();
    assert_eq!(status, HlpDepositStatus::Ready);
    assert!(limit > 0);
    market.assert_hlp_entry_available(MarketAsset::Base).unwrap();
    let receipt = market.deposit_single_sided(MarketAsset::Base, 10_000_000, 1).unwrap();
    assert!(receipt.hlp_amount > 0);
    market.assert_hlp_entry_available(MarketAsset::Base).unwrap();
    // With the day's hLP funding limit out of the way, cash binds exactly.
    let (mut market, clock) = snapshot();
    market.hlp_funding_limit.max_daily_bps = u16::MAX;
    let (status, limit, _) = preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, false, &clock).unwrap();
    assert_eq!(status, HlpDepositStatus::Ready);
    assert!(limit > 0);
    let target = market.curve_reserve(MarketAsset::Quote).unwrap() as u128;
    let opposite = market.curve_reserve(MarketAsset::Base).unwrap() as u128;
    let index = market.debt.base_borrow_index_nad;
    let fits = |amount: u64| {
        let borrowed = (amount as u128) * opposite / target;
        let shares = market.quote_hlp_vault.debt_shares + Debt::debt_to_shares(borrowed as u64, index).unwrap();
        Debt::shares_to_debt(shares, index).unwrap() <= market.base_side.reserves.cash_reserve as u128
    };
    assert!(fits(limit));
    assert!(!fits(limit + 1));
    let mut at_limit = market.clone();
    at_limit.deposit_single_sided(MarketAsset::Quote, limit, 1).unwrap();
    let mut above_limit = market.clone();
    // Canonical indexed-debt rounding can admit a neighboring target atom;
    // a whole additional target token must exceed the cash funding bound.
    assert!(above_limit.deposit_single_sided(MarketAsset::Quote, limit + 1_000_000, 1).is_err());
    // A real, ordinary-size USDC entry still passes the native transition.
    market.deposit_single_sided(MarketAsset::Quote, 1_000_000, 1).unwrap();
    market.finalize_amm_transition_and_observe_risk(clock.slot).unwrap();
}

#[test]
fn preview_preserves_native_identity_supply_and_market_restrictions() {
    let (mut market, clock) = snapshot();
    assert_eq!(
        preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, true, &clock).unwrap(),
        (HlpDepositStatus::ReduceOnly, 0, 0)
    );
    market.reduce_only = true;
    assert_eq!(
        preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, false, &clock)
            .unwrap()
            .0,
        HlpDepositStatus::ReduceOnly
    );
    market.reduce_only = false;
    market.config.start_time = clock.unix_timestamp + 1;
    assert_eq!(
        preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, false, &clock)
            .unwrap()
            .0,
        HlpDepositStatus::NotStarted
    );
    market.version = 0;
    assert!(preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, false, &clock).is_err());
    let (mut market, clock) = snapshot();
    assert!(preview_hlp_funding_limit(&mut market, MarketAsset::Base, 10_000_001, false, &clock).is_err());
    let (mut market, clock) = snapshot();
    assert!(preview_hlp_funding_limit(&mut market, MarketAsset::Base, 0, false, &clock).is_err());
    let (mut market, clock) = snapshot();
    market.base_side.reserves.cash_reserve = 0;
    assert_eq!(
        preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, false, &clock)
            .unwrap()
            .0,
        HlpDepositStatus::NoFundingCapacity
    );
}

/// An empty side's capacity preview quotes a first deposit that
/// borrows the debt atom the deposit requires; a side with receipts quotes
/// none.
#[test]
fn preview_quotes_a_first_deposit_that_borrows() {
    let debt_shares = |market: &Market, target: MarketAsset| match target {
        MarketAsset::Base => market.base_hlp_vault.debt_shares,
        MarketAsset::Quote => market.quote_hlp_vault.debt_shares,
    };
    let (mut market, clock) = snapshot();
    let (status, _, minimum) =
        preview_hlp_funding_limit(&mut market, MarketAsset::Base, 10_000_000, false, &clock).unwrap();
    assert_eq!((status, minimum), (HlpDepositStatus::Ready, 0));
    let (mut market, clock) = snapshot();
    let (status, _, minimum) = preview_hlp_funding_limit(&mut market, MarketAsset::Quote, 0, false, &clock).unwrap();
    assert_eq!(status, HlpDepositStatus::Ready);
    let mut entry = market.clone();
    entry.deposit_single_sided(MarketAsset::Quote, minimum, 1).unwrap();
    assert!(debt_shares(&entry, MarketAsset::Quote) > 0);

    for (base, quote) in [
        (1_000_000_000, 1_000_000),
        (1_000_000_000_000, 1_000_000),
        (1_000_000, 1_000_000),
        (100_000_000, 30_000_000_000),
        (500_000_000_000, 70_000_000),
    ] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = Market::current_layout();
            market.debt.base_borrow_index_nad = NAD as u128;
            market.debt.quote_borrow_index_nad = NAD as u128;
            market.add_liquidity(base, quote).unwrap();
            market.hlp_funding_limit.max_daily_bps = u16::MAX;
            let (status, limit, minimum) =
                preview_hlp_funding_limit(&mut market, target, 0, false, &Clock::default()).unwrap();
            assert_eq!(status, HlpDepositStatus::Ready);
            assert!(minimum > 0 && minimum <= limit, "{base}/{quote} {target:?}: {minimum} {limit}");
            let opens = |amount: u64| market.clone().deposit_single_sided(target, amount, 1).is_ok();
            let mut entry = market.clone();
            entry.deposit_single_sided(target, minimum, 1).unwrap();
            assert!(debt_shares(&entry, target) > 0);
            // The quote stays within about twice the exact boundary.
            let (mut low, mut high) = (1, minimum);
            while low < high {
                let middle = low + (high - low) / 2;
                if opens(middle) {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            assert!(minimum <= 2 * low + 4, "{base}/{quote} {target:?}: {minimum} vs exact {low}");
        }
    }
}

#[test]
fn market_health_reports_the_collateral_its_health_compares() {
    let market = preview_test_market(100_000, 150_000);
    let health = market.market_health().unwrap();
    let required = health.required_quote_collateral_for_base_debt_nad;
    let counted = health.counted_quote_collateral_for_base_debt_nad;
    assert!(required > 0 && required < u128::MAX);
    assert!(counted > 0);
    assert!(counted <= market.normalize_amount(150_000, 0).unwrap());
    assert_eq!(
        u128::from(health.base_debt_health_bps),
        counted * u128::from(BPS_DENOMINATOR) / required
    );
    // No quote borrow debt: nothing is required or counted.
    assert_eq!(health.quote_debt_health_bps, u64::MAX);
    assert_eq!(health.required_base_collateral_for_quote_debt_nad, 0);
    assert_eq!(health.counted_base_collateral_for_quote_debt_nad, 0);
}

#[test]
fn market_health_marks_debt_no_collateral_covers() {
    // Base debt beyond the pessimistic copy's base reserve.
    let market = preview_test_market(2_000_000, 150_000);
    let health = market.market_health().unwrap();
    assert_eq!(health.base_debt_health_bps, 0);
    assert_eq!(health.required_quote_collateral_for_base_debt_nad, u128::MAX);
    assert_eq!(health.counted_quote_collateral_for_base_debt_nad, 0);
}

#[test]
fn side_health_is_counted_over_required_collateral() {
    let market = preview_test_market(100_000, 150_000);
    let nad = NAD as u128;
    let reserve_nad = 1_000_000 * nad;
    for (debt_nad, contribution) in [
        (0, 150_000),
        (100_000 * nad, 0),
        (100_000 * nad, 150_000),
        (400_000 * nad, 150_000),
        (reserve_nad, 150_000),
    ] {
        let contribution = HealthContribution {
            collateral: contribution,
            value_nad: contribution as u128 * nad,
        };
        let side = market
            .global_side_health_with_virtual_reserves(
                MarketAsset::Base,
                debt_nad,
                debt_nad,
                contribution,
                &market.risk,
                reserve_nad,
                reserve_nad,
            )
            .unwrap();
        match side.required_collateral_nad {
            0 => assert_eq!((side.health_bps, side.counted_collateral_nad), (u64::MAX, 0)),
            u128::MAX => assert_eq!((side.health_bps, side.counted_collateral_nad), (0, 0)),
            required => assert_eq!(
                u128::from(side.health_bps),
                side.counted_collateral_nad * u128::from(BPS_DENOMINATOR) / required
            ),
        }
    }
}

#[test]
fn market_preview_reports_the_leverage_admission_inputs() {
    let mut market = preview_test_market(0, 0);
    market.debt.leverage_quote_collateral = 400_000;
    let preview = preview_leverage_collateral(&market, MarketAsset::Quote).unwrap();
    assert!(preview.reference_depth > 0);
    assert_eq!(preview.reference_depth, market.leverage_reference_depth(MarketAsset::Quote).unwrap());
    assert_eq!(
        preview.equity_potential_nad,
        market.leverage_admission_potential(MarketAsset::Quote).unwrap()
    );
    assert!(preview.crowding_rate_nad >= u128::from(NAD) / 10);

    // No exposure: the base rate of 10%.
    let idle = preview_leverage_collateral(&market, MarketAsset::Base).unwrap();
    assert_eq!(idle.crowding_rate_nad, u128::from(NAD) / 10);

    // No collateral cash: admission fails, so the preview reads zeros.
    market.quote_side.reserves.cash_reserve = 0;
    assert!(market.leverage_reference_depth(MarketAsset::Quote).is_err());
    assert_eq!(
        preview_leverage_collateral(&market, MarketAsset::Quote).unwrap(),
        PreviewLeverageCollateral::default()
    );
}

#[test]
fn leverage_crowding_rate_rises_a_tenth_as_fast_as_exposure_past_a_fifth() {
    let nad = u128::from(NAD);
    assert_eq!(leverage_crowding_rate_nad(0, 1_000).unwrap(), nad / 10);
    assert_eq!(leverage_crowding_rate_nad(200, 1_000).unwrap(), nad / 10);
    // 50% of the reference: 30 points past a fifth adds 3 points.
    assert_eq!(leverage_crowding_rate_nad(500, 1_000).unwrap(), nad / 10 + 3 * nad / 100);
}

#[test]
fn market_preview_fits_in_return_data() {
    // Solana caps an instruction's return data at 1,024 bytes.
    let size = MarketPreview::default().try_to_vec().unwrap().len();
    assert!(size <= 1_024, "MarketPreview serializes to {size} bytes");
}

/// The new-position borrow preview reports the debt the
/// borrow records after share rounding, not only the amount drawn.
#[test]
fn borrow_preview_reports_the_share_rounded_debt() {
    let (market, _) = existing_position_capacity_fixture(MarketAsset::Quote);
    let fee = LeverageCollateralFee::default();
    let mut rounded = 0;
    for amount in 1_000..1_100_u64 {
        let quote = market.borrow_capacity_quote(MarketAsset::Base, 50_000, fee, Some(amount), 0).unwrap();
        let mut actual = market.clone();
        let mut position = BorrowPosition::default();
        position.clear_liquidation_auction();
        actual.deposit_collateral(&mut position, MarketAsset::Base, 50_000).unwrap();
        actual.borrow(&mut position, MarketAsset::Quote, amount, 0, 0).unwrap();
        let recorded = position.fixed_quote_debt(&actual.debt).unwrap();
        assert_eq!(u128::from(quote.projected_debt), recorded, "amount {amount}");
        assert_eq!(quote.projected_debt_amount, amount);
        rounded += usize::from(recorded > u128::from(amount));
    }
    assert!(rounded > 0, "the fractional index must round some draws up");
}

/// When other borrowers' effective debt is beyond what
/// the pessimistic tail curve can supply, the terms report no capacity
/// instead of a curve error, so withdrawals fail with market health and
/// capacity previews quote zero.
#[test]
fn debt_beyond_the_shadow_curve_quotes_no_capacity() {
    let market = preview_test_market(0, 0);
    let risk = market.current_risk().unwrap();
    let reserve = market.normalize_amount(u128::from(market.quote_side.reserves.cash_reserve), market.quote_side.asset_decimals).unwrap();
    let debt = reserve * 1_000;
    let terms = market
        .dynamic_borrow_terms(MarketAsset::Quote, 1_000, debt, debt, HealthContribution::default(), &risk, None)
        .unwrap();
    assert_eq!((terms.max_debt, terms.max_cf_bps, terms.liquidation_cf_bps), (0, 0, 0));
}

/// A 5x-collateralized borrower whose CF was issued
/// before other borrowers crowded the curve keeps it through their later debt
/// and an exit of half the srLP. The withdrawal re-issue judges crowding no
/// worse than at issue and never raises the stored CF, so the position can
/// still withdraw; before the fix it could not withdraw one atom.
#[test]
fn later_crowding_cannot_freeze_a_withdrawal() {
    let mut market = r2_contribution_market();
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 200_000 * R2_UNIT).unwrap();
    market.borrow(&mut position, MarketAsset::Quote, 40_000 * R2_UNIT, 0, 1).unwrap();
    let stored_cf = position.liquidation_cf_bps(MarketAsset::Quote);
    let mut crowding = BorrowPosition::default();
    crowding.clear_liquidation_auction();
    market.deposit_collateral(&mut crowding, MarketAsset::Base, 800_000 * R2_UNIT).unwrap();
    market.side_mut(MarketAsset::Quote).daily_borrow_bucket = Default::default();
    market.borrow(&mut crowding, MarketAsset::Quote, 260_000 * R2_UNIT, 0, 1).unwrap();
    market.update_at_slot(100_000).unwrap();
    let slot = 100_001;
    market.update_at_slot(slot).unwrap();
    let burn = market.base_side.shares.srlp_supply / 2;
    market.remove_liquidity(burn).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();

    let reissued = market
        .position_withdrawal_projection(
            &position,
            MarketAsset::Base,
            position.collateral(MarketAsset::Base) - 1,
            LeverageCollateralFee::default(),
        )
        .unwrap();
    assert!(reissued.liquidation_cf_bps <= stored_cf);
    assert!(reissued.max_debt as u128 >= reissued.position_debt);
    assert!(r2_max_withdraw(&market, &position) > 0);
    market
        .clone()
        .withdraw_collateral(&mut position.clone(), MarketAsset::Base, 1, 0)
        .unwrap();
}

/// Above the exact-search bound the existing-position
/// capacity preview uses a cached projection. Where other borrowers' debt
/// reaches the shadow curve's debt reserve it must report no capacity, as
/// execution does, not revert with a curve error.
#[test]
fn the_cached_capacity_preview_reports_no_capacity_past_the_shadow_reserve() {
    const U: u64 = 1_000_000;
    let mut market = Market::current_layout();
    market.base_side.asset_decimals = 6;
    market.quote_side.asset_decimals = 6;
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.add_liquidity(1_000_000_000 * U, 1_000_000_000 * U).unwrap();
    market.config.max_daily_borrow_bps = crate::state::MAX_DAILY_BORROW_BPS;
    market.config.global_health_contribution_cap_bps = 15_000;
    market.config.ema_half_life_ms = 60_000;
    market.config.directional_ema_half_life_ms = 60_000;
    market.config.curve_depth_ema_half_life_ms = 60_000;
    *market.amm = crate::state::AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    market.risk.base_price_ema_e18 = PRICE_SCALE;
    market.risk.quote_price_ema_e18 = PRICE_SCALE;
    market.observe_current_risk(1).unwrap();

    let mut other = BorrowPosition::default();
    other.clear_liquidation_auction();
    market.deposit_collateral(&mut other, MarketAsset::Base, 600_000_000 * U).unwrap();
    market.borrow(&mut other, MarketAsset::Quote, 290_000_000 * U, 0, 1).unwrap();
    let mut position = BorrowPosition::default();
    position.clear_liquidation_auction();
    market.deposit_collateral(&mut position, MarketAsset::Base, 100_000_000 * U).unwrap();
    let mut indebted = BorrowPosition::default();
    indebted.clear_liquidation_auction();
    market.deposit_collateral(&mut indebted, MarketAsset::Base, 100_000_000 * U).unwrap();
    market.borrow(&mut indebted, MarketAsset::Quote, 1_000_000 * U, 0, 1).unwrap();

    // Days later an LP exits 70% and the same depth returns in one slot, then
    // a same-slot sale of base lowers the directional base EMA.
    let slot = 1 + 5 * crate::constants::MS_PER_DAY / crate::constants::TARGET_MS_PER_SLOT;
    market.update_at_slot(slot).unwrap();
    let exit = market.remove_liquidity(market.base_side.shares.srlp_supply / 10 * 7).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    market.add_liquidity(exit.base_amount_out, exit.quote_amount_out).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    let mut sale = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 50_000_000 * U,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    sale.finalize_state(&mut market, slot, 0, crate::state::ProtocolAuctionSplit::default())
        .unwrap();
    assert_eq!(market.market_health().unwrap().quote_debt_health_bps, 0);

    let borrow = market
        .position_capacity_quote(&position, MarketAsset::Base, None, true, slot, LeverageCollateralFee::default())
        .unwrap();
    assert_eq!(borrow.max_borrow_amount, Some(0));
    market
        .position_capacity_quote(&indebted, MarketAsset::Base, Some(0), false, slot, LeverageCollateralFee::default())
        .unwrap();
}

/// The deposit preview settles the vaults' funding and refits, as the
/// instruction's final curve is, so with funding unpaid for months and the
/// EMA away from the spot price a deposit of its ceiling still fits the day.
#[test]
fn preview_ceiling_deposits_with_unpaid_funding_and_an_ema_lag() {
    let mut checked = 0;
    for months in [0_u64, 1, 6, 24] {
        for lag_bps in [-200_i128, -50, 50, 200] {
            for target in [MarketAsset::Base, MarketAsset::Quote] {
                let supply = if target == MarketAsset::Base { 10_000_000 } else { 0 };
                let (mut m, mut clock) = snapshot();
                clock.slot += months * 6_480_000;
                clock.unix_timestamp += (months * 2_592_000) as i64;
                m.hlp_funding_limit.max_daily_bps = 100;
                m.accrue_interest_to_slot(clock.slot).unwrap();
                m.prepare_amm_for_swap(clock.slot).unwrap();
                m.observe_current_risk(clock.slot).unwrap();
                let spot = m.current_concentrated_spot_prices_e18().unwrap().unwrap();
                let ema = (spot.base_e18 as i128 * (10_000 + lag_bps) / 10_000) as u128;
                m.risk.base_price_ema_e18 = ema;
                m.risk.quote_price_ema_e18 = PRICE_SCALE * PRICE_SCALE / ema;
                let mut preview = m.clone();
                let Ok((HlpDepositStatus::Ready, limit, _)) =
                    preview_hlp_funding_limit(&mut preview, target, supply, false, &clock)
                else {
                    continue;
                };
                // A vault the preview freezes in memory stops the real deposit
                // whatever the limit (until a swap freezes it); not this test.
                if preview.amm.frozen_hlp_mask != m.amm.frozen_hlp_mask {
                    continue;
                }
                // The instruction: its validation, the day sized before the
                // deposit, the deposit, its final curve, the count.
                let mut n = m.clone();
                reconcile_live_hlp_supply(&mut n, target, supply, false).unwrap();
                n.prepare_amm_for_swap(clock.slot).unwrap();
                n.advance_one_amm_controller_target(clock.slot).unwrap();
                n.checkpoint_hlp_vaults().unwrap();
                n.observe_current_risk(clock.slot).unwrap();
                let daily = n.hlp_daily_funding_limit(target).unwrap();
                n.deposit_single_sided(target, limit, 1).unwrap();
                n.finalize_amm_transition_and_observe_risk(clock.slot).unwrap();
                n.record_hlp_deposit_funding(target, limit, clock.slot, daily)
                    .unwrap_or_else(|e| panic!("{months} months, lag {lag_bps}, {target:?}: ceiling {limit} refused: {e:?}"));
                checked += 1;
            }
        }
    }
    assert!(checked >= 16, "only {checked} previews were ready");
}
