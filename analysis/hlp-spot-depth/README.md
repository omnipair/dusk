# hLP spot liquidity study

**[Implemented branch and replay results](execution-results.md)** cover the actual swap, settlement, SDK and compute checks. See the [exit valuation and economic review](economic-review.md) and [acceptance criteria](implementation.md).

The earlier [tracking loss study](loss-attribution.md) covers the experimental models. It traces each vault’s losses and fees per order and compares leverage adjustment and rebalancing prices with YieldBasis.

The [opposing swaps and paired flash rescue study](external-only.md) disables all sales of hLP inventory through Dusk and checks when both vaults can actually redeem.

The [paired flash rescue study](paired-flash.md) compares internal unwind thresholds when an external buyer can clear both vaults and srLP keeps its inventory and fee claims.

The [historical Dusk swap replay](historical.md) compares unwind triggers, two-way flow, delayed buyers, native flash rescue and the daily hLP funding limit.

The [delayed or missing arbitrage experiment](hybrid-lag.md) measures retained depth, after-fee losses, exit coverage and the cost of selling inventory back through Dusk during an outage.

The [debt sized to LP ownership](ownership-hedge.md) experiment compares funded arbitrage, internal rehedging and matching customer orders using Dusk's current settlement target.

The [fixed 2× leverage experiment](leverage-amm.md) compares the two hLP vaults on Dusk's piecewise curve at equal sales volume and equal price declines.

The [directed inventory fees and participation by vault loss](taper.md) experiment measures extra depth and net tracking loss after fee harvest, full principal settlement and conversion into each deposit token.

The [initial incremental hedge and inventory fee](incremental.md) measures additional depth on the next trade, joint and individual withdrawal proceeds, fee distribution and the first uncovered exits under sustained flow.

The [immediate trader-funded hedge](trader-hedge.md) measures the next executable price after both vaults rehedge, ordinary withdrawals and fee dilution.

The [incremental hedge and withdrawal tests](inventory.md) measure one-way flow, open inventory, the first-mover advantage and the cost of converting both vaults at once. The earlier [immediate hedge experiment](native-depth.md) measures the ordinary inventory left outside pricing. The fill comparisons below are historical alternatives.

The [two-vault model and spot bonus prototype](internal/README.md) compare internal hedging with a capped output improvement across 360 cases, including 999:1 vaults. The [results](internal/results.csv) separate trader fills, settled spot, each vault's debit and exit-order rounding.

This is a decision model against Dusk `aec79de4`. It has no program entry point. Both funding policies are hypothetical. The pool and vault code remain at that revision.

The [pre-16 replay](pre16/README.md) runs the historical internal hedge and compares it with current settlement across [49 cases](pre16/results.csv). For the 100k base sale, hLP redeemed essentially its full principal while ordinary LPs received 2,763.46 less quote. Keeping the old fill and protecting the ordinary reserve product instead costs the base vault 3,352.15 base before fee income. Neither a maturity ramp nor an external hedge is part of that historical replay.

## Earlier fee-budget comparison

The first comparison used a zero principal budget. Fees can cover small fills. On a large fill, even giving up all of hLP's base fee buys little on the current curve. A fee discount alone increases the input that reaches the ordinary curve and therefore moves its price slightly further.

With 1M of each token, 500k of fully mature input-side hLP equity, 100k gross input, a 30 bp fee and no other deductions, hLP earns at most 100 input tokens. The following amounts are continuous estimates. The initial marginal price is 1 quote token per base token.

| Execution | Trader receives | Ending price | hLP fees spent | hLP principal spent | Extra trader charge | Quote needed from outside |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Ordinary settlement | 90,661.09 | 0.82690 | 0 | 0 | 0 | 0 |
| Ordinary curve, fees only | 90,743.77 | 0.82675 | 100 | 0 | 0 | 0 |
| Ordinary curve, 10 bp budget | 91,156.96 | 0.82600 | 100 | 500 | 0 | 0 |
| Matched hedge, fees only | 91,707.72 | 0.88146 | 100 | 0 | 2,020.29 | 30,569.24 |
| Matched hedge, 10 bp budget | 92,129.94 | 0.88093 | 100 | 500 | 1,541.15 | 30,709.98 |
| Full deeper curve reference | 93,486.28 | 0.87924 | — | — | — | — |

The matched rows assume a separate counterparty buys the hedge at the final pool price, without additional slippage. Dusk has no such guaranteed fill in this model. A buyer inside the original pool changes the endpoint again. On the ordinary curve, reaching the full reference output would use 3,327.26 principal after fees and leave the mark at 0.82177. With a matched hedge the same reference fill would use 2,108.91 principal after fees. Both figures are specific to the chosen settlement paths. They are not universal lower bounds.

The 10 bp example is an illustrative **remaining loss budget**. It is never reset inside the model. A fresh per-swap allowance would expose principal repeatedly. Set `priorLoss` in input tokens to consume the budget. The quote comparison alone does not select a reset interval. Giving up all fee income also leaves less yield to pay ongoing funding.

Small trades behave differently. At 3,000 input the full extra fill on the ordinary curve costs 2.985 of the 3 available fee tokens. At 10,000 it costs 33.24 against 10 available. A matched hedge also needs a minimum acceptable execution price. At 1,000 input and a 100 bp hedge discount, the fees-only matched route delivers **less** than the ordinary swap. Compare executable outputs before selecting a route.

## Historical behavior

The [two-vault replay](pre16/README.md#when-did-both-vaults-rebalance) covers the earlier version. Before PR 14, both vaults could rebalance after one swap. PR 14 limited the post-swap correction to one vault. With 250k in each vault, correcting both cut the quote vault's residual from 8,857.57 base to less than 0.00005 base on the 100k trade. Withdrawal order still changed its payout by 3,176.03 quote.

Before [PR 16](https://github.com/omnipair/dusk/pull/16), the [spot handler](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/instructions/spot/swap.rs#L129-L155) adjusted vault leverage ahead of pricing, then rebalanced afterward. The [solver](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/state/market/transitions/hedge.rs#L188-L365) simulated future spot ratios and searched within a cash limit. The adjustment changed the trader's fill. The [debt clearance](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/state/market/transitions/hedge.rs#L1034-L1067) still settled indexed interest, and [unfinished rebalancing](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/state/market/transitions/hedge.rs#L1118-L1130) could remain pending. No separate line in that path passed every unit of accrued interest to that trader.

The [PR's accounting record](https://github.com/omnipair/dusk/blob/cc6956e7/programs/dusk/AUDIT_STATUS.md#L47-L48) identifies reserve conservation, reuse of funding headroom, and tracking losses. Its [integrated transition](https://github.com/omnipair/dusk/blob/cc6956e7/programs/dusk/src/math/hlp_integrated.rs#L1-L5) priced ordinary reserves and rebuilt ownership and indexed debt together. The [current implementation](../../programs/dusk/src/transitions/liquidity/hlp/integrated.rs) retains this distinction. The matched route below is a new hypothetical hedge source. It does not claim to reproduce the old solver.

## Reproduce

From this directory run `node --test model.test.mjs` and `node sweep.mjs > scenarios.csv`. No dependencies are required. The [sweep](scenarios.csv) covers input size, age, fee splits, remaining budget and external hedge slippage. Each scenario starts from the same unit price. Amounts are whole tokens. All charges and losses are denominated in the input token, and output and missing debt are in the opposite token. In the ordinary deposit scenarios, all rows including `current` share the hypothetical maturity fee to isolate the effect of hLP. The actual program still prices ordinary deposits immediately.

### Ordinary deposits and age

**hLP age** in the comparison is the number of slots since a modeled deposit. Its eligible fraction is `1 − 2^(−age / 300)`. The slider scales the depth contribution, spendable share of fees and illustrative loss allowance. At 150 slots, 29.29% of 500k, or 146,446.61, is eligible. At 300 slots it is 50%, at 600 slots 75%. This assumption creates no withdrawal delay and changes no outstanding hedge or debt. It is separate from the program's [same-slot fee eligibility](../../programs/dusk/src/state/market.rs#L714-L717).

Use a 300-slot half-life as a sensitivity assumption. This is one minute using [Dusk's 200 ms slot constant](../../programs/dusk/src/constants.rs#L128). The model makes deposits live at once. Only the fee calculation ages. For a single proportional ordinary deposit, let live input reserve be R, pending reserve P and input after the base fee x. Pending falls by a factor of two each half-life. The extra input charge is

```text
F = x² P / (R (R − P) + x P)
b = x − min(F, gross/2 − base fee)
```

At the cap the mature-only fill may be exceeded. With no other fees, 1M plus 10M fresh on each side and 300k input, F is 64,285.71 and output is 230,769.23. Every case starts at the same marginal price. As time passes no token balance is blended back into the live curve. With age zero hLP supplies no quote improvement. A 1,500-slot linear reset would have a different decay profile.

### Follow-up on daily hLP limits

Revisit removing the dedicated hLP funding limits once the dynamic depth fee is modeled. The [two market-wide buckets](../../programs/dusk/src/state/market.rs#L720-L730) track new funding by borrowed asset. They are shared across depositors. A base hLP deposit consumes quote capacity and vice versa. [Deposits and exits](../../programs/dusk/src/transitions/liquidity/hlp/engine.rs#L2124-L2167) count funding at the EMA. The [default allowance](../../programs/dusk/src/state/market.rs#L480) is 30% of the borrowed side's [pessimistic borrow depth](../../programs/dusk/src/transitions/lending/mod.rs#L1029-L1040) per default day.

Compare capped and uncapped funding in a separate experiment, including deposits with **no subsequent swaps**. A swap fee collects zero in that case even though debt and utilization can rise immediately. Measure funding outstanding, utilization, ordinary withdrawal capacity and accrued interest independently of swap output. Keep the market outflow breaker and admission-depth assumptions fixed. This study changes no limits.

### Ordinary curve with a contribution

H is the mature portion of the input vault's equity, at par. The baseline pays `R b / (R+b)`. The desired output on depth T = R + H is `T b / (T+b)`. Set `z = b H / T`. The extra input required to buy the target from the ordinary curve is `b z / (R−z)` when z is below R. Otherwise the live curve cannot reach that output. The vault can supply up to its eligible fee plus the unused loss limit. Only the input vault pays. Fees for ordinary shares, the protocol and junior are unchanged.

### Matched hedge with a trader charge

Assume the base hLP vault initially owns H base and H borrowed quote. On the deeper curve, input u gives `t = u/T` and price `p = 1/(1+t)²`. The vault receives Ht base and sells `H t/(1+t)` quote. An independent buyer must deliver that missing quote. At price `p(1−d)`, with execution discount d, buying it costs more than the base received by

```text
C(u) = H t (t + d) / (1 − d)
u + max(0, C(u) − available fees − remaining principal budget) = b
```

The model uses the positive quadratic root once. The trader pays the uncovered cost before execution. The vault removes its extra base plus any principal loss proportionally from the pool. The released quote and outside proceeds repay debt. Its residual quote claim equals residual debt and ordinary LPs retain their own constant product. The model reports a failed fee cap if net curve input falls below half the gross trade. Actual matched inventory, fill guarantees, account settlement and compute remain open. This per-trade charge is distinct from ongoing indexed borrowing interest, which is excluded from both scenarios.

## Evidence and limits

A discarded fee-only implementation with the maturity charge used the existing endpoint reconstruction. An identical LiteSVM fixture gave these **whole-transaction** compute counts against the original SBF binary. These figures do not measure the newer native spot-depth experiment.

| Fixture | Original CU | Experimental CU | Change |
| --- | ---: | ---: | ---: |
| Ordinary | 96,655 | 96,757 | +0.11% |
| Fresh ordinary deposit | 96,662 | 98,638 | +2.04% |
| Fresh hLP | 133,983 | 134,413 | +0.32% |
| Mature hLP | 223,021 | 227,695 | +2.10% |
| Mature concentrated hLP | 306,175 | 312,668 | +2.12% |

These measurements used 1B atoms per side, 300M input, a 30 bp base fee and, for the hLP cases, two 100M deposits. They do not price an external hedge or principal settlement. The experimental program passed its default tests. Expanded price-integrity runs at 80 cases with seeds 2 and 4 could not witness an identical net input across two integer fee schedules in the loss test. Seed 1 passed. The two failures remain unresolved. No proof of production safety or sandwich prevention follows from the model.

The simulation uses continuous amounts and one constant-product segment. It assumes negligible latency, sufficient inventory, no accrued funding, no other movements and a unit starting price. It omits transfer fees, liquidation, oracle blending, cash-gated rebalancing and multi-band crossings. Its proportional fee budget is optimistic. Live fee eligibility, rounding, junior seniority and the actual protocol cut can reduce it. Zero principal spent here means no new execution debit. Holders still carry existing funding and market risks.
