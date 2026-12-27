use super::*;
use std::{fmt::Display, fs::File, io::Write};

/// Records what the fee-order arithmetic (`instructions/fee/math.rs`) returns, for
/// comparison with `formal/lean/Dusk/Accounting/FeeOrder.lean` by
/// `formal/lean/DifferentialNew.lean`. Same line format as Dusk's recorders; panics are
/// recorded as `panic`.
///
/// `cargo test -p leverage_delegate --lib formal_fee_math -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/DifferentialNew.lean"]
fn fee_math() {
    let setting = |name: &str| std::env::var(name).ok();
    let number = |name: &str| setting(name).map_or(1, |value| value.parse::<u64>().unwrap());
    let folder = setting("DUSK_VECTOR_DIR").expect("set DUSK_VECTOR_DIR to an existing folder");
    let mut file = std::io::BufWriter::new(File::create(format!("{folder}/fee_math.txt")).unwrap());
    std::panic::set_hook(Box::new(|_| {}));
    let mut draw = Draw(number("DUSK_VECTOR_SEED"));
    for _ in 0..5_000 * number("DUSK_VECTOR_SCALE") {
        // Wide operands, and a divisor near the high half so most quotients just fit.
        let (a, b) = (draw.wide(), draw.wide());
        let high = (U256Free::product(a, b)).0;
        for d in [draw.wide(), high.saturating_add(1), high, 0, 1] {
            line(&mut file, "mul_div_floor", &[a, b, d], || {
                Ok(option(mul_div_floor(a, b, d)))
            });
        }

        let (bd, qd) = (draw.decimals(), draw.decimals());
        let price = draw.price(bd, qd);
        let amount = u128::from(draw.small());
        line(&mut file, "quote_value", &[amount, price, bd.into(), qd.into()], || {
            quote_value(amount as u64, price, bd, qd)
        });
        line(&mut file, "base_value", &[amount, price, bd.into(), qd.into()], || {
            base_value(amount as u64, price, bd, qd)
        });

        let random_bps = draw.below(10_001);
        let bps = draw.pick(&[0, 1, 9_999, 10_000, random_bps]);
        for amount in [u128::from(draw.small()), draw.wide(), u128::MAX / 10_000] {
            line(&mut file, "less_bps", &[amount, bps.into()], || {
                Ok(less_bps(amount, bps as u16))
            });
        }

        let (base, quote) = (draw.small(), draw.small());
        let (rb, rq) = (draw.small(), draw.small());
        // Claims near the reserve ratio, too.
        let near = (u128::from(base) * u128::from(rq) / u128::from(rb.max(1))).min(u64::MAX.into()) as u64;
        for quote in [quote, near, near.saturating_add(1), near.saturating_sub(1)] {
            line(
                &mut file,
                "rebalancing_swap",
                &[base.into(), quote.into(), rb.into(), rq.into(), price, bd.into(), qd.into()],
                || {
                    rebalancing_swap(base, quote, rb, rq, price, bd, qd).map(|swap| match swap {
                        None => "none".to_string(),
                        Some((sell_base, amount)) => format!("{} {amount}", u8::from(sell_base)),
                    })
                },
            );
        }
        let supply = draw.small();
        line(
            &mut file,
            "proportional_srlp",
            &[base.into(), quote.into(), rb.into(), rq.into(), supply.into()],
            || Ok(proportional_srlp(base, quote, rb, rq, supply)),
        );
    }
}

fn option(value: Option<u128>) -> String {
    value.map_or("none".to_string(), |x| x.to_string())
}

/// The 256-bit product's high half, by the schoolbook method on 64-bit limbs.
struct U256Free;
impl U256Free {
    fn product(a: u128, b: u128) -> (u128, u128) {
        const LOW: u128 = u64::MAX as u128;
        let (a1, a0, b1, b0) = (a >> 64, a & LOW, b >> 64, b & LOW);
        let (p00, p01, p10, p11) = (a0 * b0, a0 * b1, a1 * b0, a1 * b1);
        let middle = (p00 >> 64) + (p01 & LOW) + (p10 & LOW);
        (p11 + (p01 >> 64) + (p10 >> 64) + (middle >> 64), (p00 & LOW) | (middle << 64))
    }
}

fn line<T: Display>(file: &mut impl Write, name: &str, input: &[u128], call: impl FnOnce() -> Result<T>) {
    let input: Vec<_> = input.iter().map(u128::to_string).collect();
    let output = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
        Ok(Ok(value)) => value.to_string(),
        Ok(Err(_)) => "err".to_string(),
        Err(_) => "panic".to_string(),
    };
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

    /// Up to 128 bits, every magnitude equally likely.
    fn wide(&mut self) -> u128 {
        let length = self.below(129) as u32;
        if length == 0 {
            return 0;
        }
        let top = 1_u128 << (length - 1);
        let random = (u128::from(self.next()) << 64) | u128::from(self.next());
        match self.below(10) {
            0 => top,
            1 => top | (top - 1),
            _ => top | (random & (top - 1)),
        }
    }

    /// Token decimals, with the edges of `10^d` fitting `u128`.
    fn decimals(&mut self) -> u8 {
        let random = self.below(40) as u8;
        self.pick(&[0, 6, 6, 9, 9, 12, 18, 20, 21, 38, 39, random])
    }

    /// A price at the 1e18 scale near one whole token for one whole token, or anything.
    fn price(&mut self, bd: u8, qd: u8) -> u128 {
        let random = self.wide();
        let around = 10_u128.pow(18).saturating_mul(u128::from(self.below(1_000) + 1)) / 100;
        let _ = (bd, qd);
        self.pick(&[random, around, 10_u128.pow(18), 1, 0])
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len() as u64) as usize]
    }
}
