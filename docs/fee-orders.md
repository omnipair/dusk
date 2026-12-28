# Fee orders

Dusk pays an LP's swap fees and credited interest in both of the market's tokens, as they accrue. A fee order is a keeper order in the leverage-delegate program that does one of two things with them, by the owner's rule:

| Action | Result |
| --- | --- |
| 1: reinvest | Both tokens are added back to the pool; the new srLP goes to the owner |
| 2: convert to base | The quote side is sold for base; base goes to the owner |
| 3: convert to quote | The base side is sold for quote; quote goes to the owner |

The owner's srLP never leaves their wallet. The order only claims what Dusk would pay the owner.

## Opening, changing and stopping

One order exists for each market and owner, at the address `["fee_order", market, owner]`. Before `create_fee_order`, the owner's client:

1. creates the order's canonical token accounts for base, quote and srLP;
2. initializes the order's srLP yield accounts (Dusk `initialize_yield_accounts`, owner = the order);
3. points the recipient of both of the owner's srLP yield accounts at the order (Dusk `set_yield_recipient`).

`create_fee_order` checks all three. `DuskFeeOrders.createInstructions` returns the whole list. Fee orders hold only mints without a transfer fee; a Token-2022 mint cannot add one after it is created.

`update_fee_order` replaces the rule. Setting the recipient back to the owner in Dusk stops the order at once: executions are then refused. `cancel_fee_order` does that too, sends anything the order holds to the owner's canonical accounts, and closes the order and its token accounts, returning the rent.

## The rule

| Field | Meaning |
| --- | --- |
| `min_claim_quote` | Smallest claim worth executing: its value in quote at the risk EMA, raw units, at least 1 |
| `min_interval_slots` | Slots between executions |
| `min_price_e18`, `max_price_e18` | Base price in quote (1e18 scale) the risk EMA must sit within; 0 leaves a limit off |
| `max_spot_ema_gap_bps` | Largest gap between the pool's latest marginal price and the risk EMA, at most 10% |
| `slippage_bps` | Largest shortfall of a swap's output from the input's value at the risk EMA, at most 10% |
| `keeper_fee_bps` | The keeper's share of each claimed token, at most 1% |
| `expires_at` | Unix time after which the order stops; 0 never expires |

## Execution

`execute_fee_order` is permissionless and runs in one instruction:

1. Check the expiry and interval, the market's accounts, the order's and owner's accounts, and that both recipients still name the order.
2. Check the price: nothing has changed the pool's curve earlier in this slot; the risk EMA is inside the owner's price limits; and the pool's last marginal price, set in an earlier slot, is within the allowed gap of the EMA.
3. Claim each side through Dusk `harvest`, with the order as caller. A side is skipped when a harvest would pay nothing (no fees owed, and no interest the side's cash can pay), withdrawals are paused, or the claim would use more than half of that side's payout room under the outflow breaker as Dusk meters it (the governance cap). Claims are payouts: they never reach the share of the cap kept for LP exits and collateral withdrawals. The room is read before Dusk accrues interest in the harvest, so one claim can take a little more than half.
4. Require the claim to reach `min_claim_quote`.
5. Pay the keeper its share and the protocol its 10 bps order fee, in each token, to the treasury's canonical accounts.
6. Reinvest: swap the part that is out of the pool's ratio, then `add_liquidity` as the order, requiring at least the proportional srLP less slippage, and send the srLP to the owner. Convert: swap the other token in full. Every swap must return the input's value at the risk EMA less slippage and less twelve atoms of the coarser token for Dusk's own rounding (its fee rounded up, one hLP settlement for each vault of up to four atoms, the output rounded down; proved enough at every price). An input whose value cannot cover that is not swapped and goes to the owner, so a few atoms of fees, or dust sent to the order, never block it.
7. Send everything left to the owner's canonical accounts.

Any failure rolls back the whole execution, and the fees stay claimable in Dusk. A reinvest waits while Dusk refuses deposits (a frozen hLP vault, a wiped curve, reduce-only); the owner can switch the order to convert, or cancel it.

## What protects the owner, and what does not

Swaps are valued at the risk EMA, which lags the pool. After a real move the pool's price sits away from the EMA, and the band refuses until the EMA catches up. Without the same-slot rule in step 2, a trader could push the pool back towards the lagging EMA just before the order in the same transaction, pass the band, and buy the owner's tokens at the EMA's stale price: the bound would be the EMA's lag plus slippage, not slippage. With the rule, such a push must hold across a slot boundary, where every arbitrageur can take it back. What remains is a trader willing to carry a pushed pool across a slot boundary, open to arbitrage for that slot (most realistic on a thin pool nobody watches, or for a leader who controls consecutive slots). The owner's loss is then the EMA's lag behind the market plus their slippage, on the amount the order sells: the allowed gap does not bound it, because the push sets the pool's price. A large claim on a small pool is the case worth avoiding: the push costs the pusher about the pool's swap fee on a trade the size of the move, so it pays only when the claim is a sizeable share of the pool. Any instruction that touches the market earlier in the slot defers the order to the next slot, including ones that move no price (a harvest, a deposit, a collateral donation of one atom): at most one fee order runs per market per slot, and a cheap transaction placed before a keeper pushes its execution to a later slot. This costs only time; the fees stay claimable. Keepers place the order first in a slot, and an EMA refresh must land in an earlier slot.

The keeper earns only its share of what the order claims, at most 1%.

Executions request a 256 KiB heap frame. Remaining accounts come in three groups: the hLP swap accounts when the market has hLP capital (`swap_account_count`), the oracle accounts of an oracle-guided market (`oracle_account_count`, read by its swaps and deposits), then the srLP transfer-hook accounts. A reinvest on a market with hLP capital needs an address lookup table for the market's shared accounts; `feeOrderLookupTablePlan` prepares one. Measured in LiteSVM: reinvest 660k–750k compute units, convert 345k–415k, about 760 bytes with the table.

The order's two Dusk yield accounts keep their rent after a cancel: Dusk has no instruction to close yield accounts. Mints with issuer powers (a permanent delegate, accounts frozen by default) can move or stall the order's tokens like any holder's.
