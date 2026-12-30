# hLP depth with delayed or missing arbitrage

**Timing and capacity both matter.** With no opposing customers, a buyer clearing the entire hedge every 100k of sales preserved **48.36% extra depth over the run**. Limiting that buyer to 20k base each time cut the increase to **16.10%**. With no buyer at all, reducing participation after losses left old inventory exposed. The first unsupported withdrawal ordering appeared at 1.545M of sales.

[Simulation](../../programs/dusk/src/tests/support/hybrid_lag.rs) · [Stress tests](../../programs/dusk/src/tests/transitions/hybrid_lag.rs) · [Measurements](hybrid-lag.csv) · [Exit coverage failures](hybrid-lag-stops.csv) · [Immediate settlement comparison](ownership-hedge.md)

## Balanced vaults after 2M sold

Start with 1M of each asset in ordinary liquidity and 250k of each in its respective hLP vault, at par. The native Dusk curve has 4× concentration, a 1% core half-width, 4% fade and a fixed center. Each order sells 25k base in five 5k slices. Arbitrage intervals are measured in gross base sold. An interval of 100k means a fill after four orders. No wall-clock trading rate is assumed.

**Run depth** compares the seller's cumulative net input with the base actually added to the ordinary curve to reach the ending price. **Next depth** compares the price move of another 1k sale with the move of an ordinary-only sale at the same starting book and net input. Both figures are percentage increases over ordinary liquidity. The next sale includes the modeled hedge policy. The opening passive increase was 50%. **Loss** is the percentage shortfall after exiting and collecting fees in the original token. A negative number is a gain.

| External execution | Run depth | Next depth | Base loss | Quote loss | Mean seller fee |
| --- | ---: | ---: | ---: | ---: | ---: |
| Every 5k | +58.21% | +70.21% | −0.21% | 0.01% | 49.36 bp |
| Every 25k | +57.86% | +69.74% | 0.36% | 0.68% | 55.52 bp |
| Every 100k | +48.36% | +50.69% | 2.47% | 2.97% | 75.46 bp |
| Every 100k, at most 20k base | +16.10% | +6.94% | 11.40% | 8.57% | 100.47 bp |
| Every 500k | +10.30% | +2.68% | 10.55% | 9.22% | 87.88 bp |
| Offline | Stopped at 1.545M | — | — | — | — |

These runs have no opposing customer orders. Buyers pay the current marginal price less 5 bp when they arrive. All available inventory clears unless a capacity limit applies. No backdated fill price, off-pool impact, time-based funding, lending income, price rebound or recenter is assumed. There is no timer-driven change to the curve.

With a full fill every 100k, the inventory premium collected 5,654.04 base. Base hLP received 1,681.66 and quote hLP received 3,972.39 of that premium in base. Including ordinary swap fees and conversion of the quote vault's fees after withdrawal, recoveries were **243,820.33 base and 242,566.03 quote**. The ordinary fee index paid 6,000.00 base. Disabling the premium left run depth at +48.33% and raised the respective losses to 3.16% and 3.27%.

## What if depositors exit while waiting?

A separate clone of the same path skips the scheduled buyer on that sale. The two vaults sell their remaining inventory together through the ordinary curve at executable size. The test settles through Dusk, collects fee claims and exercises both withdrawal orders. Quote hLP converts its base fees on the remaining market at 30 bp including price impact. The independent check for leaving base hLP until last lets quote hLP sell all its excess base first, then asks whether base hLP can still repay the quote shortfall.

| Full external fill every | Sales so far | Base loss before → after | Quote loss before → after |
| --- | ---: | ---: | ---: |
| 100k | 2M | 2.50% → 2.47% | 3.02% → 2.97% |
| 500k | 500k | 14.38% → 10.75% | 8.29% → 6.72% |

At the first 500k fill the external buyer saves the extra curve impact of closing the outstanding position. It cannot erase the loss from carrying the inventory while base fell.

## Complete outage

The baseline lets participation decline linearly from full at 1% gross principal loss to zero at 10%, independently for each vault. Separately claimable fees do not count toward principal. Even when new participation stops, a quote deficit becomes more expensive to buy back as the base price falls.

| Base sold | Next depth | Base active | Quote active | Base loss | Quote loss |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100k | +49.97% | 100% | 100% | 0.29% | 0.27% |
| 250k | +35.45% | 65.00% | 77.11% | 3.71% | 2.79% |
| 500k | +3.98% | 0% | 14.33% | 14.38% | 8.29% |
| 1M | 0% | 0% | 0% | 45.25% | 14.55% |
| 1.54M | 0% | 0% | 0% | 91.65% | 17.43% |

The following 5k slice fails the last-exit coverage check. The test records the last payable state and stops that scenario. This is an offline diagnostic and imposes no live withdrawal restriction. A more aggressive 5% loss cutoff postponed the first failure to 1.795M. Adding an inventory-based participation reduction that reached zero at 10% open exposure completed the 2M run but still lost 53.82% and 13.82%.

## Fallback when a buyer is missing

An additional test reduces the old exposure itself. After customer matching and any arbitrage, calculate how much each vault would have to convert at the joint exit price in its own token. When that amount exceeds a chosen fraction of its deposit, sell the proportional excess through the ordinary curve. Each vault pays for its own sale. A trigger is a pre-trade sizing rule, with realized exposure depending on the resulting price. The ordinary reserve product or piecewise scale must remain backed.

| Outage with no customer buys | Run depth | Next depth | Base loss | Quote loss |
| --- | ---: | ---: | ---: | ---: |
| 0.5% trigger | +0.48% | +1.35% | 0.78% | 1.10% |
| 2% trigger | +2.00% | +4.67% | 3.50% | 4.18% |
| 5% trigger | +3.35% | −0.86% | 8.97% | 10.30% |

All three completed 2M of sales. At 0.5%, the vaults sold 764,603 base back through Dusk. The small remaining depth increase is consistent with almost all additional volume returning to the market. With a 100k arb interval and this same 0.5% rule, the next 1k sale just after a fill showed +80.69% extra depth but the full run achieved only +9.08%. The hedge spent most of the initial benefit between fills.

## Customer matching

In the following runs a real quote buyer requests up to 25% of each seller's net base. It takes existing and new inventory pro rata before the arbitrageur. Its quote budget is bounded at the opening price and it executes at the live mark. This is a separate funded order without an additional fee. Actual filled amounts can be smaller than requested. The crossed benchmark gives the ordinary pool the same customer matching opportunity by subtracting actual matched base from the input.

| External availability | Run vs seller alone | Run vs direct crossing | Next vs seller alone | Base loss | Quote loss |
| --- | ---: | ---: | ---: | ---: | ---: |
| Every 5k | +58.22% | +18.67% | +70.23% | −0.24% | −0.02% |
| Every 25k | +58.12% | +18.59% | +70.09% | −0.07% | 0.18% |
| Every 100k | +57.53% | +18.14% | +67.95% | 0.56% | 0.89% |
| Every 500k | +45.89% | +9.42% | +47.43% | 3.11% | 3.36% |
| Offline | +29.70% | −1.47% | +21.56% | 7.17% | 6.45% |
| Offline, 0.5% fallback | +33.91% | +0.43% | +34.39% | 0.51% | 0.83% |

With arbitrage every 100k, customers bought 497,073 base and arbitrageurs bought 231,987. The largest remaining hedge after customer fills was 15,191 base at the undiscounted mark. A 20k cap per 100k interval therefore gave the same outcome. The next-sale improvement after accounting for direct customer matching was 25.98%. During a complete outage with customer orders but no fallback, that figure was effectively zero.

## Uneven vaults

All rows after 2M sold, without opposing customers.

| Base / quote deposits | Treatment | Run depth | Next depth | Base loss | Quote loss |
| --- | --- | ---: | ---: | ---: | ---: |
| 499,500 / 500 | Arb every 100k | +25.01% | +12.02% | 3.38% | 3.77% |
| 500 / 499,500 | Arb every 100k | +68.38% | +85.79% | 1.96% | 2.48% |
| 499,500 / 500 | Offline, 0.5% fallback | −0.21% | −0.22% | 0.92% | 1.20% |
| 500 / 499,500 | Offline, 0.5% fallback | +1.16% | +3.52% | 0.72% | 1.06% |

Without the fallback or buyers, the base-heavy path first failed the joint close at 1.470M. The quote-heavy path first failed the base-last check at 1.630M.

## Accounting and reproduction

- The [existing dynamic charge](../../programs/dusk/src/tests/support/incremental.rs) scales 30 bp to preserve the ordinary fee floor. It adds a premium that reaches 100 bp at 10% of opening receipts, using the mean of existing and projected exposure, with residual units compared at opening par. The full premium goes to the hLP vaults by their pre-sale and post-sale hedge weights in base. Their fee balances stay distinct from principal.
- The [inventory ledger](../../programs/dusk/src/tests/support/hlp_inventory.rs) represents signed positions with LP shares and opposing debt during delays. Production settlement runs when the inventory clears, including hypothetical exit. Previously credited sub-share remainders stay in custody and out of tradable principal. The model checks both tokens' cash, ordinary scale, full fee allocation, debt and share claims, and a native ordinary redemption. The largest principal variation between withdrawal orders after a common close was ten six-decimal atoms. These are test-only transitions on fixed cohorts in one fee slot. No production pricing, deposit limits, on-chain account changes or compute budget are included.
- Run depth is `100 × (net_input / ordinary_base_in − 1)`. The denominator includes all base sold back through Dusk. At fixed curve shape this compares net volume to the ordinary volume that would reach the same ending spot, up to atom rounding. The crossed version uses `net_input − matched_base` in the numerator. Next depth is `100 × (ordinary_price_move / modeled_price_move − 1)`. When a probe cannot clear, its depth field is empty. The CSV also contains a 5k probe. Order, fee and premium amounts are cumulative in whole tokens except fields labeled in bp or atoms.
- In the [CSV](hybrid-lag.csv), `after` is the actual path, `before` simulates missing that scheduled arrival on a clone, including any selected fallback, and `last` is the final covered state before a failure. `arb_interval = 0` means no external buyer. `trim_bps = 0` disables forced sales. `inventory_fade_bps = 0` disables the additional inventory-based taper. Neither switch disables the loss taper.
- Run `python3 analysis/hlp-spot-depth/hybrid_lag_results.py --check` at the repository root. Omit `--check` to regenerate the tables. The 108 paths produced 942 snapshots with 103 completed runs and five recorded stops. Results matched on Dusk `aec79de4` and [PR #172](https://github.com/omnipair/dusk/pull/172) snapshot `e888dc35`.
