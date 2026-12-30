# Matching the hedge to the LP's actual inventory

Dusk already calculates the debt target we need. With two active vaults, the [current endpoint](../../programs/dusk/src/transitions/liquidity/hlp/integrated.rs#L223-L233) sets each vault's debt from its proportional claim on the opposite reserve. The [settlement code](../../programs/dusk/src/transitions/liquidity/hlp/engine.rs#L323-L386) converts that target to whole LP and debt shares. The [parent of PR #16](https://github.com/omnipair/dusk/blob/0603d71a/programs/dusk/src/state/market/transitions/hedge.rs#L862-L880) used collateral value minus twice debt for its desired change. The two rules agree on a constant-product pool at equilibrium. They diverge on the concentrated curve.

**The target kept tracking close to the deposit asset. The extra depth depended on funded buyers.** After 2M base sold, the fully external route delivered 70.21% extra depth for the next 1k sale and the fully internal route delivered effectively zero. A second customer can take the hedge before an arbitrageur, reducing the outside volume required.

[Settlement and cash flows](../../programs/dusk/src/tests/support/ownership_hedge.rs) · [Native tests](../../programs/dusk/src/tests/transitions/ownership_hedge.rs) · [455 measurements](ownership-hedge.csv) · [Previous fixed 2× experiment](leverage-amm.md)

## What changed

Use ordinary ownership balances `X` base and `Y` quote, after the swap. Let `p` be the live marginal price in quote per base. In this experiment there are no frozen vaults, pricing offsets or accrued funding.

| Vault | Debt for settled equity E in its deposit token | Implied gross leverage |
| --- | --- | --- |
| Base | E × Y / X quote | 1 + Y / (p X) |
| Quote | E × X / Y base | 1 + p X / Y |

After 100k of balanced external sales the targets were **1.919× and 2.088×**. After 2M they were **1.960× and 2.041×**. The actual borrowing comes from the ownership calculation. Leverage here just describes its market value. No additional concentration parameter is required.

The simulation keeps Dusk's native piecewise exact-in pricing and runs the production hLP settlement and custody checks after every slice. The new part is the quote and cash transfer before the rebuild. The previous experiment used a [Yield Basis style LP/debt market](https://docs.yieldbasis.com/dev/integration/arbitrage-and-oracle-reports) to approach 2×. This one directly exchanges the residual tokens required for neutrality. The 5 bp external discount here is an illustrative payment for that fill, different from the earlier 5 bp leverage AMM fee. The comparison changes both target and execution mechanism.

## Stress setup and results

Start at par with 1M ordinary reserves per asset, 250k per hLP vault, fixed center, 4× concentration, 1% core half-width and 4% fade. Sell 25k base per order for 80 orders. Reprice and rehedge every 5k. There are no opposing customer orders in this table.

Extra depth is the ordinary price movement divided by the modeled movement minus one, using the same starting book and net input on a fresh 1k sale. Both the seller and hedge execute before measuring the resulting spot. Each loss is the original deposit less the amount actually recovered, divided by the deposit. **A negative loss is a gain.** The test publishes and harvests fees, withdraws both positions, and sells quote hLP's base-denominated fees through the remaining ordinary curve with its 30 bp fee. The table excludes time-based funding and lending yield.

| Base sold | External share | Extra depth | Base loss | Quote loss |
| ---: | ---: | ---: | ---: | ---: |
| 100k | 100% | 50.15% | −0.022% | −0.022% |
| 100k | 0% | −0.02% | −0.006% | −0.003% |
| 500k | 100% | 52.63% | −0.056% | −0.022% |
| 500k | 0% | −0.01% | 0.021% | 0.070% |
| 1M | 100% | 57.72% | −0.107% | −0.009% |
| 1M | 0% | −0.01% | 0.013% | 0.131% |
| 2M | 100% | 70.21% | −0.209% | 0.012% |
| 2M | 50% | 38.16% | −0.144% | 0.083% |
| 2M | 0% | −0.003% | −0.034% | 0.199% |

At 2M, the next 25k sale showed +69.20%, +37.69% and −0.014% respectively. The ending prices of 0.19426, 0.15386 and 0.10854 reflect different amounts of net selling. The quote hLP position grows relative to the ordinary pool as base falls, so external depth can exceed the original +50%.

At an equal 50% price decline the outside route absorbed 671,936 gross base with a 0.073% base gain and a 0.018% quote gain. Half external absorbed 557,394. Fully internal absorbed 442,804, with losses of 0.020% and 0.061%. These rows use `price_target_bps = 5000` and shorten only the last sale.

### Who pays at 2M

| Route | Base principal | Base fees | Base total | Quote principal | Fees converted to quote | Quote total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| External | 249,458.68 | 1,064.07 | 250,522.75 | 249,426.47 | 543.08 | 249,969.55 |
| Half external | 249,362.27 | 997.67 | 250,359.93 | 249,325.89 | 466.06 | 249,791.96 |
| Internal | 249,175.30 | 909.52 | 250,084.81 | 249,131.35 | 370.01 | 249,501.36 |

Each vault pays its own hedge cost. In the external case gross principal shortfalls were 0.217% and 0.229%. Each vault's fee income is a separate claim. The trader's average total fee was 49.36 bp with external hedges and 51.66 bp internally. Ordinary holders received 6,000 base within 0.001 token under both routes. Their full curve stays in use and they still bear ordinary LP market risk.

### Uneven vaults after 2M

| Base / quote deposits | Outside share | Extra depth | Base loss | Quote loss |
| --- | ---: | ---: | ---: | ---: |
| 499,500 / 500 | 100% | 19.83% | −0.147% | 0.098% |
| 499,500 / 500 | 50% | 9.15% | −0.101% | 0.142% |
| 499,500 / 500 | 0% | −0.006% | −0.041% | 0.196% |
| 500 / 499,500 | 100% | 109.97% | −0.247% | −0.041% |
| 500 / 499,500 | 50% | 62.54% | −0.175% | 0.041% |
| 500 / 499,500 | 0% | ≈0% | −0.030% | 0.201% |

## Opposing orders and the depth comparison

When a buy order is present, it takes as much of the vaults' hedge as it requested at the end mark, subject to the quote budget set at the opening mark. Both vaults fill pro rata. The experiment counts a matched buyer as a separate funded transfer with no additional fee. It never invents one on a one-way path. Arbitrageurs can fill a stated fraction of what is left at the end mark less a discount. These are assumed capacities, with no external price impact, delay, oracle divergence or transaction cost beyond that discount.

| Route after 2M | Customer buys in base | Outside buys in base | Extra depth vs seller alone | Extra vs crossing same customers | Base loss | Quote loss |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| External only | 0 | 732,781 | 70.21% | 70.21% | −0.209% | 0.012% |
| 25% buy orders only | 497,499 | 0 | 33.31% | −0.003% | −0.184% | 0.046% |
| 25% orders then external | 497,532 | 235,256 | 70.23% | 27.69% | −0.237% | −0.018% |

The hybrid route cut outside quote requirements from 319,974 to 95,756. These are cumulative transfers across the run. The extra depth vs the seller alone includes liquidity from buyers. If the benchmark also crosses **all** buyer volume including the outside arbitrageurs before sending the remaining net base to srLP, the 70.23% figure becomes −0.005%. In other words the quote can sustain more gross selling only while someone actually takes the other side.

## Mechanics and limits

For each vault let `x` and `y` be its pro rata base received and quote delivered. At a hedge price `h` in quote per base, the base vault sells `ceil(y/h)` to replace exactly its quote deficit. Its own cost is `ceil(y/h) − x` base. The quote vault sells exactly `x` and bears `y − floor(x h)` quote. Each ends with a claim in its own token. Production settlement rebuilds shares and debt at that equity.

An unfilled hedge can be recycled through the same swap at the ending mark. Its base is sold back through the combined curve, with its quote taken from the output. The reference solve enforces net base in and quote out including that leg. Selling more base into the same pool uses up the extra spot depth. An additional control offsets both legs at their common volume-weighted execution price, which reproduces ordinary-only pricing with no hedge loss. Its fee schedule is the experiment's share-scaled floor.

For full outside fill after matching, the ordinary input follows directly from ordinary shares over total shares, plus at most two integer corrections. That path uses one curve quote per slice. Partial and internal fills use an offline binary search. No on-chain compute estimate is implied.

The [directed premium](taper.md) has a 100 bp cap at 10% of opening deposits. Each slice starts flat, so only projected new exposure sets the fee. Allocate it by base sold for each vault's hedge. With the premium disabled, external recovery after 2M was a 0.168% base gain and 0.033% quote loss. The ordinary fee floor scales 30 bp by eligible shares over ordinary shares. All steps share one fee slot with fixed holders. There is no loss taper, separate time-based funding, interest yield or protection from a failed outside fill modeled here.

**Cadence matters.** External rehedges every 1k yielded gains of 0.317% and 0.121%. Once per 25k sale they produced losses of 0.339% and 0.671%. With a 50 bp outside discount at 5k cadence both lost, by 0.160% and 0.399%. Smaller hedge intervals assume more frequent real liquidity.

## Reproduce

Run `python3 analysis/hlp-spot-depth/ownership_hedge_results.py --check` from the repository root. Omit `--check` to regenerate the CSV. Columns ending in `vs_ordinary_pct`, `vs_crossed_pct` and `vs_net_pct` compare against one seller, direct customer crossing, and direct crossing including external counterparties respectively. A zero price target selects the volume series.

The model verifies each token's cash flow, eligibility and fee backing, zero reported residual exposure, full ordinary inventory in pricing, receipt supplies, debt and shares, and both exit orders. Across the table the largest difference in principal between orders was 10 six-decimal atoms. Installed debt was within four atoms of the ideal ownership calculation. Clearing left at most two atoms of input with ordinary LPs. This is a test-only signed-flow model for base sales with independent buyer budgets. It makes no changes to live quotes, fee policy, deposit limits or stored accounts. Results matched on `aec79de4` and the [PR #172](https://github.com/omnipair/dusk/pull/172) snapshot `e888dc35`.
