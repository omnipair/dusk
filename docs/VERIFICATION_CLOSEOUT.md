# Historical verification closeout at `0827da58`

See [the updated results on `218e2c81`](VERIFICATION_CURRENT.md) for the rerun. Commands and counts below belong to the previous snapshot.

**Hold release sign-off.** This local review uses the production tree at
`0827da582ec45cc1174a26f9f5874765da619f35` with local verification changes. No program logic, accounts, fees or authority rules changed.
The evidence identifies that working tree by file hashes. Rerun on the eventual
clean release candidate. The historical report for `8ef241e4` describes an earlier
pricing implementation.

**Second local pass.** The new recorder and Lean guards account for 3,135 of
3,188 previously asymmetric refusals. The same 53 cases remain open. All
3,439,396 recorded Rust outcomes are unchanged, including errors and panics.
The three equal-gross price checks still fail. The sections below describe
the current working tree.

**Settlement follow-up.** The [19-case review](SETTLEMENT_REVIEW.md)
identifies a stale price read, two likely freeze-order gaps, seven justified
guard refusals and nine synthetic wind-down cases. These remain in the
primary comparison. Dedicated local replays and 13 additional Lean results
cover the diagnostic arithmetic. The prior Rust, Kani, Z3 and LiteSVM
suite results below were reused for this follow-up.

## What the price proof covers

[Integrity.lean](../formal/lean/Dusk/Curve/Integrity.lean) is in the default build and
the axiom audit. For live points with positive coordinates the model computes a
successor from the pre-state, authorized event and a policy fixed before the trace.

* **PROVED — MODEL**. Exact accounting preserves every deterministic read of the
  modeled state. A loss clips the priced point to available inventory, never increases
  either coordinate, and preserves center, shape and report. This composes over
  arbitrarily long passive traces. `liquidation` applies the bound to the modeled
  sale endpoint, including cases where the loss must shrink it.
* **PROVED — MODEL**. For a clipped point (x′, y′), the absolute change of y/x is
  at most max(x,y)/(x x′), with zero charge for an unchanged point.
  `both_quotes` bounds ideal constant-product output for every net trade size
  in both directions. The error term follows from integer flooring. It does
  not include a fee calculation or a concentrated-curve fit.
* **PROVED — MODEL**. `observed_integrity` sums authorized changes and error
  allowances separately over any finite live trace. Its concrete instance
  `trace_integrity` is the reserve ratio. The general reader requires a proof
  of its local stability. Charges can accumulate. No fixed global epsilon was
  established for unbounded traces.
* **PROVED — MODEL**. Share scaling now receives zero authorized movement.
  Previously the predicted delta included its entire modeled price change.
  `shares_factor` decomposes it into a common scale with two independently floored
  axes and an inventory clip. Each step has its own cross-product bound.
  `single` and `observed_integrity` use their sum even on interleaved traces.
  The generic reader must supply both clip and scale stability.
* **PROVED — MODEL**. [Proceeds](../formal/lean/Dusk/Curve/Proceeds.lean)
  extends the constant-product result to whole output atoms, both directions,
  and any finite sequence of live loss clips. For a fresh probe at each end,
  `gross_atoms` bounds the increase in trader proceeds by the change in bonus
  plus one rounded allowance. The allowance sums the clip budgets at the
  original net input, adds the signed effect of changing the input charges
  at the final curve and rounds up once in output atoms, with a floor of zero.
  It never reads either observed output. This is a bound on endpoint probes,
  not a series of executed trades.
* **PROVED — MODEL**. If the post-quote bonus follows the recovery model,
  `recovery_proceeds` caps it by vault equity and one nineteenth of the matched
  input value. `exempt_writeoff` shows that adding the same amount to debt and
  its exemption cannot change the bonus with every other input fixed. It
  does not establish that withdrawals leave the hedge claim unchanged.
* **ASSUMED / OPEN**. Application code must supply the correct trade, controller,
  schedule, origin of funding and report policies and refine every action.
  Share moves use the specified owner scale and clipping. A full share move can
  have implementation-specific rounding. The model does not independently
  implement every hLP rehedge, account cache, lifecycle boundary or Oracle
  solver. Wiped-market observations, initialization and relaunch remain tests.
  A concentrated or guided executable-price theorem still needs the local
  stability proof for its reader and the cache correspondence.

### What execution showed

The [Rust tests](../programs/dusk/src/tests/transitions/price_integrity.rs)
capture the prepared point before debt removal. The loss may clip this point,
then the vault rebuild can shrink depth further. The final point must fit its
inventory, remain on the prepared ray within the existing allowance, and grow
on neither axis. A separate plain sale checks the price. The prepared endpoint
itself comes from Rust, which leaves an independent rehedge model open.

The ordinary test run passed 34 tests. In six runs of 120 generated markets per
test family, the sale comparison reached **397 active-hLP positive write-offs**
across the seeds. This count includes each generated case once across the two
measurement modes. Emergency and external flash losses each had 5,760 matched
quote probes. One hLP withdrawal lost an executable quote. The original output
was 910,008,254 atoms and only 864,067,505 cash atoms remained. A fresh preparation
returned `InsufficientLiquidity`. This explains the observed loss of availability
and establishes no universal liveness guarantee.

**Three gross-input interleavings still fail.** The original assertions remain
the default. No tolerance was increased. The table reports the first failed
assertion in each affected run. Other assertions after it may not have executed.

| Seed | Operation | Observation at equal gross input |
|---|---|---|
| 1 | External flash | A one-atom fee decrease increased net input by one atom. Output rose by 19 atoms despite lower depth. Spot was unchanged. |
| 2 | Direct burn | The settlement charge fell from one atom to zero. Output changed by 999,773 atoms against a 999,772 allowance. The point and spot were unchanged. |
| 4 | srLP withdrawal | The same net input got a 10,098-atom recovery bonus. Gross output rose 10,056 atoms. Curve-only output fell 42 atoms. |

[Three Lean witnesses](../formal/lean/Dusk/Curve/ProceedsCases.lean) check the
recorded arithmetic. At identical net inputs the pre-bonus changes were
−8, 0 and −42 output atoms. In seed 1 the floor intersection and both constant-
product quotes are reproduced, including a 27-atom increase for the extra input
atom at the final point. Seed 2 checks the change in settlement charge and the
one-atom excess over the old allowance. Its guided outputs are observations.
Seed 4 checks both constant-product quotes and the recovery formula from
observed inputs. These examples do not decide whether the policy should
authorize those fee, charge or bonus changes.

The second run uses `PI_EQUAL_NET=1`. It requires two executable quotes at the
same exact fee-adjusted input, checks the input decomposition, subtracts the
explicit recovery payout and removes the extra settlement-rounding tolerance.
It fails if an exact match cannot be witnessed. All 204 test invocations
passed. These results support separate requirements for curve depth and trader
proceeds. They do not establish the stronger gross-output promise. Decide whether
an explicitly funded bonus or fee change may raise total proceeds. If allowed,
require independent verification of each charge and bonus before changing the
gross assertion. If forbidden, the pricing policy needs a separate review.

## Independent comparisons

[The main comparator](../formal/lean/Differential.lean) and
[the supplemental comparator](../formal/lean/DifferentialNew.lean) compared
four deterministic seeds. Recorded rows include refusals, out-of-domain values
and overlapping helper checks. They are not counts of independent transactions.

| Main comparison | Seed 1 | Seed 2 | Seed 3 | Seed 4 | Total |
|---|---:|---:|---:|---:|---:|
| Equal | 648,728 | 647,378 | 647,226 | 647,626 | 2,590,958 |
| Both rejected | 92,169 | 91,560 | 91,970 | 92,001 | 367,700 |
| Equal outside theorem conditions | 126 | 109 | 108 | 120 | 463 |
| Rust alone refused | 12 | 16 | 13 | 12 | 53 |
| Different returned values | 0 | 0 | 0 | 0 | 0 |

The supplemental comparison matched 480,222 rows. Together they cover
3,439,396 rows and 226 distinct family names. The [sensitivity run](../formal/sensitivity.py)
kept file-local curve context, first replayed unchanged controls and then
changed each output position of a representative successful row per observed
shape. It detected all 1,163 changes, including the 25 rescue outputs and six
entry outputs. This tests sensitivity to output mutations. It does not prove
that each input influences the result or that the models are correct.

[Ten negative controls](../formal/input_controls.py) first replay unchanged
successes and then change their inputs. Lean detected all ten. They cover
the two sale credits, both outstanding credits, initialized zero prices,
the reference read and the directional price bands. These are targeted
boundary checks. They do not demonstrate full input independence.

* **DIFFERENTIAL — partial rescue**. All 501 `rescue_settled_v2` rows matched.
  The [recorder](../programs/dusk/src/tests/formal/rescue.rs) separates the
  begin observations from the market immediately before settlement, allowing
  an intervening trade. Lean derives the discount, payment, resumed equity,
  signed book changes, ownership, debt and rebuild. [RescueBook.lean](../formal/lean/Dusk/Accounting/RescueBook.lean)
  proves conservation and uniqueness of the two books given the agreed equity.
  Claim and risk observations, protocol share, rounding and settlement mark
  remain trusted. Several outcomes are from the checked Rust reconstruction
  plan. The recorder selects partial rescues capable of replay. It does not
  prove reachability or predict the intervening trade.
* **DIFFERENTIAL — hLP entry**. All 5,764 `entry_v2` rows matched. Lean recomputes
  the premium, backing, both NAVs, fee value and mint from balances, shares and
  indexed debts. The [recorder](../programs/dusk/src/tests/formal/hlp.rs) still
  supplies post-entry balances, mark, precision, rounding and leftover. This
  verifies valuation and minting conditional on the observed rebuild.
* **OPEN**. The inventory contains arities for all 226 families, syntactic
  parameter names for 205, and field provenance for six versioned families.
  Settlement, position trades, leverage, exits, the breaker and fee orders
  still need the full provenance review. An underscore or a matching value
  alone is insufficient evidence of semantic independence.

### Refusals and liveness

[The migration check](../formal/review_replay.py) matched all 132 recorded files
in order against the saved pre-change evidence. It requires byte-identical Rust
results, preserves the debt sampling boundary, checks each recomputed fee
credit and rejects any new asymmetric refusal with multiplicity. The five
remaining families have the same per-family refusal hashes as before.

| Prior Rust-only rows now rejected by both | Reason |
|---:|---|
| 2,562 | Checked integer ranges for retention (2,350), hLP exits (147), entry prices (22), hedge reconstruction (16), kept points (14), reference geometry (8), interest splits (3) and signed Q56 ratios (2). These checks model specific machine limits. They do not constitute an overflow proof. |
| 466 | Full withdrawal would leave outstanding credits with zero supply. The fixture supplies both credited balances. A full withdrawal without residual balances can succeed. |
| 54 | Frozen rescue price checks use both directional EMAs. The quote vault requires both bands and the base vault requires only the base band. Risk snapshots still come from Rust. |
| 46 | The position and other collateral incur separate transfer fees. Combining them overstated joint credit by 1,000 atoms in 43 cases and one atom in three cases. Lean computes both amounts and their depth scaling. Rust still supplies closeout, sale quotes and risk observations. |
| 7 | Deposits with protected reserves need positive prices. Seed compounding distinguishes a missing curve from an initialized curve with a zero price. |

The baseline records exact call fingerprints and counts for every refusal
family and recorded panic. The comparator rejects malformed tokens, unsupported
schemas, skipped comparisons, empty input and unexpected panics. The separate
evidence check detects drift in these records, including a replacement at the
same count. The baseline is a regression reference, not acceptance of these
behaviors. The release check fails while asymmetric decisions remain open.

| Item | Evidence and decision |
|---|---|
| F9 | One emergency settlement reads a stale offset. Two need a freeze before rebuilding in the isolated comparison. Seven have insufficient ordinary or frozen backing at a required checkpoint, including two outside full-quote eligibility. See the [case breakdown](SETTLEMENT_REVIEW.md). |
| TF1 | Nine synthetic deficit states fail the cash-versus-surplus check even with the original payment. The simplified predicate predicts all 3,072 recorded outcomes. Establish wind-down reachability and the required cash backing of credited claims before changing policy. |
| H-3 | In 653 of 5,764 post-entry observations the fractional opposite claim alone was worth more than one target atom plus three target units. [The exact rational measurement](../formal/observations.py) values the discarded fraction of a normalized unit at the observed mark. It omits countervailing rounding, fees and other ownership changes. It cannot establish a net loss, a trade reimbursement shortfall or a bound for every market. |
| H-1 and S-3 | Confirm how to allocate forfeited receipts and what valuation point funds a rebuild after a large price change. Neither policy changed. |
| Solver | 23 cases reached the search limit. Lean replays proposed outputs. The recorder omits the output quantum, so the independent stopping and refinement decision remains open. A final candidate can succeed on iteration twelve. |
| Guided reshape | 11 cases need the price certification check. The current recorder omits the bound oracle reference and weight. Replaying a depth update alone does not establish admissibility. |

## Other evidence

| Check | Result and limit |
|---|---|
| Lean 4.35.0 | 2,372 declarations passed the project's axiom audit. The audit count includes internal proof declarations and differs from the earlier public theorem count. |
| Rust | 1,109 Dusk tests passed in each normal and production profile, plus 29 delegate and one faucet test. The 33 vector recorders ran separately. |
| Kani 0.68.0, CBMC 6.11.0 | The earlier run verified 77 on the exported production baseline in isolated WSL. This pass reused that evidence. The existing domain register lists 50 full-range, 20 of those without mathematical contract stubs, and 27 narrowed. Error-message stubs remain. No ranges were widened in this pass. |
| Z3 | 2,370 width claims in 85 functions. 355 sites in 139 functions have a proof or a recorded reason. A reason is not a proof. The source inventory still has 11 uncovered functions and 32 declared gaps. |
| LiteSVM | 225 tests passed with required compute baselines, unchanged local Dusk and delegate SBF binaries and existing local IDLs and auxiliary fixtures. Of 2,728 directly observed Dusk transactions, 381 were versioned. 324 additional simulations are kept separate. All 336 rollback and 172 neutral market snapshots passed. |
| Handler matrix | 90 entries including eight legacy-only handlers and the transfer hook. Of 81 current named methods, 67 had a successful standalone submission. The remainder were observed through combinations or simulation. The hook was not independently attributed. Success counts do not establish per-handler economic invariants. |
| Repository | Formatting and nine evidence-checker tests passed. Clippy, code shape, type checking, build identity, 187 SDK checks and 31 release-script tests belong to the earlier pass. No deployment or publication was run. |

## Reproducing the evidence locally

Run from the worktree root with the pinned Lean toolchain, cached Lake and Cargo
dependencies and local Node modules. The Rust test profile used optimization level
2, debug level 0 and a 64 MiB test stack. Use an isolated build directory.
The stages below are independent. The price stage finishes both measurement
modes before returning failure for the gross cases.

```text
python formal/test_closeout.py
python formal/verify_local.py quick
python formal/verify_local.py lean
python formal/verify_local.py record
python formal/verify_local.py compare --jobs 4
python formal/verify_local.py sensitivity
python formal/verify_local.py price
python formal/verify_local.py z3
python formal/verify_local.py litesvm
python formal/verify_local.py gate
python formal/closeout.py release
```

For the isolated [settlement review](SETTLEMENT_REVIEW.md), use the
evidence and refusal files created by the gate. The review preserves the
original outcomes and includes its own negative controls.

```text
python formal/settlements/observe.py
python formal/settlements/reconcile.py
python formal/settlements/test_reconcile.py
```

The LiteSVM stage requires existing local fixtures, IDLs and binaries in
`target`. The two main binaries were built with `cargo build-sbf` 4.1.0,
platform-tools 1.54 and architecture v3. In a separate Linux copy of the same
production tree run `scripts/kani/run_harnesses.sh` with `JOBS=2 LIMIT=1800`,
setting `LOG` and `OUT` to the absolute paths for `kani.log` and `kani.tsv`
in the evidence directory.

For a one-time comparison with the previous recorder, run
`python formal/review_replay.py target/fv-prev` after comparing the four seeds.
It needs the old vectors, `evidence.json` and `refusals.json`. The ordinary
regression check does not require that historical directory.

Reports and raw vectors are local under `target/fv`. The main files are
`evidence.json`, `matrix.json`, `inventory.json`, `refusals.json`,
`observations.json`, `sensitivity.json`, `input-control.json`, `replay-review.json` and `frames.json`. The regression check
compares the candidate with the local baseline in `formal/closeout-baseline.json`.
Review any difference before accepting a new baseline. The local release check
is a necessary review aid and cannot independently authorize a release.
