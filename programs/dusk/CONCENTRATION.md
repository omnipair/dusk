# Concentrated AMM

## Product contract

Dusk combines three product requirements in one deterministic transition:

1. a concentrated band improves execution near a sticky internal center;
2. volatility and distance-from-center fees charge toxic flow;
3. each hLP ends with its opposite-asset claim matched by funding debt to the canonical atom.

The hedge is priced through ordinary reserves. Synthetic hLP leverage is not
counted as free trader-visible liquidity. No caller witness, invariant search,
finite-difference Jacobian, or Broyden correction is used.

## Curve

Let `X` and `Y` be real ordinary reserves and `Lt > 0` the full-range tail
liquidity. Dusk adds two nested concentrated ranges around the sticky center:
a narrow core and one wider shoulder. Each region is a shifted CPMM, with
active liquidity changing only at four precomputed boundaries:

```text
inner core:      active liquidity = Lt + Lshoulder + Lcore
either shoulder: active liquidity = Lt + Lshoulder
either tail:     active liquidity = Lt
```

Governance exposes three product controls:

- `peak_amplification_nad`: center depth relative to a reserve-matched CPMM;
- `core_half_width_bps`: the log-symmetric half-width of full peak depth;
- `fade_width_bps`: the additional shoulder width before reaching the tail.

The implementation derives the tail/concentrated allocation from those three
values and assigns half the excess depth to the core and half to the shoulder.
One-times amplification with zero widths selects exact CPMM. Governance bounds
peak amplification through the existing maximum-amplification policy, and the
tail is always nonzero.

Exact-input and exact-output quotes are conservative integer formulas. A swap
crosses no more than four precomputed boundaries, so it executes at most five
closed-form segments.

### Square-root price coordinate

The band bounds are cached as square roots of prices (quote per base at the
market amount scale) at 1e18: `s = isqrt(price_e18 * 1e18)`, that is
`sqrt(price) * 1e18` floored (`Price::sqrt`, `*_sqrt_price_e18`). A layer of
liquidity `L` holds `L * 1e18 / s` base and `L * s / 1e18` quote at `s`. Even
the lowest representable price, one unit (1e-18), has a coordinate of 1e9, so
the bounds of a one-basis-point band stay about 5e4 units apart and every
shape builds at every price a market can reach. A coordinate floored at 1e9
was only 1,000 at the 1e-12 launch floor: narrow bands rounded onto each
other, and the live curve, the controller's candidate curve and emergency
settlement's EMA reference curve could not be built, which locked swaps and
srLP exits.

Above a real price of about 340, `price_e18 * 1e18` exceeds a `u128`; the
root is then `isqrt(price_e18) * 1e9` plus a correction found with one native
division. A coordinate above `u64` (the same prices) makes each
`L * 1e18 / s` conversion a software `u128` division: a concentrated swap at
a price of 1e5 runs about 20 more of them than with a 1e9 coordinate. Below
that price every conversion stays on native divisions, and deep curves run
fewer software divisions than before. The single-band reconstruction
quadratic carries the coordinate scale squared, so on deep curves its
discriminant can need more than 512 bits. The root is then estimated from the
three coefficients scaled down together, which keeps the root, and confirmed
on the exact polynomial, so reconstruction reaches the depths it did with a
1e9 coordinate.

## Swap ordering

1. Advance any previously deferred, protected center target.
2. Preview the gross closed-form path only to measure toxicity.
3. Freeze base, volatility, and distance fees.
4. Quote the net input once on the concentrated curve.
5. Reconstruct both hLP positions algebraically at the quoted endpoint.
6. Commit cash, live reserves, srLP shares, debt, fee/yield checkpoints, and the
   trade observation once. Volatility and the EMA anchor use the final
   executable price after compounding and hLP settlement, matching risk and
   the next quote.
7. Let that observation update EMA/volatility and schedule a possible center
   move for a later swap.

The state-only owner is `transitions/amm/swap.rs`. Spot, leverage, internal
emergency settlement, and predictive execution share `PreparedSwap::apply`; instructions
validate accounts and settle the returned token/share receipts. The prepared
plan is boxed to preserve SBF stack headroom and consumed once when applied.
Borrow/repay/writeoff rules remain in the lending/leverage kernels, composed
inside the shared swap before its final price observation. Internal settlement
also clears fixed debt and applies the funded credit loss to junior then
senior before that observation.

The existing lazy risk-refresh revision after spot/leverage swaps is preserved.
Transaction failure still rolls back account writes; off-chain owned-state
adapters retain their corresponding rollback boundary.

## Launch protection and governance

Ordinary srLP liquidity may be seeded and withdrawn before `start_time`;
swaps, lending, leverage, and hLP funding remain unavailable until that exact
timestamp.
Markets may configure a bounded launch base fee that decays in O(1) from the
launch fee to the normal base fee using either a linear schedule or sixteen
deterministic exponential steps. Distance and volatility charges remain
additive under the existing total-fee cap.

The launch fee scheduler and buy-size limiter solve different problems and
may be composed:

- The **time scheduler** protects *when*: every early swap pays the scheduled
  base fee, in both directions, and that premium decays with wall-clock time.
- The **buy-size limiter** protects *how much*: during its own bounded window,
  only swaps buying the configured launch asset pay an additional stepped
  premium. The first reference amount adds nothing; each full or partial
  reference amount after it adds the governed increment, capped by the
  governed maximum fee.
- The ordinary distance-from-center fee protects *where the path moves* and
  therefore continues to charge repeated outward flow after launch.

The limiter is stateless per swap: it adds no PDA, account, keeper, or
inventory gate. Splitting a buy across transactions can reduce the size
premium, although the sequential swaps still move the curve and incur the
path-dependent distance fee. Dusk intentionally does not include an Alpha
Vault or privileged early-order allocation.

The time schedule and size limiter are fields of the existing timelocked fee
governance family. A market can enable either mechanism, both, or neither.

The sticky-center threshold, step, and minimum adjustment interval form an
independent timelocked governance family. A governance update invalidates any
deferred center target so the next real operation evaluates the new policy
against current reserves. No manager/operator or maintenance crank is used.

The controller makes one move decision per slot. The slot's
first operation decides before its own swap moves the price and records the
slot whether or not it moves. Later operations in that slot may still value
the retention target, but cannot commit or defer a move. Otherwise a trader
could push spot toward a lagging EMA, let a second same-slot operation recenter
on the bucket, and trade back against the deeper curve. A wanted move waits for
the next slot, so such a push carries a slot of price exposure; dynamic fees
already cut the same-slot profit sharply. `last_adjustment_slot` holds that
decision slot. A later operation in a decided slot also leaves an older pending
target alone, even one the push made unreachable; the next slot drops it.

A leader holding consecutive slots carries no price exposure between them, so
the slot of exposure does not bind it: it can push in one slot, let the next
slot's first operation deploy the bucket, and trade back. Dynamic fees are what
make this unprofitable: with the divergence or volatility coefficient at or
above 1x, every tested push loses; with a 30 bps base fee alone, a 150k push
against a 10k bucket made about 1.2k. A bucket only fills while dynamic fees
are on, so a market without them has no bucket to take.

The current swap never moves the center used to price itself. Retained
surcharge is credited after the endpoint into a custody-backed, non-quoteable
Base/Quote recenter bucket. It is excluded from srLP NAV and withdrawals. A
later admitted center move atomically deploys the bucket as reserve principal
only when the resulting curve leaves srLP principal unimpaired. Surcharge is
retained only while a center move is pending: from the last reserve mutation
until the controller next values the target, and while a valued move impairs
srLP depth. When the controller finds no move pending, dynamic surcharge is
distributed as LP fee income.

Base and volatility charges round up on both fee sides. The volatility component
budget rounds down, and total fees cannot exceed half the gross atoms. When a
budget has less than one whole atom of room, that component collects zero.
A one-atom gross trade therefore collects no fee.

A swap's quote splits its surcharge: the bucket keeps what fits between it and
the live reserve the trade leaves (before any recovery bonus), and the rest is
paid to LPs as fee income, like a surcharge outside retention. Nothing is added
to reserves after the quote priced the trade. An hLP deposit's bucket premium
is the entry's share of the bucket, so it is locked whole, past the cap if need
be: crediting it to one side's reserve would move the price. A later reserve
decrease can leave a previously funded bucket above the new reserve. Further
swap retention waits until capacity returns. When the last user withdraws and srLP supply
returns to the minimum liquidity, the reset moves both buckets back into cash
beside the minimum-liquidity reserves before the curve is cleared. No live LP
owns them then, and the bucket is usually one-sided, so the first swap after
the reset can take most of it (about 99% in the audit's example). Accepted:
no holder loses anything, and the exiting LP has already
forfeited its claim. Entrants pay for the bucket as reserve principal held pro
rata by srLP share, and a bucket released when the operator removes its
controller, or by the ramp step that reaches CPMM, goes to cash on the same
terms rather than through the swap-fee lanes. The release keeps the priced
point: the bucket becomes unpriced remainder, which the depth refill prices
with trading fees, so a one-sided bucket moves no price and adds no depth at
the scheduled slot (before 27 Dec 2026 it was priced at once, moving spot 99
bps for a bucket of 1% of a side, and arbitrage took about 0.1% of it at 1% of
reserves, 1.1% at 5% and 4.4% at 20%). Beside hLP vaults a one-sided release
revalues a vault's opposite claim at the new reserve ratio and can leave less
ordinary inventory on the other axis; the point is then scaled down its price
ray, and the price still stays. The depth this costs, until trading returns
it, grows with the bucket and the vaults: against the same ramp without the
bucket on a 1M-a-side pool, a bucket on a vault's opposite asset of 1%, 10%,
50% and 100% of that side's live reserve leaves x0.997, x0.973, x0.90 and
x0.85 of the priced depth beside a 300k vault (23% of srLP), and x0.994,
x0.945, x0.80 and x0.70 beside 600k (37.5%). A bucket on a vault's own asset
costs none. An entrant's bucket premium beside an hLP vault likewise stays
unpriced remainder, so the entry keeps the price.
A bucket the hLP split cannot place cannot fund a move: when ordinary srLP
is too thin to carry the hLP vaults' pro-rata share of the bucket, the
re-split fails, and the controller then values the move without the bucket
(deferred, unfunded) instead of reverting every operation that runs it.
The controller would commit a cache built with the
bucket without deploying it only if a deployed candidate lowered depth while
spendable protected profit covered it; that profit is always zero, so the
path is unreachable today (accepted).

## hLP hedge

Perfect hedge means zero net opposite-asset exposure, not literal constant
gross 2x leverage away from a balanced 50/50 point. For each vault:

```text
opposite-asset srLP claim - opposite-asset funding debt = 0
```

At a balanced CPMM point this is the familiar 2x result. On an off-center
concentrated curve the LP inventory weights differ, so the gross leverage
needed for the same zero-opposite-exposure hedge changes with the curve.

The implementation reconstructs debt and srLP ownership from final ordinary
reserves using canonical floor/ceil claim rules. Both active hLPs are checked at
atom precision after Spot, leverage, and liquidation transitions.

### Passive funding recovery

If indexed funding debt grows above an hLP's canonical opposite-asset claim,
a Spot swap whose input is that borrowed asset receives an hLP-funded output
improvement. Stress is measured as `debt / opposite_claim`: the discount ramps
linearly to 500 bps at 17/16 and reports critical stress at 9/8. Matching input,
the funding gap, and remaining hLP target equity cap the tranche.

The complete trader input still executes on the ordinary curve. Only the bonus
output is paid by reducing the stressed hLP's target equity; ordinary srLP shares
and published fee claims are untouched. The final transition pays accrued
funding interest and selects debt directly from the final proportional srLP
claim, using a fixed adjacent-atom rounding certificate rather than an
iterative solver. Ordinary `swap` remains available in reduce-only mode and
can receive the hLP recovery bonus whenever its input matches a funding gap;
the 9/8 critical flag is reported for monitoring, not required for recovery.
Existing arbitrage and liquidation bots can therefore recover idle markets
without a dedicated keeper instruction.

If passive funding consumes all marked hLP collateral before that recovery
executes, `close_insolvent_hlp` closes the vault through a terminal
waterfall. It retires the vault-owned srLP position, recovers principal first,
and allocates residual funded principal losses to junior then senior. Unpaid
funding interest is canceled separately. A bounded caller bounty comes only
from recovered funding interest. Published hLP fee claims remain claimable;
remaining hLP tokens are burnable for zero principal after closure. The terminal
instruction uses interest/reserve/srLP accounts, without a separate coverage
vault. Ordinary swaps keep their existing account list.

## Accounting invariants

For each asset:

```text
R_live = R_cash + cash-backed debt + hLP backing
```

hLP funding debt is a vault liability and is not added again as an AMM reserve.
Only transferable cash may leave a vault. Claimable fees and protected
recenter reserves remain custodied but outside executable principal until
their respective ownership/admission rules release them.

Public borrowing preserves Dusk's debt-capped recognized-collateral system:
each position contributes collateral to aggregate market health, and healthy
aggregate contributions reduce the existing-debt load charged to new borrows.
The contribution remains an underwriting credit only; it neither locks that
collateral nor changes another position's stored terms. Both the aggregate
health projection and the position's capacity are now evaluated through a
shadow CPMM containing only the curve's full-range tail. Its price is the lower
of the symmetric and directional price EMAs, and its depth is capped by the
lower of observed total curve depth and its EMA. The lending liquidation
trigger is instead a linear collateral value at the symmetric price EMA, so
trade slippage cannot make a position liquidatable early.

Borrowing and leverage liquidations now use an atomic fixed-payment flash path.
The symmetric EMA determines eligibility, while the caller may source the debt
payment through any route that meets the quoted net amount in the same
transaction. Useful partial fills precede full closure. At critical EMA
health, the internal emergency path prices its AMM settlement from symmetric
EMA and smoothed depth, then applies the configured concentration and full
fees. It can perform a restorative partial settlement or, under the documented
fallback conditions, a full closure. Residual funded principal losses consume
junior backing before senior; unpaid interest is canceled. The fixed liquidation
charge is 300 bps, capped by recovered surplus. See
[the current waterfall](../../docs/CREDIT_LOSS_WATERFALL.md) for loss and fee policy
and [health-only permission rules](../../docs/HEALTH_ONLY_LIQUIDATION.md).

Proportional srLP changes scale every liquidity tranche. A protected center
change reconstructs the concentrated state through the same positive closed-form
constructor after deploying its locked bucket; ordinary withdrawals cannot
deploy or redeem that bucket.

## Preview surface

Preview reports the band bounds, current branch, ordinary reserves, final spot,
fee breakdown, hLP debt deltas, and the hLP recovery gap/match/discount/bonus/
critical flag. Ordinary swap arguments are unchanged.

## Acceptance

- exact CPMM compatibility at one-times amplification with zero widths;
- no iterative quote or hLP solve in production;
- conservative exact-input/exact-output replay at branch boundaries;
- cash solvency and reserve identities after every transition;
- atom-precise opposite-claim/debt equality for active hLPs;
- live concentrated execution for Spot and leverage;
- full-range-tail CPMM underwriting for public borrowing;
- linear symmetric-EMA lending liquidation eligibility;
- atomic external flash payment and EMA/smoothed-depth concentrated pricing
  for permissionless internal emergency settlement;
- SBF verifier/default heap success; the ordinary legacy-SPL, no-debt,
  inactive-hLP, same-slot CPMM path remains strictly below 100,000 CU, while
  nested concentrated+hLP paths remain below the repository's 1,350,000-CU
  release guard with commit-bound measurements in `COMPUTE_BENCHMARKS.md`.
