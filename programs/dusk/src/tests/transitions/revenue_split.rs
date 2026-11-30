use super::*;

fn half_split() -> ProtocolAuctionSplit {
    ProtocolAuctionSplit {
        fee_auction_bps: 5_000,
        buyback_auction_bps: 5_000,
    }
}

#[test]
fn fragmented_protocol_credits_do_not_starve_the_buyback_lane() {
    let split = half_split();
    let (mut fee, mut buyback) = (0_u64, 0_u64);
    for _ in 0..10_001 {
        let (f, b) = split_protocol_auction_fee_balanced(1, &split, fee, buyback).unwrap();
        fee += f;
        buyback += b;
    }
    // Flooring every one-atom credit used to route all 10,001 atoms to the
    // fee lane. Balanced rounding keeps the lanes within one atom of 50/50.
    assert_eq!(fee + buyback, 10_001);
    assert!(fee.abs_diff(buyback) <= 1, "fee {fee}, buyback {buyback}");
}

#[test]
fn whole_atom_splits_are_unchanged() {
    let split = half_split();
    assert_eq!(split_protocol_auction_fee_balanced(10, &split, 0, 0).unwrap(), (5, 5));
    let all_fee = ProtocolAuctionSplit::default();
    assert_eq!(split_protocol_auction_fee_balanced(7, &all_fee, 3, 0).unwrap(), (7, 0));
}
