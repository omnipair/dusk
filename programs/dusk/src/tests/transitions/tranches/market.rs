use super::*;
use crate::constants::{NAD, PRICE_SCALE};

fn market() -> Market {
    let mut market = Market::current_layout();
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.amm.launch_reference_price_e18 = PRICE_SCALE;
    market.add_liquidity(100_000, 100_000).unwrap();
    let extra = 20_000 - market.tranches.junior_reserve_shares;
    market.tranches.enter(extra, 100_000).unwrap();
    market.synchronize_tranche_income();
    for side in [&mut market.base_side, &mut market.quote_side] { side.reserves.cash_reserve = 20_000; }
    market.debt.fixed_base_shares = 80_000;
    market.debt.fixed_quote_shares = 80_000;
    market.debt.fixed_base_principal = 80_000;
    market.debt.fixed_quote_principal = 80_000;
    market
}

#[test]
fn one_shared_junior_budget_produces_reference_signal_on_both_sides() {
    let market = market();
    assert_eq!(
        market.tranche_rate_inputs().unwrap(),
        [RiskRateInput {
            signal_nad: Some(50_000_000),
            utilization_bps: 8_000,
        }; 2]
    );
    assert_eq!(market.funded_reserve_value().unwrap(), market.normalize_amount(200_000, 0).unwrap());
}

#[test]
fn hlp_only_funding_prices_shared_junior_coverage_without_using_public_cash() {
    let mut market = market();
    // Replace the quote public debt with the same amount of indexed hLP funding.
    market.debt.fixed_quote_shares = 0;
    market.debt.fixed_quote_principal = 0;
    market.base_hlp_vault.debt_shares = 80_000;
    market.base_hlp_vault.debt_principal = 80_000;
    market.base_hlp_vault.quote_hlp_live_reserve = 80_000;
    market.assert_virtual_reserve_invariant(MarketAsset::Quote).unwrap();
    let [base, quote] = market.tranche_rate_inputs().unwrap();
    assert_eq!(base, RiskRateInput { signal_nad: Some(50_000_000), utilization_bps: 8_000 });
    assert_eq!(quote, RiskRateInput { signal_nad: Some(250_000_000), utilization_bps: 0 });

    // More quote funding dilutes the same junior budget on both assets.
    market.base_hlp_vault.debt_shares *= 2;
    market.base_hlp_vault.debt_principal *= 2;
    let [base, quote] = market.tranche_rate_inputs().unwrap();
    assert_eq!(base, RiskRateInput { signal_nad: Some(33_333_333), utilization_bps: 8_000 });
    assert_eq!(quote, RiskRateInput { signal_nad: Some(166_666_666), utilization_bps: 0 });
}

#[test]
fn senior_exit_changes_cash_signal_without_changing_junior_value() {
    let mut market = market();
    let before = market.tranches.junior_value(market.funded_reserve_value().unwrap(), 100_000).unwrap();
    market.base_side.reserves.cash_reserve -= 10_000;
    market.base_side.reserves.live_reserve -= 10_000;
    market.quote_side.reserves.cash_reserve -= 10_000;
    market.quote_side.reserves.live_reserve -= 10_000;
    market.base_side.shares.srlp_supply -= 10_000;
    market.quote_side.shares.srlp_supply -= 10_000;
    let after = market.tranches.junior_value(market.funded_reserve_value().unwrap(), 90_000).unwrap();
    assert_eq!(before, after);
    let inputs = market.tranche_rate_inputs().unwrap();
    assert!(inputs[0].signal_nad.unwrap() < 28_000_000 && inputs[0].signal_nad.unwrap() > 27_700_000);
    assert_eq!(inputs[0], inputs[1]);
    assert_eq!(inputs[0].utilization_bps, 8_888);
}

#[test]
fn funded_public_loss_burns_only_junior_common_units_before_senior() {
    let mut market = market();
    market.debt.fixed_base_shares -= 8_000;
    market.debt.fixed_base_principal -= 8_000;
    market.settle_public_debt(MarketAsset::Base, 0, 0, 8_000).unwrap();
    assert_eq!(market.tranches.junior_reserve_shares, 16_000);
    assert_eq!(market.base_side.shares.srlp_supply, 96_000);
    assert_eq!(market.tranches.senior_reserve_shares(96_000).unwrap(), 80_000);
    assert_eq!(
        market.funded_reserve_value().unwrap() * 80_000 / 96_000,
        market.normalize_amount(160_000, 0).unwrap()
    );
    // A quote loss consumes the remaining shared budget, not another copy.
    market.debt.fixed_quote_shares -= 40_000;
    market.debt.fixed_quote_principal -= 40_000;
    market.settle_public_debt(MarketAsset::Quote, 0, 0, 40_000).unwrap();
    assert_eq!(market.tranches.junior_reserve_shares, 0);
    assert_eq!(market.base_side.shares.srlp_supply, 80_000);
    assert_eq!(market.funded_reserve_value().unwrap(), market.normalize_amount(152_000, 0).unwrap());
}

#[test]
fn writing_off_credited_interest_is_a_pool_loss_absorbed_junior_first() {
    let mut market = market();
    market.debt.fixed_base_shares += 10_000;
    market.base_side.reserves.live_reserve += 10_000;
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    assert_eq!(market.public_unpaid_interest(MarketAsset::Base).unwrap(), 10_000);
    let credited = market.base_side.fees.ledger.credited;
    assert_eq!(credited, 10_000);
    let senior_before = market.tranches.senior_reserve_shares(100_000).unwrap();
    market.debt.fixed_base_shares -= 10_000;
    market.settle_public_debt(MarketAsset::Base, 0, 0, 10_000).unwrap();
    // The defaulted interest burns junior units (two value units per share);
    // claims already credited to holders stay credited.
    assert_eq!(market.tranches.junior_reserve_shares, 15_000);
    assert_eq!(market.base_side.shares.srlp_supply, 95_000);
    assert_eq!(market.tranches.senior_reserve_shares(95_000).unwrap(), senior_before);
    assert_eq!(market.base_side.fees.ledger.credited, credited);
    assert_eq!(market.base_side.fees.ledger.public_recognized, 0);
}

#[test]
fn executable_cash_allows_bootstrap_borrowing_without_junior() {
    let mut market = market();
    market.tranches.junior_reserve_shares = 0;
    market.synchronize_tranche_income();
    market.debt.fixed_base_shares = 0;
    market.debt.fixed_base_principal = 0;
    market.base_side.reserves.cash_reserve = 100_000;
    assert_eq!(market.borrow_cash_headroom(MarketAsset::Base).unwrap(), 100_000);
}

#[test]
fn collected_revenue_is_split_and_seed_keeps_its_own_earnings() {
    let mut market = market();
    let senior = 80_000;
    let junior = 20_000;
    let old_seed = market.tranches.permanent_receipts;
    let receipts = market.tranches.junior_receipt_supply;
    market.base_side.record_interest_credit_with_supply(10_000, 0, Default::default(), 0, senior + junior).unwrap();
    let fees = &market.base_side.fees;
    assert_eq!(fees.ledger.credited, 10_000);
    assert_eq!(fees.interest_growth_index_q64 * senior as u128 >> 64, 5_000);
    // The per-receipt index rounds down once over the padded receipt supply.
    assert!((4_999..=5_000).contains(&(fees.junior.interest_growth_q64 * receipts as u128 >> 64)));
    market.checkpoint_junior_seed().unwrap();
    assert_eq!(market.base_side.fees.junior.seed_interest_amount, u128::from(5_000 * old_seed / receipts));
    // An exit fee changes seed ownership only after its old income checkpoint.
    market.tranches.pay_seed_fee(100).unwrap();
    market.synchronize_tranche_income();
    let claim = market.base_side.fees.junior.seed_interest_amount;
    market.checkpoint_junior_seed().unwrap();
    assert_eq!(market.base_side.fees.junior.seed_interest_amount, claim);
}

#[test]
fn permanent_seed_reinvestment_does_not_mint_senior_claims() {
    let mut market = market();
    let senior_before = market.tranches.senior_reserve_shares(market.base_side.shares.srlp_supply).unwrap();
    let seed_before = market.tranches.permanent_receipts;
    let receipts_before = market.tranches.junior_receipt_supply;
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        // The seed's credited interest is paid from reserve cash into
        // swap-fee custody; no token moves and the curve does not change.
        // Interest already repaid: cash and live hold it beside the credit.
        let side = market.side_mut(asset);
        side.fees.junior.seed_interest_amount = 1_000;
        side.fees.ledger.credited = 1_000;
        side.reserves.cash_reserve += 1_000;
        side.reserves.live_reserve += 1_000;
        let curve = market.curve_reserve(asset).unwrap();
        assert_eq!(market.fund_junior_seed(asset).unwrap(), 1_000);
        assert_eq!(market.curve_reserve(asset).unwrap(), curve);
        assert_eq!(market.side(asset).reserves.cash_reserve, 20_000);
    }
    let funded = market.compound_junior_seed().unwrap();
    assert_eq!(funded.srlp_amount, 1_000);
    assert_eq!(market.tranches.senior_reserve_shares(funded.srlp_supply).unwrap(), senior_before);
    // Every receipt the reinvestment issues belongs to the permanent seed.
    let issued = market.tranches.junior_receipt_supply - receipts_before;
    assert!(issued > 0);
    assert_eq!(market.tranches.permanent_receipts, seed_before + issued);
    assert_eq!(market.base_side.fees.swap_fee_custody_balance, 0);
    assert_eq!(market.base_side.reserves.cash_reserve, 21_000);
    market.assert_market_invariants().unwrap();
}

#[test]
fn permissionless_seed_compound_rejects_a_same_slot_price_sandwich() {
    use crate::transitions::amm::SwapRequest;
    const UNIT: u64 = 1_000_000;
    let mut initial = Market::current_layout();
    initial.base_side.asset_decimals = 6;
    initial.quote_side.asset_decimals = 6;
    initial.debt.base_borrow_index_nad = NAD as u128;
    initial.debt.quote_borrow_index_nad = NAD as u128;
    initial.config.swap_fee_bps = 30;
    initial.config.amm.peak_amplification_nad = NAD;
    initial.config.amm.core_half_width_bps = 0;
    initial.config.amm.fade_width_bps = 0;
    initial
        .add_liquidity(1_000_000 * UNIT, 1_000_000 * UNIT)
        .unwrap();
    for side in [&mut initial.base_side, &mut initial.quote_side] {
        side.fees.junior.seed_swap_amount = 100_000 * UNIT;
        side.fees.swap_fee_liability = 100_000 * UNIT;
        side.fees.swap_fee_custody_balance = 100_000 * UNIT;
    }
    *initial.amm = crate::state::AmmState::default();
    initial.prepare_amm_for_swap(1).unwrap();

    let mut attacked = initial;
    let mut first = SwapRequest {
        current_slot: 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Base,
        reserve_credit: 500_000 * UNIT,
        protocol_fee_bps: 0,
    }
    .prepare(&mut attacked)
    .unwrap();
    let quote_received = first.quote.amount_out;
    first
        .finalize_state(&mut attacked, 1, 0, Default::default())
        .unwrap();
    assert!(attacked.compound_junior_seed().is_err());
    assert!(quote_received > 0);
}

#[test]
fn seed_reinvestment_requires_archival_after_a_complete_wipe() {
    let mut market = market();
    market.tranches.junior_reserve_shares = 0;
    market.synchronize_tranche_income();
    for side in [&mut market.base_side, &mut market.quote_side] {
        side.fees.junior.seed_swap_amount = 2_000;
        side.fees.swap_fee_liability = 2_000;
        side.fees.swap_fee_custody_balance = 2_000;
    }
    assert!(market.compound_junior_seed().is_err());
    market.tranches.retire_wiped_generation().unwrap();
    market.synchronize_tranche_income();
    let funded = market.compound_junior_seed().unwrap();
    assert_eq!(market.tranches.junior_reserve_shares, funded.srlp_amount);
    assert_eq!(market.tranches.permanent_receipts, market.tranches.junior_receipt_supply);
    assert_eq!(market.tranches.opening_receipt_padding, 0);
    assert_eq!(market.tranches.generation, 1);
}

/// A rolled-over generation does not open on a dust
/// seed. The seed income waits until it brings more than 1,000 shares, so the
/// generation never opens at a padded receipt price.
#[test]
fn a_rolled_over_generation_does_not_open_on_a_dust_seed() {
    let mut market = market();
    market.tranches.junior_reserve_shares = 0;
    market.synchronize_tranche_income();
    market.tranches.retire_wiped_generation().unwrap();
    market.synchronize_tranche_income();
    for side in [&mut market.base_side, &mut market.quote_side] {
        side.fees.junior.seed_swap_amount = 1_000;
        side.fees.swap_fee_liability = 1_000;
        side.fees.swap_fee_custody_balance = 1_000;
    }
    let error = market.compound_junior_seed().err().expect("a dust seed is refused");
    assert!(error.to_string().contains("InsufficientLiquidity"), "{error}");
    assert_eq!(market.tranches.junior_receipt_supply, 0);
}

#[test]
fn senior_exit_keeps_earned_income_without_withdrawing_it_twice() {
    let mut market = market();
    let index = |m: &Market| (m.base_side.fees.swap_fee_growth_index_q64, m.base_side.fees.interest_growth_index_q64);
    let mut departing = crate::state::YieldAccount {
        token_kind: crate::state::YieldTokenKind::Srlp.code(),
        ..Default::default()
    };
    let (swap, interest) = index(&market);
    departing.accrue(10_000, swap, interest).unwrap();
    market.debt.fixed_base_shares += 10_000;
    market.base_side.reserves.live_reserve += 10_000;
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    let (swap, interest) = index(&market);
    departing.accrue(10_000, swap, interest).unwrap();
    let redeemed = market.remove_liquidity(10_000).unwrap();
    assert_eq!((redeemed.base_amount_out, redeemed.quote_amount_out), (10_000, 10_000));
    // The depositor buys funded capital, not this owner's credited interest.
    let entry = market.add_liquidity(10_000, 10_000).unwrap();
    assert_eq!(entry.srlp_amount, 10_000);
    // Repayment pays the interest in cash; nobody is credited twice.
    market.debt.fixed_base_shares -= 10_000;
    market.settle_public_debt(MarketAsset::Base, 10_000, 10_000, 10_000).unwrap();
    let (swap, interest) = index(&market);
    departing.accrue(0, swap, interest).unwrap();
    // Half to junior; the senior half over 80,000 ordinary shares.
    assert_eq!(departing.accrued_interest_amount, 625);
    market.assert_market_invariants().unwrap();
}

#[test]
fn junior_lane_interest_after_a_wipe_goes_to_the_seed() {
    let mut market = market();
    market.tranches.junior_reserve_shares = 0;
    market.synchronize_tranche_income();
    let index_before = market.base_side.fees.junior.interest_growth_q64;
    let seed_before = market.base_side.fees.junior.seed_interest_amount;
    market.debt.fixed_base_shares += 10_000;
    market.base_side.reserves.live_reserve += 10_000;
    market.recognize_accrued_interest(MarketAsset::Base).unwrap();
    // The wiped generation's index stops on its own; the seed earns instead.
    assert_eq!(market.base_side.fees.junior.interest_growth_q64, index_before);
    assert_eq!(market.base_side.fees.junior.seed_interest_amount, seed_before + 5_000);
    assert_eq!(market.base_side.fees.ledger.credited, 10_000);
}

#[test]
fn native_compounding_allocates_half_to_each_tranche_including_empty_seed() {
    use crate::transitions::amm::SwapRequest;
    const UNIT: u64 = 1_000_000;
    for amplification in [1, 4] {
        for junior_bps in [0, 2_000, 7_000] {
            for with_hlp in [false, true] {
                for asset in [MarketAsset::Base, MarketAsset::Quote] {
                    let mut initial = Market::current_layout();
                    initial.base_side.asset_decimals = 6;
                    initial.quote_side.asset_decimals = 6;
                    initial.debt.base_borrow_index_nad = NAD as u128;
                    initial.debt.quote_borrow_index_nad = NAD as u128;
                    initial.add_liquidity(1_000_000 * UNIT, 1_000_000 * UNIT).unwrap();
                    if with_hlp {
                        initial.deposit_single_sided(MarketAsset::Base, 20_000 * UNIT, 1).unwrap();
                        initial.deposit_single_sided(MarketAsset::Quote, 30_000 * UNIT, 1).unwrap();
                    }
                    let total = initial.base_side.shares.srlp_supply;
                    if junior_bps == 0 {
                        initial.tranches.junior_reserve_shares = 0;
                    } else {
                        let extra = total * junior_bps / 10_000 - initial.tranches.junior_reserve_shares;
                        initial.tranches.enter(extra, total).unwrap();
                    }
                    initial.synchronize_tranche_income();
                    initial.config.swap_fee_bps = 100;
                    initial.config.amm.peak_amplification_nad = amplification * NAD;
                    initial.config.amm.core_half_width_bps = if amplification == 1 { 0 } else { 100 };
                    initial.config.amm.fade_width_bps = if amplification == 1 { 0 } else { 400 };
                    *initial.amm = crate::state::AmmState::default();
                    initial.prepare_amm_for_swap(1).unwrap();
                    let mut baseline = initial.clone();
                    let mut compounded = initial;
                    compounded.config.amm.compounding_fee_bps = 10_000;
                    let request = SwapRequest { current_slot: 1, current_unix_timestamp: 0,
                        asset_in: asset, reserve_credit: 10_000 * UNIT, protocol_fee_bps: 0 };
                    let mut plain = request.prepare(&mut baseline).unwrap();
                    assert_eq!(plain.quote.settlement_rounding, Default::default());
                    // A fee that compounds in full leaves LPs nothing at face, so
                    // this trade pays its settlement rounding on top.
                    let rounding = request.prepare(&mut compounded.clone()).unwrap().quote.settlement_rounding.total();
                    assert_eq!(rounding > 0, with_hlp);
                    let request = SwapRequest { reserve_credit: request.reserve_credit + rounding, ..request };
                    let mut compound = request.prepare(&mut compounded).unwrap();
                    let fee = compound.quote.fee.compounded_fee_debit;
                    let mark = compound.quote.end_price_e18;
                    assert_eq!(plain.quote.amount_out, compound.quote.amount_out);
                    plain.finalize_state(&mut baseline, 1, 0, Default::default()).unwrap();
                    compound.finalize_state(&mut compounded, 1, 0, Default::default()).unwrap();
                    compounded.assert_market_invariants().unwrap();
                    let junior_value = |m: &Market| {
                        let base = m.normalize_amount(m.curve_reserve(MarketAsset::Base).unwrap() as u128, 6).unwrap();
                        let quote = m.normalize_amount(m.curve_reserve(MarketAsset::Quote).unwrap() as u128, 6).unwrap();
                        m.tranches.junior_value(Price::value_at(base, mark, Rounding::Down).unwrap() + quote, m.base_side.shares.srlp_supply).unwrap()
                    };
                    let fee_nad = compounded.normalize_amount((fee / 2) as u128, 6).unwrap();
                    let expected = if asset == MarketAsset::Base { Price::value_at(fee_nad, mark, Rounding::Down).unwrap() } else { fee_nad };
                    if junior_bps == 0 {
                        assert_eq!(compounded.tranches.junior_reserve_shares, 0);
                        // The seed also takes half of what the trade paid ordinary LPs.
                        let paid = compound.quote.settlement_rounding.ordinary;
                        assert_eq!(compounded.side(asset).fees.junior.seed_swap_amount, fee / 2 + paid / 2);
                    } else {
                        let gain = junior_value(&compounded) - junior_value(&baseline);
                        // One hundred atoms of the six-decimal fixture tokens.
                        assert!(gain.abs_diff(expected) <= compounded.normalize_amount(100, 6).unwrap(),
                            "compound split: amp={amplification} junior={junior_bps} hLP={with_hlp} asset={asset:?} gain={gain} expected={expected}");
                        let old_senior_wallets = baseline.tranches.senior_reserve_shares(baseline.base_side.shares.srlp_supply).unwrap()
                            - baseline.base_hlp_vault.srlp_shares - baseline.quote_hlp_vault.srlp_shares;
                        let new_senior_wallets = compounded.tranches.senior_reserve_shares(compounded.base_side.shares.srlp_supply).unwrap()
                            - compounded.base_hlp_vault.srlp_shares - compounded.quote_hlp_vault.srlp_shares;
                        assert_eq!(old_senior_wallets, new_senior_wallets);
                    }
                }
            }
        }
    }
}

#[test]
fn junior_archive_pays_residual_assets_only_to_an_impaired_generation() {
    let mut market = market();
    market.tranches = Default::default();
    market.tranches.seed_from_creator(17, 1_017).unwrap();
    assert!(market.settle_junior_archive_residual(None).is_err());
    market.tranches.enter(999, 1_017).unwrap();
    assert!(market.settle_junior_archive_residual(None).is_err());
    market.tranches = Default::default();
    market.tranches.junior_reserve_shares = 10;
    market.tranches.junior_receipt_supply = 10;
    assert!(market.settle_junior_archive_residual(None).is_err());
    market.tranches.junior_receipt_supply = 20_000;
    market.tranches.permanent_receipts = 0;
    market.synchronize_tranche_income();
    let supply = market.base_side.shares.srlp_supply;
    let cash = market.base_side.reserves.cash_reserve;
    let liability = market.base_side.fees.swap_fee_liability;
    // A live market has observed its depth and price EMA.
    market.finalize_amm_transition_and_observe_risk(1).unwrap();
    assert_eq!(market.settle_junior_archive_residual(None).unwrap(), 10);
    assert_eq!(market.base_side.shares.srlp_supply, supply - 10);
    let paid = cash - market.base_side.reserves.cash_reserve;
    assert!(paid > 0);
    assert_eq!(market.base_side.fees.swap_fee_liability - liability, paid);
    assert!(market.base_side.fees.junior.swap_growth_q64 > 0);
    market.tranches.retire_wiped_generation().unwrap();
}

#[test]
fn seed_interest_above_one_token_transfer_remains_fundable() {
    let mut market = market();
    let side = &mut market.base_side;
    side.fees.junior.seed_interest_amount = u128::from(u64::MAX);
    side.fees.junior.interest_growth_q64 = 1_u128 << 64;
    side.fees.ledger.credited = u128::from(u64::MAX) + u128::from(market.tranches.permanent_receipts);
    side.reserves.cash_reserve = 13;
    let before = side.fees.ledger.credited;
    assert_eq!(market.fund_junior_seed(MarketAsset::Base).unwrap(), 13);
    assert_eq!(market.base_side.fees.junior.seed_interest_amount, before - 13);
}

#[test]
fn a_liquidation_fee_is_protocol_revenue_and_pays_junior_nothing() {
    // None of the liquidation fee goes to junior, so entering junior just before
    // a liquidation captures none of it.
    let mut market = market();
    let fee = crate::state::liquidation_fee(100_000, u64::MAX);
    assert_eq!(fee, 3_000);
    let before = market.base_side.fees;
    let cash = market.base_side.reserves.cash_reserve;
    market
        .record_liquidation_fee(MarketAsset::Base, fee, Default::default())
        .unwrap();
    let fees = &market.base_side.fees;
    assert_eq!(
        fees.interest_protocol_fee_liability + fees.interest_buyback_fee_liability,
        before.interest_protocol_fee_liability + before.interest_buyback_fee_liability + fee
    );
    assert_eq!(fees.junior.interest_growth_q64, before.junior.interest_growth_q64);
    assert_eq!(fees.junior.swap_growth_q64, before.junior.swap_growth_q64);
    assert_eq!(fees.ledger.credited, before.ledger.credited);
    assert_eq!(market.base_side.reserves.cash_reserve, cash);
}

#[test]
fn one_atom_liquidation_fees_all_reach_the_protocol() {
    let mut market = market();
    for _ in 0..5 {
        let fee = crate::state::liquidation_fee(1, 1);
        assert_eq!(fee, 1);
        market
            .record_liquidation_fee(MarketAsset::Base, fee, Default::default())
            .unwrap();
    }
    let fees = &market.base_side.fees;
    assert_eq!(fees.interest_protocol_fee_liability + fees.interest_buyback_fee_liability, 5);
}

/// A credit loss and the pool it is absorbed from are
/// valued at the symmetric risk EMA, not the lagging AMM center EMA. With the
/// center EMA 25% above (quote loss) or 20% below (base loss) a 1:1 market
/// whose risk EMA sits at spot, junior still burns its fair 500 shares of a
/// 1,000 loss and senior stays whole.
#[test]
fn credit_losses_are_valued_at_the_risk_ema_not_the_center_ema() {
    let senior_value = |market: &Market| {
        let supply = market.base_side.shares.srlp_supply;
        let senior = market.tranches.senior_reserve_shares(supply).unwrap();
        let base = market.curve_reserve(MarketAsset::Base).unwrap();
        let quote = market.curve_reserve(MarketAsset::Quote).unwrap();
        (u128::from(base) + u128::from(quote)) * u128::from(senior) / u128::from(supply)
    };
    for (asset, center) in [(MarketAsset::Quote, PRICE_SCALE * 5 / 4), (MarketAsset::Base, PRICE_SCALE * 4 / 5)] {
        let mut market = market();
        market.risk.base_price_ema_e18 = PRICE_SCALE;
        market.amm.price_ema_e18 = center;
        let (junior_before, senior_before) = (market.tranches.junior_reserve_shares, senior_value(&market));
        match asset {
            MarketAsset::Base => {
                market.debt.fixed_base_shares -= 1_000;
                market.debt.fixed_base_principal -= 1_000;
            }
            MarketAsset::Quote => {
                market.debt.fixed_quote_shares -= 1_000;
                market.debt.fixed_quote_principal -= 1_000;
            }
        }
        market.settle_public_debt(asset, 0, 0, 1_000).unwrap();
        assert_eq!(junior_before - market.tranches.junior_reserve_shares, 500, "{asset:?}");
        assert_eq!(senior_value(&market), senior_before, "{asset:?}");
    }
}

/// A partial junior loss burns reserve shares and keeps
/// receipts, so repeated 90% losses with refills between them raise the
/// receipt price tenfold each time. Once backing per receipt falls to 0.1% of
/// opening, the generation is archived although it still holds far more than
/// the 1,000 reserve shares the old rule required, and a fresh generation
/// takes the full refill that the old one could not.
#[test]
fn a_hollow_generation_holding_capital_is_archived_and_junior_refills() {
    let mut market = Market::current_layout();
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.amm.launch_reference_price_e18 = PRICE_SCALE;
    market.config.settlement_divergence_bps = 500;
    // About 1e15 srLP shares: a $1M-a-side pool of two nine-decimal tokens.
    market.add_liquidity(1_000_000_000_000_000, 1_000_000_000_000_000).unwrap();
    let supply = market.base_side.shares.srlp_supply;
    market.tranches.enter(supply / 10 - market.tranches.junior_reserve_shares, supply).unwrap();
    market.synchronize_tranche_income();
    let mut rounds = 0;
    while !market.tranches.archivable(market.base_side.shares.srlp_supply).unwrap() {
        rounds += 1;
        assert!(rounds <= 3, "three 90% losses reach the 0.1% backing ratio");
        // A credit loss worth 90% of junior's capital, absorbed junior-first.
        let supply = market.base_side.shares.srlp_supply;
        let junior_value = market.tranches.junior_value(market.funded_reserve_value().unwrap(), supply).unwrap();
        // Base atoms at amount scale 1e12 and price 1.
        let loss = u64::try_from(junior_value * 9 / 10 / 1_000_000_000_000).unwrap();
        market.base_side.debit_reserve(loss, true).unwrap();
        market.absorb_funded_credit_loss(MarketAsset::Base, loss).unwrap();
        assert!(market.tranches.junior_reserve_shares > 0, "junior is not wiped");
        if market.tranches.archivable(market.base_side.shares.srlp_supply).unwrap() {
            break;
        }
        let supply = market.base_side.shares.srlp_supply;
        market.tranches.enter(supply / 10 - market.tranches.junior_reserve_shares, supply).unwrap();
        market.synchronize_tranche_income();
    }
    let residual = market.tranches.junior_reserve_shares;
    assert!(residual > 1_000, "the old 1,000-share rule refused this generation");
    let supply = market.base_side.shares.srlp_supply;
    market.finalize_amm_transition_and_observe_risk(1).unwrap();
    assert_eq!(market.settle_junior_archive_residual(None).unwrap(), residual);
    assert_eq!(market.base_side.shares.srlp_supply, supply - residual);
    assert!(market.base_side.fees.junior.swap_growth_q64 > 0, "holders keep the residual's claim");
    market.tranches.retire_wiped_generation().unwrap();
    // The next generation takes a full refill at a fresh receipt price.
    let supply = market.base_side.shares.srlp_supply;
    market.tranches.enter(supply / 10, supply).unwrap();
    assert_eq!(market.tranches.junior_receipt_supply, supply / 10);
}

/// The residual leaves first-loss without the exit notice
/// and is paid at the pool's reserve mix, so it waits while a junior exit could
/// not convert (a pending hLP loss) and while spot is far from the EMA.
#[test]
fn a_hollow_residual_waits_for_pending_hlp_losses_and_a_settled_price() {
    let mut market = market();
    market.tranches = Default::default();
    market.tranches.junior_reserve_shares = 10;
    market.tranches.junior_receipt_supply = 20_000;
    market.synchronize_tranche_income();
    market.config.settlement_divergence_bps = 500;
    market.finalize_amm_transition_and_observe_risk(1).unwrap();

    let mut flash = market.clone();
    flash.base_side.reserves.flash_receivable = 1;
    assert_eq!(
        flash.settle_junior_archive_residual(None).unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::HlpSettlementUnavailable)
    );

    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    let mut pushed = market.clone();
    pushed.risk.base_price_ema_e18 = spot + spot / 10;
    assert_eq!(
        pushed.settle_junior_archive_residual(None).unwrap_err(),
        anchor_lang::prelude::error!(ErrorCode::InvalidSettlementPrice)
    );
    pushed.risk.base_price_ema_e18 = spot + spot / 25;
    assert_eq!(pushed.settle_junior_archive_residual(None).unwrap(), 10);
}
