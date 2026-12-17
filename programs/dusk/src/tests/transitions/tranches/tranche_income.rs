use super::*;

#[test]
fn tranche_income_encoding_matches_borsh_field_order() {
    let mut bytes = vec![0_u8; TrancheIncome::INIT_SPACE];
    bytes[0] = 1;
    for (index, byte) in bytes[1..139].iter_mut().enumerate() {
        *byte = index as u8;
    }
    bytes[139..141].copy_from_slice(&9_999_u16.to_le_bytes());
    bytes[141..143].copy_from_slice(&5_000_u16.to_le_bytes());
    let parsed = TrancheIncome::try_from_slice(&bytes).unwrap();
    assert!(parsed.initialized);
    assert_eq!(parsed.carry.interest_remainder_bps, 9_999);
    assert_eq!(parsed.carry.swap_remainder_bps, 5_000);
    assert_eq!(parsed.reserve_shares, u64::from_le_bytes([2, 3, 4, 5, 6, 7, 8, 9]));
    assert_eq!(
        parsed.seed_interest_remainder,
        u64::from_le_bytes([130, 131, 132, 133, 134, 135, 136, 137])
    );
    assert_eq!(parsed.try_to_vec().unwrap(), bytes);
    for i in [0] {
        let mut invalid = bytes.clone();
        invalid[i] = 2;
        assert!(TrancheIncome::try_from_slice(&invalid).is_err());
    }
}

/// DUSK-105: a wiped generation's replacement keeps the four sub-atom Q64
/// remainders with the seed and carry, and restarts its indexes and
/// checkpoints for the new receipts.
#[test]
fn successor_lane_keeps_sub_atom_remainders_and_restarts_indexes() {
    let old = TrancheIncome {
        initialized: true,
        income_share_bps: 1_000,
        reserve_shares: 5,
        receipt_supply: 3,
        swap_growth_q64: 1 << 70,
        interest_growth_q64: 1 << 71,
        swap_remainder: 2,
        interest_remainder: 1,
        seed_swap_amount: 11,
        seed_interest_amount: 13,
        seed_swap_checkpoint: 1 << 69,
        seed_interest_checkpoint: 1 << 68,
        seed_swap_remainder: 5,
        seed_interest_remainder: 7,
        carry: TrancheRevenueCarry { interest_remainder_bps: 17, swap_remainder_bps: 19 },
    };
    let next = old.successor(2_500);
    // TrancheIncome has no PartialEq; compare its Borsh encoding.
    assert_eq!(
        next.try_to_vec().unwrap(),
        TrancheIncome {
            initialized: true,
            income_share_bps: 2_500,
            swap_remainder: 2,
            interest_remainder: 1,
            seed_swap_amount: 11,
            seed_interest_amount: 13,
            seed_swap_remainder: 5,
            seed_interest_remainder: 7,
            carry: old.carry,
            ..Default::default()
        }
        .try_to_vec()
        .unwrap()
    );
    // The carried distributor remainder joins the next distribution, so the
    // two generations together index every unit but the final remainder.
    let (first, carried) = distribute_growth_q64(1, 3, 0).unwrap();
    let (second, remainder) = distribute_growth_q64(1, 3, carried).unwrap();
    assert_eq!(carried, 1);
    assert_eq!(first * 3 + second * 3 + u128::from(remainder), 2 << 64);
}
