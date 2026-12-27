# PR #45 closeout

> Core LP voting and elected management in this historical record have also
> been replaced by the [current operator model](MARKET_OPERATOR.md).

> Historical design/evidence: the standalone insurance fund and its coverage,
> draw, target, and donation rules were removed on 5 November 2026. Earlier
> results below retain their original assumptions and are not validation of
> the current policy. See the [current junior-first waterfall](CREDIT_LOSS_WATERFALL.md).

**2026-10-24 merge review:** source changes for all seven verified external-model
findings, including hLP full-value accounting and recovery, are integrated in
#45. The expanded hLP surface still requires final adversarial and economic
review; source coverage and passing CI alone do not establish merge readiness.
See [the current remediation ledger](audit/MODEL_REVIEW_CLOSEOUT.md) and the
[integrated review](audit/PR45_CURRENT_REVIEW.md). The dated
V12/EMA closeout below does not clear those later findings.

Updated: 2026-10-17 (risk acceptance); analysis: 2026-10-16. Runtime source: `5a9abcb342aa3b1afa284b3a9613c4fa0afdebb0`.
The 2026-10-16 closeout added a reproducible test and its CI check. This 2026-10-17
update records risk acceptance in documentation only; program/SDK runtime and
instruction/account interfaces are unchanged.

## Current conclusion

**Implementation closeout is documented; an unqualified security/economic signoff
is not established.** #287652 is closed: the original live-price/depth dependency
is remediated and the user explicitly accepted the remaining inventory/arbitrage
risk on 2026-10-17. This updates disposition without changing runtime policy.
#287160 has the agreed fee-notice mitigation and keeper implementation; issuer
risk and timely successful keeper execution remain assumptions.

The [35-finding ledger](audit/V12_FINDINGS.md) has 31 remediated root causes,
2 superseded auction findings, #287160 mitigated with retained issuer/keeper risk,
and #287652 closed after remediation with accepted residual economic risk. The export's
other 134 Invalid labels were not independently re-audited one by one.

## Agreed implementation coverage

Later decisions supersede earlier proposals in the conversation.

| Area | Current status and evidence |
| --- | --- |
| Margin model | Stored liquidity-scaled 7/12/17% marginal MM bands; +3-point IM buffer; wallet-independent incremental crowding. About 6x at 30% stored depth before costs/current crowding. No old 2% unwind cap or 50%-TVL hard cap. [Formulas](STORED_LEVERAGE_MARGINS.md). |
| Predictable entry terms | Stored bands/requirements do not passively change with unrelated activity; new risk rechecks them. Price, interest and the position's own size still affect health. |
| Position actions | Debt-asset opening/add-to funding; increase size, decrease size, repay debt as increase margin, proportional remove-from-position; lower leverage/1x; no standalone margin withdrawal. SDK sizing, builders and previews exist. UI zaps remain separate work. |
| Borrowing/leverage liquidation | Symmetric linear EMA eligibility; atomic begin/payment/settle; owner account safety; position locks and fresh shared accounting. Arbitrary external route or buyer funds; internal Dusk payment adapter. [Contract](FLASH_LIQUIDATION_CONTRACT.md). |
| Partial/full permission | Superseded 2026-12-08 by the [close factor](LIQUIDATION_CLOSE_FACTOR.md): partials take at most half at the ramp discount and must improve health; full close at EMA insolvency or when the half cannot improve health. No minimum remaining debt or launch-time dust setting. Emergency settlement writes off EMA-insolvent positions only, whole (Nemesis R2-LEV-01, 2026-12-09). |
| Incentives | Ordinary ceiling 0.5%→5% over 2 minutes; health can accelerate it. Emergency write-off reward 1% (it opens only at insolvency). No mandatory time unlock or fixed insurance cleanup bonus. |
| Fees/insurance/losses | 1% solvent charge on net debt repaid: 0.2% protocol and 0.8% insurance/LP, with target taper. Principal-first recovery; 75% principal-loss coverage bounded by a 50%-per-nominal-day fund budget; unpaid interest canceled; uncovered principal socialized. hLP target allowance retained. |
| Internal emergency settlement | EMA price and the depth EMA capped at live depth (Nemesis LEND-01, 2026-12-09) with configured concentration/full fees; real collateral and hLP accounting; cash-funded payouts. Depth withdrawal alone does not change healthy EMA eligibility. [Current economic evidence](calibration/EMA_SETTLEMENT_CLOSEOUT.md). |
| LP governance delegation | Reusable market balance, one delegate, creation/support rights, partial support withdrawal before queue for direct/delegated support, owner principal/yield control and revocation. Queued support remains locked. Governance Nemesis review and CI correction completed. |
| Original admission/identity remedies | Freeze authorities and external asset hooks rejected; mutable fees supported; owner-scoped multiple position IDs; canonical atomic LP metadata with ALT launch helpers; owner-owned delegated residuals. [Ledger](audit/V12_FINDINGS.md). |
| SDK / ABI / events | Margin, action, governance, flash/emergency, hLP recovery, interest-funding and transfer-fee helpers; regenerated IDLs/types; accounting events documented. Any further interface change requires fresh builds and generated SDK interfaces. |

## Companion delivery

| PR | Candidate | Verified status | Remaining boundary |
| --- | --- | --- | --- |
| [Dusk keepers #2](https://github.com/omnipair/dusk-keepers/pull/2) | `8c0af597` | Borrowing/leverage flash and emergency migration; captured Dusk source `1bce17ba` | Draft and not deployed. hLP flash/terminal automation is not in this keeper profile. Captured artifacts must be refreshed for the eventual merged program and authorized rollout. |
| [Web documentation #97](https://github.com/omnipair/dusk-webapp/pull/97) | `25b986ed` | Pending-#45 docs updated; lint/build/test/visual checks green | Docs adoption is not implementation of all UI flows or indexer/VOB rollout. No production deployment requested here. |

Keeper #2 reports 124 Node tests and 39 Rust unit tests at `8c0af597`, plus
four native RPC-loop cases. Its earlier head passed PostgreSQL 16 recovery
testing; that separate database gate has not been rerun on this pin. It
persists signed bytes before send, requires matching finalized receipts and
handles incomplete history conservatively. These tests do not prove universal
route availability or production uptime; this closeout does not rerun the
companion repositories.

## Fresh scoped Nemesis review

The closeout reran the full Feynman and State pipelines **within the EMA emergency
change and its shared settlement dependencies**, followed by targeted Feynman
re-interrogation of inventory/hLP/recenter/resource coupling. No new verified
code defect survived that review. This is not a fresh exhaustive review of every
line in #45, nor independent external certification.

Reviewed paths: EMA curve construction; fee reference selection; emergency quote,
partial sizing and full-close proof; preparation binding and one-use application;
fixed/isolated debt removal; principal/insurance/write-off accounting; hLP yield
ownership and reconstruction; actual reserve checkpoint/risk observation; token
credit/payout/custody validation; SDK preview/build reference fields.

The suspected virtual-reserve overwrite, duplicate insurance use, fee ownership
shift, repayment manipulation with unchanged reference inputs, and loss counted
as recenter profit were checked against their complete called paths and tests.
The surviving economic concern is documented under #287652, closed after the
2026-10-17 risk acceptance; the scoped review's evidence is unchanged. The [tracked review report](audit/EMA_NEMESIS_CLOSEOUT.md) includes the dependency
map, rejected hypotheses and convergence result. Local logs remain in
`.audit/findings/pr45-closeout-20261016/`.

## Nemesis round 2 on #120 (2026-12-09)

A second blind Nemesis audit of the consolidated branch at `56e9db6e` found no
Critical or High finding. Resolved:

| ID | Severity | Resolution |
| --- | --- | --- |
| R2-LEND-01 | Medium | Health contributions record their value at the symmetric EMA, so a third-party write at a same-slot pushed price cannot depress a record. |
| R2-LEND-02 | Low | The read-time contribution cap uses the same symmetric EMA, so a same-slot push cannot raise the counted collateral new borrowers' terms are priced on. (The withdrawal floor and the borrow floor it also protected were removed; N5-LEND-01 and 2026-12-11.) |
| R2-LEND-03 | Low | Capacity previews in a wiped market quote no new credit and no withdrawal for a position that owes either asset, as execution enforces. |
| R2-LEND-04 | Low | The hLP deposit-capacity preview reports `NoFundingCapacity` while market health is under the floor. Superseded: the market health floor was removed (2026-12-11). |
| R2-LEND-05 | Info | Documented: preview and event health amounts exclude the transfer-fee haircut admission applies. |
| R2-AMM-03 | Info | Documented: against a leader holding consecutive slots, the AMM-02 rule relies on dynamic fees. |
| R2-AMM-04 | Info | With a mutable-fee mint, only instructions that bind the live mint fees attempt a ramp step; others skip without spending the slot. Superseded: ramp steps no longer check market health, so no mint fees are bound (2026-12-11). |
| R2-AMM-05 | Info | A decided slot no longer clears an older pending controller target. |
| R2-REV-03 | Info | REV-04 text corrected: the interest setting is an additive borrow-rate markup, not a cut to junior interest. |
| R2-REV-04 | Info | At a zero staking share, settlement accepts any accepted-mint account as the staking payment account. |
| R2-REV-05 | Info | Misleading vault-share bound comment corrected; no behaviour change. |
| R2-LEV-01 | Medium | Decided with the user: emergency settlement writes off EMA-insolvent positions only, whole, and junior absorbs first only the shortfall at the EMA price; the impact part is shared pro rata ([decision](LIQUIDATION_DECISIONS.md#2026-12-09-emergency-settlement-writes-off-insolvent-positions-only)). |
| R2-LEV-03 | Low | Closed by R2-LEV-01: emergency settlement has no partials, so same-slot partials cannot reset the reference impact. |
| R2-AMM-01 | Low | Accepted with the user and documented (CONCENTRATION.md): after the last LP exits, the first swap can take the bucket; no holder loses it. |
| R2-AMM-02 | Low | Accepted with the user and documented: a one-sided bucket release lets arbitrage take 0.1–4.4% of it. Superseded 2026-12-27 by PI-01: a release keeps the price. |
| R2-REV-02 | Low | Accepted with the user and documented (CREDIT_LOSS_WATERFALL.md): a quiet-market block can let an exit window lapse; the holder can request again. |
| R2-REV-06 | Info | Accepted with the user and documented: the operator-change margin does not grow during a junior block (REV-04 trust). |
| R2-REV-01 | Low | Design assumption, documented in AGENTS.md and CREDIT_LOSS_WATERFALL.md: junior is first-loss only until its exit notice ends, so a holder with an open window can convert before a pending write-off. |
| R2-LEV-02 | Low | Trade-off for fast liquidation, documented in AGENTS.md and LIQUIDATION_CLOSE_FACTOR.md: below about 3% equity the keeper discount exceeds equity and junior pays the gap, at most 4.5% of the position. |

Every round-2 finding is now fixed or accepted with the user.

## Nemesis round 3 on #120 (2026-12-09)

A third blind Nemesis audit of the consolidated branch at `a8afc538` found
one High and one Medium. Resolved:

| ID | Severity | Resolution |
| --- | --- | --- |
| R3-AMM-01 | High | When the hLP split cannot place a retained recenter bucket (ordinary srLP too thin to carry the vaults' pro-rata share), the controller values the move without the bucket instead of reverting every operation. |
| R3-LEV-01 | Medium | The emergency junior cap is net of the protocol's written-off interest share, which the protocol absorbs itself. |
| R3-LEND-01 | Low | The withdrawal floor test sizes its shadow curve at the depth EMA, so an srLP exit in the same transaction cannot switch the rule off. Superseded: the withdrawal floor rule was removed (N5-LEND-01). |
| R3-REV-02 | Low | `ConvertExit` without a usable oracle report judges the block at the committed marks instead of reverting. |
| R3-LEV-02 | Low | Decided with the user: the leverage reference takes principal repaid within the slot off each side's cash (in-slot borrows are added to the slot's starting principal, so they cannot cancel a repayment), so a repay, open and re-borrow in one transaction cannot raise it. Deposits stay with depth admission. |
| R3-REV-01 | Low | Decided with the user: credit losses and the funded pool they are absorbed from are valued at the symmetric risk EMA, not the lagging center EMA. |
| R3-AMM-02 | Low | Accepted with the user and documented: in hLP-dominated pools, unpaid funding above cash pauses swaps and full hLP exits until liquidity is added or the vault is frozen; no funds are lost. |
| R3-LEND-02 | Low | Decided with the user: `borrow` records the crowding its CF was issued at; a withdrawal re-issues the CF at no more than that crowding and never above the stored CF, so later debt and LP exits can lower a withdrawal's CF only by raising crowding back toward the recorded level (NM-001); the collateral is still valued at the admission depth (R4-LEND-02). |
| R3-LEV-03 | Info | The R2-LEV-02 bound is corrected to below 5%. |
| R3-LEND-03 | Info | The hLP deposit-capacity preview judges health after the mints' transfer-fee haircuts. Superseded: the market health floor was removed (2026-12-11). |
| R3-LEND-04 | Info | Effective external debt beyond the pessimistic tail curve quotes no capacity instead of a curve error. |
| R3-LEND-05 | Info | The new-position borrow preview reports the share-rounded debt the borrow records. |
| R3-REV-04 | Info | Stale referral, protocol-share and backstop-constant docs corrected. |

R3-REV-03, R3-AMM-03, R3-AMM-04 and R3-AMM-05 are accepted with the user and
documented (README fee and hLP sections, CONCENTRATION.md). Every round-3
finding is now fixed or accepted with the user.

## Nemesis round 4 on #120 (2026-12-10)

A fourth blind Nemesis audit of the consolidated branch at `d03fa086` found
two Mediums and no High. Resolved:

| ID | Severity | Resolution |
| --- | --- | --- |
| R4-LEV-01 | Medium | Accepted with the user and documented: the native hLP terminal close books its whole socialized loss junior first, without the emergency write-off's EMA cap. A cap was tried and reverted (see below). |
| R4-REV-01 | Low | Not reachable: only a loss beyond LP capital records an interest deficit, and the capped caller, the emergency write-off, reverts before its loss gets there (P148-LOSS-06). A reorder was tried and reverted (see below). |
| R4-LEV-03 | Low | Accepted with the user and documented: a repayment from a position's own sale counts as repaid within the slot, which lowers a later same-slot opening's reference (conservative). An exemption was tried and reverted (see below). |
| R4-LEND-01 | Low | The cached existing-position capacity projection reports no capacity where the shadow curve cannot supply the external debt, as execution does. |
| R4-LEV-04 | Low | A protection payment requested at exactly `max_payment_per_execution` spends the cap when its debit is within `ceil(borrow index) + 1` atoms of it. |
| R4-LEND-02 | Info | Docs corrected: an LP exit lowers the admission depth the remaining collateral is valued at, so it can lower or stop what a withdrawal may take. |
| R4-LEND-03 | Info | The borrow capacity preview reports none before the market's start time. |
| R4-REV-02 | Info | The credit-loss doc states that the risk EMA's half-life is also operator-set. |
| R4-REV-03 | Info | MARKET_OPERATOR.md's policy table gives the operator's share as 0–100% of base interest, as the code allows. |
| R4-LEV-05 | Info | protection-orders.md states that the entry-order protocol fee is required in full. |
| R4-LEV-02 | Low | Accepted with the user and documented: a swap round trip around an opening raises its stored reference; the opener pays the two swap fees, and lenders carry the thinner buffer as for DUSK-117. |

R4-AMM-01 (Medium; hLP deposits wrapped around a swap took most of the LP fee,
accepted earlier as DUSK-078) is fixed without a fee or a block, in its own PR:
each hLP vault settles swap fees once per slot. Within a slot its srLP earns
only for the lowest receipt supply it had in the slot, and the fees reach its
holders at its first activity in a later slot. A same-slot round trip earns
none of the slot's swap fees. The audit of that PR found that an entry after a
swap, held into the next slot, shared the waiting fee (R150-01), so an entry
now also pays for its receipts' share of fees still waiting and gets it back
at the payout. The accepted residuals, including an entry ahead of a swap
held into the next slot, are in programs/dusk/README.md, "Swap-fee
eligibility".

### Nemesis skill run on the R150-01 entry pricing (2026-12-12)

The full `nemesis-auditor` skill on the entry pricing (`721a8f9a`) found it
exact to 2 to 4 atoms, rounded against the entrant, when no receipts were
burned directly. The payment returns through later exits, swaps, harvests,
transfers, retirement, the last-exit drain and the terminal waterfall. Every
hLP mint goes through `deposit_single_sided`, and only the dust restart skips
the payment. The webapp's quote simulates the deposit itself. Two Lows and two Infos, all accepted and
documented in programs/dusk/README.md, "Swap-fee eligibility":

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| R150FIX-01 | Low | The entry's payment joins the vault's value, which directly burned receipts share without earning fees, so their part goes to the protocol at cohort close. The entrant overpays by up to about the waiting fee times the ratio of burned to live receipts (live 50,000 and burned 50,000: 34 atoms; live 10 and burned 99,990: a quarter of a 1,000,000 deposit). | Accepted: no caller profits, and it is large only when burned receipts far outnumber live ones. |
| R150FIX-02 | Low | A same-slot round trip entering ahead of a swap pays nothing and takes part of a later same-slot entry's payment when it exits (11 of a 37-atom fee in the PoC). | Accepted: bounded by the vault's fee for that slot, and needs ordering ahead of the swap. |
| R150FIX-I1 | Info | While fees wait in a vault with very few live and many burned receipts, a small entry can round to zero receipts and revert. | Documented; it succeeds after the next payout. |
| R150FIX-I2 | Info | The dust restart prices as a first deposit and pays nothing for the dust cohort's waiting fee. | Documented; at most that cohort's fee from one slot. |

### Nemesis skill run on leverage entry impact (2026-12-13)

A proposed docs note (#152) would have accepted that an opening never sells its collateral at the EMA price with impact. The full `nemesis-auditor` skill showed the loss can reach LPs, so the note was replaced by a fix:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| P152-01 | Medium | Where the pool is the collateral's main market, an opening could carry more debt than its collateral sells for on the EMA reference curve. It could not be liquidated before insolvency at the EMA price, and the write-off left the impact part to LPs: 87,636 on a $1M-per-side pool, and a holder selling a bag into the raised price gained 79,683. | Fixed: open and increase require the collateral's EMA-curve sale, after the side's other leverage collateral, to exceed the debt. |
| P152-02 | Low | LP share prices carry such debt at face value while it waits. | No longer created at entry; later depth loss is accepted and documented in programs/dusk/README.md, "Isolated Leverage". |
| P152-03 | Info | A per-position check is bypassed by splitting into several positions. | The fix sells the side's other leverage collateral first, so splits add up to one position. |

A Nemesis skill run on the fix found:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| P153 NM-001 | Low | A wallet-only add at 1x to a fully repaid position reverted: its collateral is not in the side's exposure. | Fixed: a debt-free position skips the sale check. |
| P153 NM-002 | Medium | The sale was priced at the settlement depth (a one-minute EMA). Liquidity deposited ten minutes earlier and withdrawn after opening underwrote the debt: shortfall 137,542 on the audit's pool. | Fixed: the sale is priced at the admission depth, as the closeout check is. |
| P153 NM-003 | Low | A near-unlevered position's collateral counts in full as the side's other collateral, lowering later entrants' leverage. | Accepted and documented in programs/dusk/README.md, "Isolated Leverage". |

A second Nemesis skill run on the fix commit confirmed NM-001 and NM-002 closed
(all twelve of the earlier attack openings are refused) and found:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| P153 NM-004 | Medium | The NM-002 attack, sized to what the admission depth had admitted, still paid: a deposit held 10 minutes to 4 hours and withdrawn in the opening transaction left 16k to 348k of debt above the sale on a $1M-per-side pool, because the admission depth recovered with a one-hour half-life. | Fixed with the user: the admission depth's recovery floor is six hours (`ADMISSION_DEPTH_MIN_RECOVERY_HALF_LIFE_MS`) for every admission reader (lending, the closeout check and this sale). An hour's hold now counts about 11% (was 50%). The rest is accepted and documented in programs/dusk/README.md, "Isolated Leverage". New LP depth now takes longer to back new debt. |
| P153 NM-005 | Low | A dust position whose collateral no longer sells for an atom made the side's other-collateral sale fail, blocking every opening and increase on that side until someone liquidated it. | Fixed: a zero-output sale of the side's other collateral counts as zero; the position's own sale stays strict. |
| P153 I-1 to I-3 | Info | Scaled-sale rounding, out-of-range inputs and the launch-window fee. | Cleared: within one atom, refused without panics, and only stricter. |

### Audit of the round-4 fixes (#148)

A Nemesis audit of the round-4 fix branch found that three of the fixes
opened new findings, so they were reverted and their findings documented
instead:

| ID | Severity | What the fix caused | Outcome |
| --- | --- | --- | --- |
| P148-LOSS-01 | Regression | The R4-REV-01 reorder moved loss from senior to junior on the native hLP close (senior +202,161 on a 900k vault). | R4-REV-01 reverted. |
| P148-LEV-01 | Regression | The R4-LEV-03 exemption let a zero-borrow increase and a decrease pass outside cash off as an own sale (reference +15% at about 0.6% cost). | R4-LEV-03 reverted. |
| P148-LOSS-02, 03, 05 | Low, Info | Edge gaps in the R4-LEV-01 cap: the forfeited protocol share, stored against refreshed EMA, held-interest sizing. | R4-LEV-01 reverted. |
| P148-LOSS-04 | Low | The R4-LEV-01 cap and the emergency cap value quote claims at the quote EMA, which is not the base EMA's reciprocal. | The native cap is reverted; the emergency cap's split is documented in LIQUIDATION_DECISIONS.md. |
| P148-LEV-03 | Info | The R4-LEV-04 slack is not grossed up for the payment mint's transfer fee, so a high fee at a high borrow index falls outside it. | Documented in protection-orders.md; liveness only. |

P148-LEV-02 (a README line about write-offs) is true again after the
R4-LEV-03 revert. P148-LOSS-06 (Info, pre-existing) is accepted with the
user and documented: an emergency write-off whose debt plus caller reward
reaches the debt side's whole curve reserve reverts, leaving the flash full
close.

### Nemesis skill run on #148 (2026-12-10)

The full `nemesis-auditor` skill, run on the branch at `a7d8d4dd`, found no
code finding: R4-LEND-01, R4-LEND-03 and R4-LEV-04 hold, and it skipped every
trade-off this file and AGENTS.md record as accepted. It found four doc claims
that overstated the code, all corrected:

| ID | Severity | Correction |
| --- | --- | --- |
| NM-001 | Low | Other borrowers' debt and LP exits can lower a withdrawal's re-issued CF by raising crowding back toward the recorded level; they never change a stored CF without a withdrawal. |
| NM-002 | Low | The emergency cap's EMA gap is on base debt (quote collateral), not quote debt, and moved 100,000 at a 12.5% gap in the audit's example; the credit-loss doc no longer calls the valuation consistent for both sides. |
| NM-003 | Low | A swap round trip within a slot costs the two swap fees only; the swap back recovers the price impact. |
| NM-004 | Info | The protection slack is `ceil(borrow index) + 1` atoms, and the transfer fee that falls outside it depends on the borrow index (none up to 50% at index 2 or below; 41% at 2.5, 29% at 5). |

## Nemesis skill run on #120 (2026-12-10)

Four auditors ran the full `nemesis-auditor` skill on the consolidated branch at
`b0a064c3`, one per area. They found one High and seven Lows, and skipped
every trade-off this file and AGENTS.md record as accepted. Resolved:

| ID | Severity | Resolution |
| --- | --- | --- |
| N5-LEV-01 | High | Fixed by removing code: liquidation no longer requires the owner's associated token account, which a legacy SPL Token owner could reassign to block every liquidation of its own position. Any debt-token account the owner holds receives the surplus (LEV-03 is now accepted and documented). |
| N5-LEV-02 | Low | Fixed by the same change: an owner can no longer block partial liquidations by requiring memos on its associated token account, since the liquidator can pass another account the owner holds. |
| N5-AMM-01 | Low | Fixed: the hLP flash recovery prices its keeper discount on the funding gap net of the part an external write-off opened, as the swap recovery bonus already does (DUSK-073). A recorded write-off gap a flash settle closes stays recorded until the next swap clears it, which can only lower that swap's bonus. |
| N5-LEND-01 | Low | Fixed by removing code, decided with the user: collateral withdrawals are no longer gated on market health, only on the position's own CF. The floor-crossing rule protected no funds, a small own repayment switched it off, and it had already produced LEND-02, R3-LEND-01 and N5-LEND-02. The cost is documented: withdrawals can lower total cover under the floor, which pauses new borrowing. |
| N5-LEND-02 | Low | No longer applies: the withdrawal floor rule was removed (N5-LEND-01). |
| N5-AMM-02 | Low | Accepted and documented: an hLP entrant that exits through a bucket deployment can recover slightly more than its entry premium (at most about 0.04%). |
| N5-LEND-03 | Low | Documented: `preview_market` needs a live curve and reverts in a wiped market. |
| N5-REV-02 | Info | Doc corrected: hLP exits and terminal closes pay the protocol share as cash allows (DUSK-077). |
| N5-REV-03 | Info | Doc corrected: three accrual paths do not adopt a new protocol markup. |
| N5-REV-04 | Info | Doc corrected: accrual holds back time it cannot represent; no interest is forgone (DUSK-016). |
| N5-REV-01 | Low | Fixed, decided with the user on 2026-12-11: a hollow generation (backing per receipt at most 0.1% of opening, or a receipt price the whole pool could not enter within the `u64` supply) is archived while it still holds capital; the 1,000-share limit is removed. The residual is redeemed to its holders' claims without the exit notice, only with no pending hLP loss and spot within `settlement_divergence_bps` of the EMA (`docs/CREDIT_LOSS_WATERFALL.md`, DUSK-097). |

### Market health floor removed (2026-12-11)

Decided with the user: no action is gated on market health. The floor
(`borrow_market_health_floor_bps`, 110% by default) no longer gates borrowing,
hLP deposits, operator parameter changes, interest-share increases or
concentration ramp steps, and the setting is gone. Market-wide risk is priced
by crowding, the borrow rate and junior instead (`programs/dusk/README.md`,
"Market health is priced, not gated"). The removal deletes code only: the
floor checks, the ramp's stored fee haircuts and live-fee binding, and the two
mint accounts operator execution read for them. Market health remains as a
reported indicator and as the crowding input to new borrowers' terms.
R2-LEND-04, R2-AMM-04 and R3-LEND-03 no longer apply.

## Nemesis skill run on 1e18 prices (#154, 2026-12-13)

Prices moved from whole nad (1e9) to 1e18 so low-priced markets value
correctly (layout 24, launch range 1e-12 to 1e12). Four area runs of the
full `nemesis-auditor` skill (AMM and price core, lending and leverage, hLP,
interface) on `5832c865` found one High, three Medium, eight Low and two
Info. The fixes were decided with the user on 2026-12-13:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| P154-AMM-01 | High | The curve's √price coordinate stayed at √p·1e9, about 1,000 units at the 1e-12 floor, so narrow bands rounded onto each other. A 1 bp / 1 bp market near 1e-10 could lock every swap and srLP exit after one large sale. | Fixed (`731439a5`): the coordinate is √p·1e18; every shape builds and trades at centres from 1e-15 to 7e12. |
| P154-LEND-04 | Medium | Same root: emergency write-offs and the hLP terminal close could not build their EMA reference curve on narrow bands near the floor. | Fixed with P154-AMM-01. |
| P154-AMM-02 | Medium | The forced one-unit EMA step was a fixed speed: at 1e-12 a 12-hour risk EMA tracked a pushed spot 16 times faster than configured. | Fixed (`8e082fe7`): each price EMA carries a sub-unit remainder, so the half-life holds at every price. |
| P154-IF-01 | Medium | `anchor build` could not build the IDL: two u128 `#[constant]` literals overflowed i32. | Fixed (`5832c865`): `_u128` suffixes. |
| P154-AMM-04 | Low | The one-atom first-deposit rule let a dust seed sit 48.7% below the launch price. | Fixed (`45ec13e4`): the seeded price must also be within 10 bps of the launch price. |
| P154-LEND-01 | Low | The flash debit multiplied price by the discount factor, overflowing above a collateral price of about 3.4e16. | Fixed (`56f65a04`): nested ceilings, no price product. |
| P154-LEND-02 | Low | The quote risk price was the reciprocal of the floored base spot, high by up to 0.6% at 1.5e-16. | Fixed (`56f65a04`): both spots are floored from the same reserves. |
| P154-AMM-03, P154-HLP-01, P154-LEND-03 | Low / Info | Extra software u128 divisions on swaps above a price of about 18, hLP quotes and leverage entry. | Fixed (`56f65a04`); LiteSVM measures swaps and a leverage opening at a price of 150 and on an 18/6-decimal market (`23666232`). |
| P154-IF-02 | Low | `calculateLeverageCloseoutPrice` overflowed its intermediate on wide decimal gaps. | Fixed (`702c6898`): exact bigint, only the price bounded to u128. |
| P154-IF-03 | Low | `firstDepositQuoteAmount` returned the reserve credit but was documented as the deposit amount. | Fixed (`702c6898`): renamed `firstDepositQuoteCredit`; `firstDepositQuoteDeposit` adds the transfer fee. |
| P154-IF-04 | Low | Delegate order accounts change layout with no version gate; an old order decodes into wrong values. | Operational, devnet only: cancel open delegate orders before the devnet upgrade. Mainnet deploys a new program. |
| P154-IF-05 | Info | Doc nits. | Fixed (`702c6898`). |

The LiteSVM run of `5832c865` also hit a 4 KiB stack-frame overflow in the
leverage delegate's `settle_hlp_order_yield`, from a whole-market reload after
its CPIs. Fixed (`b0a0128e`): it reads both sides' cash from the account bytes.

### Nemesis re-audit of the #154 fixes (2026-12-13)

Two area runs of the full skill (AMM and price core; lending, leverage, hLP,
delegate and SDK) on `2296bf71`, with #153, #155 and #156 merged in, checked
every first-audit fix and the merges at 1e18. No Critical, High or Medium
issue. Every first-audit finding is closed; P154-AMM-04 was closed only for
bootstrapped markets, and R154-AMM-02 closes it for guided ones.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| R154-LEND-01 | Low | The nested flash debit still overflowed an intermediate where the debit fits, on mints 16 or more decimals apart about 1,900 times outside the launch range: a solvent eligible position had no flash route. | Fixed (`91fc62ed`): the exact one-ceiling formula wherever its product fits, nested ceilings only beyond it. |
| R154-AMM-01 | Low | Once a band is narrower than one 1e-18 unit, `point_at_price_e18` compared the price with floored boundary prices and picked an outer region, so the EMA reference curve started up to 1.24% above its mark (100 to 25,000 times below the launch floor). | Fixed (`91fc62ed`): regions are picked by exact wide comparison of price and reserves. |
| R154-AMM-02 | Low | A guided first deposit had no bound against the oracle: its quote rounds up to a whole atom, so a dust deposit seeded the center and launch reference 9.98e7 times the oracle price, with launch-fee progress counted. Only the initial-liquidity authority can deposit first. | Fixed: the seeded price must lie within 1% of the oracle price (user decision, 2026-12-13). |
| R154-AMM-03 | Info | The 10 bps bound needs a first deposit of about 1,000 quote atoms, so a bootstrapped market whose whole base supply buys less can never be seeded. | Documented in `programs/dusk/README.md`; the creator recreates the market, no funds at risk. |
| R154-INFO-01 | Info | Concentrated hLP quotes above a price of about 340 run about twice the software u128 divisions; no CI compute scenario covers it. | Accepted; worst-case CI compute keeps 23% headroom. |
| R154-INFO-02 | Info | #153's two EMA-curve sales add about 16 software divisions to an 18/6-decimal leverage opening. | Accepted; measured in CI. |
| R154-INFO-03 | Info | Stale comment in `flash_collateral_debit_at_price`. | Fixed with R154-LEND-01. |
| R154-INFO-04 | Info | The borrow preview's liquidation price (`lending/preview.rs`) multiplies the normalized debt by 10,000 and fails above 3.4e34, on the same wide decimal gaps. | Accepted: preview only, no state or check reads it. |

A targeted run of the full skill on the three fixes (`91fc62ed`, `20d627a0`;
four passes) found no Critical, High, Medium or Low issue. Each fix matched an
exact reference: 493,848 flash debits, never below the exact ceiling and
quoted wherever the debit fits; 7.05 million sub-unit curve placements;
187,103 guided first deposits against the exact 1% rule. It also measured
R154-AMM-01's old error at up to about 100% at amplification 2,000 with 1 bp
bands, not 1.24%; the fix closes that too.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| R154FIX-INFO-01 | Info | A guided market cannot be seeded while `u64::MAX` base atoms cost under about one quote atom at the oracle price (18/6 below 5.4e-8, 9/0 below 5.4e-11). | Documented in `programs/dusk/README.md`: the deposit reverts, no funds are at risk, and the market seeds once the price rises. |
| R154FIX-INFO-02 | Info | The exact flash debit runs more software divisions than the nested form on 18-decimal markets and on debts above about 34,000 tokens at a 12-decimal scale; results are identical. | Accepted: a few thousand CU at most, and liquidation instructions keep over 80% headroom. |

## Nemesis skill run on the one-quote closeout (#156, 2026-12-13)

#156 quotes the leverage closeout once, at the admitted depth, instead of a
live quote plus an admitted re-quote, and receipts report that value
(`openLeverage` max 1,163,975 to 907,725 CU). The full skill (four alternating
passes) found no Critical, High or Medium issue. Every risk check reads the
same value as before: with full admission the same quote runs on the same
input, and below it the code path is unchanged (126 native comparisons
identical).

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| P156-NM-001 | Low | `LeveragePositionUpdated.closeout_value` is the admitted closeout after an increase, decrease or partial close, but the live quote after added margin, while its doc still said "executable quote". | Fixed: the field doc and IDL docs state each case. |
| P156-NM-002 | Info | Below full admission a failing live quote no longer reverts the check; at 1-2 atom sizes the admitted value is 0 or 1 atom and the check still reverts, with another error code. | Accepted, no impact. |
| P156-NM-003 | Info | On oracle-guided markets the removed live quote used to warm the per-instruction solver cache, so equality holds within the solver's tolerance; 5,976 cold and warm comparisons differed nowhere. | Accepted, not exploitable. |
| P156-NM-004 | Info | Event closeout and equity read below the executable value while an LP addition is unadmitted (a 2x open after a 100x flash add: closeout 0.9-7.3% lower). | Intended. Nothing on-chain or in the keepers reads them; the indexer stores them and the webapp does not display them. |

## Nemesis skill run on the EMA defaults and price-EMA cap (#155, 2026-12-13)

#155 moves every EMA default from one minute to ten and caps the price EMAs
(risk, directional, AMM center) at three hours; depth and volatility keep one
minute to twelve hours. The full skill (four passes) found no Critical, High or
Medium issue. Every path that sets a price-EMA half-life is capped: market
creation, and operator proposals both when announced and when executed. The
ten-minute program default reaches only tests and the benchmark.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| P155-NM-001 | Low (latent) | A market already storing a price EMA above three hours would fail config validation on every swap, and an oracle-bound market could not execute its own fix. | Accepted, unreachable: this program caps creation and updates, and no market or proposal of this version exists on devnet or mainnet. |
| P155-NM-002 | Low | On such a market a fee change cannot be bundled with the EMA fix, because the fee family validates the whole intermediate config. | Accepted, unreachable for the same reason. The early check also blocks an invalid fee cut combined with a concentration change, so it stays. |
| P155-NM-003 | Info | An out-of-range price EMA fails with `InvalidMarketConfig` at creation but `InvalidHalfLife` in an operator update. | Accepted; predates #155 and no client relies on either code. |
| P155-NM-004 | Low | dusk-webapp's create-pool form defaults the center EMA to twelve hours, so its default launch fails on this program, and its docs say "1 minute to 12 hours". | Downstream: the webapp must default to three hours or less before this program ships. |
| P155-NM-005 | Info | The SDK's `parameterUpdateFromAnchor` throws on a proposal with a price EMA above three hours. | Accepted; no such proposal can exist on this program. |
| P155-NM-006 | Info | The new defaults change the market address derived from them, so re-running a bootstrap made with the old defaults stops instead of creating a duplicate. | Expected. |
| P155-NM-007 | Info | `programs/dusk/README.md` said "about a minute", assuming the old one-minute depth EMA. | Fixed. |

## Nemesis skill run on #120 after 1e18 prices (2026-12-14)

Four auditors ran the full skill on the consolidated branch at `fb1c760d`
(#153 to #156 merged), one per area: AMM and price core, lending and leverage,
hLP and tranches, interface and SDK. They found one Medium, three Lows and five
Info IDs (three of them the same doc issue), and skipped every trade-off this
file and AGENTS.md record as accepted. The P155-NM-004 webapp default has its
fix open in omnipair/dusk-webapp#279. A targeted run of the full skill on the
fixes (#157, `eb4f31d3`) found no new code issue; its one Info (P157-01)
corrected the first estimate of N120-HLP-01's scale, now in the table.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| N120-AMM-01 | Medium | On an oracle market a shape change kept the recognized tail, which only falls at unchanged share supply, so a ramp to a shallower shape, or to a deeper one and back, cut recognized depth for good (to 0.78% after 20x, peak, 20x), and with it borrow capacity, the daily limit and the EMA reference curve. | Fixed: a shape change rescales the recognized tail with the native tail, as LEV-02 rescales the risk depths. A recenter that deploys the bucket stays conservative, like fee compounding (`docs/OP_GAMM_IMPLEMENTATION_STATUS.md`). |
| N120-LEND-01 | Low | A liquidation freed the daily borrow bucket by all the principal it removed, written-off principal included, so a write-off reopened same-day capacity. | Fixed: it frees only the principal the recovery repaid. |
| N120-IF-01 | Low | The SDK's junior rollover builder kept the archive rule from before N5-REV-01 and refused hollow generations the program archives. | Fixed: it mirrors `TrancheCapital::archivable`. |
| N120-HLP-01 | Low | The `u64` archive rule reads the srLP supply at the rollover, which a deposit can raise, letting a generation that lost about 99% roll over without the notice. The deposit needed depends on the pool's share count: about the pool's size for two tokens near $0.01 at $1M a side (about 1e17 shares), about 80,000 times a $1M SOL/USDC pool. | Accepted, decided with the user on these figures; `docs/CREDIT_LOSS_WATERFALL.md`. |
| N120-HLP-02 | Info | The rollover redeems the residual without first deploying a due recenter bucket. | Accepted: the residual's share of the bucket is small and nobody profits; the fix would run the full LP update on this path. |
| N120-AMM-02, N120-LEND-02, N120-IF-02 | Info | The admission depth's docs and a comment said it recovers over one hour; the floor is six hours. | Fixed in the Rust docs and both IDLs. |
| N120-IF-03 | Info | The delegate's `settle_hlp_order_yield` accepted the market's mints in either order, unlike `create`. | Fixed: it requires market order. |

## Second Nemesis skill run on #120 (2026-12-14)

Four auditors ran the full skill again on the consolidated branch at
`b68b305d` (#157 merged), one per area, without the first run's notes. They
found two Mediums, two Lows and three Info IDs (one found twice), all in code
#157 did not touch, and confirmed every #157 fix. Each fix below has a test
that fails without it. Targeted runs of the full skill on the fixes (#158 at
`e9f6c8b2`, then `a94a766f`) found the P158 rows below; the last, on
`8514fda2`, found nothing new.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| N120R2-AMM-01 | Medium | On an oracle market every checkpoint kept the lowest native tail it saw, so a swap out and back in one transaction cut recognized depth for good (borrow capacity and the daily limit to about 84% for a round trip the size of the pool, at about 0.5% of the trade), and ordinary trading wore it down slowly. | Fixed: only recorded losses (a socialized loss, an emergency inventory settlement, a terminal hLP close, a relaunch) lower the ceiling to the live tail; neutral checkpoints keep it, scaled by share supply, and reads still cap it at the live tail. A loss recorded during a dip keeps the dip (conservative; `docs/OP_GAMM_IMPLEMENTATION_STATUS.md`). |
| N120R2-HLP-01 | Medium | A generation opened by a seed of `s` < 1,000 shares starts at `1,000 / s` receipts per share, and the `u64` archive rule read that as a loss, so on pools above about `1.8e16 × s` shares it was archivable at no loss and anyone could force junior out without the notice. A genesis dust seed or an early `compound_junior_seed` after a rollover opened one. This also made N120-HLP-01's documented scale wrong for such generations. | Fixed: both archive rules count from the opening price, and a seed reinvestment that opens a rolled-over generation must bring more than 1,000 shares, as `enter` does. The SDK mirror matches. A padded genesis generation's size cap on very large pools is accepted (`docs/CREDIT_LOSS_WATERFALL.md`). |
| N120R2-IF-01 | Low | Market creation accepted `settlement_divergence_bps = 0`, which cannot change later; since N5-REV-01 it bands the hollow rollover, which at 0 needs spot to equal the EMA exactly. | Fixed: the program and the SDK require 1 to 10,000. |
| N120R2-AMM-02 | Low | Normalized oracle feeds carry whole-nad prices, so below about 1e-6 a report moves in steps over 0.1% (100% near 1e-9), skewing guided seeding and OP pricing. Pyth feeds carry an exponent. | Fixed: a market on a normalized feed launches only while each report is at least 1e-6; a later fall below is price risk (AGENTS.md). |
| N120R2-HLP-I1, N120R2-IF-02 | Info | When every hLP receipt was burned directly, the orphan close pays the caller the vault's undistributed yield, at most one slot's waiting swap fees. | Accepted (AGENTS.md). |
| N120R2-IF-03 | Info | `close_insolvent_hlp` does not reconcile directly burned receipts, so their share of a solvent wind-down is stranded instead of booked to the protocol; holders get the same per receipt. | Accepted (AGENTS.md). |
| N120R2-LEND-I1 | Info | #157's daily-bucket test covered only the external flash route. | Fixed: a test covers the emergency route on both assets. |
| P158-01 | Low | After AMM-01's fix, a write-off settled through the AMM (`settle_with_amm`) never reached a loss checkpoint, since that swap ends on neutral checkpoints, so the ceiling kept its pre-loss value. | Fixed: `apply_leverage_socialized_loss` records the loss where it rebases the curve, as the terminal hLP close does. |
| P158-02 | Info | The padded genesis cap was documented only at no loss; a partial loss tightens it. | Fixed in `docs/CREDIT_LOSS_WATERFALL.md`. |
| P158B-01 | Info | With hLP vaults, that loss checkpoint ran before the swap rebuilds the vaults, which moves the tail again, so the ceiling could sit up to about 0.35% above the final tail. | Fixed: the liquidation swap records the loss again at its final tail. That swap's size is the liquidated position's. |
| P158B-02 | Info | An external flash or no-swap emergency write-off, or a terminal hLP close (for the other vault), records its loss correctly, but the vaults rebuild at the next swap, a neutral checkpoint, so the ceiling can sit up to about 0.2% above the final tail. | Accepted (AGENTS.md): recording that next swap as a loss would let any caller push it first and lock in a dipped tail, the AMM-01 attack. |

## Third Nemesis skill run on #120 (2026-12-15)

Four auditors ran the full skill on the consolidated branch at `2e0b9c5a`
(#158 merged). They found one High, one Medium, four Lows and one Info, all
in code #158 did not touch. The High is fixed first, on its own branch, with
the nemesis-builder method. Two audits of a price band (P160, P160B) showed
that bounding spot could not contain it, so the rescue was redesigned to
remove its spot dependence; an independent review before implementation
(BR), the proof while building, and three targeted audits of the redesign
(P160C, P160D, P160E) found ten more problems, fixed before merge. An
independent review of the P160E fix (OEB) added hardening and docs, and left
three items accepted or out of scope. A merge-gate re-audit (P160F) found one
more Low, fixed, and one doc figure, corrected. The other findings follow the user's decisions.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| N120R3-HLP-01 | High | A frozen hLP vault's partial flash rescue was judged and its collateral priced at the risk EMA but re-hedged at the live spot, so a caller could push spot in the same transaction, turn an EMA-insolvent vault (terminal close only) into a partial rescue, and take about 41k from ordinary LPs on a 1M-a-side pool with a 200k frozen vault, skipping junior. | Fixed by removing the spot dependence: a frozen vault is judged on its EMA-point claims (on a guided curve, the point on the swap invariant), its short and the payment at the symmetric EMA, and the collateral at the higher of the EMA and spot. The quote records the resulting `reference_equity`; settle resumes the vault with it and keeps the pricing point. A flat 1% quote band bounds EMA lag. Measured on native 1x to 500x and guided curves up to lambda 0.999: a push before the quote or between begin and settle earns the keeper nothing, and one between begin and settle moves no holder value. Residuals accepted (AGENTS.md). |
| P160-01 | Medium | The first band (1% of price on every curve) bounded price, not reserves moved: on 4x to 10x curves a push to its edge still took 2-4% of a frozen, EMA-solvent vault. | Superseded: pushes no longer move what the rescue judges; the band now bounds only EMA lag. |
| P160-02 | Low | Settle checked both spot prices, so it refused the designed capital-free rescue where the keeper sells the released collateral through Dusk inside the session. | Superseded: settle has no price band. |
| P160-03 | Info | The liveness figures assumed 400 ms slots (the protocol uses 200 ms) and the residual was measured on one curve only. | Fixed: re-measured with 200 ms slots on every curve. |
| P160B-01 | High | The containment's band (1% divided by peak amplification) used the wrong scale on oracle-guided curves: up to 18.6% of the vault from ordinary LPs at lambda 0.98 and above. | Fixed: the EMA point is read on the swap invariant, so no push moves it. |
| P160B-02 | High | The one-sided settle let a caller sell the target between begin and settle; on 35-65x curves the frozen vault's holders gained 6-46% of the vault from ordinary LPs. | Fixed: settle resumes the vault with the quote's `reference_equity`. |
| P160B-03 | Medium | The band divided by amplification stayed shut under normal volatility on concentrated curves, blocking the vault's exits and junior conversions. | Fixed: the band is a flat 1% and reopens after 2.4-4.7 half-lives on every curve. |
| P160B-04 | Low | Three doc claims about the containment were wrong. | Fixed: docs rewritten for the redesign. |
| P160B-05 | Low | An unfrozen vault's partial rescue with a target sale between begin and settle moved value from ordinary LPs to the vault's holders. | Fixed: settle resumes every vault with the quote's `reference_equity`. |
| BR-01 | High | Review before implementation: reading the EMA point on the native curve rebuilt through the current point let a push on a guided curve lower a frozen vault's claims by up to 13% or flip an EMA-solvent vault to terminal. | Fixed before merge: the point is taken on the swap invariant (C1); a test checks it against the swap engine. |
| BR-02 | High | Review before implementation: without any band, a rescue after a genuine move moved 5-6% of the vault at a 10% move on 50-500x curves. | Fixed before merge: the flat 1% quote band (C2). |
| P160C-01 | High | Targeted audit of the redesign: the terminal flash quote also read the EMA-point claims, but settle burns the vault's live srLP shares, so a push paid the caller up to 7.3% of the vault and, after a genuine move, a keeper withdrew more than the vault owned (198.7k against a 73.5k live claim on a 500x curve). | Fixed: terminal closes decide on and release the live claims as before, like the native close; only the partial rescue reads the EMA point. A test checks the released amounts and that flash and native closes agree on every curve. |
| P160C-02 | Low | After a large fall the band reopened with the symmetric base EMA, where the point is read, 1.4-3.3% above spot: the quote EMA averages 1/p. At most 0.32% of the vault moved. | Fixed: the quote also required the symmetric base EMA to be at most 1% above base spot; replaced by the EMA-only band (P160D-01). |
| P160D-01 | Medium | Second targeted audit: the band compared the EMAs with spot, and the directional EMA only stops a push of more than 1%, so a push of just under 1% back toward a lagging EMA opened the rescue at about 2% of lag. A vault whose claims had grown past its debt then moved up to 1.09% of the vault from ordinary LPs to its holders on a 500x curve, for a 0.004% swap cost. | Fixed: the band compares each symmetric EMA with the directional EMAs only (four checks) and reads no spot. A swap can only lower a directional EMA, so a push can only close the band. Reopen times after falls are unchanged. |
| P160D-02 | Low | The quote EMA, a quote vault's reference, was bounded only from below: after base rises of 30-200% the rescue reopened with it 1.3-3.0% above quote spot, moving up to 0.49% of the vault. | Fixed by the same band: the quote EMA is now within 1% of its directional EMA (measured 0.99% at reopen). |
| P160D-03 | Low | The accepted lag figures were measured only on vaults whose payment equals their gap, where the two EMA valuations cancel; a vault past its debt moves more (0.50% at 50x, documented 0.09%). | Fixed: re-measured on every curve after real 3-20% moves and restated in AGENTS.md, the README and the PR; a test bounds it at 0.6% of the vault. The two cross checks of the band follow from the other two for real EMAs (the average of 1/p is never below 1/average(p)) and are kept so the band does not depend on that. |
| HLP01-BUILD-01 | High | Found while building: reading the EMA-point claims again at settle let a push between begin and settle shift them through the other, unfrozen vault's re-hedge, up to 1.7% of the vault for a push of 40% of the pool, more than the push's fees. | Fixed before merge: settle uses the quote's `reference_equity`. |
| P160E-01 | Medium | Third targeted audit: on an oracle-guided curve a report moves the mark without a risk observation, and a spot swap observed only its final mark, so a caller who posted a report and pushed the mark back in the same transaction hid the move from the directional EMAs. The rescue band opened at the full lag (up to 5.4% of the vault to ordinary LPs; holders netted up to 0.86% of the vault at a 1 bp fee). Borrow admission, which values collateral at the lower of the symmetric and directional EMAs, did the same: up to 37% more capacity than an honest borrow after the report, and up to 2.0k of bad debt left for a 0.1-0.3k push (6 of 324 measured cases: 30% falls, 5 and 1 bp fees, 10x curves at lambda 0.9 to 0.999, collateral 5% of a pool side). Leverage admission reads the same price. | Fixed: every trade also caps the directional EMAs at the mark it started from, after its observation integrates the elapsed interval (one place, `PreparedSwap::apply`, for spot, leverage and liquidation trades), so a push that undoes a report still records it. Measured: 432 push-backs refused on both vault types, idle 0 and 10 half-lives; honest band-edge rescues still open; admission never above an honest borrow after the report. A cap inside the oracle bind was rejected: after an idle market the next refresh pulled it back (104 of 432 still opened). Review (OEB): the cap runs in place in its own SBF frame and skips a zero start (OEB-04); docs updated (OEB-03). |
| P160E-02 | Low | The band checked the quote EMA pair for a base vault, which reads only the base EMA, so after base rises of 5-200% a base vault's rescue waited 0.06-1.57 half-lives longer for an EMA it never reads. | Fixed: a base vault checks the base pair only; a quote vault, whose point is read at the base EMA and its reference at the quote EMA, keeps all four. The rescue opens with the base pair (no extra wait), and the transfer at the opening is at most 0.55% of the vault (500x), the band-edge residual. |
| OEB-01 | Low | Review of the P160E fix: a push before a report, against its coming move and observed under the old report, lets the band admit more than 1% of lag against the post-report mark: up to 1.9% at lambda 0.5, 1.4% at 0.9 and 6.4% at 0.999, where the adjustment clamp keeps the report from moving the pushed mark. Present before the fix. | Accepted (AGENTS.md): the push costs more than the rescue moves, best +0.01% of the vault at zero fee. A test bounds it. |
| OEB-02 | Info | A borrower may bind any report no older than the last bound one within `max_age`, so borrowing under the old report after a 20-30% fall can leave debt above the collateral's value at the new report. A push before the report never raised capacity above that stale-report borrow and never paid. | Out of scope, oracle policy. A test checks that the push adds nothing. |
| OEB-05 | Info | A ramp step or a recenter between the oracle bind and a trade is not itself recorded at the bound mark; the trade caps at the mark after it. | Accepted: the caller cannot undo either move, the recorded mark is the executable one, and a recenter moves the mark further in the report's direction. |
| P160F-01 | Low | Merge-gate re-audit: the trade-start cap covered trades only. A terminal hLP flash close (begin binds the report without observing it; settle absorbs the loss and rebases the curve, and observes only its end) and a flash-liquidation settle that binds a new report and books a pool loss moved the mark without recording their start, so a report bound before them stayed hidden behind their own move: +8.4% on a flat curve guided at lambda 0.5, +1.6% at 0.9, +0.2% on a 10x curve for the close. On a guided curve with a terminal vault waiting, the quote-vault band opened where the honest order refused (2 of 18 rows), and borrow capacity rose 14.3% in 4 of 18 rows (still under the collateral's value). | Fixed: the terminal flash close and the loss-bearing flash-liquidation settle also cap at their start mark, after their end observation. The native close was missed here (P160G-01). |
| P160G-01 | Low | Final re-audit: the native terminal close (`close_insolvent_hlp`) only advances the clock before it absorbs the loss and rebases the curve, so it hid a just-bound report the same way: it pushes the base mark down and hid base rises from the quote directional EMA, up to 2.5% above the reported mark (48 of 96 rows). In 4 rows the quote-vault band opened where the honest order refused, and in 4 borrow capacity on quote collateral was 14.3% higher. The close is permissionless and pays a bounty. | Fixed: the native close reads its start mark before the waterfall and caps at it after its end observation. Every other operation observes the bound report before it moves the mark (`update`, leverage's observation after prepare), moves it only through a capped trade, or leaves it where it is (partial flash settle, proportional LP and junior-seed moves); ramp and recenter are OEB-05. |
| P160F-02 | Info | AGENTS.md overstated how long a lower but valid report closes rescues by about one half-life. | Fixed: about 0, 1 and 2.3 directional half-lives after a 1%, 2% and 5% low report. |

## Third Nemesis skill run on #120: Low and Info findings (2026-12-16)

The third run's High (N120R3-HLP-01) and Medium (N120R3-HLP-02) are fixed in
their own pull requests. Each fix below has a check that fails without it.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| N120R3-AMM-01, N120R3-LEND-01 | Low | On an oracle market a swap out and back in one transaction keeps the ceiling but cuts the one-way admission depth, which recovers over hours: borrow and leverage capacity and the daily limit fall for about a day per round trip. | Accepted griefing (AGENTS.md): no funds move and nothing becomes liquidatable, and a fourth change to this rule would reopen the ceiling and admission design that drew N120R2-AMM-01 and this finding. |
| N120R3-AMM-02 | Low | The `MIN_LIQUIDITY` reset left the oracle's recognized tail and ordinary supply, so a relaunched market inherited the old market's lag for good; dust round trips before the relaunch could deepen it (24.1% of native depth after 400). | Fixed: the reset clears both values, and a pool of only the locked minimum records no ceiling, so the relaunch starts at its live tail. A test covers both, with and without dust trades. |
| N120R3-LEND-02 | Low | Public crowding ignores isolated leverage debt, and the leverage entry sale ignores public collateral, although both unwind through the same pool. | Accepted design separation (AGENTS.md); the README now says crowding prices public debt only. |
| N120R3-IF-01 | Low | The hollow-junior rollover in `initialize_junior` accrued interest without `BorrowInterestAccrued`, so an indexer summing the events under-reported revenue and LP interest once per rollover. | Fixed: it accrues through `accrue_market_interest_data`, as every other accrual path does. The repository hygiene check now fails any instruction that accrues interest without the event. |
| N120R3-IF-02 | Info | The launch-resolution gate also runs for operator bundles before the first deposit, and nothing checks the feed at market creation. | Accepted (AGENTS.md); no LP capital exists then. |

## Losses never move the price (2026-12-16)

A review of the Omnipair v1 exploit against Dusk (v1 lessons, Rule 2) found
the same lever: a write-off rebuilt the curve through the post-loss inventory,
so the price jumped by the loss's share of the debt side. The study of
N120R3-HLP-02 found the hLP terminal closes did the same. The user approved
one rule for every loss path: no write-off, close or rescue moves the
executable price or adds depth. It ships on its own branch, stacked on #160,
built with the nemesis-builder method; an independent breaker reviewed the
design before implementation (LKP rows). Losses are still booked at EMA values,
junior first, and nothing is gated. Each regression test fails with its piece
switched off.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| V1L-RULE2 | High (Critical where one position holds most of a side's debt) | A write-off took the debt off the debt side's curve reserve and rebuilt the curve through the new point, so the price jumped and could be traded back in the same transaction: on a 1M-a-side pool a drain, a 600k write-off and a back-run netted +1.6M to +1.9M, and a 100k write-off +1.42M on the SDK default, as in the v1 exploit. | Fixed: each loss keeps one priced point (before the settlement, or the liquidation trade's endpoint), shrunk only as far as the inventory left requires. The same attacks net -258k to -424k and -6.8M; an honest 600k write-off costs LPs 23.7k instead of 417k and leaves no arbitrage. |
| N120R3-HLP-02 | Medium | The terminal hLP flash re-added the funding it paid to the pricing point at settle, so spot jumped about 17% wherever the keeper left the curve; a push between begin and settle, reversed after, took up to 14% of the vault from ordinary LPs. | Fixed: both terminal closes keep the point they found. A push inside the flash earns nothing on every curve tested. |
| S2 | High | Study sibling: the native terminal close priced the absorbed collateral at once (spot x0.79 on a 1x curve), so a push down before it, bought back after, took 7.8-9.9% of the vault. | Fixed by the same rule: the native close keeps the price; the collateral stays as unpriced inventory. |
| S3 | Medium | Study sibling: `within_inventory` scaled a kept point up once both axes held a remainder, so a frozen vault's partial rescue re-priced the remainder at a pushed point and a push between begin and settle earned 0.4-2.7% of the vault (up to 12% with a large remainder). | Fixed: `within_inventory` never scales up. |
| S4 | Low | Study sibling: a push before the terminal flash quote moved collateral into the frozen vault's live claim, and the keeper took the 5% discount on the extra: 0.06-0.61% of the vault at 30 bps. | Fixed: the discount is judged on the EMA-point claims and applies to no more than the vault holds there; release and payment stay on the live claims (P160C-01). |
| LKP-01 | High (design) | The unpriced remainder is permanent and only grows: eight 10% write-offs leave depth x0.43 (x0.94 before), a new LP deposit is 56.5% idle, and one 60% write-off leaves depth x0.40 (x0.79 before). Opposite write-offs do not cancel: a 30% quote-debt and a 30% base-debt write-off leave the inventory balanced at the price, yet 29% of each side idle and depth x0.70 (P162 audit). | Fixed by the depth refill (owner decision, 2026-12-22; DR2 rows below): every spot swap and leverage trade returns `min(remainder, base fee / 2, LP share of the base fee)` of its fee token's remainder to the priced point. Pace on the SDK default: a 60% write-off in about 80 days at 10x daily turnover. The accepted limit is DR2-02. |
| LKP-02 | Medium | The leverage reference counted the idle remainder in cash as depth: 2.21x the priced depth after write-offs on both sides. | Fixed: `admitted_cash` takes the remainder off cash, from lent principal first. The first version held only on markets with no hLP vault (P162-01). |
| LKP-03 | Low | hLP hedges borrow against their pro-rata share of the remainder: a 600k write-off moves a quote vault from 2.0x to 4.97x gross, and new entries reach the funding cash cap about 2.5x sooner. Exits stay open. | Eases as the depth refill returns the remainder (LKP-01); documented. |
| LKP-04 | Low (failure mode Critical) | The keep functions took a bare curve point, and the old API passed the inventory; passing it now re-prices the whole remainder (spot 1.0 to 0.25, a 391k arbitrage). Four test call sites still passed inventory points. | Fixed: they take a `PricingPoint`, which only `pricing_point_before_loss` and a liquidation trade's endpoint make; every call site was moved to it. |
| LKP-05 | Info | The optional native booking change (J) breaks a fifth test. | Deferred with J, which the user has not decided; this branch does not include J and J still applies on top. |
| LKP-06 | Info | Compute not measured: the full terminal flash quote now also solves the EMA point. | Open: measure in CI with `DUSK_REQUIRE_COMPLETE_CU_BASELINE=1` (LiteSVM does not run locally). |
| P162-01 | Medium | Nemesis audit of the change (#162): the LKP-02 fix took the remainder first from everything in the curve reserve that is not cash, as if it were loans. That gap also holds the hLP vaults' synthetic borrowed legs, which sit outside the ordinary point and hold none of the remainder, so with a vault borrowing that asset nothing came off: after two opposite 300k write-offs the reference was 1.12x (vaults 100k/100k), 1.41x (0/300k) and 1.29x (300k/300k) cash less the remainder, and an hLP deposit could switch the deduction off for an opening. | Fixed: the remainder is taken first from the principal lent from that side (fixed and isolated, as recorded for the slot, so an in-slot repayment or write-off is not taken off twice), then off cash. The reference is at most cash less the part of the remainder the ordinary LPs' share of those loans does not cover (P162B-01); a test covers 0/0, 0/300k, 100k/100k and 300k/300k, with and without a loan on that side. |
| P162B-01 | Low | Re-audit of the P162-01 fix: the remainder was taken first from all lent principal, but on an hLP market the vaults' srLP claims own their pro-rata share of the loans, so only the ordinary share can hold the remainder; the reference ran x1.10 (vaults 300k/300k, 37% of srLP) to x1.115 (600k/600k) high after a 250k loan on the remainder's side. | Fixed: only the ordinary LPs' srLP share of the principal shields the remainder; markets without hLP vaults do not change. The test adds a 250k loan with vaults active. |
| P162-02 | Low | Nemesis audit of the change (#162): a liquidation sold through the curve kept its trade endpoint, which already holds the compounded LP fee, and the hLP rebuild after the write-off priced that fee again. With compounding on (off by default) the close ended below the same sale as a plain swap: 3.9e-4 at 100% compounding on a CPMM, 1.6e-4 on a 4x curve, 8.4e-5 on the SDK default; about 18 units of extra arbitrage on a 2M pool. | Fixed: after the hLP rebuild the close keeps the trade endpoint again, in its own `#[inline(never)]` helper, and rebuilds the curve cache when that moved the point. The close lands where the plain sale lands at 0%, 50% and 100% compounding. |
| P162-03 | Low | Nemesis audit of the change (#162): after every LP exits, the `MIN_LIQUIDITY` reset zeroes the offsets and the next deposit is priced pro rata at the dust's inventory ratio, so the curve restarts at that ratio, not at the kept price. After an honest 600k write-off on a 1M-a-side pool the dust is 1,580 base and 397 quote; a 1M-base deposit must bring 251k quote, the curve starts at 0.251 while the market is at 1.0, and arbitrage back leaves the depositor about 1.004M of the 1.251M it paid in (about 20%). It needs every LP out and zero debt; no holder loses. | Open, separate follow-up: seed re-entry at the kept price, or dispose of the dust remainder before the reset. The depth refill shortens the window but does not close it. |

Not changed by this rule: across a terminal close, the other hLP vault's
re-hedge moves value between it and ordinary LPs, at most about 0.09% of the
closed vault at rest and up to 0.6% at 30 bps in a drifted fixture with a
remainder (R5; it ties to P158B-02). It was measured in the HLP-02 study and
is the same as before; the user has not decided on it separately.

## Depth refill (LKP-01), 2026-12-22

The owner chose to return the idle remainder by trading. Every settled swap
that is not a liquidation sale moves `min(remainder, base fee / 2, LP share of
the base fee less its compounded part)` of its fee token's remainder into the priced point: a spot swap
before the trade is recorded, a leverage trade last, after its position checks.
Built with the nemesis-builder method. An independent breaker broke round 1 (a
step per slot: a push held three slots paid), the fee-funded round 2 was broken
only in a planned variant (DR2-01), and this build closes or records every
second-round finding. Owner decisions on 2026-12-22: half the base fee, leverage
trades fund steps too, a governance cap keeps the protocol's swap share below
half. On oracle markets the step was built to raise the recognized-depth
ceiling by the tail it returns; that raise was removed (NM-01 below) and waits
on a stored cap (DR2-06). Each regression fails with the program's step switched off, except
the two tests that assert no step is taken and the four that assert a step
leaves the oracle ceiling unchanged (those fail with the raise re-added).

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| DR2-01 | Medium | A planned variant funded steps from half of (base fee + distributed dynamic surcharge). The surcharge is largest where a trade pushed furthest: on the surcharge CPMM one step moved spot 628 bps (972 at a 300% push) and handed the back-runner 20,976, against 8.5 bps and 260 for the base-fee step. It breaks the small-steps rule. | Not adopted: steps are funded by the base fee only (`dynamic_surcharges_fund_no_step`). |
| DR2-02 | Medium (efficacy) | A write-off while the debt side's cash is drained leaves a sliver priced (578 / 538 atoms against 2.23M idle). Pricing it all needs about 1.5e9 base sold through the sliver; under the flow the sliver carries, the per-swap refit residue outpaces the dust-fee steps and the remainder grew. | Accepted and documented (AGENTS.md, README "Depth refill"): such a market stays idle until LPs exit; a faster source would read a price or be slot-metered, both measured to pay a push. |
| DR2-03 | Medium (unverified) | Compute: each funding trade with a remainder adds a curve fit, and the new cache missed the runtime geometry memo, so the next curve read in the same instruction rebuilt the geometry. openLeverage was last measured at 1,184,975 CU against the 1.355M test limit. | Fixed in part: the step fits with `prepare_concentrated_cache_and_geometry_at_point` and remembers the geometry. CI then measured the step at +69k to +77k CU on the hLP funding swaps (`concentrated_hlp_active`, `joint_shock_hlp_one_day`, `hlp_cash_carry`). The step now reuses the curve solver its trade's quote built for the same center and policy (kept for the invocation in `RuntimePricing`, one heap block, only for trades that fund a step), reads the spot it leaves off the fitted geometry instead of rebuilding it, and passes its validated parameters to the retention deferral; market state is byte-identical across the regime matrix and refill flows (host step time about -46% on a 4x hLP pool, -25% on a plain 4x pool). Twelve LiteSVM scenarios now measure a spot swap, open, increase, decrease, partial and full close over a funding remainder on a 4x hLP market and an oracle-guided one, each asserting its step moved the remainder. Open: their baselines come from the first full CI run. No compute-based skip is added unless CI needs it. |
| DR2-04 | Low | The LP-cover argument needed a protocol share of at most half, and `swap_bps` accepted 0..=10,000: at 80% a 300% push left LPs -626 net of the refill, at 100% -1,342. | Fixed twice: a step is at most the LPs' share of the base fee (`a_step_never_costs_lps_more_than_their_fee`), and governance caps the protocol share at 4,999 bps (`MAX_PROTOCOL_SWAP_SHARE_BPS`; initialization, `update_protocol_revenue` and `FutarchyAuthority::validate` refuse more with `InvalidSwapFeeBps`; `the_protocol_swap_share_stays_below_half`). |
| DR2-05 | Low | A decrease or partial close at the maintenance edge was reverted by its own step (9 atoms of debt refused only because of it), and an open's step lifted the closeout its initial-margin check read (+19 atoms at 40k margin). | Fixed: a leverage trade takes its step last, after its checks and receipt (owner decision: leverage trades fund steps). The maintenance edge and every receipt are identical with the refill on and off (`leverage_trades_step_after_their_checks`). |
| DR2-06 | Low (efficacy) | On oracle markets the refill restores executable depth (0.899 to 0.991) but recognized risk depth stays at the post-loss tail: a neutral checkpoint never raises the ceiling, as with fee compounding. | Deferred (owner, 2026-12-22: "document and we do later actually in an upgrade"). The raise built for it was removed (NM-01, DR3-01): a step leaves the ceiling unchanged, so on oracle-guided markets borrow and leverage capacity recovers after a loss only through deposits. Planned: one stored field recording what losses took from the ceiling per share, capping the refill's raise at it; a market layout change, bundled with the next one; markets with losses before it start the field at zero. Regressions for the unchanged ceiling: `an_oracle_market_refills_executable_depth_not_risk_depth`, `refill_steps_never_move_the_oracle_ceiling`, `a_compounding_market_keeps_its_ceiling_through_the_refill`, `oracle_capacity_recovers_only_through_deposits`; each fails with the raise re-added. |
| DR2-07 | Low / Info | The step ran after the swap recorded its end, so the AMM EMA input, volatility and the risk snapshot kept the pre-step price (7.5 bps off spot after a 100% push). | Fixed: a spot swap steps before the trade is recorded; a leverage trade's late step is recorded as a same-slot trade from the leverage trade's end (`a_stepping_swap_records_the_curve_the_step_left`, `leverage_trades_step_after_their_checks`). |

Regime matrix (`depth_refill_regime_matrix`, 294 rows): CPMM, 4x and 500x
curves; oracle weights 0 and 0.999; dynamic fees on and off; the three
fee-collect modes; compounding 0, 50% and 100%; protocol shares 0, 20% and
49.99%; hLP vaults off, on and with a frozen vault; base and quote remainders;
decimals 6/6, 6/9 and 9/6; pools of 100, 1M and 1B tokens a side; spot swaps
both ways and every leverage trade. Every row ran and holds the exact step
size, atom-exact reconciliation of inventory, offsets and priced point, the
slice bound, the LP-fee cover and, on oracle rows, an unchanged ceiling.

## Nemesis audit of the depth refill (`b4500f93`), 2026-12-22

nemesis-auditor on `b4500f93` (omnipair/dusk#166): Feynman and State passes,
two targeted passes, converged after pass 4; 1,007 lib tests and 12 PoCs. The
economic core holds (a step costs LPs at most its slice, the slice at most half
the fee; liveness across 21,261 differential trades). Dispositions from the
follow-up round, 2026-12-22; DR3 rows were found while fixing.

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| NM-01 | Medium | The oracle ceiling follows where steps land. Each step adds the native tail at its own point, and on a guided market at 0.999 a trader moves the native point along the oracle path for free. One held 30% push placing honest steps ends the ceiling at 1.0141 of the pre-loss tail (honest: 0.9864); attacker-funded placed cycles at 1.0356; a later push is then recognized up to 1.0025. | Resolved by removing the raise (owner, 2026-12-22): a step leaves the ceiling unchanged, identical with the refill on and off after every trade, including a held 30% push that places the steps (`refill_steps_never_move_the_oracle_ceiling`); a raise waits on the stored cap (DR2-06). Why not a stateless raise: no stateless raise rule keeps the ceiling at or below its pre-loss level per share. Valuing each step at the bound report (`OracleState.runtime` observation `price_e18`: the authenticated feed `bind_oracle` read and replay-checked; no trade moves it), ceiling × step value / priced value, is placement-independent at a fixed report (held pushes 10–40% and placed cycles all end at 0.9956, honest 0.9956) but a report move revalues the remainder against the priced point: honest x1.5 ends at 1.0132, x2 with a held 30% push at 1.0355, x3 with 40% at 1.0601. The committed rule over-raises on a report fall instead (x0.5: 1.0294; a read reached 1.0081). The state does not record the report at the loss, so a later move can revalue any positive raise. Options were (1) value at the report, accepting the report-move excess, bounded by (report ratio − 1) × the refill's raise; (2) a field recording what losses took per share, capping the total raise (a layout change); (3) no raise. The owner chose (3) now and (2) as a later upgrade. |
| DR3-01 | Medium | A loss the ceiling-to-tail gap absorbs is not taken from the ceiling (`checkpoint_oracle_risk_depth(true)` takes the lesser of the ceiling and the live tail), but the refill gives it back. Guided at 0.999 compounding 50% / 100% of the LP fee: 200 rounds of flow lift the live tail to 1.15 / 1.30 with the ceiling at 1.0; a 100k write-off leaves the ceiling at 1.0; the refill ends it at 1.0897 / 1.0916 of the pre-loss ceiling (at the report value: 1.0851 / 1.0708). Honest flow; reads stay below the live tail (1.34 / 1.69). | Resolved by removing the raise: the ceiling ends where it was before the loss, on and off (`a_compounding_market_keeps_its_ceiling_through_the_refill`). The stored cap must count what losses took from the ceiling, which here is nothing, not the fraction they took from the priced point. |
| DR3-02 | Low | `base_fee_debit` includes the launch premium (schedule and size), so a launch market took launch-sized steps: at a 20% launch fee over 300 bps a 10k base sale moved 1,000 atoms instead of 150. | Fixed: a step is funded by the base fee at the configured rate, on the quote's own basis and rounding (`a_launch_premium_funds_no_step`; fails when the full fee funds it). |
| DR3-03 | Info (configuration) | On one-token-fee markets (`SWAP_FEE_COLLECT_BASE_ONLY` / `SWAP_FEE_COLLECT_QUOTE_ONLY`) a remainder in the non-fee token never refills. | Decided (owner, 2026-12-22): a market-configuration rule (README "Depth refill", AGENTS.md). Lending markets use the input-asset fee mode, so both sides refill. Every fee-asset switch rule tried was broken in independent review (a state-dependent fee term hands a lever to whoever flips it), and no conversion is safe. |
| NM-02 | Low (CI) | On `2f67117b` three LiteSVM CU ceilings fail (+63.9k to +67.7k CU on `concentrated_hlp_active`, `joint_shock_hlp_one_day`, `hlp_cash_carry`) and one smoke assertion expects 0 `swap_fee_custody_balance` where the capped protocol share leaves the LPs' 5 atoms. | Fixed on `ci/depth-refill-compute`, merged (`3b349adc`, `79cf3ae9`): the stale baselines are dropped and twelve refill compute scenarios added (pending their first full CI run), and the smoke expects the LPs' custody left. |
| NM-03 | Info | hLP funding leaves a one-axis remainder, so on hLP markets steps run on almost every trade (28 of 28 swaps in the PoC). | Acknowledged: the step's compute is the common hLP path; measured on the compute branch. |
| NM-04 | Info | `FutarchyAuthority::validate` now refuses a stored `swap_bps` at 5,000 or more, so such an authority fails the protocol-auction paths until `update_protocol_revenue` lowers it (update does not validate, so it is recoverable); `scripts/v2/common.ts` copies a previous deployment's share into init. | Deploy prerequisite: lower the live authority's `swap_bps` below 5,000 before the upgrade (README, SDK README). |
| NM-05 | Info | A leverage trade's late step is recorded as a second same-slot trade, so volatility adds `min(trade, cap) + min(step, cap)` where a spot swap adds `min(trade + step, cap)`. | Accepted: a slightly higher surcharge for the next trader, conservative. |
| NM-Q1 | Info | The oracle capacity fixture left `curve_depth_ema_half_life_ms` at 0, so the depth EMA never moved. No production impact (60 s to 12 h enforced). | Fixed: `guided_after_loss` uses the shortest valid half-life; `oracle_capacity_recovers_only_through_deposits` asserts the EMA follows the loss down, settles on observed depth with the refill on and off, and rises with a deposit (fails at half-life 0). |
| NM-Q2 | Info | `refill_depth_after_trade` could be inlined into the four leverage transitions' frames. | Fixed: `#[inline(never)]`. Leverage CU with a remainder is measured on the compute branch. |

## Nemesis release gate on `9bc1911a` (#163 with #166), 2026-12-22

nemesis-auditor on the release head, read-only, PoCs in a scratch export;
converged after pass 4. Verdict FAIL on one High; the infos are process notes
for the release (compute baselines pending, an unaudited concurrent worktree,
the refill suite's stack on Windows).

| ID | Severity | Finding | Status |
| --- | --- | --- | --- |
| H-1 | High | Compounded fees funded refill steps, so a held push paid on markets compounding more than about half the LP fee. A step at a pushed point costs the LPs nearly its full size, but the cap counted the whole LP share of the base fee, and a compounded fee lands in the curve at the pushed endpoint, where the unwinding pusher takes part of it back. It pays when compounding × (1 − protocol share) > 1/2. On the SDK default after a 600k write-off, a 50x push with 10 round trips in one transaction made +459,766 at 75% compounding (−493,307 with the refill off), +938,466 at 100%. | Fixed with A, the cap (owner, 2026-12-22): a step draws only on the LP fee kept as claimable fees, `min(½ × configured-rate base fee, LP fee − ceil(LP fee × compounding_fee_bps))`, so the pusher's best case is at most −protocol share × fee. Regressions: `a_held_push_with_round_trips_never_pays` (11 regime configurations, compounding 0/50/60/75/100%, protocol shares 0/20/49.99%; 73 attacks pay with the old cap, none with the fix), `lowering_compounding_restarts_a_stuck_refill`, and the capped step in `compounding_and_the_step_never_double_count` and the regime matrix (100% compounding: no step). Consequence, documented as a market-configuration rule: a market compounding 100% of the LP fee does not refill until its compounding is lowered; lending markets compound under 100%. |

## Nemesis skill run on main (2026-12-23)

The full `nemesis-auditor` skill on `main` at `51dc9b26` (five areas and a
cross-area pass) found no Critical or High, one Medium, two Lows and seven
Infos. This upgrade resolves the Medium, a known hLP limit, and a compute limit
reported from outside:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| NM-MAIN-AMM-01 | Medium | A swap that re-hedges an hLP vault without building a post-trade cache changed the srLP supply but not the recorded depth per share, so the controller committed recenters nobody had funded: 19 in 30 slots of trending flow on a 12/12-decimal market, and the first swap after any vault activation. | Fixed where every settlement writes the supply: depth per share is recorded again at the stored curve, keeping the protected buffer. A liquidation that writes off a loss now measures it against the supply it settled at. |
| Known limit (#170) | Low | An hLP entry could revert with `HlpSettlementUnavailable` over whole-atom rounding. It was documented for an expensive base. Measured, it also refused up to a quarter of entries beside a vault holding under about a million atoms, at any price. | Fixed: exposure within one debt step plus one atom of the coarser mint counts as settled, and an entry that ends settled is accepted from any starting state. Over 37 market shapes and about 33,000 random entries none is refused and no holder loses more than 2.5 atoms. The entrant pays the settlement rounding (UH-01 below). |
| External report | Medium | Comparisons and divisions past 128 bits ran loops of software divisions, so a recentering swap on a deep concentrated market passed the 1.4M compute limit and the market stopped trading (2.02M units at 12M tokens a side with hLP). Emergency liquidations and leverage trades passed it too. | Fixed: both use exact 256-bit products and a fixed-cost division, and their cost levels off with depth. |
| Compute, found while fixing it | Medium | Every quote on a market with the divergence fee searched for the fee's cap threshold in about 49 steps, and rebuilt the same curve up to 23 times. A leverage opening on the first mainnet market used up to 1.35M of the 1.4M limit. | Fixed with identical results: a path that ends within the cap needs no threshold, any other solves it in closed form, and a trade reuses its curve geometry. The opening costs 0.78M. |

The remaining findings of that run are open: NM-MAIN-LEV-01 (an entry far above
the EMA is bounded only by the opener's own limit price), NM-MAIN-XF-01 (srLP
add or remove moves spot slightly after a no-swap write-off) and the Infos.

### Audits of the upgrade branch (2026-12-23)

Two blind `nemesis-auditor` runs on `0241dd29`, one on the math and one on hLP
entries, the breaker, the delegate and the names. The math run replayed millions
of old and new results and found every one identical.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| UH-01 | High on mints whose atom is worth a cent or more | Accepting every settled entry let a holder of most of a vault enter and leave again and again and collect the debt rounding from ordinary LPs: +$180 in 400 pairs on a 0-decimal $1 token. The old rule stopped the loop after one pair. | Fixed: every entry pays the rounding first, as a fee outside the curve. The audit's own loops now lose on all eight mints. `repeated_hlp_entries_never_earn_the_settlement_rounding` fails without the payment. |
| UH-02 | Medium, in the deployed program too | The same rounding through swap round trips. A stronger search than the audit's earns about one atom of the coarser token a round trip for a vault holder, and up to six for an ordinary LP where both mints are coarse. It pays once an atom is worth about $0.0001 to $0.0003 (an 8-decimal token at $100,000, a 6-decimal one at $4,000). The live 6-decimal market could not lose anything: the best sequence earned $0.0000084 for at least $0.00029 of network fees. | Fixed, owner decision 2026-12-23: whoever makes the vaults rebuild pays each class of LP for it (`SettlementRounding`; README, "Settlement rounding"). Over 324 market shapes, the live market's state included, none of 1,101,815 sequences of swaps, hLP entries, srLP entries and leverage trades earned anything. With the payments off, 766 of the searches found a paying one. `no_round_trip_earns_the_settlement_rounding` fails without them. |
| UH-03 | Low (docs) | The breaker's stated guarantee ignored that a deposit which stays raises the cap within the day. | Fixed: the bound uses the largest cap in the window, and residual 11 gives the measured effect. |
| UH-04 | Info | The first operation after the upgrade can read a depth record the old program left stale, and one unfunded recenter could commit. | The live market's record matched its curve exactly on 2026-12-23 (slot 485,009,230). Check it again just before the upgrade, or make any LP operation first. |
| UH-05 | Info | Interface files and a test were missing for the new delegate instruction, and AGENTS.md said Dusk was not deployed. | Fixed. |
| UM-01 | Low | A model of the heap put a leverage opening across a curve-ramp step 208 to 540 bytes past the default 32 KiB. | Not reproduced: on the SBF binary the opening it describes, with both vaults, the side's first leverage vault, a referral and a due step, fits the default heap, and a LiteSVM test now holds it there. SDK leverage budgets request a larger heap as margin. |

Found while fixing these: the SDK's `addToLeverageTransaction` carried the
lending limit and the referred builders carried none. The SDK now reads the limit
from the instruction itself.

### Second audits of the upgrade branch (2026-12-24)

Two more blind `nemesis-auditor` runs on `6542d467`: one on trades, vaults and the
math, one on the delegate, the breaker, custody, the names and the SDK. Neither
found a way to take funds on the live market.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| UT-01 | Medium where an atom is worth about $0.0001 or more | Settlement rounding netted a class against the whole LP fee, although junior takes its share first, and split the payment to ordinary LPs with junior. The owner of a vault and of junior could still collect it: +20.4 coarse atoms over 60 round trips at a 90% junior share. | Fixed: senior and junior are separate classes, each credited only with the part of the fee that reaches it and paid on its own. Paying senior alone, as the audit suggested, would have left the same leak against junior. `every_trade_gives_each_class_a_whole_step` and `no_round_trip_earns_the_settlement_rounding` fail without either half. |
| UT-02 | Low, in the deployed program too | Found while checking UT-01 against every group of owners. An hLP entry read the vault's value in whole atoms, so it could take a fraction of an atom from the holders already there: 11 coarse atoms over 4,000 actions by an owner of nearly all other LP capital, for far more in network fees. | Fixed: entries price receipts on the exact value. `an_entry_never_costs_the_holders_it_joins` fails without it. |
| UT-03 | Low | Three SDK builders could run out of their own compute limit on very large pools, and several had less than the promised margin. | Fixed: the compute pass below, two higher limits, and a table measured over 1,400 random markets. |
| UT-04 | Low (docs) | Better-timed withdrawals beat the breaker figures residual 11 called the most. The guarantee itself held. | Fixed. |
| UT-05 | Low, accepted | A vault too small to earn an atom from a trade's fee collects up to one step from every trade. | Accepted: traders pay about $0.001 where an atom is worth that, and leaving such a vault out would let the others drain it. Documented in the README. |
| UT-06 | Info | The new binaries can be larger than the program accounts, which an upgrade from a buffer does not extend. | For the release: the production delegate is about 1.1 KB too large for its account of 1,211,784 bytes, so extend it first, by the size of the final build. Dusk's account is 3,945,744 bytes. |

After the fixes a search scored every group of owners at once, over 486 market
shapes, junior shares of 10%, 50% and 90%, and the live market's state: none of
809,944 sequences of swaps, hLP entries, srLP entries and leverage trades earned
anything. The same search finds paying ones on `6542d467`.

An outside review of the curve math (2026-12-24) sent three notes. All hold and
none can lose funds: a round trip on one frozen curve can return slightly more
than it took on an enormous pool, which no trade does; the documented round-trip
excess of a rebuilt curve was too low, though still under the minimum fee; and an
oracle market's price interval widens far beyond the launch limits
([OP-GAMM status](OP_GAMM_IMPLEMENTATION_STATUS.md)).

### Third audits of the upgrade branch (2026-12-24)

Two more blind `nemesis-auditor` runs on `afe7f5df`. The one on liquidations, the
oracle, the delegate, the breaker, the SDK and the upgrade passed. The one on
trades and vaults found one Medium. All but UV-04 are in the deployed program too.
The live market was not exposed: one srLP share claimed 0.87 and 1.12 atoms there.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| UV-01 | Medium | Settlement rounding covered a debt step of each mint but not the whole srLP share a vault is rounded down to. Whoever launches a market can compound fees against its own liquidity until a share is worth thousands of atoms, wait for someone to join a vault, and take up to a share from it per round trip: a $4,730 vault lost $1,178 for $752. | Fixed first by charging a share's claim, which VT-01 below got around; now by exact settlement. |
| UV-02 | Low, Medium where an atom is worth about a cent | A partial flash rescue opens on a one-atom gap, which rounding leaves by itself, rebuilds both vaults and paid no class. Fixing it showed two more leaks on the same path, both up to about an atom a rescue: the vault's equity was read in whole atoms twice, and what the caller paid beyond the gap was credited at the price EMA while collateral left at spot. | Fixed: rounding opens no rescue, the vault keeps its exact equity from quote to settle, and the excess is credited at the release price. |
| UV-03 | Low | An hLP entry's exact price was still whole atoms for mints as fine as the market's own unit. | Fixed: it is read in millionths of a unit. `an_entry_never_costs_the_holders_it_joins` covers 12-decimal mints and fails without it. |
| UV-04 | Info | On pools of a few thousand atoms a sale can be valued where the executable sale refuses the curve it would leave. | Accepted and stated where the sale is valued. |
| UV-05 | Info | Leverage opens on dust margins (a few hundred atoms on the live market) are now refused. | Intended: they cannot cover the rounding. |

### Fourth audits of the upgrade branch (2026-12-24)

Two more blind `nemesis-auditor` runs, on `3f3ae294`, which charged a share's claim.
Both failed it. Everything below but the payments themselves is in the deployed
program too. The live market was not exposed: it charges 0.25%, has one vault, and
one srLP share is worth about an atom of each token.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| VT-01 | Medium | The charge was sized before the trade and the rounding happened after it. Full closes of positions opened before the first vault paid nothing (1,000 of them took 23% of a vault), and a trade ten times the pool paid for a share at the old reserves (52% in 100 rounds). | Fixed by exact settlement: a vault's equity is conserved at the trade's end price, and the part of a share it cannot hold is credited to its holders. |
| VT-02 | Medium where an atom is worth a cent or more | A write-off inside a vault's own flash-rescue session left the vault's part of the loss to other LPs, because settle resumes it with the equity judged before. | Fixed: the pool books no loss while a session is open. A session lives in one transaction, so only its own caller is refused. `a_write_off_waits_for_an_open_flash_rescue`. |
| VP-01 | Medium | A frozen vault that recovered was quoted a rescue that never settled, so its holders stayed locked. Settle valued the vaults at the price the vault froze at. | Fixed: the priced point is kept when the freeze clears. `every_rescue_quoted_to_a_recovered_vault_settles` fails without it, on a 1x pool too. |
| VP-02 | Low | A frozen vault was left out of the charge but still lost to it. | Gone with exact settlement: only a vault that rebuilds loses the last part of an atom. |
| VB-01 | High in a market with no swap fee | Found while fixing VT-01, in the deployed program too. A push far past the pool makes one atom of a vault's debt worth a real part of the vault, and every rebuild rounded that debt. With a flash loan and no swap fee a trade 3,000 times the pool took 0.26% of the pool from a vault, at a profit, again and again. The recovery bonus added to it, since a rounding gap counted as funding owed. | Fixed: the shares follow from equity and debt together, and a gap that rounding can leave earns no bonus. |
| VB-02 | Critical in a market with one-token fees, compounding and a vault | Found while checking a lead one auditor left open; in the deployed program too. A compounded fee was shared out at the price before it joined the pool. With fees in one token, the way back from a push pays a fee larger than the reserve left, so junior and the vault that targets the other token took their parts at a price the fee had already left, from the ordinary LPs. On a $20,000 pool one flash-loan push, as real transactions, took $17,035 and left the senior LPs $1,961 of $19,980. Markets that take the fee in the input token, the default and the live market's setting, were not exposed: 0 of 576 configurations paid. An oracle-guided one with 20% fees and a junior share of 90% leaked 0.3%. | Fixed: every compounded fee is shared at the price the pool has with it. The same push now costs its caller $161. `a_push_never_costs_the_senior_lps`, `a_fee_compounded_after_a_settlement_keeps_every_share_whole`. |
| VB-03 | Medium after an extreme crash on an oracle-guided market | Found by an existing test while fixing VB-02; in the deployed program too. A deposit or exit scaled the unpriced remainder instead of the priced point. Where the point was 0.003% of the inventory, an exit of a third of the LPs moved the price 16 times, and larger exits were refused. | Fixed: the point is scaled on its price ray and the remainder is what is left. `an_lp_exit_or_deposit_keeps_the_price_after_a_loss`. |
| VB-04 | Low, open | An oracle-guided market with compounding refuses 0.3% to 0.7% of random swaps, of any pool size, because rounding can leave the curve a hair lower (`BrokenInvariant`). A slightly different size goes through. No such market is live. | Open. Unchanged by this upgrade. |
| VP-03 | Info, accepted | On a target mint with a flat transfer fee, a rescue costs the vault that fee. It needs funding the vault really owes, and profits no one but the issuer. | Accepted. |
| VP-04 | Info | `compoundJuniorSeed` was sent with the default compute limit; one README sentence was wrong. | Fixed. |

UT-01, UT-02, UV-01 to UV-03, VT-01 and VB-01 were one mechanism, met five times:
whoever rebuilds the vaults moves what their whole shares and whole debts round.
Charging for it always left a way to make the rounding worth more than the charge.
Exact settlement removes it. What is left is less than one atom of a vault's
target a rebuild, which the trade pays.

Proof, each part switched off in turn breaks its test:

- `a_rebuild_keeps_a_vaults_equity_whole`: 4,096 random vaults over decimals,
  prices, share sizes and debt steps. None gains, none loses an atom, all stay
  solvent.
- `no_round_trip_earns_the_settlement_rounding`: trades up to 300 times the pool,
  shares of up to 250,000 atoms, vaults that owe funding.
- A search of 1.43 million round trips on random markets of 0 to 9 decimals found
  no group of owners that earns more than the last part of an atom a rescue leaves,
  but for a few atoms on oracle-guided curves holding trillions, which is that
  curve's own precision. 60,000 pushes of 3 to 30,000 times the pool found none
  with a fee on the input.
- For VB-02, a push of 0.1 to 10,000 times the pool and the way back over 1,728 fee
  configurations: 232 paid before, up to 44% of the pool, and none of 81,360 trips
  pays now. Every part of the change switched off breaks a test.

### Fifth audits of the upgrade branch (2026-12-24)

Two more blind `nemesis-auditor` runs, on `3b83a06e`. Both failed it, on findings
that are in the deployed program too. The live market was not exposed: its one
vault was not frozen and owed an atom of funding.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| VI-01 | Medium | A spot swap that took the last atom of cash left the vaults' funding owing instead of settling it. The next trade settled it at the price the first one had pushed to: on a pool of $1,000,000 a side with a day of funding, a vault's exit fell from $499,355 to $432,172 for one atom more of input. Other LPs gained it. | Fixed: a spot swap always settles the funding. Only the protocol's share needs cash, and it takes what is left. The code that carried funding across a trade is removed. `a_push_that_drains_the_cash_never_costs_a_vault_its_funding`. |
| VJ-01 | Critical in a market with a frozen vault | srLP added at a pushed price beside a frozen vault, and removed after the way back, took up to 44% of the pool from the other LPs in one transaction. As real transactions on a $20,000 pool it took $7,819. The curve prices a frozen vault as a fixed amount; its srLP claims a moving one. For a deposit of `a` times the supply and a vault holding `s` of it, the caller earns `a s / ((1 + a)(1 - s))` of what the push adds to the pool's value. | Fixed: deposits wait while a vault is frozen (owner, 2026-12-24). The same sum is a loss for an exit, so exits stay open. Entering or leaving the other vault, and rescuing around a deposit, earn nothing. `a_frozen_vault_stops_srlp_deposits_and_never_an_exit`. |
| VJ-02 | Low | The SDK's swap limits were too low for the largest pools with hLP vaults: 467k of 450k, 855k of 850k. | Fixed: 550k and 1,000k. |
| VJ-03 | Low, open | On an oracle-guided market with vaults and compounding, `decrease_leverage` can take more than the 1.4M units a transaction may use, up to 1.72M (3.08M on the deployed program). A partial close took at most 1.27M. No live market is oracle-guided. | Open. |

An exit of most of the ordinary srLP beside a large frozen vault is refused after a
large move (`InsufficientLiquidity`), as before: the vault's borrowed leg is then
more than the reserve the exit would leave. A smaller exit, or closing the vault
first, goes through.

### Sixth audits of the upgrade branch (2026-12-24)

Two more blind `nemesis-auditor` runs, on `dadbf943`: one on trades, vaults and LP
ownership, one on everything else. Both passed with no findings. VJ-03 and VB-04
stay open as recorded above; no live market is oracle-guided.

### Owner changes after the sixth audits (2026-12-24)

| Change | Why | Proof |
| --- | --- | --- |
| hLP deposits have their own daily funding limit: the funding a deposit carries, against `max_daily_bps` of the borrowed asset's borrow depth a day, starting at the market's borrow limit. Exits free what they take out (see the seventh audits for how both are measured). A `DailyHlpFundingLimit` operator update changes it. | Owner: rate limit hLP deposits, apart from public borrowing. | `hlp_deposits_add_at_most_a_day_of_funding_on_their_own_limit`, `hlp_funding_rate_change_checkpoints_its_own_buckets_under_the_old_rate`; each part switched off breaks its test. |
| `extend_market` appends the limit to a market created before it. | The `Market` account had no spare bytes. | `an_older_market_account_is_extended_once`. |
| An exit given both vaults' srLP accounts settles the vaults' funding first, as a swap does. | Owner: in a pool the vaults dominate, an exit's sale for unpaid funding could be refused. | `an_exit_settles_the_vaults_funding_without_a_sale`: refused without, every exit through with it, price unchanged. |

### Seventh audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on 37540643: trades, vaults and the new limit
(FAIL, one Medium), and everything else with weight on the upgrade (PASS).

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| M-1 | Medium | The limit counted the debt a deposit added at the price it ran at. A swap before and after took a deposit past the day (1.4–2x on a constant-product curve, up to 3.8x on a 20x curve), and the mirror image used up most of the day with no position kept. | Fixed. A deposit counts the funding it carries at the symmetric EMA price, the curve's reserve ratio there (`hlp_funding_at_ema`), and an exit frees the same measure of its payout. It reads the curve's shape and the EMA, which integrates the price before the elapsed interval, so a push in the same slot moves nothing. Where the EMA equals the price it matches the vault's funding to the atom on constant-product, 4x and 20x curves, centred and off centre (a count at the EMA price alone was off by up to 2.4x off centre on a 20x curve). `a_push_around_a_deposit_neither_widens_nor_uses_up_the_day`: valued at the spot price instead, a push lets 1.2x, 1.4x and 2.0x the limit through and leaves 44% and 96% of the deposit's count in use after it exits. |
| L-1 | Low | Protection orders' hLP exits go through the delegate without the srLP prefix, so they still pay funding by a sale and can wait in a dominated pool. | Accepted with a measured reason: the accrued concentrated hLP protection repayment already runs near 1.35M units, and settlement adds about 130k, past Solana's 1.4M limit. Any swap in an earlier transaction settles the funding. Documented in the README. Same as the deployed program. |
| L-2 | Low (docs) | The README's exit-refusal thresholds were the owner test's grid points, not the thresholds. | Fixed: measured in 1% steps (7%: full exit from 9–10%, a tenth from 59–63%; 3%: 4% and 36–38%), matching the auditor's probe. |
| I-1 / N-02 | Low | `preview_hlp_deposit_capacity` ignored the limit. | Fixed: the ceiling is capped at what the day has left, at the same measure; status `DailyLimitUsed` when none is. `preview_caps_hlp_deposits_at_what_the_day_has_left`. |
| I-2 | Info | The parameter-update rollback omitted `hlp_funding_limit`. | Fixed (moot on chain: the transaction reverts). |
| I-3 | Info | An exit's settlement leaves two flags a swap clears. | Accepted: both only make later quotes more conservative. |
| N-01 | Low | hLP stop orders triggered on the unpaid-funding sale while the exit with the prefix settles first: up to 5,384 bps apart in a dominated pool, so a stop could fire above its threshold and charge the 5% incentive. | Fixed: `preview_hlp_order_trigger` settles the funding first exactly when the exit will, with the same prefix rule (`HlpSwapAccountLayout::exit_prefix`); the delegate already forwards the executor's accounts to both. The LiteSVM exit test checks the settled exit pays the settled trigger NAV, and that the sale NAV is lower. |
| N-03 | Info | Until `extend_market` lands, everything on the market fails, LP token transfers and hLP order cancels included. | Runbook: Dusk, then `extend_market` in the next slot, then the delegate. Nothing can be lost or front-run. |
| N-04 | Info | SDK gaps: no `executeHlpOrder` builder; an unextended market throws `RangeError`; stale delegate IDL; no `OutflowCap` update. | Delegate IDL regenerated; `outflowCapParameterUpdate` added with a round trip. Keepers build hLP order executions themselves: to settle first they pass the prefix and a higher compute limit (411k units measured for the settling exit alone; the trigger now settles too). The `RangeError` lasts only until the extension. |
| N-05, N-06 | Info | Netted vault funding emits no `BorrowInterestPaid`; two sub-share roundings. | Accepted: same as the deployed program, no funds affected. |

### Eighth audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on d13fa8a1, both PASS.

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| O-L1 | Low (borderline) | The limit measured the priced curve, while a vault borrows on the pool's ownership basis, which also holds the unpriced remainder of paid funding and kept losses, and a frozen vault's carve-outs: 1.1–1.5x where paid funding left a remainder, up to 4x after a kept loss, 1.07x beside a frozen vault. Not attacker-made. | Fixed. `hlp_funding_at_ema` carries the stored off-curve part of the basis (basis minus the curve's point at the spot price) to the curve's point at the EMA and sizes the hedge on that. Count and release run on the instruction's final curve; the day's limit is sized before the deposit, so the preview quotes it exactly. `the_hlp_limit_counts_what_a_vault_borrows_beside_an_unpriced_remainder` (paid funding 5/20/50%, kept losses) and `..._beside_a_frozen_vault`: within 0.1% with the EMA at the spot price; with the carry off, both fail. The push test still passes. |
| P-L1 / O-I1 | Low | The executor chose whether an hLP order's trigger and exit settle funding or price the sale, so a stop could fire early on the lower sale price. | Owner decision: the delegate executes an hLP order only with both vaults' srLP accounts first (`HlpSettlementAccountsRequired` otherwise). The order-fee LiteSVM test executes with them and checks the refusal without. Keepers pass the three accounts and a compute limit for a settling execution. |
| O-I2 | Info | The closeout quoted 411k units for a settling exit through the delegate; the CPMM fixture used 301k. | Both are fixture-specific; the SDK readme gives the higher figure for budgeting. |
| P-I1 | Info | The trigger preview fails on a frozen vault. | Accepted: the exit is refused there anyway. |
| P-I2 | Info | The SDK named the wrong family when a bundle carries two daily limits. | Fixed: the error names the daily-limit family and both updates. |

### Ninth audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on 5a00a070: trades FAIL (one Medium, oracle-guided markets only), everything else PASS.

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| Q-M1 | Medium | On an oracle-guided market the count read the bounded curve's spot on the native cache, so a swap around a deposit still moved it (up to 1.85x the count, 46% of a day left used with no position). No guided market is live. | Fixed: on a bounded curve the count takes the priced point and the bounded curve's own point at the EMA through it. `a_push_moves_no_hlp_count_on_a_guided_market` (lambda 0.5 and 0.999): with the old reading the count falls from 50,000 to 39,835 under a push. |
| Q-L1 | Low | An exit that settled the vaults' funding beside a frozen vault observed risk on the curve cache before the payment, lowering the directional base EMA (0.62% at +30% unpaid funding, 9.8% at +90%). | Fixed: the settlement refits the curve after it pays funding, as the exit does for its own. `an_exit_that_settles_first_keeps_the_risk_price_beside_a_frozen_vault` fails without the refit. |
| Q-I1 | Info | On one capture the preview's ceiling was one count atom over what the instruction accepts. | The preview now quotes one count atom inside the day. |
| R-F1 | Low | The hLP order trigger skipped the funded recenter and controller step the exit applies first, so a stop could fire although the exit paid above its threshold. The deployed program has it too. | Fixed: the trigger runs the exit's update (`update_for_liquidity_change`). `prices an hLP order trigger after the recenter its exit applies` (LiteSVM). |
| R-F2 | Low | The deposit preview recomputed the basis at every step of its search and ran out of compute on deep markets once the limit binds. | Fixed: the basis is read once (`hlp_basis_at_ema`) and the search only converts. The LiteSVM limit test checks the preview's compute (about 100k there, 443k with the old search) and that its ceiling deposits. |
| R-I1 | Info | The SDK readme's 640k for a settling hLP order execution; 667k–729k measured. | The readme says up to about 730k. |
| R-I2 | Info | Test binaries carry the revision they were built from; the delegate is 3,184 bytes over its account in that build. | Release builds come from a clean checkout of the final commit; sizes are re-measured on it. |
| R-I3 | Info | A depth-refill step moves the off-curve part, contrary to the readme. | The readme states the bounded exception. |

### Tenth audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on cde6046a: trades FAIL (one Medium, oracle-guided markets only), everything else PASS.

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| S-F1 | Medium | On an oracle-guided market an oracle report the EMA had not caught up with moved the count by up to the oracle adjustment cap (2x in tests), with no price push: the curve point at the EMA lies 1/(1-lambda) times as far as the price gap. No guided market is live. | The fifth finding on the exact measure. Owner decision: native markets keep the exact count (two rounds held, the live market is native); oracle-guided markets count the deposit's value at the symmetric EMA price, which a report or a swap in the same slot does not move. `an_oracle_report_moves_no_hlp_count_on_a_guided_market`: with the curve reading the count moves 50,000 -> 50,075 on a 0.3% report; `a_push_moves_no_hlp_count_on_a_guided_market` still holds. |
| S-F2 / T-I1 | Low | The deposit preview did not refit the curve after paying funding, so with months of unpaid funding its ceiling could sit up to about 116 count atoms over the day. | Fixed: the preview refits as the deposit's final curve is. `preview_ceiling_deposits_with_unpaid_funding_and_an_ema_lag` (0–24 months, EMA 0.5–2% off): a ceiling refused without the refit. |
| S-F3 | Info | The preview freezes a vault negative at the EMA; the deposit does not, and fails beside it until a swap freezes it. Same in the deployed program. | Accepted; the preview test skips that state. |
| T-L1 | Low | The protection-order reason recorded under L-1 was out of date: an accrued repayment costs 0.60–0.80M units, not 1.35M, so its exit can settle first. | Fixed: the delegate forwards the executor's accounts unchanged and the SDK passes the hLP prefix for every hLP protection order. The accrued hLP protection tests check that the vaults' funding is settled before the exit closes; with the old stripping all three fail. 0.68–0.73M units measured. |
| T-L2 | Low | The SDK readme's compute figure for a settling hLP order execution was low (0.54–1.16M measured). | The readme gives the measured range and says to budget 1.4M. |

### Eleventh audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on e730ca4f.

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| U-L1 | Low | A protection-order keeper could leave out the settlement accounts, so the exit sold for unpaid funding at the sponsor's cost (672 of 34.2M atoms in real transactions after three quiet months; more where the vaults dominate). The deployed program always sold. | Fixed as for hLP orders (owner's rule): the delegate refuses an hLP protection exit without both vaults' srLP accounts (`HlpSettlementAccountsRequired`). The protection LiteSVM tests check the refusal for every hLP case. |
| U-I1 | Info | On oracle-guided markets the gap between the EMA-value count and real borrowing has no stated size: 2.4–2.7x after 27–35% moves. | The owner's decision; a push within a transaction cannot hold it. |
| U-I2 | Info | The README's live figures were not checked against the chain. | They were computed from live account bytes at the slot stated. |
| V-L1 | Low | The same protection-keeper choice, found independently: up to 341–407 bps of a tenth of a vault at 20% unpaid funding where the vaults hold 93% of the pool. | Fixed with U-L1. |
| V-I1 | Info | A settling protection exit measured 0.89–1.14M units on a heavy guided market, above the 0.68–0.73M quoted. | The README quotes 0.68–1.14M; under the 1.4M limit. |
| U-I3 | Info | Depth-refill steps move the native count within a slot: 21 bps from one push, 133 bps from 30 round trips paying about 36k in fees. | The README states the exception; too costly to use. |

### Twelfth audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on cc5960be.

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| W-M1 | Medium | The leverage delegate kept the default 32 KiB allocator, so a protection execution that leaves debt ran out of memory on an oracle-guided market whatever heap frame the transaction requested: hLP collateral donations and referred hLP partial repayments since the prefix became required, srLP donations and partial repayments in the deployed program too. No guided market is live. | Fixed: the delegate uses Dusk's allocator over the requested frame (`custom-heap`, on by default), and the SDK's `DuskProtectionOrders.executeTransaction` requests 256 KiB and 1.4M units. Two guided-market LiteSVM tests (hLP collateral donation; referred hLP partial repayment) execute and settle first; built without the allocator, both fail out of memory. |
| AX-L1 | Low | An hLP stop order settles the vaults' funding twice (trigger and exit). On an oracle-guided 100x market with a recenter due it needs 1.35M units after 10 slots and passes 1.4M after about 40 days without a swap. Native markets peak at 1.23M. | Accepted: guided markets only, none live; any swap first settles the funding and brings the execution back under, and the owner can exit directly. The README and SDK readme state the figures. |
| AX-I1 | Info | Settling protection exits measured up to 1.18M (native) and 1.395M (guided), above the quoted range. | The README and SDK readme give those figures. |
| AX-I2 | Info | The deployed SDK passes no prefix for collateral protection orders, which the new delegate refuses; SDK 4.1.0 cannot read the market before `extend_market`. | Runbook: executors switch to SDK 4.1.0 between the extension and the delegate upgrade. |
| AX-I3 | Info | An hLP-limit operator bundle pending across a Dusk rollback stays stuck until the re-upgrade (rent only). | Runbook: propose no `DailyHlpFundingLimit` update until the upgrade is final. |

### Thirteenth audits of the upgrade branch (2026-12-24)

Two blind `nemesis-auditor` runs on 858ee354.

| ID | Severity | Finding | Resolution |
| --- | --- | --- | --- |
| TY-L1 | Low | `DuskProtectionOrders.executeTransaction` is a legacy transaction; a referred hLP repayment on an oracle-guided market whose oracle reads two feeds comes to 1,236 bytes, over Solana's 1,232. The same instruction in a v0 transaction with a lookup table executes (about 1.04M units). | Fixed in the SDK: `executeVersionedTransaction` returns the legacy form when it fits and otherwise a v0 transaction over caller-supplied active lookup tables (342 bytes with the table `protectionExecutionLookupTablePlan` prepares), and throws `DuskTransactionSizeError` with the size when neither fits; `executeTransaction` is unchanged. Not guided markets only: a fee payer other than the keeper adds 96 bytes, and a referred hLP repayment on a native market then takes 1,266. The SDK creates no table on chain. |
| TY-I1 | Info | Settling hLP order executions measured 442k–572k units on concentrated pools with both vaults, above the readme's low figure. | The readme gives 300k–572k; the 1.4M budget holds. |
| Z-I1 | Info | With the delegate's allocator the W-M1 cases run within the default 32 KiB (0.97M–1.08M units); the 256 KiB request is margin. Built without it they fail at 32 and 256 KiB. | The protection doc, SDK readme and method comment say so. |
| Z-I2 | Info | Between `extend_market` and the delegate upgrade the deployed delegate still lets an hLP order run without the settlement accounts and strips them from hLP protection exits, as the deployed system does today. | Runbook: upgrade the delegate in the slot after the extension. |
| TY-I2 | Info | The carried part moves with pushes of 3,000 times the pool or more (1–12.6%), not below 300 times (under 0.1%); in 144 push-deposit-push runs no usable deposit fitted. | The README states the bound. |

### Compute pass (2026-12-24)

Same results, less work: a trade keeps the two curves it alternates between,
checks its settings once, and builds no curve that only a valuation would
discard; decays, accrual and unit conversion use native arithmetic. On a copy of
the live market a swap went from 541k units on the deployed program to 320k, a
2x opening from 1,239k to 468k and its close from 763k to 417k. Exact settlement
added about 4k to each. Sharing a compounded fee at the right price reads the
curve once more, about 27k, on markets that compound. The final numbers there are
348k, 504k and 455k. The heaviest instruction, an oracle-guided decrease with an
hLP vault, went from 1.31M to 0.83M in the test suite, and from 3.08M to 1.72M at
the largest pools with every fee on.

Before the settlement and fee changes above, two comparisons found every result of
this pass identical, refusals included: 3,002,700 random
operations on 50,045 markets, and the 7,467 transactions of the LiteSVM suite
replayed on both binaries with the same keys. The one intended difference is a
liquidation sale so large that its end price has no representable value: it is
worth all the curve holds instead of failing. That takes over a million times the
reference reserve near a price of one, and at least 170 times at the most extreme
prices a market can have.

### Removed features (2026-12-26)

The owner removed three features from the core: swap-fee compounding, the
one-token fee setting, and the daily borrow limit. Reinvesting fees and choosing
the token to hold them in move to keeper orders, where each LP sets its own rule.
The outflow breaker limits borrows. Every swap fee is now paid in the asset the
trade pays in, and the LPs' whole share is a claimable fee. The milestone launch
fee keeps working with Base as the launch token, and a new market's hLP daily
funding limit starts at 30%, the most it can be.

The removed fields stay in the market account as reserved bytes, so the layout
does not change; nothing reads them, and a new market must store zeros there.
Events keep `compounded_fee`, always zero, and the previews keep their removed
fields at zero or `u64::MAX`, so older clients decode the new program's output.
The fee update keeps the removed settings' bytes and the parameter-update list
keeps the daily borrow limit's slot, both refused unless zero or unused, so an
update built for the earlier program cannot decode as a different one. The
junior compounding carry (under one reserve share) is dropped.

Results: on markets with compounding off and fees in the input asset, the old and
the new program leave identical markets, positions and token balances: 72 of 72
states on the oracle-guided ladder (five pool sizes, both debt directions, every
leverage action) and every trade on a copy of the live market. On the live market
as stored (25% compounding), a swap costs 35k to 36k less and a leverage open or
close 43k to 45k less. At the largest guided pools the heaviest action, a
base-debt decrease, takes at most 1.29M units with a refill step and 1.22M
without it, under the 1.4M limit (1.49M before).

What this retires:

| ID | Was | Now |
| --- | --- | --- |
| VB-04 | Open | Cause removed: the refusals came from settling the compounded part of a fee. Re-measured on 2026-12-27 and closed (below). |
| VJ-03 | Open | Closed: the decrease fits the transaction limit at every pool size measured (1 to 1e9 times the test pool). |
| VB-02, H-1, UV-01, P162-02 | Fixed | The mechanism is gone: no fee is compounded and no fee is taken from the output. |
| N120-LEND-01 | Fixed | The mechanism is gone: there is no daily borrow bucket. |

The tests that covered only the removed features are deleted; tests that set them
in passing keep their assertions with the features off. One test changed its
check: a borrower who re-enters after an exit is priced on the admission depth
that recovered, gaining under 2% of the capacity the restored depth would add.
The daily limit had made this look like a 20x gap, because the bucket was
already used.

### Outside report: capped transfer fee at leverage admission (2026-12-26)

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| CF-01 | Low | A new leveraged position was admitted on its sale after the side's other collateral, priced as the sale of the whole side less the sale of the others, with the transfer fee taken from each pile. With a Token-2022 fee that has a maximum, both piles paid the same capped fee, so the new position paid none of its own, though emergency settlement sells each position alone and charges each its fee. In a test with a 90% fee capped at 10,000 atoms, a position was admitted with 99,829 of debt where its own fee allowed 97,015. The gap is at most one capped fee per position, and only on a market whose collateral has a capped transfer fee; neither live token has a transfer fee. | Fixed: the new position's credit, net of its own fee, is added to the others' credit, so each position pays its own fee. Unchanged for tokens without a transfer fee or with an uncapped one (within an atom of rounding). A test compares every case with the same market holding each position's collateral net of its own fee and no fee, and fails on the earlier code. |

### Fee orders (2026-12-26)

The swap-fee compounding and one-token fee settings removed above return as an
opt-in keeper order in the leverage-delegate program
([fee orders](fee-orders.md)): the owner points both srLP yield recipients at
the order, and a keeper claims, takes its share and the 10 bps order fee, and
reinvests the rest as srLP or converts it to one token, by the owner's rule.
The owner's srLP never moves; Dusk is unchanged. Not yet audited.

Two defects were found and fixed while the feature was built, before any review:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| FO-01 | Low | A swap leg of a few atoms could never meet its minimum: the owner's slippage rounded to nothing on it, while Dusk rounds its fee up and its output down. Execution then reverted until the leg grew, and anyone could hold an order there by sending dust to its token account. | Fixed: the minimum also allows eight atoms of the coarser token for Dusk's rounding, and a leg that cannot cover that goes to the owner unswapped. A test sends 1 to 610 atoms (scaled by decimals) before each execution of every action, on plain and hLP markets at 6/6 and 9/6 decimals, and fails with the allowance removed. |
| FO-02 | Low | Base valued at a price rounded twice: quote atoms were divided by the price before the decimal scale, so with a 9-decimal base and a 6-decimal quote one quote atom bought zero base atoms instead of 344. Convert-to-base minimums were up to one quote atom loose, and the rounding allowance of FO-01 collapsed. | Fixed: one floor over the exact quotient. A unit test compares the value with one exact division over 100,000 random amounts, prices and decimals. |

Nemesis audit of the fee orders at 6cca9378 (2026-12-27, report kept with the private audit notes): no Critical or High.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| NM-FO-01 | Medium | After a real price move the pool sits away from the lagging risk EMA, so honest keepers are refused; a trader could push the pool back towards the EMA just before the order in the same transaction, pass the gap check, and fill the order at the EMA's stale price. Test: a 15% move, the owner sold 12.5% below the market and the pusher made about 8 times the keeper share. | Fixed: an execution is refused once anything has changed the curve in its slot, so a push must hold across a slot boundary, open to arbitrage. Residual, documented: a party controlling consecutive slots; the loss is then the EMA's lag plus slippage on what the order sells, and pays only when the claim is a sizeable share of the pool. Test: a swap earlier in the slot refuses the execution. |
| NM-FO-02 | Medium (liveness) | On an oracle-guided market the order could not reinvest (`add_liquidity` got no oracle account) and SDK-built executions failed for every action. | Fixed: a third group of remaining accounts (`oracle_account_count`) is passed to the order's swaps and deposits; the SDK adds the market's oracle accounts. Test: the full fee-order run on an oracle-guided hLP market. |
| NM-FO-03 | Low | Interest that the side's cash cannot pay made Dusk's harvest pay nothing, which reverts, stalling the whole execution. | Fixed: a side is claimed only when a harvest would pay something (fees, or interest the side's cash covers). |
| NM-FO-04 | Low | The half-room guard read the market's mirrored breaker cap and the owed amount before Dusk accrues interest. | Fixed: the guard reads the governance cap Dusk meters against and the payable amount; the accrual inside the harvest can still make one claim take a little more than half (documented; no funds affected). |
| NM-FO-05 | Low | A reinvest has no fallback when Dusk refuses deposits (frozen vault, wiped curve, reduce-only, a bucket beyond the owner's slippage). | Accepted, documented: the execution waits and the fees stay claimable in Dusk; the owner can switch to convert or cancel. |
| FO-03 | Low (liveness) | Found by the Lean proofs of the fee-order arithmetic: the swap rounding allowance of eight coarse units fell short where a token has the market's full amount precision (12 or more decimals): Dusk then charges up to four atoms of settlement rounding per vault, not two. Proved case: two 18-decimal tokens at price 0.99 with both vaults active; the swap misses its minimum by one atom and the execution reverts. | Fixed: twelve units. Lean `FeeOrder.allowance_twelve` proves the allowance covers the fee, both vaults' settlement and the output floor at every price (with `allowance_covers`, generic in the unit count). |

Nemesis delta audit of the night's fixes (6cca9378..49262462, 2026-12-27): no Critical, High or Medium; F8, F5, NM-02 and the fee-order fixes confirmed complete, NM-01 complete except below.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| NM-D-01 | Low | A ramp step that reaches CPMM releases the recenter bucket before the shape change, so the oracle ceiling and its loss record are scaled by a ratio that includes the bucket: ceiling plus record ends up to +1.29% above the clean ceiling with a bucket of 30% of the quote reserve (guided markets, an operator-scheduled ramp, a held bucket). | Fixed (`5eb00162`) with the bucket release (PI-01): the release keeps the priced point, so the shape change refits the point the old shape priced and every record it rescales (ceiling, loss record, risk depths, protected floor) ends exactly where the same schedule leaves it without the bucket. `a_ramp_step_that_releases_a_bucket_rescales_depth_records_by_the_shape_alone` (buckets of 1%, 10% and 30% of the quote reserve): on the earlier code ceiling plus record passes the clean ceiling by 0.056%, 0.51% and 1.29%, and every record differs from the twin's. |
| NM-D-02 | Info | Any instruction touching the market earlier in the slot defers a fee order, price-free ones included, so at most one order runs per market per slot and a one-atom collateral donation can push an execution to the next slot. | Accepted, documented (liveness only). |
| NM-D-03 | Info | The fee-order doc said only a leader can hold a push across a slot boundary. | Fixed: any trader willing to carry one slot of arbitrage risk. |

### Formal verification findings (2026-12-27)

Findings of the formal verification package (checked against `6cca9378`),
fixed on the upgrade branch.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| F8 | Low | An hLP exit sells the borrowed atoms left after it repays its share of the debt, often one. Where one such atom is worth less than a curve unit of the vault's token, the curve quote pays nothing and refuses, so the exit and its preview reverted: 536 of 6,000 partial exits in a row (8.9%) with a 6-decimal token at 5e-8 SOL, 47 at 1e-6 SOL, 55 with a 9-decimal token at 1e-5 USDC; none in a META/USDC-like pool. One receipt fewer usually worked. | Fixed: a surplus sale that pays nothing counts as zero, so the pool keeps the atom, as it keeps every quote's floor, and the exit pays what it redeemed. The exiter gives up less than one curve unit of its token, which the payout's rounding to whole atoms already drops. A test sells one cheap atom in both directions and runs 400 partial exits in a row in the 5e-8 pool, each paying its preview; it fails on the earlier code. |
| F4 | Info | Four comments (the minimum concentrated fee, the minimum tail share, the fee check in the market configuration, a property test) said the 1 bps minimum fee covers every round trip across curve reconstruction once the smaller side holds 10^8 atoms. The property tests sample bands only up to a 5,000 bps core and a 10,000 bps fade. Re-measured on the current curve: in that range about 1.2 million random round trips near the band edges found no gain past the fee charged on both legs (largest excess without a fee 0.30 bps at 10^8 to 10^9 atoms, 0.017 bps above). On wider bands the package's case still gains: 1,178,105 in, 1,178,235 back without a fee (1.1 bps) and 1,178,116 with the fee on both legs, 11 atoms past it. Dust. | Corrected: each comment now states the sampled range and the measured excess on wider bands. No code change. |
| F5 | Low | On oracle-guided curves a point's coordinate is an interval that must hold the point. Where the reserve ratio (quote per base below 2^-56, about 1.4e-17) or the center's reciprocal (a center above 2^56 quote per base) rounds to a few Q56 units, their product spanned several bands; the band holding the point gave no positive root and was skipped, and the other bands' union was returned. The solver then accepted swaps that lose LP value (the package's case: 90% of the quote side for 17.8% more base), and mark reads used a price several hundred times too high. On 6,000 random guided curves, 177 low-center points missed their coordinate. No live market is oracle-guided, and markets launch between 1e-12 and 1e12 quote per base. | Fixed: when that product rounds down to zero, the coordinate takes the ratio as one exact 256-bit quotient (every other point is computed as before, so compute is unchanged at launchable prices), and a band whose root the interval cannot enclose is refused instead of skipped. On the same curves no coordinate misses its point, and 2,629 low-center points are computed where 1,413 were (the rest were refused before). A price below one Q56 unit of quote per base cannot be represented by the bounded mark, so reads there refuse rather than use a wrong price; whether exits there need another route is an owner question. Tests: the package's point holds its coordinate and its swap is refused, points at a center above 2^56 hold theirs (each fails on the earlier code), and the exact quotient matches arbitrary precision on 200,000 cases. |

### Promise test and VB-04 on the upgrade branch (2026-12-27)

The package's promise test (random swaps, liquidations through the pool, LP
exits and hLP entries and exits on the transition code, checked against what
holders are told) was re-run on `d12d8964`, 20,000 pools per seed. Seed 1
(normal pools) breaks nothing. Every row the earlier run left unexplained was
traced:

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| PT-3 | None | Seed 3 (full buckets): 6 of 22,964 liquidations that end in a loss cost a vault up to 0.40%, above the test's allowance of twice the loss over the debt side's reserve. | Test-model artefact. In each case the vault lost its exact srLP share of the loss at the program's own prices: after the yield it received, -0.019% to +0.0013% of the vault from that share. The same sale repaid in full costs it under 1e-7%. The allowance understates a vault's share where the vault owns most of the pool (srLP part 0.62 to 0.93 in three cases). No change. |
| PT-4 | None | Seed 4 (full buckets, nearly empty pools): holders of a vault lost more than 0.01% on 8 loss liquidations, 6 full repayments, 20 swaps and 3 other entries; the earlier code never broke the entries. | Test-model artefact. The vaults are dust, 65 to 511,000 atoms of value, so one atom can be 1.5%. A rebuild pays the part of an srLP share the vault cannot hold to its holders as yield, which the test's principal NAV leaves out. Counting it, each such action moved holders by -7.6 to +4.8 atoms of their token, and once by +33.5 atoms on a 511,000-atom vault (0.0066%); losses on large vaults equal their exact share. The earlier code made ordinary LPs carry this rounding (F6), so it never showed in entries. No change. |
| PT-4E | Low, open | Seed 4: 14 of 11,865 hLP entries got 94.3% to 99.9% of what they paid. All are in pools whose recenter buckets are 13 to 700 times the target reserve. The bucket premium is sized from the deposit before the hedge settles; the settlement then rounds the debt to whole borrowed atoms and mints a few srLP shares fewer than the premium paid for, and there each share claims up to 2,317 atoms of bucket. The pool's other holders keep the difference. Normal pools: 0 of 15,572. | Open: owner decision (price the premium on the shares received, or accept and document). |
| VB-04 | Low | Oracle-guided markets with compounding refused 0.3% to 0.7% of random swaps on rounding (`BrokenInvariant`). | Closed: compounding is removed. On `d12d8964` the original harness without compounding found no `BrokenInvariant` in 3,600 grid swaps (lambda 0, 0.5 and 0.9; with and without vaults and junior), 6.06 million swaps on fresh random guided markets (vaults, funding, frozen vaults, pools of 1e9 to 1e13 atoms) and 12.9 million on chained markets, 7.0 million of them with sizes down to one atom. The only refusals were 6 `InsufficientLiquidity` and 1 uncertified output. |

Exit refusals stay as before: 2 of 17,617 hLP exits in seed 4, both under 1,000 receipts (`HlpSettlementUnavailable`): a dust exit whose debt share rounds up past its claim and cannot buy the atom (an owner question).

### Price integrity findings (2026-12-27)

Found by the whole-transition price tests (`docs/PRICE_INTEGRITY.md`, section 8)
and, for NM-FIN-01 to NM-FIN-03, by the Nemesis audit of `f55fc7fd..8ef241e4`;
fixed or documented on the upgrade branch with the owner's chosen options.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| PI-01 | Low | The ramp step that reaches CPMM, and an operator controller update of a CPMM market, released the protected recenter bucket into the curve reserves and refitted there, so a one-sided bucket moved the executable price at a public, scheduled slot (99 bps for a bucket of 1% of a side, 10 bps at 0.1%) and arbitrage collected the jump from the LPs; retained surcharge became priced depth outside the center move it funds. | Fixed (`5eb00162`): `release_protected_recenter_reserves` keeps the priced point, so the bucket becomes LP principal as unpriced remainder and the depth refill prices it with trading fees; beside hLP vaults the point is scaled down its ray where the vaults' revalued claims leave less ordinary inventory (a 30% base vault and a 1% quote bucket: 0.23% less depth; the range is in NM-FIN-02), and the price still stays. Tests: `a_ramp_step_that_releases_the_bucket_keeps_the_price` (exact against the same schedule without the bucket), `ramp_steps_that_release_a_held_bucket_keep_the_price` (random markets), `a_release_beside_hlp_vaults_keeps_the_price`, `a_controller_update_that_releases_the_bucket_keeps_the_price`, `same_slot_hlp_quote_uses_published_price_after_bucket_release`; each fails on the earlier code. |
| PI-02 | Low | After an external flash close with a shortfall, a no-swap emergency write-off or a terminal close of the other vault, the hLP vaults rebuild only at the next swap. An hLP exit in between settled against the stale hedge and changed the ordinary inventory off the priced point's ray, and `withdraw_single_sided` kept the priced point only when the exit paid funding: spot -3.85e-7 on a quarter-vault exit in a state the random interleavings reached. A holder who is also the flash keeper could put the write-off and the exit in one transaction. | Fixed (`9c8b1b7d`): every hLP exit keeps the priced point (`keep_hlp_exit_pricing_point`) and refits before the vault records its NAV when the point is scaled down; all exit routes (delegate exit orders, protection redeem) reach it. The value the stale settlement moves to the exiting holder (6.9e-6 of the ordinary inventory in that state) stays as it is (owner's option). Tests: `an_hlp_exit_after_interleaved_losses_keeps_the_price` (fixture), `hlp_exits_before_the_rebuilding_swap_keep_the_price` (both vaults), and the random interleavings, which no longer skip this state; both deterministic tests fail on the earlier code (the point grows off its ray: +51,981 base atoms in the fixture's exit). |
| NM-FIN-01 | Low (pre-existing, 2.0.0) | With a recenter bucket held, an hLP vault on one side only and no unpriced remainder, an srLP entry moved the executable price. The entrant pays for its bucket slice by taking fewer shares, so the existing holders own the difference on both axes; the vault's slice on its borrowed asset is unhedged and `HlpCurveBasis::from_inventory` books it as vault equity at the reserve ratio, and `add_liquidity` kept the priced point only when a remainder existed. CPMM, 300k base vault on a 1M-a-side pool: +2.4 / +6.0 bps for entries of 10% / 50% of the pool at a bucket of 1% of a side, +23 / +59 bps at 10%, a quarter of that at 4x; the exit after it moved spot further (+0.3 to +36 bps). Permissionless; the entrant loses on every round trip, and a third party's arbitrage leg pays only at buckets of 10% of a side or more with entries the size of the pool. The deployed 2.0.0 code (`4956e99c`) has the same rule (read, not run). | Fixed (`41297b6f`): every srLP entry and exit beside an hLP vault keeps the priced point scaled by the ordinary owners (`share_move_pricing_point`, `scale_hlp_pricing_point`), as it already did with a remainder; the premium stays unpriced remainder until the depth refill returns it. Pools without vaults and without a remainder are unchanged, and what an entrant pays and receives is unchanged. Tests: `srlp_share_moves_beside_hlp_vaults_keep_the_price_while_a_bucket_is_held` (entries, exits, and the exit from the state the earlier entry left), `srlp_share_moves_keep_the_price_while_a_bucket_is_held` (random markets), `a_junior_seed_compound_beside_an_hlp_vault_keeps_the_price_while_a_bucket_is_held`; each fails on the earlier code (the seed compound by +23.1 bps, the random markets by up to 5.2 bps); `the_last_ordinary_srlp_exit_beside_hlp_vaults_is_never_refused` checks that no exit is refused. |
| NM-FIN-02 | Info | Beside hLP vaults a release can cut priced depth by far more than the single figure the docs quoted (0.23%). Against the same ramp to CPMM without the bucket, a bucket on a vault's opposite asset of 1%, 10%, 50% and 100% of that side's live reserve leaves x0.997, x0.973, x0.90 and x0.85 of the depth beside a 300k vault on a 1M-a-side pool (23% of srLP), and x0.994, x0.945, x0.80 and x0.70 beside 600k (37.5%); a bucket on a vault's own asset costs none. The spot is exact, ordinary srLP gets exactly its share of the bucket and nothing leaves the pool; risk depths fall with the depth (conservative). | Documented, no code change: the range is in `docs/PRICE_INTEGRITY.md` 8.1, `programs/dusk/CONCENTRATION.md` and the 2.1.0 release notes. |
| NM-FIN-03 | Info | Every exit keeps the price, so an hLP exit's sale of its vault's surplus of the borrowed asset (`settled_close_target_amount`) is a sale at the kept spot that moves no price, and the next exit sells at the same spot through a shallower curve. After a quote release beside a base vault, one full exit gets 0.970 / 0.739 / 0.539 of the vault's bucket share (300k vault and a 10% bucket, 300k and 100%, 600k and 100%), twenty exits 0.998 / 0.979 / 0.939; spot is unchanged, and depth after the twenty exits is x0.997 / x0.831 / x0.624. If the kept spot is stale against the market, small exits convert at the stale price without moving it. | Documented next to `docs/PRICE_INTEGRITY.md` 8.2, no code change: the conversion is fair at the kept spot and each holder's slippage limit protects it, splitting lowers depth until the refill returns it, and the amount is bounded by the vault's surplus, which only a release on its borrowed asset, a hedge a write-off left stale or its slice of an entrant's bucket premium creates and the next swap's rebuild exchanges at the mark. Superseded in 2.1.0 (LV-03): an exit now exchanges that surplus at the mark. |

### Nemesis audit of `763c416f..6cca9378` (2026-12-27)

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| NM-01 | Low | A curve shape change (an operator Concentration update or any ramp step) rescaled the oracle ceiling by the new tail over the old one but left its loss record in the old shape's units. After a write-off and a more concentrated shape, ceiling plus record passed the ceiling the same pool has without the loss (+0.47% from CPMM to 4x), so refill raises could lift the ceiling past its level before the losses; toward CPMM the record was too small and capacity could not fully recover. Oracle-guided markets only; no excess was realized in the audit's flows. | Fixed: the record is rescaled by the same tail ratio as the ceiling, rounding down, on the one writer that rescales the ceiling by shape. A test runs a write-off through three shape changes and through every step of a ramp, against the same pool without the loss: ceiling plus record never passes it, and the record equals its exact rescale; both parts fail on the earlier code. |
| NM-02 | Info | `compound_junior_seed` is permissionless and adds the junior seed's custody as liquidity. On a pool that awaits its first deposit after every LP left (no curve, the locked minimum only, junior empty), it was that first deposit: a native market relaunched at the custody's own ratio and the next depositor was priced pro rata, undoing the relaunch rule for that path. At stake: the seed's custody, which arbitrage could take. A guided market reverted. | Fixed: seed compounding is refused while the pool awaits its first deposit, as it already was before the first launch; the relaunch deposit is priced by itself. A test refuses it on an emptied pool and then relaunches at the depositor's own price; it fails on the earlier code. |
| NM-03 | Info | `extend_market` assumes an account with neither appended field (`hlp_funding_limit`, the ceiling loss record). An account extended by an earlier upgrade candidate that appended only the first is neither length, so it cannot extend or decode. Mainnet runs `4956e99c`, which has neither field, so the live market extends correctly. | Accepted, no code change: do not deploy an intermediate upgrade candidate to a cluster holding markets to keep (release runbook). |

### Liveness beside hLP vaults (2026-12-27)

Found while comparing the 2.1.0 candidate with the live 2.0.0 code; the
record is in `docs/PRICE_INTEGRITY.md` 8.5. Each fix has tests that fail
with it switched off.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| LV-01 | Medium (liveness) | A vault's srLP claim follows the reserves while its debt does not, so after a write-off, a flash close, a terminal close of the other vault, a bucket entry or a release it holds a residual of its borrowed token until the next swap rebuilds it at the mark. srLP exits paid pro rata took the part of the ordinary book that rebuild owed it; once too little ordinary srLP was left, the integrated curve state refused (`book_ordinary`, `InsufficientLiquidity`) and every swap and the remaining exit were refused until an srLP deposit of 15–20% of the pool. 48 of 96 states (terminal close and exits of 87.5–94% of ordinary srLP; write-off, a 10% bucket, a half-pool entry and exits of 98–99.9%; 1x, 4x, 50x); live 2.0.0 strands 8 of 96, since its exits moved the price toward the reserve ratio (1.00 to 0.30 on a CPMM), and `3b83a06e` kept the price (restoring only the old exit scaling gives 8 of 96 and spot moves up to 46x). One holder of about 88% (or 98%) of ordinary srLP could halt a market for the swap fees. | Fixed: srLP exits and entries beside a vault that is not frozen are priced against the ordinary book at the mark (`Market::ordinary_book`), with a frozen vault's shares among the owners and a vault's unpaid funding left with it; each is paid or charged what it would be after a dust swap (within 0.06 ppm), worth at the mark what a pro-rata share is worth. 0 of 120 exits strand; the token mix of a 10% exit moves by up to 12.9% after a terminal close, none in a market a swap rebuilt. Exits beside 33 minutes to a day of funding pass and keep their depth. Compute: see the release notes. |
| LV-02 | Low (liveness) | Also on live: after an external flash close beside both vaults, the exit of all remaining ordinary srLP was refused until any swap; beside two vaults with a thin ordinary inventory some exits and hLP exits still were, since the pricing inventory values a residual at the reserve ratio while the book values it at the mark, and an exit that would leave that inventory negative on an axis was refused. | Fixed (owner decision "rebuild first", 2026-12-27): an srLP move given the hLP prefix rebuilds the vaults at the mark before it moves (`rebuild_for_share_move`), as the next swap would, so the inventory and the book agree. The 72 exits that waited pass (spot unchanged; each paid what a dust swap first pays, within 0.001 ppm); the last exit after a flash close passes at 1x, 4x, 50x. Without the prefix the move is refused while a residual is pending (NM-R1). Tests: `share_moves_beside_a_stale_hedge_never_strand_the_market` (prefixed exits all pass, at least 300 of them after a rebuild), `the_last_ordinary_exit_after_an_external_flash_close_passes`; each fails with the rebuild switched off. |
| LV-03 | Low | An hLP exit sold its vault's residual on the curve from the kept point, so the same exit paid less than after a dust swap, which rebuilds the vault at the mark: 195 bps for half of the vault surviving a terminal close, 8.5 after a write-off and a bucket entry, 5.9 after a release, 1.6 after a flash close (worst of 1x/4x/50x, native and guided). The difference stayed with the remaining LPs. Supersedes the NM-FIN-03 behaviour. | Fixed: the exit exchanges its part of the residual with the other srLP at the mark, which leaves the ordinary book unchanged; on an oracle-guided market at the worse of the bounded and native marks (`hlp_exit_imbalance_is_capped_by_the_bounded_market_price` passes unchanged). Without an ordinary book (LV-04) it sells on the curve as before. Worst underpayment against a dust swap first over 888 exits: 0. `a_push_that_drains_the_cash_never_costs_a_vault_its_funding` now counts the rebuild leftovers paid to the holders' interest lane (a push and its return move 1 to 117 target atoms there; net -4 to +4 atoms). |
| LV-04 | Low (liveness) | Where the funding a vault owes exceeds the ordinary srLP's holding of its borrowed token (ordinary srLP at the locked minimum, or after exits of 99% with 5% of the debt owed), no rebuild can pay it: swaps and that vault's exits are refused, worse with time. A 300k base vault on a 1M-a-side pool owed 4,197,600 quote atoms after 50,000 slots and 34,264,800 after 400,000 (10% markup, 10% operator share); that funding had been credited 9.1% protocol, 9.1% operator, 40.9% junior (its seed when empty), 40.9% the ordinary lane (the locked minimum's, unclaimable). | Accepted with the owner, 2026-12-27; no program change. An srLP deposit of about the owed funding per side unblocks it (1x let the full exit through; the depositor's exit returned its value at the mark exactly); anyone can make it, and the holder can deposit, exit and withdraw in one transaction. A write-off instead would cut the protocol's share, keep the other credits and take the rest from LP principal, and the exit would still be refused. An SDK helper for the bundle is to follow. |
| LV-05 | Medium (liveness), pre-existing | A terminal close beside a surviving vault redistributes the closed vault's claim over the remaining srLP, so the survivor gets a residual the ordinary book must cover. Where the ordinary srLP share of the pool is low the book goes negative and swaps are refused after the close: two 300k vaults on a 1M-a-side pool, funding lifted until one froze, 4x and 50x: live at an ordinary share of 0.455, stranded at 0.294, 0.200 and 0.172, and the close itself refused at 0.143 and 0.077 (live 2.0.0: 84 of 144 closes stranded, 36 plain and 48 with an interest deficit; the flash close never strands). Exits during the freeze reach it too. Affects live 2.0.0. | Fixed (owner decisions "close only if safe" and "refuse only if flash can run", option C, 2026-12-27): the close rebuilds the survivor at the mark in the same instruction (`settle_after_terminal_close`; the instruction takes the hLP prefix), and freezes a survivor it leaves with negative equity. Where the other srLP still cannot pay that rebuild, or the loss would leave an interest deficit, the cash-free close is refused (`HlpCloseNeedsFlash`) only while a flash close could run on cash (pool cash of the target at least the vault's target claim, the flash close's own test); otherwise it closes as on 2.0.0, so some close always runs. Over the grid: 64 closes ran (each rebuilt the survivor, none left swaps refused or a residual pending), 72 left to a flash close that runs and leaves swaps live, 8 could not complete as before (the burn leaves no ordinary inventory; the flash close runs). With borrowers holding the target cash and ordinary srLP leaving during the freeze, some close runs at every step (144 states): the native close is refused while the flash close has the cash and runs again once it has not. Close compute: 184,850 CU with the survivor rebuilt (LiteSVM; 142,619 to 166,630 on the CPMM probe). Tests: `the_terminal_close_rebuilds_the_survivor_or_leaves_the_close_to_a_flash_close`, `a_close_always_runs_when_borrowers_hold_the_target_cash`, and the LiteSVM close test (refused without the prefix, rebuilds with it); each fails with its part switched off (the rebuild, the refusal, or the refusal made unconditional). |

**Exits during a freeze (recorded at the owner's request).** While a vault is frozen and before any close books its loss, srLP exits are paid the value before the loss: the frozen vault's unpaid debt is still a claim on the pool, and only the close writes it off. This is pre-existing on live 2.0.0, where exits are paid pro rata of the reserves in the same window, and is the design of freeze then close. Measured on a 1M-a-side pool with two 300k vaults, funding lifted 2x to 30x until the base vault froze (1x and 4x, ordinary srLP at 0.625 and 0.455 of the pool): on live 2.0.0 an srLP share is paid 2.0 during the freeze and 1.23 to 1.77 after the native close (which cancels the vault's unpaid interest and, from a 6x lift, winds the curve down); on 2.1.0 it is paid the same 2.0 during the freeze, and after the close 1.31 to 1.77 where the native close runs, or 1.0 where the native close would wind the curve down and the flash close runs instead (the flash buyer pays the borrowed asset and the curve stays live). Option C bounds the window: the cash-free close is refused only while a flash close could run, so whenever exits drain the target cash below the vault's target claim the native close runs again, and before that anyone can close by flash. The window closes as soon as any keeper sends either close; nothing in the program keeps it open.

### Nemesis audit of `8ef241e4..0827da58` (2026-12-27)

Full Nemesis run (Feynman, state inconsistency, fused) over the liveness
fixes. Each fix has tests that fail with it switched off.

| ID | Severity | Finding | Outcome |
| --- | --- | --- | --- |
| NM-R1 | Medium | An srLP round trip across a mark move (a guided report, a recenter or a ramp step bound by the next instruction), with no swap between, re-marked a pending vault residual in the round-tripper's favour: after a terminal close (residual 3.0% of the pool) and a 100 bps report, +1.91 bps of the pool for a 1x-pool round trip and +3.56 for 10x, paid 77% by the other ordinary srLP and 23% by the vaults; after a flash close +0.24 / +0.44 bps. Zero after a dust swap first and without vaults. | Fixed, option 1 ("refuse until a swap") decided by the owner 2026-12-27: while a residual is pending (a vault's claim on its borrowed token differs from its recorded leg by more than one share's claim and an atom), an srLP entry or exit without the hLP prefix is refused (`HlpRebuildAccountsRequired`) until any swap rebuilds; with the prefix it rebuilds first, and an entry that leaves a residual (beside a held bucket) rebuilds after itself. The junior seed compound and the junior archive follow the same rule; the leverage delegate's fee-order reinvest passes the prefix, and the SDK passes it everywhere (srLP moves, the deposit preview, protection orders, the terminal close, the junior builders). Over 3,312 round trips across reports of ±50 and ±200 bps, any mix of prefixed and unprefixed legs: none gains; 192 unprefixed moves refused beside a pending residual. Test: `srlp_round_trips_across_a_report_never_gain`; fails with the gate or the rebuild switched off. |
| NM-R2 | Low | An srLP entry beside an external write-off's shortfall grew the vault's gap past `write_off_recovery_exempt`, so the next swap supplying the borrowed token paid a recovery bonus out of the vault for the part the entry added (5.6e6 / 18.5e6 atoms for 1x / 10x entries, 0.018 / 0.065 bps of the pool). | Fixed by NM-R1's rule: the entry is refused without the prefix, and with it the rebuild settles the gap first and clears the exemption as a swap's rebuild does. Over 48 entries the next swap's bonus never grows. Test: `an_entry_beside_a_write_off_gap_earns_the_next_swap_no_recovery_bonus`; fails with the gate, the rebuild, or the exemption clearing switched off. |
| NM-I1 | Info (latent) | `ordinary_book` valued a vault's unpaid funding at a price of 1 when the integrated state carried no mark (every active vault's claim on its borrowed token equal to its indexed debt to the nad while funding is owed). Not reached by public moves. | Fixed: the book reads the mark from the curve when the state carries none. Test: `unpaid_funding_is_valued_at_the_mark_where_the_state_reads_none` (a pool at 150 quote per base); fails with the old valuation. |
| NM-I2 | Info | An srLP entry beside a residual could leave depth up to 3.5% below the owner share (x0.9653 after a terminal close, a 1x-pool entry). | Fixed with NM-R1: a prefixed entry rebuilds first, so the priced point keeps the owner share after terminal and flash closes; beside a held bucket it can end at most 1.19% below (50x, a 1x-pool entry after a write-off), which the depth refill returns. Measured over the stale-hedge states. |
| NM-I3 | Info | SDK hLP exit helper: its withdrawal floors could reject the withdrawal where a residual coexists with the LV-04 state (the exit's rebuild shifts the deposit's mix). | Fixed: the floors subtract the deposit's share of what the exit's rebuild can move (`hlpExitResidualAllowance`, at the spot, with the funding's accrual headroom). SDK test with a surplus, a shortfall and a frozen vault. |
| NM-I4 | Info | `previewMarket.srlp_exchange_rate_nad` stayed pro rata, so floors derived from it at tight slippage could revert exits beside a residual. | Fixed: the rate is the ordinary book per owner share where a book exists, which is what an exit given the hLP prefix pays. Test: `the_srlp_exchange_rate_is_what_a_prefixed_exit_pays` (within two atoms over the stale-hedge states); fails with the pro-rata rate. |

## Validation

The 2026-10-16 closeout passed the complete mandatory local CI sequence:

- Formatting, tracked-file hygiene, helper shape and required Clippy checks.
- 501 Dusk tests in each default/production profile and production library check;
  16 delegate tests and 1 faucet test.
- TypeScript, full Anchor/SBF program/fixture builds and clean build identity.
- 66 SDK tests and generated-interface consistency checks; vendored interfaces
  remain unchanged.
- 135 strict LiteSVM tests, no pending tests, 71/71 instruction coverage and the
  complete compute baseline required without increasing ceilings.

The full benchmark-feature suite also passes: **536 tests**.
The admitted-position regression reproduces 144 rows and asserts exact
reference/resource-delta invariance; it is now a focused CI step. The current
policy sweep covers 576 combinations. Hosted status for the prior runtime commit
was green; new-head hosted status is a separate check after push.

The 2026-10-17 documentation-only acceptance update passed all mandatory local
checks again: 501 Dusk tests in each profile, 16 delegate tests, 1 faucet test,
the focused EMA economic regression, full SBF builds and identity checks,
TypeScript, 66 SDK tests, and 135 strict LiteSVM tests with 71/71 instruction
coverage and the complete compute baseline. The 536-test benchmark result above
belongs to the preceding closeout; the focused benchmark regression was rerun
for this update. Evidence: `.audit/findings/pr45-287652-acceptance-20261017/`.

## Accepted #287652 tradeoff

**Superseded 2026-12-16** by "Losses never move the price" above: the
inventory/arbitrage risk accepted here came from the write-off moving the
price, which it no longer does.

The user accepted residual inventory/arbitrage risk on 2026-10-17 after reviewing
current fees, concentration, hLP, trading costs and final pool value. V1 shared the
inventory-settlement mechanism; equal profitability or safety across versions is
not established. The [acceptance record](calibration/EMA_SETTLEMENT_CLOSEOUT.md)
retains the 156.182-token example, insurance/write-off explanation and evidence
limits. No runtime/SDK/interface change or new insurance mandate is introduced.
The 2026-10-16 review is not relabeled as a new audit.

## Still open

1. **Operational follow-through:** authorized program/keeper rollout, live target
   validation, and remaining UI/indexer/VOB consumers. Passing tests/docs PRs do
   not establish deployment or compatibility of every downstream consumer.
2. **Coverage limit:** ordinary-eligible positions above the emergency threshold
   can remain unfilled in finite sampling. The current sweep has no emergency-
   eligible residuals, but is not proof of universal or timely cleanup.
3. **Depth refill oracle ceiling (DR2-06):** deferred to the stored-cap upgrade,
   a market layout change to bundle with the next one.
   *2026-12-27:* implemented in release 2.1.0: `Market::oracle_ceiling_loss`
   records what losses took from the ceiling, a refill step raises the ceiling by
   at most that record, and `extend_market` appends the field at zero (NM-01
   above covers its shape rescale). Release notes:
   [docs/releases/2.1.0.md](releases/2.1.0.md).

No merge, program upgrade, live keeper launch or package publication is performed
by this closeout. No production account migration is assumed.
