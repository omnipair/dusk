# Trader-funded hLP rehedging on Dusk's piecewise curve

**Immediate internal rehedging retained effectively 0% of the added spot depth.** Both vaults sold the asset the trader just sold. The trader could pay the entire shortfall in the quote, but the next trade started at the ordinary market price. This result assumes both vaults return to their deposit assets within the swap, no external buyer, a fixed curve center and all ordinary inventory in pricing.

This is a [Rust quote and settlement experiment](../../programs/dusk/src/tests/support/trader_hedge.rs) with [native tests](../../programs/dusk/src/tests/transitions/trader_hedge.rs). It has no instruction entry point. The fee change below is an experimental comparison only.

## A sale of 100,000 base

Ordinary inventory starts at 1M base and 1M quote. The native curve has a 4× center, a 1% core half-width and a 4% fade. The two vaults start with 250k of each deposit token. A 30 bp fee leaves 99,700 base to trade.

| Execution | Quote to trader | Spot in quote per base |
| --- | ---: | ---: |
| Ordinary control without hLP | 95,814.311779 | 0.894982953285 |
| Combined liquidity before hedging, provisional only | 97,593.861074 | 0.954121101404 |
| Both hedges charged to trader | 95,814.311779 | 0.894982953284 |

The initial trade crossed one boundary. The vaults together then had 33,233.33 extra base and needed 32,531.29 quote to restore their positions. Selling that base moved the curve across another boundary. It raised about 30,751.74 quote, leaving **1,779.549295 quote** to withhold from provisional output. The trader pays this once. The vaults' target equities stay unchanged before settlement rounding.

| Base / quote vault deposits | Cost attributable to base vault, in quote | Cost attributable to quote vault, in quote | Settled spot |
| --- | ---: | ---: | ---: |
| 250,000 / 250,000 | 889.774648 | 889.774648 | 0.894982953284 |
| 499,500 / 500 | 1,777.769746 | 1.779549 | 0.894982953285 |
| 500 / 499,500 | 1.779549 | 1,777.769746 | 0.894982953283 |

Costs use the same average execution price for both vaults, apportioned by the input each resold. Components are independently rounded. They are paid by the trader. After 20 consecutive 25k base sales at 30 bp, the balanced and both 999-to-1 cases all ended at 0.460073905 to nine decimals, as did the ordinary control.

## Why both methods agree

The first calculation executes against the full funded curve. It then clears both vaults' net resale together on the ordinary inventory from the first leg's endpoint. The second calculation independently keeps all LP positions in the pool for the entire hedge.

Let `f` be the share of LP units owned by the two vaults together and `x` the trader's net input. If the vaults remain active, they receive their fraction of the hedge trade too. Total volume `g` must solve `g = x + f × g`, so `g = x / (1 − f)`. The same factor scales the curve reserves. With a fixed center and shape, scaling both reserves and input together reaches the same spot through every piecewise segment. The trader receives the ordinary fraction of that larger output after restoring hLP. The test runs the full scaled trade through the native curve and measures its output and spot independently.

The result depends on immediately selling all residual inventory back into this pool. Keeping depth through [inventory carried across trades](inventory.md) or matching a real opposing order changes that assumption.

## Who pays

- **Ordinary principal.** Every experimental swap also ran Dusk's unmodified settlement from a clone with the same vaults and fee. Ordinary inventory agreed exactly in normalized units after settlement. Burning 10%, 50% and 99.9999% of ordinary shares showed zero incremental shortfall in either token. The tests also require no inventory held outside pricing, no vault residual exposure, full reserve custody and successful withdrawals in either vault order.
- **Rounding.** A separate no-hLP market has different share and debt rounding. The largest srLP redemption shortfall against that control was one atom on an isolated trade and five atoms across a path. The largest hLP principal shortfalls on the piecewise curve were seven atoms after a single swap and twenty at the path checkpoints. Each atom is 0.000001 token. These are measured values for the fixtures.
- **Fees.** At 30 bp, the 100k example produces 300 base in fees. Eligible hLP receives about 100 of it. Ordinary shares earn 200 against 299.999999 in the no-hLP control. This dilution already exists under current sharing. Paying for the hedge alone leaves it in place.
- **Protecting ordinary fee income.** In a separate run the trader pays a total rate of `ceil(30 × eligible shares / ordinary shares)` bp, recomputed before each trade. In the example this is 45 bp, or 450 base, with 300 for ordinary LPs and about 150 for the vaults. Output falls to 95,680.044401 quote. A no-hLP market charging the same 45 bp has the same output and spot to rounding. The smaller move comes from 99,550 net input. The test checks cumulative ordinary fee claims against the separate 30 bp no-hLP control in each input asset. The highest rate reached 54 bp.

## Test coverage and reproduction

- [168 swaps at 30 bp](trader-hedge.csv) and [168 fee comparisons](trader-hedge-fees.csv) cover both directions, six sizes from 1k to 500k, the native bands and a constant-product control. Splits include balanced, 99 to 1, both orientations of 999 to 1, either vault alone and neither vault.
- Across all 168 initial 30 bp cases, the next 1,000-token same-direction quote matched the no-hLP control to the atom. The maximum absolute retained fraction of the provisional spot improvement was under 0.0000005% with active hLP. The percentage is `100 × (settled spot − ordinary spot) / (combined spot − ordinary spot)`. Tiny signed values reflect rounding.
- [56 repeated paths](trader-hedge-paths.csv) have checkpoints after twenty 25k sales and after a 700k reversal. All concentrated reversals crossed four boundaries. Against the matched-fee no-hLP control the maximum spot difference was below 4.42 × 10⁻¹¹ and the largest output difference was eight atoms.
- The inverse quote check never trimmed the 30 bp isolated outputs. In two of the 336 isolated swaps and four of the 1,176 path swaps, the calculated fractional ownership differed from the native plan by less than an atom. The experiment used Dusk's native ownership rounding only after checking identical cash output and agreement of both independent marks within 10⁻⁹. The tables flag these cases.
- The same tables were reproduced on main `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35`. All runs use six-decimal mints, eligible seeded vaults, zero protocol share, same-slot trades and no funding accrual. The experiment excludes oracle guidance, existing pricing offsets, recovery, frozen vaults, time-varying fees other than the tested top-up, live token transfers and on-chain compute measurements. It does not change deposit limits, fee maturity or the deployed program.

From the repository root, run `python3 analysis/hlp-spot-depth/trader_hedge_results.py --check` to rebuild and verify the tables. Omit `--check` to refresh them. In the CSVs, resold quantities and fees use input tokens, costs and outputs use output tokens, and columns ending in `_atoms` contain integer mint units.
