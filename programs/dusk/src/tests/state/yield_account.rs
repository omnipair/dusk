use super::*;
use crate::constants::YIELD_GROWTH_SCALE_Q64;

fn empty_yield_account() -> YieldAccount {
    YieldAccount {
        escrow_balance: 0,
        owner: Pubkey::default(),
        market: Pubkey::default(),
        lp_mint: Pubkey::default(),
        asset_mint: Pubkey::default(),
        token_kind: 0,
        recipient: Pubkey::default(),
        swap_fee_checkpoint_q64: 0,
        interest_checkpoint_q64: 0,
        accrued_swap_fee_amount: 0,
        accrued_interest_amount: 0,
        swap_fee_remainder_q64: 0,
        interest_remainder_q64: 0,
        bump: 0,
        harvest_authority: None,
    }
}

#[test]
fn split_checkpoint_interest_growth_telescopes_to_single_checkpoint() {
    let mut single_exit = empty_yield_account();
    single_exit.accrue(1, 0, YIELD_GROWTH_SCALE_Q64).unwrap();

    let mut split_exit = empty_yield_account();
    split_exit.accrue(1, 0, YIELD_GROWTH_SCALE_Q64 / 2).unwrap();
    split_exit.accrue(1, 0, YIELD_GROWTH_SCALE_Q64).unwrap();

    assert_eq!(split_exit.accrued_interest_amount, single_exit.accrued_interest_amount);
    assert_eq!(split_exit.interest_remainder_q64, single_exit.interest_remainder_q64);
    assert_eq!(split_exit.accrued_interest_amount, 1);
    assert_eq!(split_exit.interest_remainder_q64, 0);
}

#[test]
fn cash_limited_claim_keeps_the_unpaid_interest_claimable() {
    let mut account = empty_yield_account();
    account.accrue(10, 3 * YIELD_GROWTH_SCALE_Q64, 5 * YIELD_GROWTH_SCALE_Q64).unwrap();
    assert_eq!(account.accrued_swap_fee_amount, 30);
    assert_eq!(account.accrued_interest_amount, 50);
    account.clear_claimed(30, 20).unwrap();
    assert_eq!(account.accrued_swap_fee_amount, 0);
    assert_eq!(account.accrued_interest_amount, 30);
    assert!(account.clear_claimed(0, 31).is_err());
}

#[test]
fn junior_escrow_keeps_earning_interest() {
    let mut account = empty_yield_account();
    account.token_kind = YieldTokenKind::Junior.code();
    account.escrow_balance = 4;
    account.accrue(6, 0, 2 * YIELD_GROWTH_SCALE_Q64).unwrap();
    assert_eq!(account.accrued_interest_amount, 20);
}

#[test]
fn uncheckpointed_interest_above_u64_still_checkpoints() {
    // 1,000 receipts, each owed more than u64::MAX / 1,000 atoms: the holder's
    // claim exceeds u64::MAX while the Q64 index still fits u128.
    let mut account = empty_yield_account();
    let per_share = u128::from(u64::MAX / 1_000 + 1) * YIELD_GROWTH_SCALE_Q64;
    account.accrue(1_000, 0, per_share).unwrap();
    assert!(account.accrued_interest_amount > u128::from(u64::MAX));
    // Paying a u64 slice leaves the excess claimable.
    let total = account.accrued_interest_amount;
    account.clear_claimed(0, u64::MAX).unwrap();
    assert_eq!(account.accrued_interest_amount, total - u128::from(u64::MAX));
}

#[test]
fn a_room_limited_claim_keeps_the_unpaid_swap_fees_claimable() {
    let mut account = empty_yield_account();
    account.accrue(10, 3 * YIELD_GROWTH_SCALE_Q64, 0).unwrap();
    account.clear_claimed(12, 0).unwrap();
    assert_eq!(account.accrued_swap_fee_amount, 18);
    assert!(account.clear_claimed(19, 0).is_err());
}
