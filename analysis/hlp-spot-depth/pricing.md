# hLP spot pricing and inventory limits

> **Historical baseline at `0f18b382`.** The [concentration and inventory update](concentration.md) supersedes the fixed four bp limit, comparison figures and compute measurements below.

**Decision for review** — Protect the customer's ordinary Dusk quote, keep prior risk in the vault that owns it and reduce new positions as that risk builds. The change closes the measured trader gap. It also spends much of the additional depth that the previous design offered.

## What the quote promises

Freeze the common fees on the whole input, including any separate maturity charge. At those fees, compute the output of the entire remaining input on the ordinary book, using the same starting state and curve. The native path reads the piecewise curve directly. Oracle markets use their ownership-certified quote. This is the benchmark for a split.

First match opposing inventory at the starting price, limited to the actual surplus. Then price new inventory at the ending mark of the smaller ordinary leg. If the sum falls short due to rounding, each opening can round up to its own ceiling by at most one output atom. If the split still falls short, use the ordinary book for the entire trade. Only one execution settles.

Where fresh inventory participates, the vaults may keep up to half the combined improvement in proportion to their fresh outputs. Input fees round down in the customer's favor and remain subject to the existing total fee ceiling. Opposing flow alone delivers the full improvement. The prior inventory carry charge and flat keeper buffer have been removed. The preview field `hlp_carry_output` stays zero for compatibility.

The benchmark excludes differences caused by the temporary deposit fee, recovery bonuses or token transfer costs. It compares the same starting state each time. It does not imply the same path as a separate pool that never traded hLP inventory.

## How much inventory can be opened

Each vault marks its net opposite-token exposure in its own asset. New openings taper as exposure approaches the lower of the configured base fee rate and four basis points of vault equity. One order can use up to half the remaining room, rounded up. No fee balance funds that limit. A zero-fee market can clear existing exposure but cannot add any. Very small openings stay on the ordinary book. These limits affect participation, not admission. The shared risk EMA, funding rules and rescue pricing remain unchanged.

The cap is an opening rule. Subsequent price moves can increase exposure past it. Four basis points is a conservative parameter choice. Allowing 30 bp of exposure left a balanced base vault roughly 0.65% below holding after fees under forty consecutive sells with no external rescue. The smaller cap kept that scenario slightly positive. An extreme move or a long wait for opposing orders can still cause losses. At small sizes a keeper may receive no discount after rounding.

## Replay results

The previous benchmark was revision `08467db3`. The fixed replay sends all 272,381 historical inputs to each version, giving a common order set. The routed replay only sends an order when the quote matches or exceeds that order's historical Orca output. The two versions accept different customers. The quoted gain is calculated from the ratio of summed outputs at independent prices. At $10,000, one basis point is $1.

| 2025 UTC day and flow | Customer orders | Input value accepted | Old output vs ordinary | New output vs ordinary | Old movement saved | New movement saved |
|---|---:|---:|---:|---:|---:|---:|
| April 1 fixed | 64,270 | 100% | −4.13 bp | +0.11 bp | 41.56% | 8.76% |
| October 10 fixed | 208,111 | 100% | −1.08 bp | +0.41 bp | 35.84% | 2.99% |
| April 1 routed | 39,068 | 57.90% | −6.91 bp | +0.09 bp | 43.59% | 11.16% |
| October 10 routed | 114,227 | 60.50% | −7.34 bp | +0.33 bp | 35.70% | 3.67% |

Across both fixed days, 193,157 customer outputs improved, 79,224 tied and zero worsened against the same-state ordinary quote. On routed flow, the old average was −$7.28 per $10,000. The new average was +$0.30. Absolute log price movement fell by 4.04% across the routed sample, compared with 35.97% previously. The aggregate weights markets by summed ordinary movement, so it differs from the value-weighted output measure. Routed SOL/USDC alone saved 16.99% in April and 19.16% in October.

## Who pays

The vault owns its signed token changes, including realized trading gains and adverse movement on existing inventory. The ordinary leg receives its exact input and delivers its exact output. The replay checked ordinary inventory, shares, debt, fees and a 10% srLP redemption against the same ordinary leg with the same fee budget on 438,086 settled transitions. Those checks include both overlapping replays and modeled arbitrage. No srLP transfer was observed. The checks do not establish that srLPs earn the same future income under different market paths.

The routed SOL/USDC vaults finished +0.0179% and +0.0161% in April and +0.0247% and +0.0240% in October, in base and quote order. Across all seven markets, worst sampled routed exits were −0.0147% for base and −0.0205% for quote. Some small pools finished slightly below holding. Across fixed flow, worst sampled exits were −0.0234% and −0.0201%. Signed exits include debt, funding and income and exclude conversion costs. The [per-market table](pricing-replay.csv) includes the sample lows and times.

Forty fixed-clock sells of 25,000 into a pool starting with one million per ordinary side, a 30 bp fee and 250,000 per vault reduced spot movement by only 0.042% without keepers. Base and quote principal fell 0.1055% and 0.0491% before fee income. The net results were +0.0303% and +0.0245%. With a 999 to 1 vault imbalance, movement fell by 0.014% on sells and 0.070% on buys. These are forced stress paths. Price movement can approach ordinary execution when inventory cannot clear.

## Compute and compatibility

The local SBF build used 139,774 CU for an active hLP swap, 283,448 CU for a dynamic-fee hLP swap and 377,981 CU for the corresponding leverage open. The SOL/USDC same-slot joint shock case used 178,881 CU. Its former maximum of 162,340 CU predated the full-order comparison. The updated ceiling of 196,770 CU preserves the 10% margin.

The oracle path shares the starting ownership and invariant calculations and keeps the full ordinary quote for fallback. In the oracle concentration ramp case, that reduced 1,073,841 CU to 905,739 CU. The previous revision took 734,668 CU locally. This remains expensive and needs review before release. Stored account layouts and preview fields are unchanged.

## Evidence and limits

The [Rust regression cases](../../programs/dusk/src/tests/transitions/spot_execution.rs) cover the full-order comparison, ordinary settlement and redemption, opposing flow, zero fees, unequal vaults, exits, paired clearing and sustained trades. The separate historical replay used seven [Orca Whirlpool tapes](https://whirlpool-archive.pleiades.dev/alpha/index.html), strictly earlier [Binance marks](https://github.com/binance/binance-public-data), seasoned deposits, 4× concentration, equal vaults sized to 25% of each ordinary side and the pools' opening fee rates. The routed case allowed one simulated profitable corrective spot trade per observed second and modeled keeper costs. The replay package contains the inputs, instrumentation, assumptions, logs and 43,236 sampled exits. Two days cannot establish long-run returns, live routing or keeper availability. Independent economic review and release verification remain separate.
