# Economic review of hLP spot participation

> Historical results before the trader pricing change. See [current pricing and replay](pricing.md) for the revised policy and measurements.

**Recommendation — hold the release.** The measured depth benefit survives settlement and the reported exit values reconcile. The experiments leave material exposure to the price at which holders can actually close. The cost to a trader can also be large when no one buys the inventory. Neither successful settlement nor a small tracking difference at the pool mark establishes a reliable hedge.

This is an independent calculation by the implementing assistant. It reuses program-generated balances and a separate Decimal model. It does not constitute independent human sign-off, a second implementation of the market or a verification of every recorded input.

## Exit accounting

For each full exit take the signed base and quote legs, including any amount the holder must pay. Convert the entire portfolio into quote at a common price `p` in quote per base. Compare this to the quote value of the initial deposit at the same price.

```text
principal = p × base leg + quote leg
net       = principal + p × base income + quote income
return    = net / (p × original base + original quote) − 1
```

Funding debited during the replay and inventory compensation are already reflected in the exit legs. Income covers credited and pending amounts, which may still need to be collected. Converting all four legs at full precision and rounding only at the end reproduces the 132 principal and 132 net figures across [48 fixed-clock runs](spot-execution.csv) and [18 timed runs](slot-replay.csv). The largest discrepancy was 0.000004986 percentage points, consistent with five-decimal reporting. The check reads [raw token legs](exit-legs.csv) and uses no Dusk pricing or conversion helpers.

### Closing away from the pool mark

Hold the signed balances and income fixed. Revalue both the position and holding benchmark at an alternative external price immediately before settlement, with no intervening hedging. These are sensitivities, not observations of other venues. Each entry is a percent of the original holding, after income and funding. The final column instead uses the original mark and a hypothetical 30 bp conversion cost on the absolute opposite principal leg only.

| GWrm, 111 orders, no paired buyer | Opposite principal at mark | Price −5% | At mark | Price +5% | Mark with conversion |
|---|---:|---:|---:|---:|---:|
| Balanced, base vault | −12.400% | −0.669% | −0.028% | +0.552% | −0.065% |
| Balanced, quote vault | +7.423% | −0.643% | −0.261% | +0.122% | −0.283% |
| 999 base to 1 quote, base | −12.405% | −0.636% | +0.002% | +0.579% | −0.035% |
| 999 base to 1 quote, quote | +7.177% | −0.625% | −0.254% | +0.091% | −0.275% |
| 1 base to 999 quote, base | −12.399% | −0.698% | −0.055% | +0.527% | −0.092% |
| 1 base to 999 quote, quote | +7.668% | −0.663% | −0.269% | +0.125% | −0.292% |

On the balanced base exit, a 250,000 base deposit returns 279,543.725681 base before income and **requires 9,622.331655 quote**. The holder needs payment liquidity even when marked equity is positive. On a fall in the base price, the base holder needs more base to cover that quote and the quote holder's base surplus falls in value. This is why both vaults can fall short together. Across the timed runs the worst marked net was −0.323%, widening to −1.450% under a 10% lower external price. Neither is a loss bound.

## Hedge and depth

- If the LP claim is `A` target units plus `B` opposite units, debt is `D` opposite units, and one target is worth `p` opposite units, equity is `pA + B − D`. Matching `B = D` leaves `A` units of equity. The gross multiplier then equals `1 + B/(pA)`. A concentrated position can have a different mix in each band. This equality at a point does not make `A` invariant through a move.
- For an equal-value constant-product example, borrow one initial unit of quote value against one of equity. After a finite price ratio `r` with no leverage adjustment, equity is `2√r − 1` versus `r` for holding. The relative gap is `−(1 − 1/√r)²` before fees. For example, a single 10% fall gives −0.293%. YieldBasis uses a separate market for leverage adjustment and arbitrage. Its 2× target alone supplies no guarantee for a discrete piecewise Dusk path. [YieldBasis architecture](https://docs.yieldbasis.com/dev/overview)
- The live route measures depth by reduction in the absolute log movement of the executable price versus an ordinary sale. With balanced vaults and no buyer, the timed GWrm path reduced movement by **32.06%** while traders received **1.98% less** in aggregate at starting marks. Seven eligible purchases reduced movement by 31.22% and the trader shortfall to 0.99%, while base and quote holders ended at −0.066% and −0.311%. The buyer rule uses the pool mark and zero external costs. It cannot establish available external liquidity.
- In forty fixed-clock sells without purchases, balanced vaults reduced movement by 11.85% while traders received 7.91% less. In the 999 to 1 buy case, movement decreased 16.48% but trader proceeds fell 10.66%. The inventory fee finances much of this protection. Fixed-clock runs omit elapsed interest and funding. These flow samples do not support a universal cost estimate.
- The maturity calculation passes a single-segment algebra check. For equal-value reserves of 11M each, 10M pending per side and 300k input, charging 64,285.714 input units (21.43%) leaves 235,714.286 and restores the mature-only output of 230,769.231 before rounding. The 20.42 percentage-point impact difference would undercharge. Caps, routing and crossings limit equivalence. The timer uses five nominal minutes under the shared slot calibration. A subsequent deposit restarts linear decay on the remaining pending shares for that mint.

### Does the depth survive equalizing fees?

A higher fee alone can reduce movement by shrinking the order. As a second control, vary only the ordinary order size in a clone of each pre-trade state. Bisect gross input between half the live net input and the original order size. Take the first ordinary quote reaching the live `fee.amount_in_for_quote`, require a match within one atom, then settle both trades and compare absolute log movement. This repeats the same 18 timed paths and leaves every live vault result unchanged.

The balanced GWrm movement reduction was **29.539% with matched net input**, compared with 32.059% at equal gross input. The 999 to 1 and 1 to 999 cases without a buyer retained 18.657% and 36.349% respectively. All [18 comparisons](matched-net-depth.csv) remained positive. This isolates depth at comparable net size. It does not imply a trader paying the gross amount gets a better fill.

## How much the clock matters

[PR #54](https://github.com/omnipair/dusk/pull/54) moved elapsed economics to timestamps. [PR #57](https://github.com/omnipair/dusk/pull/57) restored [slot-derived time](../../docs/ELAPSED_TIME.md). At the current [200 ms calibration](https://solana.com/upgrades/reduced-slot-times), the maturity window is 1,500 slots. An upgrade that changes cadence requires recalibrating the shared constant. Solana's [Alpenglow clock](https://solana.com/upgrades/alpenglow) permits a leader-selected timestamp within a nondecreasing range that widens across skipped slots.

In the GWrm spot sample 13,301,089 slots correspond to 2,660,217.8 nominal seconds. The indexer records 2,859,305.283 seconds between those orders. To isolate sensitivity, rerun the timed test in a scratch checkout replacing only `last = SLOT + order.slot - orders[0].slot;` with `last = SLOT + (order.ms / 1000 - orders[0].ms / 1000) * 5;`. This uses five synthetic slots per whole elapsed second. It also reschedules slot-indexed decisions and cannot reconstruct the Clock sysvar. The deposits in this test start seasoned, so it measures ongoing economics rather than new deposit aging.

| GWrm, balanced, no buyer | Less movement | Base funding | Quote funding | Base net | Quote net |
|---|---:|---:|---:|---:|---:|
| [Actual slots](slot-replay.csv) | 32.059% | 0.75211% | 0.83473% | −0.02814% | −0.26054% |
| [Indexer elapsed seconds](time-sensitivity.csv) | 32.052% | 0.86816% | 0.96282% | −0.14419% | −0.38883% |

The depth comparison is nearly unchanged while the funding comparison is sensitive to timekeeping. Keep the current policy for this change. A future change to funding time warrants separate calibration and review.

## Conditions for release review

1. Verify off-pool closing costs, funding, buyer availability and actual feasibility of the payment leg. Rehearse mixed exits under both token programs. A 12.5% initial inventory allowance and loss taper do not cap subsequent losses. Removing the daily admission quota also removes a pacing control. These experiments do not establish safe capacity.
2. Review gross quote behavior. A change in the maturity or inventory fee can improve the next customer quote even when underlying ordinary depth did not grow. The original no-growth tests now certify the ordinary reference. The composite path separately checks opening price, fee destinations, cash deltas and settlement invariants. No universal composite no-growth proof is supplied.
3. The matched ordinary control compares identical ordinary legs, debt, inventory and redemption in both directions, including uneven vaults. It gives evidence against an srLP transfer in those cases only. It does not rule out transfers across all possible fee, funding, freeze or liquidation sequences. Confirm the revised economic invariants and compute headroom on the oracle concentration ramp before release.

## Reproduce

```sh
python3 analysis/hlp-spot-depth/economic_review.py
# Optional refresh from program balances
cargo test --locked -p dusk --lib -- spot_depth::execution:: --nocapture --test-threads=1 > target/hlp-exits.log
python3 analysis/hlp-spot-depth/economic_review.py --log target/hlp-exits.log
```

See [the implementation and results](execution-results.md) for cash-flow attribution, coverage and limitations.
