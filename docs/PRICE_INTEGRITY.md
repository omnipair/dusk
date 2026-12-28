# Price integrity

The [current replay](VERIFICATION_RESOLUTION.md) applies the owner's verified rounding rule.
All 246 verified-charge and 246 equal-net tests pass. The original fixed-gross comparison
remains a diagnostic. It reports two changes from divergence fee rounding and the vault's
settlement contribution. The independent checks reject unexplained improvements.
The [previous review](VERIFICATION_CLOSEOUT.md) explains the share-scaling proof,
integer constant-product proceeds and all three historical examples.
The original whole-instruction scope follows.

What every instruction may do to the executable price and depth, why, and how
much of that is proved, bounded, tested or only assumed. Written against
`6cca9378`; the tests are in
`programs/dusk/src/tests/transitions/price_integrity.rs`.

Omnipair v1 was drained because a write-off moved the executable price, and a
caller could trade the jump back in the same transaction. Dusk decided on
16 December 2026 that no write-off, close or rescue moves the executable price
or adds depth (AGENTS.md, "Risk Design Principles"; `programs/dusk/README.md`,
"Losses never move the price"). The components that implement it were proved
or tested one by one; this document states the property for whole
transitions and checks it there.

## 1. The property

### 1.1 What the executable price is

All amounts below are curve coordinates in nad: internal units of a
trillionth of a token (`Market::normalize_amount`; one atom of a token with
`d` decimals is `10^(12-d)` nad).

The executable state of a live market is `E = (P, c, θ, R)`:

- `P`, the priced point, `Market::ordinary_curve_point_nad`: the ordinary
  inventory (each side's `MarketSide::curve_reserve` =
  `live_reserve + funding_recognized + deficit - credited - protocol_unpaid`,
  less the hLP vaults' claims and borrowed legs, `HlpCurveBasis`, and a frozen
  vault's carve-out, `frozen_adjusted_inventory`), shifted by the unpriced
  remainder `hlp_funding_{base,quote}_pricing_offset_nad` (never positive);
- `c`, the curve center `amm.center_price_e18`;
- `θ`, the shape `ConcentratedCurveParameters` (peak amplification, core and
  fade widths);
- `R`, on an oracle-guided market, the bound report `O`, weight `λ` and cap
  `M` (`RuntimePricing`, `BoundedOracleCurve`: `P = N·exp(clamp(λ·ln(O/N),
  ±ln M))` with `N` the native spot).

The stored curve is the fit of `P` at `c` in shape `θ`
(`amm.concentrated_curve_cache`). From it:

- the marginal price `p(E)`, `Market::current_concentrated_spot_prices_e18`,
  both directions;
- the quote function `Q(E, φ, dir, s)`: the output of a trade of size `s`
  (`SwapRequest::prepare(..).quote.amount_out`), which also reads `φ`, the fee
  state (base fee, dynamic surcharges, launch schedule) and the hLP book the
  trade re-hedges. Depth is `Q` at finite `s`. The hLP vaults are not
  trader-visible depth (`programs/dusk/README.md`, "Swaps And Rebalancing"):
  the curve is fitted at the ordinary point only.

Risk observations are separate state: the price EMAs (`risk.*_price_ema_e18`,
`amm.price_ema_e18`), the last marginal observation (`risk.cached_spot_*`,
`last_marginal_observation_e18`), the depth EMA and admission depth, and on
guided markets the recognized-depth ceiling (`oracle.recognized_tail_liquidity`,
`oracle_ceiling_loss`).

### 1.2 Frame classes

Every state-changing instruction is a composition of transitions, each in one
of five classes. Section 4 assigns every instruction; section 5 every
internal transition.

| Class | Name | `P` | `c, θ, R` | `p` | `Q` (depth) |
|---|---|---|---|---|---|
| A | Accounting only | kept exactly, except interest-recognition drift of an atom or two written off (3) | kept | kept exactly; a transition that refits reads another fit of the same point (within `REFIT_E18`, 3) | kept exactly, or within the refit read; a trade larger than the output side's cash stops quoting (cash is not depth) |
| S | Share move (srLP entry/exit) | scaled by the ordinary owners, `P·n'/n`, within the inventory left (`scale_hlp_pricing_point`); with no hLP vault and no remainder, the reserves on their own ray (2.2) | kept | kept within the rounding allowance | grows on entry, shrinks on exit |
| K | Kept point (losses, rescues, hLP accounting) | the point at entry, shrunk down its own ray only as far as the inventory left requires (`within_inventory`); never up | kept | kept within the rounding allowance | never grows (guided markets: the exact curve output never grows; the certified quote within its certification slack) |
| M | Authorized mover | the modeled endpoint of the event (section 2.5) | as modeled | as modeled | as modeled |
| N | No market price state | not written | not written | not written | not written |

A refused transition writes nothing (every multi-step transition restores its
snapshot on error: `advance_concentration_ramp`,
`execute_parameter_updates_inner`, the swap's prepare/apply split).

### 1.3 End to end

For any sequence of instructions on a market, the executable price moves only
at movers, each to its modeled endpoint; depth grows only at srLP entries,
depth refill steps (funded by fees), recenters that deploy the protected
bucket, and ramp steps; and no write-off, close or rescue moves `p` or grows
`P` beyond the rounding allowance. Section 7 states this as a Lean proof
obligation and lists what is proved of it.

## 2. Classes in detail

### 2.1 Accounting only (A)

`curve_reserve` is `live + funding_recognized + deficit - credited -
protocol_unpaid`. Each accounting transition moves these terms by offsetting
amounts in the same atoms, so `P` does not move at all:

- interest accrual adds the indexed interest to `live_reserve` and credits the
  same amount to `credited` and `protocol_unpaid`; hLP funding is recognized
  into `funding_recognized` and credited alike (`accrue_side`, `recognize`,
  `credit_interest`; README "Core Invariants": "Interest credited at accrual
  offsets the receivable it creates");
- a borrow moves cash only; debt-share rounding can put the new debt an atom
  above its principal, which `recognize_interest` books as interest at once
  (`borrow_with_market_fees`);
- a repayment adds the cash and removes the debt it repays from
  `live_reserve`; the interest paid leaves `public_recognized`, and the
  protocol share moves from cash to `protocol_pending` (`settle_public_debt`,
  `settle_removed_interest`);
- a claim pays credited interest from cash: `cash`, `live` and `credited` fall
  together (`MarketSide::pay_interest`);
- protocol booking, outflow meters, referral and auction liabilities, junior
  lanes and direct srLP burns (forfeited supply) do not touch these terms.

The executable quote is then the same function. One exception: recognition
writes off share-burn drift of "an atom or two" (`recognize`) as a pool loss
without a kept point, so a family that recognizes interest can move `P` by
that much. Tested: the point exactly for every family, up to that drift
where interest is recognized (seen once in 7 × 120 random markets: 0.92 quote
atoms on a repayment); the spot and every probe quote exactly where
the transition keeps the stored curve, and within the refit read where it
refits a curve a swap left (a swap stores its quote's own cache, a later
refit at the same point reads within `REFIT_E18`); guided quotes start from
a fresh runtime (8.4).

### 2.2 Share moves (S)

An srLP entry charges `ceil(R·Δs/S)` of each side (`reserve_for_srlp_mint_ceil`)
and an exit pays `floor(R·Δs/S)` (`ReserveShares::reserve_for_burn`). Beside a
vault that is not frozen and holds srLP, both are priced against the ordinary
book `B` at the mark instead (`Market::ordinary_book`; 8.5): an entry charges
`ceil(B·Δs/n)` and an exit pays `floor(B·Δs/n)`, `n` the shares that own the
book. With no
hLP vault and no unpriced remainder `P` is the reserves, which a share move
scales on their own ray to within one atom per axis: by the owners, and on an
entry while a recenter bucket is held by the reserves it charges, which
include the entrant's bucket premium, so depth grows by the premium too.
Beside an hLP vault, or with a remainder, `scale_hlp_pricing_point` scales
the priced point by the ordinary owners (`n'/n`, one floored nad) and keeps it
within the inventory left (`within_inventory`): never above `P·n'/n`, and on
its ray (`share_move_pricing_point`). Beside a vault the ordinary inventory
does not follow the owners: the vault's claims follow the reserves on both
axes while its borrowed leg does not, and the hLP split books what the move
adds to or leaves in the vault's opposite claim (its slice of an entrant's
bucket premium, or a hedge a write-off left stale) as vault equity at the
reserve ratio, off the owners' ray (8.3). The premium and the charge's
rounding then stay unpriced remainder until the depth refill returns them. An
exit can leave the scaled point short of the inventory when an hLP vault's
borrowed leg, which does not scale with the owners, holds part of an axis;
the point then shrinks down its own ray (price kept, depth lower). The book
values a vault's residual at the mark while that inventory values it at the
reserve ratio; a move beside a pending residual rebuilds the vaults first
(given the hLP prefix; without it the move is refused until a swap), so the
two agree when it moves. An entry beside a held bucket, which leaves a
residual and rebuilds after itself, can still end short of the owner-scaled
point (at most 1.19% in the stale-hedge tests; 8.5).

The first deposit and the `MIN_LIQUIDITY` reset have no price before or after
respectively (section 6).

### 2.3 Kept point (K)

Every loss path keeps one point (README, "Losses never move the price"):

| Path | Point kept | Code |
|---|---|---|
| Emergency (EMA inventory) settlement | the priced point before the whole settlement | `PreparedSwap::apply_with_depth_refill` (`inventory_settlement`), `apply_leverage_socialized_loss`, `checkpoint_amm_socialized_loss_raw` |
| Liquidation sold through the curve | the trade's own endpoint | `apply_with_depth_refill` (`SettleLiquidation { full: true }` takes `final_ordinary_point_nad`) |
| External flash close with a shortfall | the point at entry | `settle_flash_recovery` → `finalize_amm_socialized_loss_and_observe_risk` |
| Native terminal hLP close | the point at entry | `HlpTerminalWaterfallPlan::consume` (`pricing_point_before_loss`, `rebase_concentrated_curve_after_terminal_hlp_loss`), then `close_insolvent_hlp` |
| Full hLP flash close | the point at entry | `settle_terminal_hlp_flash` |
| Partial flash rescue of a frozen vault | the point at settle | `settle_hlp_flash_recovery` (`preserve_hlp_pricing_point(pre)`) |
| Freezing a negative vault | the price (`freeze_hlp_vault_from_basis`) | `freeze_negative_hlp_vaults` |
| hLP entry, exit and funding settlement | the point before | `ConcentratedHlpTransition::install` (`with_pricing_point`), `withdraw_single_sided` (`keep_hlp_exit_pricing_point`, on every exit), `settle_hlp_funding` |
| Recenter bucket release (ramp step to CPMM, controller update of a CPMM market) | the point before | `release_protected_recenter_reserves` (`preserve_hlp_pricing_point`) |

`ConcentratedCurvePoint::within_inventory` returns the point if the inventory
backs it, else the point on its own ray where the inventory runs out (the
scaled coordinate floored); it never scales up. `PricingPoint` can only be
made by `pricing_point_before_loss` or a trade endpoint, so the inventory
cannot be kept by mistake. Interest-recognition drift of an atom or two
(`recognize`: "an atom or two of share-burn drift ... written off") is
absorbed without a kept point and moves `P` by at most those atoms; it is
inside the allowance.

hLP entry, exit and funding settlement are in this class, not S: they do not
change the ordinary owners, they re-hedge the vaults at the mark (a
zero-slippage exchange between the vaults and the ordinary inventory) and pay
accrued funding, and the priced point is kept within the inventory that
leaves. Measured: an hLP entry that settled about two days of funding shrank
the ordinary point by 1e-6 and left 66 quote atoms unpriced, price
unchanged. An exit keeps the point whether or not it pays funding, so an
exit while an external write-off's vault rebuild is still pending keeps the
price too (8.2, fixed). Since 2.1.0 an exit also exchanges its part of its vault's residual
with the other srLP at the mark, as the rebuild would, instead of selling it
on the curve (8.5).

### 2.4 Authorized movers (M)

| Mover | Modeled endpoint | Authorized by |
|---|---|---|
| Spot swap | `p` = the quote's `reserve_end_price_e18`; the stored curve is the quote's cache at the endpoint or the fit there; the rest of a trade continues along the same curve | the trader's input, per curve (README "Swaps And Rebalancing") |
| Depth refill step | the fee asset's remainder smaller by `min(remainder, base fee / 2, LPs' kept share of the base fee)`, the other axis and the inventory unchanged, the curve refit at the same center | the trade's own base fee (AGENTS.md, depth refill, 2026-12-22; README "Depth refill") |
| Liquidation sold through the curve | the same sale as a plain swap, then K at its endpoint | the keeper's collateral sale |
| Leverage open, increase, decrease, close | the borrow or repayment (A) and the spot sale of the notional or collateral slice (as the same plain swap), then the refill step last (`refill_depth_after_trade`) | the trader's trade |
| Recenter | `c'` = the controller's step toward `clamp(EMA, c, spot)` by `max(adjustment step, distance/5)`; `P` unchanged (or grown by the deployed bucket); curve = fit(`P`, `c'`) | funded protected profit or bucket (`advance_one_concentrated_controller_target`, `recenter_is_funded`) |
| Ramp step | `θ'` = the scheduled candidate at the step slot; `P`, `c` unchanged; curve = fit(`P`, `c`, `θ'`); `funded_reserve_value` not lower | the operator's announced ramp (`advance_concentration_ramp`, "An announced shape ramp may reprice unchanged inventory") |
| Oracle report (guided) | `P`, `c`, `θ` unchanged; `p' = p·(O'/O)^λ` inside the clamp | the authenticated report (`bind_oracle`) |

### 2.5 Who may gain

- A and K transitions create no arbitrage: price and depth do not grow.
  Losses pay only their documented parties: the emergency caller's reward
  (at most 1% of the sale, README), the flash keeper's discount (0.5% to 5%),
  the terminal close's bounty. Junior absorbs first.
- S: the entrant pays the current value, the bucket included
  (`preview_add_liquidity`); rounding favors the pool.
- M: a swap's trader pays fees; a refill step hands the next trader at most
  its own size and the trade that funded it paid at least twice that
  (`Dusk.Refill.Traded.trader_pays`); a recenter or ramp step reprices
  unchanged inventory and arbitrage collects the move, paid for by the funded
  budget; a report moves the guided mark, which arbitrage follows.

## 3. Rounding allowance

Derived from the arithmetic of each transition, in curve coordinates; the
price and quote allowances follow from it.

**Coordinates.** Reserves move in whole atoms; the curve runs in nad.

| Transition | Allowance on `P`, per axis | Steps |
|---|---|---|
| A | 0; families that recognize interest (accrual, borrow, repayments, claims, seed funding): 2 atoms of each asset | offsetting terms of `curve_reserve`, all in the same atoms (2.1); recognition writes off share-burn drift of "an atom or two" without a kept point (`recognize`) |
| S, no hLP vault | 1 atom + 4 nad | the ceiled charge or floored payout (1 atom); `scale_hlp_pricing_point`'s floored scale (1 nad) and `within_inventory`'s floor (1 nad) |
| K, no hLP vault | 1 nad | `within_inventory` floors the scaled coordinate |
| S or K with hLP vaults | 3 atoms of the axis' asset + 2 atoms of the other at the mark | the vault rebuild settles shares, debt and live legs in whole atoms of each asset (1 + 1); an entry or exit rounds the holder's payout or charge and the vault's claim on the burned shares on the target axis (2) and the debt share on the borrowed axis (1). The ordinary point is the inventory less those claims, so their rounding lands on either axis |
| Swap, remainder, no hLP | output axis: at most 1 output atom more unpriced; input axis: at most the input that buys one output atom at the end price | the quote floors the output to atoms; the curve endpoint pays exactly that output. The settled spot is then within one output atom over the output coordinate of the quoted end, plus the refit read |

**Price.** At fixed `c` and `θ` every shape is homogeneous in its reserves, so
the spot is a function of the ratio `y/x`; its elasticity with respect to the
ratio is at most one (the reserves of a sum of constant-product positions,
tail and bands, satisfy `d ln(y/x) / d ln p >= 1`). A point error `(δx, δy)`
therefore moves the spot by at most `δx/x + δy/y`, plus two units of the spot
read's floor. On guided markets the native spot enters with weight `1 - λ`,
so the same bound holds.

A refit of the same point at another scale reads the spot through the
solver's rounding: up to `1e-8` relative measured (8e-9 on a 4x curve,
`losses_keep_price.rs`; at most 1.8e-9 across about 10,000 swaps and
refits here). This bound (`REFIT_E18`) is measured, not derived. A swap
that leaves an unpriced remainder adds one output atom over the output
coordinate (the floored fraction stays unpriced), up to 1.0e-8 seen on
small coordinates.

**Quotes.** A trade's output moves by at most the output-axis error plus the
input-axis error at the start price, plus one atom of the output floor. Two
further per-trade charges are not price:

- the hLP settlement rounding the trader pays first (`trade_rounding`, in
  input atoms, net of the vaults' own fee share; it depends on the vault state
  and on the junior income share): allowed as its difference at the start
  price plus one atom;
- the guided certificate: `BoundedOracleCurve::solve_output` returns the
  first output whose invariant excess is certified nonnegative once the Newton
  correction is within `refinement_radius` quanta, the larger of the
  certificate's interval width times `y + P·x` (plus two quanta) and a 1e-10
  share of the output inventory. The width is bounded by the integration
  error `ERROR_Q56` (1e-9), so the allowance is `(y + P·x) / 10^9` output
  atoms plus three. A shallower curve can certify closer to its exact output,
  so a certified quote can rise by up to this slack while the exact output
  falls. Measured on CPMM-native guided curves against the closed-form guided
  invariant `y^λ + (O·x)^λ = C`: slack 16 atoms on a 1e7 trade before a
  write-off, 0.9 after; the exact output always fell
  (`guided_losses_never_raise_the_exact_output`).

## 4. Matrix: every instruction

Columns: the transition path (`programs/dusk/src`), the class, then the
permitted effect on price and depth (P), reserves and debt (R), risk
observations (O), who may gain (G), and the evidence. Shared steps: AMI
(`accrue_market_interest`, class A), UPD (`Market::update_at_slot`: accrual,
AMM clock, freezing negative vaults (K), hLP checkpoint and a risk
observation at the unchanged spot), UPD-LC (UPD after the slot's ramp attempt
and controller decision), PREP (`SwapRequest::prepare_with_cash_policy`:
accrual, ramp attempt, controller decision, distress freeze), BIND (report
binding: native markets nothing; guided markets the oracle mover).

The ramp attempt and controller decision that PREP and UPD-LC run first are
movers with their own rows (M-ramp, M-recenter); they decide once per slot.

| # | Instruction | Path | Class | P | R | O | G | Evidence |
|---|---|---|---|---|---|---|---|---|
| 1 | update_lp_metadata | market/update_lp_metadata.rs | N | — | — | — | — | code reading |
| 2 | burn_retired_junior | liquidity/tranches/burn_retired.rs | N | — | retired cohort's yield account only | — | — | code reading |
| 3 | fund_junior_seed | tranches/seed.rs → `Market::fund_junior_seed` → `pay_interest` | A | kept exactly | credited seed interest leaves cash | — | — | tested exact (`FundSeed`) |
| 4 | compound_junior_seed | BIND, AMI, `compound_junior_seed` → `add_liquidity` → finalize | S | price kept, depth scales with owners | srLP mint, cash in | depth observation rises | — | `AddLiquidity` family, `a_junior_seed_compound_beside_an_hlp_vault_keeps_the_price_while_a_bucket_is_held` |
| 5 | initialize_junior | AMI, BIND, `settle_junior_archive_residual` → `remove_liquidity` → finalize | S | as an exit | residual redeemed | depth falls | archived holders get their residual | `RemoveLiquidity` family |
| 6 | convert_tranche | AMI, junior lanes, `sync_junior_restriction` | A | kept | lane reclassification | — | — | code reading (no reserve write) |
| 7–13 | init/update futarchy authority, protocol revenue, recipients, auction config/recipients, configure_protocol_auction | futarchy/*.rs | N | — | authority account only | — | governance sets fee shares (fees, not price) | code reading |
| 14 | configure_outflow_breaker | futarchy/authority.rs | N | — | authority only; markets copy the cap at their next AMI | — | — | code reading |
| 15 | set_global_reduce_only | futarchy/authority.rs | N | — | flag | — | — | code reading |
| 16–18 | configure_referral_partner, initialize_referral_accrual, set_referral_recipient | referral/*.rs | N | — | referral accounts | — | — | code reading |
| 19 | claim_referral_interest | referral/accrual.rs → `settle_referral_interest_claim` | A | kept | referral liability outside cash | — | partner (its earned commission) | code reading |
| 20 | settle_protocol_auction | futarchy/settle_protocol_auction.rs | A | kept | fee liabilities, custody outside cash | — | auction buyer at the auction price | code reading |
| 21 | initialize_market | market/initialization.rs → `Market::initialize` | N | no curve yet | empty | — | — | code reading |
| 22 | extend_market | market/extend.rs | N | — | appended fields | — | — | code reading |
| 23 | set_market_reduce_only | market/set_reduce_only.rs | A | kept | outflow meter advance | — | — | `Outflow` family |
| 24 | lower_outflow_cap | market/set_reduce_only.rs → `lower_outflow_operator_caps` | A | kept | caps | — | — | code reading |
| 25 | announce_operator_change | operator.rs | N | — | proposal | — | — | code reading |
| 26 | execute_operator_change | AMI, `execute_parameter_updates_authenticated` → BIND → `execute_parameter_updates_inner` → `finalize_amm_transition` | A (+ schedules a ramp) | kept exactly; a shape change is only scheduled (old shape kept until the first ramp step); a fee change changes what trades pay, not `p` | accrual; a bucket released on a controller update of a CPMM market joins the unpriced remainder (8.1) | risk refreshed at the unchanged spot | — | tested exact (outflow cap, tranche, hLP limit, scheduling, controller update releasing a bucket); fee and tranche: point, curve and price exact, quotes within the trade's fee | 
| 27 | resolve_operator_change | operator.rs | N | — | — | — | — | code reading |
| 28 | remove_market_manager | operator.rs | N | — | — | — | — | code reading |
| 29 | initialize_operator_revenue | operator_revenue.rs | N | — | — | — | — | code reading |
| 30 | claim_operator_revenue | AMI-data, `pay_interest` | A | kept | credited interest leaves cash | — | operator (its claim) | `ClaimInterest` family |
| 31 | add_liquidity | BIND, reconcile direct burns, UPD-LC, `Market::add_liquidity`, `finalize_amm_transition_and_observe_risk` | S | price kept; beside hLP vaults or a remainder `P·n'/n` within the inventory, else the reserves (2.2) | cash and srLP in; beside a vault, charged a share of the ordinary book at the mark (8.5) | depth observation rises (admission recovers slowly by design) | — | `AddLiquidity` family, interleavings, `srlp_share_moves_beside_hlp_vaults_keep_the_price_while_a_bucket_is_held`, `srlp_share_moves_keep_the_price_while_a_bucket_is_held` (8.3), `srlp_moves_beside_vaults_pay_what_a_dust_swap_first_pays`, `srlp_round_trips_beside_vaults_never_return_more_of_either_token` (8.5) |
| 32 | open_liquidity_gates | as 31 with supply 0: first deposit | first price (6) | sets the price by the launch rule | — | first observation | — | `an_emptied_pool_has_no_price_until_a_first_deposit_sets_one` (relaunch) |
| 33 | remove_liquidity | BIND, reconcile, UPD-LC, `Market::remove_liquidity`, finalize (last LP: `MIN_LIQUIDITY` reset) | S | price kept; `P·n'/n`, within the inventory left | pro-rata payout; beside a vault, a share of the ordinary book at the mark (8.5) | depth falls at once | — | `RemoveLiquidity` family, interleavings, emptied pool, the bucket tests of row 31, `the_last_ordinary_srlp_exit_beside_hlp_vaults_is_never_refused` (8.3), `share_moves_beside_a_stale_hedge_never_strand_the_market`, `the_last_ordinary_exit_after_an_external_flash_close_passes`, `srlp_moves_beside_vaults_pay_what_a_dust_swap_first_pays`, `ordinary_exits_beside_unpaid_funding_pass_and_keep_their_depth` (8.5) |
| 34–35 | set_yield_recipient, set_harvest_authority | liquidity/*.rs | N | — | yield account | — | — | code reading |
| 36 | harvest | BIND-R, AMI, UPD-DR, `settle_yield_claim` → `pay_interest` | A | kept | credited interest leaves cash | — | holder (its yield) | `ClaimInterest` family |
| 37 | initialize_yield_accounts | AMI (new ledger only) | A | kept | — | — | — | `Accrue` family |
| 38 | initialize_lp_transfer_hook | liquidity/initialize_lp_transfer_hook.rs | N | — | — | — | — | code reading |
| 39 | swap | BIND, AMI, PREP, `PreparedSwap::finalize_state` (inline refill step) | M-swap + M-refill | `p` → quoted end; then the funded step | input in, output out, fees to claimable lanes | trade recorded at its end (EMA input, volatility, directional caps) | trader pays fees | `swaps_end_at_their_quoted_endpoint_and_refill_only_by_their_fee`, `a_swap_moves_along_its_own_curve`, interleavings |
| 40 | preview_hlp_flash | read-only (market not `mut`) | N | — | — | — | — | code reading |
| 41 | begin_hlp_flash | BIND-H, AMI, ramp + controller, `begin_hlp_flash_recovery` (full: freeze) | K (freeze) | price kept; cash → receivable, `live` unchanged | collateral to the keeper's custody | — | — | `hlp_freeze_close_and_rescue_keep_the_point_at_entry` |
| 42 | settle_hlp_flash | partial: `settle_hlp_flash_recovery`; full: `settle_terminal_hlp_flash` | K | point at entry kept, shrunk down its ray | payment in, collateral released, loss junior first | full close lowers the oracle ceiling to the live tail; caps EMAs at the start mark | keeper (bounded discount), holders (resumed equity) | same test: partial rescue, full flash close |
| 43 | close_insolvent_hlp | BIND-H, AMI, clock, `prepare_terminal_hlp_waterfall`, `consume`, `finalize_amm_socialized_loss_and_observe_risk` | K | point at entry kept | srLP burn, waterfall, bounty | loss checkpoint (ceiling); EMA cap at start mark | caller (bounty) | same test: terminal close |
| 44 | begin_flash_liquidation | BIND, AMI, UPD, quote, session | A | kept | collateral leaves the collateral vault, not reserves | observation at unchanged spot | — | code reading + UPD in every family |
| 45–46, 48–49 | preview_flash_liquidation, preview_flash_amm_liquidation, preview_emergency_liquidation, preview_liquidation_health | read-only | N | — | — | — | — | code reading |
| 47 | emergency_liquidation | BIND, AMI, UPD, `prepare_emergency_liquidation` (ramp, controller), `apply_emergency_liquidation` | K | the point before the whole settlement | loss at EMA values, junior first | loss checkpoint | caller (≤ 1% reward) | `Emergency` family, interleavings, `losses_keep_price.rs` |
| 50 | settle_flash_liquidation | external payment: `settle_flash_recovery`; AMM-funded: `settle_with_amm` (PREP, sale, `SettleLiquidation`) | K, or M-sale then K | external: point at entry; AMM: the sale's endpoint, write-off keeps it | repayment, write-off junior first | caps EMAs at the start mark when it books a loss | keeper (discount) | `ExternalFlash` family; `curve_sold_liquidations_and_leverage_trades_end_at_the_sale_endpoint` |
| 51 | deposit_collateral | BIND-R, AMI, UPD-DR, `deposit_collateral_with_fee` | A | kept | position collateral only | — | — | tested exact |
| 52 | withdraw_collateral | BIND, AMI, UPD, `withdraw_collateral_with_fee` | A | kept | position collateral only | — | — | tested exact |
| 53 | borrow | BIND, AMI, UPD, `borrow_with_market_fees`, `finalize_amm_transition`, `refresh_risk` | A | kept exactly | cash out, debt in | risk refreshed | — | tested exact |
| 54 | repay | BIND-R, AMI, UPD-DR, `repay_with_finalization_and_fee` → `finalize_debt_repayment` | A | kept exactly | cash in, debt out | risk reused or refreshed | — | tested exact |
| 55 | donate_collateral | as 51 | A | kept | collateral | — | the position | code reading (same kernel as 51) |
| 56 | withdraw_all_collateral | `Market::withdraw_collateral` | A | kept | collateral | — | — | code reading |
| 57 | withdraw_repaid_leverage | `debit_collateral` | N | — | leverage collateral vault | — | — | code reading |
| 58 | withdraw_parked_payout | `release_parked_payout` | A | kept | parked liability | — | — | code reading |
| 59 | open_leverage | BIND, AMI, PREP, `Market::open_leverage` (APPLY Borrow), `refill_depth_after_trade` | M (A borrow + sale) + refill | the plain sale's endpoint, then the funded step | debt in, collateral to the vault | trade recorded; the step recorded as a second same-slot trade | trader pays fees | sale-endpoint test |
| 60–61 | close_leverage, delegated_close_leverage | BIND, AMI, ramp + controller, PREP, `close_leverage`/`partial_close_leverage`, refill | M (sale + A repay) + refill | the plain sale of the slice, then the step | repayment, payout parked | as 59 | trader | sale-endpoint test (partial and full) |
| 62 | increase_leverage | as 59, `increase_leverage` | M + refill | as 59 | as 59 | as 59 | trader | code path shared with 59 (not separately run) |
| 63 | decrease_leverage | as 59, `decrease_leverage` | M + refill | as 60 | as 60 | as 59 | trader | code path shared with 60 (not separately run) |
| 64 | add_leverage_margin | BIND, AMI, `prepare_leverage_margin_operation`, `add_leverage_margin` → `finalize_debt_repayment` | A | kept exactly | isolated debt repaid | risk refreshed | — | tested exact (`AddMargin`) |
| 65 | repay_leverage | BIND-R, AMI, `repay_leverage_debt_from_curve` (keeps the published curve if unchanged) | A | kept exactly | isolated debt repaid | risk refreshed | — | tested exact (`RepayLeverage`) |
| 66–68 | create/update/close_leverage_delegation | leverage/delegation.rs | N | — | delegation account | — | — | code reading |
| 69–70, 73–77 | preview_hlp_deposit_capacity, preview_market, preview_add_liquidity, preview_swap, preview_borrow_capacity, preview_borrow_position_capacity, preview_borrow_position | read-only (market not `mut`) | N | — | — | — | — | code reading |
| 71–72 | preview_outflow, preview_hlp_order_trigger | read-only | N | — | — | — | — | code reading |
| 78 | rotate_hlp_cohort | `retire_hlp_cohort` (a terminally closed vault only) | N | — | vault bookkeeping; its srLP and live legs are already zero | — | — | code reading |
| 79 | burn_retired_hlp_receipt | yield accrual, burn | N | — | — | — | — | code reading |
| 80 | deposit_single_sided | BIND, AMI, ramp + controller, `checkpoint_hlp_vaults`, `deposit_single_sided` (funding settled, re-hedge, `install`), finalize | K | price kept; ordinary point never grows | srLP minted to the vault, borrowed leg | depth observation | entrant pays NAV incl. waiting fees and bucket premium | `HlpDeposit` family |
| 81 | withdraw_single_sided | terminal vault: burn only (N). Otherwise BIND, reconcile, AMI, UPD-LC, `settle_hlp_funding`, `withdraw_single_sided`, finalize | K | price kept; ordinary point never grows | srLP burned, debt repaid, payout; the residual exchanged at the mark (8.5) | depth observation | — | `HlpWithdraw` family (with and without the funding settle first), `an_hlp_exit_with_an_unpriced_remainder_keeps_the_price`, `an_hlp_exit_after_interleaved_losses_keeps_the_price`, `hlp_exits_before_the_rebuilding_swap_keep_the_price` (8.2), `hlp_exits_beside_a_stale_hedge_pay_what_a_dust_swap_first_pays` (8.5) |
| 82 | fallback (transfer hook) | AMI-data, protocol booking, `reconcile_live_hlp_supply`, fee carry | A | kept | accrual, lanes | — | — | `Accrue`, `BookProtocol` families |
| 83–90 | legacy retirement (`legacy-retirement` build only; no `transitions` module) | retirement/*.rs | N | — | legacy accounts and custody | — | reviewed owners | code reading |

## 5. Internal transitions

| Transition | Class | Frame | Evidence |
|---|---|---|---|
| `accrue_side`, `accrue_interest_to_slot`, `recognize_*`, `credit_interest` | A | `curve_reserve` unchanged; drift writes-off of an atom or two absorbed | `Accrue`, every family's accrual |
| `settle_public_debt`, `settle_public_interest`, `settle_removed_interest`, `pay_interest` | A | `curve_reserve` unchanged for paid amounts; written-off debt is a loss (K) | `Repay`, `ClaimInterest`, losses |
| `absorb_funded_credit_loss` | part of K | junior burn, deficit record; the caller keeps the point | losses |
| `borrow_with_market_fees`, `repay_with_finalization_and_fee`, `repay_leverage_debt_from_curve` | A | as 2.1 | tested exact |
| `finalize_amm_transition`, `finalize_debt_repayment`, `checkpoint_amm_neutral_inventory_raw`, `checkpoint_curve_depth_per_share` | A (refit at `P`) | curve = fit(`P`, `c`, `θ`) | every family |
| `finalize_amm_transition_and_observe_risk` | A/S | refit and observe; at `MIN_LIQUIDITY` the reset (6) | every family |
| `pricing_point_before_loss`, `keep_pricing_point_after_loss`, `preserve_hlp_pricing_point`, `within_inventory` | K | 2.3 | losses, `within_inventory_never_scales_up`, `Dusk.Refill.within_spec` |
| `bound_unpriced_funding_inventory` | K | cuts a remainder only where the priced coordinate would be zero or negative; after a keep the priced point is positive, so it never acts there | code reading |
| `checkpoint_amm_socialized_loss_raw`, `finalize_amm_socialized_loss_and_observe_risk`, `apply_leverage_socialized_loss`, `rebase_concentrated_curve_after_terminal_hlp_loss` | K | the given point kept | losses, hLP distress |
| `freeze_negative_hlp_vaults`, `freeze_hlp_vault_from_basis`, `clear_frozen_hlp`, `scale_frozen_hlp_carve_out` | K | price kept | hLP distress (`freeze`) |
| `ConcentratedHlpTransition::consume`, `install`, `with_pricing_point`, `settle_hlp_funding` | K | the pre-payment point within the inventory left | hLP families, swaps |
| `begin_hlp_flash_recovery`, `settle_hlp_flash_recovery`, `settle_terminal_hlp_flash`, `HlpTerminalWaterfallPlan::consume` | K | point at entry | hLP distress |
| `Market::add_liquidity`, `remove_liquidity`, `share_move_pricing_point`, `scale_hlp_pricing_point` | S | 2.2 | share families, 8.3 tests |
| `deposit_single_sided`, `withdraw_single_sided` | K | 2.3 | hLP families |
| `PreparedSwap::finalize_state`/`apply`, `apply_leverage_lifecycle_transition` | M-swap (+ A for the lending legs) | quoted endpoint | swap and sale tests |
| `refill_depth_from_fee`, `refill_depth_after_trade` | M-refill | funded step | swap test, `depth_refill.rs` |
| `advance_one_amm_controller_target`, `commit_concentrated_recenter` | M-recenter | 2.4 | `recenters_move_only_the_center_as_the_controller_models` |
| `advance_concentration_ramp`, `apply_concentrated_curve_parameter_update` | M-ramp | 2.4; the step that reaches CPMM releases the bucket first, at the kept point (8.1) | `ramp_steps_reshape_unchanged_inventory_on_schedule`, `a_ramp_step_that_releases_the_bucket_keeps_the_price`, `ramp_steps_that_release_a_held_bucket_keep_the_price`, `a_release_beside_hlp_vaults_keeps_the_price`, `a_ramp_step_that_releases_a_bucket_rescales_depth_records_by_the_shape_alone` |
| `release_protected_recenter_reserves` | K | credits the bucket to reserves as unpriced remainder; the point before is kept within the inventory (8.1) | same, `a_controller_update_that_releases_the_bucket_keeps_the_price` |
| `lock_protected_recenter_reserve` | A | the bucket is outside `curve_reserve` | swap families |
| `bind_oracle` | M-report | 2.4 | `oracle_reports_move_the_guided_mark_as_modeled` |
| `checkpoint_oracle_risk_depth` | O only | the recognized-depth ceiling, not reserves | refill tests |
| `execute_parameter_updates_inner` | A (+ ramp schedule) | 4, row 26 | `operator_bundles_keep_the_price`, ramp test |
| `commit_outflows`, `advance_outflow_to`, `lower_outflow_operator_caps` | A | meters only | `Outflow` family; `commit_outflows` by code reading (needs account infos) |
| `reconcile_live_srlp_supply`, `reconcile_junior_receipts` | A | forfeited supply only | `DirectBurn` family |
| `fund_junior_seed`, `compound_junior_seed`, `settle_junior_archive_residual` | A, S, S | 4, rows 3–5 | families |

## 6. Markets with no price

- **Before the first deposit and after the last LP's exit** there is no
  curve: `amm.initialized` is false, no spot exists and swaps refuse. The
  `MIN_LIQUIDITY` reset (`finalize_amm_transition_and_observe_risk`) pays
  what holders are owed, books ownerless cash to the protocol, and clears the
  remainder offsets, the launch price and the oracle ceiling. The next deposit
  is a first deposit priced by the launch rule (its own ratio on a native
  market, the report on a guided one), not by the departed LPs' dust. Tested:
  `an_emptied_pool_has_no_price_until_a_first_deposit_sets_one` (after a
  loss left a remainder; relaunch at 1:3 reads 3.0).
- **A wiped market** (an interest deficit, `curve_wiped`) has no curve
  forever: swaps and deposits refuse; curve readers return none; risk keeps
  its last observation (`observe_wiped_curve` writes only the slot and
  revision), so positions are valued, and liquidated, at the last price.
  Exits, repayment and collateral moves still run and none of them changes
  that observation. Tested: `a_wiped_market_keeps_its_last_observation`.

## 7. Lean statement and evidence

### 7.1 Compiled results and remaining proof obligation

[Integrity.lean](../formal/lean/Dusk/Curve/Integrity.lean) proves the live price-ray
trace theorem, the loss-only depth bound, the sale-then-loss bound and two-sided
ideal constant-product quote bounds. The general observation theorem requires an
explicit stability proof for the chosen price reader. Its concrete instance is
the reserve ratio. The implementation correspondence, concentrated cache,
oracle-specific elasticity and complete handler trace remain open.

Distinguish the curve output for equal net input from what a trader receives for
equal gross input. Dynamic fees, settlement rounding and recovery bonuses change
the latter. The [closeout report](VERIFICATION_CLOSEOUT.md) records three failures
of the gross comparison. The following earlier design sketch describes the wider
target and is not part of the Lean build.

```lean
/-- Executable curve state: priced point (nad), center, shape, guided report. -/
structure Exec where
  x : ℕ
  y : ℕ
  center : ℕ
  shape : Shape
  report : Option (ℕ × ℕ)          -- (O, λ)

/-- What one transition is. -/
inductive Event
  | accounting
  | share (n n' : ℕ)                 -- ordinary owners before and after
  | keep                             -- write-off, close, rescue, hLP accounting
  | swap (d : Dir) (s : ℕ)
  | refill (a : Asset) (fee kept : ℕ)
  | recenter (c' : ℕ)
  | ramp (θ' : Shape)
  | report (O' : ℕ)

/-- `within x y X Y` is `ConcentratedCurvePoint::within_inventory`. -/
def Allowed (δ : Allowance) : Event → Exec → Inventory → Exec → Prop
  | .accounting, e, _, e' => e' = e
  | .share n n', e, I, e' =>
      e'.center = e.center ∧ e'.shape = e.shape ∧ e'.report = e.report ∧
      near δ (e'.x, e'.y) (within (e.x * n' / n) (e.y * n' / n) I.x I.y)
  | .keep, e, I, e' =>
      e'.center = e.center ∧ e'.shape = e.shape ∧ e'.report = e.report ∧
      near δ (e'.x, e'.y) (within e.x e.y I.x I.y)
  | .swap d s, e, _, e' =>
      e'.center = e.center ∧ e'.shape = e.shape ∧ e'.report = e.report ∧
      (e'.x, e'.y) = (curveTrade e d s).endpoint
  | .refill a fee kept, e, I, e' =>
      e'.center = e.center ∧ e'.shape = e.shape ∧
      stepToward a (min (rest a e I) (min (fee / 2) kept)) e = e'
  | .recenter c', e, _, e' => (e'.x, e'.y) = (e.x, e.y) ∧ e'.center = c' ∧ funded e c'
  | .ramp θ', e, _, e' => (e'.x, e'.y) = (e.x, e.y) ∧ e'.shape = θ' ∧ scheduled θ'
  | .report O', e, _, e' => (e'.x, e'.y, e'.center, e'.shape) = (e.x, e.y, e.center, e.shape)

/-- Price integrity: every instruction is a sequence of allowed events, so the
executable price moves only at swaps, refill steps, recenters, ramp steps and
reports, each to its modeled endpoint, and no `keep` step grows the point. -/
theorem price_integrity (σ : List Instr) (m₀ : Market) :
    ∀ step ∈ trace σ m₀, Allowed δ step.event (exec step.pre) (inventory step.post) (exec step.post)

/-- The v1 corollary: no `keep` step adds depth or moves the spot. -/
theorem keep_never_adds_depth (h : Allowed δ .keep e I e') :
    e'.x ≤ e.x + δ.x ∧ e'.y ≤ e.y + δ.y ∧ |spot e' - spot e| ≤ priceAllowance δ e
```

`trace` is the instruction semantics: the obligation is that the Rust
transitions refine it. Nothing proves that today; the pieces below are proved
of models, and the composition is tested.

### 7.2 What is proved, bounded, tested or assumed

Proved items are proved of the Lean models in `formal/lean/`, written against
`89e25446` and brought to this code
([FORMAL_VERIFICATION.md](FORMAL_VERIFICATION.md)). The correspondence of a model to the current
Rust is itself only tested (differential recorders), so "proved" below means
proved of the model.

| Part of the obligation | Evidence | Where |
|---|---|---|
| `within` keeps the point or scales it down its ray, never up, floored by one unit | proved (model) | `Dusk.Refill.within_spec`, `rests_within`, `within_some` |
| The remainder scales with deposits and withdrawals and stays within the inventory | proved (model) | `Dusk.Refill.scaleRest_bounds`, `scaleRest_priced`, `scaleRest_round_trip`, `boundRest_spec` |
| A refill step is at most the remainder, half the fee and the kept LP fee | proved (model) | `Dusk.Refill.step_le_rest`, `two_step_le`, `step_le_kept`, `refill_step` |
| Trades with refill steps never pay their traders; LPs keep value | proved (model) | `Dusk.Refill.Traded.funded`, `Traded.value`, `Traded.lp_kept`, `Traded.trader_pays` (`_plain` variants exact on CPMM) |
| An hLP hedge keeps the price within one unit; the ordinary point and vault claims are kept | proved (model) | `Dusk.Hedge.price_kept`, `point_eq`, `ordinary_kept`, `vault_kept` (Accounting/Hedge.lean) |
| srLP mint and burn never dilute existing holders | proved (model) | `mint_price`, `burn_price`, `absorb_price` (Accounting/Liquidity.lean); `Pool.add_spec`, `Pool.add_kept`, `Moves.kept` (Accounting/Deposit.lean) |
| An hLP exit keeps the curve and the cohort | proved (model) | `exit_kept`, `settle_swap` (Accounting/Exit.lean) |
| A frozen vault's rescue is fair | proved (model) | `rescue_fair` (Accounting/Rescue.lean) |
| A recenter cannot be free; value is kept over a controller's life | proved (model) | `no_free_move`, `Life.value_kept` (Curve/Recenter.lean) |
| A ramp candidate lies between start and target | proved (model) | `candidate_between`, `steps_valid` (Curve/Ramp.lean) |
| CPMM quote rounding; a trade moves along its curve | proved (model) | `cpmmOut_rounding`, `cpmm_roundTrip`, `trade_move` (Curve/Quote.lean) |
| Every accounting family keeps `P`, `p` and every probe quote exactly | tested (random markets, 6 seeds × 120) | `accounting_transitions_keep_price_and_quotes`, interleavings |
| Share moves keep `p`; `P` scales with the owners, also beside hLP vaults with a held bucket | tested | `share_moves_keep_the_price`, `srlp_share_moves_beside_hlp_vaults_keep_the_price_while_a_bucket_is_held`, `srlp_share_moves_keep_the_price_while_a_bucket_is_held`, `a_junior_seed_compound_beside_an_hlp_vault_keeps_the_price_while_a_bucket_is_held` |
| Every loss and rescue keeps the point at entry, on its ray, no quote growth | tested | `losses_keep_the_price_and_never_add_depth`, `hlp_freeze_close_and_rescue_keep_the_point_at_entry`, `losses_keep_price.rs` |
| Guided losses never raise the exact output | tested against the closed form | `guided_losses_never_raise_the_exact_output` |
| Swaps end at their quoted end; refill steps match their funding | tested | `swaps_end_at_their_quoted_endpoint_and_refill_only_by_their_fee`, `a_swap_moves_along_its_own_curve`, `depth_refill.rs` |
| Curve-sold liquidations and leverage trades end at the plain sale's endpoint | tested | `curve_sold_liquidations_and_leverage_trades_end_at_the_sale_endpoint` |
| Recenters move only the center, by the documented step | tested | `recenters_move_only_the_center_as_the_controller_models` |
| Ramp steps reshape unchanged inventory on schedule | tested | `ramp_steps_reshape_unchanged_inventory_on_schedule` |
| Reports move the guided mark by `(O'/O)^λ` | tested | `oracle_reports_move_the_guided_mark_as_modeled` |
| Swaps that pay hLP funding end at their quoted end | tested (up to a year of funding) | `a_swap_that_pays_hlp_funding_ends_at_its_quoted_price` |
| hLP exits with a remainder, or before the rebuilding swap, keep the price; a same-slot hLP round trip never pays | tested | `an_hlp_exit_with_an_unpriced_remainder_keeps_the_price`, `an_hlp_exit_after_interleaved_losses_keeps_the_price`, `hlp_exits_before_the_rebuilding_swap_keep_the_price`, `an_hlp_round_trip_never_pays_with_or_without_a_remainder` |
| A bucket release keeps the price; the shape change after it rescales depth records by the shape alone | tested | `a_ramp_step_that_releases_the_bucket_keeps_the_price`, `ramp_steps_that_release_a_held_bucket_keep_the_price`, `a_release_beside_hlp_vaults_keeps_the_price`, `a_controller_update_that_releases_the_bucket_keeps_the_price`, `a_ramp_step_that_releases_a_bucket_rescales_depth_records_by_the_shape_alone` |
| srLP moves beside a stale hedge never strand the market, keep the price and pay what a dust swap first pays; round trips never return more of a token; exits beside unpaid funding pass and keep their depth; hLP exits pay what a dust swap first pays | tested | `share_moves_beside_a_stale_hedge_never_strand_the_market`, `the_last_ordinary_exit_after_an_external_flash_close_passes`, `srlp_moves_beside_vaults_pay_what_a_dust_swap_first_pays`, `srlp_round_trips_beside_vaults_never_return_more_of_either_token`, `ordinary_exits_beside_unpaid_funding_pass_and_keep_their_depth`, `hlp_exits_beside_a_stale_hedge_pay_what_a_dust_swap_first_pays` |
| Operator bundles keep the price | tested | `operator_bundles_keep_the_price` |
| Random interleavings keep every frame | tested | `random_interleavings_keep_every_frame` |
| Spot elasticity at most one at fixed center and shape | argued (2.3); assumed by the price allowance | — |
| Refit spot-read gap below 1e-8 | measured | 3 |
| Instructions in class N write no curve state | assumed (code reading of every handler) | 4 |
| `bind_oracle` with Pyth formats; LiteSVM runs of the whole handlers | not covered here | 9 |

## 8. Findings

### 8.1 A ramp step to CPMM released the recenter bucket at a price jump (fixed, `5eb00162`)

`advance_concentration_ramp` releases the protected recenter bucket into the
curve reserves when the step reaches CPMM (`release_protected_recenter_reserves`).
The bucket is retained surcharge in whichever asset traders paid it in, and
the release used to price it at once: unless it was in price proportion, the
executable price jumped at the scheduled slot by the bucket's imbalance.
Measured on a 1M-a-side 4x pool against the same schedule without a bucket: a
one-sided bucket of 1% of a side moved spot 99 bps, 0.1% 10 bps, 0.01% 1 bp;
a balanced one only added depth. Arbitrage collected the jump from the LPs,
second order in its size (about `x·ε²/8` for a jump `ε` on a CPMM side `x`;
12.5 base tokens on the 1% case). Because the release ran before the shape
change, `apply_concentrated_curve_parameter_update` also rescaled the oracle
ceiling, its loss record, the risk depths and the protected floor by a tail
ratio that included the bucket: after a write-off, ceiling plus record ended
0.056% above the same pool's ceiling without the loss at a bucket of 1% of the
quote reserve, 1.29% at 30%.

Now the release keeps the priced point: the bucket becomes LP principal as
unpriced remainder, and the depth refill prices it with trading fees, the
losses rule (2.3) applied to the release. Retained surcharge becomes priced
depth only in the center move it funds. Beside hLP vaults a one-sided release
revalues a vault's opposite claim at the new reserve ratio and can leave less
ordinary inventory on the other axis; the point is then scaled down its ray,
so the price stays and the bucket adds no depth. The depth this costs grows
with the bucket and the vaults. Measured against the same ramp to CPMM
without the bucket, on a 1M-a-side pool, a bucket on a vault's opposite asset
of 1%, 10%, 50% and 100% of that side's live reserve leaves x0.997, x0.973,
x0.90 and x0.85 of the priced depth beside a 300k vault (23% of srLP), and
x0.994, x0.945, x0.80 and x0.70 beside 600k (37.5%); a bucket on a vault's
own asset costs none. The spot is exact against the twin, ordinary srLP gets
exactly its share of the bucket, and depth returns through the refill; until
then the risk depths are lower too, which is conservative. The shape change refits the
point the old shape priced, so every depth record it rescales ends where the
same schedule leaves it without the bucket. The same rule covers the release
on a `CenterController` update of a CPMM market. Tests:
`a_ramp_step_that_releases_the_bucket_keeps_the_price` (exact against the
schedule without the bucket), `ramp_steps_that_release_a_held_bucket_keep_the_price`
(random markets), `a_release_beside_hlp_vaults_keeps_the_price`,
`a_controller_update_that_releases_the_bucket_keeps_the_price`,
`a_ramp_step_that_releases_a_bucket_rescales_depth_records_by_the_shape_alone`.

### 8.2 An hLP exit before the rebuilding swap moved the price (fixed, `9c8b1b7d`)

After an external flash close with a shortfall (or a no-swap emergency
write-off, or a terminal close of the other vault) the hLP vaults are rebuilt
only at the next swap (`write_off_recovery_exempt`; AGENTS.md calls that
swap "a neutral checkpoint"). An hLP exit in between settles against the
stale hedge and changes the ordinary inventory off the priced point's ray.
`withdraw_single_sided` used to keep `pricing_point_before` only when the
exit paid funding interest, so the change passed into the priced point.
Reached by the random interleavings (50x curve, quote vault, remainders on
both axes): a quarter of the vault exits, spot moved -3.85e-7 (0.004 bps),
the priced point's base coordinate grew (+51,981 atoms, the quote coordinate
-13,672 atoms). An hLP holder who is also the flash keeper could order the
write-off and the exit in one transaction before any swap.

Now every exit keeps the priced point (`keep_hlp_exit_pricing_point`), like
every LP exit: the off-ray change stays unpriced remainder, and a point the
inventory no longer covers is scaled down its ray and refitted before the
vault records its NAV. The value the stale settlement itself moves (6.9e-6
of the ordinary inventory at spot, to the exiting holder, in the state
above) is not a price effect and stays as it is; rebuilding the vaults first
would remove it at more compute per exit. Tests:
`an_hlp_exit_after_interleaved_losses_keeps_the_price` (fixture
`tests/fixtures/price-integrity-hlp-exit.bin`),
`hlp_exits_before_the_rebuilding_swap_keep_the_price` (both vaults, same
slot as the flash close), and the `HlpWithdraw` family of the random
interleavings, which now includes this state and exits with and without the
funding settle first.

Superseded in 2.1.0 (8.5): an exit now exchanges its part of the vault's
residual with the other srLP at the mark, as the next swap's rebuild would,
and sells on the curve only where no ordinary book exists. Before that,
because every exit keeps the point, an exit's sale of its vault's surplus of
the borrowed asset (`settled_close_target_amount`) was a sale at the kept spot
that moves no price: the next exit sells at the same spot again, through a
curve the previous exit's scale-down made shallower. Splitting an exit
therefore avoids the impact one large exit pays, but lowers depth until the
refill returns it. After a release of a quote bucket beside a base vault, one
full exit gets 0.970, 0.739 and 0.539 of the vault's bucket share (300k vault
and a bucket of 10% of the side, 300k and 100%, 600k and 100%), and twenty
exits get 0.998, 0.979 and 0.939; spot is unchanged in every case, and depth
after the twenty exits is x0.997, x0.831 and x0.624 (x0.998, x0.916 and
x0.967 after one). The conversion is fair at the kept spot, and each holder's
slippage limit protects it; if that spot is stale against the market, small
exits convert the surplus at the stale price without moving it, where an
arbitrageur's trades would. The amount is bounded by the vault's surplus of
its borrowed asset, which only a release on that asset, a hedge a write-off
left stale (the residual above) or its slice of an entrant's bucket premium
(8.3) creates, and the next swap's rebuild exchanges at the mark.

### 8.3 An srLP entry beside an hLP vault with a held bucket moved the price (fixed, `41297b6f`)

An srLP entry pays for its slice of a held recenter bucket by taking fewer
shares for the reserves it is charged (`preview_add_liquidity`), so the
existing holders, the hLP vaults among them, own the difference on both axes.
A vault's slice on its borrowed asset is not hedged: `HlpCurveBasis::from_inventory`
books it as vault equity at the reserve ratio, so the ordinary inventory
gains the whole premium on one axis and less on the other and leaves its ray.
`add_liquidity` kept the priced point only when an unpriced remainder existed,
and otherwise priced that inventory as it was. With a bucket held, an hLP
vault on one side only and no remainder, the entry moved spot: on a
1M-a-side CPMM pool beside a 300k base vault, +2.4 and +6.0 bps for entries of
10% and 50% of the pool at a bucket of 1% of a side, +23 and +59 bps at 10%,
and a quarter of that at 4x. The exit after it moved spot further in the
same direction (+0.3 to +36 bps), since the vault's surplus stayed while the
ordinary side shrank. Anyone could enter; the entrant lost on every round
trip, and a third party's arbitrage leg paid only at buckets of 10% of a side
or more with entries the size of the pool. Vaults on both sides cancel; the
random interleavings never held a bucket.

Now every srLP entry and exit beside an hLP vault keeps the priced point and
scales it by the ordinary owners (`share_move_pricing_point`), as it already
did with a remainder: the price stays, and the premium, with the charge's
rounding, stays unpriced remainder until the depth refill returns it. Without
vaults and without a remainder nothing changes. What an entrant pays and
receives is unchanged. Tests:
`srlp_share_moves_beside_hlp_vaults_keep_the_price_while_a_bucket_is_held`
(1x, 4x and 50x, vaults on either side or both, buckets of 1% and 10%,
entries of 10% and 50% of the pool, the exit after each, and the exit from the
state the earlier entry left),
`srlp_share_moves_keep_the_price_while_a_bucket_is_held` (random markets), and
`a_junior_seed_compound_beside_an_hlp_vault_keeps_the_price_while_a_bucket_is_held`
(the seed compound enters through the same transition); each fails on the
earlier code (the seed compound by +23.1 bps). `the_last_ordinary_srlp_exit_beside_hlp_vaults_is_never_refused`
checks that keeping the point refuses no exit.

### 8.4 Clarified, not violations

- **Guided certificate slack.** A loss on a strongly guided market can raise
  a certified quote by up to its certification slack (1.5e-6 of a mid-size
  trade at λ = 0.999) while the exact output falls. Bounded in 3 and tested.
- **Guided memo path dependence.** Clones of a market share the bound
  oracle context's curve memo, and the certified output can differ by a few
  atoms with what the memo already holds. Each instruction binds a fresh
  runtime, so this never crosses an instruction; the tests quote from fresh
  runtimes.
- **A refill step can take the remainder its own swap's funding payment
  left.** With the refill off the swap ends at its quoted end exactly; with
  it on, the step prices that remainder at once, within its funding (seen as
  a 2.65e-5 move on a 10% quote vault after 2.35 days of funding).
- **hLP re-hedges move unpriced inventory.** Offsets follow the inventory
  when a vault re-hedges at the mark; the price stays at the trade's end.
- **A fee or tranche-share change moves a few atoms of each trade** between
  the trader and the vaults through the settlement rounding the trader pays
  (`trade_rounding` nets the vaults' fee share, which the junior income share
  sets): 3 to 4 output atoms on 1e-5 trades, within the trade's base fee. Not
  a price.
- **An srLP exit can shrink the priced point below its owner share** when an
  hLP vault's borrowed leg, which does not scale with the owners, holds part
  of an axis, or where the ordinary book (8.5) and the inventory value a
  vault's residual differently: the point is kept within the inventory left,
  on its ray (2.2).

### 8.5 Pro-rata srLP exits beside a stale hedge halted swaps (fixed in 2.1.0)

Not a price move but a liveness one, found while checking 2.1.0 against the
live 2.0.0 code. A vault's srLP claim follows the reserves on both axes while
its debt does not, so after a write-off, a flash close, a terminal close of
the other vault, an srLP entry beside a held bucket or a bucket release the
vault holds more or less of its borrowed asset than it owes (its residual)
until the next swap rebuilds it at the mark. The integrated curve state every
swap reads values that residual at the mark and sets it against the ordinary
book (`book_ordinary`): the reserves less each vault's equity at the mark and
less the other vault's leg. Exits paid pro rata of the reserves took the part
of the book the rebuild owed the vault; once the ordinary srLP left held less
of the vault's target than its residual was worth, the book went negative on
that axis and the state refused (`InsufficientLiquidity`). Every swap, the
rebuild under it and the remaining exit were refused; time, swaps and hLP
deposits did not unblock it, an srLP deposit of 15–20% of the pool did. 48 of
96 states built from a terminal close and exits of 87.5–94% of ordinary srLP,
or a write-off, a bucket of 10% of a side, a half-pool entry and exits of
98–99.9%, at 1x, 4x and 50x. Anyone holding that much ordinary srLP could
halt a market for the swap fees.

The live 2.0.0 code (`4956e99c`) had the same check but scaled the unpriced
remainder with the exiting owners, which moved the price toward the reserve
ratio (1.00 to 0.30 after 87.5% exits on a CPMM, 1.07 to 5.68 after 99%) and
so shrank the residual's value at the mark; only the concentrated curves it
barely moved (0.96 at 50x) stranded, 8 of 96. Commit `3b83a06e` kept the price
on every share move, which uncovered the coupling: with only the exit
scaling of 2.0.0 restored, 8 of 96 strand again and spot moves up to 46x.

Now srLP exits and entries beside a vault that is not frozen are priced
against that book (`Market::ordinary_book`): an exit is paid, and an entry
charged, what it would be right after a dust swap (within 0.06 ppm), worth
at the mark what its pro-rata share is worth; the book shrinks with its
owners, so it never runs out under them. Funding a vault owes stays with it
until a rebuild pays it, as the pricing inventory keeps it, so where only
funding has accrued exits are paid as before (pricing that funding into the
book refused the last exit beside 33 minutes of funding and cut depth by up
to 14.8% at a 99% exit). An hLP exit settles its part of the residual at the
mark in the same way instead of selling it on the curve (half of the vault
that survives a terminal close was underpaid 195 bps; flash, write-off and
release states 1.6 to 8.5 bps); on an oracle-guided market at the worse of
the bounded and the native mark. Over the 96 states: no market stranded
(0 of 120 exits that pass), every swap and hLP exit after them passes, and
the token mix of a 10% exit differs from pro rata by up to 12.9% after a
terminal close (2.5% after a write-off and a bucket entry, 1.0% after a flash
close, none in a market a swap has rebuilt).

Priced against the book at each move's own mark, though, a residual became a
value a mover could re-mark: an srLP round trip across a mark move (a guided
report, a recenter or a ramp step bound by the next instruction) gained up to
+3.56 bps of the pool after a terminal close (NM-R1), and an entry beside a
write-off's gap grew it past its recovery-bonus exemption (NM-R2). Now no
move prices a residual: while one is pending, an srLP entry or exit (and the
junior seed compound and archive) takes the srLP mint and both vaults' srLP
accounts first and rebuilds the vaults at the mark before it moves, as the
next swap would (clearing the write-off exemption and the bucket anchor as a
swap does); an entry that leaves a residual beside a held bucket rebuilds
after itself; without those accounts the move is refused until any swap
rebuilds. After the rebuild the pricing inventory and the book agree, so the
exits that waited for a swap pass (72 of 72, spot unchanged, LV-02), and an
entry keeps the owners' share of depth after terminal and flash closes (it
could end 3.5% below; beside a held bucket at most 1.19% below remains,
NM-I2). A terminal close beside a surviving vault rebuilds the survivor the
same way; where that rebuild or the loss would halt swaps or leave a deficit,
the cash-free close waits for a flash close while one could run on cash, and
closes as on 2.0.0 otherwise (LV-05).
Tests: `share_moves_beside_a_stale_hedge_never_strand_the_market`,
`the_last_ordinary_exit_after_an_external_flash_close_passes`,
`srlp_moves_beside_vaults_pay_what_a_dust_swap_first_pays`,
`srlp_round_trips_beside_vaults_never_return_more_of_either_token`,
`ordinary_exits_beside_unpaid_funding_pass_and_keep_their_depth`,
`hlp_exits_beside_a_stale_hedge_pay_what_a_dust_swap_first_pays`,
`srlp_round_trips_across_a_report_never_gain`,
`an_entry_beside_a_write_off_gap_earns_the_next_swap_no_recovery_bonus`,
`the_terminal_close_rebuilds_the_survivor_or_leaves_the_close_to_a_flash_close`,
`a_close_always_runs_when_borrowers_hold_the_target_cash`; each fails with its
part of the change switched off.

## 9. Gaps

- **Whole handlers.** The tests drive the transition functions in the order
  the handlers call them (custody CPIs, account validation and the oracle
  read aside). A LiteSVM run of every instruction against the same frame was
  not built: it needs an SBF build, which this machine runs one at a time
  beside the program fixes. The handlers whose price-relevant work is only in
  the handler are: `execute_operator_change` (binds before executing; the
  binding is the report mover), `close_insolvent_hlp` (re-reads the point after
  `consume`, tested in the same order), and `commit_outflows` (meters only).
- **Pyth formats.** Reports are tested through the normalized format only;
  the mark update after the read is format-independent (`bind_oracle`).
- **Leverage increase and decrease** share the open and close path (the
  plain sale plus a lending leg) and were not run separately.
- **Class N** is code reading: each handler was traced to the absence of any
  write to market reserves, shares, offsets, the curve cache, the center, the
  shape or the oracle runtime.
- **Spot elasticity** (3) is argued, not proved; a Lean lemma over the
  layered curve (`Dusk.Curve.Layers`) would close it.
