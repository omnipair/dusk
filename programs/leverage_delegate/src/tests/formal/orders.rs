use super::*;
use crate::{
    instructions::fees::{gross_debit_for_net, order_protocol_fee},
    state::LeverageEntryOrder,
};
use std::{fmt::Display, fs::File, io::Write};

/// Records what the order helpers return, for comparison with
/// `formal/lean/Dusk/Accounting/Orders.lean`, with the variables and the line
/// format of Dusk's recorders (`programs/dusk/src/tests/formal/vectors.rs`).
/// This crate has no random number generator, so it brings a small one.
///
/// `cargo test -p leverage_delegate --lib formal::orders -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn orders() {
    let setting = |name: &str| std::env::var(name).ok();
    let number = |name: &str| setting(name).map_or(1, |value| value.parse::<u64>().unwrap());
    let folder = setting("DUSK_VECTOR_DIR").expect("set DUSK_VECTOR_DIR to an existing folder");
    let mut file = std::io::BufWriter::new(File::create(format!("{folder}/orders.txt")).unwrap());
    let mut draw = Draw(number("DUSK_VECTOR_SEED"));
    for _ in 0..5_000 * number("DUSK_VECTOR_SCALE") {
        let value = draw.small();
        line(&mut file, "order_fee", &[value], || {
            Ok(order_protocol_fee(value))
        });

        let (rate, most, net) = (draw.below(10_001), draw.small(), draw.small());
        let (rate, most) = draw.pick(&[
            (0, 0),
            (rate, most),
            (rate, u64::MAX),
            (rate / 50, most),
            (10_000, most),
        ]);
        let mut data = mint_with_fee(rate as u16, most);
        let (key, program, mut lamports) = (Pubkey::new_unique(), spl_token_2022::ID, 1);
        let mint = AccountInfo::new(
            &key,
            false,
            false,
            &mut lamports,
            &mut data,
            &program,
            false,
            0,
        );
        line(&mut file, "order_debit", &[rate, most, net], || {
            gross_debit_for_net(&mint, net, 0)
        });

        let deposit = draw.small();
        let (margin, bounty) = (draw.near(deposit), draw.near(deposit / 4));
        let left = deposit.saturating_sub(bounty).min(margin);
        let order = LeverageEntryOrder {
            deposit_credit: deposit,
            margin_amount: margin,
            min_margin_amount: draw.pick(&[0, 1, left, left.saturating_add(1)]),
            min_owner_refund_out: draw.small(),
            ..zeroed()
        };
        let least = order.min_margin_amount;
        line(
            &mut file,
            "entry_margin",
            &[deposit, margin, least, bounty],
            || order.execution_margin(bounty),
        );
        let (signed, asked) = (order.min_owner_refund_out, draw.small());
        line(&mut file, "entry_refund", &[asked, signed], || {
            Ok(order.required_owner_refund(asked))
        });

        let (cap, target, before) = (draw.small(), draw.small(), draw.small());
        let order = ProtectionOrder {
            max_payment_per_execution: cap,
            target_health_bps: target,
            max_lp_per_execution: draw.small(),
            remaining_lp: draw.small(),
            ..zeroed()
        };
        let (most_lp, rest) = (order.max_lp_per_execution, order.remaining_lp);
        let free = draw.small();
        let after = draw.pick(&[
            free,
            before,
            before.saturating_add(1),
            target,
            target.saturating_sub(1),
        ]);
        let lp = draw.pick(&[free, most_lp, rest]);
        let slack = draw.pick(&[0, 2, 3]);
        let short = cap.saturating_sub(slack);
        let paid = draw.pick(&[free, cap, short, short.saturating_sub(1)]);
        let input = [before, after, lp, paid, slack, target, cap, most_lp, rest];
        line(&mut file, "accepts_health", &input, || {
            Ok(u8::from(
                order.accepts_health(before, after, lp, paid, slack),
            ))
        });
    }
}

/// An order with every field at zero.
fn zeroed<T: AnchorDeserialize>() -> T {
    T::deserialize(&mut &[0; 512][..]).unwrap()
}

fn line<T: Display>(
    file: &mut impl Write,
    name: &str,
    input: &[u64],
    call: impl FnOnce() -> Result<T>,
) {
    let input: Vec<_> = input.iter().map(u64::to_string).collect();
    let output = call().map_or_else(|_| "err".to_string(), |value| value.to_string());
    writeln!(file, "{name} {} = {output}", input.join(" ")).unwrap();
}

/// SplitMix64.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    /// Every magnitude is equally likely; zeros, ones and all-ones are common.
    fn small(&mut self) -> u64 {
        let length = self.below(65);
        if length == 0 {
            return 0;
        }
        let top = 1_u64 << (length - 1);
        match self.below(10) {
            0 => top,
            1 => top | (top - 1),
            _ => top | (self.next() & (top - 1)),
        }
    }

    /// Up to twice `value`.
    fn near(&mut self, value: u64) -> u64 {
        (u128::from(value) * u128::from(self.below(2_001)) / 1_000).min(u64::MAX.into()) as u64
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len() as u64) as usize]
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
    let length =
        ExtensionType::try_calculate_account_len::<Mint>(&[ExtensionType::TransferFeeConfig])
            .unwrap();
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
