# Settlement and rounding review

The [live-holder and installed-reserve follow-up](FV_ENTRY_AND_INSTALL.md) supersedes the plan-only results and allocation questions in this snapshot.

Local work on 218e2c81 plus uncommitted changes, 2026-12-28. The code for the two retry rules is unchanged. They can delay closing. The decision to keep those checks does not choose a recipient for leftover value or set a new exit fee.

## Where the three units came from

A token's smallest transferable amount is called an atom. The internal books can keep finer precision. In one synthetic rebuild, the books track thousandths of one atom. These values describe one side of one vault. The example is in seed 2, terminal.txt, line 36,917, with a [regression test](../formal/test_closeout.py).

| Step | Value in atoms |
| --- | ---: |
| Starting equity | 94.781 |
| Value allocated to 23 whole srLP shares, net of the associated debt | 90.834 |
| Difference | 3.947 |
| Whole units available for the receipt allocation | 3 |
| Fraction remaining in the pool from the first rounding | 0.947 |

For the detailed calculation, the shares use 182.098 of gross value and their associated debt is valued at 91.264. Subtraction gives 90.834. This quantity uses the model's rounded valuations.

If all 100 receipts were live, holders would get credit for all three whole units. In this record only 50 of the original 100 still existed. Dusk computed half of three, then rounded 1.5 down to 1. The pool retained 2 whole units in addition to the first 0.947. The 2 consist of 1.5 attributable to the burned receipts and 0.5 from rounding the live allocation. These are ledger credits, not necessarily a transfer on this instruction.

No fixed charge of three exists. The [proof](../formal/lean/Dusk/Accounting/Forfeit.lean) separates the two sources of retained value. For a fixed live ownership ratio it also bounds how much two rounded payments can differ from rounding their sum once. Assigning the whole remainder to protocol revenue would preserve today's immediate live credit. It would also give the protocol that fractional rounding benefit. Sending all three to the protocol would remove the live credit. The replay describes the current pool allocation and makes no decision to change it.

## When an exit actually rebuilds

* [hLP withdrawal](../programs/dusk/src/instructions/liquidity/hlp/withdraw_single_sided.rs). A holder redeems a single-sided vault receipt. The withdrawal can first settle accrued funding for the active vaults if the vault accounts are supplied, the curve is live and the withdrawal is not a terminal burn. At least one active vault's indexed debt must exceed its recorded principal. A [delegated hLP order](../programs/leverage_delegate/src/instructions/hlp/common.rs) calls the same withdrawal. Skipping that preliminary rebuild does not guarantee a successful withdrawal.
* [srLP withdrawal](../programs/dusk/src/instructions/liquidity/srlp/remove_liquidity.rs). A holder redeems ordinary pool shares. When there is a usable ordinary book, a hedge imbalance beyond the tolerance triggers a rebuild with the required accounts. Missing accounts can cause a refusal. A check also runs after the move. Funding alone does not trigger this path.
* The example above is an in-place rebuild, not a claim that a specific withdrawal charged 0.947. Consider a separate example where withdrawing a tiny position causes a rebuild that leaves a fraction of an atom in the pool. Today the vault absorbs that cost. Charging the withdrawing holder one whole atom instead would be material for a five-atom payout. No new fee was added. A full leveraged close and a liquidation are separate actions.

## What the replay measures

[Independent rational replay](../formal/settlement_counts.py) reconstructs 11,616 trade plans, 30,843 in-place plans and 501 rescue plans. Both vaults' issued shares, indexed debt shares, whole debt, live leftover credit and the planned reserve on each side matched. The rescue calculation starts at a second observed snapshot and takes the agreed quote amounts as inputs. The first flash price, fee settings and full account execution are not established by this replay.

In the unfunded branch, 12 vaults above half the equity switched to the all-leftover result and 1,915 at or below half used the invested branch. The model checks equality at the boundary. In 410 positive-equity observations some receipts had been forfeited. Of those, 204 retained whole atoms and 108 retained more than one. The ownership split is separate from the sub-atom operation.

### Open comparison of debt with the claim

The allowance is one indexed debt-share step plus the rounded-up claim of one srLP share, with saturation. Among 43,875 positive-equity active vault observations, **24 planned debts** exceeded the final planned claim by more than that allowance. In the reverse direction **3,694 planned claims** exceeded debt by more than the allowance. The reverse direction is not a debt shortfall. These are observations from generated plans. They are not counts of affected accounts, losses or transactions on a live network.

* Nineteen debt-side observations came from the in-place plan recorder. Five came from trade records that finalized and checked the installed share and debt-share counts. The files do not independently capture every final live reserve for this comparison.
* In five of the 24, the earlier ordinary ownership basis was within the same allowance and the final pro-rata calculation was outside it. All 3,694 in the other direction became large only on the final basis. An arithmetic bound at one basis does not alone establish the same bound at another.
* The replay refutes an unconditional bound over these **planned** outputs. Actual installed reserves, the independent first rescue quote and any realized effect remain unverified. Passing the evidence check means the recorded differences were reproduced. It cannot clear this question.

## Disposition of the 21 prior entries

The [previous review](FV_GAP_REVIEW.md) started with 30 items and left 21. This pass addresses three specific omissions. Eighteen remain listed in [the register](../formal/coverage.toml). A closed measurement gap does not establish a whole-instruction theorem.

| Omission addressed | Evidence and limit |
| --- | --- |
| `scale_hlp_pricing_point` | [Share replay](../programs/dusk/src/tests/transitions/share_replay.rs) reconstructs both counts and compares both clipped coordinates on 288 exits and 276 entries. Eight exit and 24 entry points clipped. |
| `settle_hlp_equity` | Both half-equity branches observed. The complementary share, forfeiture and pure rounding bound are proved separately. The recipient policy remains subject to review. |
| `pay_shares` | The [order tests](../tests/v2-final-smoke.test.ts) reconcile 362 per-mint splits to actual keeper and treasury balance changes in 181 successful classic SPL executions. The split uses pre-existing balances plus reported harvest credits. [Creation](../programs/leverage_delegate/src/instructions/fee/create.rs) requires fee-free mints. This exercise does not cover every possible token implementation. |

| Remaining entries | Limitation |
| --- | --- |
| `ratio`, `rounded_ratio`, `unsigned_div_rem` | [Caller proofs](../formal/lean/Dusk/Interval/Callers.lean) handle signed limits, positive and negative division, checked corners and partial continuations. Complete caller adoption, optimized multiplication paths and compiled-code equivalence remain open. |
| `consume_waterfall`, `prepare_concentrated_hlp_transition` | [Retry rules](../formal/lean/Dusk/Accounting/RetryRules.lean) give exact fixed-state conditions for positive inventory and surplus cash. Complete freeze, endpoint and reconstruction composition is open. |
| `deposit_single_sided`, `hlp_exact_nav` | The empty branch cannot credit positive NAV assuming conversions succeed. A preceding rebuild and an end-to-end bound on entry credit remain open. |
| `hlp_funding_on_basis`, `ordinary_book` | 306 books, 1,836 funding conversions and 501 rescue books checked. Fallback marks and every handler's actual basis need independent derivation. |
| `hlp_rounding_atoms`, `recognized_hlp_residual_exposure` | The plan differences above need installed-state comparisons. The residual rule also uses conversion, the coarser token unit and a NAV cap. |
| `hlp_flash_claims_nad`, `settled_close_target_amount` | Initial frozen-curve claims at the EMA and an independent no-book close remain open. |
| `settlement_rounding_atoms`, `trade_rounding` | 1,728 slot and rebuild combinations checked. Compensation measured at the end price remains open. |
| `preview_add_liquidity_with`, `remove_liquidity_with`, `srlp_exchange_rate_nad` | Six locked-supply resets, 564 share moves and 576 post-prefix rate checks. A prior preview can use a different book. Handler and net transfer composition remains open. |

These results concern local functional verification. They provide no independent security clearance or release approval.
