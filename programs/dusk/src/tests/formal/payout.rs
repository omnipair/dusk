use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::payout -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn payout() {
    let mut v = Vectors::new("payout");
    for _ in 0..8_000 * v.scale {
        let (rate, most) = (v.rng.gen_range(0..=10_000_u16), v.small(64));
        let (rate, most) = v.pick(&[
            (0, 0),
            (rate, most),
            (rate, u64::MAX),
            (rate / 50, most),
            (10_000, most),
        ]);
        let mut data = mint_with_fee(rate, most);
        let (key, program, mut lamports) = (Pubkey::new_unique(), spl_token_2022::ID, 1);
        let mint = AccountInfo::new(&key, false, false, &mut lamports, &mut data, &program, false, 0);

        // Proceeds and room around what the fees need, where the caps bind.
        let (value, basis) = (v.small(64), v.small(64));
        let basis = v.pick(&[basis, value / 3, 0]);
        let fees = u128::from(value) / 1_000 + u128::from(basis) / 20 + 2;
        let around = [0, 1].map(|_| v.near(fees, 2.0).min(u64::MAX.into()) as u64);
        let free = [v.small(64), v.small(64)];
        let residual = v.pick(&[around[0], around[0], free[0]]);
        let room = v.pick(&[u64::MAX, residual, around[1], free[1], 0]);
        vector!(v, "close_payout", [u64::from(rate), most, residual, value, basis, room],
        quote_delegated_close_payout(&mint, residual, value, basis, 0, room)? => q => [
            q.protocol_debit, q.protocol_credit, q.executor_debit, q.executor_credit,
            q.owner_debit, q.owner_credit, q.parked, q.owner_realized_credit,
        ]);
    }
}

/// The bytes of a Token-2022 mint that takes a transfer fee.
fn mint_with_fee(rate: u16, most: u64) -> Vec<u8> {
    use anchor_lang::solana_program::program_option::COption;
    use spl_token_2022::{
        extension::{
            transfer_fee::{TransferFee, TransferFeeConfig},
            BaseStateWithExtensionsMut, ExtensionType, StateWithExtensionsMut,
        },
        state::Mint,
    };
    let fee = TransferFee {
        epoch: 0.into(),
        maximum_fee: most.into(),
        transfer_fee_basis_points: rate.into(),
    };
    let length = ExtensionType::try_calculate_account_len::<Mint>(&[ExtensionType::TransferFeeConfig]).unwrap();
    let mut data = vec![0; length];
    let mut mint = StateWithExtensionsMut::<Mint>::unpack_uninitialized(&mut data).unwrap();
    let config = mint.init_extension::<TransferFeeConfig>(true).unwrap();
    (config.older_transfer_fee, config.newer_transfer_fee) = (fee, fee);
    mint.base = Mint {
        mint_authority: COption::None,
        supply: 0,
        decimals: 6,
        is_initialized: true,
        freeze_authority: COption::None,
    };
    mint.pack_base();
    mint.init_account_type().unwrap();
    data
}
