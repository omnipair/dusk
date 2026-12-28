// Records what the shipped functions return, for comparison with the Lean
// models in `formal/lean`. Each line is `name in.. = out..`, with `err` or
// `panic` in place of the outputs. Included by every test in this folder;
// `formal/README.md` has the commands.
use rand::{rngs::StdRng, Rng, SeedableRng};
use std::{fs::File, io::Write};

struct Vectors {
    file: std::io::BufWriter<File>,
    row: usize,
    installs: Option<std::io::BufWriter<File>>,
    marks: Option<std::io::BufWriter<File>>,
    hedges: Option<std::io::BufWriter<File>>,
    matched: Option<std::io::BufWriter<File>>,
    hedge_trials: std::collections::BTreeMap<usize, [u64; 2]>,
    trade_errors: Option<std::io::BufWriter<File>>,
    rng: StdRng,
    /// Scales the number of lines; one by default.
    scale: usize,
}

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[allow(dead_code)] // Each including test uses some of these.
impl Vectors {
    fn new(name: &str) -> Self {
        let folder = setting("DUSK_VECTOR_DIR").expect("set DUSK_VECTOR_DIR to an existing folder");
        let seed: u64 = setting("DUSK_VECTOR_SEED").map_or(1, |v| v.parse().unwrap());
        let replay = matches!(name, "positions" | "hlp" | "terminal" | "rescue");
        let hedge = setting("DUSK_FV_HEDGE");
        let second = replay && hedge.as_deref() == Some("2");
        let mut hedge_trials = std::collections::BTreeMap::new();
        if second {
            for row in std::fs::read_to_string(format!("{folder}/{name}.loans"))
                .unwrap()
                .lines()
            {
                let mut fields = row.split_whitespace();
                let key = fields.next().unwrap().parse::<usize>().unwrap();
                let pair = std::array::from_fn(|_| fields.next().unwrap().parse::<u64>().unwrap());
                assert!(fields.next().is_none() && hedge_trials.insert(key, pair).is_none());
            }
        }
        // Rejections are part of the record; keep expected panics quiet.
        std::panic::set_hook(Box::new(|_| {}));
        Self {
            file: std::io::BufWriter::new(File::create(format!("{folder}/{name}.txt")).unwrap()),
            row: 0,
            installs: matches!(name, "positions" | "hlp" | "terminal" | "rescue")
                .then(|| std::io::BufWriter::new(File::create(format!("{folder}/{name}-installed.tsv")).unwrap())),
            hedge_trials,
            matched: (replay && (second || hedge.as_deref() == Some("1")))
                .then(|| std::io::BufWriter::new(File::create(format!("{folder}/{name}.matched")).unwrap())),
            hedges: (replay && (second || hedge.as_deref() == Some("1"))).then(|| {
                let suffix = if second { "adjusted" } else { "hedges" };
                std::io::BufWriter::new(File::create(format!("{folder}/{name}-{suffix}.tsv")).unwrap())
            }),
            marks: matches!(name, "positions" | "hlp" | "terminal" | "rescue")
                .then(|| std::io::BufWriter::new(File::create(format!("{folder}/{name}-marks.tsv")).unwrap())),
            trade_errors: (name == "positions")
                .then(|| std::io::BufWriter::new(File::create(format!("{folder}/trade-errors.tsv")).unwrap())),
            rng: StdRng::seed_from_u64(seed),
            scale: setting("DUSK_VECTOR_SCALE").map_or(1, |v| v.parse().unwrap()),
        }
    }

    /// A number of random bit length: zeros, ones, all-ones and powers of two
    /// come up often, and every magnitude is equally likely.
    fn int(&mut self, bits: u32) -> u128 {
        let length = self.rng.gen_range(0..=bits);
        if length == 0 {
            return 0;
        }
        let top = 1_u128 << (length - 1);
        match self.rng.gen_range(0..10) {
            0 => top,
            1 => top | (top - 1),
            _ => top | (self.rng.gen::<u128>() & (top - 1)),
        }
    }

    fn small(&mut self, bits: u32) -> u64 {
        self.int(bits) as u64
    }

    fn signed(&mut self, bits: u32) -> i128 {
        let value = self.int(bits) as i128;
        if self.rng.gen() {
            value
        } else {
            -value
        }
    }

    /// A value within a factor `e^spread` of `value`.
    fn near(&mut self, value: u128, spread: f64) -> u128 {
        let factor = self.rng.gen_range(-1.0..=1.0_f64) * spread;
        let moved = value as f64 * factor.exp();
        if spread < 1e-9 || moved >= u128::MAX as f64 {
            return value;
        }
        moved as u128
    }

    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.rng.gen_range(0..values.len())]
    }

    // Keep installed snapshots separate from the inputs to the Lean model.
    // Join by recorder and exact line. An unsuccessful application has no post-state.
    fn installed(&mut self, market: &crate::state::Market, reason: Option<String>) {
        let Some(file) = self.installs.as_mut() else { return };
        write!(file, "{}", self.row).unwrap();
        if let Some(reason) = reason {
            writeln!(file, " err {}", reason.replace(['\r', '\n'], " ")).unwrap();
            return;
        }
        for (side, vault, index) in [
            (
                &market.base_side,
                &market.base_hlp_vault,
                market.debt.base_borrow_index_nad,
            ),
            (
                &market.quote_side,
                &market.quote_hlp_vault,
                market.debt.quote_borrow_index_nad,
            ),
        ] {
            let l = &side.fees.ledger;
            for field in [
                side.reserves.live_reserve,
                l.funding_recognized,
                l.deficit,
                l.credited,
                l.protocol_unpaid,
                u128::from(side.curve_reserve().unwrap()),
                u128::from(side.shares.srlp_supply),
                u128::from(vault.srlp_shares),
                vault.debt_shares,
                u128::from(vault.debt_principal),
                index,
                u128::from(l.protocol_pending),
                u128::from(side.reserves.cash_reserve),
            ] {
                write!(file, " {field}").unwrap();
            }
        }
        writeln!(file).unwrap();
        // A settlement plan has its own mark. Read back the installed mark,
        // the srLP prefix flag and the hLP controller disposition separately.
        use crate::state::MarketAsset;
        use crate::transitions::liquidity::{current_hlp_curve_prices, current_hlp_entry_state_with_prices};
        if let Some(hedges) = self.hedges.as_mut() {
            match crate::transitions::liquidity::observe_hedge(market, self.hedge_trials.remove(&self.row)) {
                Ok(Some((info, matched))) => {
                    writeln!(hedges, "{} {info}", self.row).unwrap();
                    writeln!(self.matched.as_mut().unwrap(), "{} {matched}", self.row).unwrap();
                }
                Err(e) => writeln!(hedges, "{} err {e:?}", self.row).unwrap(),
                Ok(None) => {}
            }
        }
        let price = market.current_concentrated_spot_price_e18().ok().flatten().unwrap_or(0);
        let pending = market.hlp_residual_pending().map(i8::from).unwrap_or(-1);
        let status = |asset| {
            current_hlp_curve_prices(market)
                .and_then(|prices| current_hlp_entry_state_with_prices(market, asset, prices))
                .map(|entry| format!("{:?}", entry.disposition))
                .unwrap_or_else(|_| "err".into())
        };
        writeln!(
            self.marks.as_mut().unwrap(),
            "{} {price} {} {pending} {} {} {} {}",
            self.row,
            market.amount_decimals().unwrap(),
            market.base_hlp_vault.quote_hlp_live_reserve,
            market.quote_hlp_vault.base_hlp_live_reserve,
            status(MarketAsset::Base),
            status(MarketAsset::Quote)
        )
        .unwrap();
    }

    fn line<I: std::fmt::Display>(
        &mut self,
        name: &str,
        input: &[I],
        call: impl FnOnce() -> Result<Vec<String>>,
    ) -> bool {
        self.row += 1;
        write!(self.file, "{name}").unwrap();
        for value in input {
            write!(self.file, " {value}").unwrap();
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call));
        let accepted = matches!(result, Ok(Ok(_)));
        match result {
            Ok(Ok(output)) => writeln!(self.file, " = {}", output.join(" ")),
            Ok(Err(error)) => {
                // One-based positions.txt line number, including rows of other kinds.
                if name == "position_trade" {
                    writeln!(self.trade_errors.as_mut().unwrap(), "{}\t{error:?}", self.row).unwrap();
                }
                // `DUSK_VECTOR_ERRORS` also prints why the program refused (a diagnostic run).
                if setting("DUSK_VECTOR_ERRORS").is_some() {
                    eprintln!("refused {name}: {error:?}");
                }
                writeln!(self.file, " = err")
            }
            Err(_) => writeln!(self.file, " = panic"),
        }
        .unwrap();
        accepted
    }
}

/// `vector!(v, "name", [inputs], expression => pattern => [outputs])`: calls a
/// fallible function and records it.
#[allow(unused_macros)]
macro_rules! vector {
    ($v:expr, $name:expr, [$($input:expr),* $(,)?], $call:expr => $output:pat_param => [$($field:expr),* $(,)?]) => {
        $v.line($name, &[$($input.to_string()),*], || {
            let $output = $call;
            Ok(vec![$($field.to_string()),*])
        })
    };
}
