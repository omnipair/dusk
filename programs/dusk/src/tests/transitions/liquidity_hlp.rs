use super::*;
use crate::{
    constants::{NAD, PRICE_SCALE, YIELD_GROWTH_SCALE_Q64},
    state::YieldTokenKind,
};

#[test]
fn extreme_forward_price_does_not_block_inactive_hlp_checkpoint() {
    let mut market = Market::current_layout();
    market.base_side.asset_decimals = 0;
    market.quote_side.asset_decimals = 0;
    market.add_liquidity(1, NAD + 1).unwrap();
    let spot = market.current_concentrated_spot_price_e18().unwrap().unwrap();
    // A real price above 1e9 quote per base.
    assert!(spot > u128::from(NAD) * PRICE_SCALE);
    assert_eq!(market.base_hlp_vault.hlp_supply, 0);
    assert_eq!(market.quote_hlp_vault.hlp_supply, 0);

    market.checkpoint_hlp_vaults().unwrap();
}

#[test]
fn hlp_raw_principal_accepts_u64_max_and_rejects_the_next_atom() {
    let mut vault = HlpVault::default();
    vault.add_debt_principal(u64::MAX).unwrap();
    assert_eq!(vault.debt_principal, u64::MAX);
    assert!(vault.add_debt_principal(1).is_err());
    assert_eq!(vault.debt_principal, u64::MAX);
}

#[test]
fn hlp_vault_checkpoints_owned_srlp_revenue_into_hlp_indexes() {
    let mut vault = HlpVault {
        srlp_shares: 50,
        hlp_supply: 25,
        ..HlpVault::default()
    };
    let mut base_side = MarketSide::default();
    let quote_side = MarketSide::default();
    base_side.fees.swap_fee_growth_index_q64 = 2 * YIELD_GROWTH_SCALE_Q64;
    base_side.fees.interest_growth_index_q64 = 3 * YIELD_GROWTH_SCALE_Q64;

    vault.checkpoint_yield_from_srlp(&base_side, &quote_side).unwrap();

    // Swap fees pass through vault-held srLP; interest reaches hLP holders
    // directly at accrual, so the srLP interest index is not passed through.
    assert_eq!(vault.base_swap_fee_growth_index_q64, 4 * YIELD_GROWTH_SCALE_Q64);
    assert_eq!(vault.base_interest_growth_index_q64, 0);
    assert_eq!(
        vault.base_swap_fee_checkpoint_q64,
        base_side.fees.swap_fee_growth_index_q64
    );
}

/// Nemesis R4-AMM-01: fees earned in a slot wait for the vault's first
/// checkpoint in a later slot, and within a slot the vault's srLP earns only
/// for the lowest receipt supply its checkpoints saw.
#[test]
fn hlp_swap_fees_wait_a_slot_and_count_the_slots_lowest_supply() {
    let scale = YIELD_GROWTH_SCALE_Q64;
    let mut vault = HlpVault {
        srlp_shares: 1_000,
        hlp_supply: 1_000,
        ..HlpVault::default()
    };
    vault.checkpoint_yield_from_srlp_shares([0, 0], 1_000, 7).unwrap();
    assert_eq!((vault.fee_slot, vault.fee_slot_supply), (7, 1_000));

    // A fee earned in slot 7 waits.
    vault.checkpoint_yield_from_srlp_shares([scale, 0], 1_000, 7).unwrap();
    assert_eq!(vault.base_swap_fee_growth_index_q64, 0);
    assert_eq!(vault.unallocated_base_swap_fee_amount, 1_000);

    // A burn, then a larger mint, in the same slot.
    vault.hlp_supply = 400;
    vault.srlp_shares = 400;
    vault.checkpoint_yield_from_srlp_shares([scale, 0], 400, 7).unwrap();
    vault.hlp_supply = 1_600;
    vault.srlp_shares = 1_600;
    vault.checkpoint_yield_from_srlp_shares([scale, 0], 1_600, 7).unwrap();
    assert_eq!(vault.fee_slot_supply, 400);
    assert_eq!(vault.fee_srlp_shares(7).unwrap(), 400);
    assert_eq!(vault.fee_srlp_shares(8).unwrap(), 1_600);
    assert_eq!(vault.base_swap_fee_growth_index_q64, 0);

    // The first checkpoint of slot 8 pays the receipts held then.
    vault.checkpoint_yield_from_srlp_shares([scale, 0], 1_600, 8).unwrap();
    assert_eq!(vault.unallocated_base_swap_fee_amount, 0);
    assert_eq!(vault.base_swap_fee_growth_index_q64, 1_000 * scale / 1_600);
    assert_eq!((vault.fee_slot, vault.fee_slot_supply), (8, 1_600));
}

#[test]
fn split_hlp_checkpoints_preserve_both_swap_fee_remainders() {
    let mut split = HlpVault {
        srlp_shares: 1,
        hlp_supply: 1,
        ..HlpVault::default()
    };
    let mut base_side = MarketSide::default();
    let mut quote_side = MarketSide::default();
    base_side.fees.swap_fee_growth_index_q64 = YIELD_GROWTH_SCALE_Q64 / 2;
    base_side.fees.interest_growth_index_q64 = YIELD_GROWTH_SCALE_Q64 / 2;
    quote_side.fees.swap_fee_growth_index_q64 = YIELD_GROWTH_SCALE_Q64 / 2;
    quote_side.fees.interest_growth_index_q64 = YIELD_GROWTH_SCALE_Q64 / 2;
    split.checkpoint_yield_from_srlp(&base_side, &quote_side).unwrap();
    assert_eq!(split.base_swap_fee_remainder_q64, 1_u64 << 63);
    assert_eq!(split.quote_swap_fee_remainder_q64, 1_u64 << 63);

    base_side.fees.swap_fee_growth_index_q64 = YIELD_GROWTH_SCALE_Q64;
    base_side.fees.interest_growth_index_q64 = YIELD_GROWTH_SCALE_Q64;
    quote_side.fees.swap_fee_growth_index_q64 = YIELD_GROWTH_SCALE_Q64;
    quote_side.fees.interest_growth_index_q64 = YIELD_GROWTH_SCALE_Q64;
    split.checkpoint_yield_from_srlp(&base_side, &quote_side).unwrap();

    let mut combined = HlpVault {
        srlp_shares: 1,
        hlp_supply: 1,
        ..HlpVault::default()
    };
    combined.checkpoint_yield_from_srlp(&base_side, &quote_side).unwrap();
    assert_eq!(
        split.base_swap_fee_growth_index_q64,
        combined.base_swap_fee_growth_index_q64
    );
    assert_eq!(
        split.base_interest_growth_index_q64,
        combined.base_interest_growth_index_q64
    );
    assert_eq!(
        split.quote_swap_fee_growth_index_q64,
        combined.quote_swap_fee_growth_index_q64
    );
    assert_eq!(
        split.quote_interest_growth_index_q64,
        combined.quote_interest_growth_index_q64
    );
    assert_eq!(split.base_swap_fee_remainder_q64, 0);
    assert_eq!(split.quote_swap_fee_remainder_q64, 0);
}

#[test]
fn nested_hlp_distribution_does_not_reallocate_fractional_entitlement() {
    let mut unallocated = 0;
    let mut growth_index = 0;
    let mut distributor_carry = 0;

    credit_hlp_growth(3, &mut unallocated, &mut growth_index, &mut distributor_carry, 2).unwrap();
    assert_eq!(growth_index, 2 * YIELD_GROWTH_SCALE_Q64 / 3);
    assert_eq!(unallocated, 0);
    assert_eq!(distributor_carry, 2);

    credit_hlp_growth(3, &mut unallocated, &mut growth_index, &mut distributor_carry, 1).unwrap();
    assert_eq!(growth_index, YIELD_GROWTH_SCALE_Q64);
    assert_eq!(unallocated, 0);
    assert_eq!(distributor_carry, 0);

    let claims = (0..3)
        .map(|_| accrue_fee_liability_with_remainder(1, growth_index, 0, 0).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(claims.iter().map(|(amount, _)| *amount).sum::<u64>(), 3);
    assert!(claims.iter().all(|(_, remainder)| *remainder == 0));
}

#[test]
fn hlp_debt_clearance_tracks_realized_interest_separately() {
    let mut vault = HlpVault::default();
    vault.add_debt_shares(1_000).unwrap();
    vault.add_debt_principal(1_000).unwrap();

    let clearance = vault.clear_debt_repay(500, (NAD as u128) * 11 / 10).unwrap();

    assert_eq!(clearance.cash_repaid, 550);
    assert_eq!(clearance.interest_paid, 50);
    assert_eq!(clearance.principal_paid, 500);
    assert_eq!(clearance.debt_reduced, 550);
    assert_eq!(vault.debt_principal, 500);
}

#[test]
fn hlp_debt_clearance_reports_actual_debt_reduced_after_rounded_share_burn() {
    let mut vault = HlpVault::default();
    vault.add_debt_shares(100).unwrap();
    vault.add_debt_principal(100).unwrap();

    let clearance = vault.clear_debt_repay(2, (NAD as u128) * 3 / 2).unwrap();

    assert_eq!(clearance.shares_burned, 2);
    assert_eq!(clearance.cash_repaid, 3);
    assert_eq!(clearance.debt_reduced, 3);
    assert_eq!(clearance.remaining_debt, 147);
    assert_eq!(clearance.principal_paid, 2);
    assert_eq!(clearance.interest_paid, 1);
    assert_eq!(vault.debt_shares, 98);
    assert_eq!(vault.debt_principal, 98);
}

#[test]
fn debt_borrowed_and_repaid_at_the_same_index_creates_no_new_interest() {
    let borrow_index = (NAD as u128) * 11 / 10;
    let mut vault = HlpVault::default();
    // Existing debt has accrued ten atoms of interest.
    vault.add_debt_shares(100).unwrap();
    vault.add_debt_principal(100).unwrap();
    // Fifty new shares borrow 55 atoms at the current 1.1 index. Their
    // principal and debt are identical, so they contribute no interest.
    vault.add_debt_shares(50).unwrap();
    vault.add_debt_principal(55).unwrap();

    let clearance = vault.clear_debt_repay(150, borrow_index).unwrap();
    assert_eq!(clearance.cash_repaid, 165);
    assert_eq!(clearance.principal_paid, 155);
    assert_eq!(clearance.interest_paid, 10);
}

#[test]
fn final_hlp_exit_drains_both_asset_remainders_to_final_holder() {
    let owner = Pubkey::new_unique();
    let market_key = Pubkey::new_unique();
    let hlp_mint = Pubkey::new_unique();
    let base_mint = Pubkey::new_unique();
    let quote_mint = Pubkey::new_unique();
    let mut market = Market::current_layout();
    market.base_hlp_vault.unallocated_base_swap_fee_amount = 2;
    market.base_hlp_vault.unallocated_base_interest_amount = 3;
    market.base_hlp_vault.unallocated_quote_swap_fee_amount = 5;
    market.base_hlp_vault.unallocated_quote_interest_amount = 7;
    market.base_hlp_vault.base_swap_fee_remainder_q64 = 1_u64 << 63;
    market.base_hlp_vault.quote_swap_fee_remainder_q64 = 1_u64 << 63;
    // A distributor carry is always <2^64, hence strictly below one raw
    // atom. Swap fees add the srLP layer's half atom; interest is credited
    // to hLP holders directly, so only the holder and distributor carries
    // telescope to exactly one atom on final close.
    market.base_hlp_vault.base_swap_fee_growth_remainder_scaled = u64::MAX / 2;
    market.base_hlp_vault.base_interest_growth_remainder_scaled = u64::MAX;
    market.base_hlp_vault.quote_swap_fee_growth_remainder_scaled = u64::MAX / 2;
    market.base_hlp_vault.quote_interest_growth_remainder_scaled = u64::MAX;
    let mut base_account = YieldAccount {
        escrow_balance: 0,
        harvest_authority: None,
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
    };
    let mut quote_account = YieldAccount {
        escrow_balance: 0,
        harvest_authority: None,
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
    };
    base_account.initialize(owner, market_key, hlp_mint, base_mint, YieldTokenKind::Hlp, owner, 1);
    quote_account.initialize(owner, market_key, hlp_mint, quote_mint, YieldTokenKind::Hlp, owner, 2);
    base_account.swap_fee_remainder_q64 = 1;
    base_account.interest_remainder_q64 = 1;
    quote_account.swap_fee_remainder_q64 = 1;
    quote_account.interest_remainder_q64 = 1;

    market
        .drain_hlp_unallocated_yield(MarketAsset::Base, &mut base_account, &mut quote_account)
        .unwrap();

    assert_eq!(
        (
            base_account.accrued_swap_fee_amount,
            base_account.accrued_interest_amount
        ),
        (3, 4)
    );
    assert_eq!(
        (
            quote_account.accrued_swap_fee_amount,
            quote_account.accrued_interest_amount
        ),
        (6, 8)
    );
    assert_eq!(base_account.swap_fee_remainder_q64, 0);
    assert_eq!(base_account.interest_remainder_q64, 0);
    assert_eq!(quote_account.swap_fee_remainder_q64, 0);
    assert_eq!(quote_account.interest_remainder_q64, 0);
    assert_eq!(market.base_hlp_vault.unallocated_base_swap_fee_amount, 0);
    assert_eq!(market.base_hlp_vault.unallocated_base_interest_amount, 0);
    assert_eq!(market.base_hlp_vault.unallocated_quote_swap_fee_amount, 0);
    assert_eq!(market.base_hlp_vault.unallocated_quote_interest_amount, 0);
    assert_eq!(market.base_hlp_vault.base_swap_fee_remainder_q64, 0);
    assert_eq!(market.base_hlp_vault.quote_swap_fee_remainder_q64, 0);
    assert_eq!(market.base_hlp_vault.base_swap_fee_growth_remainder_scaled, 0);
    assert_eq!(market.base_hlp_vault.base_interest_growth_remainder_scaled, 0);
    assert_eq!(market.base_hlp_vault.quote_swap_fee_growth_remainder_scaled, 0);
    assert_eq!(market.base_hlp_vault.quote_interest_growth_remainder_scaled, 0);
}
