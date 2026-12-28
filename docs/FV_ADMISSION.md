# Repeat hLP deposits and installed hedges

Local review on 2026-12-28. Base `218e2c81` plus local changes. The [earlier review](FV_ENTRY_AND_INSTALL.md) is the comparison point. These results concern a local working tree. They do not describe a deployed build or establish release readiness.

## Decision at the time of this capture

The [post-settlement hedge study](FV_INSTALLED_HEDGE.md) follows these 115 observations through the local bounded correction and its test-only comparison. The original numbers below are unchanged.

Of 43,875 active, positive-input vault observations from 42,960 synthetic plans, 115 had a positive opposite-token imbalance above both value rounding and dust **at the installed mark**. All 115 were long the borrowed token. In the largest observation, the exposure was 13.189339% of the vault's marked equity. An exposure of that size means about 13 of every 100 units of equity still depend on the other asset's price. It is not a realized loss.

| Controller outcome | Trade | In-place rebuild | Total |
| --- | ---: | ---: | ---: |
| Adjustment is possible | 2 | 7 | 9 |
| Funding capacity is insufficient | 97 | 9 | 106 |
| Total | 99 | 16 | 115 |

Nineteen observations exceeded 1% of equity. All nineteen lacked sufficient capacity. These are deliberately varied fixtures, not production frequencies. At that point in the study no second adjustment had been introduced. The later [integrated candidate](FV_INSTALLED_HEDGE.md) uses a bounded adjustment without introducing a trading or withdrawal restriction.

## Why the previous counts differed

The earlier diagnostic compares whole borrowed-token amounts with one debt step plus the claim of one share. The hLP controller converts the exposure and its allowance to the target asset at the installed price, accounts for a coarser atom and separately checks absolute and relative dust. The srLP prefix check compares the normalized claim to the recorded leg. These checks serve different purposes.

| Whole-atom diagnostic | Count | hLP controller outcome |
| --- | ---: | --- |
| Debt above claim | 24 | All 24 within the value rounding allowance |
| Claim above debt | 3,800 | 3,682 within rounding, 3 within dust only, 115 open |
| Neither | 40,051 | All settled |

* Nineteen debt-side observations kept the larger indexed debt when the remainder could not pay for a lower debt and was at most half the equity. Five crossed the threshold when both vaults' ownership was installed. All 24 retained positive marked NAV. The earlier assumption that the raw token allowance alone determines settlement was too strong. Their raw differences remain visible.
* On the claim side, 3,694 were already above the threshold in the prepared plan. Of those, 3,671 moved from within tolerance on the earlier ordinary-share basis and 23 switched from a debt-side deviation. Another 106 crossed only when the final reserves were installed.
* The 106 new crossings and the 106 capacity-constrained cases overlap in 83 observations. Counting them as the same set would misclassify 23 in each direction.
* The srLP prefix condition was true on 4,470 individual vault sides, including 646 inside the whole-atom tolerance. The independent normalized calculation matched the program's aggregate flag for each plan.
* The comparison separates the claim on the initial ordinary-share basis, the plan after allocation and the actual final ledger. The program supplied the installed price and the controller labels. The review independently recalculates the limits and checks the settled decision. It does not independently solve the funding or controller action.

## Entry protection

The old four-seed sample had 1,395 lower live-cohort values and 16 entrant values above net backing. The new sample has **zero of either** across the same 5,764 repeat deposit inputs. Of those inputs, 1,970 include burned receipts and 3,067 include a positive live leftover. Many were constructed by the recorder. The historical 4,000-action UT-02 study is a separate experiment.

Let H count live receipts, P count principal receipts, m count newly issued receipts, a and b denote the principal value before and after entry, f the waiting fees, and L the live leftover. Use one frozen entry mark and the indexed whole-token-atom debt. The two requirements are

```text
H a / P + f  ≤  H b / (P + m) + H (f + L) / (H + m)
m b / (P + m) + m (f + L) / (H + m)  ≤  credited backing
```

The upper pre-entry value, lower post-entry value plus L and net backing limit the credit. The upper post-entry value limits the entrant's claim. With separate live and principal supplies, a tangent bounds the nonlinear fee allocation. Each step is safe on its own. The calculation keeps the largest safe result found in three steps. No convergence assumption, fixed minimum or new exit fee is needed.

* [The Lean model](../formal/lean/Dusk/Accounting/EntryCheck.lean) bounds the claims and the cash partition. [LiveMint](../formal/lean/Dusk/Accounting/LiveMint.lean) proves both limits for the integer mint and transfers them to rational valuations in `exact_protection`. It assumes consistent balances, mark and bounds. It does not prove Rust equivalence, mark selection, the full rebuild, future wallet payments or later redemptions.
* Of 5,764 records, 4,239 minted the same count as before, 1,521 minted fewer and four minted more. Reallocating the funded protocol amount can change post-entry equity. All four increases passed both limits. In 69 cases at least one additional receipt would have fit the unrounded rational limits. The largest such difference was at most one part per billion of the feasible receipt count. This is an observed bound only.
* The random sample used the higher precision throughout. A direct regression on 100.8 units, 100 live receipts and 100 units deposited checks both precision paths. The ordinary path mints 99 receipts. The coarse path brackets 100.8 by 100 and 101, and 200.8 by 200 and 201. It credits at most 99 and mints 97. The caller's minimum output can refuse that tradeoff. This is separate from the historical first-mint and dust restart rules.

## Protocol revenue and free exits

All 42,960 plan records were paired with the previous books. Each of the 204 positive forfeitures reduced cash, live reserve and curve reserve by the paid amount and increased protocol pending by exactly that amount. The remaining captured fields matched. No recorded payment was cash-short. Separate unit cases exercise zero cash, partial cash, full funding, excess cash, booking twice and arithmetic failure. The protocol receives only funded amounts, and waived amounts never create a later bill. No new settlement charge was added to exits.

## Verification and limits

* 2,502 Lean theorems passed the axiom audit. Z3 checked 2,373 claims. All 355 arithmetic sites had a proof or a recorded reason. The rounding register covers 315 functions and explicitly lists 18 incomplete entries.
* Rust passed 1,130 tests with 35 ignored in each Dusk configuration, 29 with two ignored for the delegate and one for the faucet. Both Clippy checks and the production feature check passed. The verifier's 25 unit tests passed.
* The four-seed comparison covered 3,442,457 calls across 227 families. There were 3,074,243 equal results, 367,751 shared refusals and 463 equal outside theorem conditions. There were no unequal outputs or one-sided refusals. The equal category includes the unchanged intentional helper panic fixtures, 8,031 division cases and 1,175 basis-point cases. All 22 changed inputs and 1,171 changed output fields were detected.
* Six verified-gross runs and six equal-net runs passed, each with 41 tests. The two known strict-gross differences remain diagnostic. Four rounding boundaries and four host share replays passed.
* The [paired replay](../formal/review_admission.py) reads `target/fv/admission` and the frozen `target/fv/entitlement`. It validates the previous corpus fingerprint, each pairing, both live-value tests, the price evidence and the recorded rejection and panic fingerprints. Only the four hLP vector files changed, and only repeat-entry lines within them. Run `python formal/review_admission.py target/fv/admission target/fv/entitlement` from the local worktree after collecting the records and running the host comparisons.
* The old release baseline was preserved. The new source still needs a target-program build, stack and compute measurements, emulator payouts and a fresh Kani run on the selected candidate. Independent security review remains outstanding. No release action was taken.
