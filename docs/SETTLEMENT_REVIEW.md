# Historical settlement review at `0827da58`

See [the updated review](VERIFICATION_CURRENT.md) for all 19 cases after the changes. The line numbers and scratch diagnostics below apply only to the previous snapshot.

Local snapshot `0827da582ec45cc1174a26f9f5874765da619f35` with the verification changes listed in the evidence.
All 19 original Rust refusals were reproduced. One is a confirmed sequencing
defect in an emergency settlement helper. Two more look like a missing
distress step. The rest require more precise fixture or model conditions.

| Cases | Finding | Implication |
|---:|---|---|
| 1 | A price read combines a new inventory with an old offset | Fix the read order in the EMA path. The final point fits exactly. |
| 2 | A vault becomes negative before the active hedge rebuild | Confirm when a new freeze is authorized. The existing freeze allows both helpers to finish. |
| 5 | An ordinary reserve, frozen reserve or ordinary book is negative | Keep the guards. Define how a distressed market can finish settlement when there is no valid ordinary rebuild. |
| 2 | The two zero-recovery fixtures also have negative ordinary inventory | Both fail the prior full-liquidation eligibility check on the same state. Separate these helper stress tests from instruction tests. |
| 9 | A synthetic deficit and a cash check against all surplus | The check is restrictive on these snapshots. They do not establish a real wind-down blockage. |

The grouping is 1 + 2 + 7 + 9, with two of the seven shown separately because
the normal quote already rejects them. **No original refusal has been waived.**
This work does not establish a successful on-chain sequence, loss of funds,
permanent lock or universal ability to settle. No program source was changed in
this pass. The controlled comparisons run only on copies.

## The BrokenInvariant case

Seed 2, `positions.txt` line 133. The generator changes an EMA and obtains a
real emergency quote. Initial market invariants pass. The existing
[settlement policy](../programs/dusk/src/transitions/amm/swap.rs#L221)
keeps the pre-settlement pricing point for an EMA inventory settlement.
A sale through the curve instead keeps the sale endpoint.

The lifecycle updates the ledger. Before the loss rebase,
[the NAV calculation](../programs/dusk/src/transitions/leverage.rs#L1002)
asks for a fresh spot. The [point calculation](../programs/dusk/src/transitions/amm/mod.rs#L1554)
still uses the old signed offsets. The [checked shift](../programs/dusk/src/transitions/amm/curve.rs#L1346)
fails on the quote coordinate. Values are in normalized reserve units.

| Quote coordinate | Amount |
|---|---:|
| Starting inventory | 53,893,228,537,188,102,195,579 |
| Stored offset | −52,639,517,011,422,364,204,678 |
| Authorized priced amount | 1,253,711,525,765,737,990,901 |
| Interim inventory | 50,269,949,790,685,907,634,086 |
| Interim inventory plus old offset | −2,369,567,220,736,456,570,592 |

The whole priced amount remains available on both axes. The negative
coordinate is an artifact of mixing snapshots. The refusal happens before
the normal rebase can restore consistent offsets. The failing call commits
no observed price change.

On the same prepared input, using the pre-settlement spot just for the
starting NAV mark lets `apply_emergency_liquidation` finish. Both priced
coordinates, both directional spots, center and curve cache are unchanged.
The position has zero debt shares and collateral, the deficits are unchanged
and the market and virtual reserve checks pass. A freeze alone still fails.
The [Lean witness](../formal/lean/Dusk/Accounting/SettlementDomain.lean)
checks the exact failing subtraction and both coordinates of the retained
point. The general mark theorem assumes a fixed pricing function.

**Recommended correction.** Carry the authorized mark across the ledger update
for inventory settlement. Preserve the sale's endpoint for a through-curve
liquidation. Keep checked arithmetic. Before adopting that change, compare
the signed NAV deltas, subsequent yield, risk updates and custody effects on
full instructions, including previously successful settlements.

## The two active-vault refusals

Both emergency quotes are prepared successfully. After the loss rebase the
[rebuild](../programs/dusk/src/transitions/amm/swap.rs#L320) encounters
[negative marked equity](../programs/dusk/src/transitions/amm/mod.rs#L1827)
on an unfrozen vault. Independent signed arithmetic reproduces the sign,
including truncation toward zero. Changing only the starting mark does
not fix these two. Invoking the existing
[distress freeze](../programs/dusk/src/transitions/amm/mod.rs#L1623)
before the rebuild gives the following results.

| Seed and positions line | Frozen vault | Retained geometry | Paired executable quotes |
|---|---|---|---:|
| 2 / 6824 | Quote | Exact point, identical cache | 6 of 8 |
| 3 / 5230 | Base | Smaller point at the floored ray intersection, refitted cache | 4 of 8 |

Both have unchanged directional spots, zero remaining debt shares and
collateral, unchanged deficits and valid market and reserve checks. No
coordinate grew. Including the 4 of 8 paired probes on the preceding
`BrokenInvariant` comparison, the existing
[FV-000 loss assertions](../programs/dusk/src/tests/transitions/price_integrity.rs#L433)
passed on all three comparisons. Fourteen quotes executed on both sides,
ten on neither, with no arrivals or disappearances. These probes cover
four sizes in each direction under the existing tolerances.

The [quote preparation path](../programs/dusk/src/transitions/amm/mod.rs#L2189)
already has a freeze and retry step. This supports the timing diagnosis.
Authorization to freeze in this settlement phase, downstream recovery
rights, required accounts and compute cost still need validation. Retain
the negative-equity guard.

## Seven economically constrained inputs

| Seed / file / line | First failed condition |
|---|---|
| 2 / positions / 6258 | Ordinary quote inventory below zero |
| 3 / positions / 8906 | Ordinary quote inventory below zero on a curve sale |
| 3 / terminal / 28109 | Ordinary quote inventory below zero on simulated recovery |
| 4 / terminal / 31609 | Ordinary base inventory below zero on simulated recovery |
| 3 / positions / 7466 | Frozen-adjusted base inventory below zero |
| 1 / positions / 6607 | Ordinary quote book below zero |
| 2 / positions / 8160 | Ordinary base book below zero |

[Ordinary inventory](../programs/dusk/src/transitions/amm/mod.rs#L1363)
and [frozen-adjusted inventory](../programs/dusk/src/transitions/amm/mod.rs#L1614)
must support a positive point. Even including the existing frozen
adjustments where relevant does not restore positivity in these examples.
A negative [ordinary book](../programs/dusk/src/transitions/liquidity/hlp/integrated.rs#L173)
is a different failure. At the observed mark, equity and opposite borrowing
exceed the reserve. Changing just the split between priced and unpriced
amounts cannot make the total positive.

For the two [generated recoveries](../programs/dusk/src/tests/formal/terminal.rs#L328)
the recorder sampled zero proceeds. Dusk's full quote with the test fee
settings gives `PositionNotLiquidatable` in both cases. For the
[curve sale](../programs/dusk/src/tests/formal/positions.rs#L229) the
recorder sampled 171,047,442,708 atoms of repayment. The actual quote and
[settlement terms](../programs/dusk/src/transitions/flash_settlement.rs#L59)
give 100,314,924,689 at the same slot, collateral and share burn. The swap
covers the obligation. Replaying those terms still leaves negative ordinary
quote inventory and returns `InsufficientLiquidity`.

These are justified refusals of the attempted rebuilds. The fixture
eligibility check uses the same synthetic market, default transfer fees and
no interleaving. A separate liveness requirement is needed for markets
that have no admissible active rebuild. A check that prevents a negative
book cannot establish whether a different resolution is always available.

## Nine terminal flash cases

All rows are in `terminal.txt`. Seed 1 has lines 1182, 1488, 8423 and
22241. Seed 2 has 10789, 20371 and 30091. Seed 3 has 5035. Seed 4 has
23673. All reach the same [early cash check](../programs/dusk/src/transitions/liquidity/hlp/flash_terminal.rs#L78).
Seven recorded payments differ from the original quote. All nine fail
again with the original quoted credit, as bound by the
[session](../programs/dusk/src/instructions/hlp_flash.rs#L360).

Let C be pre-payment borrowed-asset cash, D indexed debt, B the vault's
borrowed claim and P the payment. Held interest can only fill a shortfall.
Consequently the early requirement simplifies exactly.

```text
C + P ≥ surplus   ⇔   C + D ≥ B
```

The independent predicate uses three recorded inputs and no outputs.
It matches 3,063 successes and all nine refusals in 3,072 terminal rows.
On these nine inputs the shortfall ranges from 1 to 33,699,801 borrowed
token atoms, across different markets. A larger payment adds the same
amount to both sides. This equality describes the early guard only.

On an unwiped market, eligibility already requires B plus the target's EMA
value to be at most D. On a newly wiped side, the
[real deficit entry](../programs/dusk/src/transitions/tranches/market.rs#L199)
only covers the shortfall and leaves zero LP principal on that side.
For claims computed from those balances, a zero target cannot release
positive collateral and a zero borrowed side has B equal to zero.
The [generator](../programs/dusk/src/tests/formal/terminal.rs#L82) adds
1,000 to both deficit and credited interest. This turns on wind-down while
preserving [principal](../programs/dusk/src/transitions/ledger.rs#L126).
All nine have positive principal on both sides. The fresh-wipe proof
does not rule out later balance changes or interleaving.

The helper credits holders on the ledger. Only the cash-limited protocol
portion of [forfeited receipts](../programs/dusk/src/transitions/liquidity/hlp/harvest.rs#L77)
requires an immediate surplus debit. In a diagnostic clone restricted to
these zero-loss, zero-interest wind-downs, accounting for actual debits
allowed all nine to complete at both recorded and original payments.
Fourteen postconditions cover ledger credits, protocol amounts, reserves,
shares, receivable, terminal status, held interest, junior backing, loss and
deficits. These comparisons do not establish later payment of the credited
claims. The [documented cash-limited claims policy](LP_INTEREST_ACCOUNTING.md#L100)
makes the distinction material.

**Decision needed before changing the guard.** Establish whether a valid
wind-down can have two positive principal balances with a remaining
deficit, and whether terminal credits must be immediately redeemable.
Preserve the guard until that contract is decided. Keep a fixture created
by a genuine deficit entry separate from artificially stressed ledger tests.

## Evidence and reproduction

The [primary comparator](../formal/lean/Differential.lean) checks ledger
flows with observed trade inputs. Failed position trades can supply planned
fields. The recovery rows omit the curve and quote eligibility inputs.
The terminal comparator models surplus allocation without the early cash
predicate. A matching result on these fields cannot prove whole-instruction
admissibility. The supplemental checker independently computes local signed
predicates from observed snapshots. It still trusts Rust for those snapshots,
the quote, and other state transitions.

From the worktree root with the four existing seed directories and reviewed
refusal file in `target/fv`, run the following locally.

```powershell
python formal/settlements/observe.py
python formal/settlements/reconcile.py
python formal/settlements/test_reconcile.py
python formal/verify_local.py lean
```

[observe.py](../formal/settlements/observe.py) stages source under
`target/fv-settlements/scratch` and builds offline. [checkpoints.py](../formal/settlements/checkpoints.py)
applies isolated comparisons there. All eight complete output files
matched the original bytes across four seeds. [reconcile.py](../formal/settlements/reconcile.py)
pins all 19 inputs to the refusal registry and emits
[cases.csv](../target/fv-settlements/cases.csv) and
[summary.json](../target/fv-settlements/summary.json). The signed margin
in the CSV is the rejected coordinate, marked equity, book or cash minus
required surplus, in the units of that row. It is not a monetary loss.
[Test controls](../formal/settlements/test_reconcile.py) alter 17 individual
observations in memory and require rejection.

The 13 new Lean results are in the ordinary build and axiom audit.
All 53 asymmetric decisions, including these 19, remain in the primary
comparison. The separate equal-gross price failures remain open. No
release clearance follows from this review.
