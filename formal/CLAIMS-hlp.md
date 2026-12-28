# hLP Lean models: what changed with the port to 6cca9378 (2026-12-27)

The proofs were written for 89e25446. The hLP settlement was redesigned in 3b83a06e and later (exact NAV,
settlement rounding paid by trades and entries, equity-first settlement with debt-first reconstruction,
leftovers as claimable interest; funding carry, `hlp_debt_step_atoms`,
`canonical_debt_for_proportional_claim_with_carry`, `scale_hlp_pricing_offsets` and
`reconstruct_hlp_ownership` removed). Models are now derived from `SPEC-hlp.md`. Theorem count: 2,223 before,
2,204 after (54 statements retired or replaced, 46 added, by source count). The modules added afterwards
(`Arithmetic/Limb.lean`, `Arithmetic/LimbWide.lean`, `Accounting/FeeOrder.lean`, `Accounting/Clamps.lean`,
`Curve/Divergence.lean`) bring Lean's count to 2,279, and the full-close rescue's rounding allowance (below) to
2,284, and the hLP exit at the mark (`Exit.settleMark_kept`) to 2,285.

Names are inside the `Dusk` namespace. Retired names are written without code formatting: they no longer exist.

## Settlement.lean (rewritten)

* Model: `Settlement.conv`, `Settlement.within` (`hlp_debt_within`), `Settlement.Input` (one vault: `outside`, `claim`, `cover`, `worth`,
  `first`, `c0`, `value`, `sh`, `rest0`, `short`, `c1`, `drop`, `left`, `takes`, `place`, `settle`), `leftover`,
  `Held`, `Placed`, `Start` (both vaults: `place`, `base`, `quote`, `baseInterest`, `quoteInterest`,
  `ownAfterTrade`, `ownInPlace`, `reserves`).
* Added (in `Settlement`): `conv_zero`, `conv_mono`, `conv_part`, `within_le`, `within_ge`, `Settlement.Input.value_split`,
  `Settlement.Input.worth_mono`, `Settlement.Input.place_accounts`, `Settlement.Input.settle_accounts`, `Settlement.Input.settle_rest_le`,
  `Settlement.Input.settle_cases`, `Settlement.Input.c0_le`, `Settlement.Input.settle_debt_le`, `Settlement.Input.sh_le`,
  `Settlement.Input.settle_shares_le`, `Settlement.Input.settle_claim_le`, `leftover_le`, `leftover_lt`, `outside_lt`,
  `Settlement.Start.reserves_accounts`, `Settlement.Start.frozen_kept`.
* Kept: `Hedge.floor_near`, `Hedge.net_near`, `Hedge.read_back` (about `from_inventory`, unchanged code).
* Retired (described the canonical-debt settlement; in `Hedge`): ownAtoms, own_near, carry_exact, part_lower,
  part_upper, claim_window, canonical_window, token_loss, token_loss_young, token_gain, End, Plan, End.settle,
  settle_eq, settle_isSome, shares_le, lt_shares, supply_swap, ordinary_loss, ordinary_loss_young, ordinary_gain,
  End.readBack, End.price, End.conserved, reserves_pos, read_back_worth, price_pos, value_loss_young, value_loss,
  value_gain, Example.pool_*. Their claim "ordinary LPs lose less than 1 + d atoms to a vault" is replaced by R1-R3: the
  vault keeps its equity, the outside srLP gets under one atom and one unit, the trade pays it.

## HlpDebt.lean (cut to the exit section)

* Kept: `exitShares`, `exitShares_le`, `exitShares_covers`, `exit_protects_remaining`, `exitShares_minimal`.
* Retired: claimError, step, continuousLive, claimError_le, upper_debt, upper_accepted, choose, choose_error,
  choose_isSome, choose_head, choose_mem, tried, canonical, canonical_spec, canonical_candidates, canonical_isSome,
  canonical_young, Ownership and its baseShares, quoteShares, supply, baseDebt, quoteDebt, totalBase, totalQuote,
  scale_base, scale_quote, price_unchanged, ordinary_claim, base_vault_neutral, quote_vault_neutral,
  ordinary_claim_floor.
* The `CLAIMS.md` row "each hLP ends with a debt that matches its claim" (formerly HlpDebt.canonical_spec and
  Hedge.End.settle_isSome) is restated as `Settlement.within_le`, `Settlement.within_ge`,
  `Settlement.Input.settle_claim_le` and `Settlement.Input.settle_debt_le`: the debt is within `index/N` atoms below the claim, and a short vault owes less than
  the claim of the shares its equity alone is worth.

## Entry.lean

* Added: `entrant_worth_le`, `holders_keep_total` (holders keep value and waiting fees together), `entrant_ge`
  (lower side of entrant fairness: at most one receipt below what the entry added).
* Kept: `mint`, `mint_mul_le`, `holders_keep`, `entrant_le`, `entrant_total`, `premium`, `premium_le`,
  `premium_covers`, `restart_dust`, `gap`, `value`, `gap_comm`, `gap_mono_right`, `gap_value`.
* Retired (the residual test with one debt step, `hlp_debt_step_residual_nad`, and the canonical settlement):
  residual, Settled, enough, residual_mono, residual_le, own_atoms, canonical_gap, settled_gap, Accepts,
  settled_reads, one_step_short, one_step_refused, the bitcoin example. Finding F7 (built on one_step_short)
  describes removed code. The new tolerance (`hlp_settlement_rounding_nad`) has no theorem yet.

## Recovery.lean (rescue quote)

* Model: `Recovery.Rescue` gains `rounding`, `live`, `frozen`; new `opens`, `shortfall`, `value`, `resumed`; `most`, `room`,
  `quote` updated (7 outputs, the last the resumed equity).
* Added: `amount_mono`, `cdiv_mul_lt'`, `Recovery.Rescue.nav_floor`, `shortfall_le`, `value_of_covers`, `value_mono`,
  `clears`, `quote_covers`, `quote_discount_le`.
* Restated: `Recovery.Rescue.quote_spec` (the old conjunct valued the whole payment at the reference).

## Recovery.lean (full close)

* Model: `Recovery.terminalQuote` gains `rounding` and takes `exempt + rounding` off the gap before the discount,
  as `price_hlp_flash_recovery` does (the old model took off `exempt` only, so its discount could exceed the
  program's); new `Recovery.roundingAtoms` (`hlp_rounding_atoms`, both parts rounded up).
* Restated: `Recovery.terminalQuote_pays` (the new argument; the statement is otherwise the same).
* Added: `Recovery.roundingAtoms_covers`, `Recovery.terminal_anti`, `Recovery.terminalQuote_discount_le`,
  `Recovery.terminalQuote_within`, `Recovery.terminalQuote_allowance`.

## Rescue.lean

* Restated: `rescue_fair` (hypothesis `value * reference ≤ payment * S` instead of `value = payment * S /
  reference`), `rescue_settles` (resumed equity positive, judged equity in market units, not whole atoms).
* Added: `rescue_keeps_point`, `Recovery.Rescue.value_le`.
* Kept: `Hedge.Book.rescue`, `rescue_base`, `rescue_quote`, `rescue_total`.

## Trade.lean (position trades)

* Restated: `Trade.Pool.rebuild_spec`, `collect_spec`, `run_spec`, `run_kernel`, `run_rounded`, `run_plain`.
* Added: `rebuilds`, `Trade.Quote.rounding`, `Trade.Pool.rebuild_left`, `run_steps`, `run_rounding`, `run_leftover`,
  `run_accounts`, `run_free`.
* Retired: Quote.compounded, Quote.seed, Quote.onInput (fee compounding and one-token fees are gone).

## Hedge.lean, Funding.lean

Unchanged statements. Funding carry is gone: the carry and cover fields of `Hedge.State` are always zero in
the program, so the theorems hold as the special case; `Hedge.carried_worth` and the carry part of
`Hedge.Recorded.start_kept` describe removed code and are left as true but vacuous for the program.
