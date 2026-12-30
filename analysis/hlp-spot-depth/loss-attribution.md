# Why the two hLP vaults lose money between hedges

**Most losses occur while an order executes.** In the frequent-keeper replay, the two longer markets lost 6.35–7.42% of opening principal on the new inventory acquired within each order. Rescues cost another 0.89–1.60%. Gross losses approached the 10% cutoff, which throttled subsequent quoting. Fees reduced net losses to 6.17–8.15%. Each vault paid its own costs.

[Vault summaries](loss-attribution.csv) · [Order and rescue ledger](loss-by-order.csv) · [Rust calculations](../../programs/dusk/src/tests/support/loss_attribution.rs) · [Reconciliation test](../../programs/dusk/src/tests/transitions/loss_attribution.rs) · [Buyer and withdrawal assumptions](external-only.md)

## Loss for each vault

The columns below are percentages of the starting 250,000 units of each vault's deposit asset. Positive values cost the vault money. Fee credits reduce the loss. Rounding is below 0.000001 percentage points in these rows. Totals use the unrounded amounts.

| Component | GWrm base | GWrm quote | Bruf base | Bruf quote |
| --- | ---: | ---: | ---: | ---: |
| New inventory acquired during each order | 6.345 | 6.540 | 7.423 | 7.216 |
| Inventory carried from earlier orders | 2.078 | 1.892 | 1.667 | 1.617 |
| Effective cost of paid rescues | 1.601 | 1.537 | 0.894 | 1.090 |
| **Principal loss** | **10.024** | **9.969** | **9.984** | **9.923** |
| Standard swap fees | −1.726 | −0.963 | −1.868 | −1.181 |
| Directed inventory fees | −1.768 | −0.852 | −1.943 | −1.174 |
| **Net tracking loss** | **6.530** | **8.153** | **6.174** | **7.569** |
| **Net loss in deposit tokens** | **16,324** | **20,384** | **15,434** | **18,923** |

**Why quote hLP trails base hLP.** On GWrm gross losses differ by only 0.055 percentage points. Fee credits differ by 1.679 points. The mark ended at 0.3488 quote per base, down from 1. Base hLP earned 3,813 base plus 1,717 quote, worth 8,735 base at that mark. Quote hLP earned 5,137 base plus 2,746 quote, worth 4,538 quote. The two fee portfolios and their conversion rates differ. The model holds both fee assets to the end and values them in the deposit token. No conversion is executed.

### An example from the first two GWrm orders

1. At slot 471378973 a spot seller supplied 200,020 normalized base units into a market with 1M ordinary units per side. The modeled price fell from 1 to 0.84032. Both hLPs acquired base at an average price above the ending price. Base hLP had a quote shortfall, and quote hLP held excess base. Both needed to sell base to restore the hedge. Their demands could be combined but could not cancel.
2. When that order finished, the vaults had already lost 3,838 base and 3,226 quote at the new mark. There was no old inventory and no rescue payment. Even a buyer paying the full new spot price could only lock in those values.
3. An opposing 13,525-unit quote order at slot 471379766 reduced the positions at unchanged spot. The remaining inventory cleared in a single modeled rescue before the third order. Its effective 500 bp buyer edge cost an additional 1,488 base and 1,067 quote. This one fill accounted for 37% and 28% of all respective rescue costs on GWrm.

Of the 148 GWrm orders, 14 were at least 10% of the opening ordinary reserve. They accounted for **5.44 and 5.58 percentage points** of the losses on new inventory. On Bruf, 15 of 87 orders accounted for **5.66 and 5.23 points**. Large trades have an outsized effect when a keeper cannot intervene partway through the order.

## What changes the result?

These runs use the same directions, timing, 4× piecewise curve, fixed center, fee policy and initial balances. The frequent schedule allows additional keeper checks during observed gaps, including immediately after an order. It supplies no buyer after the final record. Extra depth measures execution across the path, excluding direct matches. It compares price movement against srLP alone at the same starting point for each slice.

| Market | Order sizes | Maximum rescue discount | Paid rescues | Extra depth | Base loss | Quote loss |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| GWrm | Recorded scale | 500 bp | 77 | +9.63% | 6.53% | 8.15% |
| GWrm | Recorded scale | 5 bp | 41 | +6.43% | 6.67% | 8.16% |
| GWrm | Half | 500 bp | 83 | +38.80% | 3.99% | 4.43% |
| GWrm | One fifth | 500 bp | 82 | +50.31% | 0.46% | 0.55% |
| Bruf | Recorded scale | 500 bp | 34 | +13.23% | 6.17% | 7.57% |
| Bruf | Recorded scale | 5 bp | 17 | +13.27% | 5.90% | 7.50% |
| Bruf | Half | 500 bp | 51 | +39.32% | 3.17% | 3.41% |
| Bruf | One fifth | 500 bp | 55 | +50.46% | 0.17% | 0.20% |

**Cheaper rescue.** At the 5 bp ceiling, GWrm base hLP's rescue cost fell from 1.60% to 0.013%. Carried losses rose from 2.08% to 5.41% as fewer bids cleared. Participation fell sooner and losses on new inventory fell too. The net result was slightly worse. Bruf improved a little. A smaller incentive changes the whole path.

**Order size.** Reducing each order to one fifth reduced new-inventory losses to 0.73% / 0.76% on GWrm and 0.34% / 0.34% on Bruf. It also reduced total volume and changed the price path. This does not establish that splitting a single order into five sequential trades delivers that improvement. The small overshoot of the initial +50% depth is possible because LP shares and the price impact on a finite piecewise curve both vary with the market state.

## Dusk and YieldBasis

This compares the test-only Dusk paired route with the public [YieldBasis core contracts at 75f346de](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy). It does not assert that every deployed market uses that revision.

| Question | Dusk paired replay | YieldBasis |
| --- | --- | --- |
| What is leveraged? | Each hLP holds srLP shares and borrows the other token. | A leveraged position holds Curve LP tokens and owes crvUSD. [AMM](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy#L103-L128) |
| What ends the hedge adjustment? | After a paid rescue the opposite-token LP claim equals debt, leaving each vault with its own deposit asset. [Ownership reconstruction](../../programs/dusk/src/transitions/liquidity/hlp/integrated.rs#L223-L234) | Equilibrium debt is 50% of oracle-valued LP collateral, or 2× gross leverage. Arbitrage can move the market toward that ratio in multiple fills. [Factory](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/Factory.vy#L86) · [AMM](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy#L146-L163) |
| Which price applies? | The paired model uses the larger of the live book mark, native spot and applicable EMA, then applies a bounded discount to the two legs at one rate, subject to rounding and the native debit limit. [Quote](../../programs/dusk/src/tests/support/paired_flash.rs#L95-L145) | A separate virtual constant-product market exchanges LP collateral against crvUSD. An LP oracle uses virtual price, the square root of Curve's price scale and a crvUSD price adjustment. [Oracle](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/CryptopoolLPOracle.vy#L36-L50) · [Pricing](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy#L251-L287) |
| How does the trade settle? | A buyer takes the entire combined ticket and supplies both vaults' required payment. The settlement checks srLP claims and executable spot. | The trade changes debt and collateral along the curve. A fee comes out of trader output. VirtualPool can flash-borrow crvUSD and add or remove Curve liquidity atomically. [Exchange](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy#L292-L367) · [VirtualPool](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/VirtualPool.vy#L136-L180) |

### Leverage

For ordinary base and quote reserves X and Y and a spot price p in quote per base, the Dusk gross multiples immediately after a completed hedge are

- Base hLP holds **1 + Y/(pX)** times equity.
- Quote hLP holds **1 + pX/Y** times equity.

In the first paid GWrm rescue, base leverage went from **2.142× to 1.921×** and quote leverage went from **1.905× to 2.086×**. The test confirms the two end ratios against actual debt after every successful rescue. Only at equal marked reserve values do both ratios equal 2×. Forcing 2× on this curve can leave opposite-token exposure. Rebuilding shares and debt at the funded endpoint cost less than one thousandth of a token in total in each main case.

YieldBasis targets 2× because the underlying LP's price is modeled as approximately proportional to the square root of the asset price. Continuous leverage adjustment can then give roughly linear asset exposure. Its [math and economics](https://docs.yieldbasis.com/user/deep-dive/math-and-economics) explicitly allow trading losses, rebalancing drag and leverage drift. Concentration, fees, recentering and interest recycling all affect actual results.

### Rescue pricing

Dusk's [native incentive](../../programs/dusk/src/transitions/liquidity/hlp/flash.rs#L113-L128) increases with the eligible gap relative to the opposite claim. The [maximum](../../programs/dusk/src/transitions/liquidity/hlp/recovery.rs#L13-L21) is 500 bp at a 1/16 eligible gap, subject to affordability, price guards and rounding. The paired experiment extends this quote across both legs. The actual buyer edge against the book can be much smaller. The median paid edge was 5.32 bp on GWrm and 66.86 bp on Bruf.

For YieldBasis let r be debt divided by oracle-valued LP collateral. Substituting 2× into [get_x0](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy#L146-L163) and [get_p](https://github.com/yield-basis/yb-core/blob/75f346de86418220254d1030dab4c325dc855128/contracts/AMM.vy#L280-L287) gives the following marginal LP price divided by the LP oracle price before fees and rounding.

```text
relative price = (9/8) × (1 + sqrt(1 − 16r/9)) − r
```

At debt ratios of 49%, 50% and 51% the marginal prices are 103.89%, 100% and 95.87% of oracle. A buyer pushing the market back toward target receives a changing rate as it trades. The whole fill does not earn the starting spread. These numbers price an LP token and cannot be directly compared to a Dusk spot-token discount. An arbitrageur can earn the price difference while paying a fee to the market.

**Implication for Dusk.** An inventory-sensitive marginal rescue quote is worth testing for the smaller rescue-cost component. The larger question is how much new inventory each vault should accept during one large order and what the trader must pay for it. The existing 100 bp inventory fee and participation taper did not cover those orders. An intratrade hedge needs funded flow or a counterparty. Changing the accounting target alone cannot restore the lost value.

## Reconciliation and limits

- The [source sample](historical.md) contains 236 recorded Dusk swaps across three markets. HyDX has just one event. Direction, relative size and timing are observed. Prices, holdings, fees and rescue buyers are simulated. There is no independent historical price series here. Marks measure changes in the vaults' modeled value relative to holding each deposited token. They cannot establish realized external arbitrage profit or YieldBasis returns.
- With each order, the test separately values the direct match at unchanged price, the remaining old position at the new mark, and the new fills at the order's ending price. It checks the new fills against net token changes from the whole order within one token atom. In the ledger, `fresh` marks each 5k slice's new inventory at that slice's end and `earlier` marks it through subsequent slices in the same order. Their sum is the within-order loss. These slices are part of one swap and supply no extra keeper opportunities.
- A fill belongs to the gap following the recorded order. `flash` is the change in marked value of actual buyer transfers. `rebuild` is only the rounding left by reconstructing both positions. `leverage_before` and `leverage_after` bracket that rescue. Debt is in the opposite token. Price is quote per base. All principal and loss amounts are in each vault's deposit token. The ledger reconciles exactly in integer atoms including seed, direct match and rebuild rounding.
- The final fee claims use the existing yield indexes. We mark the directed premium in the original fee assets, then subtract it from marked total fees to isolate standard fees inclusive of rounding. The test retains the [srLP checks](external-only.md), fixed cohorts and static funding indexes. It omits funding, lending interest, future costs to cash out, changes in customer behavior and liquidation feedback. Open principal and unconverted fees can differ from eventual redemption proceeds.
- Schedules `customers`, `once`, `frequent` and `cap5` reproduce the corresponding external-only scenarios. `frequent5` caps the same frequent schedule at 5 bp. `half` and `fifth` scale gross customer orders. The two original markets plus HyDX, seven schedules and two vaults give 42 summaries and 3,304 per-order records.

Run from the repository root with Python 3.10+ and Rust.

```sh
python3 -B analysis/hlp-spot-depth/loss_attribution.py --check
python3 -B analysis/hlp-spot-depth/external_only_results.py --check
```

The same ledgers were verified on `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35`. All changes are confined to tests and analysis.
