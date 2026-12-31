# Concentration, execution and hLP inventory

The [guided inventory proposal](guided-inventory.md) updates the OP-GAMM limit below. The native calibration is unchanged.

## Decision for review

Keep the market creator's choice of band widths. The program now varies how much **new** exposure each vault may take on native concentrated spot swaps. The narrower setting delivered the better incremental fill at the same fees. The wider setting reduced total movement more on the fixed order set. No existing market is reconfigured.

| Starting band or projected end, whichever allows less | Ceiling in bp of that vault's equity |
|---|---:|
| Core | 12 |
| Shoulder | Midpoint of core and tail, rounded down |
| Tail | Lower of 4 and the base fee rate in bp |

The extra room above the tail limit fades linearly to zero as the full input after common curve charges, before maturity and splitting, reaches 1% of the starting input reserve. Use the fitted book point and the existing input-coordinate branch selector. This takes no extra swap solve. Current exposure consumes room and losses reduce participation. One trade can open half of remaining room, rounded up. A zero fee disables new openings. CPMM and oracle-guided markets retain their prior limit.

The size rule is per order. Several small trades can use more inventory than a single large trade. The 12 bp ceiling applies to marked exposure at entry. It cannot cap subsequent losses if the asset moves substantially. Opposing trades can still close the position.

## Why the center can stick

At finalized slot 487781889, the [META/USDC account](https://explorer.solana.com/address/Aqf1Lis3tP3mekaos41qbANmub3bri3iTDMrtRmTgP1r) showed a center of 1.901365, upper edge near 2.0202, last trade 2.246079 and a pending target of 1.970941. It had 0.278657 META and 6.064533 USDC reserved. The full move failed the depth funding test. Both dynamic surcharges were enabled.

When an already deferred move is still unaffordable with usable reserves, the native controller can schedule half the distance for a later slot, down to the configured minimum step. It fits that smaller target before recording its retention requirement. The next decision rechecks the direction, EMA, inventory and funding. A same-slot operation cannot commit the retry. There is no new fee, forced srLP contribution or transfer from lending. An empty reserve cannot activate this retry.

A port to the layout-compatible `dusk-sdk-v4.0.0` source allowed a local replay of the 5,248-byte live account. With no intervening trades, the fourth eligible decision deployed the bucket at 1.910062. Depth per srLP share rose from 9,947,136,939 to 9,950,333,049 in program units. This used an older account layout than the PR and is a reproduction of one decision sequence. It does not establish binary identity, continuous tracking or upgrade compatibility.

## Historical comparison

The replay uses 272,381 Orca orders across seven pools on April 1 and October 10, 2025 UTC. The fixed run sends every order. Routed runs accept at least the historical output and allow simulated outside trades using earlier Binance observations. Orders accepted can differ. Markets start with one million units per ordinary side and 250,000 per seasoned vault. Valuations include signed in-kind balances, debt, interest and earned fees. They exclude conversion costs. Keeper fills, external execution costs and market marks are modeled. Treat these observations as scenarios.

The four-times runs use the individual pool fee assumptions of the [earlier pricing replay](pricing.md), a 60-second center EMA and a 10 bp minimum step. The protected bucket had no new funding in these runs. The first table compares a split with the entire same-state ordinary order after the same common charges. One bp equals $1 per $10,000 of benchmark output. Movement saved is the reduction in summed absolute log price moves. Reserve balances are measured separately.

| Routed core / outer | Tail share of volume | Movement saved by hLP | Output gain per $10k | Worst end return, base / quote |
|---|---:|---:|---:|---:|
| 1% / 5% | 54.57% | 4.72% | $0.317 | −0.0103% / −0.0100% |
| 1% / 20% | 16.39% | 4.21% | $0.249 | −0.0254% / −0.0138% |
| 1% / 40% | 0.30% | 4.05% | $0.200 | −0.0262% / −0.0137% |

On the 1% / 5% configuration, routed SOL/USDC alone saw 21.21% less movement. The fixed orders improved 209,998 times and tied 62,383 times. No fixed or routed customer had a worse executable fill at matched common charges. The worst sampled exits across both modes were −0.0369% base and −0.0516% quote. The older 4 bp limit saved 4.04% of routed movement with a $0.295 gain per $10,000. The 30 bp trial with the same size taper saved 5.48% with a $0.338 gain, at higher one-way risk.

Comparing **entire price paths** on fixed orders, the 1% / 40% configuration reduced movement 39.26% against 1% / 5% and raised aggregate output by $4.65 per $10,000. That includes the band change. Creators should compare widths with their own order sizes, fees, peak amplification and inventory mix. A 1% core and 40% outer edge means 100 bp core half-width and 3,900 bp fade.

## Production settings on other order flows

To isolate the controller, keep the same new hLP rule and toggle only the retry. Use the observed 10× peak, 1.5% / 6.25% widths, 600-second center and volatility half-lives, 10 bp minimum step, 25 bp base fee, 20/30 bp volatility/divergence caps, 0.002/0.003 coefficients and 420-second risk EMAs. The old compounding parameter is absent from the new layout. The order tape still comes from the seven Orca pools.

| 10× replay | Prior controller | With retry |
|---|---:|---:|
| Fixed swap transitions moving center | 282 | 883 |
| Routed swap transitions moving center | 219 | 689 |
| Routed tail volume | 35.94% | 35.71% |
| Routed hLP output gain at matched fees per $10k | $0.185 | $0.174 |

More frequent moves did little for tail volume. Total fixed-path movement rose 2.89% with the retry and output increased $0.056 per $10,000. With the retry, the routed output was $3.35 per $10,000 below an ordinary reference with the volatility surcharge disabled. The same-fee improvement is much smaller than the cost of that component. The controller can use an existing reserve sooner. Changing fee policy is a separate decision.

## One-way stress and accounting

For a total of one million base units sold at a 4 bp fee, no keeper and equal 250,000 vaults, the 1% / 5% results were as follows.

| Orders | Movement saved | Base net | Quote net |
|---|---:|---:|---:|
| 40 | 0.0420% | −0.0877% | −0.0394% |
| 400 | 0.0303% | −0.2786% | −0.0689% |
| 4,000 | 0.0296% | −0.3337% | −0.0809% |

At 4,000 sells the 30 bp trial lost 0.851% and 0.211% respectively. With the chosen cap and 500 base against 499,500 quote, returns were −0.3360% and −0.0821%. The larger base vault case returned −0.3312% and −0.0793%. These fixed-clock stresses illustrate exposure without natural clearing. Sustained one-way depth largely disappears. Shortfall collection and the ability to fund a two-token exit still matter.

The matched control executes just the ordinary leg with the same fees. It compares reserve balances, fees, funded debt, interest and a 10% srLP redemption using the normal rebuild accounts when required. Across seven configurations and both modes, 2,688,892 matched settlements passed, including modeled arbitrage. That is evidence against a transfer to hLP on those paths. It cannot establish market-wide loss immunity. A direct product-curve calculation before settlement rounding differs from the executable benchmark in some stress cases. No executable order in the comparison was worse.

[Pool-level results](concentration.csv) include worst final and sampled vault returns in percent. [One-way cases](concentration-stress.csv) cover both directions, vault sizes, fee rates and keeper intervals. A zero interval disables keepers. The other stress cases assume eligible clearing at a fresh mark, an optimistic bound. The [controller tests](../../programs/dusk/src/tests/transitions/amm.rs) and [spot tests](../../programs/dusk/src/tests/transitions/spot_execution.rs) run independently of the historical input archive.

## Local compute

The full LiteSVM suite passed with 233 cases and 81 instructions on matching Dusk and leverage delegate binaries. Maximum measured CU were 139,839 for active hLP, 326,282 for active concentrated hLP, 285,910 for hLP with dynamic fees and 378,072 for the corresponding leverage open. An oracle ramp swap used 905,761 CU. No budget was raised. The suite does not isolate the additional fit on the exact live retry path. Oracle headroom and independent economic review remain open before release.
