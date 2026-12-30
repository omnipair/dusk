# Can hLP hedge entirely with opposing swaps and paired flash rescue?

**Yes for market making if withdrawals can wait.** No sale back into Dusk is mechanically required to quote. Such a sale gives hLP a way to reduce a position when the next customer trades the wrong way and a rescue buyer will not pay. Removing it leaves that risk with the vaults. A matching order can arrive after the vaults have already lost money, and paying for a rescue can lock in a loss.

[66 replay scenarios](external-only.csv) · [708 simulated withdrawal requests](external-exits.csv) · [Rust implementation](../../programs/dusk/src/tests/support/external_only.rs) · [Tests](../../programs/dusk/src/tests/transitions/external_only.rs) · [Recorded orders and scaling](historical.md)

## How much depth survives?

The two longer histories use 1M ordinary units per side and 250k per hLP vault. Full initial participation could add 50% over srLP alone. Here the risk calculation values signed inventory at spot. No inventory, including outstanding principal or fee assets at withdrawal, is sold back through the market. The fills in the table are hypothetical paid rescues.

| Market and recorded orders | Buyer checks | Fills | Extra depth over srLP | Share of initial extra depth | Next trade | Base net loss | Quote net loss |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| GWrm · 148 | Customers only | 0 | +4.86% | 9.71% | +0.00% | 6.76% | 8.10% |
| GWrm | Before each later order | 67 | +8.58% | 17.17% | +0.09% | 6.65% | 8.24% |
| GWrm | Also during gaps | 77 | +9.63% | 19.27% | +0.13% | 6.53% | 8.15% |
| Bruf · 87 | Customers only | 0 | +12.03% | 24.06% | +0.07% | 5.94% | 7.53% |
| Bruf | Before each later order | 30 | +11.17% | 22.33% | +0.20% | 6.16% | 7.64% |
| Bruf | Also during gaps | 34 | +13.23% | 26.45% | +0.27% | 6.17% | 7.57% |

**Depth** compares summed absolute log spot moves to srLP alone, starting each slice at the same spot with the same unmatched net input. Divide control movement by simulated movement and subtract one. Direct matches move no spot and receive no credit in this measure. They absorbed 2.11% of GWrm and 5.64% of Bruf net input with one buyer opportunity between orders. The next trade is a separate 1,000-unit order adding to the remaining exposure, or base input when flat. No extra buyer is assumed before this order.

**Net tracking loss** is one minus the ratio of marked principal plus both fee claims to original deposit, all in each vault’s own token. These figures include paid rescue costs. Open positions and other-token fees are valued at the modeled spot. Their eventual proceeds can differ. No interest, indexed funding, external execution costs, or changes to depositor cohorts are simulated.

**Why depth fades.** The dynamic inventory fee goes entirely to exposed hLPs and reaches 100 bp at 10% aggregate skew. Participation falls linearly from full at 1% loss to zero at 10% loss on each vault’s principal before fees. On GWrm with one buyer check per gap, principal ended at 224,967 base and 225,057 quote out of 250,000 each. Only 0% and 0.22% of the respective vault shares still participated. Clearing the remaining 283 quote deficit and 991 base surplus would not reverse earlier losses. The 10% threshold stops new risk and cannot cap losses on existing positions.

## Separating the changes

The [previous replay](paired-flash.md) gave GWrm +6.33% extra depth, +0.40% on the next trade and 2.22% / 3.45% net losses with a 0.5% internal unwind trigger and one buyer check between orders. That study liquidated the remaining positions and converted fees on Dusk for the exit calculation. This study never does so. To isolate the sizing change, we also kept the previous hypothetical liquidation test with all actual internal sales disabled.

| Same buyer schedule | Risk valuation | Extra depth | Next trade | Base net loss | Quote net loss |
| --- | --- | ---: | ---: | ---: | ---: |
| GWrm | Hypothetical close | +6.39% | +0.04% | 6.79% | 8.28% |
| GWrm | Spot | +8.58% | +0.09% | 6.65% | 8.24% |
| Bruf | Hypothetical close | +12.69% | +0.23% | 6.18% | 7.62% |
| Bruf | Spot | +11.17% | +0.20% | 6.16% | 7.64% |

The `close` rows retain the previous joint and standalone coverage tests. The `spot` rows use positive marked equity to size participation and weight fees. This removes a liquidation coverage test and does **not** establish that the position can be sold at that mark. Both sets use the same marked loss definition above.

| Spot valuation, one buyer check | Extra depth | Next trade | Base net loss | Quote net loss |
| --- | ---: | ---: | ---: | ---: |
| GWrm · 999:1 base to quote | +7.24% | <+0.01% | 6.71% | 8.29% |
| GWrm · 1:999 | +10.34% | +0.18% | 6.49% | 8.13% |
| Bruf · 999:1 | +12.35% | +0.04% | 6.25% | 7.70% |
| Bruf · 1:999 | +16.12% | +0.93% | 6.01% | 7.43% |
| GWrm · balanced, 111 spot orders only | +18.90% | +2.56% | 7.78% | 8.21% |
| Bruf · balanced, 41 spot orders only | +25.59% | +3.16% | 8.21% | 7.79% |

## What if depositors ask to leave?

After every order, a separate copy of the balanced market receives a request to redeem both vaults in full. An immediate attempt can call a buyer on demand. If that fails, both vaults stop taking new risk. Customers can still clear old inventory at spot and the ordinary pool handles only their remainder. A buyer can clear both legs together. The simulation harvests fees in their original tokens and checks principal redemption in both orders once positions are flat. Each request is independent.

| Flow | Buyer checks | Immediate | Delayed and paid | Still open at end | Median delayed wait | Longest completed wait |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| GWrm | Customers only | 44 | 104 | 0 | 541 min | 56.77 h |
| GWrm | Before each later order | 36 | 111 | 1 | 189 min | 106.66 h |
| GWrm | Also during gaps | 40 | 107 | 1 | 60 min | 106.66 h |
| Bruf | Customers only | 0 | 86 | 1 | 1.65 min | 64.04 h |
| Bruf | Before each later order | 22 | 64 | 1 | 1.29 min | 44.16 h |
| Bruf | Also during gaps | 26 | 60 | 1 | 1.29 min | 2.87 h |

The rows start from different paths. A vault that stops quoting early can be flat more often. These are modeled observation times conditional on each path, with unresolved requests excluded from wait statistics. The last request in each paired run has no more observed flow. In a separate frozen-price probe, the final GWrm state with one check per gap had no bid immediately or after one hour. A buyer at six hours could pay, yielding 6.65% and 8.24% losses including marked fees. Bruf still had no bid after six hours. No clock guarantees settlement.

## Assumptions and checks

- The [236 observations](../../programs/dusk/src/tests/support/historical_swaps.csv) include 153 spot swaps and one isolated HyDX order. We reuse recorded sizes relative to opening reserves, sides and timing on the native 4× piecewise curve with a fixed center and 5k maximum slices. This is a counterfactual replay of the recorded orders.
- Buyers are simulated. The main case uses the native discount schedule capped at 500 bp, checks eligibility, and requires a 1 bp edge after rounding against the modeled mark. No external price or real keeper fills are observed. Additional checks fall at 0, 1, 5, 10, 30, 60, 120 and 360 minutes after an order, only inside the observed gap. We interpolate slots and use the preceding mark. The CSV also varies minimum delay, discount cap and minimum edge. The on-demand exit probes ignore the scheduled minimum delay.
- Every customer slice asserts zero sales of old inventory to Dusk. The ordinary book moves only for its share of unmatched customer input at the piecewise curve quote. A trader-funded base fee preserves at least 30 bp of gross input for ordinary holders within one token atom. That base fee starts at 45 bp. The inventory fee is additional.
- An accepted [paired rescue](../../programs/dusk/src/tests/support/paired_flash.rs) requires payment and preserves ordinary quantities, spot and fee claims. On GWrm with one buyer check per gap the test accepted 67, found no bid 72 times and rejected 8 on the srLP check. On Bruf the counts were 30, 52 and 4. No srLP transfer funded the modeled rescues. This tests the modeled path and provides no general solvency or withdrawal guarantee.
- In the CSV, `spot_only` filters the recorded orders, while `valuation` selects the risk calculation. `base_mark` and `quote_mark` exclude fees. `now`, `1h` and `6h` are independent attempts at the end of the run. Unpaid requests have blank payout losses. Mixed-token volume uses opening par.

Run from the repository root with Rust and Python 3.10+.

```sh
python3 -B analysis/hlp-spot-depth/external_only_results.py --check
python3 -B analysis/hlp-spot-depth/paired_flash_results.py --check
```

Base revision `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35` reproduced both new CSVs. All 19 shared zero-trim trading paths matched the prior control. This is test-only code. Production caps and settlement rules are unchanged.
