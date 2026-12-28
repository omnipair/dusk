# Dusk 2.1 verification decision record

This snapshot predates the [live-holder and installed-balance review](FV_ENTRY_AND_INSTALL.md). Its Kani, emulator, source and release evidence refer only to the recorded revision plus the changes at that time. The [later review](FV_ADMISSION.md) covers the approved cash rule and the new repeat mint. These changes require fresh release evidence.

**Hold for review.** This is the uncommitted local candidate on top of 218e2c81. The approved charge checks and the matched-net checks passed. Two strict fixed-gross diagnostics still differ. The full program has no end-to-end correctness proof. The local production repairs described in [the earlier snapshot](VERIFICATION_CURRENT.md) are part of these results. They have not been included in the base revision by this work.

## What the trader sees

| Case | Gross input | Amount reaching the curve | Output before → after | What changed |
| --- | ---: | ---: | ---: | --- |
| External flash close, seed 1 case 68 | 37.290075 | 34.996742 → 34.996743 | 9.33054228 → 9.33054247 | One input atom less divergence fee. At 34.996742 in both states, output fell to 9.33054220. |
| Direct srLP burn, seed 2 case 40 | 0.015652 | 0.015604 → 0.015605 | 15.600409238 → 15.601409011 | The vault's fee credit paid the last atom of settlement cost. At either matched net amount the outputs were identical across states. |

Amounts are tokens from synthetic markets. One atom means one minimum unit of its own mint. Comparing raw atom counts across two mints does not measure the monetary difference.

### Flash close

The priced coordinates contracted and the two reported spot prices stayed fixed. The base and volatility charges stayed at 3,730 and 2,224,622 input atoms. The pre-divergence amount was 35,061,723. The divergence fee fell from 64,981 to 64,980 input atoms. No bonus or settlement charge contributed. The output decomposition in atoms is −8 for reduced depth and +27 for the extra input, totaling +19.

The charge is the difference of two rounded levels. For the observed uncapped parameters the continuous charge **increased**, from about 64,980.172 to 64,980.248. The integer pre-state endpoints were 15,648,107 and 15,713,088. The post-state endpoints were 15,634,872 and 15,699,852. Subtracting within each pair yields the two observed fees. The [case proof](../formal/lean/Dusk/Curve/ProceedsCases.lean) checks the fee model and the output arithmetic. Its one-atom lemma assumes a nondecreasing continuous charge and the stated rounding bounds.

A strict same-gross rule protects a simple customer-facing promise after losses. It would require a change to the fee or quote contract in this case. The current divergence charge telescopes across an outward split on one fixed schedule. For example, integer levels at 0.2, 0.8 and 1.2 produce charges 0 + 1 = 1. Rounding each positive increment up independently would give 1 + 1 = 2 instead of 1 for the full move. This illustrates a cost of one possible redesign. It does not mean every redesign would break split consistency.

### Direct burn

Two atoms were owed for the active vault. The senior fee used in the calculation was 23 atoms, the vault had 139,116,231 eligible shares and the senior denominator fell from 1,631,955,187 to 1,599,316,104. The floored vault credit rose from one to two atoms. The trader's remaining charge fell from one to zero. The ordinary fee stayed at 47. The existing spot-based allowance is 999,772 output atoms. The difference was 999,773. This is a one-output-atom miss in an estimate for two **different** net amounts.

The additional check requires the same priced point, inventory, spot, cache, shape and oracle, exact debit accounting and exact cross-quotes at both net amounts. The guided certificate applies only to the comparison between different inputs. The [fee proof](../formal/lean/Dusk/Accounting/TradeRounding.lean) bounds both vault charges and checks this arithmetic. Eligibility and actual guided results remain inputs or observations.

### Approved rounding policy

The owner approved verified rounding for both comparisons. The default check requires an independently explained charge change and output, with unchanged spot and no added depth. The flash check is limited to the external flash path. The burn check also requires exact cross-quotes at **both** common inputs and derives fee eligibility from the recorded state. Unsupported cases do not qualify. This changes verification only. There is no blanket tolerance, seed exemption or change to Dusk's prices, fees or settlement policy.

| Price run | Passed | Interpretation |
| --- | ---: | --- |
| Strict gross diagnostic | 244 / 246 | The two original differences remain visible. A complete diagnostic run is required. Those differences do not veto release. |
| Matched net | 246 / 246 | Holds fee-adjusted input fixed and separates the booked recovery bonus. |
| Verified charges | 246 / 246 | Requires both original differences to be explained. All six controls that changed output, bonus or charge were rejected. |

Each run comprises six seeds of 41 tests with 120 market cases requested. A failed interleaving test stops at its first failing assertion. Counts are test invocations. The examples do not establish a bound on aggregate net proceeds from repeated changes, or the presence or absence of a profitable strategy.

## Disposition of the 50 refusals

The four-seed corpus comprises 3,442,457 calls across 227 families. The result is 3,074,243 equal, 367,751 rejected by both and 463 equal outside theorem conditions. There were zero differing computed outputs and zero remaining Rust-only refusals. Equal outcomes include 8,031 deliberate divide-by-zero and 1,175 oversized basis-point helper panic cases with unchanged fingerprints.

| Prior Rust-only calls | Independent check now applied | Classification |
| ---: | --- | --- |
| 23 | Re-run the bounded guided solver from seed, quantum and curve inputs. Match its trials after the computation. Eight separate last-round successes prevent blanket rejection. | Legitimate iteration exhaustion on these inputs. |
| 11 | Rebuild the guided curve from the bound reference, weight and cap. Check the lower price endpoint. | No certified positive lower bound. |
| 9 | Compare the borrowed claim with indexed debt plus available cash. | The cash guard refuses. Changing the wind-down rule is a separate product question. |
| 4 + 1 | Recompute signed ordinary inventory and the frozen offsets. | Four ordinary and one frozen inventory refusal. |
| 2 | Compute marked vault equities and the remaining ordinary book. | Both active equities are nonnegative but an ordinary book balance is negative. |

All 50 were missing model conditions or inputs for the observed decision. The comparison now explains the program's refusal. It does not guarantee liveness. On 2026-12-28 the owner retained both refusal rules. They allow retries after a state change.

The [audit](../formal/refusal_audit.py) checks 116 byte-identical files plus 16 files with new numeric inputs. Removing only those fields reproduces every previous row, including the Rust result, in order. The 50 old cases and eight controls have line numbers and fingerprints in target/fv/decisions.csv. The [Lean decision check](../formal/lean/CheckDecisions.lean) fails if reconstruction is unavailable. All 1,171 changed output fields and 22 changed input controls were detected.

The earlier 19 settlement cases overlap these figures. One stale mark read produced BrokenInvariant. Two negative-equity cases needed a freeze before rebuilding. Those three **were program defects** addressed in the local working changes. The remaining 16 are the nine cash and seven inventory or book refusals above. See [the historical review](VERIFICATION_CURRENT.md) and target/fv/prior/cases.csv.

### Why the two settlement choices are separate

These are **synthetic snapshots**. They show which checks failed. They do not establish that every snapshot can arise from a sequence of live instructions.

1. **Which token is missing?** In seed 1, positions row 6,607, the relevant side has 40,389,524,894,000 normalized units. The vault equity allocation is 4,306,655,899,673 and the funding allocation is 36,209,014,257,000. That requires 40,515,670,156,673 units. Scaled to a balance of 100, the two allocations require about 100.31. Even with value on the other side, the book would show a negative balance in this token. The operation refuses. Completing in such a state would need an explicit source of backing or a specified deficit rule. Of the seven cases, five are position trades and two are recovery settlements. They cannot all be called write-offs. Four encounter an ordinary inventory limit, one the frozen inventory limit and two the book limit.
2. **Must there be cash now for a ledger credit?** In seed 2, terminal row 30,632, a 524-unit claim against 520 owed leaves 4 units ahead. Starting cash is zero. The buyer contributes 745, so cash is 745 and the surplus credit is 749. The early test refuses. With four more units of pre-existing cash, this comparison would pass, subject to all other checks. Increasing the buyer payment alone never changes this comparison. This example has all ten receipts live, so the surplus is credited on the ledger. Requiring immediate cash backing and requiring only enough cash for actual transfers are different contracts. Relaxing that rule would require evidence for later claims, forfeitures and other cash movements.

[SettlementDomain](../formal/lean/Dusk/Accounting/SettlementDomain.lean) proves the cash comparison and separately handles the point-in-time case of freshly exhausted principal. The source of the fixture's deficit is synthetic. The existence of a refusal in these fixtures does not establish its frequency or reachability in production. Retaining the checks may delay a close, and no time-to-retry guarantee has been proved. The owner separately approved the two [existing retry rules](../programs/dusk/README.md#when-a-settlement-must-wait) on 2026-12-28.

## Post-rebuild observations

[Settlement replay and the two open allocation questions](FV_RETRY_REVIEW.md) describe 42,960 matched rebuild plans. Among 43,875 active vault observations with positive equity, 24 planned debts exceeded their corresponding claim by more than the allowance. In the opposite direction 3,694 claims exceeded debt by more than the allowance. The signed directions matter. The data do not establish final installed-reserve differences or a realized loss. Review remains open even when the regression check reproduces the observations. No new allocation or fee policy has been assumed.

## Proof coverage by claim

[The checked theorem index](../formal/invariants.py) lists exact names. Its name check prevents stale citations. It does not prove the scope of the claims below. The Lean audit checks dependencies against the standard axiom allowlist.

| ID | What the current results support | What still relies on tests or assumptions |
| --- | --- | --- |
| FV-000.1 | Accounting, sale endpoint and loss clipping use distinct modeled references. | Selection of the authorized pre-state, controller updates and oracle binding in every handler. |
| FV-000.2 | A live point clipped along its ray stays inside a derived rounding envelope. | Relating every executable native or guided spot to that reader. |
| FV-000.3 | Passive depth cannot grow in the model. Integer constant-product proceeds separate depth, charges and bonus. | Strict gross monotonicity fails twice. A general interleaved gross-proceeds guarantee remains open. |
| FV-000.4 | Scaling and clipping have a combined price-ray bound. Both vault credits, survivor routing and rounding carry have local checks. | Full hLP reconstruction, mark selection and active or frozen branch transitions. |
| FV-000.5 | Stable accounting reads, oracle shape rescaling and loss-record checkpoints have local proofs. | End-to-end agreement among caches, executable quotes and every risk observation. |
| FV-000.6 | A modeled trace stays within the sum of local error budgets. | Establishing every concrete instruction's local premise and a useful bound for arbitrary runs. |
| FV-001 | Ledger identities, inventory conservation and loss decomposition. | Program-wide reconciliation of all custody, transfers, fees and deficits. |
| FV-002 | Share issuance, principal, debt reduction and the bounded rate crossing shortcut. | All borrower and pool histories across actual instruction calls. |
| FV-003 | Funded payouts, carried fractions, senior fee floor and disjoint vault credits. | Eligibility, transfer timing, exact recipients and real fee collection. |
| FV-004 | Junior-first share absorption and transfer to senior capital under the model's conditions. | Mark, overburn, exhausted backing and settlement availability across all states. |
| FV-005 | Native move bounds and guided output under the certificate assumptions. | Production certificate correspondence, changing centers and reports. |
| FV-006 | Greatest affordable entry, funding debits, buy/sell spread and rate preview bounds at a fixed book. | Every prefixed withdrawal, reset branch and live slippage outcome. |
| FV-007 | Share-backed NAV precision, flash claim flooring, frozen price band, funding and two-vault residual thresholds. | Frozen reference-point selection and proof that every actual rebuild satisfies the threshold. |
| FV-008 | Admission under common prices, partial-help conditions and close accounting. | Live liquidity, multi-position effects and completion of the entire close. |
| FV-009 | Exact limb arithmetic, signed intervals, checked ceiling and Q56 single-division enclosure. | Equivalence to all compiled paths and the unsupported inputs of individual helpers. |
| FV-010 | Metered outflow over a window is bounded by the cap and replenishment under the meter model. | Swaps, liquidations and hLP rescues are excluded. The result does not limit those flows. |

## What the counts mean

* 2,484 Lean theorems passed the dependency audit. There is no whole-program refinement theorem.
* A fresh isolated run passed all 77 Kani harnesses. All 476 input file hashes matched the working tree. Results retain the harness-specific assumptions, contract stubs and unwind limits listed in target/fv/observations.json.
* The preceding run passed 190 SDK checks and 31 release script checks. This run passed 24 evidence checker tests. Both Rust formatting and Clippy checks passed.
* The rounding inventory covers 313 functions. It links 276 to models and gives 37 documented exclusions. The [review of the 30 original gaps](FV_GAP_REVIEW.md) records the earlier nine addressed omissions. The [follow-up on 21 items](FV_RETRY_REVIEW.md) addresses three more specific omissions and leaves 18 limitations. The existing recorder inventory marks 263 of the 276 as fully exercised for rounding. These are function labels, not fresh line coverage or evidence of all inputs. See target/fv/coverage-gaps.log.
* Z3 discharged 2,370 claims in 85 functions. The site inventory assigns proofs or documented reasons to 355 sites across 139 functions.
* Two local Rust configurations passed 1,125 tests each. Their 35 ignored tests include separate recorders. The delegate passed 29 with two ignored and the faucet passed one. All 230 LiteSVM scenarios passed, with 2,797 observed transactions, 341 rollback checks, 176 neutral-state checks and zero observed frame violations. Of 90 mapped handlers, 67 had standalone success.
* Rust still supplies selected snapshots, fee eligibility, controller inputs, risk data and some intermediate observations. The seven loss refusals use pre-guard numeric checkpoints, not verdicts. Full independence from the program's construction of those states remains open.
* The earlier whole-unit opposite-claim diagnostic exceeds one atom plus three normalized units in 653 of 5,764 post-entry observations. At actual entry precision, the [fractional NAV comparison](FV_GAP_REVIEW.md#what-the-entry-valuation-check-measures) instead measures 20 post-entry values more than an atom below the exact rational snapshot. No realized loss or full compensation conclusion follows.

## Reproduction and reporting

Run from the repository root. Preserve the earlier pre-augmentation replay in target/fv/prior. The candidate evidence is separate from release approval. Use the same locked build and the locally prepared SBF programs, fixtures and IDLs described in [the prior run](VERIFICATION_CURRENT.md#reproduction). The Kani run uses the harness script under scripts/kani on a separate Linux copy with a recorded file hash manifest.

```text
python formal/test_closeout.py
python formal/verify_local.py lean
python formal/invariants.py
python formal/verify_local.py record
python formal/verify_local.py compare --jobs 3
python formal/refusal_audit.py
python formal/verify_local.py sensitivity
python formal/verify_local.py z3
python formal/coverage.py --gaps
python formal/verify_local.py litesvm
python formal/verify_local.py price
python formal/closeout.py collect
python formal/verify_local.py gate
python formal/closeout.py release
```

The price stage runs all three modes, four boundary tests and four share replay tests. The evidence check requires 362 per-mint payout comparisons and the independent settlement replay. The price logs include the seed, mode, requested case count and required control checks. Missing or incomplete logs fail the evidence check. The evidence gate checks the reviewed file, input, refusal, panic and source fingerprints. The release command separately requires clean source, matching Kani inputs and passing non-diagnostic price runs. Neither command authorizes publication, deployment or an upgrade.
