# Outflow circuit breaker and guardian

Dusk assumes every guard can fail: pricing, write-offs, accounting, LTV checks,
payout math. The outflow breaker does not try to find the failure. It bounds
its physical result: how much of a market's custody can leave per day. A
guardian (up to five keys) can pause withdrawals and switch on reduce-only at
once.

The breaker reads no price. Deposits add no immediate room. Vault balances
affect future capacity through the floor, and the program tracks withheld
transfer fees when measuring a single instruction's changes.

## What is measured

Each side of a market (base, quote) holds assets in three Market-owned vaults:
the reserve vault, the lending collateral vault and the leverage collateral
vault. The wrapper reads these six canonical balances before every
custody-moving instruction runs and again after it returns, and books the
difference. Custody and the floors count only the spendable balance: a
Token-2022 transfer fee withheld in a vault belongs to the mint's withdraw
authority, who can sweep it at any time. The change also counts what the
vaults withhold, so a fee-bearing move between two canonical vaults nets to
zero (residual 10). Nothing else counts: a token account an attacker creates with the
Market PDA as owner is ignored, and moves between one side's vaults within one
instruction net to zero. The breaker never asks what an instruction meant to
do.

Two meters per side:

| Meter | Watches | Every flow out of it must fit |
|---|---|---|
| Cash | reserve + leverage collateral vault (what LP capital finances) | the cash cap |
| Custody | all three vaults | the custody cap |

A reserve outflow must fit both; a collateral withdrawal only the custody
meter. Measuring custody alone would let collateral, or collateral parked for a
week, lift the cap on LP cash (in the v1 replay the day-one exploit bound would
rise from $18.4k to $33.4k).

## Operator settings in V2.1

A burst is the most a full meter can supply at once. A refill period is the
time it takes to restore that amount at a fixed capacity. Both meters track
usage continuously. Neither resets at midnight. One protocol hour is 18,000
slots at the nominal 200 ms per slot.

| Market setting | Inherited | Allowed |
|---|---:|---:|
| Outflow burst as a share of the floor | 10% | 5–30% |
| Outflow refill | 24 h | 6–72 h |
| Floor rise half-life | 24 h | 6–72 h |
| Floor fall half-life | 12 h | 1–48 h |
| Initial floor warmup | 24 h | 6–72 h |
| Share of the burst available to borrows and payouts | 75% | 50–90% |
| hLP funding burst as a share of clipped depth | 30% initially | 0–50% |
| hLP refill | 24 h | 6–72 h |

A `RiskLimits` proposal replaces the seven optional settings and the required
hLP percentage together. Zero in an override field inherits the default.
Zero in the separate hLP percentage stops new positive funding charges.
The operator or appointed manager uses the normal notice process (11 protocol
days on mainnet, then a seven-day execution window). The existing
`DailyHlpFundingLimit` proposal changes only the percentage and checks the
current period. These updates and `OutflowCap` share one proposal family.

For either meter, the program requires
`burst_bps × 24 ≤ daily_refill_bps × refill_hours`, where the daily maximum is
3,000 bps for outflows and 5,000 bps for hLP funding. With a six-hour period the
largest settings are 750 and 1,250 bps respectively. The check applies to the
normal terms even while an emergency ceiling is active. For hLP the basis can
change and repayments can release usage separately from timed refill.

## The cap

- Each meter starts with the inherited or operator percentage of its floor.
  A positive `FutarchyAuthority::outflow_cap_bps` remains an emergency ceiling
  across upgrade. Zero means no ceiling. Futarchy can clear it with
  `configure_outflow_breaker`. Clearing it restores the market terms, including
  the 10% fallback where no share is set. A new authority starts with zero.
- The operator may set an absolute burst cap in atoms per side. Its lower
  bound is 5% of the floor. An emergency ceiling can go lower. The historical
  minimum of one atom applies to every positive floor. The operator can
  lower an absolute cap immediately. Raising or removing it requires notice.
  Futarchy may clear the absolute caps separately. Either immediate action
  advances the `DailyLimits` revision, so pending proposals in that family
  must be proposed again and serve their notice again.
- The floor follows the balances recorded by previous instructions. No
  same-slot time elapses. During warmup a lower observation immediately
  lowers the floor. Afterwards each direction uses its own half-life.
- The effective burst refills over the configured period. While a ceiling
  is active, the slower of that rate and the emergency allowance per 24 hours
  applies. For example, a 7.5% burst over six hours with a 10% emergency
  ceiling refills 2.5% of a fixed floor in six hours. Without that ceiling it
  refills 7.5%. The initial burst remains 7.5% in both cases.
- Elapsed refill closes under the outgoing settings. Local terms change at
  execution. A market adopts global changes when it mirrors the authority
  at accrual. Previews apply the same ordering. A tighter limit may leave
  usage above the new cap until enough time passes. A change to the hLP
  period converts any fractional credit down to the new denominator.

## The level

Each meter keeps one level of used room in billionths of an atom.

- Outflows raise it: gross, not net. An inflow lowers nothing, so no deposit
  can buy room for a later exit, its own withdrawal included.
- Elapsed refill is the only way to lower usage.
- An instruction that raises a level beyond its limit reverts
  `OutflowLimitExceeded` and logs what fits now and when to retry.
  `preview_outflow` returns each side's room under the current market
  settings and emergency ceiling, which the next metered instruction applies. Instructions
  that only add assets never revert on the cap.
- A payout its holder cannot size pays at most the room it has now under
  the payout lane (below) and leaves the rest owed for a later call, so a claim larger than one day's cap
  leaves over several days instead of never (owner decision, 2026-12-19): `harvest` pays swap fees, then interest; a referral claim
  leaves the rest accrued; `withdraw_repaid_leverage` keeps the rest in the
  open position (`RepaidLeveragePartlyWithdrawn`) and closes it once a
  withdrawal empties it. It reverts `OutflowLimitExceeded` only when no room
  is left. Every other outflow is sized by its holder (an operator claim's
  `max_debit`, withdrawal and exit amounts; `withdraw_all_collateral` sweeps
  a position, but `withdraw_collateral` takes an amount) and reverts over the
  limit. `YieldClaimed` reports the swap fees and interest still owed.

- **Closing never waits for the breaker.** `close_leverage`, the delegated
  close and `decrease_leverage` realize their PnL in the debt token and pay
  what fits in the payout lane now: a delegated close pays the protocol fee
  first, then the executor incentive, then the owner. The rest is parked:
  booked in `LeveragePosition::parked_payout` and the side's
  `parked_payout_liability`, which custody counts, and paid later by
  `withdraw_parked_payout` (owner only, pays what fits). A fee the room cannot
  pay goes to the owner's parked balance. During a pause a close pays nothing
  and parks everything. A full close keeps the position account until its
  parked payout is withdrawn. `min_amount_out` and an order's
  `min_owner_payout` count immediate net credit plus the net amount of one
  withdrawal of the parked balance at the current epoch's fee. The same rule
  applies to `min_surplus_credit` on a decrease. A later fee change or several
  smaller withdrawals can change the amount the owner ultimately receives.
- A move between two canonical vaults of one side (a leverage open or close)
  nets to zero even when the mint charges a transfer fee: an instruction's
  change counts the fee the destination withholds. Custody and the floors
  count spendable balances only.

## Kinds

| Kind | Instructions | Counted | Limit |
|---|---|---|---|
| Borrow | `borrow` | raw outflow | Configured lane share, initially 75% |
| Payout | `harvest`, `claim_referral_interest`, `claim_operator_revenue`, `settle_protocol_auction`, `withdraw_repaid_leverage`, `withdraw_parked_payout`, leverage closes and `decrease_leverage` (which park what does not fit) | raw outflow | The same lane shared with borrows |
| Outflow | LP exits and deposits, collateral, leverage opens and margin, repays | raw outflow | cap |
| Liquidation | flash liquidation (both halves), emergency liquidation | nothing | none; runs during the pause |
| hLP rescue | hLP flash (both halves), `close_insolvent_hlp` | nothing | none; stopped by the pause |

Swaps, liquidations and hLP rescues are not metered (owner decisions,
2026-12-17 for swaps, 2026-12-18 for the rest). Each trades one asset for
another, so counting it fairly means weighing its input against its output at
some price, and every price available on chain is one users can move: the
pool's own reserves, or an average of them over time. A breaker input that a
user can move is a lever, both to buy room and to block other people's exits.
Their safety rests on their own pricing. An hLP recovery that runs inside a
swap is unmetered with it.

Their balances still feed the floors: a swap records its two reserve balances,
and a liquidation or rescue the vaults it moved, so the floors follow what
they leave. Nothing is booked and nothing is refused.

A deposit adds no room because deposit room is the lever an unmetered exit
opens: a self-liquidation takes collateral out unmetered, and depositing the
same collateral again would buy fresh room for the price of the liquidation
fee (an independent review measured 182,500 of room on a 107,500 cap in the
unit replay).

## Guardian, pause and reduce-only

- `FutarchyAuthority::guardians` lists up to five keys (`MAX_GUARDIANS`),
  members first and unused slots the default key. At init the verified
  deployer is the only guardian. The futarchy authority replaces the whole
  list with `configure_outflow_breaker`: 1 to 5 distinct keys, none the
  default key. An empty list is refused, so a fast pause always exists; a
  compromised guardian is removed by sending a list without it.
- Each guardian may only switch guards on: `set_market_reduce_only` (per-market
  reduce-only and withdrawal pause) and `set_global_reduce_only`. The futarchy
  authority switches them either way. A stolen guardian key can freeze, never
  unfreeze, and cannot move funds.
- **Pause** stops every outflow that adds risk or removes assets: borrows, LP
  exits, collateral withdrawals, leverage payouts, revenue claims and hLP
  rescues, either half of an hLP flash included. Borrower and leverage
  liquidations keep running, and so do swaps; deposits, repays and margin adds
  keep working. The pause is per market; several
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

For one meter over an interval of length T, let B be the largest effective
burst and R the largest effective refill per protocol day during the interval.
Metered outflow is at most `B + R × T / 24 h`. This includes the burst available
at the start. Under default timing R equals B. An emergency ceiling limits
both. Amounts use the meter's units and include the one-atom minimum.

The bound covers metered flows only. Swaps, liquidations and hLP rescues
remain outside it. A fee-bearing deposit can also reduce spendable custody by
its transfer fee (residual 10). Historical measurements below use the settings
specified in those runs.

## Measured

Replaying Omnipair v1 history (79 pools, 10,587 active pool-days; swaps and
liquidations unmetered; every instruction over its limit counted and
reverted, no retry modeled; dust pools and whole-pool wind-downs excluded):

| Share | Pool-days with a revert | Reverted instructions | LP exits that hit: refill-only wait (median) |
|---|---|---|---|
| 5% | 2.2% | 688 | 46 h |
| 10% | 1.6% | 439 | 24 h |
| 20% | 1.1% | 283 | 9 h |
| 25% | 0.9% | 220 | 8 h |

With the floor's earlier 2.4-day rise and a 50% borrow and payout share, the
same replay reverted 540 instructions at 10% and 299 at 25%. The change is
mostly borrows (194 to 120 at 25%); LP exits did not get worse (88 to 85).

Gross metering reverts more often than the netted meter it replaced (540
against 353 at 10%, both with the earlier floor and share): mostly borrows,
because a repay no longer frees borrow room, and collateral withdrawals,
because a deposit no longer offsets its own withdrawal. LP exits barely
change.

The v1 exploit (26 pools, $165.6k of $186.3k cash drained in one bundle each)
replays to at most $18.4k on day one through metered instructions at a 10%
share; the bound is proportional to the share, so about $46k at 25%. On
stORE/USDC the bundle now reverts at the borrow: the flash-funded liquidity
add buys no room. A bug that pays out through swaps, liquidations or hLP
rescues is not bounded (residuals 1 and 2).

## Residuals

1. Swaps are not metered: a bug that makes the curve pay out more than it
   should drains through swaps without any cap.
2. Liquidations and hLP rescues are not metered: a bug in either path drains
   without any cap. The pause stops hLP rescues; nothing stops liquidations.
   A self-liquidation also takes its own collateral out unmetered.
3. A close or decrease never waits: while paused or with no room in the
   payout lane it completes and parks its payout, which the owner withdraws
   as the lane refills. Parked balances are fixed owed amounts. If a close
   or settlement bug inflates them, the pause stops their withdrawal but not
   their booking, so the upgrade that fixes the bug must also correct the
   affected positions' `parked_payout` and the side's
   `parked_payout_liability` together. Parked tokens stay in the reserve
   vault until withdrawn, so they keep the debt side's cash floor up by
   their amount, and that side's cap by its share of it, as other
   liabilities held in the vault do.
4. Big exits drain geometrically: an LP owning 50% of a side needs about 7 days
   at 10% if nobody else moves; 90% needs about 22 days.
5. Anyone can keep a meter full by depositing and withdrawing their own
   tokens: each withdrawal uses room and the deposit gives none back. Capital
   of about 1% of the cap is enough (cycled a hundred times it fills the
   meter), and small cycles as it refills keep it full for as long as they
   are repeated, for transaction fees. Every other exit on that side waits
   meanwhile; nothing in the breaker stops it, and an operator can use it to
   hold exits through its own cap notice. Accepted by the
   owner (2026-12-19) over deposit room, which an unmetered exit turns into a
   lever: a self-liquidation and re-deposit buys room. A deposit made by
   mistake also leaves only at the cap.
6. The share is mirrored at accrual: an instruction that does not accrue reads
   the previous share until the market's next accrual. The accrual that
   changes it first closes the elapsed refill under the old share.
7. A repay frees no borrow room: a borrow-repay loop fills the 75% of a
   meter that borrows share with payouts, for transaction fees and until it
   refills. Meanwhile every close and decrease on that side parks its whole
   payout, and every harvest, referral claim, operator claim, auction
   settlement, repaid-leverage withdrawal and parked withdrawal there waits.
   LP exits and collateral withdrawals keep the last quarter.
8. Until a side's floor is set (a new market's first slot, or after the side
   emptied), every metered outflow on it reverts, taking back a deposit made
   in that slot included.
9. The lending collateral vault has no meter of its own: a bug in a
   collateral path can take up to the custody cap, which also counts the
   reserve (with 1,000,000 in reserve and 100,000 of collateral, all of the
   collateral). Splitting it out made collateral exits wait more in the v1
   replay (51 vs 29 hits).
10. For a Token-2022 transfer-fee asset, an instruction's change counts the
    fee its vaults withhold, so a move between two market vaults (a leverage
    open, decrease or close) nets to zero. The same rule counts a fee-bearing
    deposit at its gross amount, so within one instruction that also pays
    out, spendable custody can fall by the room plus that deposit's transfer
    fee. The extra is the fee, which goes to the mint's withdraw authority,
    not to the caller.
11. A deposit that stays raises the cap within the day. On a pool of 1,000,000
    with a cap of 100,000, hourly withdrawals take 264,974 in the 24 hours
    after a deposit of the pool's own size and 950,505 after one of ten times
    it (232,643 and 576,003 with the earlier 2.4-day rise). An advance refills
    the whole gap before it at the cap of that moment, so fewer, well-timed
    withdrawals take more: 282,321 and 1,057,455 in the best sequences found.
    The guarantee above still bounds both. The depositor's own tokens leave
    through the same meter, so raising the cap this way locks more capital
    than it lets out.
