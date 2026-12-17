use super::*;
use proptest::prelude::*;

#[test]
fn creator_seed_is_funded_once_and_not_a_second_claim() {
    let mut capital = TrancheCapital::default();
    assert_eq!(capital.seed_from_creator(100_000, 101_000).unwrap(), 100);
    // The 100-share seed is padded with virtual receipts to the minimum.
    assert_eq!(capital.permanent_receipts, JUNIOR_MIN_PERMANENT_RECEIPTS);
    assert_eq!(capital.junior_receipt_supply, JUNIOR_MIN_PERMANENT_RECEIPTS);
    assert_eq!(capital.senior_reserve_shares(101_000).unwrap(), 100_900);
    assert!(capital.seed_from_creator(100_000, 101_000).is_err());
    assert_eq!(capital.junior_value(101_000, 101_000).unwrap(), 100);
}

#[test]
fn junior_absorbs_both_assets_without_reusing_the_same_budget() {
    let mut capital = TrancheCapital::default();
    let mut total = 100;
    capital.enter(20, total).unwrap();
    let base_loss = capital.absorb_loss(100, 12, &mut total).unwrap();
    assert_eq!(base_loss.senior_loss_value, 0);
    assert_eq!((total, capital.junior_reserve_shares), (88, 8));
    assert_eq!(capital.senior_reserve_shares(total).unwrap(), 80);
    let quote_loss = capital.absorb_loss(88, 15, &mut total).unwrap();
    assert_eq!(quote_loss.junior_value_before, 8);
    assert_eq!(quote_loss.senior_loss_value, 7);
    assert!(quote_loss.junior_wiped);
    assert_eq!((total, capital.junior_reserve_shares), (80, 0));
}

#[test]
fn exit_uses_current_value_and_does_not_withdraw_cash() {
    let mut capital = TrancheCapital::default();
    let mut total = 100;
    capital.enter(20, total).unwrap();
    capital.queued_receipts = 10;
    capital.absorb_loss(100, 10, &mut total).unwrap();
    assert_eq!(capital.convert_queued(10).unwrap(), 5);
    assert_eq!(total, 90);
    assert_eq!(capital.senior_reserve_shares(total).unwrap(), 85);
    assert_eq!(capital.junior_reserve_shares, 5);
    assert_eq!(capital.junior_receipt_supply, 10);
}

#[test]
fn wipe_requires_new_generation_and_does_not_revive_old_receipts() {
    let mut capital = TrancheCapital::default();
    let mut total = 10_000;
    capital.enter(2_000, total).unwrap();
    capital.absorb_loss(10_000, 2_000, &mut total).unwrap();
    assert!(capital.enter(1_005, total).is_err());
    let retired = capital.retire_wiped_generation().unwrap();
    assert_eq!(retired.junior_receipt_supply, 2_000);
    assert_eq!(retired.junior_reserve_shares, 0);
    assert_eq!(capital.generation, 1);
    assert_eq!(capital.enter(1_005, total).unwrap(), 5);
    assert_eq!(capital.junior_receipt_supply, 1_005);
    assert_eq!(capital.permanent_receipts, JUNIOR_MIN_PERMANENT_RECEIPTS);
}

#[test]
fn rolled_over_generation_cannot_start_on_a_dust_first_entry() {
    let mut capital = TrancheCapital { generation: 1, ..TrancheCapital::default() };
    for dust in [1, JUNIOR_MIN_PERMANENT_RECEIPTS] {
        assert!(capital.enter(dust, 100_000).is_err());
    }
    assert_eq!(capital, TrancheCapital { generation: 1, ..TrancheCapital::default() });
    // The first mover keeps only what exceeds the locked minimum, so it no
    // longer owns the whole income lane, and later entrants price normally.
    assert_eq!(capital.enter(JUNIOR_MIN_PERMANENT_RECEIPTS + 1, 100_000).unwrap(), 1);
    assert_eq!(capital.permanent_receipts, JUNIOR_MIN_PERMANENT_RECEIPTS);
    assert_eq!(capital.enter(5_000, 100_000).unwrap(), 5_000);
    assert_eq!(capital.permanent_receipts, JUNIOR_MIN_PERMANENT_RECEIPTS);
}

#[test]
fn request_fee_changes_ownership_not_backing_or_total_receipts() {
    let mut capital = TrancheCapital::default();
    capital.enter(20_000, 100_000).unwrap();
    capital.pay_seed_fee(10).unwrap();
    assert_eq!(capital.permanent_receipts, 10);
    assert_eq!(capital.junior_receipt_supply, 20_000);
    assert_eq!(capital.junior_reserve_shares, 20_000);
    capital.queued_receipts = 19_990;
    assert!(capital.pay_seed_fee(1).is_err());
}

proptest! {
    #[test]
    fn senior_units_are_preserved_and_backing_conserved(
        total in 1_000_u64..=1_000_000_000,
        junior_bps in 0_u64..=10_000,
        loss_bps in 0_u64..=10_000,
        unit_value in 1_u64..=1_000_000,
    ) {
        let mut capital = TrancheCapital::default();
        let junior = total * junior_bps / 10_000;
        if junior > 0 { capital.enter(junior, total).unwrap(); }
        let senior = total - junior;
        let value_before = total as u128 * unit_value as u128;
        let loss = value_before * loss_bps as u128 / 10_000;
        let mut after_total = total;
        let receipt = capital.absorb_loss(value_before, loss, &mut after_total).unwrap();
        assert_eq!(capital.senior_reserve_shares(after_total).unwrap(), senior);
        capital.validate(after_total).unwrap();
        assert!(receipt.reserve_shares_burned <= junior);
        if receipt.senior_loss_value == 0 && after_total > 0 {
            let after_value = (value_before - loss) * senior as u128 / after_total as u128;
            assert!(after_value >= senior as u128 * unit_value as u128);
        }
    }
}

#[test]
fn sub_thousand_atom_creator_deposit_can_still_fund_its_seed() {
    let mut capital = TrancheCapital::default();
    assert_eq!(capital.seed_from_creator(17, 1_017).unwrap(), 1);
    assert_eq!(capital.permanent_receipts, JUNIOR_MIN_PERMANENT_RECEIPTS);
    assert_eq!(capital.junior_value(1_017, 1_017).unwrap(), 1);
    assert_eq!(capital.junior_reserve_shares, 1);
    assert_eq!(capital.senior_reserve_shares(1_017).unwrap(), 1_016);

}

#[test]
fn tranche_capital_encoding_matches_fixed_borsh_field_order() {
    let capital = TrancheCapital {
        junior_reserve_shares: 0x1020_3040_5060_7080,
        junior_receipt_supply: u64::MAX,
        permanent_receipts: 17,
        queued_receipts: 23,
        generation: 42,
        overburned_loss_value: 0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10,
        junior_compound_carry_q64: 0x1122_3344_5566_7788,
        restricted_slots: 0x0a0b_0c0d,
        restricted_since: 0x1a1b_1c1d,
        opening_receipt_padding: 999,
    };
    let mut expected: Vec<u8> = [capital.junior_reserve_shares, capital.junior_receipt_supply,
        capital.permanent_receipts, capital.queued_receipts, capital.generation]
        .into_iter().flat_map(u64::to_le_bytes).collect();
    expected.extend_from_slice(&capital.overburned_loss_value.to_le_bytes());
    for value in [capital.junior_compound_carry_q64, capital.restricted_slots, capital.restricted_since] {
        expected.extend_from_slice(&value.to_le_bytes());
    }
    expected.extend_from_slice(&capital.opening_receipt_padding.to_le_bytes());
    assert_eq!(capital.try_to_vec().unwrap(), expected);
    assert_eq!(TrancheCapital::try_from_slice(&expected).unwrap(), capital);
    assert!(TrancheCapital::try_from_slice(&expected[..79]).is_err());
}

#[test]
fn junior_can_be_fully_wiped_in_one_loss_before_senior_pays_the_remainder() {
    let mut capital = TrancheCapital::default();
    let mut total = 100;
    capital.enter(60, total).unwrap();
    let loss = capital.absorb_loss(100, 100, &mut total).unwrap();
    assert!(loss.junior_wiped);
    assert_eq!(loss.junior_value_before, 60);
    assert_eq!(loss.senior_loss_value, 40);
    assert_eq!(capital.junior_reserve_shares, 0);
    assert_eq!(total, 40);
}

#[test]
fn partitioned_losses_burn_the_same_junior_shares_as_one_loss() {
    // 1,000 reserve shares worth 1,000,000: one share is worth 1,000.
    let fresh = || TrancheCapital {
        junior_reserve_shares: 500,
        junior_receipt_supply: 500,
        ..TrancheCapital::default()
    };
    let mut aggregate = fresh();
    let mut aggregate_total = 1_000;
    aggregate.absorb_loss(1_000_000, 10_000, &mut aggregate_total).unwrap();
    assert_eq!(aggregate.junior_reserve_shares, 490);

    // The same 10,000 of loss in 100 events of 100 each. Rounding each event
    // up alone would burn one whole share per event, 100 shares in total.
    let mut split = fresh();
    let mut total = 1_000_u64;
    let mut value = 1_000_000_u128;
    for _ in 0..100 {
        split.absorb_loss(value, 100, &mut total).unwrap();
        value -= 100;
    }
    assert!(
        split.junior_reserve_shares + 1 >= aggregate.junior_reserve_shares,
        "split burned {} shares, aggregate 10",
        500 - split.junior_reserve_shares
    );
}

/// Nemesis N5-REV-01: a generation whose receipt price is so high that the
/// whole pool could no longer enter without passing the `u64` receipt supply
/// is archivable even before its backing per receipt reaches 0.1% of opening.
#[test]
fn a_generation_the_pool_could_not_refill_is_archivable() {
    // 500 receipts per reserve share: above 0.1% of the 1:1 opening backing.
    let capital = TrancheCapital {
        junior_reserve_shares: 1_000_000,
        junior_receipt_supply: 500_000_000,
        ..Default::default()
    };
    let fits = u64::MAX / 500;
    assert!(!capital.archivable(fits).unwrap());
    assert!(capital.archivable(fits + 1).unwrap());
    // At 1,000 receipts per share the backing-ratio rule applies at any size.
    let hollow = TrancheCapital {
        junior_receipt_supply: 1_000_000_000,
        ..capital
    };
    assert!(hollow.archivable(2_000_000).unwrap());
    // Without receipts there is no generation to archive.
    assert!(!TrancheCapital::default().archivable(1).unwrap());
}

/// Nemesis N120R2-HLP-01: a one-share seed opens at 1,000 receipts per share.
/// That price alone is no loss, so the generation is not archivable on a
/// large pool until a real loss makes it hollow.
#[test]
fn a_seed_padded_generation_is_not_hollow_without_a_loss() {
    let total = 100_000_000_000_000_000_u64;
    let mut capital = TrancheCapital { generation: 1, ..Default::default() };
    assert_eq!(capital.enter_permanent(1, total).unwrap(), JUNIOR_MIN_PERMANENT_RECEIPTS);
    assert_eq!(capital.opening_receipt_padding, 999);
    assert!(!capital.archivable(total).unwrap());
    capital.enter(total / 100, total).unwrap();
    assert!(!capital.archivable(total).unwrap());
    // A 99.95% loss reaches the 0.1% rule at the padded opening price.
    capital.junior_reserve_shares /= 2_000;
    assert!(capital.archivable(total).unwrap());
}
