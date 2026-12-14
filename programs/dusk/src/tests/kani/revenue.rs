// Kani proof harnesses for `transitions/revenue.rs`.
use super::*;

dusk_proof! {
    /// The protocol fee splits exactly into the fee-auction and buyback buckets.
    fn split_protocol_auction_fee_conserves() {
        let protocol_fee: u64 = kani::any();
        let buyback_auction_bps: u16 = kani::any();
        kani::assume(buyback_auction_bps <= BPS_DENOMINATOR);
        let split = ProtocolAuctionSplit {
            fee_auction_bps: BPS_DENOMINATOR - buyback_auction_bps,
            buyback_auction_bps,
        };
        let (fee, buyback) = split_protocol_auction_fee(protocol_fee, &split).unwrap_or_else(|_| panic!("unexpected Err"));
        assert!(fee as u128 + buyback as u128 == protocol_fee as u128);
        if buyback_auction_bps == 0 {
            assert!(buyback == 0);
        }
    }
}
