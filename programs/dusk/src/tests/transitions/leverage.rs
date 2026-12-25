use super::*;
use crate::state::{OraclePolicy, OracleObservation, RuntimePricing};

// Reference-ledger helpers for lifecycle parity tests; no production callers remain.
impl Market {
    fn debit_leverage_cash(&mut self, debt_asset: MarketAsset, gross_debt: u64) -> Result<()> {
        require_gte!(
            self.side(debt_asset).reserves.cash_reserve,
            gross_debt,
            ErrorCode::InsufficientBorrowHeadroom
        );
        let debt_side = self.side_mut(debt_asset);
        debt_side.reserves.cash_reserve = debt_side
            .reserves
            .cash_reserve
            .checked_sub(gross_debt)
            .ok_or(ErrorCode::CashReserveUnderflow)?;
        Ok(())
    }

    fn add_isolated_borrow_debt(&mut self, debt_asset: MarketAsset, cash_debit: u64) -> Result<u128> {
        let aggregate_debt_before = self.debt.isolated_debt(debt_asset)?;
        let shares = self.debt.add_isolated_debt(debt_asset, cash_debit)?;
        // Production notes the borrow when it commits the lifecycle state.
        self.debt.note_slot_borrow(debt_asset, cash_debit);
        let aggregate_debt_after = self.debt.isolated_debt(debt_asset)?;
        let aggregate_debt_increase = u64::try_from(
            aggregate_debt_after
                .checked_sub(aggregate_debt_before)
                .ok_or(ErrorCode::DebtMathOverflow)?,
        )
        .map_err(|_| ErrorCode::DebtMathOverflow)?;
        let side = self.side_mut(debt_asset);
        if aggregate_debt_increase > cash_debit {
            side.reserves.live_reserve = side
                .reserves
                .live_reserve
                .checked_add(u128::from(aggregate_debt_increase - cash_debit))
                .ok_or(ErrorCode::ReserveOverflow)?;
        } else if aggregate_debt_increase < cash_debit {
            side.reserves.live_reserve = side
                .reserves
                .live_reserve
                .checked_sub(u128::from(cash_debit - aggregate_debt_increase))
                .ok_or(ErrorCode::ReserveUnderflow)?;
        }
        Ok(shares)
    }
}

const LEVERAGE_INITIAL_MARGIN_BPS: u16 = 1000;
const LEVERAGE_MAINTENANCE_BUFFER_BPS: u16 = 700;

mod hlp_joint_shock {
    include!("hlp_joint_shock.rs");
}

mod margin_calibration {
    include!("leverage_margin_calibration.rs");
}

mod flash_liquidation {
    include!("flash_liquidation.rs");
}

mod position_actions {
    include!("leverage_position_actions.rs");
}

mod losses_keep_price {
    include!("losses_keep_price.rs");
}

use crate::transitions::amm::SwapRequest;
use crate::transitions::liquidity::prepare_concentrated_hlp_transition_at_current_state;
use crate::transitions::HlpYieldEligibility;
use spl_token_2022::extension::transfer_fee::TransferFee;
use crate::{
    constants::{DEFAULT_BORROW_APR_NAD, MARKET_LAYOUT_VERSION, MIN_HALF_LIFE_MS, NAD, PRICE_SCALE},
    state::{
        AmmConfig, AmmState, ConcentratedCurveParameters, Debt, HlpVault, MarketConfig, MarketSide,
        ProtocolAuctionSplit, ReserveShares, Reserves, Risk,
    },
    transitions::{
        require_leverage_entry_limit, LeverageCollateralFee,
        liquidity::SwapCashPolicy,
    },
};

fn test_market(base_cash: u64, quote_cash: u64) -> Market {
    let mut base_side = MarketSide {
        reserves: Reserves {
            live_reserve: u128::from(base_cash),
            cash_reserve: base_cash,
            ..Reserves::default()
        },
        ..MarketSide::default()
    };
    let mut quote_side = MarketSide {
        reserves: Reserves {
            live_reserve: u128::from(quote_cash),
            cash_reserve: quote_cash,
            ..Reserves::default()
        },
        ..MarketSide::default()
    };
    let srlp_supply = base_cash.min(quote_cash).max(1);
    base_side.shares = ReserveShares { srlp_supply, forfeited_srlp_supply: 0 };
    quote_side.shares = ReserveShares { srlp_supply, forfeited_srlp_supply: 0 };
    let mut market = Market {
        oracle: Default::default(),
        tranches: Default::default(),
        junior_exit_config: Default::default(),
        tranche_policy: Default::default(),
        junior_mint: Pubkey::default(),
        version: MARKET_LAYOUT_VERSION,
        srlp_mint: Pubkey::new_unique(),
        base_side: Box::new(base_side),
        quote_side: Box::new(quote_side),
        config: MarketConfig {
            swap_fee_bps: 0,
            divergence_fee_share_cap_bps: 2_000,
            volatility_fee_share_cap_bps: 2_000,
            max_daily_borrow_bps: 3_000,
            ..MarketConfig::default()
        },
        amm: Default::default(),
        debt: Debt {
            base_borrow_index_nad: NAD as u128,
            quote_borrow_index_nad: NAD as u128,
            base_borrow_apr_nad: DEFAULT_BORROW_APR_NAD,
            quote_borrow_apr_nad: DEFAULT_BORROW_APR_NAD,
            ..Debt::default()
        },
        base_hlp_vault: HlpVault::default(),
        quote_hlp_vault: HlpVault::default(),
        risk: Risk::default(),
        params_hash: [0u8; 32],
        initial_liquidity_authority: Pubkey::default(),
        operator: Default::default(),
        protocol_interest_markup_bps:0,


        parameter_revisions: [0; crate::state::PARAMETER_FAMILY_COUNT],
        last_marginal_observation_e18: 0,
        curve_revision: 0,
        risk_revision: 0,
        last_update_slot: 0,
        reduce_only: false,
        bump: 255,
        outflow: Default::default(),
        hlp_funding_limit: Default::default(),
        oracle_ceiling_loss: 0,
    };
    market.prepare_amm_for_swap(0).unwrap();
    market.refresh_risk().unwrap();
    market
}

#[test]
fn leverage_entry_price_is_side_aware_and_conservatively_rounded() {
    let mut market = test_market(1_000_000, 2_000_000);

    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, 200, 100, 2 * PRICE_SCALE).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, 201, 100, 2_010_000_000_000_000_000).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, 201, 100, 2_009_999_999_999_999_999).is_err());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, 100, 200, 2 * PRICE_SCALE).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, 100, 199, 1_990_000_000_000_000_000).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, 100, 199, 1_990_000_000_000_000_001).is_err());

    // One quote atom per 11 base atoms with one more base decimal is 10/11
    // quote per whole base: 0.909090909090909090(90...) at PRICE_SCALE. The
    // quote-debt cost rounds up and the base-debt proceeds round down.
    market.base_side.asset_decimals = 10;
    market.quote_side.asset_decimals = 9;
    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, 1, 11, 909_090_909_090_909_091).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, 1, 11, 909_090_909_090_909_090).is_err());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, 11, 1, 909_090_909_090_909_090).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, 11, 1, 909_090_909_090_909_091).is_err());

    // An 18-decimal base and a 6-decimal quote: 1,000 quote tokens for 0.3
    // base tokens is 3,333.33... quote per base. Scaling PRICE_SCALE by the
    // 12-decimal gap took the bit-by-bit quotient here; normalized amounts
    // give the same rational in one division.
    market.base_side.asset_decimals = 18;
    market.quote_side.asset_decimals = 6;
    let (quote, base) = (1_000_000_000, 300_000_000_000_000_000);
    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, quote, base, 3_333_333_333_333_333_333_334).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Quote, quote, base, 3_333_333_333_333_333_333_333).is_err());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, base, quote, 3_333_333_333_333_333_333_333).is_ok());
    assert!(require_leverage_entry_limit(&market, MarketAsset::Base, base, quote, 3_333_333_333_333_333_333_334).is_err());
}

fn seeded_position(
    market: &mut Market,
    debt_asset: MarketAsset,
    debt_amount: u64,
    collateral_amount: u64,
) -> LeveragePosition {
    let debt_before = market.debt.isolated_debt(debt_asset).unwrap();
    let debt_shares = market.debt.add_isolated_debt(debt_asset, debt_amount).unwrap();
    let debt_added = market.debt.isolated_debt(debt_asset).unwrap() - debt_before;
    // The live reserve counts the indexed debt, not the cash lent: book the
    // share rounding as the Borrow kernel does, or a fixture seeded at an
    // accrued index starts off the virtual-reserve invariant.
    let side = market.side_mut(debt_asset);
    side.reserves.cash_reserve -= debt_amount;
    side.reserves.live_reserve = side.reserves.live_reserve + debt_added - u128::from(debt_amount);
    let mut position = empty_position();
    position.initialize(
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::default(),
        0,
        debt_asset,
        collateral_amount,
        debt_amount,
        debt_amount * 2,
        debt_amount,
        debt_shares,
        20_000,
        0,
        0,
        255,
    );
    // Legacy accounting fixtures retain their original flat 7% maintenance.
    // Runtime opening tests separately exercise the new size/crowding terms.
    position.margin_terms = crate::state::LeverageMarginTerms::at_entry(market.leverage_reference_depth(debt_asset.opposite()).unwrap()).unwrap();
    position.margin_terms.maintenance_rates_bps = [700; 3];
    match debt_asset.opposite() {
        MarketAsset::Base => market.debt.leverage_base_collateral += collateral_amount,
        MarketAsset::Quote => market.debt.leverage_quote_collateral += collateral_amount,
    }
    position
}

fn full_fee_credit(quote: &LeverageSwapQuote) -> LeverageSwapFeeCredit {
    LeverageSwapFeeCredit::from_total_actual_credit(quote, quote.fee_credit).unwrap()
}

fn prepared_leverage_swap(
    market: &Market,
    swap: LeverageSwapQuote,
    cash_policy: SwapCashPolicy,
) -> PreparedLeverageSwap {
    let asset_in = MarketAsset::try_from_code(swap.asset_in).unwrap();
    let pre_state = market.dynamic_fee_pre_state(swap.quoted_slot).unwrap();
    let preliminary = market
        .preliminary_swap_inputs_for_state(asset_in, swap.amount_in, swap.quoted_slot, pre_state)
        .unwrap();
    let integrated = market
        .quote_concentrated_integrated_with_fee(asset_in, swap.amount_in, preliminary, 0)
        .unwrap()
        .unwrap();
    let post_fee_curve_cache = integrated.post_fee_curve_cache.map(Box::new);
    let concentrated_transition =
        prepare_concentrated_hlp_transition(market, &market.integrated_curve_state_nad().unwrap(), &integrated, asset_in)
            .unwrap();
    Box::new(crate::transitions::amm::PreparedSwap {
        inventory_settlement: None,
        funds_depth_refill: true,
        concentrated_transition: Some(Box::new(concentrated_transition)),
        post_fee_curve_cache,
        quoted_slot: swap.quoted_slot,
        quote: AmmSwapQuote {
            asset_in,
            amount_out: swap.amount_out,
            gross_amount_out: swap.gross_amount_out,
            start_price_e18: swap.start_price_e18,
            end_price_e18: swap.end_price_e18,
            reserve_end_price_e18: swap.reserve_end_price_e18,
            // The leverage quote keeps only the base price; its reciprocal is
            // within one unit of the quote price the reserves give.
            reserve_end_quote_price_e18: Price::invert(swap.reserve_end_price_e18, Rounding::Down).unwrap(),
            decayed_volatility_nad: swap.decayed_volatility_nad,
            post_success_volatility_nad: swap.post_success_volatility_nad,
            fee: swap.fee_breakdown,
            recovery: Default::default(),
            settlement_rounding: Default::default(),
        },
        base_pre_rebalance: HlpRebalanceReceipt::default(),
        quote_pre_rebalance: HlpRebalanceReceipt {
            target_asset: MarketAsset::Quote,
            ..HlpRebalanceReceipt::default()
        },
        fee_eligible_srlp_supply: market
            .side(MarketAsset::try_from_code(swap.asset_in).unwrap())
            .shares
            .srlp_supply,
        interest_eligibility: HlpYieldEligibility {
            srlp_supply: market.base_side.shares.srlp_supply,
            base_hlp_srlp_shares: market.base_hlp_vault.srlp_shares,
            quote_hlp_srlp_shares: market.quote_hlp_vault.srlp_shares,
        },
        cash_policy,
    })
}

/// Independent mutation oracle copied from the pre-plan lifecycle. Keep this
/// deliberately imperative: production derives a fixed successor first and
/// commits it only after preflight, while this reference exercises the old
/// Base/Quote reserve and debt mutations in their original order.
fn apply_leverage_lifecycle_transition_reference(
    market: &mut Market,
    policy: SwapCashPolicy,
    asset_in: MarketAsset,
    amount_in_after_fee: u64,
    amount_out: u64,
) -> Result<LeverageLifecycleTransition> {
    let mut transition = LeverageLifecycleTransition::default();
    // Borrower interest stays in reserve cash: only the trader's residual
    // leaves cash, and live reserve falls by the swap output alone.
    let mut cash_debit_out = amount_out;
    let mut debt_curve_reserve_before_share_removal = None;

    match policy {
        SwapCashPolicy::LiquidationQuote | SwapCashPolicy::SettleLiquidation { .. } => panic!("new liquidation policy has separate conservation tests"),
        SwapCashPolicy::Spot => {}
        SwapCashPolicy::Borrow { asset, amount } => {
            require!(asset == asset_in, ErrorCode::BrokenInvariant);
            market.debit_leverage_cash(asset, amount)?;
        }
        SwapCashPolicy::Decrease {
            debt_asset,
            debt_shares,
            debt_principal,
        } => {
            require!(debt_asset == asset_in.opposite(), ErrorCode::BrokenInvariant);
            let mut shares = debt_shares;
            let mut principal = debt_principal;
            transition.clearance =
                market
                    .debt
                    .clear_isolated_debt(debt_asset, &mut shares, &mut principal, amount_out)?;
            require_eq!(transition.clearance.cash_repaid, amount_out, ErrorCode::BrokenInvariant);
            transition.position_debt_shares = shares;
            transition.position_debt_principal = principal;
            transition.removed_unrealized_interest = transition.clearance.interest_paid;
            cash_debit_out = 0;
        }
        SwapCashPolicy::Close {
            debt_asset,
            debt_shares,
            debt_principal,
            shares_to_burn,
            ..
        } => {
            require!(debt_asset == asset_in.opposite(), ErrorCode::BrokenInvariant);
            let mut shares = debt_shares;
            let mut principal = debt_principal;
            if shares_to_burn > 0 {
                let aggregate_shares = match debt_asset {
                    MarketAsset::Base => market.debt.isolated_base_shares,
                    MarketAsset::Quote => market.debt.isolated_quote_shares,
                };
                let cash_repaid = Debt::aggregate_debt_reduction_for_shares(
                    aggregate_shares,
                    shares_to_burn,
                    market.debt.borrow_index(debt_asset),
                )?;
                transition.clearance = market.debt.clear_isolated_debt(
                    debt_asset,
                    &mut shares,
                    &mut principal,
                    cash_repaid,
                )?;
                require_eq!(transition.clearance.shares_burned, shares_to_burn, ErrorCode::BrokenInvariant);
            } else {
                require_eq!(shares, 0, ErrorCode::BrokenInvariant);
                require_eq!(principal, 0, ErrorCode::BrokenInvariant);
            }
            require_gte!(
                amount_out,
                transition.clearance.cash_repaid,
                ErrorCode::InsufficientAmount
            );
            if shares_to_burn == debt_shares {
                require_eq!(transition.clearance.remaining_debt, 0, ErrorCode::BrokenInvariant);
            }
            transition.position_debt_shares = shares;
            transition.position_debt_principal = principal;
            transition.removed_unrealized_interest = transition.clearance.interest_paid;
            cash_debit_out = amount_out
                .checked_sub(transition.clearance.cash_repaid)
                .ok_or(ErrorCode::MarketMathOverflow)?;
        }
        SwapCashPolicy::Liquidate {
            debt_asset,
            debt_shares,
            debt_principal,
        } => {
            require!(debt_asset == asset_in.opposite(), ErrorCode::BrokenInvariant);
            let full_repayment = market
                .debt
                .isolated_repayment_for_max(debt_asset, debt_shares, u64::MAX)?;
            let position_principal = u64::try_from(debt_principal).map_err(|_| ErrorCode::DebtMathOverflow)?;
            require_gte!(
                full_repayment.cash_repaid,
                position_principal,
                ErrorCode::DebtMathOverflow
            );
            let repay_credit = amount_out.min(full_repayment.cash_repaid);
            // Principal first.
            let principal_paid = repay_credit.min(position_principal);
            let interest_paid = repay_credit - principal_paid;
            transition.clearance = DebtClearance {
                shares_burned: debt_shares,
                cash_repaid: repay_credit,
                debt_reduced: full_repayment.position_debt_reduced,
                aggregate_debt_reduced: repay_credit,
                principal_paid,
                interest_paid,
                remaining_debt: 0,
                position_principal_reduced: position_principal,
            };
            transition.writeoff = DebtWriteoff {
                shares_written_off: 0,
                debt_written_off: full_repayment.position_debt_reduced.saturating_sub(repay_credit),
                aggregate_debt_written_off: full_repayment
                    .cash_repaid
                    .checked_sub(repay_credit)
                    .ok_or(ErrorCode::DebtMathOverflow)?,
                principal_written_off: position_principal.saturating_sub(principal_paid),
            };
            debt_curve_reserve_before_share_removal = Some(market.curve_reserve(debt_asset)?);
            let (aggregate_shares, aggregate_principal) = match debt_asset {
                MarketAsset::Base => (
                    &mut market.debt.isolated_base_shares,
                    &mut market.debt.isolated_base_principal,
                ),
                MarketAsset::Quote => (
                    &mut market.debt.isolated_quote_shares,
                    &mut market.debt.isolated_quote_principal,
                ),
            };
            *aggregate_shares = aggregate_shares
                .checked_sub(debt_shares)
                .ok_or(ErrorCode::DebtShareMathOverflow)?;
            *aggregate_principal = aggregate_principal
                .checked_sub(position_principal)
                .ok_or(ErrorCode::DebtMathOverflow)?;
            cash_debit_out = amount_out.saturating_sub(full_repayment.cash_repaid);
        }
    }

    {
        let (side_in, side_out) = market.swap_sides_mut(asset_in);
        side_in.reserves.live_reserve = side_in
            .reserves
            .live_reserve
            .checked_add(u128::from(amount_in_after_fee))
            .ok_or(ErrorCode::ReserveOverflow)?;
        side_in.reserves.cash_reserve = side_in
            .reserves
            .cash_reserve
            .checked_add(amount_in_after_fee)
            .ok_or(ErrorCode::ReserveOverflow)?;
        side_out.reserves.live_reserve = side_out
            .reserves
            .live_reserve
            .checked_sub(u128::from(amount_out))
            .ok_or(ErrorCode::ReserveUnderflow)?;
        side_out.reserves.cash_reserve = side_out
            .reserves
            .cash_reserve
            .checked_sub(cash_debit_out)
            .ok_or(ErrorCode::CashReserveUnderflow)?;
    }

    if let SwapCashPolicy::Borrow { asset, amount } = policy {
        transition.added_debt_shares = market.add_isolated_borrow_debt(asset, amount)?;
    }
    if let (SwapCashPolicy::Liquidate { debt_asset, .. }, Some(curve_before)) =
        (policy, debt_curve_reserve_before_share_removal)
    {
        let expected_curve_after = curve_before
            .checked_sub(amount_out)
            .ok_or(ErrorCode::ReserveUnderflow)?;
        let curve_after = market.curve_reserve(debt_asset)?;
        require_eq!(curve_after, expected_curve_after, ErrorCode::BrokenInvariant);
        transition.socialized_principal_loss = transition.writeoff.principal_written_off;
        transition.interest_written_off = transition
            .writeoff
            .aggregate_debt_written_off
            .checked_sub(transition.writeoff.principal_written_off)
            .ok_or(ErrorCode::BrokenInvariant)?;
        transition.removed_unrealized_interest = transition
            .clearance
            .interest_paid
            .checked_add(transition.interest_written_off)
            .ok_or(ErrorCode::DebtMathOverflow)?;
    }
    Ok(transition)
}

fn indexed_position(market: &mut Market, debt_asset: MarketAsset, principal: u64) -> LeveragePosition {
    let position = seeded_position(market, debt_asset, principal, principal.saturating_mul(4));
    let debt_before = market.debt.isolated_debt(debt_asset).unwrap();
    match debt_asset {
        MarketAsset::Base => market.debt.base_borrow_index_nad = (NAD as u128) * 3 / 2,
        MarketAsset::Quote => market.debt.quote_borrow_index_nad = (NAD as u128) * 3 / 2,
    }
    let debt_after = market.debt.isolated_debt(debt_asset).unwrap();
    let accrued = u64::try_from(debt_after - debt_before).unwrap();
    market.side_mut(debt_asset).reserves.live_reserve += u128::from(accrued);
    market.recognize_accrued_interest(debt_asset).unwrap();
    position
}

fn leverage_lifecycle_cases(asset_in: MarketAsset) -> Vec<(Market, SwapCashPolicy, u64, u64)> {
    let mut cases = vec![(test_market(5_000_000, 5_000_000), SwapCashPolicy::Spot, 123_457, 71_003)];

    let mut borrow_market = test_market(5_000_000, 5_000_000);
    match asset_in {
        MarketAsset::Base => borrow_market.debt.base_borrow_index_nad = (NAD as u128) * 3 / 2,
        MarketAsset::Quote => borrow_market.debt.quote_borrow_index_nad = (NAD as u128) * 3 / 2,
    }
    cases.push((
        borrow_market,
        SwapCashPolicy::Borrow {
            asset: asset_in,
            amount: 100_001,
        },
        150_003,
        80_007,
    ));

    let debt_asset = asset_in.opposite();
    let mut decrease_market = test_market(5_000_000, 5_000_000);
    let decrease_position = indexed_position(&mut decrease_market, debt_asset, 120_001);
    cases.push((
        decrease_market,
        SwapCashPolicy::Decrease {
            debt_asset,
            debt_shares: decrease_position.debt_shares,
            debt_principal: decrease_position.debt_principal,
        },
        53_009,
        40_003,
    ));

    let mut close_market = test_market(5_000_000, 5_000_000);
    let close_position = indexed_position(&mut close_market, debt_asset, 120_001);
    let close_debt = close_position.debt_amount(&close_market.debt).unwrap();
    cases.push((
        close_market,
        SwapCashPolicy::Close {
            debt_asset,
            debt_shares: close_position.debt_shares,
            debt_principal: close_position.debt_principal,
            shares_to_burn: close_position.debt_shares,
            full: true,
        },
        81_011,
        close_debt + 10_007,
    ));

    let mut liquidation_market = test_market(5_000_000, 5_000_000);
    let liquidation_position = indexed_position(&mut liquidation_market, debt_asset, 120_001);
    cases.push((
        liquidation_market,
        SwapCashPolicy::Liquidate {
            debt_asset,
            debt_shares: liquidation_position.debt_shares,
            debt_principal: liquidation_position.debt_principal,

        },
        61_013,
        70_009,
    ));
    cases
}

fn assert_lifecycle_plan_matches_reference(
    market: Market,
    policy: SwapCashPolicy,
    asset_in: MarketAsset,
    amount_in_after_fee: u64,
    amount_out: u64,
) -> LeverageLifecycleTransition {
    let mut reference = market.clone();
    let mut planned = market;
    let reference_transition = apply_leverage_lifecycle_transition_reference(
        &mut reference,
        policy,
        asset_in,
        amount_in_after_fee,
        amount_out,
    )
    .unwrap();
    let before_plan = planned.try_to_vec().unwrap();
    let plan = derive_leverage_lifecycle_plan(&planned, policy, asset_in, amount_in_after_fee, amount_out, amount_out)
        .unwrap();
    assert_eq!(planned.try_to_vec().unwrap(), before_plan);
    let planned_transition = apply_leverage_lifecycle_plan(&mut planned, plan).unwrap();
    assert_eq!(planned_transition, reference_transition);
    assert_eq!(planned.try_to_vec().unwrap(), reference.try_to_vec().unwrap());
    if planned_transition.socialized_principal_loss == 0 && planned_transition.interest_written_off == 0 {
        planned.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
        planned.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
    }
    planned_transition
}

#[test]
fn leverage_lifecycle_plan_matches_legacy_for_every_policy_and_asset() {
    for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
        for (market, policy, amount_in_after_fee, amount_out) in leverage_lifecycle_cases(asset_in) {
            let transition =
                assert_lifecycle_plan_matches_reference(market, policy, asset_in, amount_in_after_fee, amount_out);
            match policy {
                SwapCashPolicy::LiquidationQuote | SwapCashPolicy::SettleLiquidation { .. } => panic!("not a legacy lifecycle case"),
                SwapCashPolicy::Spot => assert_eq!(transition, LeverageLifecycleTransition::default()),
                SwapCashPolicy::Borrow { .. } => assert!(transition.added_debt_shares > 0),
                SwapCashPolicy::Decrease { .. } => {
                    assert!(transition.clearance.interest_paid > 0);
                    assert!(transition.position_debt_shares > 0);
                }
                SwapCashPolicy::Close { .. } => {
                    assert!(transition.clearance.interest_paid > 0);
                    assert_eq!(transition.position_debt_shares, 0);
                }
                SwapCashPolicy::Liquidate { .. } => {
                    // A short recovery pays principal first and writes the
                    // unpaid interest off.
                    assert_eq!(transition.clearance.interest_paid, 0);
                    assert!(transition.interest_written_off > 0);
                    assert!(transition.socialized_principal_loss > 0);
                }
            }
        }
    }
}

#[test]
fn leverage_lifecycle_plan_rejects_stale_and_tampered_inputs_atomically() {
    fn assert_rejected_atomically(mut market: Market, plan: LeverageLifecyclePlan) {
        let before = market.try_to_vec().unwrap();
        let error = apply_leverage_lifecycle_plan(&mut market, plan).unwrap_err();
        assert_eq!(error, error!(ErrorCode::BrokenInvariant));
        assert_eq!(market.try_to_vec().unwrap(), before);
    }

    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        for (market, policy, amount_in_after_fee, amount_out) in leverage_lifecycle_cases(asset) {
            let plan =
                derive_leverage_lifecycle_plan(&market, policy, asset, amount_in_after_fee, amount_out, amount_out)
                    .unwrap();

            let mut stale = market.clone();
            stale.base_side.reserves.cash_reserve += 1;
            assert_rejected_atomically(stale, plan);

            let mut forged_post = plan;
            forged_post.post.base_live_reserve += 1;
            assert_rejected_atomically(market.clone(), forged_post);

            let mut forged_transition = plan;
            forged_transition.transition.removed_unrealized_interest += 1;
            assert_rejected_atomically(market, forged_transition);
        }

        let (borrow_market, borrow_policy, amount_in_after_fee, amount_out) = leverage_lifecycle_cases(asset).remove(1);
        let plan = derive_leverage_lifecycle_plan(
            &borrow_market,
            borrow_policy,
            asset,
            amount_in_after_fee,
            amount_out,
            amount_out,
        )
        .unwrap();
        for field in 0..10 {
            let mut stale = borrow_market.clone();
            match field {
                0 => stale.base_side.reserves.live_reserve += 1,
                1 => stale.base_side.reserves.cash_reserve += 1,
                2 => stale.quote_side.reserves.live_reserve += 1,
                3 => stale.quote_side.reserves.cash_reserve += 1,
                4 => stale.debt.base_borrow_index_nad += 1,
                5 => stale.debt.quote_borrow_index_nad += 1,
                6 => stale.debt.isolated_base_shares += 1,
                7 => stale.debt.isolated_quote_shares += 1,
                8 => stale.debt.isolated_base_principal += 1,
                9 => stale.debt.isolated_quote_principal += 1,
                _ => unreachable!(),
            }
            assert_rejected_atomically(stale, plan);
        }

        let (liquidation_market, liquidation_policy, amount_in_after_fee, amount_out) =
            leverage_lifecycle_cases(asset).remove(4);
        let liquidation_plan = derive_leverage_lifecycle_plan(
            &liquidation_market,
            liquidation_policy,
            asset,
            amount_in_after_fee,
            amount_out,
            amount_out,
        )
        .unwrap();
        let mut hidden_stale = liquidation_market;
        match asset.opposite() {
            MarketAsset::Base => hidden_stale.debt.fixed_base_shares += 1,
            MarketAsset::Quote => hidden_stale.debt.fixed_quote_shares += 1,
        }
        assert_rejected_atomically(hidden_stale, liquidation_plan);

        let mut impossible = test_market(100, 100);
        let impossible_before = impossible.try_to_vec().unwrap();
        assert!(impossible
            .apply_leverage_lifecycle_transition(SwapCashPolicy::Borrow { asset, amount: 101 }, asset, 1, 1, 1)
            .is_err());
        assert_eq!(impossible.try_to_vec().unwrap(), impossible_before);
    }
}

fn prepare_leverage_swap_with_policy(
    market: &mut Market,
    asset_in: MarketAsset,
    reserve_credit: u64,
    current_slot: u64,
    cash_policy: SwapCashPolicy,
) -> PreparedLeverageSwap {
    let prepared = SwapRequest {
        current_slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(market, cash_policy)
    .unwrap();
    prepared
}

fn assert_hlp_combined_tracking_budget(
    market: &Market,
    base_final: HlpRebalanceReceipt,
    quote_final: HlpRebalanceReceipt,
) {
    let prices = crate::transitions::liquidity::current_hlp_curve_prices(market).unwrap();
    for receipt in [base_final, quote_final] {
        if receipt.tracking_loss_budget_nad == 0 {
            assert_eq!(receipt.residual_exposure, 0);
            continue;
        }
        assert!(receipt.tracking_loss_budget_nad > 0);
        let combined_delta =
            crate::transitions::liquidity::hlp_end_to_end_tracking_delta(market, receipt, prices).unwrap();
        assert!(combined_delta.unsigned_abs() <= receipt.tracking_loss_budget_nad);
    }
}

fn concentrated_market() -> Market {
    let mut market = test_market(1_000_000, 1_000_000);
    market.config.swap_fee_bps = 30;
    market.config.divergence_fee_share_cap_bps = 2_000;
    market.config.volatility_fee_share_cap_bps = 2_000;
    market.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        divergence_fee_coefficient_nad: 10 * NAD,
        volatility_fee_coefficient_nad: NAD / 10,
        ..AmmConfig::default()
    };
    *market.amm = AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    market
}

fn active_concentrated_hlp_market_with_decimals(decimals: u8) -> Market {
    let scale = 10_u64.pow(decimals as u32);
    let mut market = test_market(1_000_000 * scale, 1_000_000 * scale);
    market.base_side.asset_decimals = decimals;
    market.quote_side.asset_decimals = decimals;
    market.config.target_hlp_leverage_bps = 20_000;
    // Lifecycle success fixtures intentionally use the widest valid band. A
    // separate test below proves that worsening flow outside a narrow band is
    // rejected.
    market.config.settlement_divergence_bps = 10_000;
    market
        .deposit_single_sided(MarketAsset::Base, 100_000 * scale, 1)
        .unwrap();
    market
        .deposit_single_sided(MarketAsset::Quote, 100_000 * scale, 1)
        .unwrap();
    market.config.swap_fee_bps = 30;
    market.config.divergence_fee_share_cap_bps = 2_000;
    market.config.volatility_fee_share_cap_bps = 2_000;
    market.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        center_ema_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_half_life_ms: MIN_HALF_LIFE_MS,
        volatility_shock_cap_nad: NAD / 10,
        volatility_cap_nad: NAD,
        divergence_fee_coefficient_nad: 10 * NAD,
        volatility_fee_coefficient_nad: NAD / 10,
        ..AmmConfig::default()
    };
    *market.amm = AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    assert!(market.base_hlp_vault.hlp_supply > 0);
    assert!(market.quote_hlp_vault.hlp_supply > 0);
    assert!(market.config.amm.peak_amplification_nad > NAD);
    market
}

fn active_concentrated_hlp_market() -> Market {
    active_concentrated_hlp_market_with_decimals(0)
}

fn active_reconfigured_concentrated_hlp_market_with_decimals(decimals: u8) -> Market {
    let mut market = active_concentrated_hlp_market_with_decimals(decimals);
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
    *market.amm = AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    market
}

#[test]
fn concentrated_hlp_deposit_rebases_curve_without_legacy_solver() {
    let scale = 1_000_000;
    let mut market = test_market(1_000_000 * scale, 1_000_000 * scale);
    market.base_side.asset_decimals = 6;
    market.quote_side.asset_decimals = 6;
    market.config.settlement_divergence_bps = 10_000;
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
    *market.amm = AmmState::default();
    market.prepare_amm_for_swap(1).unwrap();
    let before = market.amm.concentrated_curve_cache;
    market
        .deposit_single_sided(MarketAsset::Base, 100_000 * scale, 1)
        .unwrap();
    market.finalize_amm_transition_and_observe_risk(2).unwrap();
    // The deposit leaves the curve where it was, to the part of an atom the new
    // vault's whole debt misses its claim by.
    let after = market.amm.concentrated_curve_cache;
    assert_eq!((after.peak_amplification_nad, after.core_half_width_bps, after.fade_width_bps),
        (before.peak_amplification_nad, before.core_half_width_bps, before.fade_width_bps));
    assert!(after.tail_liquidity.abs_diff(before.tail_liquidity) <= before.tail_liquidity / 1_000_000_000);
    assert!(after.concentrated_liquidity.abs_diff(before.concentrated_liquidity) <= before.concentrated_liquidity / 1_000_000_000);
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    market.assert_market_invariants().unwrap();
}

#[test]
fn concentrated_hlp_withdrawal_preserves_integrated_hedge_and_reserve_identity() {
    let mut market = active_reconfigured_concentrated_hlp_market_with_decimals(6);
    let amount = market.base_hlp_vault.hlp_supply / 10;
    let receipt = market.withdraw_single_sided(MarketAsset::Base, amount).unwrap();
    assert!(receipt.target_amount_out > 0);
    market.finalize_amm_transition_and_observe_risk(2).unwrap();
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    market.assert_market_invariants().unwrap();
}

#[test]
fn concentrated_hlp_transition_consumes_accrued_funding_interest_once() {
    let mut market = active_reconfigured_concentrated_hlp_market_with_decimals(6);
    market.debt.base_borrow_index_nad = (NAD as u128) * 11 / 10;
    market.debt.quote_borrow_index_nad = (NAD as u128) * 11 / 10;
    market.recognize_interest(MarketAsset::Base).unwrap();
    market.recognize_interest(MarketAsset::Quote).unwrap();

    let base_interest = u64::try_from(
        Debt::shares_to_debt(market.base_hlp_vault.debt_shares, market.debt.quote_borrow_index_nad).unwrap(),
    )
    .unwrap()
    .saturating_sub(market.base_hlp_vault.debt_principal);
    let quote_interest = u64::try_from(
        Debt::shares_to_debt(market.quote_hlp_vault.debt_shares, market.debt.base_borrow_index_nad).unwrap(),
    )
    .unwrap()
    .saturating_sub(market.quote_hlp_vault.debt_principal);

    assert!(base_interest > 3);
    assert!(quote_interest > 3);
    market.assert_market_invariants().unwrap();

    let transition = prepare_concentrated_hlp_transition_at_current_state(&market).unwrap();
    let (base_receipt, quote_receipt) = transition.consume(&mut market, crate::transitions::ProtocolCash::Required).unwrap();

    assert_eq!(base_receipt.interest_paid, base_interest);
    assert_eq!(quote_receipt.interest_paid, quote_interest);
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
    market.assert_market_invariants().unwrap();
}

fn assert_exact_concentrated_hlp_residual_exposure(market: &Market) {
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
}

fn assert_final_leverage_risk_observation(market: &Market, current_slot: u64, revision_before: u64) {
    let final_price_e18 = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    let observed_e18 = market.risk.cached_spot_base_price_e18;

    assert_eq!(market.curve_revision, revision_before + 1);
    assert_eq!(market.risk_revision, revision_before);
    assert_eq!(market.risk.last_snapshot_slot, current_slot);
    // Risk, the marginal observation and the AMM record one price: the
    // quote's end price, taken at the trade's pricing endpoint. The hLP
    // settlement moves the curve point by rounding without changing the
    // curve, so spot recomputed at the settled point agrees with it to one
    // part per billion (the former whole-nad price resolution), not to the
    // last unit of PRICE_SCALE.
    assert_eq!(market.last_marginal_observation_e18, observed_e18);
    assert_eq!(market.amm.last_trade_price_e18, observed_e18);
    assert!(
        observed_e18.abs_diff(final_price_e18) <= final_price_e18.div_ceil(u128::from(NAD)),
        "observed={observed_e18} final={final_price_e18}"
    );
    assert!(market.amm.concentrated_curve_cache.tail_liquidity > 0);
}

#[test]
fn compounded_leverage_observes_final_reserve_price() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = concentrated_market();
        market.config.amm.compounding_fee_bps = 10_000;
        let mut position = empty_position();
        let prepared = prepare_leverage_swap_with_policy(
            &mut market,
            asset,
            20_000,
            1,
            SwapCashPolicy::Borrow { asset, amount: 10_000 },
        );
        let quote = prepared.leverage_quote();
        assert_ne!(quote.end_price_e18, quote.reserve_end_price_e18);
        market
            .open_leverage(
                &mut position,
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::default(),
                0,
                asset,
                10_000,
                20_000,
                quote.amount_out,
                prepared,
                full_fee_credit(&quote),
                0,
                1,
                255,
                0,
                ProtocolAuctionSplit::default(),
                LeverageCollateralFee::default(),
            )
            .unwrap();
        assert_eq!(market.amm.last_trade_price_e18, quote.reserve_end_price_e18);
        assert_eq!(market.risk.cached_spot_base_price_e18, quote.reserve_end_price_e18);
        assert_eq!(market.amm.volatility_accumulator_nad, quote.post_success_volatility_nad);
    }
}

#[test]
fn open_leverage_tracks_isolated_debt_and_cash() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = empty_position();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 2_000, 1).unwrap();
    let fee_credit = full_fee_credit(&quote);

    let receipt = market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000,
            20_000,
            quote.amount_out,
            prepared_leverage_swap(
                &market,
                quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 1_000,
                },
            ),
            fee_credit,
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_eq!(receipt.debt_amount, 1_000);
    assert_eq!(position.debt_shares, 1_000);
    assert_eq!(market.debt.isolated_base_shares, 1_000);
    assert_eq!(market.debt.fixed_base_shares, 0);
    assert_eq!(
        market.base_side.reserves.live_reserve,
        u128::from(1_000_000 + quote.reserve_input_credit)
    );
    assert_eq!(
        market.base_side.reserves.cash_reserve,
        1_000_000 - 1_000 + quote.reserve_input_credit
    );
    assert_eq!(market.quote_side.reserves.live_reserve, u128::from(1_000_000 - quote.amount_out));
    assert_eq!(market.quote_side.reserves.cash_reserve, 1_000_000 - quote.amount_out);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn referred_leverage_records_exact_debt_and_binds_partner() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = empty_position();
    let referral_partner = Pubkey::new_unique();
    let open_quote = market.quote_leverage_swap(MarketAsset::Base, 2_000, 1).unwrap();
    let open_fee_credit = full_fee_credit(&open_quote);

    let open = market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            referral_partner,
            2_500,
            MarketAsset::Base,
            1_000,
            20_000,
            open_quote.amount_out,
            prepared_leverage_swap(
                &market,
                open_quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 1_000,
                },
            ),
            open_fee_credit,
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_eq!(open.borrowed_amount, 1_000);
    assert_eq!(open.debt_amount, 1_000);
    assert_eq!(open.swap.amount_in, 2_000);
    assert_eq!(position.referral_partner, referral_partner);
    assert_eq!(position.referral_interest_share_bps, 2_500);
    assert_eq!(position.debt_principal, 1_000);
    assert_eq!(market.debt.isolated_base_principal, 1_000);
    assert_eq!(market.base_side.daily_borrow_bucket.borrowed_bucket, 0);

    let increase_quote = market.quote_leverage_swap(MarketAsset::Base, 100, 2).unwrap();
    let increase_fee_credit = full_fee_credit(&increase_quote);
    let increase = market
        .increase_leverage(
            &mut position,
            100,
            0,
            increase_quote.amount_out,
            prepared_leverage_swap(
                &market,
                increase_quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 100,
                },
            ),
            increase_fee_credit,
            0,
            ProtocolAuctionSplit::default(),
            2,
            0,
            LeverageCollateralFee::default(),
        )
        .unwrap();
    assert_eq!(increase.borrowed_amount, 100);
    assert_eq!(increase.debt_delta, 100);
    assert_eq!(position.referral_partner, referral_partner);
    assert_eq!(position.referral_interest_share_bps, 2_500);
    assert_eq!(market.base_side.daily_borrow_bucket.borrowed_bucket, 0);
}

#[test]
fn isolated_leverage_ignores_capacity_used_by_public_borrowers() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 100, 1_000);
    let limit = market.daily_limit_for_side(MarketAsset::Base, market.config.max_daily_borrow_bps).unwrap();
    market.side_mut(MarketAsset::Base).daily_borrow_bucket.record_borrow(limit - 9, limit, 0).unwrap();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 10, 0).unwrap();
    let prepared = prepared_leverage_swap(&market, quote, SwapCashPolicy::Borrow { asset: MarketAsset::Base, amount: 10 });
    let receipt = market.increase_leverage(&mut position, 10, 0, quote.amount_out, prepared,
        full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 0, 0, LeverageCollateralFee::default()).unwrap();
    assert_eq!(receipt.borrowed_amount, 10);
    assert_eq!(market.base_side.daily_borrow_bucket.borrowed_bucket, limit - 9);
}

#[test]
fn close_leverage_clears_isolated_debt_and_residual_cash() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = empty_position();
    let open_quote = market.quote_leverage_swap(MarketAsset::Base, 2_000, 1).unwrap();
    let open_fee_credit = full_fee_credit(&open_quote);
    market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000,
            20_000,
            open_quote.amount_out,
            prepared_leverage_swap(
                &market,
                open_quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 1_000,
                },
            ),
            open_fee_credit,
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();
    let base_cash_before_close = market.base_side.reserves.cash_reserve;
    let close_quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 2)
        .unwrap();
    let close_fee_credit = full_fee_credit(&close_quote);
    let prepared_close = prepared_leverage_swap(
        &market,
        close_quote,
        SwapCashPolicy::Close {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,
            shares_to_burn: position.debt_shares,
            full: true,
        },
    );

    let receipt = market
        .close_leverage(
            &mut position,
            0,
            prepared_close,
            close_fee_credit,
            0,
            ProtocolAuctionSplit::default(),
            2,
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_eq!(receipt.debt_repaid, 1_000);
    assert_eq!(market.debt.isolated_base_shares, 0);
    assert_eq!(market.debt.isolated_base_principal, 0);
    assert_eq!(position.debt_shares, 0);
    assert_eq!(position.collateral_amount, 0);
    assert_eq!(
        market.base_side.reserves.cash_reserve,
        base_cash_before_close - receipt.residual
    );
    assert_eq!(receipt.closeout_value, close_quote.amount_out);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn leverage_close_slice_rounds_debt_up_and_preserves_full_close_exactness() {
    let mut market = test_market(1_000_000, 1_000_000);
    let position = seeded_position(&mut market, MarketAsset::Base, 3, 7);

    let partial = market.leverage_close_slice(&position, 3_333).unwrap();
    assert_eq!(partial.collateral_amount, 2);
    assert_eq!(partial.debt_shares, 1);
    assert_eq!(partial.debt_principal, 1);

    let full = market.leverage_close_slice(&position, BPS_DENOMINATOR).unwrap();
    assert_eq!(full.collateral_amount, position.collateral_amount);
    assert_eq!(full.debt_shares, position.debt_shares);
    assert_eq!(full.debt_principal, position.debt_principal);
    assert!(market.leverage_close_slice(&position, 0).is_err());
}

#[test]
fn partial_close_leverage_pays_equity_and_keeps_the_remainder_open() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = empty_position();
    let open_quote = market.quote_leverage_swap(MarketAsset::Base, 2_000, 1).unwrap();
    market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000,
            20_000,
            open_quote.amount_out,
            prepared_leverage_swap(
                &market,
                open_quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 1_000,
                },
            ),
            full_fee_credit(&open_quote),
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();

    let position_before = position.clone();
    let aggregate_shares_before = market.debt.isolated_base_shares;
    let aggregate_principal_before = market.debt.isolated_base_principal;
    let slice = market.leverage_close_slice(&position, 5_000).unwrap();
    let close_quote = market
        .quote_leverage_swap(MarketAsset::Quote, slice.collateral_amount, 2)
        .unwrap();
    let prepared_close = prepared_leverage_swap(
        &market,
        close_quote,
        SwapCashPolicy::Close {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,
            shares_to_burn: slice.debt_shares,
            full: slice.collateral_amount == position.collateral_amount,
        },
    );

    let receipt = market
        .partial_close_leverage(
            &mut position,
            5_000,
            0,
            prepared_close,
            full_fee_credit(&close_quote),
            0,
            ProtocolAuctionSplit::default(),
            2,
            0,
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_eq!(receipt.collateral_sold, slice.collateral_amount);
    assert_eq!(receipt.closeout_value, close_quote.amount_out);
    assert_eq!(receipt.residual, close_quote.amount_out - receipt.debt_repaid);
    assert_eq!(
        position.collateral_amount,
        position_before.collateral_amount - slice.collateral_amount
    );
    assert_eq!(position.debt_shares, position_before.debt_shares - slice.debt_shares);
    assert_eq!(
        position.debt_principal,
        position_before.debt_principal - slice.debt_principal
    );
    assert_eq!(receipt.remaining_collateral_amount, position.collateral_amount);
    assert_eq!(receipt.remaining_debt_shares, position.debt_shares);
    assert_eq!(
        receipt.debt_reduced,
        position_before.debt_amount(&market.debt).unwrap() - receipt.remaining_debt_amount
    );
    assert_eq!(
        market.debt.isolated_base_shares,
        aggregate_shares_before - slice.debt_shares
    );
    assert_eq!(
        market.debt.isolated_base_principal,
        aggregate_principal_before - u64::try_from(slice.debt_principal).unwrap()
    );
    assert!(receipt.remaining_debt_amount > 0);
    assert!(receipt.remaining_closeout_value > receipt.remaining_debt_amount);
    // The sold half's opening metadata is released with its collateral.
    let held = |opening: u64| {
        u64::try_from(
            u128::from(opening) * u128::from(position.collateral_amount)
                / u128::from(position_before.collateral_amount),
        )
        .unwrap()
    };
    assert_eq!(position.margin_amount, held(position_before.margin_amount));
    assert_eq!(position.open_notional, held(position_before.open_notional));
    assert!(position.margin_amount < position_before.margin_amount);
    position.require_open().unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

/// A delegated full close pays its executor 5% of `margin_amount`, capped by
/// the residual. After a 95% partial close that basis must be the margin of
/// the 5% still held, not the whole opening margin.
#[test]
fn full_close_executor_incentive_uses_margin_still_held_after_partial_close() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = empty_position();
    let open_quote = market.quote_leverage_swap(MarketAsset::Base, 2_000, 1).unwrap();
    market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000,
            20_000,
            open_quote.amount_out,
            prepared_leverage_swap(
                &market,
                open_quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 1_000,
                },
            ),
            full_fee_credit(&open_quote),
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();
    let opening_margin = position.margin_amount;
    let slice = market.leverage_close_slice(&position, 9_500).unwrap();
    let close_quote = market
        .quote_leverage_swap(MarketAsset::Quote, slice.collateral_amount, 2)
        .unwrap();
    let prepared_close = prepared_leverage_swap(
        &market,
        close_quote,
        SwapCashPolicy::Close {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,
            shares_to_burn: slice.debt_shares,
            full: slice.collateral_amount == position.collateral_amount,
        },
    );
    let receipt = market
        .partial_close_leverage(
            &mut position,
            9_500,
            0,
            prepared_close,
            full_fee_credit(&close_quote),
            0,
            ProtocolAuctionSplit::default(),
            2,
            0,
            LeverageCollateralFee::default(),
        )
        .unwrap();
    assert!(
        position.margin_amount <= opening_margin / 20 + 1,
        "opening {opening_margin}, held {}",
        position.margin_amount
    );

    let mint_key = Pubkey::new_unique();
    let token_program = anchor_spl::token::Token::id();
    let mut lamports = 0;
    let mut data = [];
    let mint = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut data, &token_program, false, 0);
    let residual = receipt.remaining_closeout_value - receipt.remaining_debt_amount;
    let held = crate::instructions::quote_delegated_close_payout(
        &mint,
        residual,
        receipt.remaining_closeout_value,
        position.margin_amount,
        0,
        u64::MAX,
    )
    .unwrap();
    let stale = crate::instructions::quote_delegated_close_payout(
        &mint,
        residual,
        receipt.remaining_closeout_value,
        opening_margin,
        0,
        u64::MAX,
    )
    .unwrap();
    assert!(held.executor_debit <= (position.margin_amount * 5).div_ceil(100));
    assert!(held.owner_credit > stale.owner_credit, "held={held:?} stale={stale:?}");
}

#[test]
fn repeated_partial_closes_preserve_repayable_principal() {
    let debt_asset = MarketAsset::Quote;
    let mut market = test_market(1_000_000, 1_000_000);
    market.debt.quote_borrow_index_nad = 3 * NAD as u128 / 2;
    // Keep another funded loan outstanding so the non-unit index remains live.
    market.debt.isolated_quote_shares = 2;
    market.debt.isolated_quote_principal = 3;
    market.debt.leverage_base_collateral = 1_000;
    market.quote_side.reserves.cash_reserve -= 3;
    let mut position = empty_position();
    let prepared_open = prepare_leverage_swap_with_policy(
        &mut market,
        debt_asset,
        12,
        1,
        SwapCashPolicy::Borrow {
            asset: debt_asset,
            amount: 6,
        },
    );
    let open_quote = prepared_open.leverage_quote();
    market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            debt_asset,
            6,
            20_000,
            open_quote.amount_out,
            prepared_open,
            full_fee_credit(&open_quote),
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();
    assert_eq!((position.debt_shares, position.debt_principal), (4, 6));

    for close_bps in [2_000, 2_223, 2_858] {
        let slice = market.leverage_close_slice(&position, close_bps).unwrap();
        let prepared = prepare_leverage_swap_with_policy(
            &mut market,
            debt_asset.opposite(),
            slice.collateral_amount,
            1,
            SwapCashPolicy::Close {
                debt_asset,
                debt_shares: position.debt_shares,
                debt_principal: position.debt_principal,
                shares_to_burn: slice.debt_shares,
                full: slice.collateral_amount == position.collateral_amount,
            },
        );
        let quote = prepared.leverage_quote();
        market
            .partial_close_leverage(
                &mut position,
                close_bps,
                0,
                prepared,
                full_fee_credit(&quote),
                0,
                ProtocolAuctionSplit::default(),
                1,
                0,
                LeverageCollateralFee::default(),
            )
            .unwrap();
        assert!(position.debt_principal <= u128::from(position.debt_amount(&market.debt).unwrap()));
        market.assert_market_invariants().unwrap();
    }

    assert_eq!((position.debt_shares, position.debt_principal), (1, 1));
    market
        .liquidation_debt_allocation(
            &crate::transitions::flash_liquidation::LiquidationPositionRef::Leverage(&position),
            debt_asset,
            1,
        )
        .unwrap();
    market.repay_leverage_debt(&mut position, 1, 1).unwrap();
    assert_eq!((position.debt_shares, position.debt_principal), (0, 0));
    market.assert_market_invariants().unwrap();
}

#[test]
fn add_margin_never_reduces_more_debt_than_the_cash_repaid() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 100, 10_000);
    market.debt.base_borrow_index_nad = (NAD as u128) * 3 / 2;
    market.base_side.reserves.live_reserve += 50;
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    let live_before = market.base_side.reserves.live_reserve;
    let cash_before = market.base_side.reserves.cash_reserve;

    let receipt = market.add_leverage_margin(&mut position, 2, 1, LeverageCollateralFee::default()).unwrap();

    assert_eq!(receipt.debt_delta, -2);
    assert_eq!(receipt.debt_amount, 148);
    assert_eq!(receipt.interest_paid, 1);
    assert_eq!(position.debt_shares, 99);
    assert_eq!(position.debt_principal, 99);
    assert_eq!(market.debt.isolated_base_shares, 99);
    assert_eq!(market.debt.isolated_base_principal, 99);
    // The paid interest atom stays in reserve cash.
    assert_eq!(market.base_side.reserves.live_reserve, live_before);
    assert_eq!(market.base_side.reserves.cash_reserve, cash_before + 2);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn solvent_liquidation_closes_position_and_pays_residual_incentive() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 1_010);
    let quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1)
        .unwrap();
    let fee_credit = full_fee_credit(&quote);
    let prepared_liquidation = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );

    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared_liquidation), quote.amount_in, fee_credit, 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();

    assert_eq!(market.debt.isolated_base_shares, 0);
    assert_eq!(position.debt_shares, 0);
    assert_eq!(position.collateral_amount, 0);
    assert_eq!(receipt.debt_repaid, 1_000);
    assert_eq!(receipt.principal_written_off, 0);
    assert!(receipt.liquidator_amount > 0);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn leverage_liquidation_requires_ema_confirmation() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 1_010);
    let quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1)
        .unwrap();
    assert!(equity_bps(quote.amount_out, 1_000).unwrap() <= LEVERAGE_MAINTENANCE_BUFFER_BPS as u128);
    let prepared_liquidation = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );

    market.risk.quote_price_ema_e18 = 2 * PRICE_SCALE;
    let error = market
        .liquidate_leverage_position(&mut position, Some(prepared_liquidation), quote.amount_in, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 1)
        .unwrap_err();

    assert_eq!(error, error!(ErrorCode::LeveragePositionNotLiquidatable));
    assert_eq!(position.collateral_amount, 1_010);
    assert_eq!(position.debt_amount(&market.debt).unwrap(), 1_000);
}

#[test]
fn pending_confiscatory_fee_allows_recovery_before_activation() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 2_000);
    let quote = market.quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1).unwrap();
    assert!(quote.amount_out > 1_000);
    let prepared = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );
    let receipt = market
        .liquidate_leverage_position_with_pending_credit(&mut position, Some(prepared), quote.amount_in, Some(0), full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();
    assert_eq!(receipt.socialized_loss, 0);
    assert_eq!(receipt.debt_repaid, 1_000);
    assert_eq!(position.debt_shares, 0);
}

#[test]
fn leverage_debt_admission_requires_ema_health() {
    let mut market = test_market(1_000_000, 1_000_000);
    let position = seeded_position(&mut market, MarketAsset::Base, 1_000, 2_000);
    let closeout = market.leverage_closeout_value(&position, 1).unwrap();
    assert!(equity_bps(closeout, 1_000).unwrap() >= LEVERAGE_INITIAL_MARGIN_BPS as u128);

    market.risk.quote_price_ema_e18 = PRICE_SCALE / 2;
    let error = market
        .require_position_initial_leverage_health(&position, 1, 0, LeverageCollateralFee::default(), 0)
        .unwrap_err();

    assert_eq!(error, error!(ErrorCode::LeverageInitialMarginTooLow));
}

#[test]
fn fixed_transfer_fee_is_charged_again_for_leverage_health() {
    let mut market = test_market(1_000_000, 1_000_000);
    let position = seeded_position(&mut market, MarketAsset::Base, 1_000, 1_200);
    let fee = LeverageCollateralFee::new(Some(TransferFee {
        epoch: 0_u64.into(),
        maximum_fee: u64::MAX.into(),
        transfer_fee_basis_points: 1_000_u16.into(),
    }));
    let gross_closeout = market.require_position_initial_leverage_health(&position, 1, 0, LeverageCollateralFee::default(), 0).unwrap();
    let net_closeout = market.leverage_closeout_value_at_time_with_fee(&position, 1, 0, fee).unwrap();
    assert_eq!(fee.unwind_credit(position.collateral_amount).unwrap(), 1_080);
    assert!(gross_closeout > net_closeout);
    assert_eq!(
        market.require_position_initial_leverage_health(&position, 1, 0, fee, 0).unwrap_err(),
        error!(ErrorCode::LeverageInitialMarginTooLow)
    );
}

/// A partial close pays its residual out, so the handler values what
/// stays open with the announced fee as well. The same close that passes under
/// the effective fee alone is refused once a 90% fee is announced; a full
/// close stays available.
#[test]
fn partial_close_checks_the_remainder_against_an_announced_fee() {
    let announced = LeverageCollateralFee::default().with_pending(Some(TransferFee {
        epoch: 2_u64.into(),
        maximum_fee: u64::MAX.into(),
        transfer_fee_basis_points: 9_000_u16.into(),
    }));
    for (fee, passes) in [(LeverageCollateralFee::default(), true), (announced, false)] {
        let mut market = test_market(1_000_000, 1_000_000);
        let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 10_000);
        let slice = market.leverage_close_slice(&position, 5_000).unwrap();
        let prepared = prepare_leverage_swap_with_policy(
            &mut market,
            MarketAsset::Quote,
            slice.collateral_amount,
            1,
            SwapCashPolicy::Close {
                debt_asset: MarketAsset::Base,
                debt_shares: position.debt_shares,
                debt_principal: position.debt_principal,
                shares_to_burn: slice.debt_shares,
                full: slice.collateral_amount == position.collateral_amount,
            },
        );
        let quote = prepared.leverage_quote();
        let result = market.partial_close_leverage(
            &mut position,
            5_000,
            0,
            prepared,
            full_fee_credit(&quote),
            0,
            ProtocolAuctionSplit::default(),
            1,
            0,
            fee,
        );
        if passes {
            assert!(result.unwrap().residual > 0);
        } else {
            assert_eq!(
                result.unwrap_err(),
                error!(ErrorCode::LeveragePositionNotLiquidatable)
            );
        }
    }
}

#[test]
fn insolvent_liquidation_socializes_unrepaid_principal() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 500);
    let quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1)
        .unwrap();
    let fee_credit = full_fee_credit(&quote);
    let prepared_liquidation = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );

    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared_liquidation), quote.amount_in, fee_credit, 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();

    assert_eq!(market.debt.isolated_base_shares, 0);
    assert_eq!(position.debt_shares, 0);
    assert_eq!(position.collateral_amount, 0);
    assert!(receipt.debt_repaid < 1_000);
    assert!(receipt.principal_written_off > 0);
    assert_eq!(receipt.liquidator_amount, 0);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn zero_credit_leverage_liquidation_closes_and_socializes_the_debt() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 500);
    let receipt = market
        .liquidate_leverage_position(&mut position, None, 0, LeverageSwapFeeCredit::default(), 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();

    assert_eq!(receipt.collateral_sold, 500);
    assert_eq!(receipt.closeout_value, 0);
    assert_eq!(receipt.debt_repaid, 0);
    assert!(receipt.principal_written_off > 0);
    assert_eq!(position.collateral_amount, 0);
    assert_eq!(position.debt_shares, 0);
    assert_eq!(market.debt.isolated_base_shares, 0);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn insolvent_liquidation_pays_principal_first_and_writes_off_credited_interest() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 500);
    let surviving_position = seeded_position(&mut market, MarketAsset::Base, 333, 1_000);
    let aggregate_debt_before_accrual = market.debt.isolated_debt(MarketAsset::Base).unwrap();
    market.debt.base_borrow_index_nad = 6 * NAD as u128 / 5;
    let aggregate_debt_before = market.debt.isolated_debt(MarketAsset::Base).unwrap();
    let accrued = u64::try_from(aggregate_debt_before - aggregate_debt_before_accrual).unwrap();
    market.base_side.reserves.live_reserve += u128::from(accrued);
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    let curve_before = market.curve_reserve(MarketAsset::Base).unwrap();
    let credited_before = market.base_side.fees.ledger.credited;
    let full_repayment = market
        .debt
        .isolated_repayment_for_max(MarketAsset::Base, position.debt_shares, u64::MAX)
        .unwrap();
    let quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1)
        .unwrap();
    let repay_credit = quote.amount_out.min(full_repayment.cash_repaid);
    let principal = u64::try_from(position.debt_principal).unwrap();
    // Principal first: a recovery below principal pays no interest.
    let interest_paid = repay_credit.saturating_sub(principal);
    let principal_written_off = principal.saturating_sub(repay_credit);
    let pool_loss = full_repayment.cash_repaid - repay_credit;
    let prepared_liquidation = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );

    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared_liquidation), quote.amount_in, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();

    assert!(principal_written_off > 0);
    assert_eq!(receipt.interest_paid, interest_paid);
    assert_eq!(receipt.interest_paid, 0);
    assert_eq!(receipt.principal_written_off, principal_written_off);
    assert_eq!(market.debt.isolated_base_shares, surviving_position.debt_shares);
    // Credited interest stays with its holders; the written-off interest is
    // a pool loss together with the principal.
    assert_eq!(market.base_side.fees.ledger.credited, credited_before);
    assert_eq!(
        market.curve_reserve(MarketAsset::Base).unwrap(),
        curve_before - quote.amount_out - pool_loss
    );
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
    market.assert_market_invariants().unwrap();
}

#[test]
fn pure_unpaid_interest_writeoff_refreshes_the_stored_curve_checkpoint() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 500);
    position.debt_principal = 0;
    market.debt.isolated_base_principal = 0;
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    let quote = market
        .quote_leverage_swap(MarketAsset::Quote, position.collateral_amount, 1)
        .unwrap();
    let prepared_liquidation = prepared_leverage_swap(
        &market,
        quote,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );

    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared_liquidation), quote.amount_in, full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 1)
        .unwrap();
    assert_eq!(receipt.principal_written_off, 0);
    assert!(receipt.interest_paid > 0 && receipt.debt_repaid < 1_000);
    assert!(market.amm.concentrated_curve_cache.tail_liquidity > 0);
    assert!(market.current_concentrated_spot_price_e18().unwrap().is_some());
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn leverage_quote_is_the_same_concentrated_and_dynamic_fee_quote_as_spot() {
    let mut market = concentrated_market();
    let leverage = market.quote_leverage_swap(MarketAsset::Base, 50_000, 1).unwrap();
    let spot = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 50_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap()
    .quote;

    assert_eq!(leverage.amount_out, spot.amount_out);
    assert_eq!(leverage.amount_in_after_fee, spot.fee.amount_in_for_quote);
    assert_eq!(leverage.reserve_input_credit, spot.fee.reserve_input_credit);
    assert_eq!(leverage.end_price_e18, spot.end_price_e18);
    assert_eq!(leverage.reserve_end_price_e18, spot.reserve_end_price_e18);
    assert_eq!(leverage.fee_breakdown, spot.fee);
    assert!(leverage.fee_breakdown.divergence_surcharge_debit > 0);
}

#[test]
fn concentrated_open_leverage_checkpoints_active_hlp_exposure() {
    let scale = 1_000_000;
    let mut market = active_concentrated_hlp_market_with_decimals(6);
    let mut position = empty_position();
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Base,
        2_000 * scale,
        1,
        SwapCashPolicy::Borrow {
            asset: MarketAsset::Base,
            amount: 1_000 * scale,
        },
    );
    let quote = prepared.leverage_quote();
    let revision_before = market.curve_revision;

    let receipt = market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000 * scale,
            20_000,
            quote.amount_out,
            prepared,
            full_fee_credit(&quote),
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_hlp_combined_tracking_budget(&market, receipt.base_hlp_rebalance, receipt.quote_hlp_rebalance);
    assert_exact_concentrated_hlp_residual_exposure(&market);
    assert_final_leverage_risk_observation(&market, 1, revision_before);
}

#[test]
fn concentrated_open_leverage_uses_integrated_hlp_transition() {
    let scale = 1_000_000;
    let mut market = active_reconfigured_concentrated_hlp_market_with_decimals(6);
    let mut position = empty_position();
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Base,
        2_000 * scale,
        1,
        SwapCashPolicy::Borrow {
            asset: MarketAsset::Base,
            amount: 1_000 * scale,
        },
    );
    let quote = prepared.leverage_quote();
    let receipt = market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000 * scale,
            20_000,
            quote.amount_out,
            prepared,
            full_fee_credit(&quote),
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();
    assert!(receipt.base_hlp_rebalance.residual_exposure == 0);
    assert!(receipt.quote_hlp_rebalance.residual_exposure == 0);
    market.assert_market_invariants().unwrap();
    // The observation is the trade's end price; spot at the settled hLP point
    // agrees to one part per billion (see `assert_final_leverage_risk_observation`).
    let spot_e18 = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert_eq!(market.risk.cached_spot_base_price_e18, quote.reserve_end_price_e18);
    assert!(market.risk.cached_spot_base_price_e18.abs_diff(spot_e18) <= spot_e18.div_ceil(u128::from(NAD)));
}

#[test]
fn concentrated_leverage_liquidation_uses_the_same_integrated_transition() {
    let scale = 1_000_000;
    let mut market = active_reconfigured_concentrated_hlp_market_with_decimals(6);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 1_010 * scale);
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Quote,
        position.collateral_amount,
        2,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );
    let fee_credit = full_fee_credit(&prepared.leverage_quote());
    let measured_unwind_credit = prepared.leverage_quote().amount_in;
    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared), measured_unwind_credit, fee_credit, 0, ProtocolAuctionSplit::default(), 2)
        .unwrap();
    assert_eq!(position.debt_shares, 0);
    assert!(receipt.debt_repaid > 0);
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
    market.assert_market_invariants().unwrap();
}

#[test]
fn concentrated_socialized_loss_rebases_curve_then_restores_exact_hlp_hedges() {
    let scale = 1_000_000;
    let mut market = active_reconfigured_concentrated_hlp_market_with_decimals(6);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 100 * scale);
    let revision_before = market.curve_revision;
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Quote,
        position.collateral_amount,
        2,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );
    let fee_credit = full_fee_credit(&prepared.leverage_quote());
    let measured_unwind_credit = prepared.leverage_quote().amount_in;
    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared), measured_unwind_credit, fee_credit, 0, ProtocolAuctionSplit::default(), 2)
        .unwrap();

    assert!(receipt.principal_written_off > 0);
    assert!(market.curve_revision > revision_before);
    assert_eq!(receipt.base_hlp_rebalance.residual_exposure, 0);
    assert_eq!(receipt.quote_hlp_rebalance.residual_exposure, 0);
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
    assert!(market.current_concentrated_spot_price_e18().unwrap().is_some());
    market.assert_market_invariants().unwrap();
}

#[test]
fn compounded_fees_after_socialized_loss_preserve_junior_ownership() {
    let scale = 1_000_000;
    let mut market = active_reconfigured_concentrated_hlp_market_with_decimals(6);
    // A native 20% junior tranche, then a swap that both collects fees and
    // crystallizes bad debt. The prepared pre-loss ownership must be discarded.
    let total = market.base_side.shares.srlp_supply;
    market.tranches.enter(total / 5 - market.tranches.junior_reserve_shares, total).unwrap();
    market.synchronize_tranche_income();
    market.config.amm.compounding_fee_bps = 10_000;
    market.config.swap_fee_bps = 100;
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 100 * scale);
    let revision_before = market.curve_revision;
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Quote,
        position.collateral_amount,
        2,
        SwapCashPolicy::Liquidate {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,

        },
    );
    assert!(prepared.quote.fee.compounded_fee_debit > 0);
    let fee_credit = full_fee_credit(&prepared.leverage_quote());
    let measured_unwind_credit = prepared.leverage_quote().amount_in;
    let receipt = market
        .liquidate_leverage_position(&mut position, Some(prepared), measured_unwind_credit, fee_credit, 0, ProtocolAuctionSplit::default(), 2)
        .unwrap();

    assert!(receipt.principal_written_off > 0);
    assert!(market.curve_revision > revision_before);
    assert_eq!(receipt.base_hlp_rebalance.residual_exposure, 0);
    assert_eq!(receipt.quote_hlp_rebalance.residual_exposure, 0);
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
    assert!(market.current_concentrated_spot_price_e18().unwrap().is_some());
    market.assert_market_invariants().unwrap();
}

#[test]
fn concentrated_increase_leverage_checkpoints_active_hlp_exposure() {
    let scale = 1_000_000;
    let mut market = active_concentrated_hlp_market_with_decimals(6);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 10_000 * scale);
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Base,
        100 * scale,
        1,
        SwapCashPolicy::Borrow {
            asset: MarketAsset::Base,
            amount: 100 * scale,
        },
    );
    let quote = prepared.leverage_quote();
    let revision_before = market.curve_revision;

    let receipt = market
        .increase_leverage(
            &mut position,
            100 * scale,
            0,
            quote.amount_out,
            prepared,
            full_fee_credit(&quote),
            0,
            ProtocolAuctionSplit::default(),
            1,
            0,
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_hlp_combined_tracking_budget(&market, receipt.base_hlp_rebalance, receipt.quote_hlp_rebalance);
    assert_exact_concentrated_hlp_residual_exposure(&market);
    assert_final_leverage_risk_observation(&market, 1, revision_before);
}

/// Opening basis must describe the collateral still held: every
/// debit releases its share once, and an increase adds its commitment.
#[test]
fn resizing_keeps_margin_and_notional_on_the_collateral_held() {
    let scale = 1_000_000;
    let mut market = active_concentrated_hlp_market_with_decimals(6);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 10_000 * scale);
    position.margin_amount = 100_000;
    position.open_notional = 300_000;

    // Decrease: a tenth of the collateral leaves, so does a tenth of the basis.
    let mut prepared = prepare_leverage_swap_with_policy(&mut market, MarketAsset::Quote, 1_000 * scale, 1,
        SwapCashPolicy::Decrease { debt_asset: MarketAsset::Base, debt_shares: position.debt_shares,
            debt_principal: position.debt_principal });
    let quote = prepared.leverage_quote();
    market.decrease_leverage(&mut position, 1_000 * scale, 0, u64::MAX, &mut prepared, full_fee_credit(&quote), 0,
        ProtocolAuctionSplit::default(), 1, 0, LeverageCollateralFee::default()).unwrap();
    assert_eq!(position.collateral_amount, 9_000 * scale);
    assert_eq!((position.margin_amount, position.open_notional), (90_000, 270_000));

    // Increase: the borrowed amount and committed margin join the basis.
    let prepared = prepare_leverage_swap_with_policy(&mut market, MarketAsset::Base, 100 * scale, 1,
        SwapCashPolicy::Borrow { asset: MarketAsset::Base, amount: 100 * scale });
    let quote = prepared.leverage_quote();
    market.increase_leverage(&mut position, 100 * scale, 0, quote.amount_out, prepared, full_fee_credit(&quote), 0,
        ProtocolAuctionSplit::default(), 1, 0, LeverageCollateralFee::default()).unwrap();
    assert_eq!((position.margin_amount, position.open_notional), (90_000, 270_000 + 100 * scale));

    // A partial liquidation debits collateral through the same writer: a
    // 1,000 -> 100 collateral debit keeps 10% of the basis.
    let mut small = seeded_position(&mut market, MarketAsset::Base, 10, 1_000);
    small.margin_amount = 100_000;
    small.open_notional = 200_000;
    let mut split = small.clone();
    split.margin_amount = 17;
    split.open_notional = 39;
    for _ in 0..100 {
        split.debit_collateral(1).unwrap();
    }
    assert_eq!((split.margin_amount, split.open_notional), (15, 35));
    market.reduce_leverage_collateral(&mut small, 900).unwrap();
    assert_eq!((small.collateral_amount, small.margin_amount, small.open_notional), (100, 10_000, 20_000));
}

#[test]
fn concentrated_decrease_leverage_checkpoints_active_hlp_exposure() {
    let scale = 1_000_000;
    let mut market = active_concentrated_hlp_market_with_decimals(6);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 10_000 * scale);
    let mut prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Quote,
        100 * scale,
        1,
        SwapCashPolicy::Decrease {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,
        },
    );
    let quote = prepared.leverage_quote();
    let revision_before = market.curve_revision;

    let receipt = market
        .decrease_leverage(
            &mut position,
            100 * scale,
            0,
            0,
            &mut prepared,
            full_fee_credit(&quote),
            0,
            ProtocolAuctionSplit::default(),
            1,
            0,
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_hlp_combined_tracking_budget(&market, receipt.base_hlp_rebalance, receipt.quote_hlp_rebalance);
    assert_exact_concentrated_hlp_residual_exposure(&market);
    assert_final_leverage_risk_observation(&market, 1, revision_before);
}

#[test]
fn concentrated_close_leverage_checkpoints_active_hlp_exposure() {
    let scale = 1_000_000;
    let mut market = active_concentrated_hlp_market_with_decimals(6);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000 * scale, 2_000 * scale);
    let prepared = prepare_leverage_swap_with_policy(
        &mut market,
        MarketAsset::Quote,
        position.collateral_amount,
        1,
        SwapCashPolicy::Close {
            debt_asset: MarketAsset::Base,
            debt_shares: position.debt_shares,
            debt_principal: position.debt_principal,
            shares_to_burn: position.debt_shares,
            full: true,
        },
    );
    let quote = prepared.leverage_quote();
    let revision_before = market.curve_revision;

    let receipt = market
        .close_leverage(
            &mut position,
            0,
            prepared,
            full_fee_credit(&quote),
            0,
            ProtocolAuctionSplit::default(),
            1,
            LeverageCollateralFee::default(),
        )
        .unwrap();

    assert_hlp_combined_tracking_budget(&market, receipt.base_hlp_rebalance, receipt.quote_hlp_rebalance);
    assert_exact_concentrated_hlp_residual_exposure(&market);
    assert_final_leverage_risk_observation(&market, 1, revision_before);
}

#[test]
fn next_risk_refresh_integrates_the_post_leverage_mark() {
    let mut market = concentrated_market();
    market.config.ema_half_life_ms = MIN_HALF_LIFE_MS;
    market.config.directional_ema_half_life_ms = MIN_HALF_LIFE_MS;
    market.config.curve_depth_ema_half_life_ms = MIN_HALF_LIFE_MS;
    market.observe_current_risk(1).unwrap();
    let risk_before_leverage = market.risk;
    let mut position = empty_position();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 19_000, 2).unwrap();

    market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            9_500,
            20_000,
            quote.amount_out,
            prepared_leverage_swap(
                &market,
                quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 9_500,
                },
            ),
            full_fee_credit(&quote),
            0,
            2,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();

    let post_leverage_mark = market.risk.cached_spot_base_price_e18;
    assert_ne!(post_leverage_mark, risk_before_leverage.cached_spot_base_price_e18);
    assert_eq!(market.risk.last_snapshot_slot, 2);
    assert!(market.curve_revision > market.risk_revision);

    let mut expected = market.clone();
    expected.observe_current_risk(3).unwrap();

    let mut stale_pre_leverage_observation = market.clone();
    stale_pre_leverage_observation.risk = risk_before_leverage;
    stale_pre_leverage_observation.observe_current_risk(3).unwrap();
    assert_ne!(
        expected.risk.base_price_ema_e18,
        stale_pre_leverage_observation.risk.base_price_ema_e18
    );

    market.observe_current_risk(3).unwrap();
    assert_eq!(market.risk, expected.risk);
    assert_eq!(market.risk_revision, market.curve_revision);
}

#[test]
fn concentrated_swap_repairs_worsening_stale_hlp_exposure_atomically() {
    let mut market = active_concentrated_hlp_market();
    market.base_hlp_vault.residual_exposure = 1;
    let mut prepared = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 50_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    prepared
        .finalize_state(&mut market, 1, 0, ProtocolAuctionSplit::default())
        .unwrap();
    assert_eq!(market.base_hlp_vault.residual_exposure, 0);
    assert_eq!(market.quote_hlp_vault.residual_exposure, 0);
    market.assert_market_invariants().unwrap();
}

#[test]
fn leverage_execution_rejects_a_tampered_internal_quote() {
    let mut market = concentrated_market();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 50_000, 1).unwrap();

    let mut wrong_direction = quote;
    wrong_direction.asset_in = MarketAsset::Quote.code();
    assert!(market
        .validate_leverage_swap_quote(wrong_direction, MarketAsset::Base, 1, 0)
        .is_err());

    let mut stale_slot = quote;
    stale_slot.quoted_slot = 2;
    assert!(market
        .validate_leverage_swap_quote(stale_slot, MarketAsset::Base, 1, 0)
        .is_err());

    let mut broken_fee_identity = quote;
    broken_fee_identity.reserve_input_credit += 1;
    assert!(market
        .validate_leverage_swap_quote(broken_fee_identity, MarketAsset::Base, 1, 0)
        .is_err());

    market.amm.retain_dynamic_surcharge = !market.amm.retain_dynamic_surcharge;
    assert!(market
        .validate_leverage_swap_quote(quote, MarketAsset::Base, 1, 0)
        .is_err());
}

#[test]
fn distributed_leverage_surcharge_is_all_lp_owned() {
    let mut market = concentrated_market();
    market.amm.retain_dynamic_surcharge = false;
    let quote = market.quote_leverage_swap(MarketAsset::Base, 50_000, 1).unwrap();
    let fee_credit = full_fee_credit(&quote);
    let mut prepared = prepared_leverage_swap(&market, quote, SwapCashPolicy::Spot);
    prepared
        .apply(
            &mut market,
            SwapCashPolicy::Spot,
            fee_credit,
            1,
            0,
            ProtocolAuctionSplit::default(),
            None,
        )
        .unwrap();

    assert!(quote.fee_breakdown.distributed_surcharge_debit > 0);
    assert_eq!(
        market.base_side.fees.swap_fee_custody_balance,
        quote.fee_breakdown.claimable_fee_debit
    );
    assert_eq!(
        market.base_side.fees.swap_fee_liability + market.base_side.fees.unallocated_swap_fee_liability,
        quote.fee_breakdown.claimable_fee_debit
    );
}

#[test]
fn leverage_operation_advances_the_controller_before_freezing_its_quote() {
    let mut market = concentrated_market();
    market.config.amm.adjustment_step_nad = NAD / 100;
    market.amm.last_observation_slot = 2;
    market.amm.last_adjustment_slot = 1;
    let center_before = market.amm.center_price_e18;
    // The controller follows the EMA only toward executable spot, so a buy
    // first lifts spot above the center.
    let mut buy = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote,
        reserve_credit: 50_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    buy.finalize_state(&mut market, 2, 0, ProtocolAuctionSplit::default())
        .unwrap();
    assert!(
        market.current_concentrated_spot_price_e18().unwrap().unwrap() > center_before + center_before / 50
    );
    market.amm.price_ema_e18 = 2 * PRICE_SCALE;
    market.amm.protected_floor_per_share_nad = 0;

    // The buy's slot already made its one controller decision, so
    // the next operation, one slot later, moves the center.
    market.prepare_amm_for_swap(3).unwrap();
    assert!(market.advance_one_amm_controller_target(3).unwrap());
    assert!(market.amm.center_price_e18 > center_before);

    let admitted_center = market.amm.center_price_e18;
    let probe_price = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    market.finalize_amm_trade(probe_price, probe_price, 3).unwrap();

    // The lazy controller runs before the leverage quote. Finalization cannot
    // move the curve again inside the same operation.
    assert_eq!(market.amm.center_price_e18, admitted_center);
    assert!(market.amm.retention_target_stale);
}

#[test]
fn shared_swap_matches_spot_with_the_same_borrow_cash_and_debt() {
    let bytes = |market: &Market| {
        let mut data = Vec::new();
        market.try_serialize(&mut data).unwrap();
        data
    };
    for concentrated in [false, true] {
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            for fee_mode in [
                crate::state::SWAP_FEE_COLLECT_INPUT_ASSET,
                crate::state::SWAP_FEE_COLLECT_QUOTE_ONLY,
            ] {
                let mut financed = if concentrated {
                    concentrated_market()
                } else {
                    test_market(1_000_000, 1_000_000)
                };
                financed.config.swap_fee_bps = 100;
                financed.config.amm.compounding_fee_bps = 4_000;
                financed.config.amm.swap_fee_collect_mode = fee_mode;
                financed.debt.base_last_accrual_slot = 1;
                financed.debt.quote_last_accrual_slot = 1;
                // The instruction's accrual records the slot principal before any change.
                financed.record_slot_principal(1);
                let mut spot = financed.clone();
                // Apply the same borrowing before the spot entry point. At this
                // slot it changes cash and debt, but not executable principal.
                spot.debit_leverage_cash(asset, 1_000).unwrap();
                spot.add_isolated_borrow_debt(asset, 1_000).unwrap();
                let request = SwapRequest {
                    current_slot: 1,
                    current_unix_timestamp: 0,
                    asset_in: asset,
                    reserve_credit: 20_000,
                    protocol_fee_bps: 0,
                };
                let policy = SwapCashPolicy::Borrow { asset, amount: 1_000 };
                let mut financed_plan = request.prepare_with_cash_policy(&mut financed, policy).unwrap();
                let mut spot_plan = request.prepare(&mut spot).unwrap();
                assert_eq!(financed_plan.quote, spot_plan.quote);
                let credit = full_fee_credit(&financed_plan.leverage_quote());
                let financed_receipt = financed_plan
                    .apply(
                        &mut financed,
                        policy,
                        credit,
                        1,
                        0,
                        ProtocolAuctionSplit::default(),
                        None,
                    )
                    .unwrap();
                let spot_receipt = spot_plan
                    .finalize_state(&mut spot, 1, 0, ProtocolAuctionSplit::default())
                    .unwrap();
                assert_eq!(bytes(&financed), bytes(&spot));
                assert_eq!(financed_receipt.fees, spot_receipt.fees);
                assert_eq!(financed_receipt.base_rebalance, spot_receipt.base_rebalance);
                assert_eq!(financed_receipt.quote_rebalance, spot_receipt.quote_rebalance);
            }
        }
    }
}

#[test]
fn shared_swap_rejects_wrong_context_and_cannot_be_applied_twice() {
    let bytes = |market: &Market| {
        let mut data = Vec::new();
        market.try_serialize(&mut data).unwrap();
        data
    };
    let mut market = concentrated_market();
    let mut prepared = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 20_000,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    let credit = full_fee_credit(&prepared.leverage_quote());
    let before = bytes(&market);
    assert!(prepared
        .apply(
            &mut market,
            SwapCashPolicy::Borrow {
                asset: MarketAsset::Base,
                amount: 1
            },
            credit,
            1,
            0,
            ProtocolAuctionSplit::default(),
            None
        )
        .is_err());
    assert_eq!(bytes(&market), before);
    assert!(prepared
        .finalize_state(&mut market, 2, 0, ProtocolAuctionSplit::default())
        .is_err());
    assert_eq!(bytes(&market), before);
    prepared
        .finalize_state(&mut market, 1, 0, ProtocolAuctionSplit::default())
        .unwrap();
    assert_eq!(market.amm.last_trade_price_e18, market.risk.cached_spot_base_price_e18);
    let settled = bytes(&market);
    assert!(prepared
        .finalize_state(&mut market, 1, 0, ProtocolAuctionSplit::default())
        .is_err());
    assert_eq!(bytes(&market), settled);
}

#[test]
fn margin_donation_can_partially_rescue_an_unhealthy_position_and_fully_repay() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(1_000_000, 1_000_000);
        let mut position = seeded_position(&mut market, asset, 1_000, 800);
        let collateral = position.collateral_amount;
        let receipt = market.add_leverage_margin(&mut position, 1, 1, LeverageCollateralFee::default()).unwrap();
        assert_eq!(receipt.debt_amount, 999);
        assert_eq!(position.collateral_amount, collateral);
        let receipt = market.add_leverage_margin(&mut position, 999, 1, LeverageCollateralFee::default()).unwrap();
        assert_eq!(receipt.debt_amount, 0);
        assert_eq!(position.debt_shares, 0);
        assert_eq!(position.debt_principal, 0);
        assert_eq!(position.collateral_amount, collateral);
        market.assert_virtual_reserve_invariant(asset).unwrap();
        market.assert_virtual_reserve_invariant(asset.opposite()).unwrap();
    }
}

#[test]
fn repayment_without_sale_quote_preserves_collateral_and_ledgers() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 1_000, 800);
    let receipt = market.repay_leverage_debt(&mut position, 100, 1).unwrap();
    assert_eq!(receipt.closeout_value, 0);
    assert_eq!(receipt.debt_amount, 900);
    assert_eq!(position.collateral_amount, 800);
    market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
}

#[test]
fn protection_snapshot_matches_full_update_closeout_with_active_hlp() {
    let mut market = test_market(100_000_000, 200_000_000);
    market.deposit_single_sided(MarketAsset::Base, 1_000_000, 1).unwrap();
    let position = seeded_position(&mut market, MarketAsset::Quote, 1_000, 2_000);
    for slot in [1, 100, 100_000] {
        let mut snapshot = market.clone();
        snapshot.prepare_position_protection_snapshot(slot).unwrap();
        let mut full = market.clone();
        full.accrue_interest_to_slot(slot).unwrap();
        full.advance_amm_clock(slot).unwrap();
        full.checkpoint_hlp_vaults().unwrap();
        full.refresh_risk_at_slot(slot).unwrap();
        assert_eq!(position.debt_amount(&snapshot.debt).unwrap(), position.debt_amount(&full.debt).unwrap());
        assert_eq!(snapshot.leverage_closeout_value_at_time(&position, slot, 0).unwrap(),
            full.leverage_closeout_value_at_time(&position, slot, 0).unwrap());
    }
}

#[test]
fn protection_snapshot_refreshes_symmetric_ema_after_either_swap_direction() {
    for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = test_market(1_000_000, 1_000_000);
        market.config.ema_half_life_ms = 60_000;
        let position = seeded_position(&mut market, MarketAsset::Quote, 900, 1_000);
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: 100_000,
            protocol_fee_bps: 0,
        };
        let mut prepared = request.prepare(&mut market).unwrap();
        let quote = prepared.leverage_quote();
        prepared
            .apply(
                &mut market,
                SwapCashPolicy::Spot,
                full_fee_credit(&quote),
                1,
                0,
                ProtocolAuctionSplit::default(),
                None,
            )
            .unwrap();

        let slot = 10_000;
        let mut expected = market.clone();
        expected.accrue_interest_to_slot(slot).unwrap();
        expected.advance_amm_clock(slot).unwrap();
        expected.refresh_risk_at_slot(slot).unwrap();
        let expected_health = expected
            .leverage_reference_protection_health(&position, position.collateral_amount)
            .unwrap();
        let stale_health = market
            .leverage_reference_protection_health(&position, position.collateral_amount)
            .unwrap();
        assert_ne!(stale_health, expected_health, "asset_in={asset_in:?}");

        let mut snapshot = market.clone();
        snapshot.prepare_position_protection_snapshot(slot).unwrap();
        assert_eq!(snapshot.risk, expected.risk, "asset_in={asset_in:?}");
        assert_eq!(
            snapshot
                .leverage_reference_protection_health(&position, position.collateral_amount)
                .unwrap(),
            expected_health,
            "asset_in={asset_in:?}",
        );
    }
}

#[test]
fn close_and_decrease_preflight_count_only_cash_after_principal_netting() {
    for is_close in [true, false] {
        let mut market = test_market(1_000, 1_000);
        let position = seeded_position(&mut market, MarketAsset::Quote, 100, 125);
        // A separate receivable-backed loan leaves little physical cash on
        // the debt side while the position's principal still nets internally.
        market.debt.fixed_quote_shares = 880;
        market.debt.fixed_quote_principal = 880;
        market.quote_side.reserves.cash_reserve = 20;
        market.assert_market_invariants().unwrap();
        let request = SwapRequest {
            current_slot: 1,
            current_unix_timestamp: 0,
            asset_in: MarketAsset::Base,
            reserve_credit: 125,
            protocol_fee_bps: 0,
        };
        let policy = if is_close {
            SwapCashPolicy::Close {
                debt_asset: MarketAsset::Quote,
                debt_shares: position.debt_shares,
                debt_principal: position.debt_principal,
                shares_to_burn: position.debt_shares,
                full: true,
            }
        } else {
            SwapCashPolicy::Decrease {
                debt_asset: MarketAsset::Quote,
                debt_shares: position.debt_shares,
                debt_principal: position.debt_principal,
            }
        };
        let mut prepared = request.prepare_with_cash_policy(&mut market, policy).unwrap();
        let quote = prepared.leverage_quote();
        assert!(quote.gross_amount_out > market.quote_side.reserves.cash_reserve);
        prepared
            .apply(
                &mut market,
                policy,
                full_fee_credit(&quote),
                1,
                0,
                ProtocolAuctionSplit::default(),
                None,
            )
            .unwrap();
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn repayment_finalization_matches_full_curve_checkpoint() {
    for concentrated in [false, true] {
        for active_hlp in [false, true] {
            for slot in [1, 100, 100_000] {
                let mut market = if concentrated {
                    concentrated_market()
                } else {
                    test_market(1_000_000, 1_000_000)
                };
                if active_hlp {
                    market.deposit_single_sided(MarketAsset::Base, 100_000, 1).unwrap();
                }
                let mut position = seeded_position(&mut market, MarketAsset::Quote, 10_000, 20_000);
                market.finalize_amm_transition_and_observe_risk(1).unwrap();
                let mut protection_market = market.clone();
                let mut protection_position = position.clone();
                let before_accrual = protection_market.integrated_curve_state_nad().unwrap();
                let published_cache = protection_market.amm.concentrated_curve_cache;
                market.prepare_leverage_margin_operation(slot).unwrap();
                let revision = market.curve_revision;
                market.repay_leverage_debt(&mut position, 500, slot).unwrap();
                assert_eq!(market.curve_revision, revision + 1);
                assert_eq!(market.risk_revision, market.curve_revision);
                let mut full = market.clone();
                full.finalize_amm_transition_and_observe_risk(slot).unwrap();
                assert_eq!(market.amm, full.amm, "concentrated={concentrated}, hlp={active_hlp}, slot={slot}");
                assert_eq!(market.risk, full.risk);
                protection_market.prepare_leverage_margin_operation(slot).unwrap();
                protection_market.repay_leverage_debt_from_curve(&mut protection_position, 500, slot, Some(before_accrual)).unwrap();
                assert_eq!(protection_position.try_to_vec().unwrap(), position.try_to_vec().unwrap());
                assert_eq!(protection_market.curve_revision, market.curve_revision);
                assert_eq!(protection_market.risk_revision, protection_market.curve_revision);
                if before_accrual == protection_market.integrated_curve_state_nad().unwrap() {
                    assert_eq!(protection_market.amm.concentrated_curve_cache, published_cache);
                } else {
                    // Accrued hLP funding moved the curve point: use the full
                    // checkpoint, including depth and protected-floor changes.
                    assert_eq!(protection_market.amm, full.amm);
                    assert_eq!(protection_market.risk, full.risk);
                }
                assert_eq!(protection_market.risk.cached_spot_base_price_e18,
                    protection_market.current_concentrated_spot_price_e18().unwrap().unwrap());
                market.assert_virtual_reserve_invariant(MarketAsset::Base).unwrap();
                market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
            }
        }
    }
}

#[test]
fn protection_closeout_matches_full_swap_quote_across_fee_modes() {
    for lambda in [0, 2500, 5000, 9999] {
    for concentrated in [false, true] {
        for fee_mode in [crate::state::SWAP_FEE_COLLECT_INPUT_ASSET,
            crate::state::SWAP_FEE_COLLECT_BASE_ONLY, crate::state::SWAP_FEE_COLLECT_QUOTE_ONLY] {
            for compounding in [0, 5_000, 10_000] {
                let mut market = if concentrated { concentrated_market() } else { test_market(1_000_000, 1_000_000) };
                market.config.swap_fee_bps = 30;
                market.config.amm.swap_fee_collect_mode = fee_mode;
                market.config.amm.compounding_fee_bps = compounding;
                market.deposit_single_sided(MarketAsset::Base, 100_000, 1).unwrap();
                market.finalize_amm_transition_and_observe_risk(1).unwrap();
                market.oracle.policy = OraclePolicy {lambda_bps: lambda, adjustment_cap_nad: 2*NAD,
                    ..OraclePolicy::default()};
                market.oracle.runtime = RuntimePricing::bind(market.oracle.policy, OracleObservation {
                    price_e18: 3 * PRICE_SCALE / 2, ..OracleObservation::default()
                });
                for asset in [MarketAsset::Base, MarketAsset::Quote] {
                    let position = seeded_position(&mut market, asset, 1_000, 2_000);
                    market.prepare_position_protection_snapshot(100_000).unwrap();
                    for timestamp in [0, 86_400] {
                        assert_eq!(market.leverage_protection_closeout_value(&position, 100_000, timestamp).unwrap(),
                            market.leverage_closeout_value_at_time(&position, 100_000, timestamp).unwrap());
                    }
                }
            }
        }
    }
}

}

#[test]
fn interest_can_be_repaid_in_a_swap_with_zero_starting_cash() {
    // Paid interest stays in reserve cash; only its protocol share leaves it.
    // With no protocol markup a repayment needs no starting cash. With a
    // markup and no cash for its share, the swap is refused at preparation.
    for markup in [0_u16, 2_000] {
        for debt_asset in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = test_market(10_000, 10_000);
            market.protocol_interest_markup_bps = markup;
            let shares = market.debt.add_isolated_debt(debt_asset, 900).unwrap();
            match debt_asset {
                MarketAsset::Base => market.debt.base_borrow_index_nad = (NAD as u128) * 2,
                MarketAsset::Quote => market.debt.quote_borrow_index_nad = (NAD as u128) * 2,
            }
            // 900 isolated principal + 9,100 fixed principal use all cash.
            match debt_asset {
                MarketAsset::Base => { market.debt.fixed_base_shares = 4_550; market.debt.fixed_base_principal = 9_100; }
                MarketAsset::Quote => { market.debt.fixed_quote_shares = 4_550; market.debt.fixed_quote_principal = 9_100; }
            }
            market.side_mut(debt_asset).reserves.cash_reserve -= 10_000;
            let unpaid = market.public_unpaid_interest(debt_asset).unwrap();
            market.side_mut(debt_asset).reserves.live_reserve += unpaid;
            market.recognize_accrued_interest(debt_asset).unwrap();
            assert_eq!(market.side(debt_asset).reserves.cash_reserve, 0);
            market.assert_market_invariants().unwrap();
            let curve_before = market.curve_reserve(debt_asset).unwrap();
            let policy = SwapCashPolicy::Decrease { debt_asset, debt_shares: shares, debt_principal: 900 };
            // Output is 100, an exact two-atom debt-share repayment. An odd
            // output would leave one real owner-surplus atom needing cash.
            let request = SwapRequest { current_slot: 0, current_unix_timestamp: 0,
                asset_in: debt_asset.opposite(), reserve_credit: 102, protocol_fee_bps: 0 };
            if markup > 0 {
                assert_eq!(
                    request.prepare_with_cash_policy(&mut market.clone(), policy).unwrap_err(),
                    error!(ErrorCode::InsufficientLiquidity)
                );
                continue;
            }
            let mut prepared = request.prepare_with_cash_policy(&mut market, policy).unwrap();
            assert_eq!(prepared.quote.amount_out, 100);
            let quote = prepared.leverage_quote();
            let fees = LeverageSwapFeeCredit::from_total_actual_credit(&quote, prepared.quote.fee.claimable_fee_debit).unwrap();
            let result = prepared.apply(&mut market, policy, fees, 0, 0, ProtocolAuctionSplit::default(), None).unwrap();
            assert!(result.lifecycle.clearance.interest_paid > 0);
            assert_eq!(result.lifecycle.protocol_paid, 0);
            assert_eq!(market.side(debt_asset).reserves.cash_reserve, 0);
            assert_eq!(market.curve_reserve(debt_asset).unwrap(), curve_before - 100);
            market.assert_market_invariants().unwrap();
        }
    }
}

#[test]
fn open_leverage_receipt_reports_rounded_up_share_debt() {
    let mut market = test_market(1_000_000, 1_000_000);
    // At a 2.1 borrow index, 1,000 borrowed atoms mint ceil(1,000 / 2.1)
    // shares whose canonical debt exceeds the principal.
    market.debt.base_borrow_index_nad = 2_100_000_000;
    let mut position = empty_position();
    let quote = market.quote_leverage_swap(MarketAsset::Base, 2_000, 1).unwrap();
    let fee_credit = full_fee_credit(&quote);
    let receipt = market
        .open_leverage(
            &mut position,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::default(),
            0,
            MarketAsset::Base,
            1_000,
            20_000,
            quote.amount_out,
            prepared_leverage_swap(
                &market,
                quote,
                SwapCashPolicy::Borrow {
                    asset: MarketAsset::Base,
                    amount: 1_000,
                },
            ),
            fee_credit,
            0,
            1,
            255,
            0,
            ProtocolAuctionSplit::default(),
            LeverageCollateralFee::default(),
        )
        .unwrap();
    let canonical = position.debt_amount(&market.debt).unwrap();
    assert!(canonical > receipt.borrowed_amount);
    assert_eq!(receipt.debt_amount, canonical);
    assert_eq!(receipt.equity, receipt.closeout_value - canonical);
}

#[test]
fn reborrowing_a_repaid_position_drops_its_old_referral() {
    let mut market = test_market(1_000_000, 1_000_000);
    let mut position = seeded_position(&mut market, MarketAsset::Base, 100, 1_000);
    position.referral_partner = Pubkey::new_unique();
    position.referral_interest_share_bps = 2_500;
    market.repay_leverage_debt(&mut position, 100, 0).unwrap();
    assert_eq!(position.debt_shares, 0);
    let quote = market.quote_leverage_swap(MarketAsset::Base, 10, 0).unwrap();
    let prepared = prepared_leverage_swap(&market, quote, SwapCashPolicy::Borrow { asset: MarketAsset::Base, amount: 10 });
    market.increase_leverage(&mut position, 10, 0, quote.amount_out, prepared,
        full_fee_credit(&quote), 0, ProtocolAuctionSplit::default(), 0, 0, LeverageCollateralFee::default()).unwrap();
    assert!(position.debt_shares > 0);
    assert_eq!(position.referral_partner, Pubkey::default());
    assert_eq!(position.referral_interest_share_bps, 0);
}

/// A $1M-per-side pool at price 1 that is the collateral's only market:
/// 30 bps fee, one-minute EMAs, plain constant product.
fn sole_market_pool() -> Market {
    let side = 1_000_000 * 1_000_000;
    let mut market = test_market(side, side);
    market.base_side.asset_decimals = 6;
    market.quote_side.asset_decimals = 6;
    market.config.swap_fee_bps = 30;
    market.config.ema_half_life_ms = 60_000;
    market.config.directional_ema_half_life_ms = 60_000;
    market.config.curve_depth_ema_half_life_ms = 60_000;
    market.config.amm.peak_amplification_nad = NAD;
    *market.amm = AmmState::default();
    market.risk = Risk::default();
    market.prepare_amm_for_swap(1).unwrap();
    market.refresh_risk().unwrap();
    market
}

/// Opens a long (Base collateral, Quote debt) through the real transition,
/// prepared as the instruction prepares it. `margin_tokens` is whole tokens.
fn open_sole_market_long(market: &mut Market, margin_tokens: u64, multiplier_bps: u64, slot: u64) -> Result<LeveragePosition> {
    let margin = margin_tokens * 1_000_000;
    let borrowed = leverage_debt_from_margin(margin, multiplier_bps)?;
    let policy = SwapCashPolicy::Borrow {
        asset: MarketAsset::Quote,
        amount: borrowed,
    };
    let mut trial = market.clone();
    let prepared = SwapRequest {
        current_slot: slot,
        current_unix_timestamp: sole_market_time(slot),
        asset_in: MarketAsset::Quote,
        reserve_credit: margin + borrowed,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(&mut trial, policy)?;
    let quote = prepared.leverage_quote();
    let mut position = empty_position();
    trial.open_leverage(
        &mut position,
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::new_unique(),
        Pubkey::default(),
        0,
        MarketAsset::Quote,
        margin,
        multiplier_bps,
        quote.amount_out,
        prepared,
        full_fee_credit(&quote),
        sole_market_time(slot),
        slot,
        255,
        0,
        ProtocolAuctionSplit::default(),
        LeverageCollateralFee::default(),
    )?;
    *market = trial;
    Ok(position)
}

fn sole_market_time(slot: u64) -> i64 {
    (slot * crate::constants::TARGET_MS_PER_SLOT / 1_000) as i64
}

#[test]
fn an_opening_must_be_repayable_by_selling_its_collateral_at_the_ema_price() {
    // A worst case: 1.44x on a notional of 150% of a side passed the
    // flat-EMA and live-curve checks, but selling its collateral at the EMA
    // price, with impact, repaid about 81% of its debt.
    let mut market = sole_market_pool();
    assert_eq!(
        open_sole_market_long(&mut market, 1_038_350, 14_446, 2).map(drop).unwrap_err(),
        ErrorCode::LeverageInitialMarginTooLow.into()
    );
    // Less leverage on the same margin is repayable at the EMA price.
    let position = open_sole_market_long(&mut market, 1_038_350, 13_000, 2).unwrap();
    let sale = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: position.collateral_amount,
        protocol_fee_bps: 0,
    }
    .quote_ema_liquidation(&market, &mut None, &mut Default::default())
    .unwrap();
    assert!(sale.amount_out > position.debt_amount(&market.debt).unwrap());
    // A position of a tenth of a side keeps its leverage.
    let mut small = sole_market_pool();
    open_sole_market_long(&mut small, 22_222, 45_000, 2).unwrap();
}

#[test]
fn split_positions_sell_after_the_sides_other_leverage_collateral() {
    // Two halves of the 1.44x worst case, each opened at the most
    // leverage the program admits. Each half's collateral sells at the EMA
    // price after the side's other leverage collateral, so the pair stays
    // repayable as one position would. Judged one by one, the halves carried
    // the whole position's shortfall.
    let mut market = sole_market_pool();
    let (mut debt, mut collateral) = (0, 0);
    for _ in 0..2 {
        let (mut admitted, mut refused) = (10_000_u64, 100_000_u64);
        while refused - admitted > 1 {
            let multiplier = (admitted + refused) / 2;
            match open_sole_market_long(&mut market.clone(), 750_000 * 10_000 / multiplier, multiplier, 2) {
                Ok(_) => admitted = multiplier,
                Err(_) => refused = multiplier,
            }
        }
        let position = open_sole_market_long(&mut market, 750_000 * 10_000 / admitted, admitted, 2).unwrap();
        debt += position.debt_amount(&market.debt).unwrap();
        collateral += position.collateral_amount;
    }
    let sale = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: collateral,
        protocol_fee_bps: 0,
    }
    .quote_ema_liquidation(&market, &mut None, &mut Default::default())
    .unwrap();
    assert!(sale.amount_out > debt);
}

#[test]
fn dust_other_collateral_that_sells_for_nothing_does_not_block_entries() {
    // One atom of the side's other leverage collateral sells for zero atoms on
    // the EMA reference curve. It is worth nothing, so an honest opening goes
    // ahead instead of failing on that sale.
    let mut market = sole_market_pool();
    market.debt.leverage_base_collateral += 1;
    let dust_sale = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 1,
        protocol_fee_bps: 0,
    }
    .quote_ema_liquidation(&market, &mut None, &mut Default::default())
    .map(|quote| quote.amount_out);
    assert_eq!(dust_sale.unwrap_err(), ErrorCode::InsufficientOutputAmount.into());
    open_sole_market_long(&mut market, 10_000, 20_000, 2).unwrap();
}

#[test]
fn a_debt_free_position_adds_wallet_funds_without_an_ema_sale() {
    // A repaid position's collateral is not in the side's exposure, and it has
    // nothing to repay, so a wallet-only add at 1x skips the EMA-curve sale.
    let mut market = sole_market_pool();
    let mut position = open_sole_market_long(&mut market, 10_000, 20_000, 2).unwrap();
    let owed = position.debt_amount(&market.debt).unwrap();
    market.repay_leverage_debt(&mut position, owed, 2).unwrap();
    assert_eq!(market.leverage_collateral_exposure(MarketAsset::Base), 0);
    let margin = 1_000 * 1_000_000;
    let prepared = SwapRequest {
        current_slot: 2,
        current_unix_timestamp: sole_market_time(2),
        asset_in: MarketAsset::Quote,
        reserve_credit: margin,
        protocol_fee_bps: 0,
    }
    .prepare_with_cash_policy(&mut market, SwapCashPolicy::Spot)
    .unwrap();
    let quote = prepared.leverage_quote();
    market
        .increase_leverage(&mut position, 0, margin, quote.amount_out, prepared, full_fee_credit(&quote), 0,
            ProtocolAuctionSplit::default(), 2, sole_market_time(2), LeverageCollateralFee::default())
        .unwrap();
    assert_eq!(position.debt_shares, 0);
}

#[test]
fn depth_the_admission_ema_has_not_admitted_cannot_underwrite_entry() {
    // Liquidity added ten minutes earlier is in the settlement depth (a
    // one-minute EMA) but not yet in the admission depth (at least six hours).
    // Opening on it, then selling a bag back and withdrawing the liquidity,
    // left a shortfall of 137,542 when the sale was priced at the settlement
    // depth.
    let mut market = sole_market_pool();
    let deposited = 2;
    market.accrue_interest_to_slot(deposited).unwrap();
    market.prepare_amm_for_swap(deposited).unwrap();
    market.update_at_slot(deposited).unwrap();
    let side = 1_000_000 * 1_000_000;
    market.add_liquidity(side, side).unwrap();
    market.finalize_amm_transition_and_observe_risk(deposited).unwrap();
    let opened = deposited + 10 * 60 * 1_000 / crate::constants::TARGET_MS_PER_SLOT;
    market.update_at_slot(opened).unwrap();
    let risk = market.current_risk().unwrap();
    assert!(risk.pessimistic_depth_nad() < risk.settlement_depth_nad());
    assert_eq!(
        open_sole_market_long(&mut market, 902_093, 16_628, opened).map(drop).unwrap_err(),
        ErrorCode::LeverageInitialMarginTooLow.into()
    );
}
