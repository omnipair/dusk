# Dusk 2.1.0 local verification review

28 December 2026 · V12 audit candidate based on `218e2c81`

**Hold the upgrade.** Review this revision including the installed hedge calculation. Its base commit lacks the correction. This review records mathematical and functional evidence. It does not sign off the independent audit, approve the release baseline or certify an upgrade artifact.

## Swap rounding decision and measurement

**The owner retained the up-front rule in [S-3](../formal/SPEC-hlp.md#7-decisions-and-open-points).** Use the higher of the starting conversion and the directional moving average, less guaranteed fee credit. Any shortfall stays with the vault. Exits remain free. No fee or pricing code changed. Keep the two previously accepted strict gross differences as diagnostics.

The [matched replay](../formal/swap_cost.py) used the same 11,641 successful spot swaps as the recorded settlement vectors. Each seed reproduced its original calls, installed books and marks byte for byte. The measurements include actual fee growth, waiting fees, amounts moved to holders and both fractional carries. Prior fee growth and whole units allocated to forfeited receipts are excluded from the rounding cost.

| Settlement at the end-of-trade mark | Same token | Cross-token |
| --- | ---: | ---: |
| Active vault observations | 5,245 | 5,004 |
| Full allowance valued above the up-front budget | 0 | 1,420 |
| Actual rounding cost above that budget | 0 | 11 |
| Actual cost still above payment plus fee credit | 0 | 4 |

All observed credits covered the up-front budget. In seven of the 11 cases the extra fee credit also covered the higher realized cost. The other four had a positive difference. The largest differences measured separately were 0.102454 of a target token atom, 3.451436 input atoms and 1.181443 basis points of gross input, rounded up for display. An atom is the smallest transferable unit of that token. Four whole input atoms would have covered even the largest observed difference. These are sample maxima. No fixed cap applies across all markets.

**Per-rebuild bound.** Let S be the ordinary supply outside active vaults, H the shares issued to the vault, and U the number of internal units per target token atom. At the common end mark, for positive S, U and price denominator, [Lean proves](../formal/lean/Dusk/Accounting/SwapCost.lean) that the gross rounding cost L satisfies

```text
0 ≤ L < U + 1 + H/S
gap = max(0, L × r − C)
gap ≤ max(0, (U + 1 + H/S) × r − C)
```

Here r converts one internal target unit to input atoms at the end of the trade, and C is this swap's payment plus earned credit in input atoms. The bound varies with the market and can be loose. The exact integer test keeps both fractional fee carries until the last comparison.

**Scope.** The measurement covers the first settlement at its trade-end mark in the four-seed spot recorder with zero protocol fee. Of 23,282 vault sides, 13,033 were frozen or empty. In the later installed state, 9,444 active observations had a different mark and 134 had a different share or debt-share count. All four positive gaps had a later mark change and retained their share and debt-share counts. The four gaps measure settlement rounding only. They do not establish a final wallet loss, a lifetime bound or a result for multi-rebuild transactions.

To repeat the measurement on the local captures, run `python formal/swap_cost.py target/fv/s3c target/fv/review2`. For fresh observations, [prepare an isolated test workspace](../formal/capture_swap_cost.py) with a new destination. Only the test recorder in the copy changes. Run the ignored `formal::hlp` Rust test there with scale 1 for seeds 1 to 4 and a fresh vector directory for each seed. The comparison rejects changed reference data, missing observations, inconsistent charges and unexplained fee movements.

## What changed in the evidence

* The Lean build passed and the project's axiom check accepted 2,564 theorems. All six FV-000 subclaims and FV-001 through FV-010 have checked theorem references. A reference can cover only part of a claim.
* The two Lean comparisons used the recorded Rust inputs and outputs for 3,442,504 calls in 227 families. There were 3,074,250 equal results, 367,791 shared refusals and 463 equal results outside theorem conditions. No differing results or one-sided refusals appeared. The comparison detected all 22 input changes and 1,171 output changes used as controls. Some state and mark inputs still come from the program.
* The current run and the repeat have identical hashes for 132 vector files and 36 supporting files. The [comparison with the previous corpus](#replay-comparison) explains the 10 files that changed.
* The installed-state check passed for all 43,887 active observations in 42,985 plans. The raw test covered 40,174. The value allowance covered another 3,710 and the dust rule covered three. The 5,772 repeat deposits showed no decrease in live-holder value and no entrant credit above backing at the entry mark. Frozen positions, other marks and future execution require separate reasoning.
* The same local program binary passed 231 LiteSVM scenarios covering 2,807 transactions, with the complete compute baseline. Of 90 classified handlers, 67 had a successful standalone transaction. The check reconciled 591 direct liquidity operations with wallet and reserve balances, receipt events and mint data. These comprised 304 srLP deposits, 22 srLP withdrawals, 245 hLP deposits, 19 hLP withdrawals and one orphan closure. Of these, 81 withheld token transfer fees. The two new guided hLP withdrawals checked the actual debit, withheld fee, amount received, receipts burned and funding released in both directions. Bundles, failed transactions and simulations do not count toward these 591.
* All 48 verifier tests passed. The Kani check requires all 77 named harnesses and a matching source manifest. The TypeScript check, SDK interface comparison, repository hygiene and code shape checks passed. The test-only loss recorder uses an inline module so the Anchor interface generator can resolve its source.

## Review of the 18 rounding entries

Three obligations closed at the mathematical model level. Each row describes the extent of the proof. None establishes equivalence of every higher-level Rust instruction to Lean.

| Closed in the model | Result |
| --- | --- |
| `ratio` | The shared ratio checks both signed endpoints. The single-division and shared formulas agree, including refusal. |
| `rounded_ratio` | The optimized 64-bit product and mixed corners agree with checked arithmetic. Successful checked products and divisions preserve results through a continuation on representable inputs. This does not claim every caller succeeds. |
| `srlp_exchange_rate_nad` | The two-sided bound accounts for both the book and supply changing, rate truncation and the reserve fallback. A preview does not guarantee an unchanged payout. |

The [coverage register](../formal/coverage.toml) now has **16 open entries**. Fifteen are from the original rounding review below. The additional [daily hLP funding obligation](FORMAL_VERIFICATION.md#hlp-daily-funding-capacity) asks whether a swap alone can increase the remaining allowance. Lean proves a sufficient condition on the clipped depth. Establishing the condition or the direct inequality for the full swap remains open. The count tracks missing proofs and implementation links.

| Open entry | Evidence added | Remaining work |
| --- | --- | --- |
| `trade_rounding` | The paired replay reconciles fees and charges at the trade-end mark. | Derive the full sequence for all handlers and multiple rebuilds. |
| `settlement_rounding_atoms` | The share-dependent bound covers the first settlement even if the end rate rises. | Derive the additional effect of installation and the final refit. |
| `deposit_single_sided` | Conditional protection of existing holders and entrants from two sets of book values. | Connect the rebuild, interest carries and actual payments. |
| `hlp_nav_bounds` | Both books bracket rational NAV at a shared mark. | Derive that mark and those books from the full transition. |
| `hlp_rounding_atoms` | The saturated allowance suffices for recognition at one mark. | Derive initial quote inputs and the realized residual. |
| `recognized_hlp_residual_exposure` | The exact test includes the conversion remainder and both dust limits. | Derive valuations and marks across execution. |
| `prepare_concentrated_hlp_transition` | Cash checks imply the payout floor and exact carry after a bonus. | Derive the executable endpoint and rebuild completion. |
| `consume_waterfall` | Waterfall cap and both inventory guards with frozen offsets. | Derive offsets and prove the complete reconstruction. |
| `settled_close_target_amount` | Both settlement branches preserve remaining-holder value under their model conditions. | Verify branch selection and record a curve-only settlement. All 3,364 recorded exits had a book. |
| `hlp_flash_claims_nad` | Both reserve coordinates use one reference rule. | Derive the initial reference and first quote. The 501 replays check the later snapshot. |
| `hlp_funding_on_basis` | Both conversion formulas have floor bounds. Measured 48 guided deposits and two releases. | Derive native points, price selection and intervening decay in each handler. |
| `ordinary_book` | The stored mark takes priority. With no funding the fallback does not affect the result. | Establish the fallback with funding across handlers. |
| `preview_add_liquidity_with` | Exact affordability with transfer fees and the internal supply identity. | Join the pre-deposit adjustments, resets and real transfers in one proof. |
| `remove_liquidity_with` | Exact wallet minimum condition after withholding. | Derive the book, transfer and fee together. |
| `unsigned_div_rem` | All modeled quotient paths and the nonzero remainder bit agree with division. | Rust translation and compiled execution remain outside the model. |

See the [interval proofs](../formal/lean/Dusk/Interval/Product.lean), [book and transfer proofs](../formal/lean/Dusk/Accounting/ExecutionBounds.lean), [settlement proofs](../formal/lean/Dusk/Accounting/SettlementComposition.lean) and [bank observations](../formal/liquidity_frames.cjs).

## Replay comparison

The [V12 comparison](../formal/review_v12.py) retains the [previous baseline](../formal/closeout-baseline.json). It checks the previous recordings by hash, cancels identical rows including duplicates, and compares the remaining calls by file and full input. A call with different inputs is counted separately even if it appears at the same line number.

| Recordings | Changed files | Same input with a different output | Old inputs only | New inputs only |
| --- | ---: | ---: | ---: | ---: |
| hLP | 4 | 513 | 2,648 | 2,695 |
| Positions | 3 | 0 | 101 | 101 |
| Rescue | 3 | 0 | 5 | 5 |
| Total | 10 | 513 | 2,754 | 2,801 |

For every one of the 513 matched changes, only the minted receipt amount changed. All were lower and positive. The rational check recomputes the earlier and updated issuance rules. With the updated rule, all 5,772 repeat deposits preserved existing receipt value and kept the entrant's credit within the backing at the entry mark. This is a fixed-mark check on the captured inputs. It does not establish the outcome of a future withdrawal.

The net increase of 47 calls is confined to the first hLP seed. There are seven more equal results and 40 more shared refusals across the corpus. The count of equal results outside theorem conditions stays at 463. The 50 earlier refusal decisions and eight successful controls keep their original row hashes. The checker reconstructs their inputs, checks them against the earlier trace and reruns the Lean decisions.

The [V12 comparison file](../formal/closeout-v12.json) records only the reviewed source, corpus and decision fingerprints and the seed counts. Schema, file, panic, refusal and input-control expectations come from the previous baseline. The settlement checker keeps separate exact counts for the two runs. The 24 debt-side and 3,694 claim-side observations above the initial allowance remain visible. The installed-state check evaluates the later balances separately.

## Local reproduction

From the worktree root, with the existing local captures and binary, run the following checks. The integrated comparison reads the earlier baseline without changing it.

```text
python formal/coverage.py
python formal/coverage.py --gaps
python formal/invariants.py
python -m unittest discover -s formal -p "test_*.py"
python formal/review_integrated.py target/fv/v12 --baseline target/fv --repeat target/fv/v12/repeat --binary target/deploy/dusk.so --kani target/fv/v12
python formal/verify_local.py gate --work target/fv/v12 --previous target/fv
```

Keep the reviewed reference in `target/fv` and write new runs to separate folders with `--work`. Gather the vector files, comparisons, Kani results, wallet observations and test logs before running the gate. The Lean build and theorem check run from `formal/lean`. The integrated comparison should report `matches_release_corpus = false` for the historical reference and `matches_v12_corpus = true` for the candidate. The candidate comparison is independent of release approval.

## Release sequence

1. Review the remaining assumptions and complete independent review of this exact candidate. Repeat affected checks if the code changes.
2. Obtain authorization to publish. Run CI and get the required reviewer approval. Merge only with separate approval.
3. Build the release artifacts from the merged revision, verify client and service compatibility, and rehearse the upgrade and rollback with those artifacts. Confirm the window and obtain separate upgrade approval.

No release date follows from local test completion. No remote environment was checked or changed in this review.
