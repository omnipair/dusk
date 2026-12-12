# Liquidation close factor — 2026-12-08

**Status: current.** Decided with the user on 2026-12-08. This replaces the
MM + 2 point recovery target, the first-recovery proof (DUSK-018), the ordinary
flash full-close certificate and the emergency AMM recovery certificate. Older
records ([decisions](LIQUIDATION_DECISIONS.md),
[flash contract](FLASH_LIQUIDATION_CONTRACT.md),
[health-only liquidation](HEALTH_ONLY_LIQUIDATION.md)) are historical where they
describe recovery targets, discount searches or proofs.

## Rules

Eligibility is unchanged: a position is liquidatable when its symmetric-EMA
equity is at or below its maintenance margin. Since 2026-12-09 the emergency
AMM path is the write-off for positions insolvent at the EMA price only, and
has no partials ([decision](LIQUIDATION_DECISIONS.md#2026-12-09-emergency-settlement-writes-off-insolvent-positions-only-nemesis-r2-lev-01), Nemesis
R2-LEV-01).

| Path | Partial | Full close allowed when |
|---|---|---|
| Flash (`preview_flash_liquidation`, `begin_flash_liquidation`) | Burns at most half the position's debt shares. A larger `max_repayment` is clamped. Executes at the ramp discount and must improve health. | The position is EMA-insolvent, or the half-debt partial at the ramp discount cannot improve health (or would take all the collateral). |
| Emergency write-off (`preview_emergency_liquidation`, `emergency_liquidation`) | None: `full = false` is rejected with `InvalidArgument`. | Only, and always, when the position is EMA-insolvent; a solvent position is rejected with `PositionNotLiquidatable`. |

- The cap is `liquidation_close_factor_cap(amount)`: `LIQUIDATION_CLOSE_FACTOR_BPS`
  (5,000, already an IDL constant) of the amount, rounded down, and never all of
  it. A one-share position has no partial; its full close is allowed.
- The ramp discount is unchanged: `50 + floor(450 × p)` bps with
  `p = clamp(1 − e/m, 0, 1)`. Partials no longer search lower discounts.
- "Improves health" means debt per unit of collateral value falls, judged with
  maintenance held at the position's starting rate. A leverage position's
  tiered rate (7%, 12%, 17% bands) falls as its collateral shrinks, but that
  drop does not count: otherwise a half fill that raises debt per collateral
  could pass, refuse the full close, and end in bad debt that an immediate full
  close avoids (Nemesis CF-01). The quote's `health_after` still reports the
  real, lower rate. Borrow positions keep their stored rate, so nothing changes
  for them.
- Errors: a partial that does not improve health rejects with
  `LiquidationDoesNotImproveHealth`. A flash full close refused because the
  partial still helps, and a flash partial on a one-share position, reject
  with `LiquidationRepayTooLarge`. Keepers should try
  the full close after any refused partial, whatever the error.
- An insolvent position closes in full without quoting the partial, so no
  error in that quote can block it.
- The flash full close no longer requires the 70%-of-maintenance gate. Keeping
  it would leave positions with low maintenance (below about 6.7%) stuck between
  a partial that cannot help and a full close that is not allowed.

## When a partial helps

A flash fill that repays `R` takes collateral worth `R × 1.03 / (1 − d)`.
It raises the collateral-to-debt ratio only while that ratio exceeds
`k = 1.03 / (1 − d)`, which is the same as equity above `(3% + d) / 1.03` of
collateral value. The size of the fill does not change the answer, apart from
rounding. With the ramp discount, the line sits at
`e* = 0.08 / (1.03 + 0.045 / m)`:

| Maintenance | Partials help above | Below that |
|---|---|---|
| 5% | 4.15% equity | full close |
| 7% | 4.78% equity | full close |
| 10% | 5.41% equity | full close |
| 15% | 6.02% equity | full close |

At 7% maintenance (continuous model):

| Equity at liquidation | Old rule (first fill reaching MM + 2) | Close factor |
|---|---|---|
| 6.9% | one fill of 39% of the debt | one 50% fill, ends at 10.1% |
| 6.0% | one fill of 62% | one 50% fill, ends at 7.9% |
| 5.0% | one fill of 92% | three fills (5.4% → 6.3% → 8.6%), 13% of the position left |
| 4.83% | one fill near 100% | four fills, 6% of the position left |
| 4.78% or less | full close | full close |

## Why

1. **Compute.** The first-recovery proof bisected every smaller burn. Measured
   in CI run 47988459452 (PR #137, closed), the exact recovery fill of a $1M
   position (10^12 debt atoms) cost 1,372,041 CU for begin, payment and settle:
   under Solana's 1,400,000 but over the repository's 1,355,000 guard, with
   about 190k CU more for every 1,000× more atoms. Begin and settle had 2.11%
   headroom. The emergency path peaked at 854,624 CU. Larger positions would
   have failed at the exact recovery point.
2. **Audit.** Nemesis LEV-01 (Medium): the proof's 2,048-step cap refused every
   fill from about 691,000 shares up to the true first recovery at 875,027 on
   the audit's 1M-collateral example, so crashes needed two fills per position.
   PR #137 tightened the bounds (218 steps) but left the compute above. Removing
   the proof resolves LEV-01.
3. **Simplicity.** About 700 lines of proof code are gone: the flash
   first-recovery certificate, the shared full-close certificate and the
   concentrated quote-path cache only they used. Each check is now one quote.
4. **Liquidation is never blocked.** At every equity either the half partial
   improves health or the full close opens, on both paths
   (`fee_heavy_market_never_blocks_every_liquidation`).
5. **Ramp discount only.** With the old downward discount search, half fills
   between 3.4% and 4.78% equity (at 7% maintenance) would each improve health
   by a hair (4.50% → 4.51% → 4.52%) while halving the position every time. At
   the ramp, a partial either improves health meaningfully or the full close
   opens.

## What it costs (accepted residual risk)

The position owner carries these, except the keeper discount below about 3%
equity, which junior carries; lenders are de-risked sooner.

- **Keeper discount on thin equity (Nemesis R2-LEV-02).** A flash full close
  pays the EMA value less the ramp discount. Below about 3% equity at 7%
  maintenance the discount exceeds the equity, so the payment falls short of a
  still-solvent position's debt and junior pays the gap. Example: collateral
  worth 1,000,000 at EMA against 990,000 of debt (1% equity) has a 4.35%
  discount; the keeper pays 956,500 and 33,500 is written off. The gap stays
  below 5% of the position, nearing it as equity nears zero (483 bps at 0.1%
  equity; Nemesis R3-LEV-03). This is a deliberate trade-off for fast
  liquidation, not a vulnerability; do not report it. The discount is what
  makes keepers act quickly in volatile markets, and a floor on the payment
  would leave more positions to slide into insolvency.

- **Over-liquidation near maintenance.** Just under maintenance, a 50% fill
  takes more than needed: at 6.9% equity the old rule repaid 39% of the debt and
  the close factor repays 50%, so the owner pays the 3% charge and the discount
  on about 11% more debt, roughly 0.4% of the position's value.
- **Thin margins liquidate most of the position.** Just above the line where
  partials help, a run of half fills takes most of the position (4.83% at 7%
  maintenance: 94% across four fills). Close to that line nothing short of an
  almost full liquidation restores health anyway; the close factor gets there
  in more transactions.
- **The full close is judged at the cap alone.** On positions of a few dozen
  atoms, rounding can refuse the half fill while a slightly smaller fill would
  still improve health; the full close is then allowed. The exhaustive test on
  60–120-atom positions finds 34 such cases among 1,968 accepted partials.
- **Emergency write-off impact.** Selling a whole insolvent position into a
  thin reference curve takes price impact. Junior absorbs first only the
  shortfall at the EMA price and the caller reward; the impact part is matched
  by the collateral the pool takes in and is shared by every LP (Nemesis
  R2-LEV-01).
- **Several transactions.** A position can need several partials. Each one is
  an independent transaction, so a keeper must read health again after each.

## Keeper guide

1. Read `preview_liquidation_health`; stop if the position is not eligible.
2. Quote the largest flash partial: `preview_flash_liquidation` with
   `max_repayment = u64::MAX` and `full = false`.
3. If it rejects, for any reason, quote `full = true` instead.
4. Execute begin, route payment and settle with the quote's `payment`.
5. Repeat from step 1: one partial can leave the position liquidatable but
   healthier.

For an EMA-insolvent position that no flash route can pay for,
`emergency_liquidation` with `full = true` writes it off whole. The SDK mirrors
the cap as `liquidationCloseFactorCap` and the constant as
`LIQUIDATION_POLICY.closeFactorBps`; `recoveryBufferBps` and
`liquidationHealth(...).recoveryTargetReached` were removed. Always build from
the on-chain previews.

`preview_borrow_position` reports, per debt side, `max_repay_amount`: the
repayment of the flash liquidation the position allows now. That is the full
close's repayment when a full close is allowed (below the debt when the
collateral cannot cover it), otherwise the close-factor partial's, and zero when
the position cannot be liquidated. Before Nemesis CF-05 it reported the legacy
lending rule (restore to the floor, half the debt rounded up, whole debt near
dust), which the program no longer executes.

## Interface and layout

No account layout, event, instruction or argument type changed, so no migration
is needed. `LiquidationSession` still lives only from begin to settle in one
transaction, and positions keep `active_liquidation_session`. The
`max_repayment` and `collateral_debit` argument docs (IDL docs only) now state
the cap, and so does the `max_repay_amount` preview field (CF-05). A
recovery-target sizing could return later as code only. The proof code is in
the history of `combine-ema-and-hlp-fixes` at `e1c86cf2`, and the LEV-01 bounds
are on the closed PR #137's branch `fix/lev-01-ramp-recovery-bound`.

Removed from the program: `proves_partial_bound`, `require_first_flash_recovery`,
`partial_flash_discount`, `ConcentratedQuotePath`,
`LiquidationHealth::recovered`, `LIQUIDATION_RECOVERY_BUFFER_BPS`, and the
health cache in `LiquidationReads`. `quote_flash_liquidation` no longer takes the
clock: its discount depends on health alone.

## Tests

Native (`programs/dusk/src/tests/transitions`):

- `full_close_is_allowed_exactly_when_the_close_factor_partial_cannot_help`:
  flash and emergency, across scales, swap fees, fee modes, a token transfer fee
  and maintenance bands; every accepted partial lowers debt per collateral.
- `partials_stay_within_the_close_factor_at_the_ramp_discount`: exhaustive over
  60–120-atom positions.
- `concentrated_emergency_write_off_opens_at_ema_insolvency`: amplified curves,
  fee modes, taxed collateral and a fractional borrow index.
- `tiered_maintenance_drop_does_not_count_as_improvement`: the CF-01 case, a
  1M-collateral position at 4% equity and 13.67% tiered maintenance, closes in
  full at once through flash; emergency settlement refuses it while solvent.
- `emergency_writes_off_insolvent_positions_whole_only`,
  `emergency_write_off_needs_ema_insolvency_on_both_ledgers`,
  `emergency_write_off_books_junior_only_the_ema_shortfall` (R2-LEV-01),
  `fee_heavy_market_never_blocks_every_liquidation`,
  `positive_equity_full_close_works_at_raw_token_scale`,
  `close_factor_cap_is_half_rounded_down_and_never_everything`.
- `position_preview_repayment_cap_is_the_executable_flash_liquidation`
  (`programs/dusk/src/tests/instructions/preview.rs`, CF-05): from healthy
  through partial-only to full-close states, the borrow preview reports the
  repayment the flash quote executes. The legacy rule disagreed in 172 of the
  176 liquidatable cases.

SDK: `close-factor cap mirrors the program` in `scripts/check-liquidation.js`.
