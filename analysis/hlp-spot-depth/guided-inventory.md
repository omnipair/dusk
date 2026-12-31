# OP-GAMM inventory proposal

**Decision for review.** A 150 bp opening budget at 25% oracle weight kept
91% of the reduction in price movement seen with a 200 bp budget. In the
two-way replay with added arbitrage, moving from 150 to 200 bp improved
that reduction from 18.89% to 20.76%. The worst observed shortfalls versus
holding rose from 2.66% to 3.48% for base and from 2.10% to 2.59% for quote.
Both vaults finished behind holding on seven of eight pool-days at 150 bp.
The additional inventory improves execution at a real cost to depositors.

## Rule

For a nonzero base fee and nonzero oracle weight, compute the following in
whole basis points, separately against each vault's equity.

```text
weight = min(oracle_bps, 10000 - oracle_bps, 2500)
limit  = max(min(base_fee_bps, 4), floor(150 * weight / 2500))
```

The 25% calibration comes from the original replay. The symmetric taper is
a design choice. Tiny oracle weights should not unlock the full budget.
Near full oracle weight there can be too little price impact to pay for
the split. At 99.99% guidance a flat 150 bp rule made both legs of an
existing round-trip test fall back to ordinary liquidity. The taper kept
participation without relaxing the ordinary output check. At 0.01% and
99.99% guidance all replay rows matched the parent.

The 200 bp ceiling is a build-time assertion. Neither number limits losses
after repricing. Existing exposure consumes room, loss reduces weight and
one order can open at most half the remaining room rounded up. A zero base
fee permits matching only. [Native limits](concentration.md) are unchanged.

## Historical orders at 25% guidance

| Routed orders | Added arbs | Movement reduction on #173 | Proposed | Output change per $10k | Worst base shortfall | Worst quote shortfall |
|---|---|---:|---:|---:|---:|---:|
| Both directions | Yes | 1.25% | 18.89% | +$20.00 | 2.66% | 2.10% |
| Both directions | No | 1.31% | 20.73% | +$44.19 | 2.25% | 1.62% |
| Buys only | Yes | 1.09% | 18.23% | +$25.62 | 2.34% | 1.67% |
| Buys only | No | 0.06% | 2.79% | +$3.75 | 0.08% | 0.08% |
| Sells only | Yes | 1.18% | 16.87% | +$4.67 | 4.64% | 3.47% |
| Sells only | No | 0.26% | 3.42% | +$3.52 | 5.60% | 1.66% |

The [scenario results](guided-inventory.csv) include additional weights
and forced execution. Each row aggregates eight pool-days. All measurements
are simulations against `5b57695e`. No live trades were placed.

- **Orders.** Four thin Orca pools (two SOL/USDC, WIF/USDC and WIF/SOL)
  on April 1 and October 10, 2025 UTC. The replay used archived Whirlpool
  orders and Binance prices. It retained 10,083 of 10,180 orders after
  excluding 97 with stale prices. WIF/SOL quote amounts were converted
  into dollar equivalents. Each pool started with one million normalized
  units per ordinary side, 250,000 per hLP vault, 4x peak amplification,
  a 1% core and a 4% fade. The model uses the historical fee tier,
  dynamic fees, oracle updates, funding, recentering and signed exits.
- **Routing.** An order executes if its quote meets the archived output.
  The one-way runs keep just buys or just sells. Added arbitrage models
  a $10,000 per-side outside pool, external fees and slippage of 20 + 4 bp
  on WIF or 10 + 2 bp on SOL, and a 0.00005 SOL transaction cost. It can
  trade or clear paired inventory when profitable. Turning it off leaves
  oracle updates and the historical orders in place.
- **Movement.** Each version compares its sum of absolute log spot moves
  with ordinary execution from its own pre-order states, across all offers.
  The reduction measures price impact. It does not measure extra TVL.
- **Fills.** Output differences use only orders both versions executed,
  marked at the external price. With added arbitrage, 3,653 orders totaling
  $41,645 qualified. The proposal improved 2,614, tied two and worsened
  1,037 as the books diverged. The same-state ordinary output check held.
  The sell-only comparison without arbs had only 241 common orders.
- **hLP.** Each shortfall measures the largest observed gap between a
  signed exit including earned income net of funding and holding the
  deposited asset. The worst gap can occur before the close. With two-way
  trading and added arbs, median closing gaps were 0.116% base and 0.114%
  quote. Without arbs they were 0.146% and 0.144%.

## Senior LP accounting and economic exposure

Removing only the signed inventory ledger in a control copy changed the
sampled senior payout by zero atoms. Full hLP exits in both orders charged
the signed balances to the owning vaults. The replay supplied the rebuild
accounts for the senior exit when required. The CSV separates these
accounting checks from rounding differences between exit orders.

Different order flow still changes srLP returns. The lowest closing value
of a 10% ordinary redemption including income relative to #173 was 7.21 bp
lower at 25% guidance with two-way flow and added arbitrage. At 90%
guidance it was 89.20 bp lower. Forcing every sell to execute without
arbitrage widened that difference to 10.95% at 25% guidance. That stress
ignores historical output requirements and drives spot far from the
external price. It is unsuitable as a forecast. Review the downside
before adopting the higher limit.
