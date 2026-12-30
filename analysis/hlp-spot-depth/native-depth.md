# Native hLP spot depth

[Pricing and settlement](../../programs/dusk/src/tests/support/hlp_depth.rs) and [executable scenarios](../../programs/dusk/src/tests/transitions/hlp_spot_depth.rs) are Rust test code. The experiment uses both leveraged positions, with no outside hedge. No production swap, cap, deposit rule, receipt, account layout or interface changed.

## What the next trader sees

Each market starts at 1 with 1M ordinary tokens on each side, six decimals and a 30 bp base fee. The first trader sells 100k base. The control uses Dusk’s existing quote on the same state. The next trader’s start price is read after the two hedges, the normal fee-funded refill and risk observation. Losses are reductions in target principal, before any claimable income.

| Curve | Base / quote hLP deposits | Control price | Next price | Base hLP loss | Quote hLP loss | Ordinary base outside pricing |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Constant product | 250k / 250k | 0.826897 | 0.875588 | 1,597.30 | 1,318.89 | 64,256.43 |
| Constant product | 499,500 / 500 | 0.826897 | 0.871863 | 2,954.68 | 2.44 | 62,465.80 |
| Constant product | 500k / 0 | 0.826897 | 0.871855 | 2,957.15 | 0 | 62,461.42 |
| 4× center, 1% core, 4% fade | 250k / 250k | 0.894983 | 0.952416 | 949.51 | 848.99 | 65,640.35 |
| 4× center, 1% core, 4% fade | 499,500 / 500 | 0.894983 | 0.947934 | 1,796.81 | 1.61 | 62,611.34 |

For balanced vaults the absolute spot move falls 28.1% on constant product and 54.7% on the concentrated curve. The balanced constant-product quote behaves like approximately 1.453M per side for this size before the refill. This is a size-dependent estimate. No lending or leverage depth is credited with that increase.

## Settlement choices under test

1. Run normal spot preparation, including its fee calculation and rounding charge. Use the surviving ordinary share of total srLP supply to price a proportional part of the input. Scale its output back up. The first endpoint estimates how the vault shares and backed liquidity change. If that suggests less depth, reprice once at the smaller estimate. Both evaluations use the same piecewise curve.
2. Independently value the hedge on all redeemable ordinary inventory. Split the additional output cost by active vault shares. The output vault pays in its target asset. An exact-output quote computes the input vault’s cost in its own asset. On a reversal each vault can recover at most its prior debits. Surplus stays with the ordinary book. This split is a proposed accounting rule.
3. Reconstruct both vault positions and indexed debts with the existing settlement routine. Fit the price to the trade endpoint, shrinking the priced point along its price ray when actual balances require it. This leaves some ordinary inventory outside pricing. A 10% ordinary burn checks that this inventory is redeemable before and after both hLP exits. A smaller price move does not guarantee more usable inventory on every subsequent trade.
4. Finalize with Dusk’s swap ledger and fee-funded refill. The quoted endpoint can differ slightly from the final observed price. Both the normal quote and the experimental next quote must start at that observed price.

## Verification

Run `cargo test --locked -p dusk --lib spot_depth:: -- --nocapture --test-threads=1` from the repository root. The [single swaps](native-depth.csv) cover 48 cases including both directions and up to two piecewise boundaries. The [reversals](native-reversals.csv) cover 12 paths of eight round trips. Each round sells 100k and immediately returns its entire output. Twelve more paths sell 25k four times in the same direction against a parallel ordinary market. All are same-slot native market transitions.

The balanced constant-product base-first path ended at 0.999708 with both tracking debits recovered after eight rounds. At 999:1 it ended at 0.996912 with 111.83 base still charged to the base vault and zero to the quote vault. The largest absolute ending deviation among all twelve paths was 0.43%. These are fixture results. The 0.5% regression threshold in the test is not a protocol limit.

The tests check custody including fees to the atom, zero recorded opposite-asset residuals, the fitted curve scale of the full ordinary book, both withdrawal orders and repayment limited to prior losses. Exit-order differences are bounded by four atoms in these fixtures. Tracking and fitted-scale comparisons allow rounding. The fixtures fund the core deposit transition directly. They do not test admission limits or token transfers.

The same changes applied to [main at aec79de4](https://github.com/omnipair/dusk/commit/aec79de41202af1634756786db0a0a8234fb3acd) and [audit PR #172 at e888dc35](https://github.com/omnipair/dusk/pull/172). The default Rust library suites passed 1,140 and 1,148 tests respectively, with 35 ignored on each. All 144 recorded rows matched exactly. The audit suite included its bounded funding checkpoint and reconciliation of both receipt supplies before preview. Keep these changes on integration. [PR #159](https://github.com/omnipair/dusk/pull/159) changes SDK documentation only.

## Before a live route

The two recovery balances live only in the native harness. It rejects a fresh start on prior pricing offsets and stops when the receipt supplies or curve revision change outside the series. Real entries, burns, exits and funding checkpoints need a rule for who retains each recovery claim. Reusing funding offsets for trade inventory also needs separation from genuine loss and funding events. A run with accrued hLP interest, frozen positions, oracle guidance or a recovery bonus is outside this experiment.

The prototype retains the ordinary fee schedule for comparison, runs an extra preparation and may refit the inventory curve. Measure SBF compute after sharing that work with the actual quote path. No CU estimate, dynamic deposit fee, daily cap relaxation or sandwich-resistance claim comes from this experiment.
