use super::*;

#[test]
fn in_place_refresh_matches_canonical_decoder_and_reuses_boxes() {
    let mut bytes = Vec::new();
    Market::current_layout().try_serialize(&mut bytes).unwrap();
    let mut target = Market::current_layout();
    let pointers = (
        &*target.base_side as *const MarketSide,
        &*target.quote_side as *const MarketSide,
        &*target.amm as *const AmmState,
    );
    // Perturb every wire byte. Valid canonical encodings must refresh the
    // entire account, including fields not currently used by protection.
    for index in 8..bytes.len() {
        let original = bytes[index];
        bytes[index] = original.wrapping_add(1);
        if let Ok(expected) = Market::try_deserialize(&mut bytes.as_slice()) {
            target.reload_from_account_bytes(&bytes).unwrap();
            let mut actual_bytes = Vec::new();
            let mut expected_bytes = Vec::new();
            target.try_serialize(&mut actual_bytes).unwrap();
            expected.try_serialize(&mut expected_bytes).unwrap();
            assert_eq!(actual_bytes, expected_bytes, "wire byte {index}");
        }
        bytes[index] = original;
    }
    assert_eq!(
        pointers,
        (
            &*target.base_side as *const MarketSide,
            &*target.quote_side as *const MarketSide,
            &*target.amm as *const AmmState,
        )
    );
    assert!(target.reload_from_account_bytes(&bytes[..bytes.len() - 1]).is_err());
    bytes[0] ^= 1;
    assert!(target.reload_from_account_bytes(&bytes).is_err());
}

/// The leverage delegate reads both sides' cash after a CPI without decoding
/// the whole market. It must read what the canonical decoder reads, at every
/// encoding of the fields before and including the sides, and refuse a
/// foreign discriminator or a truncated account.
#[test]
fn cash_reserves_read_from_bytes_match_the_canonical_decoder() {
    let mut market = Market::current_layout();
    market.base_side.reserves.cash_reserve = 0x0102_0304_0506_0708;
    market.quote_side.reserves.cash_reserve = 0x1112_1314_1516_1718;
    market.oracle.policy.lambda_bps = 4_321;
    market.version = 7;
    let mut bytes = Vec::new();
    market.try_serialize(&mut bytes).unwrap();
    assert_eq!(
        Market::cash_reserves_from_account_bytes(&bytes).unwrap(),
        (0x0102_0304_0506_0708, 0x1112_1314_1516_1718)
    );
    // Perturb every wire byte up to the end of the quote side.
    let sides_end = 8 + crate::state::OracleState::INIT_SPACE + 1 + 32 + 2 * MarketSide::INIT_SPACE;
    for index in 8..sides_end {
        let original = bytes[index];
        bytes[index] = original.wrapping_add(1);
        if let Ok(expected) = Market::try_deserialize(&mut bytes.as_slice()) {
            assert_eq!(
                Market::cash_reserves_from_account_bytes(&bytes).unwrap(),
                (expected.base_side.reserves.cash_reserve, expected.quote_side.reserves.cash_reserve),
                "wire byte {index}"
            );
        }
        bytes[index] = original;
    }
    assert!(Market::cash_reserves_from_account_bytes(&bytes[..sides_end - 1]).is_err());
    bytes[0] ^= 1;
    assert!(Market::cash_reserves_from_account_bytes(&bytes).is_err());
}
