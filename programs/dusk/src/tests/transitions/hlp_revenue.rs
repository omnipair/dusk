use super::*;

#[test]
fn live_receipts_and_protocol_partition_whole_units() {
    let mut vault = HlpVault::default();
    assert_eq!(vault.split_hlp_leftover(3).unwrap(), (3, 0));
    vault.hlp_supply = 50;
    vault.forfeited_hlp_supply = 50;
    assert_eq!(vault.split_hlp_leftover(3).unwrap(), (1, 2));
    for supply in 1..=48_u64 {
        for live in 0..=supply {
            vault.hlp_supply = live;
            vault.forfeited_hlp_supply = supply - live;
            for gross in [0, 1, 2, 3, 97, u64::MAX] {
                let (holders, protocol) = vault.split_hlp_leftover(gross).unwrap();
                assert_eq!(holders + protocol, gross);
                assert_eq!(
                    u128::from(protocol),
                    (u128::from(gross) * u128::from(supply - live)).div_ceil(u128::from(supply))
                );
            }
        }
    }
}

#[test]
fn funded_burn_credit_books_once_and_leaves_live_rights_untouched() {
    let mut side = MarketSide::default();
    side.reserves.cash_reserve = 11;
    side.reserves.live_reserve = 29;
    side.fees.ledger.credited = 4;
    let before = side.curve_reserve().unwrap();
    side.book_hlp_forfeiture(2).unwrap();
    assert_eq!(side.curve_reserve().unwrap(), before - 2);
    assert_eq!(side.fees.ledger.credited, 4);
    assert_eq!(side.reserves.cash_reserve, 9);
    assert_eq!(side.reserves.live_reserve, 27);
    assert_eq!(side.fees.ledger.protocol_pending, 2);
    for _ in 0..2 {
        side.fees
            .book_protocol_interest(ProtocolAuctionSplit::default(), 0)
            .unwrap();
        assert_eq!(side.fees.ledger.protocol_pending, 0);
        assert_eq!(
            side.fees.interest_protocol_fee_liability + side.fees.interest_buyback_fee_liability,
            2
        );
    }
}

#[test]
fn short_cash_waives_the_unfunded_part_without_reducing_live_claims() {
    for cash in [0, 1, 2, 11] {
        let mut side = MarketSide::default();
        side.reserves.cash_reserve = cash;
        side.reserves.live_reserve = 29;
        side.fees.ledger.credited = 4;
        side.fees.ledger.protocol_pending = 1;
        side.pay_hlp_forfeiture(2).unwrap();
        let paid = cash.min(2);
        assert_eq!(side.reserves.cash_reserve, cash - paid);
        assert_eq!(side.reserves.live_reserve, 29 - u128::from(paid));
        assert_eq!(side.fees.ledger.credited, 4);
        assert_eq!(side.fees.ledger.protocol_pending, 1 + paid);
        side.reserves.cash_reserve = 17;
        side.pay_hlp_forfeiture(0).unwrap();
        assert_eq!(side.reserves.cash_reserve, 17);
    }
}

#[test]
fn invalid_booking_leaves_both_balances_intact() {
    let mut side = MarketSide::default();
    side.reserves.cash_reserve = 1;
    side.reserves.live_reserve = 3;
    assert!(side.book_hlp_forfeiture(2).is_err());
    side.fees.ledger.protocol_pending = u64::MAX;
    assert!(side.book_hlp_forfeiture(1).is_err());
    assert_eq!(side.reserves.cash_reserve, 1);
    assert_eq!(side.reserves.live_reserve, 3);
    assert_eq!(side.fees.ledger.protocol_pending, u64::MAX);
}
