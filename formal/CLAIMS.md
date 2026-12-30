# Documented claims and their proofs

Statements from the documentation and from comments in the source, each with the theorem behind it. Names are inside the `Dusk` namespace; the conditions are in the module's summary and in [`README.md`](README.md). "By hand" marks a number that follows from the stated formula by simple arithmetic, without a theorem.

This isn't every statement in the documentation. One that is missing here has no proof here. Every name below exists in the Lean project of this commit and compiles (`formal/coverage.py` checks that); the rows were written against the documents of `89e25446`, and only the rows whose theorems were restated when the models were brought to the final code (the hLP debt and the outflow check) were rewritten.

## `programs/dusk/README.md`

| Claim | Proof |
|---|---|
| `remove_liquidity` returns pro-rata reserves | `Shares.burn_price`, `Deposit.Moves.kept` |
| An hLP entry pays the slice of the recenter bucket that its new srLP will claim | `Entry.premium_covers` |
| A depth step costs the LPs at most the claimable fee they keep, and the trade paid at least twice the step | `Refill.step_le_kept`, `Refill.kept_claimable`, `Refill.two_step_le` |
| A step moves the offset toward zero and never past the inventory | `Refill.step_le_rest` |
| Whoever pushes the price pays at least what the steps give back, however long the push is held | `Refill.Traded.trader_pays`, up to the curve's rounding |
| Frequent checkpoints never round income away; less than one atom per holder, asset and lane is left at the end | `Growth.accrue_split`, `Growth.accrue_remainder_lt` |
| Counting recorded collateral adds at most one atom per position to what rewriting every position would give | `Lending.counted_le_rewritten`, when all records were written on the same side of today's price |
| With records on both sides, a side counts at most up to the cap on today's debt | `Lending.counted_worth` |
| Liquidity held for a few minutes buys back almost none of the admission depth: 0.8% after four minutes, 11% after an hour | `Observed.Depths.climb`; numbers by hand, `1 - 2^(-t / 6 h)` |
| Split leverage positions add up to one | `Leverage.covered_sum` |
| A flash fill improves health only above 4.78% equity at 7% maintenance; liquidation is never blocked | `Liquidation.partial_helps_iff` (before rounding), `Liquidation.always_liquidatable` |
| A full close of a solvent position leaves less than 5% of its value unpaid | `Liquidation.full_gap_le` |
| A thinner settlement curve pays no more | `Shape.Valid.deeper_pays_quote`, `Shape.Valid.deeper_pays_base`, `Native.reference_deeper`, at one price |
| Every accepted quote leaves at least half the input, rounded up, for the curve | `Fees.components_le` |
| At most five segments and four crossings | `Directed.loop_walk`, `Directed.loop_fuel` |
| A price average keeps its half-life at every price, and frequent refreshes can't hold it short of a steady observation | `Risk.priceEma_value`, `Risk.priceEma_moves` |
| A first deposit seeds a price within 10 bps of the bootstrap price, or within 1% of the oracle price | `Deposit.Launch.start_price` |
| A guided deposit costing 100 quote atoms or more always passes | `Deposit.Launch.oracle_accepts`, for the cost before it is rounded up |
| A bootstrapped first deposit must cost about 1,000 quote atoms | `Deposit.Launch.bootstrap_accepts`: from 1,002 atoms on, every one is accepted |
| A referral commission comes only from the protocol's part of the interest paid, and nothing is lost between payments | `Referral.pay_le`, `Referral.life_exact`, `Referral.closed_exact` |

## `programs/dusk/CONCENTRATION.md`

| Claim | Proof |
|---|---|
| Quotes are conservative integer formulas | `Dusk.cpmmOut_rounding`, `Dusk.cpmmIn_rounding` |
| The ends of a one-basis-point band stay apart at every price | `Native.Parameters.bounds_apart` |
| The root found from scaled-down coefficients is confirmed on the exact polynomial | `Quadratic.rootFloor_sound`, `Quadratic.rootFloor_complete` |
| The first reference amount adds nothing; each full or partial one after it adds the increment, up to the maximum | `Launch.sized_first`, `Launch.sized_next` |
| The launch fee decays to the normal base fee | `Launch.Schedule.fee_start`, `Launch.Schedule.fee_antitone`, `Launch.Schedule.fee_end` |
| One center decision per slot, taken by the slot's first operation | `Center.State.advance_once`, `Center.State.advance_decided` |
| The spendable protected profit is always zero | `Center.State.advance_spent`, `Center.Budget.spent_iff` |
| Total fees can't exceed half the input, and a one-atom trade pays none | `Fees.components_le` |
| Each hLP ends with a debt that matches its claim | `Settlement.within_le`, `Settlement.within_ge`, `Settlement.Input.settle_claim_le`: the debt is the largest whole debt within the claim, at most one debt step below it; `Settlement.Input.settle_debt_le`: a vault short of its claim owes less than the claim of the shares its equity alone is worth (the redesigned settlement; see `CLAIMS-hlp.md`) |
| The recovery discount rises linearly to 500 bps | `Recovery.discount_ramp`, `Recovery.discount_le` |
| Only the vault's own equity pays the bonus | `Recovery.bonus_le` |

## `docs/LP_INTEREST_ACCOUNTING.md`

| Claim | Proof |
|---|---|
| `C + D + I + Δ = P + Q + Pu` | `Interest.Side.identity` |
| Accrual, repayment, netting and claims leave LP principal unchanged | `Interest.Side.creditPublic_curve`, `Interest.Side.settlePublic_paid`, `Interest.Side.net_curve`, `Interest.Side.claim_curve` |
| A write-off lowers LP principal by the loss less the protocol's part of it | `Interest.Side.settlePublic_curve` |
| Splits stay within one atom of their exact share | `Interest.split_exact`, `Interest.protocolStep_exact`, `Growth.distribute_exact` |
| Netting never cancels more funding than the credit | `Interest.net_within` |
| For a partial settlement, the protocol writes off the least amount at or above its proportional floor that keeps its residual claim covered. The adjustment is at most one atom. | `Interest.partial_minimal`, `Interest.shares_spec` |
| Removing every outstanding atom drains the protocol's bucket exactly | `Interest.shares_spec`, `Interest.shares_drain` |
| Held interest lowers the unrecovered debt by exactly its value and never creates a surplus | `Terminal.plan_le`, `Terminal.plan_value`, `Terminal.surplus_unheld` |
| Junior pays before senior | `Junior.creditLoss_senior` |
| A loss larger than all LP principal leaves it at zero, and the rest is recorded | `Interest.Side.recordDeficit_curve` |
| Accrual takes only the time that fits and leaves the rest pending | `Accrual.step_total` |

## Liquidation and losses

| Document | Claim | Proof |
|---|---|---|
| `docs/LIQUIDATION_CLOSE_FACTOR.md` | A partial burns at most half the shares, rounded down, and never all | `Liquidation.closeFactor_eq` |
| | Partials help above 4.15, 4.78, 5.41 and 6.02% equity | `Liquidation.partial_helps_iff`; the table by hand |
| | At every equity the half partial helps or the full close is open | `Liquidation.always_liquidatable` |
| `docs/CREDIT_LOSS_WATERFALL.md` | Splitting a junior exit never lowers its total fee | `Junior.exitFee_total` covers every split. `Junior.exitFee_lt` shows that at least two receipts are needed to leave a positive balance |
| | Junior absorbs a loss before senior does | `Junior.creditLoss_senior`, `Shares.Capital.absorb_sequence` |
| | Holders of an archived generation get its fair value | `Junior.archive_fair` |

## Leverage and lending

| Document | Claim | Proof |
|---|---|---|
| `docs/STORED_LEVERAGE_MARGINS.md` | Larger positions need a higher margin, between the lowest and the highest rate | `Margin.Terms.maintenance_mono`, `Margin.Terms.maintenance_bounds` |
| | Three openings retain what one would: $2,500 + $3,000 + $3,000 = $8,500 | `Margin.potential_split`, at one depth |
| | A proportional close rounds the retained obligation up | `Margin.reduce_equity` |
| | An LP addition adds nothing until the admission depth admits it | `Leverage.admittedCash_deposit` |
| | The side depth is the smaller of collateral cash and converted debt cash | `Leverage.referenceDepth_le` |
| | Less depth never raises the exit value | `Leverage.atDepth_le`, for a quote whose average price falls with size |
| `docs/LEVERAGE_POSITION_ACTIONS.md` | Share rounding can't increase the leverage that stays open | `Leverage.closeSlice_fair` |
| | A full repayment can differ from the displayed debt by one atom | `Debt.position_reduction_near` |
| `docs/BORROW_RATE_CONTROLLER.md` | The table of rate responses | `Rate.accrue_direction` |
| | The rate doubles or halves over the half-life | `Rate.path_near`, `Rate.path_year` |

## Limits, fees, orders and time

| Document | Claim | Proof |
|---|---|---|
| `docs/OUTFLOW_BREAKER.md` | The total over an interval is at most the largest burst plus the largest daily rate times elapsed days | `Outflow.policy_window` given bounded releases and final usage. `Outflow.window_le` treats a fixed period |
| | An absolute cap preserves the smaller of 5% of the floor and the effective share as burst capacity | `Outflow.cap_operator`, `Outflow.share_bounds`, `Outflow.emergency_burst` |
| | Elapsed-time advance within one slot leaves the meter unchanged | `Outflow.Meter.configured_same`, `Outflow.nextFloor_rise` |
| | 87% of a rise in 7 days; exits of 50% and 90% take 7 and 22 days | By hand |
| `docs/ELAPSED_TIME.md` | Repeated operations in one slot add no economic age | `Observed.weight_same`, `Observed.Side.refresh_same_slot`, `Observed.Depths.refresh_same_slot` |
| `docs/mutable-transfer-fees.md` | The exact fee, with its rounding and its maximum | `Fee.take_eq`, `Fee.net_eq` |
| | Gross-ups deliver exactly the credit asked for | `Fee.net_gross` |
| | A fee rate without its cap is a conservative haircut | `Fee.net_ge` |
| `docs/protection-orders.md` | The keeper gets the debit back plus the reward | `Orders.spend_keeper` |
| | A payment within `ceil(index) + 1` atoms of the allowance counts as all of it | `Orders.slack_covers`, up to the transfer fee stated there |
| | The service fee can't strand an otherwise valid exit | `Orders.exit_isSome` |
| | A transfer-fee increase comes out of the margin, never out of the executor's bounty | `Orders.Entry.forward_spec` |
| | A funded entry pays margin, bounty and fee, and refunds the rest | `Orders.Entry.funded`, while the transfer fee is unchanged |
| | The fee is rounded up, and zero value has zero fee | `Orders.part_bounds`, `Orders.part_eq_zero` |
| `docs/MARKET_OPERATOR.md` | A ramp step that would leave too thin a tail is capped, and valid steps are unchanged | `Native.candidate_some`, `Native.candidate_between` |
| | The ramp ends at exactly the announced shape | `Native.steps_end` |
| `docs/OP_GAMM_PLAN.md` | Ratio uncertainty is rounded outward | `Feed.estimates_cover`, `Feed.observe_covers` |

## Root `README.md`

| Claim | Proof |
|---|---|
| Aggregate fees never exceed 50% of the input | `Fees.components_le` |
| An auction purchase is never free and never lowers the product | `Revenue.sale_price_pos`, `Revenue.sale_product` |
| Fractional streaming carries across purchases | `Revenue.stream_exact` |
| Splitting a purchase never moves staking proceeds to the treasury | `Revenue.bpsShare_split` |
| Leverage trades keep `R_live = R_cash + D_cash_backed` plus the hLP part, but for a write-off | `Leverage.run_kept` |
| Deposits mint srLP only for matching reserves | `Deposit.Pool.add_covers` |

## Comments in the source

Paths are under `programs/dusk/src`.

| Where | Claim | Proof |
|---|---|---|
| `math/arithmetic.rs` | `amount * 2^64 + prior = delta * supply + remainder` exactly | `Growth.distribute_exact` |
| `math/risk.rs` | While the average differs from the observation it moves by at least one billionth | `Risk.priceEma_moves` |
| `math/op_gamm/interval.rs` | Intervals are rounded outward | `Interval.ln_has`, `Interval.exp_has`, `Interval.sqrt_has`, and one theorem per operation |
| `state/borrow_position.rs` | Rounding the liquidation fee up makes splitting cost at least as much as one fill | `Liquidation.fee_split` |
| | A withdrawal is judged at no more crowding than the loan was issued at | `Lending.reissue_le` |
| `state/leverage_position.rs` | A close can't bill its incentive on margin that already left | `Leverage.heldBasis_chain` |
| `state/market.rs` | Splitting a loss into many events can't over-burn junior | `Shares.Capital.absorb_exact`, `Shares.Capital.absorb_sequence` |
| | How a fee stream is split across swaps can't move senior principal | `Compound.chain_exact`, `Compound.chain_near` |
| `transitions/amm/curve.rs` | The 512-bit product and both divisions are exact | `Dusk.mulU512_eq`, `Dusk.divFloorU512_eq` |
| | The coordinate scaled to the inventory is never above it | `Refill.within_spec` |
| `transitions/amm/mod.rs` | A deposit or withdrawal keeps the priced point positive and inside the inventory | `Refill.boundRest_spec`, `Refill.scaleRest_priced` |
| | A mark that moved without a trade can only lower the directional averages | `Observed.capStart_le` |
| `transitions/interest_ledger.rs` | A payment settled first leaves the next one at most its rounded-up share | `Interest.share_bound` |
| `transitions/lending/debt.rs` | Debt reductions add up exactly over any split | `Debt.reduction_split` |
| `transitions/flash_liquidation.rs` | The debit is the smallest whole collateral credit worth the discounted obligation, and at most one atom above it | `Liquidation.debit_minimal`, `Liquidation.debit_excess` |
| `transitions/leverage.rs` | An order fills only when its true price respects its limit | `Leverage.entryLimit_iff` |
| `transitions/liquidity/hlp/engine.rs` | Dust left in a restarted vault takes about one basis point at most | `Entry.restart_dust` |
| | Those who stay never owe more per receipt after an exit | `HlpDebt.exit_protects_remaining` |
| `transitions/outflow.rs` | The scaled cap check refuses exactly the levels above the published limit on every lane | `Outflow.over_iff` covers arbitrary lane shares. `Outflow.lane_bounds` proves the largest accepted level and `Outflow.room_iff` converts remaining room to whole atoms. |
| `transitions/revenue.rs` | Finite precision never permits a free purchase | `Revenue.sale_price_pos` |
