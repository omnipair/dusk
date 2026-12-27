// Records what the shipped functions return, for comparison with the Lean
// models in `formal/lean`. Each line is `name in.. = out..`, with `err` or
// `panic` in place of the outputs. Included by every test in this folder;
// `formal/README.md` has the commands.
use rand::{rngs::StdRng, Rng, SeedableRng};
use std::{fs::File, io::Write};

struct Vectors {
    file: std::io::BufWriter<File>,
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
        // Rejections are part of the record; keep expected panics quiet.
        std::panic::set_hook(Box::new(|_| {}));
        Self {
            file: std::io::BufWriter::new(File::create(format!("{folder}/{name}.txt")).unwrap()),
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

    fn line<I: std::fmt::Display>(
        &mut self,
        name: &str,
        input: &[I],
        call: impl FnOnce() -> Result<Vec<String>>,
    ) -> bool {
        write!(self.file, "{name}").unwrap();
        for value in input {
            write!(self.file, " {value}").unwrap();
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call));
        let accepted = matches!(result, Ok(Ok(_)));
        match result {
            Ok(Ok(output)) => writeln!(self.file, " = {}", output.join(" ")),
            Ok(Err(error)) => {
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
