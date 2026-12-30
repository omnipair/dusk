# Clearing both hLP vaults in one flash rescue

On the 148-swap GWrm path, immediate access to a buyer increased extra curve depth from **2.55% to 6.33%** at a 0.5% unwind trigger. The final 1,000-unit trade still had only **0.40% extra depth**. Net tracking losses fell by 0.20 percentage points for base hLP and 0.22 for quote hLP. On the 87-swap Bruf path, both losses rose slightly. A paid rescue can cost more than waiting for opposing customers.

[All 159 scenarios](paired-flash.csv) · [Rust session](../../programs/dusk/src/tests/support/paired_flash.rs) · [Tests](../../programs/dusk/src/tests/transitions/paired_flash.rs) · [Source orders and baseline methodology](historical.md)

## Equal vaults at a 0.5% unwind trigger

The first two columns identify the recorded flow and the modeled external buyer. A buyer with no delay can bid between consecutive orders. The 5 bp case caps the native discount. A 500 bp ceiling leaves the native schedule intact. The no-buyer controls set the discount to zero and reproduce the earlier no-fill outcomes.

| Market | Buyer | Fills | Extra depth | Next trade | Base net loss | Quote net loss |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| GWrm | None | 0 | +2.55% | +0.41% | 2.42% | 3.67% |
| GWrm | Native, no delay | 85 | +6.33% | +0.40% | 2.22% | 3.45% |
| GWrm | Native, 5 minutes | 49 | +4.25% | +0.40% | 2.39% | 3.61% |
| GWrm | Native, 1 hour | 39 | +3.91% | +0.40% | 2.40% | 3.63% |
| GWrm | 5 bp cap, no delay | 75 | +5.92% | +0.41% | 2.12% | 3.36% |
| Bruf | None | 0 | +2.28% | −0.23% | 1.79% | 2.90% |
| Bruf | Native, no delay | 27 | +3.06% | −0.22% | 1.85% | 2.95% |
| Bruf | Native, 5 minutes | 16 | +2.67% | −0.23% | 1.80% | 2.92% |
| Bruf | Native, 1 hour | 6 | +2.42% | −0.23% | 1.79% | 2.90% |
| Bruf | 5 bp cap, no delay | 24 | +3.04% | −0.22% | 1.79% | 2.88% |

The opening 500k hLP position could add 50% over 1M of ordinary liquidity per side. The GWrm native run retained 12.7% of that potential increment over the path, and 0.8% on the next order. The last GWrm order alone sold 47.95% of the original base reserve. There is no assumed buyer after it. The next trade continues in the direction of open inventory, so an extra sale to unwind exposure can erase the benefit or even make that trade move spot more than the srLP-only control.

## Unwind and inventory sensitivity

Each trigger applies separately to each vault's inventory measured at executable conversion size as a fraction of opening principal. Selling the excess back into Dusk can absorb most of the price-depth benefit. At higher triggers accumulated losses reduce hLP participation. These results use the uncapped native schedule with no buyer delay on GWrm.

| Trigger or vault split | Extra depth | Next trade | Base net loss | Quote net loss |
| --- | ---: | ---: | ---: | ---: |
| 0.10% | +1.08% | +0.09% | −0.06% | 0.98% |
| 0.25% | +2.91% | +0.22% | 0.87% | 1.98% |
| 0.50% | +6.33% | +0.40% | 2.22% | 3.45% |
| 1% | +8.73% | +0.70% | 4.36% | 5.79% |
| 2% | +8.40% | +0.15% | 6.62% | 8.02% |
| 5% | +9.10% | +0.17% | 6.56% | 8.17% |
| No internal trim | +6.39% | +0.04% | 6.79% | 8.29% |
| 0.50%, base 999 to quote 1 | +4.06% | −0.39% | 2.55% | 3.73% |
| 0.50%, base 1 to quote 999 | +7.49% | +1.38% | 2.05% | 3.30% |
| 0.50%, equal, 111 spot swaps only | +6.24% | +0.53% | 1.73% | 2.14% |

Loss is in each vault's own token after a joint liquidation of any remaining inventory, native principal redemption, fee harvest and conversion of the other fee token. The lower total across the two conversion orders is used. A negative loss means a gain. The 0.5% native GWrm run had worst intermediate exit losses of 2.73% and 3.45%. Across 15,738 checkpoints in all scenarios, the maximum principal difference between exit orders was four atoms. These are coordinated exits in copies of the state.

## Who pays?

In the controlled 5,000 base sale at a settled price EMA, the base vault spent 832.296294 base to cover 828.758281 quote of debt. The quote vault sold its 829.445691 surplus base for 825.919795 quote. The buyer received **1,661.741985 base** and paid **1,654.678076 quote**. Both sales were priced at a 26 bp discount to the guarded price. The reverse test exchanged the roles. Neither vault receives a claim on the other's principal.

The model uses the [native flash quote and begin transition](../../programs/dusk/src/transitions/liquidity/hlp/flash.rs) for eligibility, the affordable discount ceiling and the aggregate flash receivable. A new paired settlement debits the exact collateral, credits the actual simulated buyer payment, clears both signed positions and invokes the native joint hedge rebuild. The existing single-vault settlement would send the residual to the ordinary book. The paired session instead locks the prototype's ordinary inventory before either leg. The native price reader assumes an already completed hedge, so the simulation uses the higher of its price, the explicit open curve price and the symmetric risk EMA, all expressed in the sold token's direction. The buyer pays at least that price less the discount. The vault's debt leg cannot release more collateral than the native quote allows.

Every accepted rescue meets the following checks.

- Both token balances reconcile with the outside transfer, debt and custody. No flash receivable remains. Underpayment by one atom or a mismatched receivable discards the entire staged session.
- Ordinary quantities and the modeled spot stay fixed through rescue. The native rebuilt book covers at least the locked amount on each axis, with no tolerance for negative differences. A native 10% srLP burn is checked separately. The comparison is against the explicit open-position book. A live integration would need the same book for share moves while hedges remain open.
- srLP's claimable swap fees stay unchanged through the rescue. The fee custody and liabilities stay intact. Any index increment is covered by the prior fractional remainder. Across each path, the ordinary cohort earns at least 30 bp of each input token within a single atom. The dynamic inventory fee goes entirely to the exposed hLPs.

Across the 159 paths the model accepted 4,180 rescues. The largest projected shortfall on either ordinary axis was **0.351481 of one atom**. Even that fails the coverage check. Where enabled, the buyer may requote once, taking one atom less collateral and paying one atom more. Only a successful staged bid commits. This recovered 439 fills across the scenarios. The ordinary guard still rejected 577 opportunities including controls with requoting disabled. On GWrm at 0.5%, the native schedule produced 85 accepted bids, 55 with insufficient buyer margin and seven blocked by the ordinary check. Without the second bid, the separate path cleared 70 and blocked 24. Earlier fills change later inventory.

## Assumptions and reproduction

This is a Rust research extension. It changes no live instruction, account layout, daily funding limit or deployment. The current single-vault settlement remains intact. Only an eligible solvent short paired with opposite surplus can use this experiment. It leaves frozen vaults, terminal cases and single-leg positions to their existing paths. It assumes zero transfer fees, an external route and no interleaved Dusk operations during a session. It does not establish production compute cost, transaction availability, the behavior of interleaved callers or compatibility with the current on-chain open-inventory price reader.

The [saved Dusk indexer data](../../programs/dusk/src/tests/support/historical_swaps.csv) has 236 distinct historical swaps in three markets. The third market has only one order and no interval for a buyer. Sizes, order, sides, slots and times come from the sample. Public source links, normalization and fixed 4× concentrated curve assumptions are in the [baseline report](historical.md). Extra depth compares summed absolute log price movement with an ordinary-only control at the same starting points and same net input after direct counterflow. The next-trade probe uses 1,000 units in the direction that builds more inventory. Net losses include ordinary and inventory fees and exclude funding and interest. This experiment keeps the 100 bp peak inventory fee, 1% to 10% participation taper, 5k maximum gross slices and 1M ordinary reserves per side.

The native risk EMA advances with the recorded slot gaps using the 10-minute default and the last modeled mark. All other accrual clocks stay fixed for the cohort. A bid occurs only before a later recorded order, after the stated minimum elapsed time since the direction opened. No final fill is assumed. The buyer must earn at least 1 bp against the modeled spot after rounding. That is an optimistic assumption about external execution. No historical arbitrage fills or independent external quotes were available in this sample. Higher costs can eliminate bids, particularly with a 5 bp ceiling. Rejections leave inventory available for the next customer or internal unwind. The zero-incentive cases match the historical no-buyer controls.

The [CSV](paired-flash.csv) records all order counts, buyer transfers, rejections, fee floors, peak exposures, exit probes and changes from the no-buyer controls in percentage points. `cap_bps` is an upper bound on the dynamic discount. `sum_discount_bps` and `avg_discount_bps` describe accepted quotes before the market price guard and rounding. `max_rejected_shortfall_nad` is in 12-decimal units. One six-decimal token atom is 1,000,000 of these units. `trigger_bps=0` disables internal trimming. All volume sums across different token sides use the opening par normalization.

Run from the repository root with Python 3.10+ and the Rust toolchain.

```sh
python3 -B analysis/hlp-spot-depth/paired_flash_results.py --check
python3 -B analysis/hlp-spot-depth/historical_results.py --check
```

The same cases were run on base revision `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35`.
