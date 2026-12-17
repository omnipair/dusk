# Outflow circuit breaker and guardian

Dusk assumes every guard can fail: pricing, write-offs, accounting, LTV checks,
payout math. The outflow breaker does not try to find the failure. It bounds
its physical result: how much of a market's custody can leave per day. A
guardian key can pause withdrawals and switch on reduce-only at once.

Code: `OutflowState` and its constants in `state/market.rs`, `transitions/outflow.rs`
(meter math), the `ledger_checked!` / `outflow_metered!` wrappers in `lib.rs`,
`instructions/market/set_reduce_only.rs` (guardian, pause, operator cap) and
`ConfigureOutflowBreaker` in `instructions/futarchy/authority.rs`.

## What is measured

Each side of a market (base, quote) holds assets in three Market-owned vaults:
the reserve vault, the lending collateral vault and the leverage collateral
vault. The wrapper reads these six canonical balances before every
custody-moving instruction runs and again after it returns, and books the
difference. Only the spendable balance counts: a Token-2022 transfer fee
withheld in a vault belongs to the mint's withdraw authority, who can sweep it
at any time. Nothing else counts: a token account an attacker creates with the
Market PDA as owner is ignored, and moves between the market's own vaults net
to zero. The breaker never asks what an instruction meant to do.

Two meters per side:

| Meter | Watches | Every flow out of it must fit |
|---|---|---|
| Cash | reserve + leverage collateral vault (what LP capital finances) | the cash cap |
| Custody | all three vaults | the custody cap |

A reserve outflow must fit both; a collateral withdrawal only the custody
meter. Measuring custody alone would let collateral, or collateral parked for a
week, lift the cap on LP cash (in the v1 replay the day-one exploit bound would
rise from $18.4k to $33.4k).

## The cap

`cap = share × floor`, per meter and side, in raw tokens:

- **Share:** `FutarchyAuthority::outflow_cap_bps`, default 1,000 (10% per
  24 h), set by the futarchy authority and mirrored into each market at its
  next interest accrual.
- **Operator cap:** each market's operator may set an absolute daily cap per
  side in token atoms. The smaller cap applies, but an operator cap never takes
  a meter below 5% of its floor per day (`OUTFLOW_OPERATOR_FLOOR_BPS`), so an
  operator can slow exits and never freeze them. The operator lowers it at
  once (`lower_outflow_cap`); raising or clearing it is an `OutflowCap`
  parameter change with the full operator notice. The futarchy authority may
  clear it.
- **Floor:** a pessimistic balance of the meter's vaults. It follows a lower
  balance with a 12 h half-life and a higher one with a 2.4-day half-life
  (about 87% of a rise in 7 days). It is fed by the balance stored at the end
  of the previous metered instruction, weighted by elapsed time, so nothing
  done inside one slot moves it. It is first set only from a balance that
  stood across a slot boundary, and for its first 24 h it falls at once to any
  lower balance, so a seed held for one slot and removed leaves no cap behind.

## The level

Each meter keeps one signed level in billionths of an atom.

- Outflows raise it, inflows lower it: net, not gross. Borrowing and repaying
  in a loop cannot fill it, and neither can depositing and withdrawing.
- A positive level refills at `cap` per 24 h.
- A negative level is credit from recent inflows. It decays with a 6 h
  half-life, so a deposit offsets other outflows for hours, not weeks.
- An instruction that raises a level beyond its limit reverts
  `OutflowLimitExceeded` and logs what fits now and when to retry.
  `preview_outflow` returns each side's room under the futarchy authority's
  current share, which the next metered instruction applies. Instructions
  that only add credit never revert.

## Kinds

| Kind | Instructions | Booking | Limit |
|---|---|---|---|
| Borrow | `borrow` | raw | half the cap, so exits always keep the other half |
| Outflow | LP exits and deposits, collateral, leverage, repays, revenue claims | raw | cap |
| Liquidation | flash liquidation (begin + settle as one unit), emergency liquidation | signed excess at the risk EMA: output value minus input value; a positive excess raises the output side, a negative one credits the input side (never more than the raw input) | never refused |
| hLP rescue | hLP flash (begin + settle), `close_insolvent_hlp` | as Liquidation | never refused by the cap; stopped by the pause |

Swaps are not metered (owner decision, 2026-12-17): honest trading is never
throttled, and a swap's safety rests on the curve paying no more than it
should. An hLP recovery that runs inside a swap is unmetered with it. A swap
still records its two reserve balances (nothing booked, nothing refused), so
the floors follow the reserves swaps leave.
Liquidations are booked, not excluded: excluding them would let a
self-liquidation release collateral uncounted and a re-deposit of it buy
fresh credit. An honest liquidation books its bonus net of fees plus the
owner's leftover equity.

## Guardian, pause and reduce-only

- `guardian` is stored in `FutarchyAuthority` (initially the emergency key) and
  rotated by the futarchy authority with `configure_outflow_breaker`.
- The guardian may only switch guards on: `set_market_reduce_only` (per-market
  reduce-only and withdrawal pause) and `set_global_reduce_only`. The futarchy
  authority switches them either way. A stolen guardian key can freeze, never
  unfreeze, and cannot move funds.
- **Pause** stops every outflow that adds risk or removes assets: borrows, LP
  exits, collateral withdrawals, leverage payouts, revenue claims and hLP
  rescues. Borrower/leverage liquidations keep running (swaps are not
  metered, so they run too); deposits,
  repays and margin adds keep working. The pause is per market; several
  markets can be paused in one transaction.
- **Reduce-only** blocks every risk-increasing action: borrowing, opening or
  increasing leverage, hLP deposits, liquidity seeding, collateral withdrawal
  with debt. A leverage position takes profit only by closing or by
  repaying all its debt: while debt remains, `decrease_leverage` applies its
  whole swap output to the debt and returns at most rounding dust, so it needs
  no reduce-only gate. A surplus beyond that is still metered by the breaker.
- Guard flags are optional per call: `None` leaves a flag as it is, so a
  futarchy call that only clears an operator cap cannot unpause by accident.

## Guarantee

Per side and meter, over a window of length T: net metered raw outflow ≤
`cap × (1 + T / 24 h)` + credit outstanding at the window start +
liquidation legs paid at no more than their risk-EMA value. Value that leaves
through swaps is outside this bound. Any 24 h span can see up
to about twice the cap (burst plus refill), as with every token bucket. A bug
inside a liquidation path is booked but not stopped in that instruction; it
then blocks later outflows.

## Measured

Replaying Omnipair v1 history (79 pools, 10,587 active pool-days; dust pools
and whole-pool wind-downs excluded):

| Share | Pool-days with a revert | LP exits that hit: refill-only wait (median) |
|---|---|---|
| 5% | 2.0% | 83 h |
| 10% | 1.6% | 33 h |
| 20% | 1.2% | 12 h |

About 81% of hits are one withdrawal larger than the whole daily cap; the user
takes what fits and returns. Live Dusk markets never hit. (While swaps were
still metered by their excess over a 1 h EMA, they hit 5 times out of 248,400
swaps with a positive excess.)

The v1 exploit (26 pools, $165.6k of $186.3k cash drained in one bundle each)
replays to at most $18.4k on day one through metered instructions. On
stORE/USDC the bundle reverts at `remove_liquidity`, after the borrow consumed
the attacker's own deposit credit. A curve or pricing bug that pays out through
swaps is not bounded (residual 1).

## Residuals

1. Swaps are not metered: a bug that makes the curve pay out more than it
   should drains through swaps without any cap. A liquidation paid at no more
   than its risk-EMA value (for example at a stale EMA in a crash) is not
   counted either.
2. A bug inside a liquidation path is booked, not stopped.
3. While paused or at the cap, a position can only repay or add margin; a close
   that pays out waits and the position may be liquidated meanwhile.
4. Big exits drain geometrically: an LP owning 50% of a side needs about 7 days
   at 10% if nobody else moves; 90% needs about 22 days.
5. A fresh deposit is protected only once its credit decays (about a day).
6. The share is mirrored at accrual: an instruction that does not accrue reads
   the previous share until the market's next accrual. The accrual that
   changes it first closes the elapsed refill under the old share.
7. hLP rescues (hLP flash, `close_insolvent_hlp`) are booked like
   liquidations and never refused by the cap, only stopped by the pause.
8. The lending collateral vault has no meter of its own: a bug in a
   collateral path can take up to the custody cap, which also counts the
   reserve (with 1,000,000 in reserve and 100,000 of collateral, all of the
   collateral). Splitting it out made collateral exits wait more in the v1
   replay (51 vs 29 hits).
9. For a Token-2022 transfer-fee asset, the fee charged when an instruction
   moves it between two market vaults (a leverage decrease or close) counts
   as an outflow, as it really leaves custody. Under the pause, or with the
   meter exactly at its cap, such a move can revert; the position can repay
   with outside funds instead.
