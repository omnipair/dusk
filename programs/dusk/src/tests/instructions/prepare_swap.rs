use super::*;
use anchor_lang::solana_program::sysvar::{
    self,
    instructions::{construct_instructions_data, store_current_index, BorrowedAccountMeta, BorrowedInstruction},
};

fn guarded_market() -> Market {
    let mut market = Market::current_layout();
    market.config.start_time = 100;
    market.config.amm.launch_rate_limit_asset = crate::state::LAUNCH_RATE_LIMIT_ASSET_BASE;
    market.config.amm.launch_rate_limit_duration_seconds = 100;
    market
}

fn run_guard(
    market: &Market,
    market_key: Pubkey,
    instructions: &[(Pubkey, Pubkey, &'static [u8])],
    current_index: u16,
    unix_timestamp: i64,
) -> Result<()> {
    let borrowed: Vec<_> = instructions
        .iter()
        .map(|(program_id, account_key, data)| BorrowedInstruction {
            program_id,
            accounts: vec![BorrowedAccountMeta {
                pubkey: account_key,
                is_signer: false,
                is_writable: true,
            }],
            data,
        })
        .collect();
    let mut data = construct_instructions_data(&borrowed);
    store_current_index(&mut data, current_index);
    let mut lamports = 0;
    let key = INSTRUCTIONS_SYSVAR_ID;
    let owner = sysvar::id();
    let account = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &owner, false, 0);
    enforce_launch_same_transaction_guard(market, market_key, MarketAsset::Quote, unix_timestamp, &account, false)
}

#[test]
fn launch_guard_allows_one_market_action_and_rejects_same_transaction_splits() {
    let market = guarded_market();
    let market_key = Pubkey::new_unique();
    let swap = crate::instruction::Swap::DISCRIMINATOR;
    let delegated_close = crate::instruction::DelegatedCloseLeverage::DISCRIMINATOR;
    assert!(run_guard(&market, market_key, &[(crate::ID, market_key, swap)], 0, 100).is_ok());
    assert!(run_guard(&market, market_key, &[(crate::ID, market_key, delegated_close)], 0, 100).is_ok());
    assert!(run_guard(
        &market,
        market_key,
        &[(crate::ID, market_key, swap), (crate::ID, market_key, delegated_close)],
        1,
        100,
    )
    .is_err());
    assert!(run_guard(
        &market,
        market_key,
        &[(crate::ID, market_key, &[]), (crate::ID, market_key, swap)],
        1,
        100,
    )
    .is_ok());
    assert!(run_guard(
        &market,
        market_key,
        &[(crate::ID, market_key, swap), (crate::ID, market_key, swap)],
        0,
        100,
    )
    .is_err());
}

#[test]
fn launch_guard_rejects_cpi_for_top_level_only_actions_and_is_inert_after_expiry() {
    let market = guarded_market();
    let market_key = Pubkey::new_unique();
    let aggregator = Pubkey::new_unique();
    let swap = crate::instruction::Swap::DISCRIMINATOR;
    assert!(run_guard(&market, market_key, &[(aggregator, market_key, swap)], 0, 100).is_err());
    assert!(run_guard(
        &market,
        market_key,
        &[(crate::ID, market_key, swap), (crate::ID, market_key, swap)],
        0,
        200,
    )
    .is_ok());
}

#[test]
fn launch_guard_classifies_leverage_open_and_close() {
    let market = guarded_market();
    let market_key = Pubkey::new_unique();
    let swap = crate::instruction::Swap::DISCRIMINATOR;
    for native in [
        crate::instruction::OpenLeverage::DISCRIMINATOR,
        crate::instruction::CloseLeverage::DISCRIMINATOR,
    ] {
        assert!(run_guard(&market, market_key, &[(crate::ID, market_key, native)], 0, 100).is_ok());
        assert!(run_guard(
            &market,
            market_key,
            &[(crate::ID, market_key, native), (crate::ID, market_key, swap)],
            1,
            100,
        )
        .is_err());
    }
}

#[test]
fn launch_guard_rejects_a_launch_buy_bundled_with_hlp_recovery() {
    let market = guarded_market();
    let market_key = Pubkey::new_unique();
    let swap = crate::instruction::Swap::DISCRIMINATOR;
    let begin = crate::instruction::BeginHlpFlash::DISCRIMINATOR;
    let settle = crate::instruction::SettleHlpFlash::DISCRIMINATOR;
    let close = crate::instruction::CloseInsolventHlp::DISCRIMINATOR;
    // begin -> protected buy -> settle in one transaction.
    assert!(run_guard(
        &market,
        market_key,
        &[
            (crate::ID, market_key, begin),
            (crate::ID, market_key, swap),
            (crate::ID, market_key, settle),
        ],
        1,
        100,
    )
    .is_err());
    // A native terminal close followed by a protected buy.
    assert!(run_guard(
        &market,
        market_key,
        &[(crate::ID, market_key, close), (crate::ID, market_key, swap)],
        1,
        100,
    )
    .is_err());
    // After the launch window the same bundle is allowed.
    assert!(run_guard(
        &market,
        market_key,
        &[
            (crate::ID, market_key, begin),
            (crate::ID, market_key, swap),
            (crate::ID, market_key, settle),
        ],
        1,
        200,
    )
    .is_ok());
}
