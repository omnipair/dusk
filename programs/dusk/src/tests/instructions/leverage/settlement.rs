use super::*;
use anchor_lang::solana_program::program_option::COption;
use spl_token_2022::{
    extension::{
        transfer_fee::{TransferFee, TransferFeeConfig},
        BaseStateWithExtensionsMut, ExtensionType, StateWithExtensionsMut,
    },
    state::Mint as SplToken2022Mint,
};

fn delegated_callback_metas(
    accounts: &[AccountInfo<'_>],
    protected_accounts: &[Pubkey],
    writable_protected_accounts: &[Pubkey],
) -> Result<Vec<AccountMeta>> {
    for (index, account) in accounts.iter().enumerate() {
        for prior in accounts.iter().take(index) {
            require_keys_neq!(account.key(), prior.key(), ErrorCode::InvalidLeverageDelegation);
        }
    }
    Ok(accounts
        .iter()
        .map(|account| {
            let protected = protected_accounts.contains(account.key);
            AccountMeta {
                pubkey: account.key(),
                is_signer: false,
                is_writable: account.is_writable
                    && (!protected || writable_protected_accounts.contains(account.key)),
            }
        })
        .collect())
}

#[test]
fn delegated_callback_does_not_forward_outer_signers() {
    let key = Pubkey::new_unique();
    let owner = Pubkey::new_unique();
    let mut lamports = 0;
    let mut data = [];
    let signed_writable = AccountInfo::new(&key, true, true, &mut lamports, &mut data, &owner, false, 0);

    let unprotected = delegated_callback_metas(&[signed_writable.clone()], &[], &[]).unwrap();
    assert!(!unprotected[0].is_signer);
    assert!(unprotected[0].is_writable);

    let protected = delegated_callback_metas(&[signed_writable.clone()], &[key], &[]).unwrap();
    assert!(!protected[0].is_signer);
    assert!(!protected[0].is_writable);

    let rent_recipient = delegated_callback_metas(&[signed_writable], &[key], &[key]).unwrap();
    assert!(!rent_recipient[0].is_signer);
    assert!(rent_recipient[0].is_writable);
}

#[test]
fn leverage_market_pda_runtime_guard_matches_canonical_market_seeds() {
    let mut market = Market::current_layout();
    market.base_side.asset_mint = Pubkey::new_unique();
    market.quote_side.asset_mint = Pubkey::new_unique();
    market.params_hash = [7; 32];
    let (market_key, bump) = Pubkey::find_program_address(
        &[
            MARKET_V2_SEED_PREFIX,
            market.base_side.asset_mint.as_ref(),
            market.quote_side.asset_mint.as_ref(),
            market.params_hash.as_ref(),
        ],
        &crate::ID,
    );
    market.bump = bump;

    validate_leverage_market_pda(&market, market_key).unwrap();
    assert!(validate_leverage_market_pda(&market, Pubkey::new_unique()).is_err());
}

#[test]
fn leverage_futarchy_pda_runtime_guard_matches_canonical_authority_seed() {
    let (futarchy_authority_key, bump) = Pubkey::find_program_address(&[FUTARCHY_AUTHORITY_SEED_PREFIX], &crate::ID);

    validate_leverage_futarchy_pda(bump, futarchy_authority_key).unwrap();
    assert!(validate_leverage_futarchy_pda(bump, Pubkey::new_unique()).is_err());
}

#[test]
fn leverage_public_paths_validate_runtime_control_pdas_before_mutation() {
    let open = include_str!("../../../instructions/leverage/open_leverage.rs");
    let close = include_str!("../../../instructions/leverage/close_leverage.rs");
    let decrease = include_str!("../../../instructions/leverage/decrease_leverage.rs");
    let lib = include_str!("../../../lib.rs");
    let boxed_runtime_guard = "validate_leverage_market_pda(&self.market, self.market.key())?;";
    let futarchy_guard =
        "validate_leverage_futarchy_pda(self.futarchy_authority.bump, self.futarchy_authority.key())?;";
    let boxed_account = "#[account(mut)]\n    pub market: Box<Account<'info, Market>>";

    for (source, validator, handler) in [
        (open, "pub fn validate_at", "pub fn handle_open"),
    ] {
        assert!(source.contains(boxed_account));
        let validator_start = source.find(validator).unwrap();
        let guard = source.find(boxed_runtime_guard).unwrap();
        let futarchy_guard = source.find(futarchy_guard).unwrap();
        let handler_start = source.find(handler).unwrap();
        assert!(validator_start < guard && guard < handler_start);
        assert!(validator_start < futarchy_guard && futarchy_guard < handler_start);
    }

    assert!(decrease.contains(boxed_account));
    let validator_start = decrease.find("pub fn validate_at").unwrap();
    let guard = decrease.find(boxed_runtime_guard).unwrap();
    let futarchy = decrease.find(futarchy_guard).unwrap();
    let handler_start = decrease.find("pub fn handle_decrease").unwrap();
    assert!(validator_start < guard && guard < handler_start);
    assert!(validator_start < futarchy && futarchy < handler_start);

    assert!(close.contains(boxed_account));
    assert_eq!(close.matches("self.validate_common").count(), 2);
    let common_start = close.find("fn validate_common").unwrap();
    let guard = close.find(boxed_runtime_guard).unwrap();
    let futarchy_guard = close.find(futarchy_guard).unwrap();
    let owner_validation = close.find("pub fn validate_at").unwrap();
    let delegated_validation = close.find("pub fn validate_delegated_at").unwrap();
    let handler_start = close.find("pub fn handle_close").unwrap();
    assert!(common_start < guard);
    assert!(common_start < futarchy_guard);
    assert!(guard < owner_validation && owner_validation < handler_start);
    assert!(futarchy_guard < owner_validation && owner_validation < handler_start);
    assert!(guard < delegated_validation && delegated_validation < handler_start);
    assert!(futarchy_guard < delegated_validation && delegated_validation < handler_start);

    for (entrypoint, validation, handler) in [
        (
            "pub fn open_leverage<'info>",
            "ctx.accounts.validate_at",
            "OpenLeverage::handle_open",
        ),
        (
            "pub fn close_leverage<'info>",
            "ctx.accounts.validate_at",
            "CloseLeverage::handle_close",
        ),
        (
            "pub fn delegated_close_leverage<'info>",
            "ctx.accounts.validate_delegated_at",
            "CloseLeverage::handle_delegated_close",
        ),
        (
            "pub fn decrease_leverage<'info>",
            "ctx.accounts.validate_at",
            "DecreaseLeverage::handle_decrease",
        ),
    ] {
        let entrypoint_start = lib.find(entrypoint).unwrap();
        let body = &lib[entrypoint_start..];
        let validation = body.find(validation).unwrap();
        let handler = body.find(handler).unwrap();
        assert!(validation < handler);
    }
}

#[test]
fn approved_for_requires_action_bit() {
    let approved_for = |approved_actions: u32, action: u32| -> Result<()> {
        require!(
            approved_actions & action == action,
            ErrorCode::InvalidLeverageDelegation
        );
        Ok(())
    };
    assert!(approved_for(LEVERAGE_DELEGATE_CLOSE, LEVERAGE_DELEGATE_CLOSE).is_ok());
    assert!(approved_for(LEVERAGE_DELEGATE_CLOSE, LEVERAGE_DELEGATE_INCREASE).is_err());
}

#[test]
fn delegation_approval_binds_close_context() {
    let program = Pubkey::new_unique();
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
        MarketAsset::Base,
        recipient,
        mint,
        456,
        123,
    );
    let mut data = Vec::new();
    approval.serialize(&mut data).unwrap();

    assert!(validate_delegation_approval(
        program,
        &data,
        program,
        LEVERAGE_DELEGATE_CLOSE,
        market,
        owner,
        position,
        delegation,
        MarketAsset::Base,
        recipient,
        mint,
        456,
        123,
    )
    .is_ok());
    assert!(validate_delegation_approval(
        program,
        &data,
        program,
        LEVERAGE_DELEGATE_CLOSE,
        market,
        owner,
        position,
        delegation,
        MarketAsset::Base,
        recipient,
        mint,
        455,
        123,
    )
    .is_err());
    assert!(validate_delegation_approval(
        program,
        &data,
        program,
        LEVERAGE_DELEGATE_CLOSE_SETTLED,
        market,
        owner,
        position,
        delegation,
        MarketAsset::Base,
        recipient,
        mint,
        456,
        123,
    )
    .is_err());
}

#[test]
fn token_2022_claimable_credit_is_split_proportionally() {
    let quote = LeverageSwapQuote {
        fee_credit: 100,
        fee_breakdown: crate::transitions::SwapFeeBreakdown {
            base_fee_debit: 60,
            distributed_surcharge_debit: 40,
            claimable_fee_debit: 100,
            ..crate::transitions::SwapFeeBreakdown::default()
        },
        ..LeverageSwapQuote::default()
    };

    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, 97).unwrap();

    assert_eq!(credit.base, 58);
    assert_eq!(credit.distributed_surcharge, 39);
}

#[test]
fn retained_surcharge_never_enters_claimable_fee_credit() {
    let quote = LeverageSwapQuote {
        fee_credit: 30,
        fee_breakdown: crate::transitions::SwapFeeBreakdown {
            base_fee_debit: 30,
            dynamic_surcharge_debit: 70,
            retained_surcharge: 70,
            distributed_surcharge_debit: 0,
            claimable_fee_debit: 30,
            ..crate::transitions::SwapFeeBreakdown::default()
        },
        ..LeverageSwapQuote::default()
    };

    let credit = LeverageSwapFeeCredit::from_total_actual_credit(&quote, 29).unwrap();

    assert_eq!(credit.base, 29);
    assert_eq!(credit.distributed_surcharge, 0);
}

#[test]
fn leverage_collateral_fee_uses_the_effective_mint_schedule() {
    let fixed_fee = TransferFee {
        epoch: 0_u64.into(),
        maximum_fee: u64::MAX.into(),
        transfer_fee_basis_points: 1_000_u16.into(),
    };
    let pending_fee = TransferFee {
        epoch: 3_u64.into(),
        transfer_fee_basis_points: 2_000_u16.into(),
        ..fixed_fee
    };
    let mint_len =
        ExtensionType::try_calculate_account_len::<SplToken2022Mint>(&[ExtensionType::TransferFeeConfig]).unwrap();
    for (authority, newer_fee) in [
        (None, fixed_fee),
        (Some(Pubkey::new_unique()), fixed_fee),
        (None, pending_fee),
    ] {
        let mut mint_data = vec![0_u8; mint_len];
        {
            let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack_uninitialized(&mut mint_data).unwrap();
            let config = mint.init_extension::<TransferFeeConfig>(true).unwrap();
            config.transfer_fee_config_authority = authority.try_into().unwrap();
            config.older_transfer_fee = fixed_fee;
            config.newer_transfer_fee = newer_fee;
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
        let mint_info = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut mint_data, &owner, false, 0);
        let mint = InterfaceAccount::<Mint>::try_from(&mint_info).unwrap();
        assert_eq!(leverage_collateral_fee(&mint, 0).unwrap().unwind_credit(900).unwrap(), 810);
        assert_eq!(
            leverage_collateral_fee(&mint, 3).unwrap().unwind_credit(900).unwrap(),
            if newer_fee == pending_fee { 720 } else { 810 }
        );
        // Admission sees the scheduled fee during its notice window; exits and
        // liquidation keep the effective fee until the change applies.
        let admission = leverage_collateral_admission_fee(&mint, 0).unwrap();
        assert_eq!(ramp_fallback_haircut(&mint, admission.haircut_bps()).unwrap(), if authority.is_some() { 10_000 } else { admission.haircut_bps() });
        assert_eq!(
            admission.unwind_credit(900).unwrap(),
            if newer_fee == pending_fee { 720 } else { 810 }
        );
        assert_eq!(admission.haircut_bps(), if newer_fee == pending_fee { 2_000 } else { 1_000 });
        assert_eq!(
            leverage_collateral_liquidation_fee(&mint, 1).unwrap().unwind_credit(900).unwrap(),
            810,
        );
        assert_eq!(
            leverage_collateral_liquidation_fee(&mint, 2).unwrap().unwind_credit(900).unwrap(),
            if newer_fee == pending_fee { 720 } else { 810 },
        );
        assert_eq!(
            leverage_collateral_admission_fee(&mint, 3).unwrap().unwind_credit(900).unwrap(),
            if newer_fee == pending_fee { 720 } else { 810 }
        );
    }
    let stored_collateral = fixed_fee.calculate_post_fee_amount(1_000).unwrap();
    let actual_unwind_credit = fixed_fee.calculate_post_fee_amount(stored_collateral).unwrap();
    assert_eq!(stored_collateral, 900);
    assert_eq!(actual_unwind_credit, 810);
}

#[test]
fn token_2022_collateral_without_transfer_fee_extension_remains_supported() {
    let mint_len = ExtensionType::try_calculate_account_len::<SplToken2022Mint>(&[]).unwrap();
    let mut mint_data = vec![0_u8; mint_len];
    {
        let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack_uninitialized(&mut mint_data).unwrap();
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
    let mint_info = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut mint_data, &owner, false, 0);
    let mint = InterfaceAccount::<Mint>::try_from(&mint_info).unwrap();

    assert_eq!(leverage_collateral_fee(&mint, 0).unwrap().unwind_credit(900).unwrap(), 900);
}
