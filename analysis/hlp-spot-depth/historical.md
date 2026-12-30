# hLP inventory on recorded Dusk swap flow

**Keep the daily funding limits.** In the largest sample a 0.5% unwind trigger added 2.55% average curve depth. Only 0.41% extra remained on the next same-direction trade. Base hLP lost 2.42% and quote hLP lost 3.67% after fees. Even the 0.1% trigger left a 1.01% quote loss for just 0.46% extra depth. These are modeled losses for a fixed set of depositors.

[Results for all 119 paths](historical.csv) · [Recorded swaps](../../programs/dusk/src/tests/support/historical_swaps.csv) · [Simulation](../../programs/dusk/src/tests/support/historical_hlp.rs) · [Tests](../../programs/dusk/src/tests/transitions/historical_hlp.rs) · [One-way comparison](hybrid-lag.md)

## How much depth actually survives?

The two longer samples contain 148 and 87 swaps. These runs start with equal hLP vaults and give no credit for unobserved arbitrage. Each trigger applies to the size of the open inventory that would have to be converted, measured against that vault's starting deposit. The model sells only the excess through the ordinary curve. A trigger is neither a ceiling on cumulative loss nor a target fee.

| Market | Trigger | Extra depth | Including matches | Next trade | Base net loss | Quote net loss |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| GWrm | 0.10% | +0.46% | +1.00% | +0.09% | −0.03% | 1.01% |
| GWrm | 0.25% | +1.27% | +2.58% | +0.22% | 0.94% | 2.06% |
| GWrm | 0.50% | +2.55% | +5.13% | +0.41% | 2.42% | 3.67% |
| GWrm | 1% | +4.32% | +8.60% | +0.68% | 4.96% | 6.45% |
| GWrm | 2% | +4.86% | +9.84% | +0.18% | 6.59% | 8.14% |
| GWrm | 5% | +2.51% | +5.17% | 0.00% | 6.92% | 8.19% |
| GWrm | Off | +4.63% | +8.98% | 0.00% | 6.76% | 8.10% |
| Bruf | 0.10% | +0.39% | +0.84% | −0.08% | −0.39% | 0.55% |
| Bruf | 0.25% | +1.10% | +2.24% | −0.14% | 0.47% | 1.48% |
| Bruf | 0.50% | +2.28% | +4.59% | −0.23% | 1.79% | 2.90% |
| Bruf | 1% | +4.62% | +9.39% | +15.21% | 3.98% | 5.29% |
| Bruf | 2% | +6.87% | +14.26% | +2.00% | 5.86% | 7.40% |
| Bruf | 5% | +9.18% | +19.02% | +0.07% | 6.21% | 7.69% |
| Bruf | Off | +11.84% | +24.61% | +0.07% | 5.97% | 7.54% |

**Depth measurement.** For each slice, start the ordinary-only control at the identical pre-trade reserves. Measure the absolute log change of the marginal price with the same net order, excluding the part matched by existing inventory. Sum these changes over the path and divide by the sum of the actual absolute log changes, including any same-slice unwind. Subtract one to obtain the effective depth increase. The measure weights periods by price movement, avoids cancellation on reversals and gives no depth credit for charging higher fees. The second comparison includes matched input in the ordinary control. Direct matches help customers, but that inventory is exhausted once crossed. Each comparison uses the modeled price at the start of that slice.

**Next trade** uses a separate 1,000-unit order in the direction that would add to the final inventory, without a new outside fill. A negative result means the added sale to unwind inventory moved price more than ordinary execution. The opening passive hLP contribution was +50%. Thus at 0.5% GWrm retained about 5.1% of that potential increment over the run, and 0.8% on the next trade. The whole ordinary position stays in pricing throughout.

## What changes the result?

| GWrm at 0.50% | Outside fills | Extra depth | Next trade | Base net loss | Quote net loss |
| --- | ---: | ---: | ---: | ---: | ---: |
| All swaps, equal vaults | 0 | +2.55% | +0.41% | 2.42% | 3.67% |
| Spot only, 111 trades | 0 | +2.98% | +0.55% | 1.77% | 2.20% |
| Twice opening liquidity | 0 | +4.64% | +0.31% | 1.24% | 1.66% |
| 999 to 1 base-heavy | 0 | +1.84% | −0.38% | 2.68% | 3.88% |
| 1 to 999 quote-heavy | 0 | +3.24% | +1.37% | 2.24% | 3.51% |
| Buyer after an hour | 45 | +3.97% | +0.40% | 2.35% | 3.58% |
| Buyer after five minutes | 72 | +5.07% | +0.40% | 2.25% | 3.48% |
| Buyer between every order | 147 | +8.21% | +0.41% | 1.96% | 3.20% |

Outside buyers are a sensitivity test. The timer begins when an inventory direction opens and resets on a reversal, a flat position or an outside fill. At the first subsequent order after the wait, a buyer clears both remaining legs at the previous modeled price with a 5 bp edge. Both tokens change hands. No fill occurs inside a historical order or after the final order. The model does not infer buyers from price moves or assume the indexer observed these fills. Large orders can cross the trigger and cause many resales before any buyer arrives.

## Can existing hLP rescue do the same job?

**It covers the debt-short side.** Dusk can already [pay a matching swap a recovery bonus](../../programs/dusk/src/transitions/liquidity/hlp/recovery.rs) under funding stress. A separate [flash rescue](../../programs/dusk/src/transitions/liquidity/hlp/flash.rs) can open for a solvent vault whose borrowed-token debt exceeds its claim beyond rounding. Frozen vaults and wind-downs have their own cases. A caller must actually make the payment. Eligibility does not imply a profitable execution or a willing caller.

In a separate controlled test, a 5,000 base sale left the base vault 828.758281 quote short and the quote vault 829.445691 base long. The native partial rescue quoted a 26 bp discount. The caller paid 828.758282 quote for 832.987990 base. The other vault was ineligible. Settlement passed custody checks and held its native price to within one unit at 18 decimals. Relative to the prototype's separate ordinary book, the settled ordinary position held 829.445690 more base and 827.385171 less quote. The inventory changed hands at the ordinary book even though only the short vault had a paying rescuer. This example showed no reduction in fitted ordinary liquidity. The mirror trade also passed.

The current price reader assumes hedges have been completed. With both signed positions open, the native mark before flash settlement was 0.997516 versus 0.998343 on the prototype's curve. Preserving the native mark therefore does not preserve the prototype's extra depth. The test injects the proposed open positions to check compatibility. It does not claim deployed swaps currently create them. A production adaptation would need one agreed price for that state and an explicit buyer or a priced sale for the surplus. The two-leg outside buyer above is a different assumption.

## Deposits and withdrawals

The [existing daily limit](../../programs/dusk/src/transitions/liquidity/hlp/engine.rs#L2126-L2169) meters new funding per borrowed asset across depositors. The default is 30% of that asset's pessimistic borrow depth. It uses the pre-deposit allowance and the deposit's funding at the EMA. A withdrawal frees the funding its payout represents. Swap rehedges consume no allowance. Each side of the test pool allowed 286,728.921792 units. A deposit one unit larger was refused before any fees could accrue. Removing the check would change admission even on a day without trades. These prefunded paths leave that risk untested. The uneven positions in particular need not be admissible in a single day.

At every completed order, a copy of the market sold both outstanding legs together on the real curve, applied native settlement, harvested fees in both tokens and redeemed both vaults in both orders. The comparison covers 12,586 checkpoints. Principal differed by at most five six-decimal atoms across orders. The live simulation continued from the original state. This checks a coordinated exit before buyer arrival. It does not implement a live unilateral or partial redemption queue. Each slice also checks that the short vault could cover its debt if the surplus vault sold first.

The ordinary position kept its fitted liquidity within rounding, custody backed claims, and ordinary holders earned at least 30 bp of gross input in each token within one atom. The trader pays the increased gross base fee needed to maintain that floor, initially 45 bp for the combined book. No modeled loss reimbursement comes out of ordinary fees. These are checks on the modeled flows, with no general solvency guarantee.

## Sample and model

The [Dusk mainnet indexer](https://api.dusk.omnipair.fi/api/dusk/v1/markets) served the legacy program `DuskWhswJYrzABDn8GqQD191X9RobRi5jhgGntXEdnKj` at confirmed commitment. The sample ends before December 23, 2026 UTC. Each of the 236 records has a distinct slot and transaction signature. Of these, 153 were spot swaps. The others were leverage opens, closes or liquidations. The source reported nonzero funding gaps on 77 records and zero matched recovery inputs and bonuses. A separate query returned zero indexed `HlpFlashSettled` events. This does not establish whether the historical deployment supported all current rescue paths.

| Indexed events | UTC dates in 2026 | All / spot | Opening base / quote reserves in raw atoms |
| --- | --- | ---: | ---: |
| [GWrm](https://api.dusk.omnipair.fi/api/dusk/v1/markets/GWrmPqBcmBgX3fcE3GPA6xgCUP3Cbd4DRvXHyfwu1795/events?events=SwapExecuted&limit=100) | Nov 19 to Dec 22 | 148 / 111 | 729927000 / 100000000 |
| [Bruf](https://api.dusk.omnipair.fi/api/dusk/v1/markets/Bruf5jNidVgj6PffZjQFDj31qhNPs5fBT39kt6Thww7V/events?events=SwapExecuted&limit=100) | Dec 4 to Dec 7 | 87 / 41 | 206886115500000000 / 413772231 |
| [HyDX](https://api.dusk.omnipair.fi/api/dusk/v1/markets/HyDXX2Yd4PQZjNizJthhhw9a4zMhwTAjkr3gcyr7mmG9/events?events=SwapExecuted&limit=100) | Dec 6 | 1 / 1 | 83052231500000000 / 166104463 |

The third market is a one-order check only. Each market is replayed separately in chronological order. The first `LiquidityAdded` reserves set the fixed token scales, including for spot-only runs. Gross size equals recorded input times 1M divided by that side's opening reserve and by the liquidity multiplier. At the original scale the last GWrm sale alone was 47.95% of the opening base side. Both directions use the same modeled opening value units, so combined volumes in the CSV are sums at opening par.

The model uses the native 4× piecewise curve, 1% core half-width, 4% fade, fixed center, 1M srLP per side and 500k total hLP. Each order is sliced at 5k gross. Opposing flow clears inventory at the modeled mark first. The [dynamic fee](../../programs/dusk/src/tests/support/incremental.rs) rises to 100 bp on risk-increasing input at 10% aggregate skew. It is split entirely between exposed hLPs. Participation falls linearly from full at 1% principal loss to zero at 10%, measured at joint liquidation value before fees. Legacy inventory still needs an exit. A sale through the ordinary curve can realize further losses even when participation falls to zero.

Net loss equals one minus recovered deposit-token units divided by original units. Negative means gain. Each vault receives its own principal and fees. The test uses the lower proceeds across both conversion orders for fees earned in the other token, using normal swaps after the principal exits. Worst losses include opening par. Clock time only schedules hypothetical buyers. The experiment omits interest, indexed funding changes, oracle moves, LP changes, transaction costs, trader rerouting, slippage limits and the effects of repricing on leverage decisions. It measures how the proposed mechanism handles a recorded sequence of orders. It does not reconstruct historical vault P&L, test production compute budgets or validate removing admission controls.

## Reproduction

The Rust tests use the saved CSV and require no data service. Run from the repository root with Python 3.10 or newer.

```sh
python3 analysis/hlp-spot-depth/historical_results.py --check
```

To refresh the sample against the pinned public interval, run `pwsh -File analysis/hlp-spot-depth/fetch_historical.ps1`. It checks program identity, event counts and order, prints the initial reserves and flash counts, and writes the fixture without wallet fields. The base revision `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35` produced the same 119 result rows. No production logic or market parameters were changed.
