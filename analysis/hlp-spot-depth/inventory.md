# Incremental hLP inventory and early exits

**Native Rust experiment only.** The [inventory calculation](../../programs/dusk/src/tests/support/hlp_inventory.rs) keeps the entire ordinary LP position in pricing. The [tests](../../programs/dusk/src/tests/transitions/hlp_inventory.rs) measure the cost of carrying inventory, converting it to the deposit token and settling both exit orders. The earlier [immediate hedge model](native-depth.md) is a separate experiment.

## Takeaway

Added depth survives while hLP holds the trade inventory. Forcing the whole hedge back through ordinary LPs gives up the price improvement. A standalone withdrawal at the open position's spot valuation would omit real conversion costs. With no opposing order, an immediate single-token withdrawal either moves the market or needs a separately funded buyer.

## Assumptions

All runs start with 1M ordinary base, 1M ordinary quote, a price of 1 and 500k of hLP deposits. Each sale is 25k gross, at a flat 30 bp swap fee. Both mints have six decimals. Funding time is held fixed. Losses below compare target principal with principal recovered. Separately claimable swap fees, lending income, funding interest, transfer fees and transaction costs are excluded. A positive residual is an asset available for sale. A negative residual is an obligation that needs to be bought back.

The illustrative limits are percentages of opening inventory at par. Split each vault's LP position in two equal parts. With a 10% setting, the first half takes trades until the expanding ordinary reserve is 5% above its starting size. The second half stops at 15%. Further trades have ordinary marginal depth. The LP units and borrowing of each inactive slice adjust together to hold its existing net token amounts fixed. Opposing orders re-enter the slices at the same boundaries. The experiment never adds unbacked inventory or uses funding offsets to preserve a price. A bound on units does **not** cap the loss as the price continues to move.

## One-way base sales

With 250k in each vault on constant product, 20 orders total 500k base. Each column labelled loss uses the vault's deposit token. A joint close sells both residuals together against the ordinary curve at one average rate. It is a comparison of forced settlement costs, not a proposal to trigger both liquidations for every withdrawal.

| Inventory setting | Spot while open | Base loss at spot | Quote loss at spot | Base loss on joint close | Quote loss on joint close |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ordinary only | 0.445335 | 0% | 0% | 0% | 0% |
| 5% | 0.460574 | 5.22% | 2.41% | 5.49% | 2.46% |
| 10% | 0.476610 | 8.68% | 4.14% | 9.63% | 4.37% |
| 20% | 0.511299 | 11.46% | 5.86% | 14.52% | 6.77% |
| Unrestricted | 0.563345 | 11.04% | 6.22% | 18.07% | 8.79% |

At 10%, after the first 100k base, constant-product spot is 0.873831 versus 0.826897 on ordinary depth. Base and quote losses at spot are 0.47% and 0.41%. After 500k the base vault owes 22,256.73 quote beyond its LP claim. The quote vault has 25,000 excess base. Both need to sell base. The base vault's shortfall gets more expensive in base as the price falls.

| 500k base flow at 10% | Base / quote deposits | Base loss on joint close | Quote loss on joint close |
| --- | ---: | ---: | ---: |
| Constant product | 250k / 250k | 24,086.47 (9.63%) | 10,921.26 (4.37%) |
| Constant product | 499,500 / 500 | 49,779.75 (9.97%) | 22.22 (4.44%) |
| Constant product | 500 / 499,500 | 46.62 (9.32%) | 21,457.35 (4.30%) |
| 4× center, 1% core, 4% fade | 250k / 250k | 25,130.41 (10.05%) | 11,777.16 (4.71%) |
| 4× center, 1% core, 4% fade | 499,500 / 500 | 52,093.58 (10.43%) | 23.99 (4.80%) |

## Withdrawal before the hedge completes

For the balanced constant-product case above, the base vault is worth 228,301.99 base at the prevailing price. Its cash outcome depends on execution.

* **Exit separately.** Convert only the departing shares' proportional residual against full ordinary liquidity. A full base exit pays 226,746.35 if first and 225,037.61 if the quote vault goes first. Two equal base holders exiting consecutively collect 113,768.46 then 112,977.89. Their combined payout agrees with a single burn to rounding. The first sale changes the market for the second holder.
* **Close both together.** Both vaults clear at the same average execution price. The next spot is 0.431356, below the 0.445335 ordinary-only control. Base receives 225,913.53 and quote 239,078.74. Once the hedge trade has moved spot, the normal withdrawal calls preserve that spot. The ordering advantage disappears within four atoms in the tested cases.
* **Match the exiting tranche to actual opposing flow.** With 11,161.85 gross quote from a willing buyer, half of the base vault can exit for 114,151.00 base at the current mark. The ordinary balances, price and other vault's mark stay unchanged. A quote one atom short causes no mutation. The test assumes the order exists and agrees to that price. It provides no guarantee of immediate matching, fair execution at a manipulated price, or a safe queue design.

## Longer stress and verification

The extended test checks whether the whole input vault can cover the cost of repaying its residual at the joint execution price. It stops at the first shortfall or 80 sales (2M gross). With unrestricted participation, 20 of 24 paths first failed between orders 39 and 50. At 20%, 20 of 24 failed between orders 58 and 72. The other four paths had no input-side vault. Every failed path still had positive input-vault value at spot. The 0%, 5% and 10% settings showed no joint shortfall through order 80. A smaller limit can still produce large losses. At 10% the balanced constant-product base vault marked at just 82,097.90 base after 80 sales. Debt can also exceed available cash in skewed paths. The CSV records that comparison separately. The test neither enforces nor relaxes live deposit limits.

The test harness uses Dusk's deposit transition, piecewise curve, fee accounting, debt conversion, custody checks and market ledger invariants. While residuals are open it uses experimental pricing and share/debt reconstruction, since current production readers assume a completed hedge. The joint-close path uses a bounded integer search as an offline reference. It passes the resulting holdings through the native hedge transition, then the existing hLP withdrawals, then a 10% srLP redemption. Standalone and matched early withdrawals use experimental settlement. These tests do not implement an on-chain swap route, variable rates, dynamic fees, oracle guidance, repeated deposits, market recovery, live token transfers or compute measurement. The fee ledger retains current share-based accounting even when a slice stops offering incremental depth. How inactive inventory earns fees remains open.

Both main at `aec79de4` and [PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35` gave identical exported results. Native library tests passed 1,143 and 1,151 respectively, with 35 ignored on each. Splitting 500k into 20 trades and reversing the proceeds is checked separately for both directions, both curves, six deposit splits and all five limits.

Run `python3 analysis/hlp-spot-depth/inventory_results.py --check` from the repository root, or omit `--check` to regenerate the [800 withdrawal observations](inventory-exits.csv) and [120 longer paths](inventory-stress.csv). The limit field is in basis points. The withdrawal file uses whole tokens. Opposite units and debt are denominated in the borrowed token, payments in the target token and the matched order in the token opposite the original trader input. In the stress file, zero in the cash comparison means no crossing before the path stopped. A nonzero shortfall is in the borrowed token of the input-side vault.
