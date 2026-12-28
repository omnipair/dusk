use super::*;
use crate::state::Market;

fn market_with_supply(live: u64, junior: u64) -> Market {
    let mut market = Market::current_layout();
    let supply = live + MIN_LIQUIDITY + junior;
    market.base_side.shares.srlp_supply = supply;
    market.quote_side.shares.srlp_supply = supply;
    market.tranches.junior_reserve_shares = junior;
    market
}

#[test]
fn a_direct_srlp_burn_is_forfeited_and_stops_earning_yield() {
    let mut market = market_with_supply(10_000, 500);
    let supply = market.base_side.shares.srlp_supply;
    // Consistent live supply: nothing to recognize.
    market.reconcile_live_srlp_supply(10_000).unwrap();
    assert_eq!(market.base_side.shares.forfeited_srlp_supply, 0);
    assert_eq!(market.yield_eligible_srlp_supply().unwrap(), supply);

    // A holder burns 4,000 srLP directly through Token-2022.
    market.reconcile_live_srlp_supply(6_000).unwrap();
    assert_eq!(market.base_side.shares.forfeited_srlp_supply, 4_000);
    assert_eq!(market.quote_side.shares.forfeited_srlp_supply, 4_000);
    // Principal stays put; only the yield denominator shrinks.
    assert_eq!(market.base_side.shares.srlp_supply, supply);
    assert_eq!(market.yield_eligible_srlp_supply().unwrap(), supply - 4_000);

    // Reconciling again is idempotent, and a later burn adds to it.
    market.reconcile_live_srlp_supply(6_000).unwrap();
    assert_eq!(market.base_side.shares.forfeited_srlp_supply, 4_000);
    market.reconcile_live_srlp_supply(5_000).unwrap();
    assert_eq!(market.base_side.shares.forfeited_srlp_supply, 5_000);
}

#[test]
fn a_live_supply_above_the_identity_is_never_treated_as_a_burn() {
    let mut market = market_with_supply(10_000, 0);
    market.reconcile_live_srlp_supply(12_000).unwrap();
    assert_eq!(market.base_side.shares.forfeited_srlp_supply, 0);
    let mut empty = Market::current_layout();
    empty.reconcile_live_srlp_supply(0).unwrap();
    assert_eq!(empty.base_side.shares.forfeited_srlp_supply, 0);
}

mod formal {
    include!("../formal/deposit.rs");
}
