# Inventory fees for exposed hLP and participation by vault loss

**After 500k base sold, the next 1k trade saw 6.04% more effective depth than ordinary execution.** In the balanced example a joint unwind, fee harvest and conversion recovered 237,144.04 base and 240,396.45 quote on deposits of 250,000 each. Tracking losses after swap fees were **5.14% and 3.84%**. A 10% participation cutoff did not cap the loss on inventory already held.

[Native tests](../../programs/dusk/src/tests/transitions/taper.rs) · [Premium allocation and taper](../../programs/dusk/src/tests/support/taper.rs) · [Swap calculation](../../programs/dusk/src/tests/support/incremental.rs) · [Full results](taper-recovery.csv)

## How the comparison works

The [previous incremental model](incremental.md) is the control. Both ordinary reserves start at 1M, spot at 1 and hLP deposits total 500k. The main cases use Dusk's native 4× piecewise curve, a 1% core half-width, a 4% fade and a fixed center. Trades sell 25k each, evaluated in steps of up to 5k. The unwind volume scale is 100k. The usual hedge sale budget is 75% of the input that active hLP takes on each step. The inventory premium rises to 100 bp at 10% of opening deposits in residual units at par. Incoming flow that matches the open residual pays no inventory premium. Only the portion crossing into fresh risk can incur one.

1. **Ordinary fees.** The existing base fee treatment scales the trader's 30 bp by eligible shares divided by ordinary shares. This preserves the ordinary holders' base revenue. The base fee is shared through the normal index. A vault's underlying LP shares continue earning base fees even if its participation in new trades has fallen to zero.
2. **Directed fees.** Each vault's weight is the average of its pre- and post-trade hedge size in input tokens. For a base sale, the base vault needs to sell base to cover its quote deficit and the quote vault has excess base to sell. The joint clear prices both at executable size. Divide the entire inventory premium by those weights, assigning any remaining atom to the larger contributor. The input fee stays in fee custody and bypasses ordinary share growth. It enters the relevant vault's waiting balance until the next-slot checkpoint. An empty vault receives zero. A vault can earn premium on an existing exposure even when it takes no new flow.
3. **Participation.** Before each step, calculate the joint close on the actual curve. Take the principal shortfall in each vault's deposit asset divided by that vault's outstanding receipt principal. Separately claimable fees cannot be counted as principal. Each vault offers all its LP units up to 1% loss. Its active fraction then falls linearly to zero at the chosen cutoff. Exposure can recover if the close improves. This affects risk taken on new fills and leaves receipt supply, debt accounting and withdrawal rights intact.
4. **Net recovery.** Clone the market, close both positions at a common execution rate, publish waiting fees at the next slot, pay fee claims through Dusk's yield accounts and burn both vaults. Sell the wrong-token fees through the resulting ordinary market using a native swap with its 30 bp fee and actual price impact. For each vault, divide the deposit less total recovery by the original deposit. Negative loss means a gain. Side-specific returns exclude funding, interest, external transfer costs and changes of cohort. No fee is valued by multiplying by a marginal price.

The 10% cutoff below is an illustrative test setting. All the fee-directed variants use the same premium assignment.

## What each change bought

Balanced deposits and 500k of one-way base sales. Depth is estimated from the next 1k sale. It is the ordinary spot move divided by the experimental spot move, minus one, using the same starting book and net input. The probe includes its own incremental rehedge and leaves any remaining inventory open. Net losses refer to the separate full-exit calculation.

| Treatment | Extra depth | Net base loss | Net quote loss |
| --- | ---: | ---: | ---: |
| Previous pro-rata premium, no taper | 9.26% | 5.82% | 4.07% |
| Directed premium, no taper | 9.26% | 5.37% | 3.89% |
| Directed, zero participation at 5% | 1.70% | 4.84% | 3.77% |
| Directed, zero at 10% | 6.04% | 5.14% | 3.84% |
| Directed, zero at 20% | 7.81% | 5.26% | 3.87% |
| Directed, zero at 10%, old hedge budget continues | −1.57% | 4.79% | 3.64% |

Routing alone left the trader's net input, spot, principal and next price unchanged across all matched checkpoints. With the 10% cutoff, the average trader fee in the balanced example was 108.43 bp. Ordinary holders received 1,500.000033 base, within rounding of 30 bp of gross volume. The 3,164.645165 base of inventory premium went entirely to the hLP vaults. The base and quote vaults still offered 45.55% and 64.22% of their respective LP units.

| Recovery after 500k sold | Base hLP | Quote hLP |
| --- | ---: | ---: |
| Deposit | 250,000 base | 250,000 quote |
| Principal after joint unwind | 235,274.26 base | 239,470.88 quote |
| Inventory premium only | 1,541.98 base | 1,622.67 base |
| Total swap fees including premium | 1,869.79 base | 2,051.87 base |
| Fees recovered in deposit token | 1,869.79 base | 925.58 quote |
| Remaining shortfall | 12,855.96 base | 9,603.55 quote |

At this point spot was 0.497799 against 0.462646 for ordinary depth and 0.593808 for a passive 1.5× pool at the same cumulative net input. That preserves 26.80% of the accumulated spot benefit. This differs from the depth of the next trade, which can fall to zero extra while some historical spot improvement remains.

## Sustained flow and uneven vaults

| Base / quote deposits | Gross base sold | Extra depth | Net base loss | Net quote loss |
| --- | ---: | ---: | ---: | ---: |
| 250k / 250k | 100k | 13.47% | 0.22% | 0.21% |
| 250k / 250k | 250k | 8.51% | 1.74% | 1.46% |
| 250k / 250k | 500k | 6.04% | 5.14% | 3.84% |
| 499,500 / 500 | 500k | 2.65% | 6.55% | 4.63% |
| 500 / 499,500 | 500k | 8.72% | 4.16% | 3.26% |
| 250k / 250k | 1M | 1.44% | 12.27% | 8.17% |
| 250k / 250k | 2M | 0.00% | 30.02% | 12.19% |
| 499,500 / 500 | 2M | 0.00% | 64.29% | 15.22% |

All tested taper variants completed 2M. Without taper, both fee policies stopped at the 80th order in four extreme markets each because the projected joint unwind could no longer repay the debt. The scratch trade was discarded. See [stopped paths](taper-stops.csv).

The normal cap shrinks with new hLP fills. At zero participation, it stops same-direction hedge sales too. Old deficits can grow in deposit-token cost even while traders pay a premium. In a diagnostic run, the hedge budget continued using untapered shares. Balanced 2M losses fell to 8.11% base and 7.13% quote. But by 500k it had already reduced next-trade depth below ordinary execution. The cap protects marginal depth only by leaving some of the old hedge for later. Funding a reduction from genuine opposing flow remains important.

## Difference from Yield Basis

The shared starting idea is to borrow against a single-asset deposit and use both assets for LP liquidity. Yield Basis pairs the deposit with crvUSD in Curve. A separate leverage AMM quotes LP collateral against crvUSD, giving arbitrageurs an incentive to move debt and collateral toward 2× leverage. Its VirtualPool can wrap the trade with a flash loan and balanced Curve LP operations. See [Yield Basis mechanics](https://docs.yieldbasis.com/user/concepts/how-yieldbasis-works), [arbitrage routes](https://docs.yieldbasis.com/dev/integration/arbitrage-and-oracle-reports) and [AMM contract](https://github.com/yield-basis/yb-core/blob/master/contracts/AMM.vy).

This Dusk experiment has two opposing deposit denominations and no separate buyer of leveraged LP collateral. Both vaults can need to sell the same token. It matches real counterflow first, then sells some remaining exposure through the same spot curve. The spread needed to attract outside rebalancers, trading income and live redemption price all matter for Yield Basis. Its documentation distinguishes the accounting value from what can be redeemed. No numerical Yield Basis performance comparison was simulated. [Yield Basis fees and policies](https://docs.yieldbasis.com/user/concepts/fees-and-policies)

## Reproduction and limitations

- Run `python3 analysis/hlp-spot-depth/taper_results.py --check` from the repository root. Omitting `--check` refreshes the three CSV files. Main `aec79de4` and [audit PR #172](https://github.com/omnipair/dusk/pull/172) at `e888dc35` produced identical results.
- The 144 paths cover both directions, six vault splits, native concentration and constant product, and six policies. At each of 856 completed checkpoints both withdrawal orders are exercised after a common close. Cash custody, zero residuals after settlement, ordinary curve scale, fee coverage, fee allocation and a 10% srLP redemption are checked. The maximum difference between native principal withdrawal orders was 12 atoms (0.000012 token). Independent exits before a common close still carry the [previously measured ordering risk](incremental.md). These net figures represent whole-vault settlements.
- [Twelve sensitivity and reversal cases](taper-sensitivity.csv) compare 5k and 1k steps at 500k gross. Extra depth differed by up to 0.080 percentage points, and net loss by up to 0.079 percentage points. Opposing flow that fully matches receives no inventory surcharge, while flow through flat starts a new fee allocation.
- This is test-only Rust with a fixed center and eligible, unchanged cohorts. The simulated premium credit records input-token custody, liability and per-vault waiting fees. Live token transfer instructions and settlement when cohorts change are outside the experiment. It uses repeated exact curve evaluations and an integer clearing search. On-chain compute, funding over time, price manipulation resistance and live-market solvency have not been established.
