# Rebalancing hLP through a Yield Basis style leverage AMM

**The source of the hedge matters.** At the end of 2M base sold into balanced vaults, the next 1k sale had **65.94% extra depth** with full outside execution, **35.73%** with half filled outside, and **0.49%** when both vaults rebalanced entirely inside the swap. The internal route briefly provided 37.47% extra depth after the first 25k, then dropped to −2.34% by 100k. Both vaults needed to sell base into the same one-way market.

[Reference solver](../../programs/dusk/src/tests/support/leverage_amm.rs) · [Native tests](../../programs/dusk/src/tests/transitions/leverage_amm.rs) · [All 492 measurements](leverage-amm.csv) · [Previous loss taper](taper.md)

## Equal one-way sales

The ordinary pool starts with 1M of each asset at par. The two vaults deposit 250k each, borrow the opposite asset and supply real curve liquidity. The initial passive depth increase is 50%. Dusk's piecewise curve uses 4× concentration, a 1% core half-width, a 4% fade and a fixed center. Each order sells 25k base, rebalancing every 5k in the main experiment. No offsetting customer buys are assumed.

**Extra depth** uses the next 1k base sale on a clone, including its own rehedge. From the same starting price compare an ordinary-only sale of identical net size. Divide the ordinary price move by the experimental price move and subtract one. Negative means that the hedge makes this sale move spot further. A second probe uses 25k. **Loss** is the shortfall against the original deposit after closing the vaults and harvesting and converting fees, in each depositor's own token. All entries are percentages.

| Gross base sales | Outside share of hedge | Extra depth, 1k | Extra depth, 25k | Base loss | Quote loss |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100k | 100% | 49.95 | 53.34 | 0.13 | 0.13 |
| 100k | 50% | 23.78 | 22.83 | 0.17 | 0.18 |
| 100k | 0% | −2.34 | −2.49 | 0.24 | 0.24 |
| 250k | 100% | 50.00 | 48.41 | 0.86 | 0.88 |
| 250k | 50% | 24.21 | 23.41 | 1.09 | 1.11 |
| 250k | 0% | −1.48 | −1.58 | 1.44 | 1.45 |
| 500k | 100% | 51.02 | 49.65 | 1.79 | 1.88 |
| 500k | 50% | 25.33 | 24.67 | 2.21 | 2.29 |
| 500k | 0% | −0.66 | −0.69 | 2.81 | 2.88 |
| 1M | 100% | 54.97 | 53.84 | 2.99 | 3.27 |
| 1M | 50% | 28.38 | 27.88 | 3.56 | 3.84 |
| 1M | 0% | 0.06 | 0.14 | 4.36 | 4.61 |
| 2M | 100% | 65.94 | 64.99 | 4.11 | 4.78 |
| 2M | 50% | 35.73 | 35.38 | 4.77 | 5.42 |
| 2M | 0% | 0.49 | 0.71 | 5.68 | 6.28 |

The accumulated price effect answers a different question. At 2M the routes preserved **111.19%, 59.45% and 1.98%** respectively of the spot improvement of a passive 1.5× pool over ordinary-only swaps, matching cumulative net input separately for each path. The growth above 100% is possible because the LP positions change. With full outside execution the base vault fell to 106,106 LP units and the quote vault grew to 553,708. Ordinary units stayed at 1M. With internal execution there were 801,557 hLP units combined, yet selling the hedge back through Dusk consumed almost the entire extra depth.

## Cash required and equal-price comparison

At 2M gross sales the outside arbitrageurs took 693,331 base and supplied 292,117 quote in the fully external case. Their cumulative edge marked at each fill was 1,352 quote before costs. In the 50% case outside fills took 434,147 base and supplied 160,768 quote. A partial fill changes subsequent prices and hedge sizes, so this is half of each hedge on its own path. The internal route recycled 1,190,306 base through Dusk and took 362,450 quote from combined execution for the hedges. This is cumulative turnover across the run. There was no outside transfer in that route.

The ending prices at equal volume were 0.19170, 0.15335 and 0.11077 respectively. To compare the same price movement, each path also stops at the first sale that reaches 0.50 from 1.00, shortening just the final order.

| Outside share | Gross base absorbed | Next 1k extra depth | Base loss | Quote loss |
| ---: | ---: | ---: | ---: | ---: |
| 100% | 669,804 | 52.15% | 2.28% | 2.43% |
| 50% | 565,458 | 25.74% | 2.44% | 2.55% |
| 0% | 460,915 | −0.66% | 2.63% | 2.69% |

The fully external route absorbed 45.3% more gross base than the internal route before the same decline. Its advantage in tracking loss was smaller at equal price. The CSV also includes stops at 0.98, 0.90 and 0.25. A zero in `price_target_bps` selects the fixed-volume series.

## Uneven vaults after 2M gross sales

| Base / quote deposits | Outside share | Next 1k extra depth | Base loss | Quote loss |
| --- | ---: | ---: | ---: | ---: |
| 499,500 / 500 | 100% | 19.03% | 5.10% | 5.59% |
| 499,500 / 500 | 50% | 8.27% | 5.63% | 6.07% |
| 499,500 / 500 | 0% | −0.71% | 6.22% | 6.58% |
| 500 / 499,500 | 100% | 103.34% | 3.57% | 4.31% |
| 500 / 499,500 | 50% | 58.87% | 4.30% | 5.04% |
| 500 / 499,500 | 0% | 1.73% | 5.49% | 6.19% |

A falling base price shrinks the LP position financed by quote debt and expands the LP position financed by base debt. The latter needs more base buyers to retain its depth. The opposite extreme, 99:1 and single-vault controls are included in the CSV. All paths sell base.

## What the model implements

Yield Basis has a market trading LP collateral against debt that targets 2:1 collateral to debt. Its VirtualPool can combine that leg with proportional LP redemption or issuance. [Arbitrage guide](https://docs.yieldbasis.com/dev/integration/arbitrage-and-oracle-reports), [AMM invariant](https://github.com/yield-basis/yb-core/blob/master/contracts/AMM.vy#L133-L147), [swap and safety checks](https://github.com/yield-basis/yb-core/blob/master/contracts/AMM.vy#L269-L333), [VirtualPool](https://github.com/yield-basis/yb-core/blob/master/contracts/VirtualPool.vy#L122-L163)

This simulation adapts the leverage market to two Dusk vaults, each using its opposite token as financing currency. It values the proportional LP at the end-of-step Dusk spot. The external assumption is optimistic. Arbitrageurs can immediately lay off the full allocated inventory at that price with no spread, latency, gas, flash cost or impact elsewhere. The model does not simulate an independent price series, Curve oracle policy or live Yield Basis returns.

1. Run the native piecewise exact-in quote for the ordinary share. All participating LP units take the corresponding proportional inventory changes. The full ordinary book stays in pricing.
2. For each vault let `V` be the LP value in debt tokens, `D` the debt and `L` the LP units. At 2× the leverage AMM uses `X0 = (9V + sqrt(81V² − 144VD)) / 8` and virtual reserve `X = X0 − D`. With fractional output fee `f`, set `r = sqrt(X V (1 − f))`. For `r > X`, the arbitrageur repays `r − X` debt to acquire and burn LP. For `r > V`, it mints and sells `L (r − V) / V` LP for newly issued debt tokens. Otherwise it skips. These sizes optimize one quote at the assumed mark. Reprice on the next step and reject unprofitable amounts after rounding. The solver checks the debt interval or same-side improvement and bounds invariant rounding.
3. Net the minted or redeemed underlying against the debt change separately for each vault. For falling base, both need quote and release base. The outside fraction exchanges both tokens with the modeled arbitrageur. That explicit transfer is the source of counterflow. The inside fraction sells the released base through Dusk and pays the required quote from the combined output. Compute the common ending spot by solving `combined base in − internally released base = net trader base`. The trader receives the remaining quote. The offline solver uses integer bisection and credits residual input dust to the ordinary book. No spot-mark profit is booked as cash.
4. Only the customer's gross order incurs the normal swap fee and optional inventory premium. Scale 30 bp by eligible shares over ordinary shares to preserve the ordinary fee floor and direct the entire premium to the exposed vaults with the [previous exposure weights](taper.md). The premium reaches 100 bp at residual inventory of 10% of opening receipts measured at par. The main runs assume a 5 bp leverage-market fee and full participation with no loss taper. These are illustrative settings. The previous incremental sale budget and unwind horizon do not govern these trades.
5. Close both residuals together at executable size through the ordinary curve, allocating slippage at a common rate. This hypothetical internal principal close has no additional fee. Publish waiting swap fees at the following slot, claim them through the native yield accounts, then withdraw both vaults. Sell the quote vault's base fees through the remaining ordinary book including its 30 bp fee. Calculate `loss = 1 − (withdrawn principal + converted fees) / deposit`. Per-vault losses and gains stay with their own holders. The test uses fixed cohorts within one fee slot and excludes time-based funding, lending yield and external trading costs. Both withdrawal orders are checked after the common close. Independent staggered exits can have different economics.

## Why tracking still drifts

For a proportional LP holding `x` base and `y` quote at price `p`, exact 2× sets quote debt to `(p x + y) / 2`. The base vault then holds net quote of `(y − p x) / 2`. Exact deposit-token tracking would require that residual to vanish at every step. On constant product, `p x = y`. On the piecewise curve they differ when spot moves away from the center. Even when the debt fraction followed 50% within 128 parts per million in the balanced main cases, the fully external path ended with a base-vault deficit of 921 quote and a quote-vault surplus of 25,066 base. Both require selling base. The residuals also change the exposure throughout the path.

At 2M the same balanced constant-product control lost **0.15% / 0.36%** with outside execution and **0.69% / 0.88%** internally. The piecewise runs include losses accumulated before the final unwind. In the fully external case the final principal conversion cost relative to marked NAV was only 65.86 base and 65.00 quote.

| Balanced recovery at 2M | Base principal | Base fees | Base recovered | Quote principal | Fees in quote | Quote recovered |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| External | 236,242.60 | 3,471.65 | 239,714.25 | 236,445.95 | 1,602.75 | 238,048.70 |
| Half external | 234,803.25 | 3,264.75 | 238,068.00 | 235,065.75 | 1,391.61 | 236,457.35 |
| Internal | 232,792.53 | 2,998.24 | 235,790.76 | 233,155.23 | 1,134.53 | 234,289.76 |

## Fee and cadence sensitivity

- At 2M the average total trader fee was 90.61 bp with full external participation and 97.86 bp internally. Without the inventory premium it fell to 46.79 and 48.51 bp. The respective losses rose to 5.13% / 5.26% and 6.57% / 6.63%, while next-sale depth changed by under 0.11 percentage points.
- Rebalancing every 1k lowered losses to 3.69% / 4.40% externally and 4.88% / 5.58% internally. Once per 25k order raised them to 6.35% / 6.57% and 9.97% / 9.52%. The step size changes both fee sampling and hedge execution. The CSV includes 1 and 20 bp leverage-market fees at 5k steps.
- At the 500k checkpoint the earlier [10% loss taper](taper.md) retained 6.04% extra depth with losses of 5.14% / 3.84%. The internal 2× treatment reduced both losses and used up the extra depth by then.

## Checks and reproduction

Run `python3 analysis/hlp-spot-depth/leverage_amm_results.py --check` from the repository root. Omit `--check` to write the CSV. The table contains 432 fixed-volume measurements, 12 matched-price stops and 48 cadence and fee measurements.

The test checks cash transfers by asset, debt and LP claims, fee backing, ordinary curve scale, joint and last-exit coverage, and actual withdrawal quotes and payouts. The ordinary fee floor paid at least 6,000 base within one atom for 2M gross sales. A native 10% ordinary redemption still paid its proportional inventory. The largest principal difference between withdrawal orders was 10 six-decimal atoms. The largest one-step clearing remainder was seven atoms. These checks cover the simulated path. Ordinary LPs still carry normal market risk on their own curve.

The CSV matched on Dusk `aec79de4` and the [PR #172](https://github.com/omnipair/dusk/pull/172) snapshot `e888dc35`. This test-only harness uses a separate inventory calculation while residuals are open and returns to Dusk's production settlement once they are closed. It does not implement a live oracle, a swap instruction, a compute budget, a new account layout or a change to daily limits.
