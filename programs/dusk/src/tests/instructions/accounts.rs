use super::*;
use anchor_lang::solana_program::{program_option::COption, program_pack::Pack};
use spl_token_2022::{
    extension::{
        confidential_transfer::ConfidentialTransferMint, default_account_state::DefaultAccountState, group_member_pointer::GroupMemberPointer,
        group_pointer::GroupPointer, interest_bearing_mint::InterestBearingConfig,
        mint_close_authority::MintCloseAuthority, non_transferable::NonTransferable, pausable::PausableConfig,
        permanent_delegate::PermanentDelegate, scaled_ui_amount::ScaledUiAmountConfig, transfer_fee::TransferFeeConfig,
        transfer_hook::TransferHook, BaseStateWithExtensionsMut, ExtensionType, StateWithExtensionsMut,
    },
    state::Mint as SplToken2022Mint,
};

use spl_token_group_interface::state::{TokenGroup, TokenGroupMember};

fn extended_asset_mint_data(extensions: &[ExtensionType], authority: Pubkey) -> Vec<u8> {
    let mint_len = ExtensionType::try_calculate_account_len::<SplToken2022Mint>(extensions).unwrap();
    let mut data = vec![0_u8; mint_len];
    let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack_uninitialized(&mut data).unwrap();
    macro_rules! init {
        ($type:ty) => {
            mint.init_extension::<$type>(true).unwrap()
        };
    }
    for extension in extensions {
        match extension {
            ExtensionType::GroupPointer => {
                init!(GroupPointer);
            }
            ExtensionType::TokenGroup => {
                init!(TokenGroup);
            }
            ExtensionType::GroupMemberPointer => {
                init!(GroupMemberPointer);
            }
            ExtensionType::TokenGroupMember => {
                init!(TokenGroupMember);
            }
            ExtensionType::InterestBearingConfig => {
                init!(InterestBearingConfig);
            }
            ExtensionType::ScaledUiAmount => {
                let config = init!(ScaledUiAmountConfig);
                config.multiplier = 2.0.into();
                config.new_multiplier = 2.0.into();
            }
            ExtensionType::TransferHook => {
                init!(TransferHook).program_id = Some(crate::ID).try_into().unwrap();
            }
            ExtensionType::TransferFeeConfig => {
                init!(TransferFeeConfig);
            }
            ExtensionType::ConfidentialTransferMint => {
                init!(ConfidentialTransferMint);
            }
            ExtensionType::PermanentDelegate => {
                init!(PermanentDelegate);
            }
            ExtensionType::Pausable => {
                init!(PausableConfig);
            }
            ExtensionType::DefaultAccountState => {
                init!(DefaultAccountState);
            }
            ExtensionType::MintCloseAuthority => {
                init!(MintCloseAuthority);
            }
            ExtensionType::NonTransferable => {
                init!(NonTransferable);
            }
            _ => panic!("unsupported test fixture extension: {extension:?}"),
        }
    }
    mint.base = SplToken2022Mint {
        mint_authority: COption::Some(authority),
        supply: 0,
        decimals: 6,
        is_initialized: true,
        freeze_authority: COption::None,
    };
    mint.pack_base();
    mint.init_account_type().unwrap();
    data
}

#[test]
fn group_and_ui_extensions_are_assets_but_not_lp_receipts() {
    let market = Pubkey::new_unique();
    for extension in [
        ExtensionType::GroupPointer,
        ExtensionType::TokenGroup,
        ExtensionType::GroupMemberPointer,
        ExtensionType::TokenGroupMember,
        ExtensionType::InterestBearingConfig,
        ExtensionType::ScaledUiAmount,
    ] {
        for with_fee in [false, true] {
            // Put the new TLV first: older parsers can miss fees after it.
            let mut extensions = vec![extension];
            if with_fee {
                extensions.push(ExtensionType::TransferFeeConfig);
            }
            let mut data = extended_asset_mint_data(&extensions, market);
            let key = Pubkey::new_unique();
            let owner = spl_token_2022::ID;
            let mut lamports = 1;
            let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
            let mint = InterfaceAccount::<Mint>::try_from(&info).unwrap();
            require_supported_asset_mint(&mint).unwrap();
            // A zero-fee configuration is still excluded from fee-free paths.
            assert_eq!(crate::token::is_fee_free_mint(&mint).unwrap(), !with_fee);
            assert_eq!(
                validate_lp_mint(&mint, market, 6).unwrap_err(),
                error!(ErrorCode::InvalidLpMintKey)
            );
        }
    }
}

#[test]
fn nontransferable_assets_and_active_asset_hooks_remain_rejected() {
    for extension in [
        ExtensionType::NonTransferable,
        ExtensionType::TransferHook,
    ] {
        let mut data = extended_asset_mint_data(&[ExtensionType::ScaledUiAmount, extension], Pubkey::new_unique());
        let key = Pubkey::new_unique();
        let owner = spl_token_2022::ID;
        let mut lamports = 1;
        let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
        let mint = InterfaceAccount::<Mint>::try_from(&info).unwrap();
        assert_eq!(
            require_supported_asset_mint(&mint).unwrap_err(),
            error!(ErrorCode::InvalidTokenProgram)
        );
        assert!(!crate::token::is_fee_free_mint(&mint).unwrap());
    }
}

#[test]
fn transfer_fees_after_scaled_ui_tlv_are_not_overlooked() {
    let mut data = extended_asset_mint_data(
        &[ExtensionType::ScaledUiAmount, ExtensionType::TransferFeeConfig],
        Pubkey::new_unique(),
    );
    {
        let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack(&mut data).unwrap();
        let fee = mint.get_extension_mut::<TransferFeeConfig>().unwrap();
        fee.older_transfer_fee.transfer_fee_basis_points = 100.into();
        fee.older_transfer_fee.maximum_fee = 1_000.into();
        fee.newer_transfer_fee = fee.older_transfer_fee;
    }
    let key = Pubkey::new_unique();
    let owner = spl_token_2022::ID;
    let mut lamports = 1;
    let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
    assert_eq!(crate::token::get_transfer_fee_for_epoch(&info, 10_000, 0).unwrap(), 100);
    assert_eq!(
        crate::token::get_transfer_inverse_fee_for_epoch(&info, 9_900, 0).unwrap(),
        100
    );
}

#[test]
fn live_market_assets_accept_high_decimal_mints() {
    for decimals in [0, 9, 10, 12, 18, 255] {
        let mint_key = Pubkey::new_unique();
        let mint_owner = spl_token::ID;
        let mut lamports = 1;
        let mut mint_data = vec![0_u8; SplToken2022Mint::LEN];
        SplToken2022Mint {
            mint_authority: COption::Some(Pubkey::new_unique()),
            supply: 0,
            decimals,
            is_initialized: true,
            freeze_authority: COption::None,
        }
        .pack_into_slice(&mut mint_data);
        let mint_info = AccountInfo::new(
            &mint_key,
            false,
            false,
            &mut lamports,
            &mut mint_data,
            &mint_owner,
            false,
            0,
        );
        let mint = InterfaceAccount::<Mint>::try_from(&mint_info).unwrap();
        require_supported_asset_mint(&mint).unwrap();
    }
}

#[test]
fn freezable_asset_mints_are_supported_under_both_token_programs() {
    let freeze_authority = Pubkey::new_unique();
    for mint_owner in [spl_token::ID, spl_token_2022::ID] {
        let mut mint_data = if mint_owner == spl_token::ID {
            let mut data = vec![0_u8; SplToken2022Mint::LEN];
            SplToken2022Mint {
                mint_authority: COption::Some(Pubkey::new_unique()),
                supply: 0,
                decimals: 6,
                is_initialized: true,
                freeze_authority: COption::Some(freeze_authority),
            }
            .pack_into_slice(&mut data);
            data
        } else {
            // Supported transfer fees are independent of freeze authority.
            let mut data = extended_asset_mint_data(
                &[ExtensionType::TransferFeeConfig],
                Pubkey::new_unique(),
            );
            let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack(&mut data).unwrap();
            mint.base.freeze_authority = COption::Some(freeze_authority);
            mint.pack_base();
            data
        };
        let mint_key = Pubkey::new_unique();
        let mut lamports = 1;
        let mint_info = AccountInfo::new(
            &mint_key,
            false,
            false,
            &mut lamports,
            &mut mint_data,
            &mint_owner,
            false,
            0,
        );
        let mint = InterfaceAccount::<Mint>::try_from(&mint_info).unwrap();
        require_supported_asset_mint(&mint).unwrap();
    }
}

/// NM-205 / GDL-02: wallets read a receipt's own Token-2022 metadata first.
/// Its pointer and update authorities must be unset or the market, and the
/// pointer may name only the mint itself. The official mint carries only the
/// transfer hook.
#[test]
fn lp_mint_metadata_cannot_stay_under_an_outside_authority() {
    use spl_token_2022::extension::metadata_pointer::MetadataPointer;
    use spl_token_metadata_interface::state::TokenMetadata;

    let market = Pubkey::new_unique();
    let mint_key = Pubkey::new_unique();
    let outsider = Some(Pubkey::new_unique());
    let lp_mint_data = |pointer: Option<(Option<Pubkey>, Option<Pubkey>)>, update_authority: Option<Option<Pubkey>>| {
        let mut extensions = vec![ExtensionType::TransferHook];
        extensions.extend(pointer.map(|_| ExtensionType::MetadataPointer));
        let metadata = update_authority.map(|authority| TokenMetadata {
            update_authority: authority.try_into().unwrap(),
            mint: mint_key,
            name: "Dusk hLP".into(),
            symbol: "hLP".into(),
            uri: "https://example.invalid/hlp.json".into(),
            ..TokenMetadata::default()
        });
        let metadata_len = metadata.as_ref().map_or(0, |metadata| metadata.tlv_size_of().unwrap());
        let mint_len =
            ExtensionType::try_calculate_account_len::<SplToken2022Mint>(&extensions).unwrap() + metadata_len;
        let mut data = vec![0_u8; mint_len];
        let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack_uninitialized(&mut data).unwrap();
        mint.init_extension::<TransferHook>(true).unwrap().program_id = Some(crate::ID).try_into().unwrap();
        if let Some((authority, address)) = pointer {
            let extension = mint.init_extension::<MetadataPointer>(true).unwrap();
            extension.authority = authority.try_into().unwrap();
            extension.metadata_address = address.try_into().unwrap();
        }
        mint.base = SplToken2022Mint {
            mint_authority: COption::Some(market),
            supply: 0,
            decimals: 6,
            is_initialized: true,
            freeze_authority: COption::None,
        };
        mint.pack_base();
        mint.init_account_type().unwrap();
        if let Some(metadata) = metadata {
            mint.init_variable_len_extension(&metadata, false).unwrap();
        }
        data
    };
    for (pointer, update_authority, accepted) in [
        // The official mint: transfer hook only.
        (None, None, true),
        (Some((None, None)), None, true),
        (Some((Some(market), Some(mint_key))), Some(None), true),
        (Some((None, Some(mint_key))), Some(Some(market)), true),
        // A foreign pointer authority, a foreign metadata address, and a
        // foreign update authority, with and without a pointer.
        (Some((outsider, Some(mint_key))), Some(None), false),
        (Some((None, outsider)), None, false),
        (Some((None, Some(mint_key))), Some(outsider), false),
        (None, Some(outsider), false),
    ] {
        let mut data = lp_mint_data(pointer, update_authority);
        let owner = spl_token_2022::ID;
        let mut lamports = 1;
        let info = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut data, &owner, false, 0);
        let mint = InterfaceAccount::<Mint>::try_from(&info).unwrap();
        let result = validate_lp_mint(&mint, market, 6);
        if accepted {
            result.unwrap_or_else(|error| panic!("{pointer:?} {update_authority:?}: {error:?}"));
        } else {
            assert_eq!(
                result.unwrap_err(),
                error!(ErrorCode::InvalidLpMintKey),
                "{pointer:?} {update_authority:?}"
            );
        }
    }
}

#[test]
fn lp_mint_requires_an_immutable_dusk_transfer_hook() {
    let market = Pubkey::new_unique();
    for (hook_authority, freeze_authority, expected_error) in [
        (Some(Pubkey::new_unique()), None, Some(ErrorCode::InvalidLpMintKey)),
        (None, None, None),
        (None, Some(Pubkey::new_unique()), Some(ErrorCode::FrozenLpMint)),
    ] {
        let mint_len =
            ExtensionType::try_calculate_account_len::<SplToken2022Mint>(&[ExtensionType::TransferHook]).unwrap();
        let mut mint_data = vec![0_u8; mint_len];
        {
            let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack_uninitialized(&mut mint_data).unwrap();
            let hook = mint.init_extension::<TransferHook>(true).unwrap();
            hook.authority = hook_authority.try_into().unwrap();
            hook.program_id = Some(crate::ID).try_into().unwrap();
            mint.base = SplToken2022Mint {
                mint_authority: COption::Some(market),
                supply: 0,
                decimals: 6,
                is_initialized: true,
                freeze_authority: freeze_authority.into(),
            };
            mint.pack_base();
            mint.init_account_type().unwrap();
        }

        let mint_key = Pubkey::new_unique();
        let owner = spl_token_2022::ID;
        let mut lamports = 1;
        let mint_info = AccountInfo::new(&mint_key, false, false, &mut lamports, &mut mint_data, &owner, false, 0);
        let mint = InterfaceAccount::<Mint>::try_from(&mint_info).unwrap();
        let result = validate_lp_mint(&mint, market, 6);
        if let Some(expected_error) = expected_error {
            assert_eq!(result.unwrap_err(), error!(expected_error));
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn reserve_custody_covers_cash_fees_and_hlp_backing_without_rejecting_donations() {
    let mut side = MarketSide::default();
    side.reserves.cash_reserve = 100;
    side.reserves.base_hlp_backing_inventory = 7;
    side.reserves.quote_hlp_backing_inventory = 3;
    side.fees.swap_fee_custody_balance = 20;

    require_reserve_custody(130, &side).unwrap();
    require_reserve_custody(131, &side).unwrap();
    assert_eq!(
        require_reserve_custody(129, &side).unwrap_err(),
        error!(ErrorCode::UnbackedFeeLiability)
    );

    side.reserves.cash_reserve = u64::MAX;
    assert_eq!(
        require_reserve_custody(u64::MAX, &side).unwrap_err(),
        error!(ErrorCode::MarketMathOverflow)
    );
}

#[test]
fn hlp_prefix_is_three_accounts_and_callbacks_follow_it() {
    let mut market = Market::current_layout();
    market.base_hlp_vault.hlp_supply = 1;
    market.srlp_mint = Pubkey::new_unique();
    market.base_hlp_vault.srlp_vault = Pubkey::new_unique();
    market.quote_hlp_vault.srlp_vault = Pubkey::new_unique();
    let info = |key| AccountInfo::new(Box::leak(Box::new(key)), false, true,
        Box::leak(Box::new(1)), Box::leak(Vec::new().into_boxed_slice()),
        Box::leak(Box::new(Token2022::id())), false, 0);
    let prefix = [market.srlp_mint, market.base_hlp_vault.srlp_vault,
        market.quote_hlp_vault.srlp_vault].map(info);
    let callback = info(Pubkey::new_unique());
    let mut accounts = prefix.to_vec();
    accounts.push(callback.clone());
    let layout = HlpSwapAccountLayout::try_from((&market, accounts.as_slice())).unwrap();
    assert_eq!(layout.prefix_len, 3);
    assert_eq!(layout.hook_accounts(&accounts)[0].key(), callback.key());
}


#[test]
fn usdv_public_balance_extensions_are_supported_without_enabling_hook_programs() {
    let extensions = [ExtensionType::PermanentDelegate, ExtensionType::Pausable,
        ExtensionType::DefaultAccountState, ExtensionType::MintCloseAuthority];
    let authority = Pubkey::new_unique();
    let mut data = extended_asset_mint_data(&extensions, authority);
    {
        let mut state = StateWithExtensionsMut::<SplToken2022Mint>::unpack(&mut data).unwrap();
        state.get_extension_mut::<DefaultAccountState>().unwrap().state = 1;
    }
    let key = Pubkey::new_unique(); let owner = spl_token_2022::ID; let mut lamports = 1;
    let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
    let mint = InterfaceAccount::<Mint>::try_from(&info).unwrap();
    require_supported_asset_mint(&mint).unwrap();
    assert!(crate::token::is_fee_free_mint(&mint).unwrap());
    assert!(validate_lp_mint(&mint, authority, 6).is_err());
}

#[test]
fn unset_asset_hooks_remain_supported_until_the_issuer_sets_a_program() {
    let authority = Pubkey::new_unique();
    let mut data = extended_asset_mint_data(&[ExtensionType::TransferHook], authority);
    {
        let mut state = StateWithExtensionsMut::<SplToken2022Mint>::unpack(&mut data).unwrap();
        state.get_extension_mut::<TransferHook>().unwrap().program_id = None.try_into().unwrap();
    }
    let key = Pubkey::new_unique(); let owner = spl_token_2022::ID; let mut lamports = 1;
    let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
    let mint = InterfaceAccount::<Mint>::try_from(&info).unwrap();
    require_supported_asset_mint(&mint).unwrap();
    assert!(crate::token::is_fee_free_mint(&mint).unwrap());
}


#[test]
fn asset_transfer_helper_structurally_rejects_external_hooks() {
    let mut data = extended_asset_mint_data(&[ExtensionType::TransferHook], Pubkey::new_unique());
    {
        let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack(&mut data).unwrap();
        mint.get_extension_mut::<TransferHook>().unwrap().program_id = Some(Pubkey::new_unique()).try_into().unwrap();
    }
    let key = Pubkey::new_unique(); let owner = spl_token_2022::ID; let mut lamports = 1;
    let mint = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
    let program_key = spl_token_2022::ID; let program_owner = Pubkey::new_unique();
    let mut program_lamports = 1; let mut program_data = [];
    let program = AccountInfo::new(&program_key, false, false, &mut program_lamports, &mut program_data, &program_owner, true, 0);
    let result = crate::token::transfer_checked_with_remaining_accounts(
        mint.clone(), mint.clone(), mint.clone(), mint.clone(), program, 1, 6, &[], &[]);
    assert_eq!(result.unwrap_err(), error!(ErrorCode::InvalidTokenProgram));
}

#[test]
fn a_default_frozen_state_does_not_disguise_its_issuer_control_as_an_unsupported_extension() {
    let mut data = extended_asset_mint_data(&[ExtensionType::DefaultAccountState], Pubkey::new_unique());
    {
        let mut mint = StateWithExtensionsMut::<SplToken2022Mint>::unpack(&mut data).unwrap();
        mint.get_extension_mut::<DefaultAccountState>().unwrap().state = 2;
    }
    let key = Pubkey::new_unique(); let owner = spl_token_2022::ID; let mut lamports = 1;
    let info = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
    require_supported_asset_mint(&InterfaceAccount::<Mint>::try_from(&info).unwrap()).unwrap();
}

/// The README's asset-extension table names exactly the enforced list.
#[test]
fn readme_asset_extension_table_matches_the_enforced_policy() {
    let readme = include_str!("../../../README.md");
    let start = readme.find("## Token-2022 asset extensions").unwrap();
    let section = &readme[start..start + readme[start..].find("Interest-bearing and scaled-UI").unwrap()];
    let documented: std::collections::BTreeSet<String> = section
        .lines()
        .filter(|line| line.starts_with("| `"))
        .flat_map(|line| line.split('|').nth(1).unwrap().split(',').map(|name| name.trim().trim_matches('`').to_string()))
        .collect();
    let enforced: std::collections::BTreeSet<String> = crate::token::SUPPORTED_ASSET_EXTENSIONS
        .iter()
        .map(|extension| format!("{extension:?}"))
        .collect();
    assert_eq!(documented, enforced);
}

/// Yield operations refuse a token-program Multisig owner instead of
/// accepting its address's own signature as M-of-N authority (DUSK-015).
#[test]
fn yield_owners_must_be_single_key() {
    let key = Pubkey::new_unique();
    let system = anchor_lang::solana_program::system_program::ID;
    for (program, len, ok) in [
        (Token2022::id(), 355, false),
        (Token::id(), 355, false),
        (system, 0, true),
        (Token2022::id(), 165, true),
        (crate::ID, 355, true),
    ] {
        let mut lamports = 1;
        let mut data = vec![0_u8; len];
        let owner = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &program, false, 0);
        assert_eq!(require_single_key_yield_owner(&owner).is_ok(), ok, "{program} {len}");
    }
}

#[test]
fn custody_counts_parked_payouts() {
    // Parked close payouts stay in the reserve vault outside cash.
    let mut side = crate::state::MarketSide::default();
    side.reserves.cash_reserve = 1_000;
    side.reserves.parked_payout_liability = 400;
    require_reserve_custody(1_400, &side).unwrap();
    assert_eq!(
        require_reserve_custody(1_399, &side).unwrap_err(),
        error!(ErrorCode::UnbackedFeeLiability)
    );
}
