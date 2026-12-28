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
    let mut carry = 0;
    for _ in 0..10_001 {
        let (f, b) = split_protocol_auction_fee(1, &split, &mut carry).unwrap();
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
    assert_eq!(split_protocol_auction_fee(10, &split, &mut 0).unwrap(), (5, 5));
    let all_fee = ProtocolAuctionSplit::default();
    assert_eq!(split_protocol_auction_fee(7, &all_fee, &mut 0).unwrap(), (7, 0));
}

#[test]
fn settling_either_interest_auction_does_not_change_lifetime_split() {
    for lane in [ProtocolAuctionLane::Fee, ProtocolAuctionLane::Buyback] {
        let mut fees = Fees::default();
        let mut settled = 0;
        for _ in 0..11 {
            fees.credit_protocol_interest_revenue(1, half_split(), 0).unwrap();
            let balance = fees.protocol_auction_liability(lane, ProtocolRevenueSource::Interest);
            if balance > 0 {
                fees.settle_protocol_auction_liability(lane, ProtocolRevenueSource::Interest, balance).unwrap();
                settled += balance;
            }
        }
        let mut lump = Fees::default();
        lump.credit_protocol_interest_revenue(11, half_split(), 0).unwrap();
        assert_eq!(settled, lump.protocol_auction_liability(lane, ProtocolRevenueSource::Interest));
        assert_eq!(settled + fees.interest_protocol_fee_liability + fees.interest_buyback_fee_liability, 11);
        assert_eq!(fees.interest_buyback_remainder_bps, lump.interest_buyback_remainder_bps);
    }
}

mod formal {
    include!("../formal/revenue.rs");
}
