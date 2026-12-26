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
2. Check the band: the risk EMA is inside the owner's price limits and the pool's marginal price is within the allowed gap of it. A pool pushed away from its EMA cannot fill the order.
3. Claim each side through Dusk `harvest`, with the order as caller. A side is skipped when nothing is owed, withdrawals are paused, or the claim would use more than half of that side's payout room under the outflow breaker, so one automated claim never takes more than half of what is left. Claims are payouts: they never reach the share of the cap kept for LP exits and collateral withdrawals.
4. Require the claim to reach `min_claim_quote`.
5. Pay the keeper its share and the protocol its 10 bps order fee, in each token, to the treasury's canonical accounts.
6. Reinvest: swap the part that is out of the pool's ratio, then `add_liquidity` as the order, requiring at least the proportional srLP less slippage, and send the srLP to the owner. Convert: swap the other token in full. Every swap must return the input's value at the risk EMA less slippage; an input worth less than one atom of the output is not swapped.
7. Send everything left to the owner's canonical accounts.

Any failure rolls back the whole execution. The keeper earns only its share of what the order claims, so a keeper that moves the pool to profit from the swap has to beat both the EMA band and the slippage bound.

Executions request a 256 KiB heap frame. On a market with hLP capital, swaps carry the three hLP accounts first among the remaining accounts (`swap_account_count`), then the srLP transfer-hook accounts. A reinvest there needs an address lookup table for the market's shared accounts; `feeOrderLookupTablePlan` prepares one. Measured in LiteSVM: reinvest 660k–720k compute units, convert 345k–395k, about 760 bytes with the table.
