# Earlier Dusk 2.1 verification on `218e2c81`

**Historical snapshot.** The [latest decision record](VERIFICATION_RESOLUTION.md) supersedes these counts, refusal classifications and reproduction steps. The 50 earlier asymmetric refusals now agree. The two strict price differences are now retained as diagnostics under the approved verified-rounding rule. The latest replay also exercises protection redemption beside a pending residual.

**Release on hold.** The local candidate includes changes on top of `218e2c81c9c27ae182c3b7a9f5745410ef0b34b3`. The evidence refers to the working files identified in `target/fv/evidence.json`. A release requires another run on the final source. The [preceding review](VERIFICATION_CLOSEOUT.md) and [settlement diagnostics](SETTLEMENT_REVIEW.md) refer to `0827da58`.

## What changed in the 19 cases

| Prior case | Finding | Outcome in the new replay |
| --- | --- | --- |
| Seed 2, positions row 133 | A ledger change invalidated the old offsets before the program read the starting mark. This was a program ordering defect. | Settles without a freeze. |
| Seed 2 row 6824 and seed 3 row 5230 | Two inventory losses put an active hLP vault below zero equity. Rebuilding before freezing that vault caused refusal. | Both settle. Each freezes only the negative side. |
| Five position trades and two recovery fixtures | Ordinary inventory, the ordinary book or frozen inventory would be negative. Some fixtures start outside normal admission. | All seven still refuse. The existing guards are justified for these inputs. A general guarantee of settlement remains open. |
| Nine flash fixtures | The synthetic wind-down state has less cash than the borrowed-asset surplus. | All nine still refuse. The early cash guard agrees with the independently computed inequality. Whether to permit the alternative accounting treatment remains a policy decision. |

[Prepared settlement](../programs/dusk/src/transitions/amm/swap.rs) passes the saved, revision-bound mark for inventory write-offs. The mark includes authorized controller updates. Sales through the curve use their own endpoint. The [loss transition](../programs/dusk/src/transitions/leverage.rs) uses the existing freeze mechanism after the loss rebase and before the surviving book is rebuilt, only for a live inventory settlement with negative marked equity. The [three synthetic regression fixtures](../programs/dusk/src/tests/formal/positions.rs) check the original coordinates, both spot directions, depth, freeze masks, debt, collateral and deficit. These are local transition results. They do not establish on-chain reachability or financial impact.

[The replay check](../formal/review_settlements.py) verifies the old corpus against its registry and locates the same 19 inputs in the new run. It compares the first 43 trade fields through quote rounding because later hedge fields are planned on refusal and observed on success. The other calls use all inputs. New locations include seed 2 row 6823 in place of 6824. The full list is in `target/fv/cases.csv`.

Of 132 vector files, 126 are byte-identical. The four terminal files preserve every original row in order after stripping the new survivor rows. Two position files changed as successful settlements changed later sampling. Seed 2 now has six fewer rows and one additional shared denominator rejection. Comparing the complete multiset of Rust-only calls removed precisely the three repaired outcomes.

## Price integrity

The [Lean integrity model](../formal/lean/Dusk/Curve/Integrity.lean) bounds cumulative unauthorized motion over the modeled trace using the sum of local rounding budgets. The [proceeds model](../formal/lean/Dusk/Curve/Proceeds.lean) separates the effect of net input and bonus changes from depth changes. Reader stability, controller inputs, book feasibility, full cache correspondence and all-instruction refinement are still assumptions or tests. A proof for the entire deployed program remains open.

The default price suite passed 41 tests. Six seeds of 120 market cases per mode gave **246 of 246** test passes at fixed net input and **244 of 246** at fixed gross input. The failing interleaving tests stop at their first failed assertion. These totals count test invocations, not completed markets. Both failures were also present on the unmodified base revision.

| Gross-input check | Recorded result | Interpretation |
| --- | --- | --- |
| Seed 1, case 68, external flash | Fee fell by one input atom. At fixed net input output falls eight atoms. With one extra net input atom it rises by 19 relative to the original quote. | Spot stayed fixed and depth fell. The strict gross-output rule fails. |
| Seed 2, case 40, direct burn | A two-atom charge shifted from one atom paid by the user to zero. Output grew by 999,773 atoms against an allowance of 999,772. | The old allowance misses by one output atom. Guided outputs here are observations. |

The earlier seed 4 withdrawal no longer failed on this revision. [All three arithmetic witnesses](../formal/lean/Dusk/Curve/ProceedsCases.lean) remain for regression context. No price tolerance was increased. Decide whether to require strict gross monotonicity or specify and independently bound the authorized change in charges. The current strict checks stay active until that decision is implemented.

## Terminal close and differential independence

The [terminal recorder](../programs/dusk/src/tests/formal/terminal.rs) observes the intermediate state on a copy, then runs the complete close from the original market. The waterfall still uses a single production implementation. Only the ordinary close wrapper can commit a rebuild. The [survivor model](../formal/lean/Dusk/Accounting/Survivor.lean) derives the target claim, the cash threshold, the rounding threshold on the borrowed leg, the route and expected ownership and reset fields. The proof uses the post-loss inventory and the integrated-book result observed after the Rust freeze. This leaves the freeze and book calculation outside the independent model.

* All 3,067 native close decisions matched. The model kept 2,805, rebuilt 181 and required flash for 81. All 81 had a matching successful flash helper for the same debt, principal and borrowed claim. The fixture may vary the payment. This does not prove a complete flash transaction can execute.
* On all 3,072 flash helper inputs the independent surplus check predicted 3,063 successes and nine refusals. The primary ledger comparison still reports the nine asymmetric decisions.
* Across 227 families and 3,442,457 rows, the comparison classified 3,074,243 as equal, 367,701 as rejected by both, 463 as equal outside theorem conditions and 50 as Rust-only refusals. There were zero differing computed outputs. Equal outcomes include deliberately recorded helper panics. Their unchanged fingerprints cover 8,031 zero divisors and 1,175 overflowing basis-point products. None of these measurements proves absence of program panics.
* The [previous model changes](VERIFICATION_CLOSEOUT.md#refusals-and-liveness) explained 3,135 of the original 3,188 Rust-only outcomes. Of the 53 remaining, the three code repairs leave **50**. In addition to the 16 settlement rows, 23 solver cases lack an independent stopping decision with the output quantum, and 11 guided reshape cases lack the bound oracle reference and weight. Keep these decisions visible until those inputs and rules are modeled.
* The comparator detected 1,143 primary and 28 supplemental one-field output changes, plus 15 targeted input changes, including five for the survivor. These controls test sensitivity. The field provenance in `target/fv/inventory.json` records the remaining shared inputs.

## Local checks

| Check | Result |
| --- | --- |
| Lean | 2,385 theorems checked by the audit. The build includes the survivor and price modules. |
| Kani | 77 of 77 harnesses passed, with their original bounds and stubs. The archived build input differs only in the position and terminal recorder sources, outside the Kani harnesses. |
| Z3 and inventory | 2,370 claims proved in 85 functions. All 355 arithmetic sites in 139 functions have proofs or documented reasons. Of 313 rounding functions, 261 have a Lean model, 3 have Kani alone, 37 have documented exclusions and 12 lack coverage. The inventory records 35 specific gaps. |
| Host tests | 1,117 Dusk tests passed in each of default and production mode, 35 ignored per mode. Delegate passed 29 with two ignored. Faucet passed one. |
| Integration | Both programs rebuilt locally. 229 LiteSVM tests passed with complete compute baselines and no pending tests. The observer recorded 2,785 Dusk transactions and 325 separate simulations, 341 rollback checks and 175 neutral comparisons with no observed frame violations. Of 90 handler names 67 had standalone success. |
| Other checks | Type checking, formatting, Clippy, code shape, hygiene, build identity, SDK IDL consistency, 190 SDK checks, 31 release-script checks and 11 evidence tests passed. The helper checker uses portable path separators and documents the single-use waterfall boundary. One reviewed Z3 source fingerprint changed with the loss function. |

[Three extra transaction tests](../tests/v2-final-smoke.test.ts) cover junior compound, junior archive and fee-order reinvestment beside a pending residual. They use a synthetic settled risk snapshot. The archive also stages a funded loss. The reinvestment fixture tops up both agent balances in proportion to reserves so no swap clears the residual first. Missing accounts and a 5% order limit each revert with tracked accounts unchanged. A 9% test order completes, emits a rebalance, mints shares and empties the agent. The 9% value applies only to this fixture. The normal reinvestment scenarios retain their original settings.

## Review of the base revision

The review compared `0827da58..218e2c81` and the local changes against the settlement and pricing rules. The srLP deposit and withdrawal handlers call the share-move rebuild and the SDK prepares the hLP account prefix. The existing bare-versus-prefixed LiteSVM test exercised refusal, exit and entry. The two junior tests and the delegate fee-order test above extend that boundary. The protection redeem path forwards the remaining accounts and the SDK now supplies the prefix for either LP kind. The existing protection scenarios provide integration coverage. This run did not isolate protection redemption with a pending residual.

The terminal action ordering agrees with the modeled cash predicate for the recorded branches. The forced-rebuild path clears the active recovery exemption and bucket anchor. The recorded post-state check covers the survivor and leaves the frozen branch distinct. SDK helper tests cover the specialized exit allowance when funding or a residual changes the returned token mix. A generic pro rata exchange rate is insufficient evidence for an executable withdrawal minimum. The client should confirm the exact withdrawal by simulation. This local correctness review does not replace the separate release audit, a fresh deployment rehearsal or owner sign-off.

## Reproduction

Use the pinned local dependencies and the test profile described in [the previous report](VERIFICATION_CLOSEOUT.md#reproducing-the-evidence-locally). Rebuild both SBF programs, prepare the IDLs and test fixtures, and run the Kani harness script with its output in `target/fv/kani.tsv` and log in `target/fv/kani.log`. Run the following commands separately. The old directory must contain the earlier registry under `formal` and the 19-case CSV in `target/fv-settlements`.

```text
python formal/test_closeout.py
python formal/verify_local.py lean
python formal/verify_local.py record
python formal/verify_local.py compare --jobs 3
python formal/verify_local.py sensitivity
python formal/review_settlements.py OLD/target/fv
python formal/verify_local.py z3
python formal/verify_local.py litesvm
python formal/verify_local.py price
python formal/closeout.py collect
python formal/verify_local.py gate
python formal/closeout.py release
```

The expanded price command reports the two failing seeds. The evidence gate passed after review of the expected schema, source, fixture and refusal changes. The stricter release command failed on the two price runs, asymmetric refusals and uncommitted source. Keep the checked baseline separate from release authorization.
