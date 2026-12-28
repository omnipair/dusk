# Formal verification

What Dusk's formal verification proves about the upgrade's program code, what it only tests or assumes,
what it does not cover, what it found, and how to reproduce every number below.

**Previous local candidate `09ad37c7`.** The [integrated replay](FV_INSTALLED_HEDGE.md) covers 43,887 active vault observations and 3,442,504 calls across 227 families. No outputs disagreed and no one-sided refusals were recorded. The [local review](FV_FINAL_REVIEW.md) describes all 18 rounding entries. Three closed at the model level and 15 remain open. The additional daily funding comparison brings the register to 16 open entries. Lean checked 2,564 theorems. All 231 emulator scenarios passed, including two directions of guided withdrawal, and 591 direct liquidity operations reconciled. The existing 77 Kani results matched the local Rust source. The release baseline still refers to the earlier program.

## Additional checks on the V2.1 candidate

The combined Lean audit reports 2,651 theorem declarations. The count includes generated declarations. The 16 documented gaps remain open. Several now have stronger conditional proofs. The [coverage manifest](../formal/coverage.toml) records the assumptions on each function.

* [Funding limits](../formal/lean/Dusk/Review/FundingLimits.lean) connects both same-slot risk updates to virtual reserve selection, token direction, clipping and the bucket comparison. It assumes initialized observations, successful readings, a common time update, the same stored buckets and the stated cache and inventory inequalities. [The exact rounded comparison](../formal/lean/Dusk/Review/Capacity.lean) also covers a larger rounded cap that still leaves zero room. Deriving these premises from every swap path remains open.
* [Funding charges](../formal/lean/Dusk/Review/FundingCharge.lean) separates the guided mark from the native translation. It checks both signs of book offsets, inclusion of frozen live legs, the signed carry and acceptance after flooring, including zero charges. The input points, valid normalized amounts, usable rate and checked widths are still required.
* [Repeat entry](../formal/lean/Dusk/Review/EntryBridge.lean) uses the two ledger snapshots at one supplied mark. It bounds the spread of upper and lower NAV by three precision parts plus the ceiling of one opposite part converted at that mark. The reserve scaling fits 128 bits for a 64-bit raw amount at the permitted decimal gaps. The repeat-mint comparison includes the two deductions and live and forfeited supply. This covers neither a new cohort nor a restart.
* [Endpoints](../formal/lean/Dusk/Review/Endpoints.lean) covers the adjustment at the moment of a freeze and the integer clipping guard together with the loss cap. A successful modeled keep step reduces or preserves both priced coordinates and satisfies the reserve-ratio rounding budget. Trade reconstruction uses a ready anchored hedge with positive translated balances. Settlement, installation and executable price observations still require a full instruction proof.
* [Settlement](../formal/lean/Dusk/Review/CloseBridge.lean) derives native flash coordinates from a given region and EMA point, models checked book offsets and bounds a residual when the two share counts lie within one share each of a balanced pair. The existence of that pair for arbitrary reconstructed books is not assumed as a protocol guarantee.
* [Wallet flows](../formal/lean/Dusk/Review/WalletBridge.lean) connects book selection, capped token transfer fees and the two wallet minima to a supplied successful book. Per-rebuild costs can be added across varying end marks when credits are separate and all values use the same input asset. An observed maximum is not a protocol limit.

Supplemental local tests compared 144 swaps with controls at the same slot, measuring each borrowed side separately. Available capacity decreased in 200 side comparisons and stayed unchanged in 88. All 576 pre- and post-state virtual reserve and limit values matched a separate integer calculation. The recorded checks cover the simple market, two concentrated fixtures and two guided configurations. They measure selected observable conditions. They do not prove the instructions correspond to the model or cover every possible market.

### Reference sales

[SaleReview.reference_value](../formal/lean/Dusk/Review/SaleCertificate.lean) proves the reserve-value bound at δ = 1 for any successful modeled quote in either direction from a covered reference start. The plain constant-product case uses the existing theorem with zero rounding loss. For layered curves the new test checks each possible final region and propagates a lower bound on reserves at every crossed boundary. It works for exact input and exact output. Each quote starts at the specified initial balances. Subsequent quotes from a changed state need fresh evidence.

[CheckSales.lean](../formal/lean/CheckSales.lean) recomputes all reported fields of each successful construction and evaluates the theorem's Boolean premise. The four local recordings had 490 plain and 1,126 layered starts. All 1,616 passed, including the 463 layered starts outside the original sufficient conditions. The 765 refused constructions had no start to check. This is a general soundness proof with an executable check on a finite corpus. It gives no guarantee that an arbitrary new start passes the test, that a given quote succeeds or that the Rust implementation always matches the model.

After building Dusk in `formal/lean` and running the normal differential comparison, pass each recorded curve file to the checker in seed order. For the standard four-seed layout run

```sh
lake env lean --run CheckSales.lean ../../target/fv/seed1/curve.txt ../../target/fv/seed2/curve.txt ../../target/fv/seed3/curve.txt ../../target/fv/seed4/curve.txt
```

The original differential labels remain unchanged. All 463 results labeled outside the theorem's conditions missed the sufficient depth test. Of the 3,704 linked quotes in those recordings, 2,876 successful results satisfied the reserve-value inequality and 828 were refused by both implementations. There is no end value for a refusal. These quotes were already in the corpus. This sample check is separate from the all-amounts result above.

## V2.1 operator controls

**Local results before the independent review.** Two runs produced the
same 132 recording files. Across 227 families, 3,074,250 outputs agreed,
367,791 calls were refused by both implementations, and 463 further reference-curve
constructions returned equal results outside the sufficient conditions of the
sale-value theorem at δ = 1. There were no differing outputs or one-sided refusals
in the compared domain. The comparison detected 22 input and 1,171 output
mutations. The two required price comparisons passed six seeds each.
The two known strict gross-input differences remain diagnostics.

The Lean audit checked 2,578 theorems and all 77 Kani harnesses passed.
The emulator passed 231 scenarios, including notice and emergency clearing.
Of 90 instruction handlers, 67 have a standalone success. All 591 direct
liquidity records reconciled. Accounting tests for large one-call exits
simulate mature floors from earlier balances. The dedicated policy scenarios
use observed balances. The register retains 16 open proof obligations.

The market keeps the [outflow and funding settings](OUTFLOW_BREAKER.md#operator-settings-in-v21)
in the existing account extension. Defaults retain a 10% outflow burst and
30% hLP funding burst with 24-hour refills. A positive global value is a
ceiling until cleared. It cannot increase the market share. No upgrade
instruction resets usage or clears the emergency ceiling.

| Claim | Evidence | Assumptions and limits |
|---|---|---|
| Rates respect the 30% and 50% daily limits | Lean `Outflow.policy_rate`, `Bucket.funding_rate` and Rust boundary tests for all 67 durations | Supplied capacity basis and validated positive periods. The tests include the first disallowed basis point. |
| The emergency ceiling limits both burst and timed refill | Lean `Outflow.emergency_burst`, `Outflow.release_eq_min`, `Outflow.long_period` | Uses the effective percentage, supplied floor and the existing one-atom minimum for positive floors. |
| A changing schedule preserves the outflow envelope | Lean `Outflow.policy_window` | Given the step equation, a final usage bound and a refill bound on every interval. Swaps, liquidations and hLP rescues are excluded. |
| Preview and admission differ by at most one internal unit on the shared lane | Lean `Outflow.lane_bounds` | Integer comparison only, before conversion to whole withdrawal atoms. |
| Changing the hLP period cannot round fractional credit up | Lean `Bucket.rebase_bounds` and `Bucket.checkpoint_bound` | The prior remainder must be smaller than the old positive period. Rust tests check old-rate checkpoint order on both sides. |
| Existing authority, notice, preview and clearing behavior | Rust and LiteSVM | Transaction examples. The full instruction sequence has no end-to-end proof. |

The four recorded seeds use inherited timing and lane settings. They include
96,000 meter transitions and 16,000 decay calls. The independent integer
review reconstructs all seven meter outputs and the carried state on both
sides of the change. Relative to the prior candidate, 77,028 meter records
match byte for byte, 6,648 differ at identical inputs and 12,324 differ after
state changes. Every changed row has an old global setting above 10%.
These are differences between policies. Rust and Lean are compared separately
using the same policy. The default specialization is proved in
`Outflow.Meter.default_eq`. Nondefault settings use separate boundary and
transaction tests.

A burst is additional to timed refill. For a fixed floor and fixed emergency
terms a 10% burst can be followed by up to another 10% of refill over one
protocol day. The 30% and 50% limits constrain the configured refill rate.
For hLP, principal repayments also release usage. The economic swap property
below remains a separate obligation.

## hLP daily funding capacity

**Open at the instruction level.** The intended property is that a swap alone cannot increase the remaining daily hLP funding allowance on either borrowed side in the same transaction. The [economic specification](../formal/SPEC-hlp.md#daily-funding-capacity) compares the same market with and without that swap at the same evaluation slot. A smaller allowance is permitted by this one-sided property. Equality, an unchanged funding charge and an unchanged maximum deposit are separate claims.

At `218e2c81`, the manifest cited `Dusk.Bucket.day_le` for `daily_limit_for_side` and identified no model for `hlp_funding_on_basis`. The local candidate adds arithmetic proofs and records the dynamic comparison separately. The historical coverage table below describes the older work.

### What the proofs establish

* **Enforcement.** [Bucket.lean](../formal/lean/Dusk/Accounting/Bucket.lean) takes each event's limit as an input. For a positive counted amount, `borrow_iff` equates acceptance in the natural-number model to fitting the remaining allowance after decay. A zero charge is skipped in Rust. `decay_split` uses one rate. It does not establish that two states supply the same rate.
* **Cumulative bound.** Let D be one fixed positive refill duration, L the last limit, B total counted borrowing, P total repayments, and W the sum of each drain or borrow event's supplied limit times its elapsed time. Given an initial remainder below D and a successful modeled sequence ending in a borrow, `borrowed_le` gives B × D ≤ (L + P) × D + W. Under the additional assumption W ≤ L × D, `day_le` gives B ≤ 2L + P. A fixed limit over at most one refill period suffices. Varying limits are allowed if the weighted bound holds. Neither theorem computes L from a market or compares two swap outcomes.
* **One-state cap.** `sideLimit_bounds` proves the floor of the clipped atom depth times the rate in basis points divided by 10,000. `sideLimit_saturation` shows that capping virtual atoms at the integer maximum makes no difference after clipping to a representable curve reserve. These arithmetic lemmas take the conversion inputs as given. They do not prove that every Rust computation succeeds.
* **Conditional comparison.** `remaining_mono` and `capacity_le_of_depth_le` show that if the clipped depth does not increase, neither does remaining capacity at the same rate, stored bucket and elapsed time. Elapsed time since the last bucket update may be positive. The missing step is to derive the comparison from the swap, including updated reserves and risk observations. The depth ordering is sufficient. A proof can instead establish the remaining-capacity inequality directly, allowing for flooring.
* **Funding charge.** [Ownership.funding_bounds](../formal/lean/Dusk/Accounting/Ownership.lean) proves the integer floor given positive target reserve and borrowed-asset unit. [ExecutionBounds.daily_measure](../formal/lean/Dusk/Accounting/ExecutionBounds.lean) substitutes either supplied basis. It assumes a positive borrowed unit and a positive translated target reserve, even on the guided branch. Agreement with Rust also needs the selected valid symmetric EMA, nonnegative native carries and successful checked arithmetic. These lemmas concern the amount charged against the allowance.

### Correspondence with Rust and tests

1. [Lending](../programs/dusk/src/transitions/lending/mod.rs) selects the pessimistic virtual debt reserve using the opposite collateral direction, floors to raw atoms with saturation, clips to the actual curve reserve and applies the rate. [The vault](../programs/dusk/src/transitions/liquidity/hlp/engine.rs) selects the asset opposite the deposit target. The bucket subtracts decayed usage with a floor of zero. The same evaluation slot does not imply that the last recorded bucket update occurred in that slot.
2. [Deposit](../programs/dusk/src/instructions/liquidity/hlp/deposit_single_sided.rs) fixes the daily limit before applying the deposit accounting. It measures the credited amount on the final curve after settlement and risk observation. Guided markets use the target-side symmetric EMA. Native markets translate the ownership basis from spot to the EMA curve point. An exit can release measured usage. [Preview](../programs/dusk/src/instructions/preview.rs) uses the current basis and a strict comparison for its search. It is a separate calculation.
3. In four seeds, all 1,999 `daily_borrow` rows matched the [single-state formula](../formal/lean/Differential.lean) on Rust-supplied depth, unit, reserve and rate. The guided wallet checks cover 48 deposits and two releases. They do not compare available capacity before and after an isolated swap.
4. The [deposit-limit regression](../programs/dusk/src/tests/transitions/hlp_deposit_limit.rs) passed for both targets and three sizes in one market setup. It bounds the recorded charge by the starting limit, the later funding by that limit plus its integer 2% allowance and the usage left after an exit by 2% of the charge. It never asserts the paired remaining-capacity inequality.
5. The [emulator scenario](../tests/v2-final-smoke.test.ts) for daily hLP funding checks a refused deposit, charged usage, the preview and a deposit at its quoted ceiling. This exercises enforcement and a preview in one market.

**Evidence for related outcomes is empirical. The requested universal property remains open.**

To close this entry, derive both states from the same starting market and slot, verify the bucket and clock relation, compute the two clipped depths independently for each borrowed side, and prove the capacity comparison for every applicable successful transition. Record refusals separately. Paired replay tests can supplement that proof. A check of the final bucket alone is insufficient.

## Earlier evidence

**Earlier local rerun on `218e2c81` with working changes.** The audit checked 2,484 Lean theorems. All 77 Kani harnesses and 230 LiteSVM scenarios passed. The four-seed comparison accounted for 3,442,457 rows with zero differing outputs and zero Rust-only refusals. Both required price suites passed. The two gross price differences are retained as diagnostics under the approved rounding policy. The [coverage review](FV_RETRY_REVIEW.md) lists the 18 remaining rounding gaps, including an unresolved plan-level allowance comparison. The [decision record](VERIFICATION_RESOLUTION.md) maps each core claim to results and open assumptions.

**Historical results.** The tables below cover `8ef241e4` and earlier revisions.
Later production changes include srLP pricing alongside hLP vaults and hLP exits at the mark.
The [preceding closeout report](VERIFICATION_CLOSEOUT.md) covers `0827da58`. Keep each set of counts with its original source.

**Where the suite lives.**

| Part | Path |
|---|---|
| Lean models and theorems (104 modules), the comparison runners and the axiom audit | `formal/lean/` |
| Recorders: ignored unit tests that call the shipped functions and write what they return | `programs/dusk/src/tests/formal/`, `programs/leverage_delegate/src/tests/formal/` |
| Kani harnesses and their stubs | `programs/dusk/src/tests/kani/`, `scripts/kani/run_harnesses.sh` |
| Z3 proofs of integer widths, and the list of every place a value can change without an error | `formal/z3/` |
| Coverage check of every rounding function | `formal/coverage.py`, `formal/coverage.toml` |
| Overview, documented claims, hLP specification, hLP theorem changes | `formal/README.md`, `formal/CLAIMS.md`, `formal/SPEC-hlp.md`, `formal/CLAIMS-hlp.md` |

Every hook in the program crates is test-only or Kani-only: an `include!` inside a `#[cfg(test)]` test module,
or a `#[cfg(kani)]` module appended to a source file. A release build compiles none of it (section 11).

## Summary

| Layer | What it shows | Result on `8ef241e4` | Evidence |
|---|---|---|---|
| Lean | The math of each model is right for every input that meets the theorem's conditions | 2,285 theorems, no `sorry`, no axiom beyond Lean's three standard ones, no native evaluation | proved, of the models |
| Model vs code | The models compute what the shipped Rust computes | 224 kinds, 741,035 recorded calls, 0 different (seed 1); seeds 1-4: 2,959,174 calls, 0 different; the newest models: 19 kinds, 120,087 calls, 0 different | tested |
| Kani | The compiled Rust can't panic, overflow or break its contract | 77 of 77 harnesses verified: 50 over the full range of their types (20 of them with no contract stub), 27 on narrowed operands | proved (full range) or bounded |
| Z3 | No value changes without an error where it matters | 2,370 width claims in 85 functions, 0 failed; all 355 value-changing sites in 139 functions have a proof or a written reason | proved |
| Coverage | What covers each function that rounds | 313 functions: 260 with a Lean model, 3 with Kani alone, 37 that need neither, 13 that nothing covers; 35 entries state a gap (section 5) | listed |
| Price integrity | No instruction moves the executable price or depth except as specified | components proved (above); the whole-instruction property tested over random markets, see [PRICE_INTEGRITY.md](PRICE_INTEGRITY.md) | tested |

## 1. Lean

### 1.1 Size

Lean 4.35.0 with Mathlib (`v4.35.0`). `lake build` builds all 104 modules without an error, and
`lake env lean Audit.lean` checks every theorem in the `Dusk` namespace for `sorry`, extra axioms and native
evaluation: **2,285 theorems checked**, each resting only on `propext`, `Classical.choice` and `Quot.sound`.
On `8ef241e4` the Lean sources are the ones checked on `f55fc7fd`, byte for byte but for line endings; the
build was run again on them (every module up to date) and the audit and count repeated, with the same
counts in every area (2,279). Since then the full-close rescue model takes off the rounding allowance as the
program does (`Accounting/Recovery.lean`, section 8), which adds five theorems; the build and the audit were
run again on it. The hLP exit at the mark (`Exit.settleMark`, `Exit.settleMark_kept`, section 8) adds one
more.

| Area | Modules | Lean's count | Written | Covers |
|---|---|---|---|---|
| `Accounting/` | 42 | 1,149 | 780 | debt, interest, accrual, fees, lending, liquidation, leverage, positions, limits, orders, LP shares, junior tranche, hLP settlement, entry, exit, rescue, fee orders, clamps |
| `Curve/` | 29 | 528 | 382 | the native curve: fit, quotes, swaps over time, center, shape and ramp, depth refill, reference curve, divergence fee search |
| `Oracle/` | 15 | 353 | 232 | the oracle-guided curve: certificates, cells, solver, marks, coordinates |
| `Arithmetic/` | 9 | 106 | 98 | multiply-and-divide, the limb division, square root, prices, decay factors |
| `Interval/` | 4 | 58 | 48 | interval arithmetic, logarithm and exponential enclosures |
| `Wide/` | 3 | 40 | 31 | the 512-bit product, quotient and root |
| `Machine.lean`, `Units.lean` | 2 | 51 | 36 | the machine-integer model (widths, panics, wrapping) and typed units |
| **Total** | **104** | **2,285** | **1,607** | |

"Lean's count" is what `Audit.lean` counts: every theorem in the namespace, including the ones Lean generates
for definitions and structures. "Written" counts the `theorem` and `lemma` declarations in the sources.

### 1.2 What is proved

Each module starts with a summary of its theorems and their conditions; `formal/README.md` ("What is proved",
"Conditions to know before you quote a result") lists the main results with their names. In short:

- **Arithmetic** (models with the program's integer widths, wrapping operations and panics). Multiply-and-divide
  is the exact floor or ceiling or an error, never a panic; the square root is the exact floor root of every
  `u128`; the 512-bit product, quotient and root of the curve are exact on every branch; every price, value and
  amount is one exact floor or ceiling. The division on `u64` limbs that replaced the software division is
  modelled step by step: each digit loop corrects at most twice, nothing underflows, the final `wrapping_sub`
  drops only cancelling bits, the results are exact, and the new models equal the earlier ones on every input
  (`Limb.divRemNative_eq_old`, `Limb.mulDivRem_eq_old`), so every theorem stated over the earlier models holds
  for the new code.
- **Native curve.** The solver returns the largest whole scale the reserves reach; each quote segment rounds for
  the pool by under one unit and five segments always suffice; over any sequence of swaps the curve's scale and
  value at the starting price fall by at most a fixed rounding per swap and refit; recenters, ramps and depth
  refill can't be farmed up to rounding; the divergence fee's capped displacement is the largest within the cap,
  found in at most 48 halvings.
- **Oracle-guided curve.** Every interval operation encloses the real result; no sequence of accepted swaps takes
  a reserve out for free (with the same center and report, and under four checks the model makes of each
  certificate); marks enclose the exact price; a coordinate encloses its point or is refused.
- **Debt, interest, fees.** Debt shares never owe less than borrowed and never sum above the pool's count;
  interest splits are exact and leave LP principal unchanged; accrual always completes; fee growth never pays out
  more than was funded; swap fees take at most half the input; launch fees stay within their settings.
- **Positions and limits.** Debt within the limit isn't liquidatable at the same prices; an eligible position
  always has a helpful partial or an open full close; leverage steps keep reserves equal to cash plus debt but
  for a write-off; at 24-hour refill the breaker lets out at most `cap · (1 + T / day)`; the program's own breaker decay is
  within 115 billionths of the exact one; protection-order payouts conserve every atom.
- **hLP vaults** (derived from the written specification `formal/SPEC-hlp.md`, not from the Rust). A rebuild keeps
  each vault's equity whole at the end price to within one market unit; its debt is the largest whole debt within
  its claim, at most one debt step below it; the part of a share a vault can't hold goes to its holders in whole
  atoms, and under one atom and one unit stays in the pool; every reserve atom is counted once; existing holders
  keep their value and waiting fees on an entry, and an entrant gets at least what its entry added less one
  receipt; an exit costs those who stay at most one swap's curve rounding; the rescue quote meets all seven rules
  of its documentation and keeps the priced point on its ray.
- **Fee orders** (the order program's `fee/math.rs`). Values are single exact floors or errors on the stated
  overflows; the rebalancing sale never sells more than is held and lands within one atom of the exact solution;
  the proportional srLP amount never exceeds what Dusk mints; the twelve-unit swap allowance covers the fee, both
  vaults' settlement rounding and the output floor at every price.
- **Clamps.** The saturating steps that Z3 covers only by a written reason (`split_dynamic_surcharge`,
  `amount_in`, the refill step, the checkpoint clamp, `decay_nad`) are modelled line by line and shown not to
  saturate on an accepted operation, or to err only on the safe side.

"Proved" means proved of the model. Section 2 says how each model is tied to the Rust.

## 2. Model against code

### 2.1 Method

A Lean theorem is about a model: a function written by hand. The recorders (33 ignored unit tests) call the
shipped functions on random and borderline inputs, private steps included, and write every input and output,
refusals and panics included. `formal/lean/Differential.lean` and `formal/lean/DifferentialNew.lean` compute
every recorded line again with the models the theorems are about and compare. A line is *equal* when both give
the same outputs, *refused by both* when both refuse, *refused by the program only* when the model accepts what
the program refuses, and *different* otherwise (a model refusing what the program accepts counts as different).
This is testing, not proof.

The models use unbounded integers where the program checks overflow (`overflow-checks = true` in the release
profile): the program then stops with an error where the model goes on, and what it does return is what the model
returns. Operations that change a value without an error (narrowing casts, shifts, wrapping and saturating calls)
break that argument; section 4 covers them.

### 2.2 Results

| Run | Code | Kinds | Calls | Equal | Refused by both | Program only | Equal, outside conditions | Different |
|---|---|---|---|---|---|---|---|---|
| Seed 1 | `8ef241e4` | 224 | 741,035 | 648,728 | 91,417 | 764 | 126 | **0** |
| Seed 2 | `8ef241e4` | 225 | 739,063 | 647,378 | 90,764 | 812 | 109 | **0** |
| Seed 3 | `8ef241e4` | 225 | 739,317 | 647,226 | 91,184 | 799 | 108 | **0** |
| Seed 4 | `8ef241e4` | 224 | 739,759 | 647,626 | 91,200 | 813 | 120 | **0** |
| Seed 1 | `f55fc7fd`, `424cb397` | 224 | 741,035 | 648,728 | 91,417 | 764 | 126 | **0** |
| Seeds 2-4 | `424cb397` | as on `8ef241e4` | | | | | | **0** |
| Newest models, seed 1 | `8ef241e4` | 19 | 120,087 | 120,087 | 0 | 0 | 0 | **0** |
| Newest models, seeds 2-4 | `8ef241e4` | 19 each | 360,135 | 360,135 | 0 | 0 | 0 | **0** |
| Newest models with the 9 kinds of `arithmetic.txt` and `outflow.txt` they also model, seed 1 | `8ef241e4` | 19 + 9 | 142,087 | 142,087 | 0 | 0 | 0 | **0** |
| Newest models, seeds 1-3, larger (see below) | `6cca9378` | 19 + 9 | 1,237,087 | 1,237,087 | 0 | 0 | 0 | **0** |

- On `8ef241e4` every recording is byte-identical to the one of the same seed on the earlier code: all 33 files
  of seed 1 to those of `f55fc7fd`, and the 30 files of seeds 2-4 that existed then to those of `424cb397`
  (the three newest recordings did not exist on that run). The two 2.1.0 fixes change no recorded output (their
  effect on whole instructions is tested in [PRICE_INTEGRITY.md](PRICE_INTEGRITY.md)). So every count of every
  kind is the same as on `f55fc7fd` and `424cb397`, which have the same program code as each other.
- "Newest models" are the recordings `limb.txt` (the limb division, its private digit steps included, every
  division by zero and every `Err`), `divergence.txt` (the divergence rate and capped search) and `fee_math.txt`
  (the six fee-order math functions, their recorded panics included), compared by `DifferentialNew.lean`. The run on `6cca9378` covered `limb.txt` on seeds 1-3 and
  `fee_math.txt` on seeds 1-2 (seeds 2 and 3 with ten times the lines per kind), `divergence.txt` on seed 1, and
  the 9 kinds of `arithmetic.txt` and `outflow.txt` these models also cover (`breaker_decay` against the machine
  model of `decay_nad`). The fee-order fixes after `6cca9378` changed `execute.rs` and the allowance constant,
  not the recorded math; the runs on `8ef241e4` repeat all 19 kinds on seeds 1-4 at the default size.
- A kind is one function or one composed operation. Seeds 2 and 3 record one kind that seeds 1 and 4 never reach.
- **Equal, outside conditions** (all in `reference`): the model and program agree, but the inputs lie outside the
  conditions of the reference-curve theorems (bands too thin), so those lines support no theorem.
- **Refused by the program only.** Every line on seeds 1-4 is classified (seed 1: 759 limits, 1 owner question,
  4 finding; seed 2: 805, 4, 3; seed 3: 794, 4, 1; seed 4: 811, 1, 1). Limits: `u128`/`i128` overflows at
  magnitudes no market reaches (`retention_target`, `hlp_exit`, `hedge`, `entry_limit`, `interest_split`,
  `kept_point`, `reference`), the 1,000 locked LP shares (`withdraw_liquidity`), the solver's 12-step limit, the
  documented EMA band of a frozen-vault rescue, zero prices, and three gaps of the models (an admission charges
  one transfer fee in the model, interval arithmetic is bounded at 2^128 rather than `i128`, credited interest is
  not a model input). The owner retained both guard rules, F9 and TF1, on 2026-12-28 (section 8).
- **Full closes recorded without the rounding allowance.** The `rescue_terminal` recorder does not write the
  allowance the program takes off the gap before the discount (`hlp_rounding_atoms`). `Differential.lean`
  compares such a line at an allowance of 0 and counts it in a note (seed 1: all 150; seeds 2-4: 144, 90, 102),
  and compares a line that carries the allowance (an eleventh field, after `exempt`) exactly. Every recorded
  close is equal at 0: each gets the 500 bps discount, so the allowance changed none of them (section 8).
- An earlier run on `89e25446` changed 6,720 recorded outputs by one, across all 224 kinds then recorded, and the
  comparison flagged every one. That sensitivity check was not repeated on `f55fc7fd` or `8ef241e4`.

<details>
<summary>Every kind, seed 1, on <code>8ef241e4</code> (the same on <code>f55fc7fd</code>)</summary>

| Recording | Kind | Equal | Refused by both | Refused by the program only | Equal, outside a theorem's conditions | Different |
|---|---|---|---|---|---|---|
| accrual | `accrue_index` | 2,592 | 408 | 0 | 0 | 0 |
| accrual | `accrue_part` | 2,813 | 61 | 0 | 0 | 0 |
| accrual | `accrue_side` | 2,796 | 118 | 0 | 0 | 0 |
| accrual | `debt_domain` | 969 | 2,031 | 0 | 0 | 0 |
| arithmetic | `accrue_growth` | 1,000 | 0 | 0 | 0 | 0 |
| arithmetic | `decay` | 1,000 | 0 | 0 | 0 | 0 |
| arithmetic | `distribute` | 984 | 16 | 0 | 0 | 0 |
| arithmetic | `div_rem` | 1,996 | 4 | 0 | 0 | 0 |
| arithmetic | `isqrt` | 4,000 | 0 | 0 | 0 | 0 |
| arithmetic | `mul_div` | 1,818 | 182 | 0 | 0 | 0 |
| arithmetic | `mul_div_ceil` | 1,818 | 182 | 0 | 0 | 0 |
| arithmetic | `mul_div_rem` | 1,818 | 182 | 0 | 0 | 0 |
| arithmetic | `ratio_lte` | 6,249 | 751 | 0 | 0 | 0 |
| arithmetic | `rescale` | 802 | 198 | 0 | 0 | 0 |
| arithmetic | `widening_mul` | 1,000 | 0 | 0 | 0 | 0 |
| borrow_controller | `coverage` | 998 | 2 | 0 | 0 | 0 |
| borrow_controller | `crossing` | 483 | 517 | 0 | 0 | 0 |
| borrow_controller | `evolve` | 1,847 | 153 | 0 | 0 | 0 |
| borrow_controller | `growth_factor` | 1,000 | 0 | 0 | 0 | 0 |
| borrow_controller | `risk_rate` | 848 | 152 | 0 | 0 | 0 |
| center | `depth_budget` | 4,000 | 0 | 0 | 0 | 0 |
| center | `guided_reshape` | 998 | 0 | 2 | 0 | 0 |
| center | `recenter` | 8,000 | 0 | 0 | 0 | 0 |
| center | `reshape` | 1,000 | 0 | 0 | 0 | 0 |
| center | `retention_target` | 3,424 | 15 | 561 | 0 | 0 |
| curve | `compatible` | 282 | 61 | 0 | 0 | 0 |
| curve | `cpmm_in` | 289 | 311 | 0 | 0 | 0 |
| curve | `cpmm_out` | 599 | 1 | 0 | 0 | 0 |
| curve | `div_u512` | 1,587 | 213 | 0 | 0 | 0 |
| curve | `geometric_mean` | 1,200 | 0 | 0 | 0 | 0 |
| curve | `mul_u512` | 600 | 0 | 0 | 0 | 0 |
| curve | `point_at` | 479 | 10 | 0 | 0 | 0 |
| curve | `quadratic_root` | 2,059 | 0 | 0 | 0 | 0 |
| curve | `quote_in` | 5,677 | 2,753 | 0 | 0 | 0 |
| curve | `quote_out` | 2,555 | 255 | 0 | 0 | 0 |
| curve | `ramp` | 3,491 | 5 | 0 | 0 | 0 |
| curve | `rebuild` | 5,563 | 216 | 0 | 0 | 0 |
| curve | `reference` | 301 | 167 | 2 | 126 | 0 |
| curve | `shape` | 592 | 8 | 0 | 0 | 0 |
| curve | `signed` | 600 | 0 | 0 | 0 | 0 |
| curve | `spot` | 928 | 50 | 0 | 0 | 0 |
| curve | `sqrt_u512` | 1,800 | 0 | 0 | 0 | 0 |
| curve | `valid` | 2,058 | 0 | 0 | 0 | 0 |
| curve | `wide_product` | 600 | 0 | 0 | 0 | 0 |
| curve | `note` | 0 | 0 | 0 | 0 | 0 |
| debt | `debt_reduction` | 1,991 | 1,009 | 0 | 0 | 0 |
| debt | `debt_to_shares` | 2,949 | 51 | 0 | 0 | 0 |
| debt | `repayment` | 5,691 | 3,309 | 0 | 0 | 0 |
| debt | `shares_to_debt` | 2,108 | 892 | 0 | 0 | 0 |
| deposit | `archive_residual` | 365 | 660 | 0 | 0 | 0 |
| deposit | `carve_out` | 4,138 | 1,230 | 0 | 0 | 0 |
| deposit | `deposit` | 1,021 | 975 | 0 | 0 | 0 |
| deposit | `direct_burn` | 2,000 | 0 | 0 | 0 | 0 |
| deposit | `first_deposit` | 975 | 1,025 | 0 | 0 | 0 |
| deposit | `seed_compound` | 1,160 | 836 | 0 | 0 | 0 |
| deposit | `withdraw_liquidity` | 1,232 | 644 | 120 | 0 | 0 |
| fees | `asymptotic` | 1,600 | 0 | 0 | 0 | 0 |
| fees | `base_fee` | 800 | 0 | 0 | 0 | 0 |
| fees | `decay_volatility` | 722 | 78 | 0 | 0 | 0 |
| fees | `effective_rate` | 408 | 392 | 0 | 0 | 0 |
| fees | `fee_budget` | 800 | 0 | 0 | 0 | 0 |
| fees | `huber_threshold` | 791 | 9 | 0 | 0 | 0 |
| fees | `marginal_cap` | 398 | 402 | 0 | 0 | 0 |
| fees | `marginal_rate` | 1,594 | 6 | 0 | 0 | 0 |
| fees | `path_fee` | 800 | 0 | 0 | 0 | 0 |
| fees | `potential` | 1,576 | 24 | 0 | 0 | 0 |
| fees | `volatility_after` | 396 | 404 | 0 | 0 | 0 |
| history | `trade` | 5,284 | 0 | 0 | 0 | 0 |
| hlp | `bound_rest` | 1,883 | 0 | 0 | 0 | 0 |
| hlp | `entry` | 1,485 | 0 | 0 | 0 | 0 |
| hlp | `exit` | 1,082 | 605 | 0 | 0 | 0 |
| hlp | `guided_exit` | 1,072 | 605 | 0 | 0 | 0 |
| hlp | `headroom` | 1,982 | 18 | 0 | 0 | 0 |
| hlp | `hedge` | 1,998 | 0 | 2 | 0 | 0 |
| hlp | `hedged_trade` | 1,468 | 0 | 0 | 0 | 0 |
| hlp | `hlp_exit` | 3,292 | 676 | 32 | 0 | 0 |
| hlp | `hlp_exit_repaid` | 1,161 | 839 | 0 | 0 | 0 |
| hlp | `kept_point` | 1,271 | 728 | 1 | 0 | 0 |
| hlp | `premium` | 709 | 0 | 0 | 0 | 0 |
| hlp | `receipt_value` | 1,082 | 0 | 0 | 0 | 0 |
| hlp | `refill` | 1,139 | 0 | 0 | 0 | 0 |
| hlp | `rests` | 520 | 1,480 | 0 | 0 | 0 |
| hlp | `settled` | 2,960 | 0 | 0 | 0 | 0 |
| hlp | `start_state` | 3,653 | 547 | 0 | 0 | 0 |
| interval | `interval_add` | 1,500 | 0 | 0 | 0 | 0 |
| interval | `interval_div` | 919 | 581 | 0 | 0 | 0 |
| interval | `interval_divide` | 727 | 773 | 0 | 0 | 0 |
| interval | `interval_exp` | 2,687 | 313 | 0 | 0 | 0 |
| interval | `interval_ln` | 530 | 970 | 0 | 0 | 0 |
| interval | `interval_mul` | 1,472 | 28 | 0 | 0 | 0 |
| interval | `interval_ratio` | 1,331 | 169 | 0 | 0 | 0 |
| interval | `interval_scale` | 1,372 | 128 | 0 | 0 | 0 |
| interval | `interval_sqrt` | 802 | 698 | 0 | 0 | 0 |
| interval | `interval_sub` | 1,499 | 1 | 0 | 0 | 0 |
| interval | `interval_widen` | 749 | 751 | 0 | 0 | 0 |
| interval | `rounded_ratio` | 8,198 | 802 | 0 | 0 | 0 |
| launch | `launch_fee` | 20,000 | 0 | 0 | 0 | 0 |
| ledger | `protocol_bound` | 6,000 | 0 | 0 | 0 | 0 |
| ledger | `protocol_shares` | 11,241 | 759 | 0 | 0 | 0 |
| ledger | `split` | 7,358 | 1,642 | 0 | 0 | 0 |
| ledger | `step_claim` | 2,608 | 392 | 0 | 0 | 0 |
| ledger | `step_credit` | 6,000 | 0 | 0 | 0 | 0 |
| ledger | `step_funding` | 11,704 | 296 | 0 | 0 | 0 |
| ledger | `step_net` | 3,000 | 0 | 0 | 0 | 0 |
| ledger | `step_public` | 2,367 | 633 | 0 | 0 | 0 |
| lending | `borrow` | 15,184 | 784 | 0 | 0 | 0 |
| lending | `contribution` | 11,976 | 0 | 0 | 0 | 0 |
| lending | `daily_borrow` | 499 | 0 | 0 | 0 | 0 |
| lending | `emergency` | 967 | 0 | 0 | 0 | 0 |
| lending | `flash` | 3,500 | 12,468 | 0 | 0 | 0 |
| lending | `flash_settled` | 3,500 | 0 | 0 | 0 | 0 |
| lending | `liquidatable` | 3,992 | 0 | 0 | 0 | 0 |
| lending | `protection` | 7,984 | 0 | 0 | 0 | 0 |
| lending | `shadow` | 998 | 0 | 0 | 0 | 0 |
| lending | `side_health` | 7,984 | 0 | 0 | 0 | 0 |
| lending | `withdraw` | 12,744 | 3,224 | 0 | 0 | 0 |
| leverage | `admission` | 1,262 | 732 | 6 | 0 | 0 |
| leverage | `at_depth` | 4,000 | 0 | 0 | 0 | 0 |
| leverage | `close_slice` | 3,750 | 250 | 0 | 0 | 0 |
| leverage | `debt_from_margin` | 3,731 | 269 | 0 | 0 | 0 |
| leverage | `entry_limit` | 2,354 | 1,639 | 7 | 0 | 0 |
| leverage | `equity_bps` | 4,000 | 0 | 0 | 0 | 0 |
| leverage | `held_basis` | 4,000 | 0 | 0 | 0 | 0 |
| leverage | `lifecycle` | 8,987 | 3,013 | 0 | 0 | 0 |
| leverage | `reduce_collateral` | 1,511 | 489 | 0 | 0 | 0 |
| leverage | `reference_depth` | 1,104 | 2,896 | 0 | 0 | 0 |
| liquidation | `close_factor` | 2,000 | 0 | 0 | 0 | 0 |
| liquidation | `debit` | 1,542 | 458 | 0 | 0 | 0 |
| liquidation | `distress` | 1,999 | 1 | 0 | 0 | 0 |
| liquidation | `eligible` | 1,999 | 1 | 0 | 0 | 0 |
| liquidation | `improves` | 3,997 | 3 | 0 | 0 | 0 |
| liquidation | `liquidation_fee` | 4,000 | 0 | 0 | 0 | 0 |
| liquidation | `liquidation_rates` | 1,503 | 497 | 0 | 0 | 0 |
| liquidation | `loss_allocation` | 4,000 | 0 | 0 | 0 | 0 |
| margin | `ceil_div` | 2,968 | 32 | 0 | 0 | 0 |
| margin | `crowding` | 2,947 | 53 | 0 | 0 | 0 |
| margin | `equity_potential` | 2,910 | 90 | 0 | 0 | 0 |
| margin | `initial` | 1,992 | 1,008 | 0 | 0 | 0 |
| margin | `maintenance` | 2,598 | 402 | 0 | 0 | 0 |
| margin | `own_equity` | 2,741 | 259 | 0 | 0 | 0 |
| margin | `weighted` | 2,741 | 259 | 0 | 0 | 0 |
| observed | `ceiling` | 1,945 | 55 | 0 | 0 | 0 |
| observed | `feed_ratio` | 1,547 | 453 | 0 | 0 | 0 |
| observed | `observe` | 689 | 1,311 | 0 | 0 | 0 |
| observed | `recognized` | 1,993 | 7 | 0 | 0 | 0 |
| observed | `risk_refresh` | 8,000 | 0 | 0 | 0 | 0 |
| op_gamm | `analytic` | 1,546 | 0 | 0 | 0 | 0 |
| op_gamm | `coordinate` | 1,546 | 0 | 0 | 0 | 0 |
| op_gamm | `curve` | 200 | 0 | 0 | 0 | 0 |
| op_gamm | `delta` | 1,528 | 16 | 2 | 0 | 0 |
| op_gamm | `mark` | 1,481 | 65 | 0 | 0 | 0 |
| op_gamm | `past_mark` | 1,545 | 1 | 0 | 0 | 0 |
| op_gamm | `point_at` | 1,381 | 165 | 0 | 0 | 0 |
| op_gamm | `price` | 1,546 | 0 | 0 | 0 | 0 |
| op_gamm | `primitive` | 1,546 | 0 | 0 | 0 | 0 |
| op_gamm | `solve` | 1,143 | 398 | 5 | 0 | 0 |
| op_gamm | `taylor` | 1,519 | 27 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| op_gamm | `note` | 0 | 0 | 0 | 0 | 0 |
| orders | `accepts_health` | 5,000 | 0 | 0 | 0 | 0 |
| orders | `entry_margin` | 3,695 | 1,305 | 0 | 0 | 0 |
| orders | `entry_refund` | 5,000 | 0 | 0 | 0 | 0 |
| orders | `order_debit` | 4,971 | 29 | 0 | 0 | 0 |
| orders | `order_fee` | 5,000 | 0 | 0 | 0 | 0 |
| outflow | `breaker` | 24,000 | 0 | 0 | 0 | 0 |
| outflow | `breaker_decay` | 4,000 | 0 | 0 | 0 | 0 |
| payout | `close_payout` | 7,997 | 3 | 0 | 0 | 0 |
| positions | `position_trade` | 4,911 | 13 | 1 | 0 | 0 |
| positions | `rebuilt` | 7,508 | 0 | 0 | 0 | 0 |
| price | `amount_for` | 1,759 | 241 | 0 | 0 | 0 |
| price | `invert` | 1,985 | 15 | 0 | 0 | 0 |
| price | `price_of` | 3,728 | 272 | 0 | 0 | 0 |
| price | `price_sqrt` | 8,000 | 0 | 0 | 0 | 0 |
| price | `value_at` | 1,721 | 279 | 0 | 0 | 0 |
| rescue | `fee_credit` | 4,000 | 0 | 0 | 0 | 0 |
| rescue | `fee_gross` | 3,986 | 14 | 0 | 0 | 0 |
| rescue | `recovery` | 5,837 | 163 | 0 | 0 | 0 |
| rescue | `rescue` | 699 | 33 | 18 | 0 | 0 |
| rescue | `rescue_settled` | 120 | 0 | 0 | 0 | 0 |
| rescue | `rescue_terminal` | 102 | 48 | 0 | 0 | 0 |
| revenue | `auction` | 4,179 | 1,821 | 0 | 0 | 0 |
| revenue | `bps_share` | 3,000 | 0 | 0 | 0 | 0 |
| revenue | `limit_borrow` | 3,813 | 8,187 | 0 | 0 | 0 |
| revenue | `limit_drain` | 3,000 | 0 | 0 | 0 | 0 |
| revenue | `limit_left` | 3,000 | 0 | 0 | 0 | 0 |
| revenue | `limit_repay` | 12,000 | 0 | 0 | 0 | 0 |
| revenue | `referral` | 3,000 | 0 | 0 | 0 | 0 |
| revenue | `referral_issue` | 1,943 | 1,057 | 0 | 0 | 0 |
| revenue | `referral_realize` | 1,549 | 1,451 | 0 | 0 | 0 |
| risk | `ema` | 4,000 | 0 | 0 | 0 | 0 |
| risk | `ema_decay` | 2,000 | 0 | 0 | 0 | 0 |
| risk | `health` | 4,000 | 0 | 0 | 0 | 0 |
| risk | `interest_split` | 2,286 | 1,713 | 1 | 0 | 0 |
| risk | `price_ema` | 8,000 | 0 | 0 | 0 | 0 |
| risk | `utilization` | 3,571 | 429 | 0 | 0 | 0 |
| swap_fee | `inventory` | 3,777 | 223 | 0 | 0 | 0 |
| terminal | `held_interest` | 5,313 | 3 | 0 | 0 | 0 |
| terminal | `rebuilt` | 196 | 0 | 0 | 0 | 0 |
| terminal | `recovery_settled` | 1,228 | 0 | 0 | 0 | 0 |
| terminal | `start_state` | 196 | 76 | 0 | 0 | 0 |
| terminal | `surplus_credit` | 5,962 | 38 | 0 | 0 | 0 |
| terminal | `terminal_close` | 724 | 0 | 0 | 0 | 0 |
| terminal | `terminal_flash` | 786 | 0 | 4 | 0 | 0 |
| terminal | `vault_checkpoint` | 23,928 | 30 | 0 | 0 | 0 |
| terminal | `wind_down_remainder` | 2,431 | 725 | 0 | 0 | 0 |
| terminal | `write_off_exempt` | 1,032 | 0 | 0 | 0 | 0 |
| tranches | `absorb_loss` | 5,702 | 298 | 0 | 0 | 0 |
| tranches | `archivable` | 2,000 | 0 | 0 | 0 | 0 |
| tranches | `credit_loss` | 2,000 | 0 | 0 | 0 | 0 |
| tranches | `exit_converts` | 1,207 | 793 | 0 | 0 | 0 |
| tranches | `exit_request` | 660 | 1,340 | 0 | 0 | 0 |
| tranches | `junior_burn` | 1,824 | 176 | 0 | 0 | 0 |
| tranches | `junior_enter` | 1,442 | 558 | 0 | 0 | 0 |
| tranches | `junior_exit` | 1,314 | 686 | 0 | 0 | 0 |
| tranches | `junior_first_entry` | 846 | 1,154 | 0 | 0 | 0 |
| tranches | `rate_inputs` | 2,000 | 0 | 0 | 0 | 0 |
| tranches | `restriction` | 2,000 | 0 | 0 | 0 | 0 |
| tranches | `seed_entry` | 2,483 | 1,517 | 0 | 0 | 0 |

</details>

## 3. Kani

Kani 0.68.0 with CBMC 6.11.0, on Linux (WSL Ubuntu). `scripts/kani/run_harnesses.sh` runs every harness in one
`cargo kani` run (by default two at a time, with 900 s and 6 GiB per harness). On `8ef241e4`, run on an export of
that commit's tree (`git archive`) with a 1,800 s limit per harness: **77 verified of 77**, 23 minutes of wall
time, 2,279 s of harness time in total (on `f55fc7fd`: the same 77 verified, 1,893 s). "Verified" means: for
every input within the harness's bounds the property holds and the code does not panic, overflow, divide by zero
or index out of bounds. Every `kani::cover!` was reached (29 harnesses have them), so no harness is vacuous. No
harnessed function changed between `f55fc7fd` and `8ef241e4`; the times differ with the load of the machine.

| | Harnesses |
|---|---|
| Full range of their types, or every valid state, no contract stub | 20 |
| Full range, with at least one contract stub | 30 |
| Narrowed operands (each states its bounds) | 27 |
| **Total** | **77** |

A contract stub replaces a function the solver can't handle by any result its specification allows; the harness
is then a proof about the caller, not about the stubbed function. What stands behind each contract:

| Stub | Stands for | Backed by |
|---|---|---|
| `mul_div_rem_contract` (range facts), `mul_div_rem_exact`, `equal_ratio` | `mul_div_rem_u128` | Lean `Dusk.mulDivRem_eq`, `Dusk.mulDivRem_contract`, `Limb.mulDivRem_eq`; Kani `mul_div_rem_u128_meets_its_contract` on the shipped code for operands below 2^5 |
| `div_rem_exact` (`q·d + r = n`, `r < d`), `div_rem_contract` (range facts) | `div_rem_native` | Z3: `div_rem_u64`, `div_rem_digit`, `div_rem_native` exact over the full `u128` domain (`formal/z3/widths.py`); Lean `Limb.divRemNative_eq`; Kani `div_rem_native_never_panics` for every input |
| `widening_mul_contract` | `widening_mul_u64` | Lean `Dusk.wideningMul_eq`; Kani `widening_mul_u64_never_overflows` |
| `taylor_exp_contract` | `taylor_exp` (a factor of at most one) | Lean `Risk.decay_bounds`; Kani `taylor_exp_is_a_bounded_decay_factor` on the shipped code for every exponent callers pass |
| `any_factor` | `fractional_factor` | Lean `Rate.growthFactor_bounds` |
| `any_progress` | `distress_progress_bps` | Lean `Liquidation.progress_le`; Kani `liquidation_progress_is_at_most_the_whole` |
| `any_rate`, `any_potential`, `any_outward` | the divergence fee's uncapped rate, potential and capped search | any result at all; the search's result is proved in Lean (`Divergence.cappedOutward_spec`) and Z3 |
| `any_evolution`, `any_crossing`, `any_verdict`, `any_widths`, `any_wide_ratio`, `small_div_rem` | helpers proved by other harnesses here | the comment at each stub |

Error stubs (in every harness) drop only the message text of an Anchor error: an `Err` is still returned exactly
where the program returns one.

<details>
<summary>All 77 harnesses</summary>

| Harness | Code | Range | Contract stubs (besides the error stubs) | Seconds |
|---|---|---|---|---|
| `asymptotic_rate_is_always_below_one` | `transitions/amm/fees.rs` | full | none | 1.3 |
| `fee_share_cap_rate_is_at_most_one` | `transitions/amm/fees.rs` | full | none | 0.7 |
| `volatility_after_success_stays_capped` | `transitions/amm/fees.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 1.9 |
| `volatility_decay_never_panics` | `transitions/amm/fees.rs` | full | `taylor_exp` → `taylor_exp_contract`, `div_rem_native` → `div_rem_exact` | 2.2 |
| `volatility_decay_never_grows` | `transitions/amm/fees.rs` | narrowed | `taylor_exp` → `taylor_exp_contract`, `div_rem_native` → `div_rem_exact` | 1.9 |
| `effective_rate_exists_below_the_total` | `transitions/amm/fees.rs` | narrowed | none | 1.1 |
| `effective_rate_never_panics` | `transitions/amm/fees.rs` | full | none | 0.8 |
| `base_fee_never_exceeds_half_the_input` | `transitions/amm/fees.rs` | full | none | 0.8 |
| `gross_fee_budget_is_at_most_the_input` | `transitions/amm/fees.rs` | narrowed | none | 26.0 |
| `divergence_marginal_rate_never_fails` | `transitions/amm/fees.rs` | full | `div_rem_native` → `div_rem_exact` | 5.6 |
| `divergence_potential_never_fails` | `transitions/amm/fees.rs` | full | `div_rem_native` → `div_rem_exact` | 47.8 |
| `divergence_threshold_preparation_never_fails` | `transitions/amm/fees.rs` | full | `uncapped_divergence_marginal_rate_raw_nad` → `any_rate`, `uncapped_divergence_state_potential_raw_saturating` → `any_potential`, `capped_divergence_outward_raw` → `any_outward`, `div_rem_native` → `div_rem_exact` | 1.9 |
| `widening_mul_u64_never_overflows` | `math/arithmetic.rs` | full | none | 0.1 |
| `widening_mul_u64_is_the_exact_product` | `math/arithmetic.rs` | narrowed | none | 3.2 |
| `div_rem_native_never_panics` | `math/arithmetic.rs` | full | none | 18.9 |
| `mul_div_rem_u128_meets_its_contract` | `math/arithmetic.rs` | narrowed | none | 42.3 |
| `mul_div_rem_u128_is_exact_beyond_u128` | `math/arithmetic.rs` | narrowed | `div_rem_native` → `div_rem_exact` | 7.9 |
| `ratio_comparison_matches_cross_products` | `math/arithmetic.rs` | narrowed | none | 1.6 |
| `ratio_comparison_fallback_matches_cross_products` | `math/arithmetic.rs` | narrowed | none | 2.7 |
| `rescale_amount_never_panics` | `math/arithmetic.rs` | full | `div_rem_native` → `div_rem_exact` | 2.3 |
| `rescale_amount_rounds_exactly` | `math/arithmetic.rs` | narrowed | none | 0.3 |
| `growth_distribution_never_fails` | `math/arithmetic.rs` | full | `div_rem_native` → `div_rem_exact` | 0.4 |
| `holder_accrual_never_fails` | `math/arithmetic.rs` | full | none | 1.0 |
| `holder_accrual_is_exact` | `math/arithmetic.rs` | narrowed | none | 1.0 |
| `isqrt_is_the_floor_root` | `math/arithmetic.rs` | narrowed | `div_rem_native` → `div_rem_exact` | 18.2 |
| `taylor_exp_is_a_bounded_decay_factor` | `math/arithmetic.rs` | full | `div_rem_native` → `div_rem_exact` | 1159.9 |
| `ceil_div_never_panics` | `math/arithmetic.rs` | full | `div_rem_native` → `div_rem_exact` | 0.5 |
| `rate_evolution_moves_one_way` | `math/borrow_controller.rs` | full | `fractional_factor` → `any_factor`, `mul_div_rem_u128` → `mul_div_rem_contract` | 6.2 |
| `rate_accrual_never_panics` | `math/borrow_controller.rs` | full | `evolve` → `any_evolution`, `half_life_crossing_ms` → `any_crossing`, `mul_div_rem_u128` → `mul_div_rem_contract` | 9.5 |
| `coverage_signal_never_panics` | `math/borrow_controller.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 1.8 |
| `half_life_crossing_counts_whole_doublings` | `math/borrow_controller.rs` | full | `mul_div_rem_u128` → `equal_ratio` | 499.7 |
| `liquidation_close_factor_cap_always_leaves_something` | `state/borrow_position.rs` | full | none | 0.4 |
| `liquidation_close_factor_cap_is_half` | `state/borrow_position.rs` | narrowed | none | 2.9 |
| `liquidation_eligibility_never_panics` | `state/borrow_position.rs` | full | none | 0.3 |
| `liquidation_improvement_is_antisymmetric` | `state/borrow_position.rs` | narrowed | none | 2.0 |
| `liquidation_progress_never_panics` | `state/borrow_position.rs` | full | none | 1.5 |
| `liquidation_progress_is_at_most_the_whole` | `state/borrow_position.rs` | narrowed | none | 2.1 |
| `liquidation_rates_stay_within_their_bands` | `state/borrow_position.rs` | full | `distress_progress_bps` → `any_progress` | 0.6 |
| `liquidation_fee_is_capped_and_never_free` | `state/borrow_position.rs` | full | none | 0.5 |
| `liquidation_fee_cannot_be_split_away` | `state/borrow_position.rs` | narrowed | none | 0.5 |
| `liquidation_loss_allocation_accounts_for_every_atom` | `state/borrow_position.rs` | full | none | 0.8 |
| `health_contribution_replacement_is_exact` | `state/borrow_position.rs` | full | none | 0.7 |
| `interest_settlement_never_underflows` | `transitions/interest_ledger.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 14.9 |
| `interest_settlement_keeps_the_share_within_interest` | `transitions/interest_ledger.rs` | narrowed | `mul_div_rem_u128` → `mul_div_rem_exact` | 4.8 |
| `protocol_share_bound_covers_the_share` | `transitions/interest_ledger.rs` | narrowed | `mul_div_rem_u128` → `mul_div_rem_exact` | 11.3 |
| `protocol_share_bound_never_exceeds_the_unpaid_share` | `transitions/interest_ledger.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 1.2 |
| `split_with_fraction_never_fails_at_bps_rates` | `transitions/interest_ledger.rs` | full | none | 4.1 |
| `split_with_fraction_never_exceeds_the_amount` | `transitions/interest_ledger.rs` | narrowed | `div_rem_native` → `div_rem_exact` | 9.3 |
| `interval_sums_enclose_every_member` | `math/op_gamm/interval.rs` | full | none | 5.1 |
| `interval_scale_and_widen_never_panic` | `math/op_gamm/interval.rs` | full | none | 8.2 |
| `interval_product_never_panics` | `math/op_gamm/interval.rs` | full | `unsigned_ratio_wide` → `any_wide_ratio` | 94.3 |
| `interval_ratio_rounds_as_asked` | `math/op_gamm/interval.rs` | narrowed | `unsigned_ratio_wide` → `any_wide_ratio`, `div_rem_native` → `div_rem_contract` | 0.4 |
| `interval_product_encloses_every_corner` | `math/op_gamm/interval.rs` | narrowed | `unsigned_div_rem` → `small_div_rem` | 21.8 |
| `interval_integer_division_never_panics` | `math/op_gamm/interval.rs` | full | none | 3.0 |
| `ramp_meets_both_announced_curves` | `state/operator.rs` | full | `validate` → `any_verdict`, `sqrt_widths_nad` → `any_widths`, `mul_div_rem_u128` → `mul_div_rem_contract` | 32.2 |
| `ramp_candidate_stays_between_its_endpoints` | `state/operator.rs` | narrowed | `validate` → `any_verdict`, `sqrt_widths_nad` → `any_widths`, `mul_div_rem_u128` → `mul_div_rem_contract` | 46.7 |
| `price_conversions_never_panic` | `math/price.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract`, `div_rem_native` → `div_rem_contract` | 3.2 |
| `price_reciprocal_always_exists` | `math/price.rs` | full | `mul_div_rem_u128` → `mul_div_rem_exact`, `div_rem_native` → `div_rem_contract` | 2.5 |
| `price_value_never_exceeds_the_amount_below_par` | `math/price.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 0.8 |
| `price_from_reserves_is_exact` | `math/price.rs` | narrowed | `widening_mul_u64` → `widening_mul_contract`, `mul_div_rem_u128` → `mul_div_rem_exact`, `div_rem_native` → `div_rem_exact` | 3.6 |
| `protocol_auction_split_conserves_every_atom` | `transitions/revenue.rs` | narrowed | none | 8.8 |
| `carried_bps_share_is_exact` | `transitions/revenue.rs` | narrowed | none | 1.5 |
| `auction_settlement_conserves_the_payment` | `transitions/revenue.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 28.0 |
| `ema_stays_between_its_value_and_the_input` | `math/risk.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract`, `taylor_exp` → `taylor_exp_contract`, `div_rem_native` → `div_rem_exact` | 11.4 |
| `health_never_fails` | `math/risk.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 1.7 |
| `utilization_is_at_most_the_whole` | `math/risk.rs` | full | none | 0.8 |
| `realized_interest_split_never_panics` | `math/risk.rs` | full | none | 1.2 |
| `realized_interest_split_stays_within_each_part` | `math/risk.rs` | narrowed | none | 5.6 |
| `claimable_fee_credit_split_conserves_every_atom` | `transitions/amm/swap.rs` | full | none | 2.6 |
| `claimable_fee_credit_split_stays_within_each_source` | `transitions/amm/swap.rs` | narrowed | none | 9.8 |
| `tranche_loss_burns_junior_shares_only` | `transitions/tranches/tranche_capital.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 10.7 |
| `tranche_exit_conversion_never_underflows` | `transitions/tranches/tranche_capital.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 4.3 |
| `tranche_entry_conserves_reserve_shares` | `transitions/tranches/tranche_capital.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 13.0 |
| `tranche_permanent_entry_conserves_reserve_shares` | `transitions/tranches/tranche_capital.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 8.1 |
| `tranche_creator_seed_never_fails` | `transitions/tranches/tranche_capital.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 2.2 |
| `tranche_archive_test_and_seed_fee_never_fail` | `transitions/tranches/tranche_capital.rs` | full | `mul_div_rem_u128` → `mul_div_rem_contract` | 10.3 |
| `tranche_revenue_split_conserves_every_atom` | `transitions/tranches/tranche_revenue.rs` | narrowed | none | 10.2 |

</details>

## 4. Z3

`formal/z3/widths.py` (Z3 5.5.0), on `8ef241e4`: **2,370 claims in 85 functions, 0 failed** (12 s). Each claim is a cast, shift
or wrapping step of the shipped code whose operands Z3 bounds from the code's own guards; it proves the step drops
nothing. Facts these proofs assume are named in the script: an interval's `lo <= hi`, the Lean digit and product
theorems used by the division proofs, the srLP partition, and the stored EMA remainder's range.

`formal/z3/sites.py` finds every place in `programs/dusk` where a value can change without an error (narrowing
and sign casts, which clippy reports with their types; left shifts; `wrapping_*`, `overflowing_*`, `unchecked_*`;
saturating calls; and a largest or zero value used in place of a result that does not fit), for the default,
production and retirement builds, and compares them with `sites.toml`: on `8ef241e4`, **355 sites in 139
functions, each with a proof or a written reason** (the two price-integrity fixes add no site and change no listed
function). A reason traces every caller: the value never saturates, or a saturated value gives
the same result, or it errs only on the safe side. The check fails on a new site, a changed function or a cited
proof that does not exist.

Not detected by the tool: fallbacks other than zero or the largest value (`checkpoint_oracle_risk_depth`'s
`rescale(..).unwrap_or(current)`, conservative as its comment says), and constants, which carry no fingerprint and
are caught only through their count.

## 5. Coverage check

`formal/coverage.py` lists every function of the three programs that rounds (divides, takes a remainder or a root,
or calls a helper that does) and compares it with `coverage.toml`, which names the theorems, harnesses or reason
covering each, or the gap nothing covers, and checks that every theorem named in `formal/*.md` exists.

The table was written for `89e25446` and is re-recorded for `8ef241e4`. Against the old table the code had 35 new
rounding functions, 65 whose code changed, 19 that no longer round (removed, renamed, or left without a division,
such as the compounding paths and the hLP canonical-debt helpers) and 10 entries citing theorems retired with the
hLP port. Each new and changed function was read against the Lean models, the recorders that call it and the Kani
harnesses: a theorem is cited only where its model follows the function's current code, a harness only where it
runs the function's rounding without stubbing it. What nothing covers is written down in a new `gap` field rather
than behind a reason. The pattern that finds rounding steps now matches `Rounding::` only as a whole word: the
type `SettlementRounding` had been counted as three rounding steps, in two functions that have no other.

**Result on `8ef241e4`: the check passes. 309 rounding functions: 259 with a Lean model, 3 with Kani alone, 37
that need neither (previews, constants, values nothing reads back), and 10 that nothing covers. 29 entries state
a gap** (`coverage.py --gaps` lists them); every document in `formal/` names only existing theorems.

The 10 that nothing covers:

| Function | What is missing |
|---|---|
| `interval.rs` `ratio` | its model calls the model of the replaced `unsigned_ratio`; no theorem ties `unsigned_div_rem` to it (tested by the `interval_ratio` recordings) |
| `engine.rs` `hlp_exact_nav` | no model; the entry model takes the exact values as inputs, computed by the recorder with this function |
| `engine.rs` `hlp_funding_on_basis` | no model; only instruction handlers and a preview call it, so no recorder runs it |
| `engine.rs` `prepare_concentrated_hlp_transition` | no theorem for the output's one-atom rounding carry (the rebuild it hands on is modelled) |
| `engine.rs` `recognized_hlp_residual_exposure` | no theorem for its tolerance (the open entry post-check theorem, section 7) |
| `flash.rs` `hlp_flash_claims_nad` | no model; the rescue model takes the claims as inputs (a frozen vault's EMA point, the pro-rata floor) |
| `rounding.rs` `trade_rounding` | no model; the trade model takes each vault's rounding as an input (section 7) |
| `liquidity/mod.rs` `scale_hlp_pricing_point` | no model, and no recorder reaches its rounding (recorded deposits and exits price the whole inventory) |
| `tranche_income.rs` `sure_senior_swap_fee` | no model or harness; the bound it relies on follows from `Revenue.bpsShare_exact` but is not stated |
| `fee/execute.rs` `pay_shares` (order program) | no model of the executor's share; needs instruction accounts, so no recorder can call it |
| `liquidity/mod.rs` `hlp_residual_pending` | a gate, not a value: no model of its tolerance (one share's claim, rounded up, and an atom); tested: unprefixed srLP moves are refused exactly while a rebuild is pending, and a rebuild leaves none pending |
| `liquidity/mod.rs` `srlp_exchange_rate_nad` | a preview of the ordinary book per share; no model; tested against what an exit given the hLP prefix pays |

**Liveness round (2026-12-27).** srLP moves beside a pending vault residual now rebuild the vaults first (given
the hLP prefix) or are refused, and a terminal close rebuilds the surviving vault or leaves the close to a flash
close (AUDIT_CLOSEOUT LV-02, LV-05, NM-R1). The rebuild is the swap's (`prepare_concentrated_hlp_transition_at_current_state`,
modelled); the gate and the close's refusal add no rounding of their own. `Dusk.Terminal.close` models the close
up to its loss, so the `terminal_close` recordings leave out closes that go on to rebuild a survivor or are
refused for a flash close (724 of the 789 recorded before); those are tested in the price-integrity suite. The
renamed entries (`preview_add_liquidity_with`, `remove_liquidity_with`, `compound_junior_seed_with`,
`settle_junior_archive_residual_with`) keep their theorems: test helpers under the old names call them with the
prefix off, and the recorders reach them through those.

The two 2.1.0 fixes (`release_protected_recenter_reserves`, `keep_hlp_exit_pricing_point`) do not round
themselves: they keep the priced point through `preserve_hlp_pricing_point`, whose only rounding is
`within_inventory` (the point scaled down its price ray), modelled by `Refill.within` with `Refill.within_spec`,
unchanged since `89e25446`; an exit whose point was scaled then refits the curve (`fit_concentrated_curve`,
covered by the native-curve models). That those instructions keep the price is tested over whole instructions
([PRICE_INTEGRITY.md](PRICE_INTEGRITY.md)), not proved. `scale_hlp_pricing_point`, in the table above, is the
scaling of the point on an LP deposit or withdrawal.

The 19 covered in part, each with its gap in the table:

- **Steps of the limb-era helpers without a model of their own.** `div_floor_ceil_i64`, `unsigned_div_rem` and
  `rounded_ratio` have Kani harnesses (no panic; the Q56 path on small operands) but no theorem for their result;
  through them `divide_integer` (its `i64` path) and `price_ema` (its floor step, and a remainder rounding equal to
  the model's but not proved equal). `ceil_div` returns the floor of `(a + b - 1) / b` exactly, and no theorem
  states that this is the model's `cdiv`.
- **The borrow controller's early stop.** `half_life_crossing_ms` returns `elapsed + 1` once the crossing passes
  the interval, and `accrue_risk_rate` passes the elapsed time; no model has the stop (the `risk_rate` recordings
  run it, Kani `half_life_crossing_counts_whole_doublings` runs its ceiling step).
- **Values no recording reads.** The ceiling's loss record (`apply_concentrated_curve_parameter_update`,
  `checkpoint_oracle_risk_depth`; modelled only by the transcription `Clamps.checkpoint`), the protocol and LP parts
  of a swap fee (`record_swap_fee_allocation`), and the floor of the protocol's part in `kept_lp_fee`.
- **hLP.** `deposit_single_sided` (the entry's own rebuild and its post-check, section 7), `settle_hlp_equity`
  (whether the recorders reach a short vault's `equity / 2` test is unmeasured; with forfeited receipts their part
  of the leftover is not bounded by `Settlement.outside_lt`), `price_hlp_flash_recovery` (the frozen vault's price
  band; the full-close recordings do not write the rounding allowance, section 2.2), `hlp_rounding_atoms` (modelled
  by `Recovery.roundingAtoms`, which rounds up, `Recovery.roundingAtoms_covers`, but no recording compares the two,
  and no theorem says a rebuild leaves a vault's gap within the allowance) and `settlement_rounding_atoms` (the
  case paid in the other token).
- **Known model gaps.** `require_position_initial_leverage_health` charges a transfer fee per credit where the
  model charges one; `preview_add_liquidity` on a pool reset to its locked shares is neither modelled nor recorded.

`run` (how much of a function's rounding the recorders run) was measured with `coverage.py --measure` on
`89e25446` and is not measured again here: the Windows toolchain used has no `llvm-tools`. For the new functions it
is set by reading which recorders call them, and `settle_hlp_equity` is marked `partly` until a measurement shows
otherwise. "The recorders run all the rounding of 249 of the 259" rests on that.

## 6. Evidence register

| Evidence | Meaning | What has it |
|---|---|---|
| **Proved** (Lean) | for every input meeting the theorem's conditions, of the model | the 2,285 theorems; the model's tie to the Rust is the differential (tested) |
| **Proved** (Kani, full range) | of the compiled Rust, for every value of the types or every valid state | 20 harnesses without stubs; 30 more given their contracts, each contract backed by Lean or Z3 |
| **Proved** (Z3) | of the Rust as transcribed into each Z3 model, under the facts the script names | 2,370 width claims; 355 sites by proof or written reason |
| **Bounded** (Kani, narrowed) | of the compiled Rust, within the stated operand bounds only | 27 harnesses |
| **Tested** | on the recorded or generated inputs only | model against code (2.9 million calls on four seeds and the newest models on four seeds, 0 different); the whole-instruction price-integrity property ([PRICE_INTEGRITY.md](PRICE_INTEGRITY.md)); the unit suites |
| **Assumed** | stated, not checked by any tool here | the models of code no recorder can call (the arithmetic inside the order program's handlers, `realized_referral_protocol`) follow the code by reading; the clamp models other than `decay_nad` and the rounding allowance's model (`Recovery.roundingAtoms`) are line-by-line transcriptions, not recorded; the Z3 facts named in `widths.py`; spot elasticity at most one (argued in PRICE_INTEGRITY.md) |
| **Not covered** | no theorem, harness or reason | the 10 rounding functions and 19 partial gaps the coverage table states (section 5) |

## 7. What is not covered

- **Account, signer and owner checks, PDAs, CPI, token-program behaviour** (Token and Token-2022 transfers, fees,
  hooks), and the instruction handlers around the arithmetic.
- **Compute.** Nothing here bounds compute units; compute is measured by the LiteSVM suite and its baselines.
- **Economic design.** The theorems show the code does what its documents say, not that what they say is wise.
  The hLP specification records where documents disagree or are silent (`SPEC-hlp.md`, section 7).
- **Oracle truth.** If reports lie, nothing here helps; `Feed.observe_covers` assumes the true price is within the
  report's own band.
- **Whole instructions.** The price-integrity property across whole instructions is tested, not proved: its
  components are proved of models, and their composition over real handlers is tested on random markets
  ([PRICE_INTEGRITY.md](PRICE_INTEGRITY.md), section 7).
- **Model gaps.** The rescue's EMA band and an admission's second transfer fee are not in the models; the trade
  model takes each vault's settlement rounding as an input rather than computing it from prices and the EMA;
  `Hedge.State` keeps carry and cover fields that the program now always holds at zero. The full-close rescue
  recordings do not write the rounding allowance, so the comparison runs at an allowance of 0 (section 2.2).
- **Open theorems.** No theorem yet says that an entry's post-check never refuses a vault the settlement left
  (`hlp_settlement_rounding_nad`), or ties the exact NAV to the settlement's valuation (which would turn H-1's
  measured bound into a proof). Whether a trade's settlement payment, valued at its start price or the EMA, covers
  what the rebuild leaves after a large move is open (`SPEC-hlp.md`, S-3).
- **Kani** says nothing outside a narrowed harness's bounds, and a stubbed harness says nothing about the stubbed
  function. `price_ema` and `Price::sqrt` have no Kani harness (their Lean models are proved; two steps of
  `price_ema` are tied to its model only by the recorders, section 5).
- **Rounding functions nothing covers.** The coverage table names 12, and 19 more covered only in part
  (section 5); its `run` field is not measured again on this code.

## 8. Findings

Findings from the formal verification, and their status on this code. IDs match
[AUDIT_CLOSEOUT.md](AUDIT_CLOSEOUT.md) where a finding is recorded there.

| ID | Severity | Finding | Status |
|---|---|---|---|
| F1 | Low | The hLP debt certificate could fail after interest accrued. | Fixed before this upgrade (live). |
| F2 | None | `taylor_exp` panics for `i64::MIN`; every caller clamps first. | No action. |
| F3 | None | `ceil_div` returns no result when `a + b - 1` overflows, at the top of `u128`. | No action. |
| F4 | Info | Comments said the 1 bps minimum fee covers every round trip; true only within the sampled band widths. | Corrected (AUDIT_CLOSEOUT). |
| F5 | Low | The oracle-guided curve could skip the band holding a point at extreme prices and accept a losing swap. | Fixed (AUDIT_CLOSEOUT); the model ports the fix (`Interval.ratioOfProducts`, `Oracle.Stored.coordinate`), 0 differences. |
| F6 | Low | Settling the hedge moved up to about an atom per token per swap from ordinary LPs to the vaults. | Replaced by the redesigned settlement: trades and entries pay the settlement rounding, proved booked once (`Trade.run_accounts`); open points S-3 and H-3 below. |
| F7 | Low | hLP deposits refused with `HlpSettlementUnavailable`. | The code it described is removed; the residual test it was built on is retired (`CLAIMS-hlp.md`). |
| F8 | Low | Some hLP exits reverted when the borrowed token was very cheap. | Fixed (AUDIT_CLOSEOUT); modelled in `Exit.sell`, 0 differences. |
| F9 | Low | A large write-off or liquidation is refused (`InsufficientLiquidity`) when its loss would leave no ordinary inventory or a negative vault equity, for example while a vault borrows the same token; nothing is lost, the last insolvent position waits. The current differential models the refusals. | Owner retained refusal and retry on 2026-12-28. |
| F10 | Low | Oracle-guided swaps could run out of compute when the cash was gone. | The funding carry it depended on is removed; not re-measured here. |
| Bucket, vault D and E | Low | A deposit into a full recenter bucket got too little; full buckets and loss-making liquidations cost vaults more than their share. | Fixed before this verification (`3445040f`); the promise test re-run on the upgrade branch traced every remaining row (AUDIT_CLOSEOUT: PT-3 and PT-4 are test-model artefacts, PT-4E is open). |
| DOC-1, DOC-2, DOC-3 | Info | Documents disagree on what one operation may cost a vault, on whether a failed vault's loss can reach LP principal, and on statements that don't always hold with vaults. | Open: owner decision. |
| FO-03 | Low (liveness) | The fee order's swap rounding allowance of eight units fell short where a token has the market's full amount precision (proved counterexample `FeeOrder.allowance_short`). | Fixed: twelve units, proved sufficient (`FeeOrder.allowance_twelve`; AUDIT_CLOSEOUT). |
| H-1 | Low | An hLP entry's own rebuild keeps the equity whose opposite claim is floored to a market unit, and drops the forfeited receipts' share of the leftover, so the entrant is credited slightly less than its backing; ordinary LPs gain it, holders keep exactly theirs. Worst seed-1 case 1.7e-6 of a deposit; 5e-4 with an eighth of receipts forfeited. | Open: owner decision (`SPEC-hlp.md`, section 8). |
| TF1 | Low (liveness) | A solvent vault's terminal flash wind-down requires borrowed-side cash of at least its surplus, even if no transfer spends it at this step. | Owner retained this cash requirement on 2026-12-28. |
| H-2 | Info | A vault may keep a debt above its shares' claim by less than the claim of the shares it gave up; "never owes more than it holds" holds in value. | Proved bound (`Settlement.Input.settle_debt_le`); documented in `SPEC-hlp.md`. |
| H-3 | To measure | `VALUATION_UNITS` counts the opposite claim's lost unit as a target unit; where an opposite unit is worth more than a target atom, a trade's rounding payment may not cover its rebuild. | Open: not yet measured. |
| R-4 | Info | The executable spot moves by the curve fit's rounding (at most 2.6e-15 relative observed) across a rescue settle. | Documented in `SPEC-hlp.md`. |
| E-4 | Info | With forfeited receipts, an entrant gets back less of the waiting fees than it paid for; the holders keep it. | Documented in `SPEC-hlp.md`. |
| — | Info | `less_bps` in the order program is documented as "rounded down", but the minimum it gives rounds up (`FeeOrder.lessBps_bounds`), so it can be one atom higher than the comment says. | Open: comment to correct. |
| — | Info | The breaker's cap check on the 75% lane may accept a level one unit (a billionth of an atom) above the limit users are shown. | Proved and documented (`Outflow.over_of_limit`); the claim was restated. |
| — | Info (model) | The full-close rescue model `Recovery.terminalQuote` takes the discount on the gap less the write-off exemption; the program (`price_hlp_flash_recovery`) also takes off the rounding allowance first, so its discount is at most the model's. No recorded close showed the difference. `Recovery.terminalQuote_pays` (a close pays at least 95% of the collateral's reference value) uses only a discount of at most 500 bps, so it holds for the program. Found by the coverage re-check on `8ef241e4`. | Fixed: the model takes `exempt + rounding` off the gap, as the program does, with the allowance modelled as `Recovery.roundingAtoms` (rounded up); `terminalQuote_pays` restated and proved; added `terminalQuote_within` (a gap within the exemption and the allowance earns no discount) and `terminalQuote_allowance` (a larger allowance never raises the discount nor lowers the payment). The recorder does not write the allowance yet (section 2.2). |
| LV-03 | Low | An hLP exit sold its vault's residual on the curve, so it was paid less than after a dust swap (up to 195 bps). | Fixed: with an ordinary book the residual is exchanged at the mark; modelled in `Exit.settleMark`, which the differential checks (1,687 native and 1,677 guided exits, 0 different), with `Exit.settleMark_kept` (those who stay keep their part at any price between the mark's bounds). The curve-sale model (`Exit.settle`, `Exit.exit_kept`) stays for exits without a book, which the recorders no longer reach (coverage gap). srLP moves priced on the ordinary book (LV-01) have no Lean model (coverage gap). |

The whole-instruction price-integrity tests found two violations (a ramp step to CPMM releasing the recenter
bucket at a price jump, and an hLP exit before the rebuilding swap); both are fixed in 2.1.0 and described in
[PRICE_INTEGRITY.md](PRICE_INTEGRITY.md), section 8. Z3 and Kani found no defect in the program on `8ef241e4`;
the Z3 site finder's own detection of a trailing `.unwrap_or(0);` was fixed, and the two sites it then found are
reasoned.

## 9. Retired and restated results

- **hLP settlement** (redesigned in `3b83a06e` and later: exact NAV, settlement rounding paid by trades and
  entries, equity-first settlement, leftovers as holders' interest). 54 statements about removed code were retired
  or replaced and 46 added (`formal/CLAIMS-hlp.md` names each): the canonical-debt settlement and its "ordinary LPs
  lose less than `1 + d` atoms" bounds, the debt-step choice and `Ownership` reconstruction, the entry residual test
  with one debt step, and the compounded and one-token fee paths of the trade model. Restated, each with its reason
  in the module summary: the rescue quote (the payment clears a shortfall at the reference and buys collateral at
  the higher release price, so it is credited at most at its reference worth), `Hedge.rescue_fair`,
  `Hedge.rescue_settles`, the trade theorems, the oracle coordinate theorems (stronger: enclose or refuse), and
  `Exit.settle_swap`.
- **Compounding** was removed from the program: `Native.Compounded` and `Accounting/Compound.lean` remain as true
  theorems about a path that no longer ships; the two Kani compounding harnesses were removed.
- **Division.** The earlier models of the software division (`Dusk.divRemNative`, `Dusk.mulDivRem`) stay, as the
  specification the new limb division is proved equal to.
- **Kani.** Ten harnesses that timed out on the rewritten long division now use the exact-division contract,
  which Z3 proves the shipped division meets; full-width Kani equivalence harnesses for the division did not
  finish within 30 minutes and were replaced by that proof. `divergence_threshold_search_terminates` became
  `divergence_threshold_preparation_never_fails`: the search's range grew from 2^16 to 2^48, so its result is
  abstracted (its 48 halvings and result are proved in Lean and Z3).
- **Z3.** Four listed functions no longer exist (compounding fee, recenter credit, canonical debt, the old flash
  quote) and their three proofs were removed; the flash proof moved to `price_hlp_flash_recovery`.
- **Outflow.** `Outflow.over_iff` was restated for exits only, since it is false on the 75% lane (above).
- **Coverage table.** Re-recorded for `8ef241e4` (section 5): the entries of the 19 functions that no longer
  round are gone, and citations that no longer describe the code were removed or replaced: the retired hLP
  theorems (`Entry` residual and settled reads, the carry and `Hedge.End` loss bounds), the compounding and
  remainder-scaling models (`Compound.settle`, `Refill.kept_claimable`, `Refill.scaleRest`), and the model of the
  replaced `unsigned_ratio` where the code no longer calls it.
- **Full-close rescue.** `Recovery.terminalQuote` takes the rounding allowance as an argument and off the gap
  before the discount, as the program does (section 8). `Recovery.terminalQuote_pays` is restated with that
  argument, its statement otherwise unchanged; `roundingAtoms_covers`, `terminal_anti`,
  `terminalQuote_discount_le`, `terminalQuote_within` and `terminalQuote_allowance` are added (2,279 theorems
  before, 2,284 after). The coverage table now cites them for `price_hlp_flash_recovery` and
  `hlp_rounding_atoms`.

## 10. Reproducing

Tools: Lean 4.35.0 and Mathlib `v4.35.0` (through `elan`; `formal/lean/lean-toolchain`), Kani 0.68.0 (Linux or
macOS), Python 3.11 or later with `z3-solver` 5.5.0, and the Rust toolchain the repository builds with. All
commands run from the repository root unless they `cd`.

```bash
# Lean: build, then audit every theorem. `lake exe cache get` fetches Mathlib's prebuilt files
# (several GB); without it the first build takes hours.
cd formal/lean
lake exe cache get
lake build
lake env lean Audit.lean            # prints "2285 theorems checked"; fails on sorry, an extra axiom or native evaluation
cd ../..

# Recorders: 33 ignored tests write one file each (33 files, about 100 MB).
mkdir -p target/formal && export DUSK_VECTOR_DIR=$PWD/target/formal DUSK_VECTOR_SEED=1
export RUST_MIN_STACK=67108864
cargo test -p dusk -p leverage_delegate --lib formal -- --ignored

# Compare with the models. Differential.lean counts a line it has no model for as a failure, so the three
# newest recordings go to DifferentialNew.lean. Both exit with 1 if anything differs.
cd formal/lean
lake env lean --run Differential.lean $(ls "$DUSK_VECTOR_DIR"/*.txt | grep -vE '/(limb|divergence|fee_math)\.txt$')
lake env lean --run DifferentialNew.lean "$DUSK_VECTOR_DIR"/{limb,divergence,fee_math}.txt
cd ../..

# Z3 and the site and coverage checks (sites.py runs clippy three times).
pip install z3-solver==5.5.0
python3 formal/z3/widths.py         # 2370 claims in 85 functions proved, 0 failed
python3 formal/z3/sites.py          # 355 sites in 139 functions, each with a proof or a reason
python3 formal/coverage.py          # 313 functions: 260 with a Lean model, ... 13 not covered; 35 entries state a gap
python3 formal/coverage.py --gaps   # lists the 29 gaps of section 5

# Kani (Linux or macOS): cargo install --locked kani-verifier && cargo kani setup
JOBS=2 LIMIT=900 scripts/kani/run_harnesses.sh    # writes target/kani/harnesses.tsv; 77 verified
```

- `DUSK_VECTOR_SEED` (2, 3, 4) records the other seeds of section 2.2, and `DUSK_VECTOR_SCALE` records more lines
  per kind. `Differential.lean --rejections` prints examples of the lines only the program refuses.
- The recordings are deterministic: the same seed on the same code gives the same bytes.
- `scripts/kani/run_harnesses.sh <harness>...` runs single harnesses; `MEMORY` sets the per-process limit in KiB.

### Windows

- **Lean:** use `elan` for Windows and keep the Lean project on a short path (copy `formal/lean` to, say,
  `C:/lean`): Mathlib's build paths are long and break under a deep checkout path. The runners take absolute paths
  to the recordings.
- **Kani** does not run on Windows; run it in WSL (Ubuntu) on a copy of the repository on the Linux file system.
- **Python:** set `PYTHONUTF8=1`. `sites.py --record` and `coverage.py --record` write CRLF on Windows; convert
  the tables back to LF before committing.
- **Recorders:** set `RUST_MIN_STACK=67108864`, as the repository's other test commands do.

## 11. Release binaries and checks on this commit

Every hook is `#[cfg(test)]` or `#[cfg(kani)]`, and `Cargo.toml` gains only Kani metadata and a `check-cfg` entry
for `cfg(kani)`. Checked on `f55fc7fd` by building `dusk` for SBF (`anchor build -p dusk --no-idl -- --arch v3`,
default features, a fixed `GIT_REV`) in one checkout without the suite and then with it: the two `dusk.so` files
are byte-identical. (Builds in different checkouts differ in the panic-location paths rustc embeds, so the
comparison is made in one checkout.) The hooks are unchanged since; this comparison was not repeated on
`8ef241e4`.

On the liveness round (uncommitted on `0827da58`, then committed): recorders 33 passed (`hlp`, `rescue` and
`terminal` recordings change with the rebuilds); Lean 2,285 theorems checked; differentials 740,970 and 120,087
calls, 0 different; Z3 2,370 claims proved, 355 sites in 139 functions each with a proof or a reason; coverage
313 functions, 13 not covered, 35 gaps. Kani was not run again (no harnessed function changed).

Repository checks with the suite in place, on `8ef241e4`:

| Check | Result |
|---|---|
| Recorders (`cargo test -p dusk -p leverage_delegate --lib formal -- --ignored`, seed 1) | 33 passed; the 33 recordings are byte-identical to the ones of `f55fc7fd` |
| `cargo test -p dusk --lib`, default and `production` features | 1,099 passed each; 35 ignored (the 31 recorders and 4 others) |
| `cargo test -p leverage_delegate` | 29 passed; 2 ignored (the recorders) |
| `cargo fmt --all -- --check`, `yarn check:code-shape`, `yarn check:hygiene`, `yarn check:clippy` | pass |
| `anchor build -p dusk --no-idl -- --arch v3`, `anchor build -p leverage_delegate --no-idl -- --arch v3` | built; `dusk.so` with no stack-frame errors |
| LiteSVM suite (`tests/v2-final-smoke.test.ts`, complete compute baselines required) | 224 passing |
| `yarn check:release` | 31 passed |
| `npm run check-idl-current --prefix packages/dusk-sdk`, SDK typecheck and `test:previews` | pass (after rebuilding the IDL at 2.1.0); 179 passed |
| `lake build`, `lake env lean Audit.lean` | 104 modules built; 2,285 theorems checked (after the hLP exit at the mark, section 8; 2,284 before it, 2,279 before the full-close model fix) |
| `Differential.lean`, `DifferentialNew.lean` (seed 1) | 741,035 and 120,087 calls, 0 different (the same when run again after the full-close model fix) |
| `formal/z3/widths.py`, `formal/z3/sites.py` | 2,370 claims proved, 0 failed; 355 sites in 139 functions, each with a proof or a reason |
| `formal/coverage.py` | passes: 311 functions, 11 not covered, 32 entries state a gap (section 5); no document names a missing theorem |
| `scripts/kani/run_harnesses.sh` (Linux) | 77 verified of 77 |
