# hLP economic specification (for the Lean models)

Differential checked against the program code of `424cb397` (`6cca9378` plus the fixes of F8, F5 and two audit findings; the same program code as `f55fc7fd`).

Program: `6cca9378` (the hLP redesign of `3b83a06e` and later). The promises were extracted on 2026-12-27
before the models were ported (and this file written during the port), from the program README
(`programs/dusk/README.md`), the doc comments in `transitions/liquidity/hlp/*.rs`, `transitions/amm/swap.rs`,
`transitions/leverage.rs`, and a written list of what Dusk promises each kind of user. Citations are
`file:line` in the program at `424cb397`; later commits may move them.

Method (adopted from the external review): every model is the algorithm these sources document, and every
theorem is one of the promises below. Where the code and a promise disagree, that is a finding (section 8),
not a model edit. Each promise is labelled with its evidence: **proved** (Lean, full domain), **tested**
(differential on seeds 1-4), or **open**.

## 0. Units and shared mechanisms

* A market unit is `10^-D` token, `D = max(12, decimals of either mint)` (`transitions/amounts.rs:29-35`). An
  atom of a mint with `d` decimals is `u = 10^(D-d)` units.
* Prices are base in quote at the scale `10^18`. `HlpCurvePrices::convert` is `value_at` (base to quote,
  `a·P/10^18`) or `amount_for` (quote to base, `a·10^18/P`), rounded as asked (`hlp/engine.rs:2584`).
* **Settlement rounding** (`hlp/rounding.rs:9-67`). What one rebuild owes a vault `v` of target `t`, paid in
  asset `a`: `lost = u_t + 3` units (`VALUATION_UNITS = 3`), converted to `a` rounded up at the higher of the
  given price and `t`'s price EMA, then to whole atoms of `a` rounded up. Zero for a vault with no srLP, no
  receipts, or frozen. Same asset: 2 atoms, 4 when `a` is the market-unit mint. It is booked as a swap fee of
  that vault alone, outside the curve (`pay_settlement_rounding`, `rounding.rs:131-155`): "it moves neither
  the price nor a hedge".
* **Rounding gap** `hlp_rounding_atoms` (`engine.rs:33-41`): one debt step `⌈index/N⌉` plus one srLP share's
  claim `⌈curve_reserve/supply⌉`, in borrowed atoms. A gap no larger "earns no recovery bonus and opens no
  flash rescue" (`README:469-471`).

## 1. Settlement: the rebuild of both vaults (`settle_hlp_equity`, `prepare_concentrated_hlp_transition_from_end`)

Promises (`engine.rs:300-318`, `README:452-476`):

* **R1** A rebuild keeps each active vault's equity whole at the price the trade ends at: whole srLP shares,
  less the debt, plus the leftover, are worth the equity. Allowance (derived): the shares' worth is
  `shares·OV/S` with `OV = own + ⌈other in target⌉`; the rest is `⌊(S·value mod OV)/S⌋`, so less than one
  market unit is left unaccounted. **proved** `Settlement.Input.settle_accounts`.
* **R2** The debt is fixed first, as the largest whole debt within the vault's claim on the borrowed token;
  shares then follow from equity and debt together, so nothing passes to or from the srLP outside the vault
  through the hedge, and "the vault never owes more than it holds". Allowance (derived from `hlp_debt_within`,
  `engine.rs:277-287`): the debt is at most `index/N` atoms below the claim it was computed from. **proved**
  `within_le`, `within_ge`, `settle_claim_le` (claim of the final shares ≤ debt + `index/N` atoms, in every
  branch), `settle_debt_le` (the debt never exceeds the claim of the shares the equity alone is worth),
  `settle_shares_le`. Exception documented in the code (`engine.rs:353-356`): where a share claims more than a
  debt step, a vault may keep the larger debt and be left short of its claim by less than the claim of the
  shares it gave up (`first - shares`). The README's "never owes more than it holds" holds in value (equity is
  never negative), not always in the borrowed token: see finding H-2.
* **R3** The part of a share a vault can't hold goes to its holders as interest, in whole target atoms
  (`hold_hlp_leftover`, `harvest.rs:45-61`), scaled from principal receipts to live receipts; only the part of
  an atom below that stays in the pool, for the srLP outside the vault (`rounding.rs:12-14`). Allowance
  (derived): `rest - leftover·u_t < u_t` and the identity of R1 leave less than one target atom and one unit
  per rebuild. **proved** `leftover_le`, `leftover_lt`, `outside_lt` (with every receipt live). With receipts
  burned directly (forfeited), their part of the leftover also stays in the pool (`engine.rs:313-314,
  391-398`): see open point S-2.
* **R4** A frozen vault keeps its shares, debt and the reserve its debt funds; it leaves nothing over.
  **proved** `Settlement.Start.frozen_kept` (definitional), **tested**.
* **R5** The new curve reserve is the pool's own tokens, less the leftovers, plus what the new debts fund. A
  trade's rebuild counts the pool's own tokens as the floors of the book and of each equity at the end point;
  a rebuild in place (after a write-off) counts the curve reserve less what the old debts fund and the funding
  paid (`engine.rs:1185-1235`). Every rebuild settles the whole funding an active vault owes
  (`engine.rs:1173-1183`). **proved** `Settlement.Start.reserves_accounts` (each atom counted once), **tested** (`settled`,
  `rebuilt`, `rescue_settled`: 0 mismatches, seeds 1-4).
* **Who pays R3's sub-atom.** Whoever makes a vault rebuild pays `SettlementRounding` (one atom + 3 units, at
  the higher of price and EMA) for it (`README:473-480`); section 5 lists how many rebuilds each operation
  pays. The payment covers R3's loss when the price used for the payment is not below the end price at which
  the loss is valued (cross-asset) - see open point S-3.
* **Pricing point.** A trade's rebuild prices at the trade's end point (`Hedge.Book.point_eq`: the pricing point
  computed from the whole pool is the ordinary reserves exactly). A rebuild after paid funding, a loss or a
  rescue keeps the priced point before it, scaled down its price ray to fit the inventory
  (`preserve_hlp_pricing_point`). Allowance: one unit of one coordinate. **proved** `Refill.within_spec`,
  `Hedge.rescue_keeps_point` (`-y < x'y - xy' < x`, `x' ≤ x`, `y' ≤ y`); **tested** by the `rescue_settled`
  recorder assertion. The executable spot after the refit moves by the fit's rounding (observed ≤ 2.6e-15
  relative): open point R-4.
* **What the next trade reads back** (`HlpCurveBasis::from_inventory`): worth what the ordinary shares are, to
  three curve units of each token. **proved** `Hedge.read_back` (kept, independent of the settlement rule).

## 2. Entry (`deposit_single_sided`, `engine.rs:1706-2003`)

* **E-1 Pricing.** Receipts are priced on the vault's exact value `hlp_exact_nav` (claims before they are
  rounded to atoms, in `2^-20` parts of a unit where the mints allow), before the entry and after its own
  rebuild with the leftover that rebuild holds for the vault: `m = ⌊d·S/(A - d + W)⌋`, `d = min(A - B, paid)`,
  `W` the waiting swap fees scaled by `S/live`, rounded up (`engine.rs:1873-1921`). **tested** `entry`
  (0 mismatches).
* **E-2 Existing holders keep theirs** ("takes nothing from them", `rounding.rs:69-71`, `README:507-508`; "that
  surplus stays with existing holders", `engine.rs:1882-1886`). **proved** `Entry.holders_keep` (value per
  receipt) and `Entry.holders_keep_total` (value and all waiting fees, together).
* **E-3 The entrant gets at least what it paid less a justified allowance.** Documented allowances: the bucket
  premium (buys the entrant's share of the retained surcharge; `premium_covers` shows it is at least that
  share), the entry's settlement rounding (`entry_rounding`: the other vault's one atom + 3 units, at the
  higher of spot and EMA, `rounding.rs:69-84`), and the mint's floor (at most one receipt). **proved**
  `Entry.entrant_total` (upper: worth ≤ paid), `Entry.entrant_ge` (lower: `m+1` receipts are worth more than
  `d`). Not documented and not proved: `A - B ≥ paid - (small)`, i.e. that the entry's own rebuild adds the
  whole backing to the vault's exact value. Measured: it falls short by more than 3 atoms in 234 of 1,485
  seed-1 entries (median 1e-6 of the backing, 90th percentile 5e-4), explained in finding H-1. The entrant bears it
  (`d = A - B`).
* **E-4 Waiting fees.** "An entrant that stays into the payout gets exactly that back" (`engine.rs:1888-1892`).
  With forfeited receipts (`live < S`) the entrant pays `fees·S/live` per receipt and is paid back
  `fees/(live+m)` per receipt: it gets back less, and the holders keep it (part of `holders_keep_total`'s
  slack). Open point E-4.
* **E-5** Restart deposit ≥ 10,000 × dust receipts (**proved** `restart_dust`); first deposit mints the
  deposit and must borrow.

## 3. Exit (`withdraw_single_sided`)

Unchanged by the redesign except F8 (66c73ccf: a borrowed surplus too small to buy anything sells for
nothing, the pool keeps it and the exit goes through; modelled in `Exit.sell`). An exit burns at least its fraction of the debt, rounded up ("every rounding falls on the holder who
leaves"): **proved** `HlpDebt.exit_protects_remaining`, `Exit.cohort_kept`, `Exit.exit_kept`; **tested**
`exit`, `guided_exit`, `hlp_exit`, `hlp_exit_repaid`. Since 2.1.0 an exit where the pool has an ordinary book
exchanges its residual at the mark instead of selling it on the curve: **proved** `Exit.settleMark_kept`,
model `Exit.settleMark`, **tested** by the same `exit` and `guided_exit` records (which now carry the book flag). Exits pay no settlement rounding (`README:487`); the
`settle_hlp_funding` rebuild before an exit rebuilds both vaults unpaid (open point S-1).

## 4. Flash rescue (`price_hlp_flash_recovery`, `settle_hlp_flash_recovery`, `flash.rs:58-560`)

Quote (partial rescue; amounts in market units, `atom`/`pay` units per target/borrowed atom):

1. `opposite = ⌊borrowed/pay⌋`, `gap = debt - opposite`. Rounding alone opens nothing: a frozen vault, a wind
   down, or a gap above `hlp_rounding_atoms` (`flash.rs:97-109`).
2. Discount ramp `most = min(500, ⌊(gap - exempt - rounding)·8000/opposite⌋)` bps, 500 with no claim; a gap from
   a write-off or rounding earns none (`flash.rs:114-127`).
3. Judged equity at the reference (symmetric EMA): "a shortfall rounds up and a surplus down, against the
   vault" (`flash.rs:190-204`); negative refused. Allowance: under one unit, against the vault.
4. A payment clears the shortfall at the reference and buys collateral beyond it at the release price
   `max(EMA, spot)`: `V(p) = ⌊min(p,S)·10^18/ref⌋ + ⌊(p-S)⁺·10^18/P⌋` (`flash.rs:229-244`). Allowance: under two
   units, against the vault.
5. The discount is the largest under the ramp that keeps resumed equity positive (`flash.rs:264-280`).
6. Released collateral rounds up and "the payer covers that rounding" (`flash.rs:282-292`): credit ≥ the
   discounted value of the collateral released, at the release price.
7. Resumed equity `= judged + V(payment) - released`, exactly, in market units (`flash.rs:58-61`).

**proved** `Recovery.Rescue.quote_spec` (all of 1-7 as conjuncts), `clears`, `quote_covers`,
`quote_discount_le`, `nav_floor`, `value_le` (a payment is credited at no more than its worth at the
reference); **tested** `rescue` (0 mismatches; every program-only line is the documented EMA band).

Full close (a wind down, or a vault whose collateral at the EMA is worth no more than its debt;
`flash.rs:128-171`): the same ramp (2) on the vault's EMA-point claims, so neither the exempt part nor the
rounding allowance earns a discount; the reserve is credited `⌈(F - ⌈V·d/10^4⌉)/pay⌉` atoms (the payment adds
the transfer fee), where `F` is what arrives of the collateral and `V` no more of it than the vault's point
claim, both valued at the reference and rounded down.
**proved** `Recovery.terminalQuote_pays` (at least 95% of `F`, less a unit), `terminalQuote_within` (a gap
within the exemption and the allowance earns no discount), `terminalQuote_allowance`; **tested**
`rescue_terminal` (0 mismatches; the recordings do not write the allowance and are compared at an allowance of
0, where every recorded close gets 500 bps).

Settle: the vault resumes with that equity; "the ordinary book takes the difference and the repayment, so
book plus equity plus the released collateral is conserved exactly" (`flash.rs:515-519`); both vaults are then
rebuilt (section 1) and the priced point before is kept (`flash.rs:499-510, 561-563`). A rescue pays no
settlement rounding (`README:487`). **proved** `Hedge.rescue_total`, `Hedge.rescue_fair` (at the reference
everyone outside the vault keeps their worth, plus the vault's equity above the judged one),
`Hedge.rescue_settles`, `Hedge.rescue_keeps_point`; **tested** `rescue_settled` (0 mismatches, with resumed
equity from the production pricing function and an explicit price-ray assertion).

## 5. Position trades and swaps (`apply_with_depth_refill`, `trade_rounding`)

* Rebuilds paid per operation (`transitions/liquidity/mod.rs:81-95`, `README:482-487`): spot swap, decrease or
  partial close 1; open or an increase that borrows 2 ("pays for the full close that follows"); full close,
  liquidation quote, liquidate and settle 0 ("no one can repeat it at will, and it must never fail on its
  size"); entry: the other vault's one; exit and rescue: none.
* The payment comes off the input before the quote; a trade no larger than it fails. It is reduced by what the
  vault is sure to earn from the trade's own claimable fee (`rounding.rs:86-129`).
* Booking: fee custody grows by exactly the claimable fee plus the rounding; reserves, debts and ledgers don't
  move. Each leftover atom moves from the curve to `credited` of its token once; `own` (what LPs and vaults
  hold) changes only by the input, the output, kept surcharge, vault interest paid, write-off net of the
  protocol's part, and the leftovers. **proved** `Trade.run_spec`, `run_accounts`, `run_rounding`,
  `run_leftover`, `run_free`, `run_plain`; **tested** `position_trade` (0 mismatches).

## 6. Conservation of settlement rounding and leftover interest (every atom once)

`Settlement.Input.settle_accounts` (equity + debt value = shares' worth + rest + < 1 unit),
`Settlement.outside_lt` (rest = leftover atoms + < 1 atom), `Settlement.Start.reserves_accounts` (reserve +
leftover = own tokens + new debt), `Trade.run_accounts` (each rounding atom in custody once, each leftover
atom in `credited` once, nothing else differs). Together: every unit of a vault's equity is in its shares, in
its holders' interest, or (under one atom and one unit) in the pool for the srLP outside it, which the
operation's rounding payment covers (S-3 aside).

## 7. Open points (awaiting a decision)

* **S-1** Unpaid rebuilds (full close, liquidations, write-off rebuilds, rescue settle, the funding settle
  before exits and order triggers): the README says the vault loses under an atom; no rule says who absorbs
  it. Model: the vault absorbs it (what the code does).
* **S-2** Forfeited receipts' part of a leftover stays in the pool (`engine.rs:313-314, 391-398`), i.e. goes to
  the srLP outside the vault, not to the protocol (`README.md:187` says forfeited shares become protocol
  revenue) and not limited to an atom.
* **S-3** The trade's rounding payment is valued at the trade's start price (or the EMA), the loss at its end
  price. No document promises the payment covers the loss after a large move.
* **E-3**, **E-4** above; **R-4** the executable spot moves by the curve fit's rounding across a rescue settle,
  against "no rescue moves the executable price".

## 8. Findings (spec vs code)

* **H-1 (Low).** An entry's own rebuild keeps whole the vault equity of `integrated_curve_state_nad`, whose
  opposite claim is rounded down to a whole market unit (`HlpCurveBasis::from_inventory`,
  `transitions/amm/mod.rs:1278-1281`), and drops the forfeited receipts' share of the whole leftover
  (`engine.rs:391-398`). B is the exact NAV, so both losses fall on the entrant (`d = A - B`) and go to the
  outside srLP; existing holders keep exactly B. Decomposition, exact on all 234 seed-1 lines short by more
  than 3 atoms: shortfall = U (unit floor) + F (forfeited cut) - P (the vault's share of what the rebuild
  leaves in the pool). Bound per entry: one opposite-token unit at spot plus 2 target units, plus
  `f * min(share value, equity)` with `f` the forfeited fraction. Example: seed 1, entry line 73: a deposit of
  703,687,441,877 atoms is credited 1,175,354 atoms less (1.7e-6), all U. Contradicts `rounding.rs:69-71`
  ("priced on their exact value") and `README:473-474` ("only the last part of a target atom is lost").
* **H-2 (Informational).** R2's exception: a vault may keep a debt above its shares' claim by less than the
  claim of the shares it gave up; "never owes more than it holds" holds in value, not in the borrowed token.
  Proved bound: `settle_debt_le`.
* **H-3 (to measure).** `VALUATION_UNITS` counts a claim's lost unit as a target unit, but the opposite claim
  loses an opposite unit (H-1's U): where an opposite unit is worth more than a target atom (price ratio
  above `10^(12 - target decimals)`), a trade's payment of one atom and 3 target units may not cover a rebuild.
* **R-4 (Informational).** The executable spot moves by the curve fit's rounding across a rescue settle
  (observed at most 2.6e-15 relative), against "no rescue moves the executable price".
* **E-4 (Informational).** With forfeited receipts, an entrant gets back less of the waiting fees than it paid
  for them; the holders keep it.
