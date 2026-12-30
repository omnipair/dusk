# Can the two hLP vaults hedge each other?

**A one-way swap gives both vaults the same hedge order.** Both end up long the input and short the output relative to their respective debt and target holdings. They can share the cost of an internal execution at one price. Neither supplies the missing opposite asset to the other. The ordinary pool clears the remainder.

## Shortest implementation

Use the existing [output bonus arithmetic](../../../programs/dusk/src/transitions/liquidity/hlp/integrated.rs#L235-L274) after ordinary pricing. Keep current curve coordinates and charge only the output vault. For a base sale the quote vault pays. Reverse the direction and the base vault pays. An empty or exhausted output vault gives ordinary execution. This improves the fill while retaining the ordinary post-swap price. It cannot reproduce the smaller spot move of a larger market.

The [test-only prototype](bonus.rs) was inserted into [spot preparation](../../../programs/dusk/src/transitions/amm/swap.rs#L587-L614) in a temporary archive. In all 60 fixed-price cases, the actual quote builder and finalizer matched the model within one output atom and the ordinary price within 10⁻¹¹. It needs one constant-product calculation and two ceilings. No iterative hedge search or additional counterparty is needed for this path.

The current bonus pays for funding recovery. The experiment uses its bonus field for [correct separation of rounding](../../../programs/dusk/src/transitions/liquidity/hlp/engine.rs#L429-L448) only in clean fixtures with zero recovery. Keep the economic reasons distinct in a real implementation. Apply one shared ceiling when recovery is present, preserve existing holder fee liabilities and use a persisted, depleting per-vault allowance. The prototype supplies a one-shot allowance externally. Do not refresh the 9 bp on each swap. Preview and execution must agree on the debit. No daily limit was changed.

## Results

[Full sweep](results.csv) and [native readings](native.csv). Each run starts with 1M ordinary reserves per side, 500k combined hLP equity at par, six decimals and a 30 bp input fee. The 100k base sale ordinarily pays 90,661.09 quote and leaves spot at 0.826897. Added depth means extra **per-side reserves implied by the fill**, as a percentage of the 1M starting reserve. It does not measure the marginal price after settlement.

| Balanced vaults, 100k sale | Added depth | Output | Base loss | Quote loss | Spot after settlement |
| --- | ---: | ---: | ---: | ---: | ---: |
| Full participation | 50.00% | 93,486.28 | 1,684.68 | 1,434.27 | 0.824370 |
| 9 bp left in each | 5.24% | 91,072.10 | 225 | 225 | 0.826559 |
| 9 bp plus fee ceiling | 3.10% | 90,909.07 | 150 | 123.97 | 0.826672 |
| Ordinary spot plus capped output bonus | 2.81% | 90,886.09 | 0 | 225 | 0.826897 |

Full participation targets 0.879236. Keeping that mark while charging only each vault's individual tracking loss leaves 34,337.79 excess base and a 30,191.02 quote shortfall. Ordinary custody cannot settle that token mix. Both vaults pay their own costs when the pool executes their hedge, but spot moves further. In this family a positive input-side loss always worsens the spot move. At fixed ordinary product the input balance becomes R + x + input loss, whereas a smaller spot move requires less than R + x.

| Input / output hLP at 100k gross | Added depth with 9 bp | With fee ceiling | With ordinary spot and fee ceiling | Extra output at ordinary spot |
| --- | ---: | ---: | ---: | ---: |
| 250k / 250k | 5.239% | 3.102% | 2.807% | 225.00 |
| 450k / 50k | 4.823% | 3.102% | 0.550% | 45.00 |
| 495k / 5k | 4.730% | 3.102% | 0.055% | 4.50 |
| 499.5k / 0.5k | 4.721% | 3.102% | 0.005% | 0.45 |
| 500k / 0 | 4.719% | 3.102% | 0% | 0 |
| 5k / 495k | 5.751% | 3.102% | 3.102% | 247.93 |

At 167k with equal vaults the screened two-vault fill adds 349.26 output, equivalent to 1.74% additional depth. Holding ordinary spot adds 225, equivalent to 1.11%. The full 500k is eligible throughout this experiment. No deposit maturity or dynamic fee ramp is assumed.

## Model and checks

Use input and output units at initial price one. Let x denote the net sale, R the ordinary reserve, i and o the participating depths of the two target vaults, T = R+i+o, t = x/T and s = t/(1+t). The trader gets T·s. The ordinary position after its share of the fill is (R·(1+t), R/(1+t)). Each unit of participating depth has gained t input and spent s output.

The input vault sells i·t + Li to restore i·s output. The output vault sells o·t for o·s − Lo. Both receive the same average execution price on the ordinary curve. Solving these equations and retaining R² gives

```
Li = i·x² / (R·T − i·x)
Lo = o·x²·T / ((T+x)·((R+x)·T − i·x))
ordinary end = (R+x+Li, R−T·s+Lo)
```

The [model](model.py) verifies each vault's cash identity in rational arithmetic, floors trader output and rounds each own debit up. It searches off-chain for the maximum additional depth in this family within each remaining allowance. The 1, 9 and 30 bp scenarios use separate budgets. Full participation is an uncapped stress. The optional screen9 sensitivity limits the combined end-valued debit to the nominal fee by allocating the ceiling by starting equity and translating the output side conservatively at (R/(R+gross))². Fees remain with their existing owners. The fixed9 variant uses only output capacity with the same total ceiling and 9 bp limit.

- For 354 nonzero proposals the [native probe](probe.rs) tested keeping the deeper mark and debiting each vault's hypothetical mark loss. Every one failed current token reconciliation. Six zero-contribution controls required no such check.
- The actual internally cleared allocations passed all 360 state settlements, token custody checks, zero residual checks and exits in both orders. The largest exit-order difference was two mint atoms. Maximum deviation from planned payout was six atoms. The general experiment supplies hypothetical endpoints to the current finalizer. The fixed9 variant also tests independent preparation through the existing bonus helper.
- As a pricing check, the ordinary unmodified market valued a reversal of the first fill without another subsidy. Positive results occurred in 40/60 full cases, 10/60 at 9 bp and 30/60 at 30 bp. None appeared at 1 bp or with either screened policy. This one diagnostic cannot establish safety for repeated subsidized trades, split orders, replenishment, or other market conditions.
- These are native Rust tests on pinned Dusk aec79de4. The fixtures seed existing balances directly. Admission capacity, accrued funding, actual token transfers, concentrated or guided prices, interactions with distress and recovery, and SBF compute remain outside these tests.

## Reproduce

From this directory run `python3 -B test_model.py` and `python3 -B run.py --check` for the saved data. Run `python3 -B run.py` with Python 3.12+, Git, Cargo and the locked dependencies for the native replay. Use `REPLAY_GIT=git.exe` for a Windows-managed worktree in WSL. All injected Rust code lives in the temporary source copy.
