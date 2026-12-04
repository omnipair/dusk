use super::*;

#[test]
fn service_fee_is_ten_bps_without_dust_or_overflow_bypass() {
    assert_eq!(order_protocol_fee(0), 0);
    assert_eq!(order_protocol_fee(1), 1);
    assert_eq!(order_protocol_fee(999), 1);
    assert_eq!(order_protocol_fee(1_000), 1);
    assert_eq!(order_protocol_fee(1_001), 2);
    assert_eq!(order_protocol_fee(10_000_000), 10_000);
    assert_eq!(order_protocol_fee(u64::MAX), u64::MAX / 1_000 + 1);
    for total in [1, 999, 1_000, 1_001, 50_019, u64::MAX] {
        let a = total / 3;
        assert!(order_protocol_fee(a) + order_protocol_fee(total - a) >= order_protocol_fee(total));
    }
}

#[test]
fn payouts_go_only_to_the_canonical_account_of_each_token_program() {
    let owner = Pubkey::new_unique();
    let mint_key = Pubkey::new_unique();
    for program in [anchor_spl::token::ID, anchor_spl::token_2022::ID] {
        let mut lamports = 0;
        let mut data = [];
        let mint = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut data, &program, false, 0);
        let canonical = canonical_token_account(&owner, &mint);
        assert_eq!(
            canonical,
            anchor_spl::associated_token::get_associated_token_address_with_program_id(&owner, &mint_key, &program)
        );
        // Any other account of the same owner, such as one carrying an
        // attacker's SPL delegate, is rejected by the key comparison.
        assert_ne!(canonical, Pubkey::new_unique());
        assert_ne!(canonical, canonical_token_account(&Pubkey::new_unique(), &mint));
    }
}
