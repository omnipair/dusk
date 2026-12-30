use super::*;
use crate::transitions::amm::{PreparedSwap, SwapRequest};

fn prepare(m: &mut Market, asset_in: MarketAsset, reserve_credit: u64, current_slot: u64) -> Box<PreparedSwap> {
    SwapRequest {
        current_slot,
        current_unix_timestamp: 0,
        asset_in,
        reserve_credit,
        protocol_fee_bps: 1_000,
    }
    .prepare(m)
    .unwrap()
}

fn execute(m: &mut Market, asset: MarketAsset, size: u64, slot: u64) -> AmmSwapQuote {
    let mut trade = prepare(m, asset, size, slot);
    let quote = trade.quote;
    trade
        .finalize_state(m, slot, 1_000, ProtocolAuctionSplit::default())
        .unwrap();
    // Compare the actual post-settlement mark including atom rounding
    // to the quote within the existing price-integrity refit allowance.
    let spot = m.current_concentrated_spot_price_e18().unwrap().unwrap();
    assert!(spot.abs_diff(m.amm.last_trade_price_e18) <= spot / 100_000_000);
    assert!(spot.abs_diff(quote.reserve_end_price_e18) <= spot / 100_000_000);
    m.base_side.fees.assert_backed().unwrap();
    m.quote_side.fees.assert_backed().unwrap();
    quote
}

fn fresh(config: AmmConfig) -> Market {
    let mut m = market_with_liquidity(config);
    m.ensure_amm_initialized(10).unwrap();
    m.last_update_slot = 10;
    let price = m.current_concentrated_spot_price_e18().unwrap();
    m.add_liquidity(10_000_000 * NAD, 10_000_000 * NAD).unwrap();
    m.finalize_amm_transition_and_observe_risk(10).unwrap();
    assert_eq!(price, m.current_concentrated_spot_price_e18().unwrap());
    m
}

#[test]
fn live_depth_exact_input_and_expiring_surcharge() {
    for asset in [MarketAsset::Base, MarketAsset::Quote] {
        let mut m = fresh(AmmConfig::default());
        let input = 300_000 * NAD;
        let price = m.current_concentrated_spot_price_e18().unwrap();
        let before = m.ordinary_curve_point_nad().unwrap();
        let mut half = m.clone();
        let mut mature = m.clone();
        let a = execute(&mut m, asset, input, 10);
        let b = execute(&mut half, asset, input, 760);
        let c = execute(&mut mature, asset, input, 1510);
        assert_eq!(a.fee.maturity_debit, (u128::from(input) * 3).div_ceil(14) as u64);
        assert!(a.amount_out.abs_diff(1_000_000 * NAD * 3 / 13) <= 1);
        assert!(a.amount_out < b.amount_out && b.amount_out < c.amount_out);
        assert!(a.fee.maturity_debit > b.fee.maturity_debit && b.fee.maturity_debit > 0);
        assert_eq!(c.fee.maturity_debit, 0);
        for q in [a, b, c] {
            assert_eq!(Some(q.start_price_e18), price);
        }
        assert_eq!(before.base_reserve, before.quote_reserve);
        assert_eq!(m.side(asset).deferred_spot_fees(), a.fee.maturity_debit);
        m.side_mut(asset).carry_forward_swap_fees().unwrap();
        assert_eq!(m.side(asset).fees.swap_fee_growth_index_q64, 0);
        m.accrue_interest_to_slot(11).unwrap();
        m.side_mut(asset).carry_forward_swap_fees().unwrap();
        assert_eq!(m.side(asset).fees.unallocated_swap_fee_liability, 0);
        assert_eq!(m.side(asset).fees.swap_fee_liability, a.fee.maturity_debit);
    }
}

#[test]
fn cumulative_fee_prices_same_slot_splits_and_respects_the_cap() {
    for config in [AmmConfig::default(), concentrated_config()] {
        let mut whole = fresh(config);
        let mut split = whole.clone();
        let mut large = whole.clone();
        let asset = MarketAsset::Base;
        let one = execute(&mut whole, asset, 300_000 * NAD, 10);
        let mut total = 0;
        let mut fees = 0;
        for _ in 0..3 {
            let q = execute(&mut split, asset, 100_000 * NAD, 10);
            total += q.amount_out;
            fees += q.fee.maturity_debit;
        }
        assert!(
            fees.abs_diff(one.fee.maturity_debit) <= 5,
            "{fees} vs {}",
            one.fee.maturity_debit
        );
        assert!(total.abs_diff(one.amount_out) <= 5, "{total} vs {}", one.amount_out);
        let q = execute(&mut large, asset, 4_000_000 * NAD, 10);
        assert!(q.fee.total_fee_debit <= 2_000_000 * NAD);
    }
}

#[test]
fn aging_an_hlp_entry_and_a_second_ordinary_deposit_does_not_move_the_mark() {
    for config in [AmmConfig::default(), concentrated_config()] {
        for asset in [MarketAsset::Base, MarketAsset::Quote] {
            let mut m = market_with_liquidity(config);
            m.config.swap_fee_bps = 30;
            m.ensure_amm_initialized(10).unwrap();
            m.last_update_slot = 10;
            let deposit = 100_000 * NAD;
            m.deposit_single_sided(asset, deposit, 1).unwrap();
            m.finalize_amm_transition_and_observe_risk(10).unwrap();
            let base = m.current_concentrated_spot_price_e18().unwrap().unwrap();
            let q = |m: &Market, slot| prepare(&mut m.clone(), asset, 10_000 * NAD, slot).quote;
            let (a, b, c) = (q(&m, 10), q(&m, 760), q(&m, 1510));
            assert!(a.fee.maturity_debit > b.fee.maturity_debit && b.fee.maturity_debit > 0);
            assert_eq!(c.fee.maturity_debit, 0);
            for trade in [a, b, c] {
                assert!(trade.start_price_e18.abs_diff(base) < base / 100_000_000);
                assert!(trade.fee.spot_fills.input[asset.code() as usize] > 0);
            }
            m.update_at_slot(760).unwrap();
            m.add_liquidity(deposit, deposit).unwrap();
            m.finalize_amm_transition_and_observe_risk(760).unwrap();
            let pending = m.hlp_funding_limit._reserved;
            assert!(pending[0] > 0 && pending[1 + asset.code() as usize] > 0);
            assert_eq!(pending[3], 760);
            assert_eq!(pending[4 + asset.code() as usize], 10);
            assert!(q(&m, 1510).fee.maturity_debit > 0);
            assert_eq!(q(&m, 2260).fee.maturity_debit, 0);
            let fraction = m.funding_vault(asset.opposite()).hlp_supply / 2;
            m.withdraw_single_sided(asset, fraction).unwrap();
            m.finalize_amm_transition_and_observe_risk(760).unwrap();
            assert_eq!(m.hlp_funding_limit._reserved[0], pending[0]);
            assert_eq!(
                m.hlp_funding_limit._reserved[1 + asset.code() as usize],
                pending[1 + asset.code() as usize] - fraction
            );
        }
    }
}
