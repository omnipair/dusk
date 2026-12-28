# Rebuilding hLP hedges after settlement

## Local candidate

The post-settlement calculation is now in [the program](../programs/dusk/src/transitions/liquidity/hlp/installed_hedge.rs) on the local worktree based on 218e2c81. Swaps use the actual point after any inline fee refill. An in-place rebuild uses the point after funding settles. The correction runs before final observation, folds both changes into the user's share and debt receipts and returns the last fitted price to the caller. Swap previews now use those final debt deltas. No new fee, minimum, account format or entry limit was introduced. The program has not been deployed.

The calculation uses the existing kept-point rule. The priced point can shrink down its own ray only if needed to fit actual inventory. This can increase slippage for later trades. There is no new cap at the sample maximum. If the proposed change cannot be represented or validated, the original settled book remains in place with its usual eligibility checks. A write error still fails the instruction.

### Current results

* In the historical sample the bounded implementation settled all 115 flagged vault observations in 114 plans. It uses no offline answers. It chose the joint solution in 90, a single adjustment in nine, a conditional solve in 14 and a fixed-share adjustment in one. The ordinary LP account check remained active in eight. In 102 the original priced coordinates were retained. In 12 the point shrank, at most 0.992638% in this sample. Four integer mark readings changed, at most 0.003125 bp. The earlier second-pass result below uses a different, offline search.
* The fresh sequential run took different paths because each action now starts with corrected balances. All 43,887 active positive-input observations in 42,985 successful plans were settled under the value and dust rules. The separate ordinary LP account check remained active on 4,200 plans. Frozen vaults are excluded from the active count.
* The raw borrowed-token test explains 40,174 observations. Another 3,686 claims and 27 debts exceed that test. The separate value comparison covers 3,710 of those 3,713 observations and the dust rule covers three. The earlier 24 and 3,694 counts were comparisons at the planning stage of the previous sequence. The two samples have different histories.
* [The Lean model](../formal/lean/Dusk/Accounting/InstalledHedge.lean) proves that converting two amounts at one common rate and rounding each down can increase the measured difference by at most one valuation unit over the rounded gap (`converted_gap`). As a consequence, the raw step is sufficient for the modeled controller to accept the residual without relying on dust (`recognized_raw`). This implication goes one way. It assumes the mark, the positive denominator and the raw step bound. The proof does not select the mark or prove that every state will meet the bound.
* In 5,772 repeat deposits (1,493, 1,405, 1,464 and 1,410 by seed), the rational comparison found no decline for the live cohort and no entrant above credited backing. This includes 1,980 with forfeited receipts and 3,065 with leftover value. The observed lower NAV bounds were as much as 4.33 target atoms below the pre-entry value and 6.27 below the post-entry value, rounded up. These are valuation differences at a fixed mark, not losses. They show why a universal sub-atom guarantee cannot be inferred from internal precision.
* The sequence exposed a conversion boundary after an inline refill in seed 2, hLP row 21231. Checking after that refill changed the final indexed principal from 175 to 184 atoms and the held shares from 72,590 to 74,261. The final controller and the separate account check both clear without changing either allowance.
* Both accepted price suites passed six seeds each. The two known strict-gross differences remain diagnostic. All 132 input/output captures and 36 sidecars were unchanged on the final repeat. The [live-path comparison](../formal/review_integrated.py) accounted for 3,442,504 calls across 227 families, including 3,074,250 equal, 367,791 jointly refused and 463 equal outside the model conditions. There were zero unequal outputs and zero one-sided refusals.
* The project-wide Lean audit checked 2,560 theorems, the arithmetic checks proved 2,373 claims, and 42 verifier tests passed. Kani verified all 77 harnesses on a fresh copy of the formatted source. The harness names, individual verdicts, final total and source manifest were checked separately. The comparison detected all 22 controlled input changes and 1,171 controlled output changes. The [follow-up review](FV_FINAL_REVIEW.md) records three model closures and the 15 remaining gaps in the [register](../formal/coverage.toml).
* The local SBF build passed the 231-case LiteSVM run with the full compute baseline. The scarce-cash case used 271,682 units against the unchanged limit of 274,775. The capture matched the tested binary across 2,807 transactions. Of 90 handlers in the price matrix, 67 had a successful standalone transaction. Bundles, simulations and refusals are tracked separately. The build, tests and project-wide Lean audit do not establish full instruction-level proof or release clearance.

Run `python formal/review_integrated.py target/fv/review2 --baseline target/fv --repeat target/fv/formatted --emulator target/fv/review5 --binary target/fv/formatted/artifacts/dusk.so --kani target/fv/kani-formatted` against the recorded comparison and final repeat. The separate `review_hedge.py` study below reproduces the older installed books explicitly and checks the bounded code on them. The first two offline passes are historical comparisons only.

## Historical study

The [admission review](FV_ADMISSION.md) describes the original synthetic sample. The [test harness](../programs/dusk/src/tests/support/installed_hedge.rs) compares solutions on clones of the same settled market.

## The 13.19% example

Seed 2, hLP line 24057. The old snapshot had a long exposure equal to 13.189339% of marked equity. This measures sensitivity to the borrowed asset, not a realized loss. At the final balances, one more unit of synthetic funding also changes the vault's claim. Adding just the measured gap to the old principal would leave the new share count out of the calculation.

| Field | Installed | Test reconstruction |
| --- | ---: | ---: |
| Vault srLP shares | 31,059,288 | 36,946,954 |
| Total srLP shares | 180,234,040 | 186,121,706 |
| Borrowed-token claim, whole atoms | 9,557,688 | 12,572,539 |
| Indexed principal, atoms | 4,700,226 | 12,572,540 |
| Claim minus principal | +4,857,462 | −1 |
| Borrowed-side cash | 0 | 0 |
| Priced base coordinate | 647735164076845793 | 647735164076845793 |
| Priced quote coordinate | 22574733000 | 22574733000 |

The debt and its matched internal reserve rise together. No extra tokens enter or leave custody. The vault gets a 27,381 base-atom ledger credit for the whole remainder. Including that credit, its marked value falls by 0.38435 of a base atom. The final gap is inside the four-atom raw allowance and both operational checks clear. The replay leaves the existing entry cash limits untouched.

## What was checked

The same four seeds cover 42,960 installed plans and 43,875 active positive-input observations. Only the 114 plans with a recognized residual are adjusted. Those plans contain 115 flagged vaults and 16 frozen peers. All 114 originally triggered the separate srLP account check. These counts do not estimate production frequency.

| Check | First calculation | With the second pass |
| --- | ---: | ---: |
| Plans checked in Rust | 114 | 114 |
| Original flags outside hLP value rounding after correction | 0 | 0 |
| Plans still requiring the srLP account check | 28 | 8 |
| Vaults over the separate whole-atom diagnostic | 24 | 4 |
| Both priced coordinates unchanged | 102 | 102 |
| Smaller priced point | 12 | 12 |
| Larger priced point | 0 | 0 |
| Changed integer spot reading | 6 | 6 |
| Largest relative spot difference | 0.003125 bp or less | 0.003125 bp or less |
| Maximum reduction in a priced coordinate | 1.320207% | 0.992384% or less |

The first pass solved both legs together for 110 plans and only the affected leg for four. For 20 out of the 28 with a pending srLP check, the [rational model](../formal/review_hedge.py) found a different discrete solution. The second Rust pass receives only those two principal amounts and recomputes the debt shares, position shares, balances, credits, fit, cache checkpoint and flags. This is a feasibility result. The offline search is too expensive to assume it fits the execution budget.

All before/after snapshots passed the Rust market checks. The independent comparisons checked the static share count, indexed principal, cash, live reserves, curve balances, credits, protocol pending amounts, frozen positions, both operational limits and pricing coordinates. Both at the original mark and revalued at the final mark, static holders' value per share did not fall and no active vault lost one or more of its own smallest units after credits. The largest loss at the original mark was 0.986675 of a target atom or less. A vault can gain part of a peer's fractional remainder, which can be many atoms of a finer token. None of these observations establishes a cumulative bound over repeated instructions.

## Why two checks remain different

The hLP controller compares the exposure with the value of one indexed debt step, one srLP share claim and conversion rounding. The [ordinary LP check](../programs/dusk/src/transitions/liquidity/mod.rs) uses the normalized claim of one srLP share plus one borrowed atom. With a large debt index, one debt step can be much larger. An ordinary LP move may then need the extra vault accounts, just as it does today. Without them the move can be refused while a residual remains. No new account is introduced.

In seed 2, positions line 6820, the base vault's claim after the test correction is 93.3652 quote atoms. One debt share represents 61 atoms and two represent 123. Neither is within roughly one atom. Allowing both vaults to adjust still gives a necessary principal interval of approximately 94.466 to 96.668 atoms under the two prefix inequalities and the value constraints. No indexed debt fits that interval. The simple nearest-step example alone would miss the change in ownership.

The eight exclusions under this rounding and credit rule are seed 1 positions 1842, seed 2 hLP 24639, positions 6820 and terminal 36287, seed 3 positions 8847, 8867 and 8869, and seed 4 hLP 24691. Each exclusion uses necessary bounds on both positions and an empty feasible indexed-debt set on at least one side. A skipped interval or a bounded search that finds no candidate is inconclusive and cannot count as an exclusion. These are finite rational checks under the stated model, not a proof about every possible design.

## Accounting model and depth bound

At a fixed installed mark, write E and F for the two vaults' equity in their own units. Subtract the opposite synthetic funding and these equities from the respective reserves to obtain x and y. N is the supply outside the two adjusting vaults, including frozen shares. For positive x, y and N, the continuous solution is

```text
base-vault shares  = N E / x       quote principal = E y / x
quote-vault shares = N F / y       base principal  = F x / y
```

The [Lean proofs](../formal/lean/Dusk/Accounting/InstalledHedge.lean) verify both legs at one supply, conservation, conditional value and rounding bounds, the gap numerator and an upper bound on the usable axis. The Rust prototype selects a realizable indexed debt and rounds any share change against the adjusting vault at the old marked share value. It credits the remaining whole units using the existing split. The replay checks a sub-atom remainder, unchanged cash and full live credit. Other states, especially new forfeitures and unpaid credits, require separate validation.

For a non-frozen pair, let g be one vault's fractional claim on the borrowed token minus its debt. Let v value one borrowed atom in target atoms at the installed mark and r be the post-adjustment reserve ratio in the same units. The usable axis before its own integer rounding is

```text
outside balance + holder value loss + g (v − r)
```

Seed 1, positions line 9356 had 223.236095609 priced quote atoms. Perfect matching and exact rights leave 221.033797666. Even allowing the full value rounding limit at the installed mark, the old point would need more than the conservative upper bound of 222.842527349. This implies a reduction of at least 0.1763% under these constraints. The second replay supports 221.020738358 atoms, down 0.992383%. The bound rules out zero shrink here. It does not prove that the chosen reduction is optimal or that every one of the other eleven reductions is necessary.

## Reproduction and limits

Use a separate local build directory and the project's build lock. From the worktree, run `python formal/review_hedge.py --record` in the configured offline environment. The optional two-pass test recorder writes only under `target/fv/hedge` for this study. Run `python formal/review_hedge.py` for a read-only recheck and `python -m unittest discover -s formal -p 'test_*.py'` for the verifier tests. From `formal/lean` run `lake build` and `lake env lean Audit.lean`.

The original 132 vector files and 36 baseline sidecars matched the frozen admission hashes. This reused the previous differential results without re-running the entire Lean differential suite. The new Rust snapshots and the independent arithmetic review are separate evidence. The mark and frozen offsets still come from the program. The review independently checks the fit to observed inventory and derives the inventory for unfrozen pairs. The full quote function, timing across instructions, price observations, cache consumers and interactions with other actions remain outside this proof.

At the time of the historical study, Lean audited 2,516 theorems in the project. All 1,130 active Dusk host tests and 32 verifier tests passed. The 35 ignored host tests are not included in that pass count. The two configured library lint checks passed. An extra strict test-target lint run failed on warnings and an internal Clippy crash. The coverage register still has 18 declared gaps. The historical study did not cover a fresh Kani run or independent review of the later candidate. The proofs cover mathematical components, while the bounded solver and full instructions have finite replay evidence.
