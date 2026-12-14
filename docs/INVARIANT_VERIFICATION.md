# Invariant verification: Kani, stateful fuzzing, differential tests

Experimental branch `claude/invariants-kani-fuzz`. Nothing here changes program
behavior: every addition is test code under `src/tests/`, gated by
`#[cfg(test)]` or `#[cfg(kani)]`, plus Kani metadata in `programs/dusk/Cargo.toml`.

Three cheap layers, in the order they pay off:

| Layer | What it checks | Where | Cost |
|---|---|---|---|
| Stateful invariant fuzzer | Random sequences of swaps, srLP, lending, hLP and leverage operations through `BenchmarkMarket` (the native transitions), with ledger invariants checked after every step | `src/tests/stateful_invariants.rs` | seconds (default), minutes (campaign) |
| Differential property tests | Math helpers against a 256-bit reference over operands of every magnitude | `src/tests/math/arithmetic_differential.rs` | < 1 s |
| Kani bounded model checking | The same helpers, proved for *all* inputs in a bounded domain (no sampling) | `src/tests/kani/*.rs` | seconds to tens of minutes per harness |

## Invariant catalogue

| ID | Invariant | Enforced on chain by | Checked here by |
|---|---|---|---|
| I1 | Market self-consistency | `Market::assert_market_invariants` (a few paths only) | Fuzzer, after **every** operation |
| I2 | Each reserve vault covers cash + fee custody + hLP backing + protected recenter + referral/protocol/buyback liabilities | `require_reserve_custody` (instruction layer) | Fuzzer: ghost vault balances built from each operation's exact token movements |
| I3 | srLP supply = `MIN_LIQUIDITY` + junior tranche shares + holder balances + both hLP vaults' shares | implicit | Fuzzer |
| I4 | Collateral vault = Σ position collateral | implicit | Fuzzer |
| I5 | Market fixed debt shares = Σ position shares | implicit | Fuzzer |
| I6 | A rejected operation changes nothing (market, positions, hLP, leverage, ghost balances) | transaction atomicity | Fuzzer |
| I7 | A same-slot swap round trip gains nothing, except what the hLP recovery bonus pays; an srLP add-then-remove returns at most what went in | implicit | Fuzzer |
| I8 | A user operation is never rejected with `BrokenInvariant` | implicit | Fuzzer |
| I9 | Leverage collateral vaults = market leverage collateral = Σ open positions; isolated debt shares = Σ positions; the benchmark's own token bookkeeping agrees with the reported cash flows | implicit | Fuzzer |
| A1 | Fee, interest and revenue splits conserve every atom and respect their caps | — | Kani (`split_*`, `realized_interest_split_*`) |
| A2 | Rounding helpers are exact or one-sided as documented | — | Kani + differential |
| A3 | Hand-written wide arithmetic equals the native operators | — | Kani + differential |

## Results

### Stateful fuzzer

Campaign: 600 long walks × 2,000 steps (1.2M operations, 200k per AMM profile)
plus 3,000 shrinking proptest sequences, in census mode. 8.3 minutes on one core.
The six profiles cover constant product; concentrated liquidity; concentrated
with dynamic fees; 50% and 100% fee compounding with base-only and quote-only
fee collection; and a sharply concentrated dynamic curve. Amount scales range
from 10^4 to 10^18 atoms.

| | |
|---|---|
| Operations accepted | 996,593 (199,200 swaps, 65,727 swap round trips, 110,379 leverage opens, 32,161 leverage closes, 100,526 borrows, 33,576 hLP entries, ...) |
| Operations rejected | 203,407, mostly expected guards (`InsufficientMarketHealth` 122,373; underwater leverage close `InsufficientAmount` 25,485; `HlpSettlementUnavailable` 12,789) |
| I1–I7, I9 | held at every step |
| I2 custody slack | exactly 0 on both sides in every profile |
| I7 | 5,640 swap legs paid an hLP recovery bonus; 75 round trips gained, every one within what the bonus explains; largest gain 467 bps (the bonus caps at 500) |
| I8 | **16,002 violations, all `hlp/engine.rs:249`** (finding F1): 8,105 swaps, 3,292 swap round trips, 1,989 leverage closes, 1,930 hLP entries, 686 leverage opens. Lowest borrow index at a violation: 3.08×. None in exits, repay, borrow, deposits or srLP |

The default run (48 sequences + 8 walks × 400 steps, 2 s) stays below the
borrow-index threshold and passes. Once a walk is far past the threshold
(indices up to 10^15×, debts near `u64::MAX`), some operations reject with
overflow codes (`DenominatorOverflow`, `MarketMathOverflow`,
`DebtShareDivisionOverflow`). Those rejections committed nothing (I6) and are
outside any realistic range, so they are not treated as findings.

### Differential property tests

9 tests, 4,096 cases each, all pass: `isqrt` is the floor root; `div_rem_native`
equals `/` and `%`; `ceil_div` is exact whenever it answers; `rescale_amount`
matches a 256-bit reference for decimals 0–40 in both rounding directions;
`distribute_growth_q64` is an exact division; fee accrual is path-independent
(two steps carrying the remainder equal one step, and both equal the 256-bit
floor); `split_with_fraction` over a stream of up to 64 amounts pays at most the
exact pro-rata total and loses less than one atom.

### Kani

Kani 0.68 (CBMC 6.11), one harness per process, on a 4-core container.
"Domain" is what the proof covers: for every input in it, the assertions hold.

| Harness | Property | Domain | Result |
|---|---|---|---|
| `split_protocol_auction_fee_conserves` | fee-auction + buyback = protocol fee | all u64 fees, all valid splits | VERIFIED (490 s) |
| `realized_interest_split_never_panics` | invalid inputs return `Err`, never panic | all inputs | VERIFIED (23 s) |
| `utilization_bps_is_a_bounded_ratio` | utilization ∈ [0, 10,000] bps; 0 with no debt; full with no cash | operands < 2^32 | VERIFIED (679 s); TIMEOUT at full u64 width (1,200 s) |
| `taylor_exp_never_panics_for_any_i64` | no panic for any `i64` | all `i64` | **FAILED at `i64::MIN`** (417 s) — finding F2, unreachable |
| `ceil_div_is_the_least_upper_quotient` | `q·b ≥ a` and `(q−1)·b < a` | operands < 2^32 | TIMEOUT (900 s) |
| `split_claimable_fee_credit_conserves` | base + surcharge = credit, each within its source | amounts < 2^32 | TIMEOUT (900 s) |
| `taylor_exp_decay_factor_is_bounded` | no panic and decay factor ≤ `NAD` | every `x` in `[-i64::MAX, 0]` (the whole reachable domain) | VERIFIED (457 s) |
| `widening_mul_u64_matches_native` | four-partial-product multiply = native `u128` multiply | all u64 pairs | TIMEOUT (900 s) |
| `split_compounded_swap_fee_conserves_and_spares_protocol` | claimable + compounded = fee; protocol share never compounded | fees < 2^32, all bps | TIMEOUT (900 s) |
| `realized_interest_split_conserves_and_is_bounded` | principal + interest = repayment, each within its bound | operands < 2^32 | TIMEOUT (900 s) |
| `rescale_amount_rounding_is_tight` | round-up − round-down ≤ 1; nonzero never rounds up to 0; up-then-down is identity | amounts < 2^32, decimals ≤ 18 | TIMEOUT (900 s) |
| `split_with_fraction_never_exceeds_amount` | payout ≤ amount; a full share passes through | operands < 2^32, any fraction | TIMEOUT (900 s) |
| `distribute_growth_q64_is_exact` | `amount·2^64 + prior = delta·supply + rem` | operands < 2^32 | TIMEOUT (900 s) |
| `div_rem_native_is_exact_on_its_fast_path` | exact quotient and remainder | divisor < 2^32 | TIMEOUT (900 s) |

Totals: 4 verified, 1 failed (latent edge), 9 not proved within the limit.

Kani proved the protocol-fee split at full u64 width and the `taylor_exp`
decay factor over its whole reachable domain, and it found the `i64::MIN`
edge, each within minutes. Wide arithmetic is its weak spot: CBMC bit-blasts
every `u128` multiply and divide into a full circuit, and bounding operand
values barely shrinks the circuit. Even `ceil_div` timed out at 32-bit
operands, as did the plain 64×64 multiply, and Z3 did no better. For those
helpers, the differential tests above are the full-width check. A `TIMEOUT`
means the proof did not finish; no counterexample was found.

## Findings

### F1. Swaps, hLP entry and leverage revert with `BrokenInvariant` once a borrow index passes 3×

`canonical_debt_for_proportional_claim_with_carry` (`hlp/engine.rs`) picks the
hLP debt-share count whose debt `d` makes `d − carry` match the hLP's
proportional claim on the ordinary reserve to within **one atom**, and returns
`BrokenInvariant` (line 249) when no candidate does.

One debt share is worth `borrow_index / NAD` atoms. When that is above about
three atoms, consecutive share counts move the claim error by more than three,
so the error can step over the whole `[-1, 1]` window: no share count satisfies
the tolerance. The solver's search is correct. A brute-force scan over ±50
share counts finds no solution exactly when the solver fails. The tolerance
itself is unsatisfiable.

* **Evidence (model of the solver, 4,000 random states per cell).** At
  ≤ 3.0× it never fails; at 3.5× it fails for 12–14% of states; at 4.6×, 11–36%;
  at 10×, 40–68%, depending on the hLP's share of srLP supply.
* **Evidence (fuzzer census, real transitions).** Every `BrokenInvariant` seen
  is this line: 16,002 across 1.2M operations. The lowest index at which one
  occurred was 3.08×, matching the mechanism (a share must be worth more than
  three atoms). Affected operations: `swap`, `hlp_enter`, `leverage_open`,
  `leverage_close`. Exits (`hlp_exit`, `remove_srlp`, `withdraw_collateral`,
  `repay`) were never affected.
* **Reproducer.** Fuzz seed 0 reaches a quote borrow index of 4.6× after about
  272 simulated days. There, 7 of 14 probe swaps revert, and 6 of 14 still do
  after advancing 1 and 1,000 slots:

  ```sh
  cargo test -p dusk --lib --features benchmark \
    repro_swaps_revert_with_broken_invariant_at_high_borrow_index -- --ignored --nocapture
  ```

* **Why it matters.** Borrow indices only grow, so once a market crosses the
  threshold the fraction of reverting swaps only rises. At the default 4% APR,
  3× takes about 27 years. The rate controller (docs/BORROW_RATE_CONTROLLER.md)
  keeps raising the APR while utilization stays above 80% or junior coverage is
  below 5%, and the fuzzer's walks reached the threshold within simulated
  months. This is a liveness failure, not a loss of funds: the check stops the
  transition rather than committing a bad one.
* **Not changed here.** Possible directions: scale the tolerance with the share
  quantum (`ceil(index / NAD)` atoms), or certify the claim to within one
  share rather than one atom. This is a design decision for the hLP owners.

### F2. `taylor_exp(i64::MIN, ..)` overflows (latent, unreachable)

Kani finds `-x` overflowing at `math/arithmetic.rs:349` for `x = i64::MIN`.
All three callers (`math/risk.rs:69`, `math/risk.rs:108`,
`transitions/amm/fees.rs:386`) clamp the exponent to `[0, i64::MAX]` before
negating it, so the call cannot happen today. `x.unsigned_abs()` would remove
the edge. The bounded harness `taylor_exp_decay_factor_is_bounded` covers the
reachable domain.

### F3. `ceil_div` reports overflow when only `a + b − 1` overflows

`ceil_div(u128::MAX, 2)` returns `None`, although the quotient `2^127` fits.
Callers treat `None` as overflow, so this can only turn a valid input into a
rejection, never into a wrong result. Documented by
`ceil_div_reports_overflow_near_u128_max_even_when_the_quotient_fits`.

### Observations (no action needed)

* **Same-slot round trips can gain, by design.** The first long campaign
  flagged a quote→base→quote round trip returning 1.26% more than it put in.
  The gain is the hLP recovery bonus (`hlp/recovery.rs`, CONCENTRATION.md): a
  stressed hLP pays up to 500 bps to swaps that supply its borrowed asset. I7
  now allows exactly what the first leg's bonus explains. Reproduce with
  `trace_round_trip -- --ignored`.
* **Custody conservation is exact.** In every run, the ghost reserve vaults
  equalled what `require_reserve_custody` requires (slack 0, never positive).
  Token movements and ledger accounting agree to the atom.
* **The devnet hLP drift check was not reproduced.** The reserve-identity check
  near `hlp/engine.rs:1517` (see the `debug-hlp-drift` feature in Cargo.toml)
  never fired, including with leverage opens and closes in the mix. The
  benchmark runs leverage prepare and execute back to back and rejects a
  prepared quote if any account changed in between. It therefore cannot model
  state changing between an on-chain quote and its consumption.

## How to run

```sh
# Fuzzer (default: 48 proptest cases + 8 walks x 400 steps, a few seconds)
cargo test -p dusk --lib --features benchmark stateful_invariants -- --nocapture
# Campaign; DUSK_FUZZ_CENSUS=1 counts BrokenInvariant instead of stopping on it
DUSK_FUZZ_CENSUS=1 DUSK_FUZZ_CASES=3000 DUSK_FUZZ_SEEDS=600 DUSK_FUZZ_STEPS=2000 \
  cargo test -p dusk --lib --features benchmark stateful_invariants_hold -- --nocapture

# Differential tests
cargo test -p dusk --lib differential_tests

# Kani (cargo install --locked kani-verifier && cargo kani setup)
scripts/kani/run_harnesses.sh 3 900             # all harnesses, 3 at a time, 15 min each
scripts/kani/run_harnesses.sh 1 600 ceil_div_is_the_least_upper_quotient
```

Kani needs one workaround. Anchor builds error messages with `String`
formatting, which makes CBMC explore `core::fmt` and run out of memory. Every
harness is therefore wrapped in `dusk_proof!` (`src/tests/kani/stubs.rs`),
which stubs `Error::from(ErrorCode)` and `Error::with_values`. The proofs are
about values, not error text, so this loses nothing.

## Limitations

* The fuzzer drives `BenchmarkMarket`, the off-chain twin of the instructions.
  Transition math is the production code. Account validation, token CPIs and
  `require_reserve_custody` itself are not executed: the custody rule is
  mirrored in the test. LiteSVM-level fuzzing would close that gap.
* User funds are minted from nothing (capped so total supply stays in u64).
  There are no oracles, liquidations, flash recovery or tranche operations yet.
* Kani harnesses cover pure helpers only. Those that do wide arithmetic are
  bounded to 32-bit operands, and most of them still did not finish in 15
  minutes. Full-width behavior of those helpers rests on the differential
  tests, which sample rather than prove.
