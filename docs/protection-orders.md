# Repayment donations and LP-funded protection

Anyone may repay an existing borrow or leverage position with tokens from an account they own. `repay.owner`, `repay_leverage.owner`, and `add_leverage_margin.owner` identify the **payer**. The position owner stays unchanged; events report the borrower as `owner` and the payer as `metadata.signer`. Repayment grants no withdrawal, delegation, or collateral rights. The supplied amount is the payer's maximum gross debit, including transfer fees. Dusk only transfers the amount needed for the debt shares it can safely burn; excess remains with the payer. Dust below a repayable share is rejected.

`donate_collateral` adds either supported market asset to an existing borrow position without changing its owner, referral binding, or stored liquidation terms. Creation still uses the owner-authorized `deposit_collateral` instruction. Donations are irrevocable. The owner can sweep both collateral balances and close a debt-free position in `withdraw_all_collateral`, including dust donated immediately before that transaction. The donor cannot force a position open after closure.

For leverage, `repay_leverage` (and the existing `add_leverage_margin`) is a debt repayment: the collateral quantity and market exposure remain in the position. It now allows partial rescue while still liquidatable and complete repayment. After complete repayment, only the position owner can use `withdraw_repaid_leverage` to receive the collateral and close the position. `repay_leverage` skips the collateral-sale quote and emits `closeout_value: 0` to indicate it is unquoted; `add_leverage_margin` also omits that quote after full repayment. Neither operation sells collateral. Selling collateral to reduce exposure continues to use the existing decrease/close instructions.

## Sponsor authorization

`preview_protection_order` returns the current health as a u64, using the same refreshed accounting as execution; it does not change state.

The leverage-delegate program provides `create_protection_order`, `fund_protection_order`, `execute_protection_order`, `cancel_protection_order`, and `close_protection_order`. One order covers one existing position, one debt side, and one action:

| Action | Keeper supplies | Result |
| --- | --- | --- |
| 0: borrow repayment | Debt asset | Fewer fixed-debt shares |
| 1: borrow collateral | Opposite collateral asset | More collateral, same debt |
| 2: leverage repayment | Debt asset | Fewer isolated-debt shares, unchanged collateral |

The sponsor may differ from the borrower. The order binds the market, position address, and position owner. It explicitly authorizes **recurring protection, including later borrowing and reopening at that address by the same owner**, until expiry, cancellation, or budget exhaustion. It does not authorize a new owner at that address. Sponsors should use a separate order and budget for each beneficiary and choose an expiry accordingly.

The sponsor escrows srLP or hLP from the protected market. hLP must target the payment asset, and the order keeps the hLP mint it escrowed. Once `rotate_hlp_cohort` retires that mint, execution fails with `HlpCohortRetired` before any funds move; cancellation still refunds the retired LP. The order includes the total funded LP budget, maximum LP burn and payment per execution, trigger and target health, keeper reward in basis points, and `min_payment_per_lp_nad`. That last limit is a minimum ratio of actual gross payment to LP burned, multiplied by 1e9, using the raw units of both tokens. It prevents excessive redemption or poor execution relative to the payment made. It must be nonzero. Keeper rewards are rounded down and capped by the sponsor's chosen fee (at most 10%).

LP transfers need the native Dusk transfer-hook accounts and an initialized LP transfer-hook validation account. Initialize the order's LP custody token account and both yield accounts before creating the order. The custody token account must have no external delegate or close authority; use a newly created associated token account. Create and fund transfer only the authorized amount. Unsolicited extra LP does not increase the executable budget; cancellation refunds the entire custody balance.

Both yield accounts designate the sponsor as recipient. Escrowed LP retains normal yield accrual. The sponsor can harvest via the existing `harvest` instruction using the order as LP owner and the sponsor as caller/recipient. Cancellation returns remaining LP and leaves the order and yield accounts available for claiming earned yield.

After harvesting, the sponsor can call `close_protection_order` on a cancelled order. It requires an empty LP custody account and no accrued yield on either yield account; repeating cancellation refunds LP transferred into custody later. It closes the order, its LP custody account, and any asset custody accounts the sponsor passes, sending a remaining asset balance to the sponsor's token account first, and returns all rent to the sponsor. Dusk keeps the yield accounts, which still name the sponsor as recipient.

## Atomic keeper execution

1. Refresh market accounting in a read-only copy, bind the target, and check expiry, budget, and trigger.
2. Repay or add collateral using the keeper's own payment token account. Measure its actual gross debit.
3. Redeem the authorized LP through native Dusk withdrawal. Its reserve-cash and hLP solvency checks remain active. LP exits are not gated on market health (Dusk README, "LP exits and market health"), so a redemption may lower market health; step 6 still requires the position's own health to improve.
4. Reimburse the keeper's debit plus the authorized proportional reward, and pay the additional 10 bps protocol fee from sponsor redemption proceeds. Account for transfer fees and verify both credits. Redemption must cover both payments within the sponsor's existing LP limits.
5. Return unused redemption proceeds to the sponsor. For srLP, this includes the other asset; no swap or external route is used.
6. Reload the market and position and require final health to exceed its starting value. It must also reach the sponsor's target, unless the execution spends a whole per-execution allowance: a payment of `max_payment_per_execution` (a request for exactly that amount whose debit is within `ceil(borrow index) + 1` atoms of it, which covers Dusk's whole-share repayment. The slack is not grossed up for the payment mint's transfer fee, so with a high fee at a high borrow index such a request can fall a few atoms outside it and is then held to the target: in a fee sweep, no fee up to 50% at an index of 2 or below, 41% at 2.5, 34% at 3.5 and 29% at 5. This costs liveness only, not funds), or an LP burn equal to the lesser of `max_lp_per_execution` and the remaining budget. In a large price move one capped execution may not restore the target; it still settles when it improves health, and keepers can repeat it while the trigger holds. Deduct the LP burned from the budget.

All steps are one instruction. Failure, including unavailable withdrawal liquidity, a competing cancellation/liquidation, a changed target, or inadequate final health, rolls back repayment, redemption, reward, and protocol fee. The keeper needs working capital to advance the payment. The SDK supplies typed instruction builders; callers must simulate the complete transaction, include required transfer-hook accounts, and use address lookup tables or a requested heap frame when needed. The delegate allocates from the heap frame the transaction requests with Dusk's bump allocator; an execution that leaves debt on an oracle-guided market, which the default allocator could not fit, ran within the default 32 KiB with it, and `DuskProtectionOrders.executeTransaction` requests 256 KiB with a 1.4M compute-unit limit as margin.

Borrow health is liquidation capacity divided by debt in basis points, using the **linear valuation used by borrow liquidation**, with 10000 as the boundary. Leverage health uses the linear symmetric-EMA collateral value that leverage liquidation eligibility uses, after the collateral transfer fee, and the maintenance buffer, with one additional basis point of conservatism for integer rounding. It is not an executable closeout quote, so a same-slot price push cannot move it. Both return the maximum u64 for zero debt. Trigger must exceed 10000 and target must exceed trigger. These checks use Dusk's market state; they do not guarantee execution before liquidation during a price jump or a liquidity shortage.

Ordinary donations have no order budget or keeper reward. Order limits control the sponsor's escrow authorization, not the public repayment capability.


## Leverage take-profit and stop-loss

The owner sets a trigger price, a close percentage, and a positive minimum payout in debt-token atoms. The trigger uses the symmetric EMA for the collateral asset, expressed in whole debt tokens per whole collateral token. A take-profit triggers at or above that threshold. A stop-loss triggers at or below it.

A keeper can submit the close once the trigger is met. Dusk sells the selected slice through the live AMM. The delegate requires the owner's minimum after debt repayment, the keeper reward, the order fee, and token transfer fees. A fill below the minimum reverts and leaves the order open. Only the owner can change the trigger, close percentage, or minimum. The same rules apply to full and partial closes.

Standing orders created before this change require an owner-signed update to choose an EMA threshold and payout minimum. The owner can also cancel them to reclaim rent.

Closing a position leaves its other orders behind: a stop-loss that fills leaves the take-profit beside it. Such an order can never execute. Once the position account is closed anyone may call `close_orphaned_leverage_order`, which returns the order's rent to its owner; keepers do this for the owner. An order on an open position, or on one that only holds a parked payout, is the owner's to cancel.

## Leverage entry orders

`deposit_amount` funds the margin and the executor's net bounty. The order records the measured deposit credit and the margin left after the bounty's gross debit at creation. Execution recomputes that debit at the current epoch: a Token-2022 fee increase comes out of the margin, never the executor's net bounty, and a decrease leaves the margin at its recorded amount. Dusk then moves the margin into its reserve, a second transfer with its own fee. The margin Dusk records for the opened position must reach `min_margin_amount`; otherwise execution fails and the owner can still cancel.

## hLP stop orders

A stop order triggers when the principal NAV per hLP token is at or below the owner's threshold. That NAV is the target asset an exit of the order's tokens would return now, without claimable swap-fee and interest yield, with the accounts the executor passes: both vaults' srLP accounts ahead of the hook accounts, which the delegate requires, so the trigger and the exit both settle the vaults' funding first and the stop reads the vault's settled value. An execution without them fails `HlpSettlementAccountsRequired`. An hLP protection order's exit requires the same accounts, so it settles the vaults' funding first too. It reads the live curve, not a price EMA. A swap in the same transaction still cannot move it: every active-hLP swap re-hedges both vaults around its endpoint, so a vault's borrowed claim keeps matching its funding debt, and only that difference is valued at the curve price. In the regression test, a same-slot push of the price to 9x or 1/9 moved the NAV by at most 0.11 bp, with and without 46 days of accrued funding. A frozen vault is left out of the re-hedge, but its exit is refused, so its stop cannot execute.

The NAV falls mainly with funding interest, about 0.12% over 46 days in that test, so the order works as a funding-loss stop. A threshold within about a basis point of the current NAV can be reached by a price push. The owner then exits at about the fair NAV and pays the same 5% executor incentive and order fee the stop would have paid when funding reached it.

Execution measures the hLP withdrawal as the increase in the order's target-asset custody balance. A balance the account held before, such as a donation, neither blocks execution nor counts as proceeds; the owner receives it when the account closes. Once `rotate_hlp_cohort` retires the order's hLP mint, execution fails with `HlpCohortRetired` before any funds move; the owner can still cancel.

## Protocol order fee

Built-in voluntary order execution assesses a hard-coded **10 bps (0.10%)** protocol service fee. This is an additional owner/sponsor expense; it does not reduce the pool LPs' revenue allocation or the executor's existing incentive. Leverage entry and hLP stop execution pay up to the assessed fee from funds remaining after the promised keeper credit and owner's net minimum, so a service fee alone cannot strand an otherwise valid exit. Native liquidations, hLP rescue, direct repayments/collateral donations, order creation/cancellation, funding, and yield harvesting do not incur this service fee. Ordinary native trading/interest fees still apply.

| Order | Fee value, denominated in the payment token | Owner/sponsor funding |
| --- | --- | --- |
| Leverage entry | Actual opened margin plus borrowed principal | `protocol_fee_deposit_amount` is an additional gross deposit into the funding vault, separate from `deposit_amount`. Execution preserves the net executor bounty and forwards the margin described under Leverage entry orders, pays the fee from available surplus, then refunds any remainder. `min_owner_refund_out` bounds the actual refund credit. |
| Leverage take-profit / stop-loss | Executed collateral-sale output before debt repayment | Owner's close proceeds pay the fee in addition to the unchanged executor incentive. An insufficient residual reverts; native liquidation remains available. |
| hLP stop-loss / stop-rate | Actual withdrawal proceeds before executor incentive | The executor receives the stated incentive net of transfer fees. Owner's withdrawal proceeds pay the fee only after the keeper credit and owner's net minimum are reserved. |
| Borrow/leverage protection | Actual net repayment or collateral donation, excluding token transfer fees | Sponsor LP redemption covers the payment, full keeper reimbursement/reward, and fee. Insufficient output or LP budget reverts atomically. |

The assessed fee is rounded up to the smallest raw token unit; zero execution value has zero fee. Token-2022 fees are grossed up on the protocol transfer when the full fee is funded. For hLP orders, an underfunded fee may be partial or zero; a transfer that would credit the treasury nothing is skipped. A leverage entry order's fee is required in full at creation and at execution, so a debt-mint transfer-fee rise that leaves the fee escrow short reverts execution with `ProtocolFeeEscrowInsufficient`; the owner can still cancel and recover the deposit. Any gross debit is the owner's/sponsor's cost. Transfer-hook accounts must support the treasury transfer when it occurs.

Execution requires `protocol_fee.fee_recipient`, a token account owned by the canonical Dusk authority's `recipients.futarchy_treasury` and matching the payment mint. There is no administrator-settable order fee rate. `OrderProtocolFeePaid` reports the order, owner, mint, executed value, fee actually paid, gross debit, and actual treasury credit. Collection bypasses neither repayment accounting nor native market-solvency checks; this additional service revenue is sent directly to the configured futarchy treasury.

The SDK exports `ORDER_PROTOCOL_FEE_BPS`, `calculateOrderProtocolFee`, and `orderProtocolFeeAccounts`. Pass the latter's result as `protocolFee` in execution accounts, and initialize its treasury ATA if necessary. Quotes must include all native fees, token transfer fees, the keeper incentive, and this surcharge; for protection, choose the LP amount within the sponsor's stored limits.
