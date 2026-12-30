# hLP spot execution on the local branch

> Historical results before the trader pricing change. See [current pricing and replay](pricing.md) for the revised policy and measurements.

**Review status** — The new spot route settles on the program and the next swap starts from the resulting mark. The main economic concern is the cost to the trader when directional inventory stays open. The main compute concern is an oracle-guided swap that applies a concentration ramp. Neither a release nor a deployment was performed.

[Exit valuation and economic review](economic-review.md) · [Acceptance criteria and prior changes](implementation.md) · [Protocol and storage](../../programs/dusk/README.md#hlp-vaults) · [SDK exits](../../packages/dusk-sdk/README.md#spot-inventory-and-two-token-hlp-exits) · [Rust checks and replay](../../programs/dusk/src/tests/transitions/spot_execution.rs)

## Recorded spot flow

The replay uses **153 recorded spot orders** across three markets. It preserves the slot gaps and scales each input relative to that market's opening reserve. These are counterfactual results on a common Dusk pool. No historical earnings, external execution prices or guarantees are inferred. [Source and sampling](historical.md) · [All 18 runs](slot-replay.csv)

| Flow | Base / quote hLP | Paired purchases | Less spot movement | Trader output vs ordinary | Base net vs hold | Quote net vs hold |
|---|---|---:|---:|---:|---:|---:|
| GWrm, 111 orders | 1 / 1 | disabled | 32.06% | −1.98% | −0.028% | −0.261% |
| GWrm | 1 / 1 | 7 | 31.22% | −0.99% | −0.066% | −0.311% |
| GWrm | 999 / 1 | disabled | 21.00% | −1.76% | +0.002% | −0.254% |
| GWrm | 1 / 999 | disabled | 38.87% | −1.98% | −0.055% | −0.269% |
| GWrm | 1 / 999 | 5 | 37.32% | −1.18% | −0.094% | −0.323% |
| Bruf, 41 orders | 1 / 1 | disabled | 30.09% | −0.47% | +0.587% | +0.367% |
| Bruf | 1 / 1 | 6 | 30.07% | +0.62% | +0.594% | +0.344% |

HyDX has one spot observation. Its results are in the CSV. Each enabled buyer takes a whole eligible offer only if the collateral value at Dusk's executable mark covers payment, with the actual simulated EMA and zero external costs. Real liquidity and profitability are unknown. In GWrm, these purchases helped traders but slightly reduced both hLP returns.

### Where the GWrm difference came from

Each column is measured in the asset that vault received on deposit. This example uses balanced vaults and opposing customer flow alone.

| Percent of initial deposit | Base | Quote |
|---|---:|---:|
| Marked signed principal after indexed funding, before shared income | −0.58229 | −0.67565 |
| Credited and pending fee and interest income | +0.55415 | +0.41511 |
| **Net relative to holding** | **−0.02814** | **−0.26054** |
| Indexed funding already included in principal, valued at each order's start | 0.75211 | 0.83473 |
| Principal difference with that marked cost added back | +0.16982 | +0.15908 |

The inventory charge is already in the signed principal. Counting it again as yield would double count it. Marked funding exceeds the shortfall here. Adding it back is an attribution estimate, since a different funding policy could also change the positions traded. There is no independent reference series to identify market loss or prove impermanent loss cancellation.

## Sustained flow and immediate clearing

[All 48 fixed-clock runs](spot-execution.csv) isolate trading without an accrual period. Each synthetic path has forty 25,000-unit orders. The first three rows use the same base-selling sequence. Instant and periodic clearing assume a hypothetical buyer with the EMA set to the terminal mark for that quote only. They are optimistic scenarios.

| Flow and vault ratio | Buyer interval | Less spot movement | Inventory fee, bp | Trader output vs ordinary | Base net | Quote net |
|---|---|---:|---:|---:|---:|---:|
| Sell, 1 / 1 | none | 11.85% | 811.93 | −7.91% | +0.149% | +0.091% |
| Sell, 1 / 1 | every tenth | 24.77% | 399.63 | −3.58% | +0.155% | +0.100% |
| Sell, 1 / 1 | every order | 34.85% | 43.85 | +0.21% | +0.177% | +0.125% |
| Sell, 999 / 1 | none | 6.41% | 660.42 | −6.47% | +0.165% | +0.099% |
| Buy, 999 / 1 | none | 16.48% | 1,088.65 | −10.66% | +0.085% | +0.138% |
| Alternating, 1 / 1 | none | 36.07% | 7.67 | +0.20% | +0.218% | +0.215% |

With balanced vaults and no buyer, the vaults directly filled 14.00% of sell input by value. Principal before shared income finished +0.00623% and +0.01051%. The large charge protects the vaults at a material cost to execution. Routers may reject these fills, so replaying a fixed order stream cannot establish that the volume will remain. The fee schedule needs economic review before rollout.

### Reading the numbers

- The fixture starts with 1M of each token at par, six decimals, 4x peak amplification, 100 bp core half-width, 400 bp fade, 30 bp swap fee, 500k total seasoned hLP and no public loans. The fixed-clock CSV omits quote hLP size, which equals 500,000 minus base hLP. Rows named `spotGWrm` and `spotBruf` use spot only. Unprefixed market rows in that CSV stress the swap path with all 236 recorded orders, including leverage flow.
- Less spot movement is one minus the ratio of summed absolute log price changes. Each control starts from the same pre-trade state with the entire order on the ordinary curve. This measures realized price impact, not a percentage of TVL. The timed control settles a cloned market. The fixed-clock control uses the same piecewise geometry and common fees.
- Output compares summed trader proceeds valued at pre-trade marks. The inventory fee is input-value weighted. Net equals signed full-exit value at the terminal mark plus income, relative to the original quantity deposited. Synthetic directional results omit time accrual, external transaction costs and token transfer fees. Separate on-program checks exercise transfer fees.

## Implementation decisions and limits

- The neutral hedge still uses the actual ownership mix. When the borrowed side's claim equals debt, equity is the target claim. Gross leverage equals total marked LP value divided by that claim's value. The ratio changes across bands. It is 2x for an equal-value pair.
- [Spot routing](../../programs/dusk/src/transitions/amm/spot_inventory.rs) uses all ordinary shares. A positive ordinary leg establishes the endpoint. At most 15/16 of an order matches existing inventory first. Fresh exposure is weighted by hLP shares, remaining room up to 1/8 of target equity and a linear reduction to zero at a 10% marked inventory loss. These are implementation defaults, not calibrated thresholds. Mark changes can take existing exposure beyond the opening limit.
- The opening charge funds the difference to the endpoint plus a 5 bp keeper allowance on delivered inventory. The carry charge directs ordinary output to the exposed vault for the adverse move on its previous position. New risk is limited by remaining fee headroom. Carry is also limited to half the ordinary input. The 50% aggregate ceiling, rounding, jumps and unrelated price moves can leave uncompensated losses.
- [Maturity](../../programs/dusk/src/transitions/amm/maturity.rs) uses pending receipt counts across three mints. Within one constant-product segment the uncapped input charge is `x² P / (R (R − P) + x P)` with live effective input reserve R and its pending portion P. Crossings use bounded native piecewise inversion. The actual mixed execution can differ when routing, fee caps or oracle weighting intervene. Genesis liquidity is seasoned. There is no separate stale reserve price.
- [Paired purchases](../../programs/dusk/src/transitions/liquidity/hlp/spot_flash.rs) use the more protective live or EMA price with an average inventory discount from zero to 5 bp. The same flash interface verifies actual payment. A purchase cannot guarantee availability of a buyer. The legacy funding recovery and terminal waterfall remain separate.
- Orders below 256 input atoms after divergence, a book with only the locked ordinary share minimum, a frozen book, an active flash, or a funding recovery window can leave spot on ordinary liquidity. The stress gate uses the existing 25 bp funding threshold plus one atom. Leverage and liquidation still price on the ordinary path. Those trades and external mark changes can move inventory without paying the new spot charge.
- A signed withdrawal transfers a surplus or requires the exiting holder's share of a shortfall. Positive amounts round down and payments round up. There is no new withdrawal queue. A holder without payment funds can wait for counterflow or a paid purchase. One-token automation may also need clearance. A last holder cannot be billed for a forfeited short. Existing freezes, liquidity checks and terminal losses still apply. No Jupiter conversion is bundled.
- The new ledger preserves account sizes and interprets legacy counters only after a version tag. It requires upgraded clients. Rolling back to old bucket-writing software after activation would require migration or settlement.

## Compute and correctness

LiteSVM transaction CU with locally built SBPF v3 artifacts, compared with the same build of audit commit `e888dc35`. Values are measured maxima for the named scenarios. The oracle peak is the transaction applying a scheduled concentration change. The last row below includes other work in the transaction.

| Scenario | Audit base | Branch |
|---|---:|---:|
| CPMM advanced slot | 109,083 | 109,732 |
| Dynamic fees with hLP | 271,262 | 281,082 |
| Joint shock, same slot | 164,349 | 178,004 |
| Joint shock, one day | 341,670 | 348,598 |
| Concentrated with public interest | 332,999 | 336,510 |
| Concentrated depth refill | 225,408 | 227,157 |
| Open leverage with dynamic fees | 376,664 | 380,714 |
| Oracle depth refill | 456,150 | 455,385 |
| Oracle swap peak in matched scenarios | 691,511 | 734,438 |
| Deep oracle leverage decrease | 942,751 | 937,489 |

A separate SPL and Token-2022 pair of scenarios used up to 216,402 CU for in-kind withdrawal and 292,828 CU for paired settlement with an address lookup table. Budget guards ran in measurement mode. The largest individually logged oracle swap outside the ramp used 624,681 CU. The high oracle measurements exceed the desired swap range. No CU ceiling was raised to claim compliance.

- 340 focused Rust tests passed, including a separate terminal inventory close check. Nine ignored cases are formal vector exporters. Another 41 earlier model checks passed separately. The legacy reference is test-only. One recenter stress fixture uses the original execution path to establish its historical starting state before exercising the changed path.
- 30 targeted LiteSVM cases passed, including both transfer programs, signed bounds, rollback on underpayment, preview parity and paired settlement. 191 SDK tests passed, along with TypeScript, formatting, code shape and repository hygiene checks.
- The ordinary control fixes accrued debt and the ordinary portion of each trade. In both directions and both 999-to-1 orientations the ordinary inventory, spot, funding debt and actual srLP redemptions matched exactly. This does not prove all state transitions. Native and flash terminal checks consumed only the closed vault's signed balances.
- The figures above are initial, targeted measurements. The later complete local run with compute checks enabled passed 233 LiteSVM cases covering 81 instructions. The oracle ramp took approximately 734k CU. Both Rust configurations passed 1,185 tests each. See the PR checks for hosted runner results.
- [Economic review and signed exit repricing](economic-review.md) cover the independent numerical cross-check. External review, formal proof of the new composite economics, real keeper fills and production execution remain outstanding.

For a short rerun of the new program tests and CSV source rows, use

```sh
cargo test --locked -p dusk --lib -- spot_depth::execution:: spot_maturity:: deposit_limit_tests:: --nocapture --test-threads=1
npm run check:dusk-sdk
```
