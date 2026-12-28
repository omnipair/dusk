# Review of the 30 rounding coverage entries

Historical snapshot. The [follow-up on the 21 entries](FV_RETRY_REVIEW.md) supersedes the counts and remaining work below.

This review applies to the **local overlay** on 218e2c81. [Coverage](../formal/coverage.toml) tracks a specific omitted comparison, branch or theorem per function. Closing an entry means the cited evidence now addresses that omission. It does not imply that the Rust function or its callers have a complete proof. The theorem audit is separate from emulator tests, recorded comparisons and the required [boundary checks](../programs/dusk/src/tests/transitions/rounding_boundaries.rs).

The original list contained 30 entries. Nine specific omissions are addressed, twelve have more evidence with remaining work and nine remain open. The 21 remaining gaps are printed by `python formal/coverage.py --gaps`. [FV-000.1 through FV-010](../formal/invariants.py) remain partial claims.

## Nine specific omissions addressed

| Function | New or reconciled evidence |
| --- | --- |
| `accrue_risk_rate` | [RateStop](../formal/lean/Dusk/Accounting/RateStop.lean) preserves the exponential interval, bound decision, final rate and integral for the stated domain. |
| `half_life_crossing_ms` | The proof includes the power-of-two break, the time cutoff and the saturating sentinel. The raw crossing can differ. |
| `apply_concentrated_curve_parameter_update` | [ShapeRecord](../formal/lean/Dusk/Accounting/ShapeRecord.lean) models both checked balances and the next neutral checkpoint. Four shape updates read both nonzero values. The combined floor difference is at most one unit before fallback. |
| `checkpoint_oracle_risk_depth` | 18 checkpoints compare both balances across loss, neutral and supply changes. The existing theorem handles fallback and saturation. |
| `kept_lp_fee` | The tests independently floor the protocol share and compare what remains. |
| `record_swap_fee_allocation` | 384 cases across the two fee functions check LP, auction, carry, treasury and custody movements. |
| `require_position_initial_leverage_health` | The previous gap described a superseded single transfer fee. The current 8,000 comparisons calculate separate fees and verify the joint sale inputs. Rust supplies the sale outputs. |
| `price_hlp_flash_recovery` | [FrozenBand](../formal/lean/Dusk/Accounting/FrozenBand.lean) checks both directions of the applicable band including overflow. The current 486 terminal comparisons already carry the rounding allowance. They do not derive the EMA point. |
| `hlp_residual_pending` | [ShareMove](../formal/lean/Dusk/Accounting/ShareMove.lean) gives the exact prefix predicate for two supplied legs. 288 states exercise both outcomes, including 84 with two active vaults. Account parsing remains separate. |

## Twelve entries with progress

| Function | What changed | Remaining work |
| --- | --- | --- |
| `ratio` | [Narrowing](../formal/lean/Dusk/Interval/Narrowing.lean) equates the one-division model to the two calls with both signed endpoint checks. | Propagate the signed limits through callers. |
| `rounded_ratio` | Signed rounding, checked increment, rejection before negation and the side of the real quotient. | Revisit callers still modeled without narrowing. |
| `unsigned_div_rem` | Checked-product branch, Q56 mask and shift, native and wide divisions. | Connect the model to compiled code. |
| `hlp_funding_on_basis` | 240 direct conversions and zero denominator checks. | Derive the basis from each entry and exit. |
| `hlp_rounding_atoms` | Saturation of the debt step and share allowance. | Check actual rebuild deviations and rescue inputs. |
| `preview_add_liquidity_with` | The minimum of both affordable quantities is the largest share count meeting both rounded-up costs. | Reset with 1,000 locked shares and full prefixed book construction. |
| `remove_liquidity_with` | At a fixed book the nested floors differ from entry cost by at most one atom per mint. | Preceding rebuild and actual transfer receipts. |
| `scale_hlp_pricing_point` | Positive ordinary balances and live endpoints allow the price-ray bounds for scaling and inventory clipping to be added. | Record both ownership counts and the clipped result. |
| `srlp_exchange_rate_nad` | 576 rate checks. At an unchanged book the preview cannot overstate the payout, and underquotes by at most ceil(shares / 10⁹) atoms. | A prefixed exit may rebuild first. |
| `deposit_single_sided` | Compare the observed increase in value with backing on 5,764 completed entries. | Bound the difference and prove availability after rebuild. |
| `hlp_exact_nav` | [EntryPrecision](../formal/lean/Dusk/Accounting/EntryPrecision.lean) bounds the valuation error at a fixed snapshot. | Include the empty-share fallback and derive the reconstruction. |
| `trade_rounding` | The approved burn check independently derives fee eligibility from the frame. | General slot eligibility and realized valuation after reconstruction. |

## Nine other open obligations

| Function | Outstanding obligation |
| --- | --- |
| `consume_waterfall` | Compose the waterfall, inventory feasibility, survival decision and final reconstruction. |
| `prepare_concentrated_hlp_transition` | Derive the executable endpoint and show completion. |
| `recognized_hlp_residual_exposure` | Derive the residual suppression premise from a settlement. |
| `settle_hlp_equity` | Verify short-vault and forfeited-receipt branches with applicable rounding limits. |
| `settled_close_target_amount` | Exercise no-book exits and independently derive the choice. |
| `hlp_flash_claims_nad` | Bind claims to the correct frozen EMA point. |
| `settlement_rounding_atoms` | Relate the computed payment to actual post-move equity. |
| `ordinary_book` | Derive the ownership basis and fallback mark from the instruction. |
| `pay_shares` | Verify recipient selection, token fees and actual net receipts. |

## What the entry valuation check measures

The exact comparison uses the same indexed whole-atom debt and the same observed market snapshot as the entry. A target-asset claim is rounded down, an opposite-asset claim is rounded down and then converted downward, and the obligation is converted upward. If the factor is the value of one opposite unit in target units, the error is strictly smaller than **3 + factor** in parts of one normalized target unit. The theorem also gives a sufficient condition for less than one target atom of error. This held on 5,729 of 5,764 entry pairs.

[The independent fraction calculation](../formal/observations.py) reproduced all 11,528 values. The error exceeded one target atom in 27 pre-entry and 20 post-entry values. The respective maxima were about 4.33 and 6.26 atoms. These are rounding differences against rational values of observed snapshots. The earlier 653 count measures only the opposite claim at whole-unit precision. Neither is a realized loss calculation.

The recorded increase in precise value was below the deposited backing in 4,783 entries and above it in 981. The mint formula uses the lesser of that increase and the backing. A general assumption of exact equality would therefore be wrong. This comparison does not establish how much value a holder receives after exit, the reason for each difference or whether every attempted entry can complete.

## Release interpretation

The two approved fee-rounding cases are diagnostics at equal gross input. The verified-charge and matched-net checks both remain required. Nine surplus-cash refusals and seven inventory or ordinary-book refusals have matching model and program decisions. The owner approved keeping both refusals on 2026-12-28. A matching refusal alone does not establish that users can always exit.

This is a local functional review. The current PR, the local overlay and a future release build must be distinguished. Independent security review and a rerun on the chosen immutable revision remain outstanding. No authorization for publication, signing, merging or deployment is included.
