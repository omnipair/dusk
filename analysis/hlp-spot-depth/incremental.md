# Incremental hLP hedging with an inventory fee

**The next trade retained measurable depth during sustained selling. The fee covered only a fraction of the withdrawal loss.** With 250k per vault, after 500k of base sales, a 1k follow-up had 9.26% more effective depth than ordinary pricing. A simultaneous unwind at that point cost the base vault 6.13% of its principal and the quote vault 4.26%. Selling into the same pool makes the first exit materially better than the second.

[Quote and hedge implementation](../../programs/dusk/src/tests/support/incremental.rs) · [Native tests](../../programs/dusk/src/tests/transitions/incremental.rs) · [Shared inventory and exit ledger](../../programs/dusk/src/tests/support/hlp_inventory.rs)

## What the trader pays

The experiment starts with 1M ordinary tokens per side, 500k total hLP deposits at par, six-decimal tokens, eligible vault shares, a fixed center, a 4× core with 1% half-width and 4% fade, and a constant-product control. It uses the existing Rust piecewise curve for each fill and each inventory sale. All results below use the piecewise curve.

1. Ordinary srLP keeps the economic equivalent of the 30 bp base fee. The trader pays a base fee scaled by eligible supply divided by ordinary supply. With 500k additional shares this starts at 45 bp. A separate volume-dependent inventory surcharge uses the fee ledger's distributed surcharge field. Both components pay all eligible shares. The modeled protocol share is zero.
2. The directional imbalance is the opposite vault's excess input plus the input vault's deficit of output, in units at opening par. A genuine opposing order reduces both exposures first at the current spot. It pays no inventory surcharge on the matched portion. Any remainder enters the curve normally. This assumes buyers willing to transact at that mark.
3. For the portion adding risk, estimate new exposure from its share going to hLP. The surcharge increases linearly to the tested peak at 10% of opening receipt principal. Use the average of the clipped starting and projected utilization. Charge in input tokens. A 100 bp peak adds up to about 1% on that portion. Fixed opening par is a proxy that can misstate risk after a large price change.
4. Use actual LP units for the combined fill. Each vault accumulates its own signed residual. Sell some of the excess and repay some of the deficit in one clearing through the ordinary curve. Each vault receives its own realized execution result. For net volume x, old exposure R and exposure P just after the fill, the return is `(R + P) × x / (2H + x)` on each leg, with H the unwind volume scale. This discretizes proportional repayment by traded volume. No timer changes reserves.
5. Without a cap, the rehedge can become larger than the new hLP portion of the order. The capped variants scale both hedge legs together so at most 75%, 90% or 100% of the fresh hLP input is resold. This preserves marginal depth at the cost of carrying additional risk. The cap applies to hedge volume, not losses.

The main comparison uses H of 100k input units, a 100 bp peak and a 75% resale cap. These are experimental choices. See the [immediate trader-funded hedge](trader-hedge.md) and [earlier inventory model](inventory.md) for the counterfactuals.

## One-way sales

Each sale is 25k base. The measure of **extra depth on the next 1k** is the ordinary price move divided by the experimental price move, minus one, from the same starting point at identical net input. This is a finite-trade estimate. The **retained spot improvement** compares the entire path's ending spot to ordinary and fully passive 1.5× depth, both using the same cumulative net input. A higher fee alone cannot improve either measure by reducing the control's trade size.

| Gross sold | Average fee | Ending spot | Retained spot improvement | Extra depth on next 1k | Base loss | Quote loss |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 25k | 52.78 bp | 0.991293 | 91.56% | 34.84% | 0.01% | 0.01% |
| 100k | 69.74 bp | 0.933897 | 65.17% | 13.47% | 0.30% | 0.29% |
| 250k | 88.03 bp | 0.722287 | 38.25% | 9.13% | 2.04% | 1.66% |
| 500k | 109.54 bp | 0.500832 | 29.09% | 9.26% | 6.13% | 4.26% |
| 1M | 127.46 bp | 0.281722 | 23.90% | 9.66% | 16.93% | 9.43% |
| 2M | 137.26 bp | 0.125756 | 21.29% | 10.67% | 41.46% | 17.62% |

Losses compare a common, executable joint close with each vault's original principal, in its deposit token. Separately claimable fee income is excluded. After 500k the actual fee bill was 5,476.90 base, including 3,219.67 of inventory surcharge. Ordinary LPs earned 3,637.40 base against 1,500 at 30 bp without hLP. The two hLP vaults earned 780.18 and 1,059.33 **base**, respectively. Their principal losses were 15,334.91 **base** and 10,643.36 **quote**. The quote vault would need a conversion to use base earnings for quote withdrawals.

The fee sweep shows why pricing risk alone was insufficient. At 500k, moving the peak from zero to 100 to 300 bp increased all-in average fees from 45.15 to 109.54 to 237.35 bp. Base vault joint losses moved from 6.20% to 6.13% to 6.01%. Ordinary LPs received most of the higher fees under current pro-rata distribution. No demand response was assumed.

| Resale cap after 500k sold | Extra depth on next 1k | Base loss | Quote loss |
| --- | ---: | ---: | ---: |
| Uncapped | −1.82% | 4.53% | 3.40% |
| 100% | 0.00% | 4.61% | 3.45% |
| 90% | 3.53% | 5.03% | 3.69% |
| 75% | 9.26% | 6.13% | 4.26% |

## Uneven vaults and cash settlement

| Base / quote deposits | Extra depth after 500k base sold | Base loss | Quote loss |
| --- | ---: | ---: | ---: |
| 499,500 / 500 | 7.40% | 7.48% | 4.95% |
| 250,000 / 250,000 | 9.26% | 6.13% | 4.26% |
| 500 / 499,500 | 11.11% | 5.12% | 3.71% |

Four of the 24 long paths at the 75% cap could no longer fund a joint close during sale 80. These were piecewise markets where the input vault held 99.9% or 100% of total deposits, in either direction. In the 499,500 base / 500 quote case, after sale 79 the input vault was marked at 124,388.24 base but only 9,174.12 base was recoverable in a joint unwind, or 8,984.48 if it exited last. The simulation rolls back the first uncovered order. The 90% cap completed all the tested paths through sale 80, but the 999-to-1 input vault lost 62.47%. Successful settlement alone says little about the quality of the hedge.

## Withdrawal before recovery

After 500k of base sales and balanced deposits, both vaults have open positions. These examples are independent branches off that same state.

| Exit | Base holder in base | Quote holder in quote |
| --- | ---: | ---: |
| Half of the vault at spot | 118,144.21 | 120,133.47 |
| First half withdraws immediately | 117,960.04 | 120,008.74 |
| Remaining half withdraws next | 117,582.92 | 119,765.93 |
| Entire vault exits before the other vault | 235,542.96 | 239,774.67 |
| Entire vault exits after the other vault | 233,741.18 | 238,958.95 |
| Entire vault in common joint close | 234,665.09 | 239,356.64 |

A standalone burn settles only its proportional signed inventory on the ordinary curve. The first base half moved spot from 0.500832 to 0.489271. The remaining base holder received 377.11 less for the same number of receipts. The quote vault still held the same token quantities, but its mark fell by 426.96 quote. A joint close gave both vaults one execution price and the native exits agreed across orders within four atoms. It also moved spot to 0.452746.

A real opposing order of 7,889.13 gross quote could instead fund the departing base half at spot, without changing ordinary reserves. That is contingent liquidity. In a separate reversal run, 17,022.69 net quote matched existing inventory at unchanged spot with zero imbalance surcharge. Once the full 34,200.81 net requirement was met, only excess flow started building inventory in the other direction.

## Scope and verification

- [Flow and fees](incremental-flow.csv) cover 240 paths and 1,148 checkpoints. [Early withdrawals](incremental-exits.csv) cover 120 cases. [Reversals](incremental-reversals.csv) cover 24 cases. [Unfunded attempts](incremental-stops.csv) list the four first failures and preceding recoverable amounts.
- The tests reconcile each vault's signed token position, LP shares, debt and cash, enforce custody to the atom, check ordinary curve scale within rounding, and verify ordinary fee claims. No srLP principal funds hLP compensation. Ordinary holders still face market price risk. The tests check standalone coverage after the surplus seller exits first. Native settlement, both hLP exit orders and a 10% srLP burn are exercised on the joint-close branches.
- The offline model uses at most 5k per calculation step and integer search for the common clearing price. One 500k sale and twenty 25k sales aligned on those steps agree exactly. Using 1k steps instead changed output by up to 0.068% and inventory premium by up to 2.07% across reversal fixtures. In the balanced example the finer result was 367,320.36 versus 367,544.97 quote. Order partition sensitivity remains unresolved.
- This is a research implementation. Open inventory and individual burns use experimental settlement and a fixed cohort. It excludes time accrual, new depositors, oracle guidance, changing concentration, live transfers, production pricing safety and compute measurements. The spot-matched exit assumes real counterflow at an acceptable price. The stop condition reports a failed simulation and makes no change to live market rules.
- Native Rust library suites passed on main `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35`. Both produced identical tables. Run `python3 analysis/hlp-spot-depth/incremental_results.py --check` to reproduce them from the repository root. Omit `--check` to update the CSVs.
