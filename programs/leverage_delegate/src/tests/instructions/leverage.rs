use super::*;

use dusk::constants::NAD;

fn leverage_order() -> LeverageOrder {
    LeverageOrder {
        owner: Pubkey::new_unique(),
        market: Pubkey::new_unique(),
        position: Pubkey::new_unique(),
        open_curve_revision: 1,
        order_id: 1,
        kind: ORDER_KIND_TAKE_PROFIT,
        trigger_price_e18: dusk::constants::PRICE_SCALE,
        close_bps: BPS_DENOMINATOR,
        min_owner_payout: 1,
        staged_collateral_amount: 0,
        staged_remaining_collateral_amount: 0,
        staged_remaining_debt_shares: 0,
        staged_remaining_debt_principal: 0,
        staged_owner_token_account: Pubkey::default(),
        staged_owner_balance: 0,
        staged_fee_recipient: Pubkey::default(),
        staged_fee_balance: 0,
        staged_executor_token_account: Pubkey::default(),
        staged_executor_balance: 0,
        staged_output_mint: Pubkey::default(),
        staged_execution_value: 0,
        staged_output_amount: 0,
        staged_protocol_fee_debit: 0,
        staged_protocol_fee_credit: 0,
        staged_executor_credit: 0,
        bump: 255,
        grant_generation: 0,
    }
}

#[test]
fn regranted_delegation_rejects_orders_authorized_under_an_earlier_grant() {
    let mut order = leverage_order();
    order.grant_generation = 100;
    let mut delegation = dusk::state::LeverageDelegation {
        owner: order.owner,
        market: order.market,
        position: order.position,
        debt_asset: 0,
        delegated_program: crate::ID,
        approved_actions: 1,
        open_curve_revision: order.open_curve_revision,
        bump: 1,
        grant_generation: 100,
    };
    assert!(order.assert_current_grant(&delegation).is_ok());
    // The owner revokes and later re-grants the same program.
    delegation.grant_generation = 250;
    assert!(order.assert_current_grant(&delegation).is_err());
    // Only an owner update after the new grant re-authorizes the order.
    order.grant_generation = 250;
    assert!(order.assert_current_grant(&delegation).is_ok());
}

#[test]
fn recreated_position_requires_owner_to_reauthorize_order() {
    let mut order = leverage_order();
    let mut position = dusk::state::LeveragePosition {
        active_liquidation_session: Pubkey::default(),
        close_approval: Default::default(),
        owner: order.owner,
        market: order.market,
        namespace_authority: order.owner,
        position_id: Pubkey::new_unique(),
        referral_partner: Pubkey::default(),
        referral_interest_share_bps: 0,
        debt_asset: 0,
        collateral_amount: 1,
        parked_payout: 0,
        margin_terms: dusk::state::LeverageMarginTerms::at_entry(100).unwrap(),
        margin_amount: 1,
        open_notional: 1,
        margin_remainder_q64: 0,
        notional_remainder_q64: 0,
        debt_principal: 1,
        debt_shares: 1,
        multiplier_bps: 20_000,
        opened_at: 1,
        opened_slot: 1,
        open_curve_revision: order.open_curve_revision,
        grant_generation: 0,
        referral_debt_basis: Default::default(),
        bump: 1,
    };
    assert!(order.assert_position_generation(&position).is_ok());
    position.open_curve_revision += 1;
    assert!(order.assert_position_generation(&position).is_err());
    order.open_curve_revision = position.open_curve_revision;
    assert!(order.assert_position_generation(&position).is_ok());
}

fn stage_close_settlement_reference(
    order: &mut LeverageOrder,
    owner_token_account: Pubkey,
    output_mint: Pubkey,
    output_amount: u64,
) {
    order.staged_owner_token_account = owner_token_account;
    order.staged_output_mint = output_mint;
    order.staged_output_amount = output_amount;
    order.staged_execution_value = output_amount + 100;
}

fn require_staged_settlement_reference(
    order: &LeverageOrder,
    owner_token_account: Pubkey,
    output_mint: Pubkey,
    output_amount: u64,
) -> Result<()> {
    require_keys_eq!(
        order.staged_owner_token_account,
        owner_token_account,
        LeverageDelegateError::InvalidTokenAccount
    );
    require_keys_eq!(
        order.staged_output_mint,
        output_mint,
        LeverageDelegateError::InvalidTokenAccount
    );
    require!(
        order.staged_output_amount == output_amount,
        LeverageDelegateError::InvalidTokenAccount
    );
    Ok(())
}

fn trigger_met_reference(kind: u8, ema_price_e18: u128, trigger_price_e18: u128) -> Result<()> {
    match kind {
        ORDER_KIND_TAKE_PROFIT => require!(
            ema_price_e18 >= trigger_price_e18,
            LeverageDelegateError::TriggerNotMet
        ),
        ORDER_KIND_STOP_LOSS => require!(
            ema_price_e18 <= trigger_price_e18,
            LeverageDelegateError::TriggerNotMet
        ),
        _ => return err!(LeverageDelegateError::InvalidOrder),
    }
    Ok(())
}

#[test]
fn order_kind_validation_accepts_only_tp_or_sl() {
    assert!(validate_order_kind(ORDER_KIND_TAKE_PROFIT).is_ok());
    assert!(validate_order_kind(ORDER_KIND_STOP_LOSS).is_ok());
    assert!(validate_order_kind(0).is_err());
}

#[test]
fn reset_staged_settlement_clears_every_binding() {
    let mut order = leverage_order();
    order.min_owner_payout = 10_000;
    order.staged_collateral_amount = 50;
    order.staged_remaining_collateral_amount = 50;
    order.staged_remaining_debt_shares = 25;
    order.staged_remaining_debt_principal = 20;
    order.staged_owner_token_account = Pubkey::new_unique();
    order.staged_owner_balance = 100;
    order.staged_fee_recipient = Pubkey::new_unique();
    order.staged_fee_balance = 200;
    order.staged_executor_token_account = Pubkey::new_unique();
    order.staged_executor_balance = 300;
    order.staged_output_mint = Pubkey::new_unique();
    order.staged_output_amount = 123;
    order.staged_protocol_fee_debit = 4;
    order.staged_protocol_fee_credit = 3;
    order.staged_executor_credit = 2;
    reset_staged_settlement(&mut order);

    assert_eq!(order.min_owner_payout, 10_000);
    assert_eq!(order.staged_collateral_amount, 0);
    assert_eq!(order.staged_remaining_collateral_amount, 0);
    assert_eq!(order.staged_remaining_debt_shares, 0);
    assert_eq!(order.staged_remaining_debt_principal, 0);
    assert_eq!(order.staged_owner_token_account, Pubkey::default());
    assert_eq!(order.staged_owner_balance, 0);
    assert_eq!(order.staged_fee_recipient, Pubkey::default());
    assert_eq!(order.staged_fee_balance, 0);
    assert_eq!(order.staged_executor_token_account, Pubkey::default());
    assert_eq!(order.staged_executor_balance, 0);
    assert_eq!(order.staged_output_mint, Pubkey::default());
    assert_eq!(order.staged_output_amount, 0);
    assert_eq!(order.staged_protocol_fee_debit, 0);
    assert_eq!(order.staged_protocol_fee_credit, 0);
    assert_eq!(order.staged_executor_credit, 0);
    assert_eq!(order.staged_execution_value, 0);
}

#[test]
fn staged_settlement_defaults_reject_direct_after_close_cleanup() {
    let order = leverage_order();
    assert!(require_staged_settlement_reference(&order, Pubkey::new_unique(), Pubkey::new_unique(), 0).is_err());
}

#[test]
fn stage_close_settlement_binds_custody_mint_and_amount() {
    let mut order = leverage_order();
    let custody = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    stage_close_settlement_reference(&mut order, custody, mint, 123);

    assert!(require_staged_settlement_reference(&order, custody, mint, 123).is_ok());
}

#[test]
fn staged_settlement_rejects_wrong_custody_mint_or_amount() {
    let mut order = leverage_order();
    let custody = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    stage_close_settlement_reference(&mut order, custody, mint, 123);

    assert!(require_staged_settlement_reference(&order, Pubkey::new_unique(), mint, 123).is_err());
    assert!(require_staged_settlement_reference(&order, custody, Pubkey::new_unique(), 123).is_err());
    assert!(require_staged_settlement_reference(&order, custody, mint, 122).is_err());
}

#[test]
fn trigger_rules_match_take_profit_and_stop_loss_direction() {
    assert!(trigger_met_reference(ORDER_KIND_TAKE_PROFIT, 101, 100).is_ok());
    assert!(trigger_met_reference(ORDER_KIND_TAKE_PROFIT, 99, 100).is_err());
    assert!(trigger_met_reference(ORDER_KIND_STOP_LOSS, 99, 100).is_ok());
    assert!(trigger_met_reference(ORDER_KIND_STOP_LOSS, 101, 100).is_err());
    assert!(trigger_met_reference(0, 100, 100).is_err());
}


#[test]
fn delegated_close_uses_canonical_aggregate_cash_repayment() {
    use dusk::state::{Debt, MarketAsset};

    let index = (NAD as u128) * 103 / 100;
    let mut debt = Debt {
        base_borrow_index_nad: index,
        ..Debt::default()
    };
    let position_shares = debt.add_isolated_debt(MarketAsset::Base, 34).unwrap();
    debt.add_isolated_debt(MarketAsset::Base, 67).unwrap();

    let displayed_debt = Debt::shares_to_debt(position_shares, index).unwrap() as u64;
    let cash_repaid = debt
        .isolated_repayment_for_max(MarketAsset::Base, position_shares, u64::MAX)
        .unwrap()
        .cash_repaid;

    // Aggregate floor phases can make a full close cost one atom more than the
    // position's displayed debt. The callback must bind the amount Dusk will
    // actually accept, or its residual approval is one atom too high.
    assert_eq!(displayed_debt, 35);
    assert_eq!(cash_repaid, 36);
    assert_eq!(100_u64.checked_sub(displayed_debt), Some(65));
    assert_eq!(100_u64.checked_sub(cash_repaid), Some(64));
}

#[test]
fn approval_payload_binds_close_action_and_delegation() {
    let market = Pubkey::new_unique();
    let owner = Pubkey::new_unique();
    let position = Pubkey::new_unique();
    let delegation = Pubkey::new_unique();
    let recipient = Pubkey::new_unique();
    let mint = Pubkey::new_unique();
    let approval = LeverageDelegationApproval::new(
        LEVERAGE_DELEGATE_CLOSE,
        market,
        owner,
        position,
        delegation,
        dusk::state::MarketAsset::Base,
        recipient,
        mint,
        456,
        123,
    );
    let mut data = Vec::new();
    approval.serialize(&mut data).unwrap();
    let decoded = LeverageDelegationApproval::deserialize(&mut data.as_slice()).unwrap();

    assert_eq!(decoded.action, LEVERAGE_DELEGATE_CLOSE);
    assert_eq!(decoded.market, market);
    assert_eq!(decoded.owner, owner);
    assert_eq!(decoded.position, position);
    assert_eq!(decoded.delegation, delegation);
    assert_eq!(decoded.debt_asset, dusk::state::MarketAsset::Base.code());
    assert_eq!(decoded.recipient_token_account, recipient);
    assert_eq!(decoded.output_mint, mint);
    assert_eq!(decoded.collateral_amount, 456);
    assert_eq!(decoded.output_amount, 123);
}
