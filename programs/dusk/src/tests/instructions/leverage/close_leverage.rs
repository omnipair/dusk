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
    let payout = quote_delegated_close_payout(&mint, 3, 10_000, 10_000, 0, u64::MAX).unwrap();
    assert_eq!(payout.protocol_debit, 3);
    assert_eq!(payout.protocol_credit, 3);
    assert_eq!(payout.executor_debit, 0);
    assert_eq!(payout.owner_credit, 0);

    let payout = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0, u64::MAX).unwrap();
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

    // Ten percent rounds up separately on the immediate and parked legs.
    for (room, net) in [(0, 9), (5, 8), (10, 9)] {
        let payout = quote_delegated_close_payout(&mint, 10, 0, 0, 0, room).unwrap();
        assert_eq!(payout.owner_realized_credit, net);
        assert_eq!(payout.parked, 10 - room);
    }

    // 5% of a 10,000 basis is 500 net to the executor.
    let payout = quote_delegated_close_payout(&mint, 100_000, 10_000, 10_000, 0, u64::MAX).unwrap();
    assert!(payout.executor_credit >= 500, "executor received {}", payout.executor_credit);
    assert!(payout.executor_debit > 500);
    assert_eq!(
        payout.protocol_debit + payout.executor_debit + payout.owner_debit,
        100_000
    );
    // A residual that cannot fund the gross-up still settles, capped.
    let thin = quote_delegated_close_payout(&mint, payout.protocol_debit + 300, 10_000, 10_000, 0, u64::MAX).unwrap();
    assert_eq!(thin.executor_debit, 300);
    assert_eq!(thin.owner_debit, 0);
}

#[test]
fn a_close_pays_fees_then_the_owner_within_the_room_and_parks_the_rest() {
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
    // With room for everything the split is the full-room quote.
    let full = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0, u64::MAX).unwrap();
    let roomy = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0, 1_000).unwrap();
    assert_eq!(roomy, full);
    assert_eq!(full.parked, 0);
    assert_eq!(full.owner_realized_credit, full.owner_credit);

    // Room for the protocol fee and part of the incentive: the rest of the
    // incentive and the owner's share are parked for the owner.
    let short = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0, 300).unwrap();
    assert_eq!((short.protocol_debit, short.executor_debit, short.owner_debit), (10, 290, 0));
    assert_eq!(short.parked, 700);
    assert_eq!(short.owner_realized_credit, 700);
    assert_eq!(short.protocol_debit + short.executor_debit + short.owner_debit + short.parked, 1_000);

    // Room for both fees and part of the owner's share.
    let some = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0, 600).unwrap();
    assert_eq!((some.protocol_debit, some.executor_debit, some.owner_debit), (10, 500, 90));
    assert_eq!(some.parked, 400);
    assert_eq!(some.owner_realized_credit, 490);

    // No room (or a pause): nothing is paid, everything is parked.
    let none = quote_delegated_close_payout(&mint, 1_000, 10_000, 10_000, 0, 0).unwrap();
    assert_eq!((none.protocol_debit, none.executor_debit, none.owner_debit), (0, 0, 0));
    assert_eq!((none.protocol_credit, none.executor_credit, none.owner_credit), (0, 0, 0));
    assert_eq!(none.parked, 1_000);
    assert_eq!(none.owner_realized_credit, 1_000);
}

mod formal {
    include!("../../formal/payout.rs");
}
