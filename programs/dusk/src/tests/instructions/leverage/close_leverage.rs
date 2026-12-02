use super::*;

#[test]
fn delegated_payout_caps_fees_at_thin_residual() {
    let mint_key = Pubkey::new_unique();
    let token_program = Token::id();
    let mut lamports = 0;
    let mut data = [];
    let mint = AccountInfo::new(
        &mint_key,
        false,
        false,
        &mut lamports,
        &mut data,
        &token_program,
        false,
        0,
    );
    let payout = quote_delegated_close_payout(&mint, 3, 10_000, 10_000, 0).unwrap();
    assert_eq!(payout.protocol_debit, 3);
    assert_eq!(payout.protocol_credit, 3);
    assert_eq!(payout.executor_debit, 0);
    assert_eq!(payout.owner_credit, 0);

    let payout = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0).unwrap();
    assert_eq!(payout.protocol_debit, 10);
    assert_eq!(payout.executor_debit, 500);
    assert_eq!(payout.owner_credit, 490);
    assert_eq!(
        payout.protocol_debit + payout.executor_debit + payout.owner_debit,
        1_000
    );
}

#[test]
fn delegated_executor_incentive_is_grossed_up_for_transfer_fees() {
    use anchor_lang::solana_program::program_option::COption;
    use spl_token_2022::{
        extension::{
            transfer_fee::{TransferFee, TransferFeeConfig},
            BaseStateWithExtensionsMut, ExtensionType, StateWithExtensionsMut,
        },
        state::Mint as SplToken2022Mint,
    };
    // A 10% transfer fee with no cap.
    let fee = TransferFee {
        epoch: 0_u64.into(),
        maximum_fee: u64::MAX.into(),
        transfer_fee_basis_points: 1_000_u16.into(),
    };
    let mint_len =
        ExtensionType::try_calculate_account_len::<SplToken2022Mint>(&[ExtensionType::TransferFeeConfig]).unwrap();
    let mut mint_data = vec![0_u8; mint_len];
    {
        let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack_uninitialized(&mut mint_data).unwrap();
        let config = mint.init_extension::<TransferFeeConfig>(true).unwrap();
        config.older_transfer_fee = fee;
        config.newer_transfer_fee = fee;
        mint.base = SplToken2022Mint {
            mint_authority: COption::None,
            supply: 0,
            decimals: 6,
            is_initialized: true,
            freeze_authority: COption::None,
        };
        mint.pack_base();
        mint.init_account_type().unwrap();
    }
    let mint_key = Pubkey::new_unique();
    let owner = spl_token_2022::ID;
    let mut lamports = 1;
    let mint = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut mint_data, &owner, false, 0);

    // 5% of a 10,000 basis is 500 net to the executor.
    let payout = quote_delegated_close_payout(&mint, 100_000, 10_000, 10_000, 0).unwrap();
    assert!(payout.executor_credit >= 500, "executor received {}", payout.executor_credit);
    assert!(payout.executor_debit > 500);
    assert_eq!(
        payout.protocol_debit + payout.executor_debit + payout.owner_debit,
        100_000
    );
    // A residual that cannot fund the gross-up still settles, capped.
    let thin = quote_delegated_close_payout(&mint, payout.protocol_debit + 300, 10_000, 10_000, 0).unwrap();
    assert_eq!(thin.executor_debit, 300);
    assert_eq!(thin.owner_debit, 0);
}
