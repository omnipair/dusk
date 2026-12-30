use super::*;
use proptest::prelude::*;

#[test]
fn repeat_entry_brackets_fractional_nav_at_both_precision_scales() {
    // Exactly 100.8 units of existing equity. The marginal claim after the
    // deposit is 200.8, with both measurements at the same mark.
    for (decimals, other, parts, expected) in [(12, 12, 1 << 20, 99), (13, 0, 1, 97)] {
        Market::validate_amount_scale(decimals, other).unwrap();
        let mut m = Market::current_layout();
        m.base_side.asset_decimals = decimals;
        m.quote_side.asset_decimals = other;
        m.base_side.shares.srlp_supply = 5;
        m.quote_side.shares.srlp_supply = 5;
        m.base_hlp_vault.srlp_shares = 1;
        m.base_hlp_vault.hlp_supply = 100;
        let mark = hlp_curve_prices_from_base_price_e18(1_000_000_000_000_000_000).unwrap();
        let target = MarketAsset::Base;
        assert_eq!(hlp_exact_nav_precision(&m).unwrap(), parts);
        m.base_side.reserves.live_reserve = 504;
        let a = hlp_nav_bounds(&m, target, mark).unwrap();
        m.base_side.reserves.live_reserve = 1004;
        let b = hlp_nav_bounds(&m, target, mark).unwrap();
        assert_eq!(a, (504*parts/5, (504*parts).div_ceil(5)));
        assert_eq!(b, (1004*parts/5, (1004*parts).div_ceil(5)));
        let n = hlp_repeat_mint(&m, target, mark, a.1, b, 0, 100).unwrap();
        assert_eq!(n, expected);
        assert!(1004 * 100 >= 504 * (100 + n));
        assert!(1004 * n <= 500 * (100 + n));
    }
}

#[test]
fn captured_hlp_entries_settle_funding_and_preserve_existing_claims() {
    for (bytes, slot) in [
        (include_bytes!("../fixtures/hlp-entry-layout25.bin").as_slice(), 500_291_305),
        // Market 4iuoB4WsTEsv4gnwY6RZnwgaHWqYCAwCbaLswJjbwgSa,
        // devnet slot 519889239: quote hLP needs accrued-funding settlement.
        (include_bytes!("../fixtures/hlp-entry-funding-layout25.bin").as_slice(), 519_889_239),
    ] {
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            for amount in [1_000_000, 10_000_000, 100_000_000] {
                let mut market = Market::from_capture(bytes);
                market.accrue_interest_to_slot(slot).unwrap();
                market.advance_amm_clock(slot).unwrap();
                market.checkpoint_hlp_vaults().unwrap();
                let before = market.clone();
                let prices = current_hlp_curve_prices(&before).unwrap();
                let supply = match target {
                    MarketAsset::Base => before.base_hlp_vault.hlp_supply,
                    MarketAsset::Quote => before.quote_hlp_vault.hlp_supply,
                };
                let old_nav = hlp_exact_nav(&before, target, prices).unwrap();
                let ordinary_supply = before.base_side.shares.srlp_supply
                    - before.base_hlp_vault.srlp_shares - before.quote_hlp_vault.srlp_shares;
                let receipt = market.deposit_single_sided(target, amount, 1).unwrap();
                assert!(receipt.hlp_amount > 0);
                market.assert_hlp_entry_available(target).unwrap();
                assert_eq!(ordinary_supply, market.base_side.shares.srlp_supply
                    - market.base_hlp_vault.srlp_shares - market.quote_hlp_vault.srlp_shares);
                if supply > 0 {
                    let nav = hlp_exact_nav(&market, target, prices).unwrap();
                    assert!(old_holders_keep(&before, &market, target, old_nav, supply, nav, receipt.hlp_supply),
                        "existing hLP share value must not be diluted: target={target:?}, amount={amount}");
                }
                // Interest already credited to the vaults' holders stays with
                // them; depositing never buys it with new shares.
                for vault in [MarketAsset::Base, MarketAsset::Quote] {
                    for asset in [MarketAsset::Base, MarketAsset::Quote] {
                        assert_eq!(
                            market.hlp_yield_growth_indexes(vault, asset).1,
                            before.hlp_yield_growth_indexes(vault, asset).1
                        );
                    }
                }
                market.assert_market_invariants().unwrap();
            }
        }
    }
}

#[test]
fn entry_cannot_rebalance_the_other_vault_during_its_flash_session() {
    let mut market = Market::current_layout();
    market.add_liquidity(1_000_000, 1_000_000).unwrap();
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.deposit_single_sided(MarketAsset::Base, 20_000, 1).unwrap();
    market.base_hlp_vault.flash_collateral_debit = 1;
    let before = market.try_to_vec().unwrap();
    assert_eq!(market.deposit_single_sided(MarketAsset::Quote, 20_000, 1).unwrap_err(), error!(ErrorCode::LiquidationSessionActive));
    assert_eq!(market.try_to_vec().unwrap(), before);
}

/// The receipts live before an entry are worth no less after it, counting the
/// part of a share the rebuild paid them as interest.
fn old_holders_keep(before: &Market, after: &Market, target: MarketAsset, old_nav: u128, old_supply: u64, nav: u128, supply: u64) -> bool {
    let paid_q64 = after.hlp_yield_growth_indexes(target, target).1 - before.hlp_yield_growth_indexes(target, target).1;
    let atom = after.normalize_amount(1, after.side(target).asset_decimals).unwrap() * hlp_exact_nav_precision(after).unwrap();
    let paid = mul_div_u128(paid_q64 * u128::from(old_supply), atom, 1 << 64).unwrap();
    let kept = mul_div_u128(nav, u128::from(old_supply), u128::from(supply)).unwrap() + paid;
    kept + 4 * hlp_exact_nav_precision(after).unwrap() >= old_nav
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn canonical_entry_preserves_share_value_after_indexed_funding(
        amount in 10_u64..1_000,
        elapsed in 1_u64..648_000,
        mixed_decimals in any::<bool>(),
        concentrated in any::<bool>(),
        target_base in any::<bool>(),
    ) {
        use crate::state::{AmmConfig, AmmState};
        let target = if target_base { MarketAsset::Base } else { MarketAsset::Quote };
        let mut market = Market::current_layout();
        market.base_side.asset_decimals = 6;
        market.quote_side.asset_decimals = if mixed_decimals { 9 } else { 6 };
        let base_unit = 1_000_000;
        let quote_unit = 10_u64.pow(market.quote_side.asset_decimals.into());
        market.debt.base_borrow_index_nad = NAD as u128;
        market.debt.quote_borrow_index_nad = NAD as u128;
        market.add_liquidity(1_000_000 * base_unit, 1_000_000 * quote_unit).unwrap();
        market.deposit_single_sided(MarketAsset::Base, 50 * base_unit, 1).unwrap();
        market.deposit_single_sided(MarketAsset::Quote, 50 * quote_unit, 1).unwrap();
        if concentrated {
            market.config.amm = AmmConfig {
                peak_amplification_nad: 4 * NAD,
                core_half_width_bps: 100,
                fade_width_bps: 400,
                center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
                ..AmmConfig::default()
            };
            *market.amm = AmmState::default();
            market.prepare_amm_for_swap(1).unwrap();
        }
        market.accrue_interest_to_slot(elapsed).unwrap();
        let before = market.clone();
        let prices = current_hlp_curve_prices(&before).unwrap();
        let old_nav = hlp_exact_nav(&before, target, prices).unwrap();
        let old_supply = if target_base { before.base_hlp_vault.hlp_supply } else { before.quote_hlp_vault.hlp_supply };
        let deposit = amount * 10_u64.pow(market.side(target).asset_decimals.into());
        let receipt = market.deposit_single_sided(target, deposit, 1).unwrap();
        let nav = hlp_exact_nav(&market, target, prices).unwrap();
        prop_assert!(old_holders_keep(&before, &market, target, old_nav, old_supply, nav, receipt.hlp_supply));
        let other = target.opposite();
        let other_before = hlp_share_nav_nad_with_prices(&before, other, prices).unwrap();
        let other_after = hlp_share_nav_nad_with_prices(&market, other, prices).unwrap();
        // The entry re-settles the other vault too. Settlement reconciles each
        // reserve within three of its own mint's atoms, and the other vault's
        // debt in whole atoms of the mint it borrows. With mixed decimals one
        // borrowed atom can be worth a thousand of the vault's own atoms, so
        // the rounding is three atoms of whichever mint's atom is worth more.
        let rounding_bound = asset_value_in_target_nad_with_prices(&market, prices, MarketAsset::Base, 3, other).unwrap()
            .max(asset_value_in_target_nad_with_prices(&market, prices, MarketAsset::Quote, 3, other).unwrap());
        prop_assert!(other_after.saturating_add(rounding_bound) >= other_before,
            "entry diluted the other vault beyond settlement rounding: before={}, after={}, bound={}", other_before, other_after, rounding_bound);
        market.assert_hlp_entry_available(target).unwrap();
        market.assert_market_invariants().unwrap();
        let returned = market.quote_hlp_withdrawal(target, receipt.hlp_amount).unwrap();
        // Canonical settlement already certifies at most three reserve atoms
        // on each side. Mixed-decimal exits must use that same value bound,
        // rather than pretending an opposite-mint atom is one target atom.
        let rounding_value = asset_value_in_target_nad_with_prices(&market, prices, MarketAsset::Base, 3, target).unwrap()
            + asset_value_in_target_nad_with_prices(&market, prices, MarketAsset::Quote, 3, target).unwrap();
        let rounding_atoms = market.denormalize_amount_ceil(rounding_value, market.side(target).asset_decimals).unwrap();
        prop_assert!(returned <= deposit + rounding_atoms, "entry/exit exceeds native atom reconciliation: deposited={}, returned={}, bound={}", deposit, returned, rounding_atoms);
    }
}

#[test]
fn senior_entry_and_cash_exit_exclude_separately_owned_unpaid_interest() {
    const UNIT: u64 = 1_000_000;
    let mut market = Market::current_layout();
    market.base_side.asset_decimals = 6;
    market.quote_side.asset_decimals = 6;
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.add_liquidity(1_000_000 * UNIT, 1_000_000 * UNIT).unwrap();
    market.debt.fixed_quote_shares = u128::from(425_000 * UNIT);
    market.debt.fixed_quote_principal = 400_000 * UNIT;
    market.quote_side.reserves.cash_reserve -= 400_000 * UNIT;
    market.quote_side.reserves.live_reserve += u128::from(25_000 * UNIT);
    // Accrual credits the interest to the holders of record at once.
    market.recognize_accrued_interest(MarketAsset::Quote).unwrap();
    let credited_index = market.quote_side.fees.interest_growth_index_q64;
    assert!(credited_index > 0);
    let old_supply = market.base_side.shares.srlp_supply;
    let old_base_claim = market.base_side.reserves.live_reserve;
    let old_quote_claim = market.curve_reserve(MarketAsset::Quote).unwrap();
    let cash_before = market.quote_side.reserves.cash_reserve;
    let entry = market.add_liquidity(1_000 * UNIT, 1_025 * UNIT).unwrap();
    assert_eq!(entry.srlp_amount, old_supply / 1_000);
    assert_eq!(entry.quote_reserve_credit, 1_000 * UNIT);
    assert_eq!(
        srlp_live_underlying_amount(&market, MarketAsset::Base, old_supply).unwrap(),
        u64::try_from(old_base_claim).unwrap()
    );
    assert_eq!(
        market.quote_side.shares.reserve_for_burn(market.curve_reserve(MarketAsset::Quote).unwrap(), old_supply).unwrap(),
        old_quote_claim
    );
    let exit = market.remove_liquidity(entry.srlp_amount).unwrap();
    assert_eq!(exit.base_amount_out, entry.base_reserve_credit);
    assert_eq!(exit.quote_amount_out, entry.quote_reserve_credit);
    assert_eq!(market.quote_side.reserves.cash_reserve, cash_before);
    assert_eq!(
        market.public_unpaid_interest(MarketAsset::Quote).unwrap(),
        u128::from(25_000 * UNIT)
    );
    // The entrant earned none of the interest credited before it entered.
    assert_eq!(market.quote_side.fees.interest_growth_index_q64, credited_index);
    market.assert_market_invariants().unwrap();
}

#[test]
fn h_lp_entry_mints_against_current_value_even_if_cached_values_are_stale() {
    use crate::state::{AmmConfig, AmmState};

    for target in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = Market::current_layout();
        market.add_liquidity(1_000_000, 1_000_000).unwrap();
        market.debt.base_borrow_index_nad = NAD as u128;
        market.debt.quote_borrow_index_nad = NAD as u128;
        market.deposit_single_sided(target, 20_000, 1).unwrap();
        market.config.amm = AmmConfig {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
            center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
            ..AmmConfig::default()
        };
        *market.amm = AmmState::default();
        market.prepare_amm_for_swap(1).unwrap();

        let prices = current_hlp_curve_prices(&market).unwrap();
        let supply_before = match target {
            MarketAsset::Base => market.base_hlp_vault.hlp_supply,
            MarketAsset::Quote => market.quote_hlp_vault.hlp_supply,
        };
        let nav_before = hlp_share_nav_nad_with_prices(&market, target, prices).unwrap();
        let vault = match target {
            MarketAsset::Base => &mut market.base_hlp_vault,
            MarketAsset::Quote => &mut market.quote_hlp_vault,
        };
        vault.last_nav_nad = nav_before / 2;
        vault.cached_settlement_price_e18 = prices.base_in_quote_e18() * 2;
        market.config.settlement_divergence_bps = 1;

        let receipt = market.deposit_single_sided(target, 10_000, 1).unwrap();
        let nav_after = hlp_share_nav_nad_with_prices(&market, target, prices).unwrap();
        let expected = (nav_after - nav_before) * u128::from(supply_before) / nav_before;
        assert_eq!(u128::from(receipt.hlp_amount), expected, "target={target:?}");
        assert!(
            nav_after * u128::from(supply_before) >= nav_before * u128::from(receipt.hlp_supply),
            "existing holders must not lose per-share economic NAV; target={target:?}"
        );
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn h_lp_public_interest_is_credited_to_holders_not_to_nav() {
    for target in [MarketAsset::Base, MarketAsset::Quote] {
        let mut market = Market::current_layout();
        market.add_liquidity(1_000_000, 1_000_000).unwrap();
        market.debt.base_borrow_index_nad = NAD as u128;
        market.debt.quote_borrow_index_nad = NAD as u128;
        market.deposit_single_sided(target, 20_000, 1).unwrap();
        let prices = current_hlp_curve_prices(&market).unwrap();
        let economic_before = hlp_share_nav_nad_with_prices(&market, target, prices).unwrap();
        let executable_before = hlp_nav_nad_with_prices(&market, target, prices).unwrap();
        assert_eq!(economic_before, executable_before);
        let (_, index_before) = market.hlp_yield_growth_indexes(target, target);

        // A public borrower owes 25,000 of accrued target-asset interest.
        match target {
            MarketAsset::Base => {
                market.debt.fixed_base_shares = 400_000;
                market.debt.fixed_base_principal = 400_000;
                market.debt.base_borrow_index_nad = (NAD as u128) * 17 / 16;
            }
            MarketAsset::Quote => {
                market.debt.fixed_quote_shares = 400_000;
                market.debt.fixed_quote_principal = 400_000;
                market.debt.quote_borrow_index_nad = (NAD as u128) * 17 / 16;
            }
        }
        market.side_mut(target).reserves.cash_reserve -= 400_000;
        market.side_mut(target).reserves.live_reserve += 25_000;
        let curve_before = market.curve_reserve(target).unwrap() - 25_000;
        market.recognize_accrued_interest(target).unwrap();
        // Accrual leaves the curve reserve, prices and the vault's NAV alone;
        // the vault's senior share goes to its holders' interest index.
        assert_eq!(market.curve_reserve(target).unwrap(), curve_before);
        let vault = match target {
            MarketAsset::Base => market.base_hlp_vault,
            MarketAsset::Quote => market.quote_hlp_vault,
        };
        let expected_credit = 12_500_u128 * u128::from(vault.srlp_shares)
            / u128::from(market.tranches.senior_reserve_shares(market.side(target).shares.srlp_supply).unwrap());
        let (_, index_after) = market.hlp_yield_growth_indexes(target, target);
        let credited = (index_after - index_before) * u128::from(vault.hlp_supply) >> 64;
        assert!(expected_credit - credited <= 1, "target={target:?}");
        assert_eq!(hlp_share_nav_nad_with_prices(&market, target, prices).unwrap(), economic_before);
        assert_eq!(hlp_nav_nad_with_prices(&market, target, prices).unwrap(), economic_before);
        assert_eq!(current_hlp_curve_prices(&market).unwrap(), prices);
        market.assert_market_invariants().unwrap();
    }
}

#[test]
fn h_lp_exit_survives_stale_reference_after_concentrated_swap() {
    use crate::state::{AmmConfig, AmmState};
    use crate::transitions::amm::SwapRequest;
    use crate::transitions::liquidity::SwapCashPolicy;
    use crate::transitions::LeverageSwapFeeCredit;

    for fee_bps in [0, 30] {
        let mut initial = Market::current_layout();
        initial.add_liquidity(1_000_000, 1_000_000).unwrap();
        initial.debt.base_borrow_index_nad = NAD as u128;
        initial.debt.quote_borrow_index_nad = NAD as u128;
        initial.config.settlement_divergence_bps = 10_000;
        initial.deposit_hlp_backing(MarketAsset::Base, 20_000).unwrap();
        initial.deposit_hlp_backing(MarketAsset::Quote, 20_000).unwrap();
        initial.config.swap_fee_bps = fee_bps;
        initial.config.amm = AmmConfig {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
            center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
            ..AmmConfig::default()
        };
        *initial.amm = AmmState::default();
        initial.prepare_amm_for_swap(1).unwrap();
        initial.config.settlement_divergence_bps = 500;

        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let supply = match target {
                MarketAsset::Base => initial.base_hlp_vault.hlp_supply,
                MarketAsset::Quote => initial.quote_hlp_vault.hlp_supply,
            };
            let slice = supply / 2;
            let baseline = initial.quote_hlp_withdrawal(target, slice).unwrap();
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                let mut market = initial.clone();
                let amount_in = 100_000;
                let mut swap = SwapRequest {
                    current_slot: 2,
                    current_unix_timestamp: 0,
                    asset_in,
                    reserve_credit: amount_in,
                    protocol_fee_bps: 0,
                }
                .prepare(&mut market)
                .unwrap();
                let quote = swap.leverage_quote();
                let first_out = quote.amount_out;
                let fee_credit = LeverageSwapFeeCredit::from_total_actual_credit(
                    &quote,
                    swap.quote.fee.claimable_fee_debit,
                )
                .unwrap();
                swap.apply(&mut market, SwapCashPolicy::Spot, fee_credit, 2, 0, ProtocolAuctionSplit::default(), None)
                    .unwrap();
                let reference = match target {
                    MarketAsset::Base => market.base_hlp_vault.cached_settlement_price_e18,
                    MarketAsset::Quote => market.quote_hlp_vault.cached_settlement_price_e18,
                };
                assert_ne!(current_hlp_curve_prices(&market).unwrap().base_in_quote_e18(), reference);

                let preview = market.quote_hlp_withdrawal(target, slice).unwrap();
                let exit = market.withdraw_single_sided(target, slice).unwrap();
                let units = exit.opposite_amount_out;
                let mark = current_hlp_curve_prices(&market).unwrap().base_in_quote_e18();
                let value = market.spot_convert(target.opposite(),units.unsigned_abs() as u64,mark,
                    if units < 0 {Rounding::Up} else {Rounding::Down}).unwrap();
                let net = i128::from(exit.target_amount_out) + units.signum()*i128::from(value);
                assert_eq!(net, i128::from(preview));
                // What the trade's rounding took from the vault, the trade paid
                // its holders; it waits with their swap fees.
                let paid = match target {
                    MarketAsset::Base => swap.quote.settlement_rounding.base_vault,
                    MarketAsset::Quote => swap.quote.settlement_rounding.quote_vault,
                };
                assert!((preview + paid).abs_diff(baseline) <= 4);

                // A trader who moves the price, exits their hLP, then reverses
                // the trade does not extract value in this zero/30-bps fixture.
                let mut reverse = SwapRequest {
                    current_slot: 3,
                    current_unix_timestamp: 0,
                    asset_in: asset_in.opposite(),
                    reserve_credit: first_out,
                    protocol_fee_bps: 0,
                }
                .prepare(&mut market)
                .unwrap();
                let reverse_quote = reverse.leverage_quote();
                let reverse_credit = LeverageSwapFeeCredit::from_total_actual_credit(
                    &reverse_quote,
                    reverse.quote.fee.claimable_fee_debit,
                )
                .unwrap();
                reverse
                    .apply(
                        &mut market,
                        SwapCashPolicy::Spot,
                        reverse_credit,
                        3,
                        0,
                        ProtocolAuctionSplit::default(),
                        None,
                    )
                    .unwrap();
                let gain_at_initial_price = i128::from(exit.target_amount_out) + units - i128::from(baseline)
                    + i128::from(reverse_quote.amount_out)
                    - i128::from(amount_in);
                assert!(gain_at_initial_price <= 0, "fee={fee_bps}, target={target:?}, input={asset_in:?}");
                market.assert_market_invariants().unwrap();
            }
        }
    }
}

#[test]
fn extreme_forward_price_values_both_hlp_numeraires_without_a_rounded_reciprocal() {
    let mut market = Market::current_layout();
    market.base_side.asset_decimals = 0;
    market.quote_side.asset_decimals = 0;
    let price = (u128::from(NAD) + 1) * PRICE_SCALE;
    let prices = hlp_curve_prices_from_base_price_e18(price).unwrap();
    // One whole token of either asset in the market's internal amount units.
    let unit = market.normalize_amount(1, 0).unwrap();

    assert_eq!(
        asset_value_in_target_nad_with_prices(&market, prices, MarketAsset::Base, 1, MarketAsset::Quote).unwrap(),
        unit * (NAD as u128 + 1),
    );
    assert_eq!(
        asset_value_in_target_nad_with_prices(&market, prices, MarketAsset::Quote, NAD + 1, MarketAsset::Base,)
            .unwrap(),
        unit,
    );
    assert_eq!(
        raw_amount_from_target_value_nad_with_prices(
            &market,
            prices,
            MarketAsset::Quote,
            MarketAsset::Base,
            unit,
        )
        .unwrap(),
        NAD + 1,
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Whatever a share, an atom of debt or the price is worth, a rebuild
    /// leaves a vault its equity to less than an atom of its target, never
    /// more, and with a hedge short of or past its claim by no more than one
    /// debt step and one share.
    #[test]
    fn a_rebuild_keeps_a_vaults_equity_whole(
        decimals in prop_oneof![Just([6_u8, 6_u8]), Just([8, 6]), Just([2, 2]), Just([0, 6]), Just([9, 2]), Just([12, 12])],
        supply_bits in 10..50_u32,
        reserve_bits in (20..60_u32, 20..60_u32),
        price_bits in 30..90_u32,
        equity_ppm in 1..2_000_000_u64,
        index in prop_oneof![Just(NAD as u128), NAD as u128..=60 * NAD as u128],
        noise in any::<u64>(),
        base in any::<bool>(),
    ) {
        let mut market = Market::current_layout();
        [market.base_side.asset_decimals, market.quote_side.asset_decimals] = decimals;
        market.debt.base_borrow_index_nad = index;
        market.debt.quote_borrow_index_nad = index;
        let some = |bits: u32, turn: u32| (1_u128 << bits) + (u128::from(noise.rotate_left(turn)) & ((1 << bits) - 1));
        let supply = some(supply_bits, 0) as u64;
        let outside = (some(reserve_bits.0 + 12, 13), some(reserve_bits.1 + 12, 29));
        let prices = hlp_curve_prices_from_base_price_e18(some(price_bits, 41)).unwrap();
        let (target, own, other) = if base { (MarketAsset::Base, outside.0, outside.1) } else { (MarketAsset::Quote, outside.1, outside.0) };
        let equity = own * u128::from(equity_ppm) / 1_000_000;
        // Amounts no market can hold are refused.
        let Ok(settled) = market.settle_hlp_equity(target, prices, equity, outside, supply) else { return Ok(()) };
        let borrowed = target.opposite();
        let atom = |asset: MarketAsset| market.normalize_amount(1, market.side(asset).asset_decimals).unwrap();
        let worth = |units: u128| prices.convert(units, borrowed, target, Rounding::Down).unwrap();
        let debt = u128::from(settled.debt) * atom(borrowed);
        prop_assert_eq!(Debt::shares_to_debt(settled.debt_shares, index).unwrap(), u128::from(settled.debt));
        let outside_value = own + worth(other);
        let held = mul_div_u128(u128::from(settled.srlp_shares), outside_value, u128::from(supply)).unwrap();
        // Everything the vault and its holders have, against what they had.
        let after = held + u128::from(settled.leftover) * atom(target);
        let before = equity + worth(debt);
        prop_assert!(after <= before + 1, "{} > {}", after, before);
        prop_assert!(before - after <= atom(target) + 4, "lost {} units of {}", before - after, equity);
        // The position itself stays solvent.
        prop_assert!(held + 1 >= worth(debt), "{} < {}", held, worth(debt));
        let claim = mul_div_u128(u128::from(settled.srlp_shares), other, u128::from(supply)).unwrap();
        // Never short by more than `hlp_rounding_atoms` allows for, and the few
        // units of the target its value is read to.
        let share = other / u128::from(supply) + 1 + prices.convert(4, target, borrowed, Rounding::Up).unwrap();
        let step = index.div_ceil(NAD as u128) * atom(borrowed);
        prop_assert!(debt <= claim + step + share, "short by {} of {}", debt - claim, step + share);
    }
}

#[cfg(feature = "benchmark")]
fn captured_vob_market() -> Market {
    let bytes = include_bytes!("../fixtures/vob-market-layout25.bin");
    Market::try_deserialize(&mut bytes.as_slice()).unwrap()
}

#[cfg(feature = "benchmark")]
#[test]
fn captured_vob_bids_survive_fractional_output_rounding() {
    use crate::benchmark_api::{BenchmarkClock, BenchmarkMarket, BenchmarkSwapRequest};
    use crate::state::FutarchyAuthority;

    let authority =
        FutarchyAuthority::try_deserialize(&mut include_bytes!("../fixtures/vob-authority-layout25.bin").as_slice())
            .unwrap();
    let clock = BenchmarkClock {
        slot: 505_496_119,
        unix_timestamp: 1_790_677_156,
    };
    // These are the twelve candidate bid levels for the captured devnet
    // market. Before the carry certificate, six failed BrokenInvariant;
    // the quote-side raw reconciliation was four atoms instead of three.
    // Using recorded start debt changes the fractional ordinary coordinate;
    // all twelve bids now require exactly one certified output atom.
    for (amount, expected_carry) in [
        (540_606, 1),
        (1_082_025, 1),
        (1_624_259, 1),
        (2_167_308, 1),
        (2_711_176, 1),
        (3_255_864, 1),
        (3_801_374, 1),
        (4_347_710, 1),
        (4_894_872, 1),
        (5_442_864, 1),
        (5_991_686, 1),
        (6_541_340, 1),
    ] {
        let market = captured_vob_market();
        let benchmark = BenchmarkMarket::from_market_state(market, clock).unwrap();
        let request = BenchmarkSwapRequest {
            asset_in: MarketAsset::Base,
            reserve_credit: amount,
            protocol_fee_bps: authority.revenue_share.swap_bps,
            protocol_auction_split: authority.protocol_auction_split,
        };
        let result = benchmark
            .preview_swap(request)
            .unwrap_or_else(|error| panic!("bid {amount}: {error:?}"));
        assert!(result.quote.amount_out > 0, "bid {amount}");
        let mut before = captured_vob_market();
        let prepared = crate::transitions::amm::SwapRequest {
            current_slot: clock.slot,
            current_unix_timestamp: clock.unix_timestamp,
            asset_in: MarketAsset::Base,
            reserve_credit: amount,
            protocol_fee_bps: authority.revenue_share.swap_bps,
        }
        .prepare(&mut before)
        .unwrap();
        let transition = prepared.concentrated_transition.as_ref().unwrap();
        assert_eq!(transition.base_output_rounding_carry, 0, "bid {amount}");
        assert_eq!(transition.quote_output_rounding_carry, expected_carry, "bid {amount}");
    }
}

#[cfg(feature = "benchmark")]
#[test]
fn captured_vob_bid_rejects_unexplained_reserve_drift() {
    use crate::state::FutarchyAuthority;

    let authority =
        FutarchyAuthority::try_deserialize(&mut include_bytes!("../fixtures/vob-authority-layout25.bin").as_slice())
            .unwrap();
    let mut market = captured_vob_market();
    let mut prepared = crate::transitions::amm::SwapRequest {
        current_slot: 505_496_119,
        current_unix_timestamp: 1_790_677_156,
        asset_in: MarketAsset::Base,
        reserve_credit: 1_082_025,
        protocol_fee_bps: authority.revenue_share.swap_bps,
    }
    .prepare(&mut market)
    .unwrap();
    // The certified carry is one atom. An additional four unexplained atoms
    // must still fail the original three-atom reconciliation bound.
    market.quote_side.reserves.live_reserve += 4;
    let error = prepared
        .finalize_state(
            &mut market,
            505_496_119,
            authority.revenue_share.swap_bps,
            authority.protocol_auction_split,
        )
        .unwrap_err();
    assert_eq!(error, error!(ErrorCode::BrokenInvariant));
}

#[cfg(feature = "benchmark")]
#[test]
fn captured_vob_asks_certify_only_base_output_rounding() {
    use crate::benchmark_api::{BenchmarkClock, BenchmarkMarket, BenchmarkSwapRequest};
    use crate::state::FutarchyAuthority;

    let authority =
        FutarchyAuthority::try_deserialize(&mut include_bytes!("../fixtures/vob-authority-layout25.bin").as_slice())
            .unwrap();
    let clock = BenchmarkClock {
        slot: 505_496_119,
        unix_timestamp: 1_790_677_156,
    };
    for amount in [500_000, 1_000_000, 2_000_000, 4_000_000] {
        let market = captured_vob_market();
        let benchmark = BenchmarkMarket::from_market_state(market, clock).unwrap();
        let request = BenchmarkSwapRequest {
            asset_in: MarketAsset::Quote,
            reserve_credit: amount,
            protocol_fee_bps: authority.revenue_share.swap_bps,
            protocol_auction_split: authority.protocol_auction_split,
        };
        let result = benchmark
            .preview_swap(request)
            .unwrap_or_else(|error| panic!("ask {amount}: {error:?}"));
        assert!(result.quote.amount_out > 0, "ask {amount}");
        let mut before = captured_vob_market();
        let prepared = crate::transitions::amm::SwapRequest {
            current_slot: clock.slot,
            current_unix_timestamp: clock.unix_timestamp,
            asset_in: MarketAsset::Quote,
            reserve_credit: amount,
            protocol_fee_bps: authority.revenue_share.swap_bps,
        }
        .prepare(&mut before)
        .unwrap();
        let transition = prepared.concentrated_transition.as_ref().unwrap();
        assert_eq!(transition.quote_output_rounding_carry, 0, "ask {amount}");
        assert!(transition.base_output_rounding_carry <= 1, "ask {amount}");
    }
}

mod interest {
    use super::*;
    include!("liquidity_hlp_interest.rs");
}

/// A first hLP deposit whose ownership rounds away must not create receipts
/// backed by zero value. Such receipts price every later entry against zero
/// NAV, so one dust deposit would close hLP entry on that side. It also
/// borrows nothing, which is the first check it fails.
#[test]
fn first_hlp_deposit_must_create_positive_value() {
    let mut market = Market::current_layout();
    market.debt.base_borrow_index_nad = NAD as u128;
    market.debt.quote_borrow_index_nad = NAD as u128;
    market.add_liquidity(1_000_000_000, 1_000_000).unwrap();

    let mut dust = market.clone();
    let error = dust.deposit_single_sided(MarketAsset::Base, 1, 1).unwrap_err();
    assert_eq!(error, error!(ErrorCode::HlpFirstDepositTooSmall));

    let first = market.deposit_single_sided(MarketAsset::Base, 1_000_000, 1).unwrap();
    assert_eq!(first.hlp_amount, 1_000_000);
    let prices = current_hlp_curve_prices(&market).unwrap();
    assert!(hlp_share_nav_nad_with_prices(&market, MarketAsset::Base, prices).unwrap() > 0);
    market.assert_market_invariants().unwrap();
    let next = market.deposit_single_sided(MarketAsset::Base, 1_000_000, 1).unwrap();
    assert!(next.hlp_amount > 0);
    market.assert_market_invariants().unwrap();
}

#[test]
fn consecutive_partial_hlp_exits_keep_live_reserve_on_funded_debt() {
    use crate::state::{AmmConfig, AmmState};
    use crate::transitions::amm::SwapRequest;
    use crate::transitions::liquidity::SwapCashPolicy;
    use crate::transitions::LeverageSwapFeeCredit;
    fn swap(market: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64) -> Result<()> {
        let mut prepared = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: amount,
            protocol_fee_bps: 0,
        }
        .prepare(market)?;
        let quote = prepared.leverage_quote();
        let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, prepared.quote.fee.claimable_fee_debit)?;
        prepared
            .apply(market, SwapCashPolicy::Spot, credit, slot, 0, ProtocolAuctionSplit::default(), None)
            .map(|_| ())?;
        market.assert_market_invariants()
    }
    for concentrated in [false, true] {
        let mut market = Market::current_layout();
        market.add_liquidity(1_000_000, 1_000_000).unwrap();
        market.debt.base_borrow_index_nad = NAD as u128;
        market.debt.quote_borrow_index_nad = NAD as u128;
        market.config.settlement_divergence_bps = 10_000;
        market.deposit_single_sided(MarketAsset::Base, 200_000, 1).unwrap();
        market.deposit_single_sided(MarketAsset::Quote, 200_000, 1).unwrap();
        market.config.swap_fee_bps = 30;
        if concentrated {
            market.config.amm = AmmConfig {
                peak_amplification_nad: 4 * NAD,
                core_half_width_bps: 100,
                fade_width_bps: 400,
                center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
                ..AmmConfig::default()
            };
            *market.amm = AmmState::default();
            market.prepare_amm_for_swap(1).unwrap();
        }
        swap(&mut market, MarketAsset::Quote, 30_000, 2).unwrap();
        // Five consecutive partial exits without an intervening swap used to
        // leave the borrowed-side live reserve above the funded debt by more
        // than the three-atom identity tolerance, and every swap reverted.
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let supply = match target {
                MarketAsset::Base => market.base_hlp_vault.hlp_supply,
                MarketAsset::Quote => market.quote_hlp_vault.hlp_supply,
            };
            for k in 0..30_u64 {
                market.withdraw_single_sided(target, supply / 37 + k % 3).unwrap();
                let vault = match target {
                    MarketAsset::Base => market.base_hlp_vault,
                    MarketAsset::Quote => market.quote_hlp_vault,
                };
                assert_eq!(vault.hlp_live_reserve(target.opposite()), vault.debt_principal);
            }
        }
        swap(&mut market.clone(), MarketAsset::Base, 1_000, 3).unwrap();
        swap(&mut market.clone(), MarketAsset::Quote, 1_000, 3).unwrap();
        market.clone().deposit_single_sided(MarketAsset::Base, 10_000, 1).unwrap();
    }
}

#[test]
fn hlp_exit_imbalance_is_capped_by_the_bounded_market_price() {
    use crate::oracle::{OracleObservation, OraclePolicy, RuntimePricing};
    use crate::state::{AmmConfig, AmmState};
    let mut native = Market::current_layout();
    native.add_liquidity(1_000_000, 1_000_000).unwrap();
    native.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
        ..AmmConfig::default()
    };
    *native.amm = AmmState::default();
    native.prepare_amm_for_swap(1).unwrap();
    // Selling a 10,000 base surplus for quote, and covering a 10,000 quote
    // shortfall with base, on the native curve.
    let native_surplus = settled_close_target_amount(&native, MarketAsset::Quote, 0, 10_000, 0).unwrap();
    let native_retained = 50_000 - settled_close_target_amount(&native, MarketAsset::Base, 50_000, 0, 10_000).unwrap();
    for reference in [PRICE_SCALE / 2, 2 * PRICE_SCALE] {
        let mut market = native.clone();
        market.oracle.policy = OraclePolicy {
            lambda_bps: 9_000,
            adjustment_cap_nad: 2 * NAD,
            ..OraclePolicy::default()
        };
        market.oracle.runtime = RuntimePricing::bind(
            market.oracle.policy,
            OracleObservation {
                price_e18: reference,
                ..OracleObservation::default()
            },
        );
        market.checkpoint_oracle_risk_depth(false).unwrap();
        let curve = market.bounded_curve().unwrap().unwrap();
        let (low, high) = curve.price_bounds_e18(market.ordinary_curve_point_nad().unwrap()).unwrap();
        let surplus = settled_close_target_amount(&market, MarketAsset::Quote, 0, 10_000, 0).unwrap();
        assert!(surplus <= native_surplus);
        assert!(u128::from(surplus) <= Price::value_at(10_000, low, Rounding::Down).unwrap());
        let retained = 50_000 - settled_close_target_amount(&market, MarketAsset::Base, 50_000, 0, 10_000).unwrap();
        assert!(retained >= native_retained);
        assert!(u128::from(retained) >= Price::amount_for(10_000, high, Rounding::Down).unwrap());
    }
}

/// A first hLP deposit must borrow at least one atom of the opposite
/// asset. A vault can still own srLP with no debt once a partial exit takes
/// its last debt atom. Its holders' exit, its quote and the orphan close after
/// a complete direct burn must all clear that vault, after which the side
/// accepts deposits again.
#[test]
fn zero_debt_hlp_vault_exits_and_orphan_closes() {
    use crate::instructions::reconcile_live_hlp_supply;
    let fresh = |base: u64, quote: u64| {
        let mut market = Market::current_layout();
        market.debt.base_borrow_index_nad = NAD as u128;
        market.debt.quote_borrow_index_nad = NAD as u128;
        market.add_liquidity(base, quote).unwrap();
        market
    };
    let vault = |market: &Market, target: MarketAsset| match target {
        MarketAsset::Base => market.base_hlp_vault,
        MarketAsset::Quote => market.quote_hlp_vault,
    };
    // One srLP share claims about 0.03 atoms of the borrowed asset, so the
    // first cohort needs about one borrowed atom of target, 1,012 atoms.
    for (base, quote, target) in [
        (1_000_000_000, 1_000_000, MarketAsset::Base),
        (1_000_000, 1_000_000_000, MarketAsset::Quote),
    ] {
        for amount in [1, 40, 63, 100, 1_000, 1_011] {
            let error = fresh(base, quote).deposit_single_sided(target, amount, 1).unwrap_err();
            assert_eq!(error, error!(ErrorCode::HlpFirstDepositTooSmall), "{target:?} {amount}");
        }
        let mut smallest = fresh(base, quote);
        smallest.deposit_single_sided(target, 1_012, 1).unwrap();
        assert_eq!(vault(&smallest, target).debt_shares, 1);

        // One debt atom: three quarters of the cohort exit and repay it.
        let mut market = fresh(base, quote);
        market.deposit_single_sided(target, 2_000, 1).unwrap();
        market.prepare_amm_for_swap(1).unwrap();
        assert_eq!(vault(&market, target).debt_shares, 1);
        let supply = vault(&market, target).hlp_supply;
        assert_eq!(market.withdraw_single_sided(target, supply * 3 / 4).unwrap().debt_repaid, 1);
        let left = vault(&market, target);
        assert!(left.srlp_shares > 0 && left.debt_shares == 0 && left.debt_principal == 0);
        assert!(!market.hlp_terminally_closed(target));

        let mut exit = market.clone();
        let quoted = exit.quote_hlp_withdrawal(target, left.hlp_supply).unwrap();
        let receipt = exit.withdraw_single_sided(target, left.hlp_supply).unwrap();
        assert_eq!(receipt.target_amount_out, quoted);
        assert!(quoted > 0);
        assert_eq!((receipt.debt_repaid, receipt.interest_paid, receipt.hlp_supply), (0, 0, 0));
        assert!(exit.hlp_terminally_closed(target));
        exit.assert_market_invariants().unwrap();

        // Every receipt burned directly: entry waits for the orphan close,
        // which anyone can complete.
        let mut orphan = market.clone();
        let error = reconcile_live_hlp_supply(&mut orphan.clone(), target, 0, false).unwrap_err();
        assert_eq!(error, error!(ErrorCode::InvalidHlpMintSupply));
        reconcile_live_hlp_supply(&mut orphan, target, 0, true).unwrap();
        let close = orphan.withdraw_single_sided(target, left.hlp_supply).unwrap();
        assert_eq!(close.target_amount_out, quoted);
        assert!(orphan.hlp_terminally_closed(target));
        reconcile_live_hlp_supply(&mut orphan, target, 0, false).unwrap();
        let entry = orphan.deposit_single_sided(target, 1_000_000, 1).unwrap();
        assert_eq!(entry.hlp_amount, 1_000_000);
        assert!(vault(&orphan, target).debt_shares > 0);
        orphan.assert_market_invariants().unwrap();
    }
}


/// An hLP stop order fires on `hlp_principal_nav_per_token_nad`,
/// which converts the vault's borrowed claim net of its funding debt at the
/// current curve price. Every active-hLP swap re-hedges both vaults around its
/// endpoint, so that net stays near zero and a same-slot price push of up to
/// about 9x moves the stop NAV by less than a basis point. Accrued funding
/// opens a small shortfall that is converted at the price; it does not change
/// the result. If a change ever leaves an active vault exposed to a swap, this
/// test fails.
#[test]
fn a_same_slot_swap_cannot_push_the_hlp_stop_nav() {
    use crate::state::{AmmConfig, AmmState};
    use crate::transitions::amm::SwapRequest;
    use crate::transitions::liquidity::SwapCashPolicy;
    use crate::transitions::LeverageSwapFeeCredit;

    let mut fresh = Market::current_layout();
    // Large enough that one atom of NAV per token is far below a basis point.
    let scale = 1_000;
    fresh.add_liquidity(1_000_000 * scale, 1_000_000 * scale).unwrap();
    fresh.debt.base_borrow_index_nad = NAD as u128;
    fresh.debt.quote_borrow_index_nad = NAD as u128;
    fresh.deposit_single_sided(MarketAsset::Base, 20_000 * scale, 1).unwrap();
    fresh.deposit_single_sided(MarketAsset::Quote, 20_000 * scale, 1).unwrap();
    fresh.config.amm = AmmConfig {
        peak_amplification_nad: 4 * NAD,
        core_half_width_bps: 100,
        fade_width_bps: 400,
        center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
        ..AmmConfig::default()
    };
    *fresh.amm = AmmState::default();
    fresh.prepare_amm_for_swap(1).unwrap();
    // The same market after about 46 days of funding.
    let funded_slot = 10_000_000;
    let mut funded = fresh.clone();
    funded.accrue_interest_to_slot(funded_slot).unwrap();
    funded.advance_amm_clock(funded_slot).unwrap();
    funded.checkpoint_hlp_vaults().unwrap();
    assert!(funded.debt.base_borrow_index_nad > NAD as u128 && funded.debt.quote_borrow_index_nad > NAD as u128);

    let spot = |market: &Market| market.current_concentrated_spot_price_e18().unwrap().unwrap();
    for (initial, slot) in [(fresh, 1), (funded, funded_slot)] {
        let start_price = spot(&initial);
        for target in [MarketAsset::Base, MarketAsset::Quote] {
            let slice = match target {
                MarketAsset::Base => initial.base_hlp_vault.hlp_supply,
                MarketAsset::Quote => initial.quote_hlp_vault.hlp_supply,
            } / 2;
            let nav_before = initial.hlp_principal_nav_per_token_nad(target, slice).unwrap();
            for asset_in in [MarketAsset::Base, MarketAsset::Quote] {
                for amount_in in [200_000 * scale, 500_000 * scale, 2_000_000 * scale] {
                    let mut market = initial.clone();
                    let mut swap = SwapRequest {
                        current_slot: slot,
                        current_unix_timestamp: 0,
                        asset_in,
                        reserve_credit: amount_in,
                        protocol_fee_bps: 0,
                    }
                    .prepare(&mut market)
                    .unwrap();
                    let quote = swap.leverage_quote();
                    let fee_credit =
                        LeverageSwapFeeCredit::from_total_actual_credit(&quote, swap.quote.fee.claimable_fee_debit)
                            .unwrap();
                    swap.apply(&mut market, SwapCashPolicy::Spot, fee_credit, slot, 0, ProtocolAuctionSplit::default(), None)
                        .unwrap();

                    let price = spot(&market);
                    let nav = market.hlp_principal_nav_per_token_nad(target, slice).unwrap();
                    let case = format!(
                        "slot={slot}, target={target:?}, input={asset_in:?}, amount={amount_in}, \
                         price {start_price}->{price}, nav {nav_before}->{nav}"
                    );
                    // The push is real: the price moves by at least a quarter.
                    assert!(price.abs_diff(start_price) * 4 >= start_price.min(price), "{case}");
                    // The stop NAV moves by at most one basis point (measured:
                    // at most 0.11 bp, at the 9x push).
                    assert!(u128::from(nav.abs_diff(nav_before)) * 10_000 <= u128::from(nav_before), "{case}");
                }
            }
        }
    }
}

/// A market where a one-atom first hLP deposit is accepted.
fn amm01_market() -> Market {
    use crate::constants::{DEFAULT_BORROW_APR_NAD, MARKET_LAYOUT_VERSION};
    use crate::state::{AmmConfig, Debt, MarketConfig, MarketSide, ReserveShares, Reserves};
    let reserve = 1_000_000 * NAD;
    let side = || {
        Box::new(MarketSide {
            asset_decimals: 9,
            reserves: Reserves {
                live_reserve: u128::from(reserve),
                cash_reserve: reserve,
                ..Reserves::default()
            },
            shares: ReserveShares {
                srlp_supply: reserve,
                forfeited_srlp_supply: 0,
            },
            ..MarketSide::default()
        })
    };
    let mut market = Market {
        version: MARKET_LAYOUT_VERSION,
        base_side: side(),
        quote_side: side(),
        config: MarketConfig {
            divergence_fee_share_cap_bps: 2_000,
            volatility_fee_share_cap_bps: 2_000,
            amm: AmmConfig::default(),
            ..MarketConfig::default()
        },
        debt: Debt {
            base_borrow_index_nad: NAD as u128,
            quote_borrow_index_nad: NAD as u128,
            base_borrow_apr_nad: DEFAULT_BORROW_APR_NAD,
            quote_borrow_apr_nad: DEFAULT_BORROW_APR_NAD,
            ..Debt::default()
        },
        ..Market::current_layout()
    };
    market.ensure_amm_initialized(1).unwrap();
    market
}

/// The smallest first deposit: one atom.
const DUST_COHORT: u64 = 1;

/// The smallest first deposit, then funding and swaps, round the
/// base cohort down to nothing while its receipts stay outstanding.
fn amm01_dust_cohort() -> (Market, u64) {
    use crate::transitions::amm::SwapRequest;
    let mut market = amm01_market();
    let receipt = market.deposit_single_sided(MarketAsset::Base, DUST_COHORT, 1).unwrap();
    assert_eq!(receipt.hlp_amount, DUST_COHORT);
    let mut slot = 1;
    for step in 0..8 {
        slot += 2_000_000;
        market.accrue_interest_to_slot(slot).unwrap();
        let asset_in = if step % 2 == 0 { MarketAsset::Quote } else { MarketAsset::Base };
        let mut swap = SwapRequest {
            current_slot: slot,
            current_unix_timestamp: 0,
            asset_in,
            reserve_credit: 1_000 * NAD,
            protocol_fee_bps: 0,
        }
        .prepare(&mut market)
        .unwrap();
        swap.finalize_state(&mut market, slot, 0, ProtocolAuctionSplit::default())
            .unwrap();
        if market.base_hlp_vault.holds_nothing() {
            return (market, slot);
        }
    }
    panic!("the dust cohort never rounded down to nothing");
}

/// Priced against a NAV of zero, every deposit into the rounded cohort would
/// revert, and only an explicit settlement rotates a cohort, so one atom
/// would block the side for good. The next deposit restarts the vault as a
/// first deposit and the dust receipt keeps a claim of about one atom.
#[test]
fn a_rounded_dust_hlp_cohort_restarts_on_the_next_deposit() {
    let (dust, slot) = amm01_dust_cohort();
    let vault = dust.base_hlp_vault;
    assert_eq!(vault.hlp_supply, DUST_COHORT);
    assert!(!vault.terminal_settled && !dust.hlp_frozen(MarketAsset::Base));
    // The rotation rule still holds: no one can rotate the cohort away.
    assert!(dust
        .clone()
        .retire_hlp_cohort(MarketAsset::Base, DUST_COHORT, Pubkey::new_unique())
        .is_err());

    // The same deposit into a vault with no receipts at all, for comparison.
    let deposit = 10_000 * NAD;
    let mut control = dust.clone();
    control.base_hlp_vault.hlp_supply = 0;
    control.deposit_single_sided(MarketAsset::Base, deposit, 1).unwrap();
    let control_claim = control.quote_hlp_withdrawal(MarketAsset::Base, deposit).unwrap();

    let mut market = dust.clone();
    let receipt = market.deposit_single_sided(MarketAsset::Base, deposit, 1).unwrap();
    assert_eq!(receipt.hlp_amount, deposit);
    let vault = market.base_hlp_vault;
    assert_eq!(vault.hlp_supply, deposit + DUST_COHORT);
    assert!(vault.srlp_shares > 0 && vault.debt_shares > 0);
    market.assert_market_invariants().unwrap();
    // The dust receipts take about an atom each of the new cohort: the
    // depositor can withdraw as much as from a vault that never had them, less
    // those atoms and quote rounding.
    let depositor_claim = market.quote_hlp_withdrawal(MarketAsset::Base, deposit).unwrap();
    assert!(depositor_claim + DUST_COHORT + 3 >= control_claim, "{depositor_claim} < {control_claim}");

    // The side works again: swaps re-hedge it and the depositor can exit.
    let mut swap = crate::transitions::amm::SwapRequest {
        current_slot: slot + 1,
        current_unix_timestamp: 0,
        asset_in: MarketAsset::Quote,
        reserve_credit: 1_000 * NAD,
        protocol_fee_bps: 0,
    }
    .prepare(&mut market)
    .unwrap();
    swap.finalize_state(&mut market, slot + 1, 0, ProtocolAuctionSplit::default())
        .unwrap();
    assert!(market.base_hlp_vault.srlp_shares > 0);
    market.withdraw_single_sided(MarketAsset::Base, deposit).unwrap();
    assert_eq!(market.base_hlp_vault.hlp_supply, DUST_COHORT);
    market.assert_market_invariants().unwrap();
}

/// Only rounded dust that is small next to the deposit restarts a vault. A
/// terminally settled cohort keeps the rotation path reserved for it.
#[test]
fn only_rounded_dust_small_next_to_the_deposit_restarts_a_vault() {
    let (dust, _) = amm01_dust_cohort();
    let smallest = 10_000 * DUST_COHORT;
    let error = dust
        .clone()
        .deposit_single_sided(MarketAsset::Base, smallest - 1, 1)
        .unwrap_err();
    assert_eq!(error, error!(ErrorCode::HlpFirstDepositTooSmall));
    let receipt = dust.clone().deposit_single_sided(MarketAsset::Base, smallest, 1).unwrap();
    assert_eq!(receipt.hlp_amount, smallest);

    let mut settled = dust.clone();
    settled.base_hlp_vault.terminal_settled = true;
    assert!(settled.deposit_single_sided(MarketAsset::Base, 10_000 * NAD, 1).is_err());
}

/// A vault that holds nothing does not keep the market from
/// resetting at `MIN_LIQUIDITY`, so the last LP can exit in full. The swap
/// account layout still counts its receipts.
#[test]
fn dust_hlp_receipts_do_not_block_the_last_lp_exit() {
    let (mut market, slot) = amm01_dust_cohort();
    assert!(market.has_active_hlp());
    assert!(market.base_hlp_vault.holds_nothing() && market.quote_hlp_vault.holds_nothing());
    let user = market.base_side.shares.srlp_supply - crate::constants::MIN_LIQUIDITY;
    market.remove_liquidity(user).unwrap();
    market.finalize_amm_transition_and_observe_risk(slot).unwrap();
    assert_eq!(market.base_side.shares.srlp_supply, crate::constants::MIN_LIQUIDITY);
    assert!(!market.amm.initialized);
}

fn swap_exact_in(market: &mut Market, asset_in: MarketAsset, amount: u64, slot: u64) {
    let mut prepared = crate::transitions::amm::SwapRequest {
        current_slot: slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit: amount,
        protocol_fee_bps: 0,
    }
    .prepare(market)
    .unwrap();
    prepared
        .finalize_state(market, slot, 0, crate::state::ProtocolAuctionSplit::default())
        .unwrap();
}

/// An entry re-settles both vaults in whole atoms, so either can start or end
/// a few atoms off its hedge: a debt certified one step above its claim, or
/// funding interest too small to rebalance. In a vault under about a million
/// borrowed atoms, and wherever one atom of either mint is worth more than
/// 0.00001 token, those atoms exceed the dust allowance. No such entry is
/// refused, and neither vault's holders lose more than the atoms rounded.
#[test]
fn hlp_entries_never_fail_on_whole_atom_rounding() {
    let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % bound
    };
    for (decimals, price) in [(6_u8, 1_u64), (8, 1), (9, 1), (4, 1_000), (6, 100_000), (8, 100_000), (9, 1_000_000)] {
        let base_unit = 10_u64.pow(decimals.into());
        let quote_unit = price * 1_000_000;
        for steps in [1_u64, 3] {
            // Vaults of a ten-thousandth of a token, a tenth, and a hundred.
            for vault_divisor in [10_000_u64, 10, 0] {
                let vault = |unit: u64| unit.checked_div(vault_divisor).unwrap_or(100 * unit);
                for _ in 0..60 {
                    let mut market = Market::current_layout();
                    market.base_side.asset_decimals = decimals;
                    market.quote_side.asset_decimals = 6;
                    market.debt.base_borrow_index_nad = u128::from(steps * NAD);
                    market.debt.quote_borrow_index_nad = u128::from(steps * NAD);
                    market.add_liquidity(1_000 * base_unit, 1_000 * quote_unit).unwrap();
                    // A vault too small to borrow one atom cannot open.
                    if market.deposit_single_sided(MarketAsset::Base, vault(base_unit).max(1), 1).is_err()
                        || market.deposit_single_sided(MarketAsset::Quote, vault(quote_unit).max(1), 1).is_err()
                    {
                        continue;
                    }
                    let mut slot = 1;
                    for _ in 0..next(5) {
                        slot += next(20_000);
                        let (asset_in, unit) =
                            [(MarketAsset::Base, base_unit), (MarketAsset::Quote, quote_unit)][next(2) as usize];
                        swap_exact_in(&mut market, asset_in, 1 + next(20 * unit), slot);
                    }
                    market.accrue_interest_to_slot(slot + next(50_000)).unwrap();
                    let (target, unit) =
                        [(MarketAsset::Base, base_unit), (MarketAsset::Quote, quote_unit)][next(2) as usize];
                    let before = market.clone();
                    let receipt = market
                        .deposit_single_sided(target, vault(unit) / 4 + 1 + next(unit), 1)
                        .unwrap_or_else(|error| {
                            panic!("{decimals} decimals at {price}, index {steps}, vault 1/{vault_divisor}: {error}")
                        });
                    market.assert_market_invariants().unwrap();
                    let prices = current_hlp_curve_prices(&before).unwrap();
                    for vault in [MarketAsset::Base, MarketAsset::Quote] {
                        let supply = u128::from(match vault {
                            MarketAsset::Base => before.base_hlp_vault.hlp_supply,
                            MarketAsset::Quote => before.quote_hlp_vault.hlp_supply,
                        });
                        let supply_after = if vault == target { u128::from(receipt.hlp_supply) } else { supply };
                        // New receipts own part of both the neutral claim and
                        // the signed spot balance, at the same pre-entry mark.
                        let nav = |m: &Market| {
                            let mut value = i128::try_from(hlp_share_nav_nad_with_prices(m, vault, prices).unwrap()).unwrap();
                            let held = m.hlp_funding_limit.spot_position(vault);
                            for asset in [MarketAsset::Base, MarketAsset::Quote] {
                                let n = held.amount(asset);
                                let marked = asset_value_in_target_nad_with_prices(m, prices, asset, n.unsigned_abs() as u64, vault).unwrap();
                                value += n.signum() * i128::try_from(marked).unwrap();
                            }
                            u128::try_from(value).unwrap()
                        };
                        let atom = |asset| asset_value_in_target_nad_with_prices(&before, prices, asset, 1, vault).unwrap();
                        let coarser_atom = atom(MarketAsset::Base).max(atom(MarketAsset::Quote)).max(1);
                        assert!(nav(&market) * supply / supply_after + 3 * coarser_atom >= nav(&before));
                    }
                }
            }
        }
    }
}

/// Settling an entry floors both vaults' debts, and ordinary LPs carry what the
/// floors drop, up to an atom of each mint. A holder of a whole vault who picks
/// the best of many entry sizes, leaves again and repeats would collect it, so
/// every entry pays that rounding first and the loop loses.
#[test]
fn repeated_hlp_entries_never_earn_the_settlement_rounding() {
    let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % bound
    };
    // Base decimals and a pool of about a million a side against a six-decimal
    // quote. One base atom is worth 1, 0.01, 1,000 and 0.004 of the quote token.
    for (decimals, base, quote) in [
        (0_u8, 1_001_371_u64, 1_001_370_000_077_u64),
        (2, 100_137_123, 1_001_370_000_077),
        (0, 1_001, 1_001_000_000_077),
        (6, 250_137_123, 1_000_550_000_077),
    ] {
        for owned in [MarketAsset::Base, MarketAsset::Quote] {
            let mut market = Market::current_layout();
            market.base_side.asset_decimals = decimals;
            market.quote_side.asset_decimals = 6;
            market.debt.base_borrow_index_nad = 1_037_000_000;
            market.debt.quote_borrow_index_nad = 1_037_000_000;
            market.add_liquidity(base, quote).unwrap();
            market.finalize_amm_transition_and_observe_risk(1).unwrap();
            for (target, reserve) in [(MarketAsset::Base, base), (MarketAsset::Quote, quote)] {
                market.deposit_single_sided(target, reserve / 23, 1).unwrap();
                market.finalize_amm_transition_and_observe_risk(1).unwrap();
            }
            let prices = current_hlp_curve_prices(&market).unwrap();
            let value = |m: &Market, asset, atoms| {
                asset_value_in_target_nad_with_prices(m, prices, asset, atoms, owned).unwrap() as i128
            };
            let vault_value = |m: &Market| hlp_share_nav_nad_with_prices(m, owned, prices).unwrap() as i128;
            // The attacker's vault and the cash its round trips cost.
            let (start, mut cash) = (vault_value(&market), 0_i128);
            for _ in 0..60 {
                let mut best: Option<(i128, i128, Market)> = None;
                for _ in 0..24 {
                    let target = [MarketAsset::Base, MarketAsset::Quote][next(2) as usize];
                    let reserve = if target == MarketAsset::Base { base } else { quote };
                    let bound = [16, 2_000, reserve / 100 + 1, reserve / 4][next(4) as usize];
                    let amount = 1 + next(bound);
                    let mut trial = market.clone();
                    let Ok(entry) = trial.deposit_single_sided(target, amount, 1) else { continue };
                    trial.finalize_amm_transition_and_observe_risk(1).unwrap();
                    let Ok(exit) = trial.withdraw_single_sided(target, entry.hlp_amount) else { continue };
                    trial.finalize_amm_transition_and_observe_risk(1).unwrap();
                    let net = value(&trial, target, exit.target_amount_out) - value(&trial, target, amount);
                    let gain = net + vault_value(&trial);
                    if best.as_ref().is_none_or(|(most, _, _)| gain > *most) {
                        best = Some((gain, net, trial));
                    }
                }
                let Some((_, net, trial)) = best else { continue };
                cash += net;
                market = trial;
            }
            let profit = vault_value(&market) + cash - start;
            assert!(profit <= 0, "{decimals} decimals, {owned:?} vault: the loop earned {profit} nad");
            market.assert_market_invariants().unwrap();
        }
    }
}

/// An exit sells the borrowed surplus left after its share of the debt is
/// repaid, often a single atom. Where one atom of the borrowed token is worth
/// less than a curve unit of the vault's token, that sale pays nothing: the
/// pool keeps the atom, as it keeps every quote's floor, and the exit pays
/// what it redeemed. Partial exits in a row, with no swap between them, all
/// go through and pay their quote.
#[test]
fn an_hlp_exit_whose_borrowed_surplus_sells_for_nothing_goes_through() {
    use crate::state::{AmmConfig, AmmState};
    let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % bound
    };
    // A 6-decimal token at 5e-8 of a 9-decimal one: an atom of the cheap
    // token is worth a twentieth of a curve unit of the other.
    let (base_atoms, quote_atoms) = (2_000_000_000_000_000_u64, 100_000_000_000_u64);
    let pool_of = |decimals: (u8, u8), base_atoms: u64, quote_atoms: u64| {
        let mut market = Market::current_layout();
        market.base_side.asset_decimals = decimals.0;
        market.quote_side.asset_decimals = decimals.1;
        market.debt.base_borrow_index_nad = NAD as u128;
        market.debt.quote_borrow_index_nad = NAD as u128;
        market.config.swap_fee_bps = 30;
        market.config.settlement_divergence_bps = 10_000;
        market.add_liquidity(base_atoms, quote_atoms).unwrap();
        market.config.amm = AmmConfig {
            peak_amplification_nad: 4 * NAD,
            core_half_width_bps: 100,
            fade_width_bps: 400,
            center_ema_half_life_ms: crate::constants::MIN_HALF_LIFE_MS,
            ..AmmConfig::default()
        };
        *market.amm = AmmState::default();
        market.prepare_amm_for_swap(1).unwrap();
        market.finalize_amm_transition_and_observe_risk(1).unwrap();
        market
    };
    let pool = || pool_of((6, 9), base_atoms, quote_atoms);
    // The quote vault sells cheap base; mirrored, the base vault sells cheap quote.
    let market = pool();
    assert_eq!(settled_close_target_amount(&market, MarketAsset::Quote, 1_000, 1, 0).unwrap(), 1_000);
    assert_eq!(settled_close_target_amount(&market, MarketAsset::Quote, 1_000, 3, 2).unwrap(), 1_000);
    let mirrored = pool_of((9, 6), quote_atoms, base_atoms);
    assert_eq!(settled_close_target_amount(&mirrored, MarketAsset::Base, 1_000, 1, 0).unwrap(), 1_000);

    let mut exits = 0;
    for _ in 0..4 {
        let mut market = pool();
        market
            .deposit_single_sided(MarketAsset::Quote, quote_atoms / 20 + next(quote_atoms / 10), 1)
            .unwrap();
        market.finalize_amm_transition_and_observe_risk(1).unwrap();
        for _ in 0..20 {
            let (asset_in, atoms) =
                [(MarketAsset::Base, base_atoms), (MarketAsset::Quote, quote_atoms)][next(2) as usize];
            swap_exact_in(&mut market, asset_in, 1 + next(atoms / 50), 1);
            let mut exiting = market.clone();
            for _ in 0..5 {
                let amount = next(exiting.quote_hlp_vault.hlp_supply / 2).max(1);
                let quoted = exiting.quote_hlp_withdrawal(MarketAsset::Quote, amount).unwrap();
                let receipt = exiting.withdraw_single_sided(MarketAsset::Quote, amount).unwrap();
                let units = receipt.opposite_amount_out;
                let mark = current_hlp_curve_prices(&market).unwrap().base_in_quote_e18();
                let value = market.spot_convert(MarketAsset::Base, units.unsigned_abs() as u64,mark,
                    if units < 0 {Rounding::Up} else {Rounding::Down}).unwrap();
                assert_eq!(i128::from(receipt.target_amount_out) + units.signum()*i128::from(value), i128::from(quoted));
                exiting.assert_market_invariants().unwrap();
                exits += 1;
            }
        }
    }
    assert_eq!(exits, 400);
}
