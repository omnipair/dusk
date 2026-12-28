# hLP entry and rebuild review

**Historical snapshot.** The [updated comparison](FV_ADMISSION.md) covers the new mint calculation, the approved cash rule and the installed hedge checks.

Local snapshot based on `218e2c81` with the changes described below. This follow-up supersedes the plan-only discussion in [the preceding review](FV_RETRY_REVIEW.md). It describes synthetic observations at the entry or settlement mark. It provides no evidence of a realized withdrawal loss or a transfer of that value to any specific depositor.

## UT-02 and zero dilution

The [original audit](AUDIT_CLOSEOUT.md) reports 11 coarse atoms in a historical 4,000-action exercise. The current path uses finer valuation. The [regression](../programs/dusk/src/tests/transitions/settlement_rounding.rs) passed in both Rust configurations. It compares floating-point values and tolerates a decrease below 0.001 of a coarse atom. This run did not reproduce the earlier 4,000-action study.

The [mint theorems](../formal/lean/Dusk/Accounting/Entry.lean) concern the supplied values. [EntryPrecision](../formal/lean/Dusk/Accounting/EntryPrecision.lean) proves that the high-precision NAV is conservative and bounds the error on a single snapshot for a fixed indexed token debt. A lower bound on existing NAV can make a mint too generous. Subtracting two lower bounds also does not give a lower bound on the increase. The [empty branch](../formal/lean/Dusk/Accounting/RetryRules.lean) has its own conditions.

The [new Lean results](../formal/lean/Dusk/Accounting/EntryCheck.lean) give exact comparisons for the current and incoming cohorts, a sufficient conservative test and the receipt-floor bound. They do not prove the current program always meets those comparisons.

### Why a minimum cannot close this

If two groups have the same number of receipts, they each own half. In the 100.8 plus 100 illustrative example, that leaves each group with 100.4. This is unchanged whether each has 100 receipts or 100,000. If the ideal mint is at least 100,000 smallest receipt units, flooring loses less than 0.001% of that ideal mint. It cannot repair an incorrect input valuation. Dusk already checks a minimum chosen by the depositor and has separate rules for the first deposit. No new minimum was imposed.

### What the fixed-snapshot test measures

For the 5,764 successful repeat entries, let P be principal supply including forfeited receipts, H the live count and m the new receipts. Let A and B be rational equity before and after excluding the separately distributed leftover, F the value of waiting fees and L the live leftover credit. Use the same entry price and the same indexed whole-token-atom debt as the program. Claim valuations retain their fractional values.

* Old live cohort before entry holds H × A / P + F.
* Old live cohort after entry holds H × B / (P + m) + H × (F + L) / (H + m).
* The entrant holds m × B / (P + m) + m × (F + L) / (H + m).

The replay verifies the current mint using the rounded inputs and separately compares these exact amounts. The share of principal attached to burned receipts is reconciled separately. The recorded waiting fees were checked against a fresh checkpoint before minting, and both live and principal counts after minting were checked. This benchmark assumes proportional distribution of the fee and credit pools. It does not simulate subsequent trading, changes of ownership, per-wallet index carries, final withdrawal or a cash transfer. The generator can add hypothetical forfeited supply and waiting fees directly. These frequencies do not estimate production incidence.

| Comparison | Result |
| --- | ---: |
| Recomputed rounded mint disagrees with Rust | 0 / 5,764 |
| Live cohort lower at the exact snapshot | 1,395 / 5,764 |
| Of those with burned receipts in the fixture | 1,369 |
| Of those without any burned receipts | 26 |
| Live cohort lower with at least 100,000 receipts minted | 948 / 2,957 |
| Of those without a burn | 25 |
| Entrant above gross input under the live benchmark | 0 |
| Entrant above net backing under the live benchmark | 16 |

The earlier aggregate calculation put the whole leftover into the principal denominator and grouped forfeited shares with live holders. That gave 27 decreases, 26 above the cutoff. The live-cohort test separates the two populations and gives the results above. The entrant, the old live cohort and forfeited principal can move differently. An old cohort decline is not automatically the entrant's gain.

The sample uses the high-precision branch throughout. The fallback precision of one was not exercised here. Protecting only the old cohort can put more of the cost on the entrant. The intended benchmark, treatment of forfeited principal and admissible rounding error need agreement before changing mint economics.

## From planned to installed reserves

[Installed-book replay](../formal/installed_books.py) matches each generated plan by file and row to the state after a local application. For in-place plans the recorder runs the actual rebuild on a clone. For trade and rescue records it reads the post-transition market. It independently recovers reserves from the raw ledger, checks both supplies, shares, principal and indexed debt, and recomputes the pro-rata claim and allowance on the installed balances. All 42,960 applications succeeded.

| Debt versus pro-rata claim | Plan | Installed |
| --- | ---: | ---: |
| Debt above the allowance | 24 | 24 |
| Claim above the allowance | 3,694 | 3,800 |
| Within allowance | 40,157 | 40,051 |

The 24 are 19 in-place rebuilds and five trades. Nineteen were already outside the same allowance when using the earlier ordinary ownership basis. The other five became large on final allocation. All 3,800 reverse differences are within the allowance on the earlier ordinary basis. Of 106 newly outside after installation, 82 crossed with the same rounded share allowance. No original exception moved back inside. No observed exception coincided with a positive forfeiture payment.

The reverse direction means the vault has more of the opposite asset than its debt. It is not a debt shortfall. An unconditional claim that every installed vault lies within this one allowance fails on the sample. The residual and rescue rules depend on additional quantities. These comparisons alone cannot establish their results.

## Approved and pending changes

The owner approved keeping exits free and assigning the complementary whole units to protocol revenue. The split calculation and the funded protocol booking operation have direct tests, including no duplicate booking and no partial debit on invalid amounts. The existing terminal settlement uses that booking operation. Ordinary rebuilds still need the integration that removes the paid amount from the planned reserve, books it and preserves the pricing point. No deduction or charge was added to exits.

All 204 observed positive forfeitures had enough cash at the recorded post-state. If cash is short, the decision is whether the unfunded portion stays in the pool under the existing exit-first convention, is tracked as a future obligation, or makes settlement wait. No new rule was selected. The earlier case of a solvent terminal wind-down is a separate approved check.

## Evidence limits

The [comparison](../formal/review_entitlement.py) re-recorded all 132 files, matching the previous corpus byte for byte, and compared all 16 post-application captures before and after the split refactor. This confirms that ordinary rebuilds have not yet changed. No fresh full Lean differential run is claimed. Both required price suites passed 246 of 246. The two known fixed-gross diagnostics remained visible.

The local Lean audit checked 2,490 theorems, including six new results. Each Dusk Rust configuration passed 1,128 tests with 35 ignored. The original 18 coverage entries remain open, with new evidence on deposits, valuation and reserve installation. The previously reported Kani and emulator runs predate the local edits. This is functional verification only. There is no adversarial Nemesis clearance, merge approval or deployment authorization.
