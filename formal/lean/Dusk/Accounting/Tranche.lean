import Dusk.Accounting.Controller
import Dusk.Accounting.Deposit
import Dusk.Accounting.Growth
import Dusk.Accounting.Junior
import Dusk.Accounting.Margin

/-!
# The life of a junior receipt

`transitions/tranches`: `junior_exit.rs`, `seed.rs`, the entries and exits of `tranche_capital.rs`, and
`sync_junior_restriction`, `reconcile_junior_receipts` and `absorb_funded_credit_loss` in `market.rs`.

* Splitting an exit never lowers its fee, down to requests of two receipts (`exitFee_total`). A request
  for a single receipt pays nothing.
* Requests, conversions and entries keep the counts of permanent and queued receipts inside the supply
  (`Tranche.request_valid`, `convert_valid`), and a conversion cannot empty a tranche that has permanent
  receipts (`Tranche.convert_alive`).
* A tranche opened by the seed starts with at least 1,000 receipts (`Tranche.seed_opening`).
* Until a tranche can be archived, every remaining senior share could still enter it (`entry_fits`).
* Loss restrictions never cost a leaving holder any of the exercise window (`converts_of_free`), and the
  count of restricted slots is exact between updates (`Clock.sync_at`).
* A credit loss is never larger than the value it is taken from, and while junior survives it doesn't
  lower the value behind a senior share by more than the excess already burned (`creditLoss_senior`).
* Archiving a hollow tranche pays its receipts all that its shares redeem for, and leaves the reserves
  behind every other share where they were (`archive_fair`).
* The borrow rate's cover signal falls only when junior loses value, debt grows or more of a token is
  lent (`coverage_mono`), and without junior every rate with debt can only rise (`wiped_rises`).
-/

namespace Dusk

namespace Junior

/-- `TrancheCapital`: the reserve shares behind the tranche, the receipts on them, and how many of the
receipts are permanent or wait to leave. -/
structure Tranche where
  backing : ℕ
  receipts : ℕ
  permanent : ℕ
  queued : ℕ

/-- `validate`, without the bound on the backing. -/
def Tranche.Valid (t : Tranche) : Prop :=
  t.permanent + t.queued ≤ t.receipts ∧ (0 < t.backing → 0 < t.receipts)

/-! ## Leaving -/

/-- The fee of `JuniorExitTicket::request`: half a percent, rounded up, but never the last receipt. -/
def exitFee (n : ℕ) : ℕ := min (cdiv (n * 50) 10000) (n - 1)

theorem exitFee_eq {n : ℕ} (h : 2 ≤ n) : exitFee n = cdiv n 200 := by
  have h1 : cdiv (n * 50) 10000 = cdiv n 200 := by unfold cdiv; split <;> split <;> omega
  unfold exitFee
  rw [h1]
  apply min_eq_left
  rw [cdiv_le_iff (by norm_num)]
  omega

/-- Leaving always returns something. -/
theorem exitFee_lt {n : ℕ} (h : 0 < n) : exitFee n < n := by
  have : exitFee n ≤ n - 1 := min_le_right _ _
  omega

theorem exitFee_ge {n : ℕ} (h : 2 ≤ n) : n ≤ exitFee n * 200 := by
  rw [exitFee_eq h]; exact (cdiv_le_iff (by norm_num)).1 le_rfl

theorem exitFee_split {a b : ℕ} (ha : 2 ≤ a) (hb : 2 ≤ b) : exitFee (a + b) ≤ exitFee a + exitFee b := by
  rw [exitFee_eq (show 2 ≤ a + b by omega), cdiv_le_iff (by norm_num), Nat.add_mul]
  exact Nat.add_le_add (exitFee_ge ha) (exitFee_ge hb)

/-- **Splitting an exit never lowers its fee**, however many requests it is split into, unless some are
for a single receipt. -/
theorem exitFee_total (l : List ℕ) (h : ∀ n ∈ l, 2 ≤ n) : exitFee l.sum ≤ (l.map exitFee).sum := by
  induction l with
  | nil => exact Nat.zero_le _
  | cons a l ih =>
    have ha := h a List.mem_cons_self
    have hl := fun n hn => h n (List.mem_cons_of_mem a hn)
    rw [List.sum_cons, List.map_cons, List.sum_cons]
    cases l with
    | nil => exact le_rfl
    | cons b l =>
      have hb : 2 ≤ (b :: l).sum := by
        rw [List.sum_cons]; exact (hl b List.mem_cons_self).trans (Nat.le_add_right _ _)
      exact (exitFee_split ha hb).trans (Nat.add_le_add_left (ih hl) _)

/-- `request`: the fee stays with the permanent receipts, the rest waits. -/
def Tranche.request (t : Tranche) (n : ℕ) : Option Tranche :=
  if 0 < t.backing ∧ 0 < n ∧ t.permanent + t.queued + n ≤ t.receipts then
    some ⟨t.backing, t.receipts, t.permanent + exitFee n, t.queued + (n - exitFee n)⟩
  else none

/-- `convert_queued`: the reserve shares paid for `n` queued receipts, and the tranche without them. -/
def Tranche.convert (t : Tranche) (n : ℕ) : Option (ℕ × Tranche) :=
  if 0 < n ∧ 0 < t.backing ∧ n ≤ t.queued then
    some (n * t.backing / t.receipts,
      ⟨t.backing - n * t.backing / t.receipts, t.receipts - n, t.permanent, t.queued - n⟩)
  else none

section
variable {t t' : Tranche} {n paid : ℕ}

/-- A request moves no backing, and every receipt it takes is counted once. -/
theorem Tranche.request_valid (h : t.request n = some t') (ht : t.Valid) :
    t'.Valid ∧ t'.backing = t.backing ∧ t'.receipts = t.receipts ∧
      t'.permanent + t'.queued = t.permanent + t.queued + n := by
  unfold request at h
  split at h
  · rename_i hc
    cases h
    have h1 := exitFee_lt hc.2.1
    unfold Valid at *
    dsimp only
    omega
  · cases h

theorem Tranche.convert_valid (h : t.convert n = some (paid, t')) (ht : t.Valid) :
    t'.Valid ∧ t'.backing + paid = t.backing ∧ t'.receipts + n = t.receipts := by
  unfold convert at h
  split at h
  · rename_i hc
    cases h
    obtain ⟨h1, h2⟩ := ht
    have h3 : n ≤ t.receipts := by omega
    have h4 : n * t.backing / t.receipts ≤ t.backing :=
      Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ h3)
    refine ⟨⟨by dsimp only; omega, ?_⟩, Nat.sub_add_cancel h4, Nat.sub_add_cancel h3⟩
    dsimp only
    intro h5
    by_contra h6
    have h7 : n = t.receipts := by omega
    rw [h7, Nat.mul_div_cancel_left _ (h2 hc.2.1), Nat.sub_self] at h5
    exact absurd h5 (lt_irrefl 0)
  · cases h

/-- **An exit cannot wipe a tranche.** While any receipt is permanent, some backing stays. -/
theorem Tranche.convert_alive (h : t.convert n = some (paid, t')) (ht : t.Valid) (hp : 0 < t.permanent) :
    0 < t'.backing := by
  unfold convert at h
  split at h
  · rename_i hc
    cases h
    obtain ⟨h1, h2⟩ := ht
    have h0 := h2 hc.2.1
    have h3 : n * t.backing / t.receipts < t.backing := by
      rw [Nat.div_lt_iff_lt_mul h0, Nat.mul_comm]
      exact Nat.mul_lt_mul_of_pos_left (by omega) hc.2.1
    dsimp only
    omega
  · cases h

end

/-! ## Entering -/

/-- `JUNIOR_MIN_PERMANENT_RECEIPTS` -/
def least : ℕ := 1000

/-- `enter` for the first holder of a later generation, which has no receipts yet: 1,000 of them become
permanent. -/
def Tranche.opened (shares : ℕ) : Option (ℕ × Tranche) :=
  if least < shares then some (shares - least, ⟨shares, shares, least, 0⟩) else none

/-- `enter_permanent`: the seed's receipts, padded to 1,000 when it opens the tranche. Returns the padding
too. -/
def Tranche.seed (t : Tranche) (shares : ℕ) : ℕ × Tranche :=
  let issued := (Shares.Pool.mk t.backing t.receipts).enter shares
  let padding := if t.receipts = 0 then least - issued else 0
  (padding, ⟨t.backing + shares, t.receipts + issued + padding, t.permanent + issued + padding, t.queued⟩)

theorem Tranche.seed_valid {t : Tranche} {shares : ℕ} (ht : t.Valid) : (t.seed shares).2.Valid := by
  obtain ⟨h1, h2⟩ := ht
  unfold seed Valid
  dsimp only
  refine ⟨by omega, fun h => ?_⟩
  rcases Nat.eq_zero_or_pos t.receipts with h3 | h3
  · rw [ite_eq_left h3]
    unfold least
    omega
  · omega

/-- The tranche the seed opens has at least 1,000 receipts, all permanent, so the next entrant cannot
meet a supply of a few receipts. -/
theorem Tranche.seed_opening {t : Tranche} {shares : ℕ} (h : t.receipts = 0) :
    least ≤ (t.seed shares).2.receipts ∧ least ≤ (t.seed shares).2.permanent := by
  unfold seed
  dsimp only
  rw [ite_eq_left h]
  omega

/-- Later on, the seed enters at the price of every other receipt. -/
theorem Tranche.seed_price {t : Tranche} {shares : ℕ} (h : 0 < t.receipts) :
    t.backing * (t.seed shares).2.receipts ≤ (t.seed shares).2.backing * t.receipts := by
  have h1 := Shares.Pool.enter_backing (p := Shares.Pool.mk t.backing t.receipts) (a := shares) h
  unfold seed
  dsimp only at h1 ⊢
  rw [ite_eq_right h.ne', Nat.add_zero]
  exact h1

/-- `archivable`: each receipt keeps at most a thousandth of its opening backing, or the receipts have
become so cheap that the whole pool could no longer enter. `padding` is the opening's. -/
def archivable (t : Tranche) (padding total : ℕ) : Bool :=
  decide (0 < t.receipts ∧ (t.backing * least * 1000 ≤ t.receipts * (least - padding) ∨
    (2 ^ 64 - 1) * t.backing < cdiv (t.receipts * total * (least - padding)) least))

/-- **A tranche that can't be archived is still open to everyone.** Any part of the senior shares can
enter a tranche opened without padding: the receipts fit their 64 bits. -/
theorem entry_fits {t : Tranche} {total shares : ℕ} (h0 : 0 < t.receipts) (h : archivable t 0 total = false)
    (hs : t.backing + shares ≤ total) :
    0 < t.backing ∧ t.receipts + shares * t.receipts / t.backing < 2 ^ 64 := by
  have h1 := of_decide_eq_false h
  rw [not_and, not_or, not_le, not_lt, Nat.sub_zero] at h1
  obtain ⟨h2, h3⟩ := h1 h0
  have hb : 0 < t.backing := by
    rcases Nat.eq_zero_or_pos t.backing with h4 | h4
    · rw [h4, Nat.zero_mul, Nat.zero_mul] at h2; omega
    · exact h4
  have h5 : cdiv (t.receipts * total * least) least = t.receipts * total := by
    unfold cdiv least
    rw [Nat.mul_mod_left, ite_eq_left rfl, Nat.mul_div_cancel _ (by norm_num), Nat.add_zero]
  rw [h5] at h3
  refine ⟨hb, ?_⟩
  have h6 : t.receipts + shares * t.receipts / t.backing = (t.backing + shares) * t.receipts / t.backing := by
    rw [Nat.add_mul, Nat.mul_add_div hb]
  rw [h6, Nat.div_lt_iff_lt_mul hb]
  calc (t.backing + shares) * t.receipts ≤ total * t.receipts := Nat.mul_le_mul_right _ hs
    _ = t.receipts * total := Nat.mul_comm _ _
    _ ≤ (2 ^ 64 - 1) * t.backing := h3
    _ < 2 ^ 64 * t.backing := Nat.mul_lt_mul_of_pos_right (by norm_num) hb

/-- `reconcile_junior_receipts`: permanent receipts once the tranche learns that holders keep `live`. -/
def Tranche.reconcile (t : Tranche) (live : ℕ) : Option Tranche :=
  if t.permanent + t.queued + live ≤ t.receipts then
    some { t with permanent := t.receipts - t.queued - live }
  else none

/-- Receipts burned directly become permanent; the others keep their claims. -/
theorem Tranche.reconcile_spec {t t' : Tranche} {live : ℕ} (h : t.reconcile live = some t') :
    t'.permanent + t'.queued + live = t'.receipts ∧ t.permanent ≤ t'.permanent ∧
      t'.backing = t.backing ∧ t'.receipts = t.receipts := by
  unfold reconcile at h
  split at h
  · cases h; dsimp only; omega
  · cases h

/-! ## The exercise window -/

/-- Slots spent under a loss restriction: those of closed intervals, and one more than the slot at which
an open interval began. -/
structure Clock where
  slots : ℕ
  since : ℕ

/-- `restricted_slots_at` -/
def Clock.total (c : Clock) (slot : ℕ) : ℕ := c.slots + if c.since = 0 then 0 else slot - (c.since - 1)

/-- `sync_junior_restriction` -/
def Clock.sync (c : Clock) (active : Bool) (slot : ℕ) : Clock :=
  if active then (if c.since = 0 then ⟨c.slots, slot + 1⟩ else c)
  else (if c.since = 0 then c else ⟨c.total slot, 0⟩)

/-- An update counts every slot up to it, and from it on one slot at a time while the restriction lasts. -/
theorem Clock.sync_at {c : Clock} {active : Bool} {slot later : ℕ} (h : c.since ≤ slot + 1) (hl : slot ≤ later) :
    (c.sync active slot).total later = c.total slot + if active then later - slot else 0 := by
  unfold sync total
  cases active with
  | true =>
    rw [ite_eq_left rfl, ite_eq_left rfl]
    by_cases h0 : c.since = 0
    · rw [ite_eq_left h0, ite_eq_left h0]
      dsimp only
      rw [ite_eq_right (Nat.succ_ne_zero slot)]
      omega
    · rw [ite_eq_right h0, ite_eq_right h0, ite_eq_right h0]
      omega
  | false =>
    rw [ite_eq_right Bool.false_ne_true, ite_eq_right Bool.false_ne_true]
    by_cases h0 : c.since = 0
    · rw [ite_eq_left h0, ite_eq_left h0, ite_eq_left h0]
    · rw [ite_eq_right h0]
      dsimp only
      rw [ite_eq_left rfl]

/-- Whether a ticket converts at `clock`, when the market is not blocked. `restricted` counts the
restricted slots since the request; the instruction caps them at the slots since `ready`. -/
def converts (ready expires clock restricted : ℕ) : Bool :=
  decide (ready ≤ clock ∧ clock - ready - min restricted (clock - ready) < expires - ready)

/-- **Restrictions cost a holder nothing.** While fewer slots of the window have passed without a
restriction than the window has, the ticket still converts. -/
theorem converts_of_free {ready expires clock restricted blocked : ℕ} (hw : ready < expires) (h : ready ≤ clock)
    (hb : blocked ≤ restricted) (hf : clock - ready < expires - ready + blocked) :
    converts ready expires clock restricted = true := by
  unfold converts
  apply decide_eq_true
  omega

/-- The window ends: at most `restricted` slots after its plain end. -/
theorem converts_ends {ready expires clock restricted : ℕ} (h : converts ready expires clock restricted = true) :
    ready ≤ clock ∧ clock < expires + restricted := by
  have := of_decide_eq_true h
  omega

/-! ## Credit losses -/

/-- `absorb_funded_credit_loss`, once the loss has left the reserves: `base` and `quote` atoms remain, and
`loss` atoms are missing from base or quote. Both are valued at `mark`. -/
def creditLoss (S : ℕ) (u : Deposit.Units) (mark base quote : ℕ) (isBase : Bool) (loss total junior excess : ℕ) :
    Shares.Capital :=
  let value := if isBase then loss * u.base * mark / S else loss * u.quote
  (Shares.Capital.mk (base * u.base * mark / S + quote * u.quote + value) total junior excess).absorb value

/-- **Junior pays first.** While junior survives, the value behind a share falls by at most what earlier
losses had already burned in excess. -/
theorem creditLoss_senior {S mark base quote loss total junior excess : ℕ} {u : Deposit.Units} {isBase : Bool}
    (hv : 0 < base * u.base * mark / S + quote * u.quote) (hj : junior ≤ total)
    (h : 0 < (creditLoss S u mark base quote isBase loss total junior excess).junior) :
    let value := if isBase then loss * u.base * mark / S else loss * u.quote
    let after := creditLoss S u mark base quote isBase loss total junior excess
    ((base * u.base * mark / S + quote * u.quote + value : ℕ) : ℚ) / total ≤
      (after.value : ℚ) / after.total + excess / after.total ∧
      after.value = base * u.base * mark / S + quote * u.quote := by
  dsimp only
  unfold creditLoss at *
  dsimp only at *
  generalize base * u.base * mark / S + quote * u.quote = kept at *
  generalize (if isBase = true then loss * u.base * mark / S else loss * u.quote) = value at *
  have hval : ((Shares.Capital.mk (kept + value) total junior excess).absorb value).value = kept := by
    unfold Shares.Capital.absorb; dsimp only; split
    · exact Nat.add_sub_cancel _ _
    split <;> exact Nat.add_sub_cancel _ _
  have hle : ((Shares.Capital.mk (kept + value) total junior excess).absorb value).junior ≤ junior := by
    unfold Shares.Capital.absorb; dsimp only; split
    · exact le_rfl
    split
    · exact Nat.sub_le _ _
    · exact Nat.zero_le _
  have ht : 0 < total := by omega
  have h1 := Shares.Capital.absorb_price (c := Shares.Capital.mk (kept + value) total junior excess) (loss := value)
    ht (by dsimp only; omega) (Nat.le_add_left _ _) h hj
  unfold Shares.Capital.price at h1
  refine ⟨?_, hval⟩
  dsimp only at h1
  have h2 : (0 : ℚ) ≤ ((Shares.Capital.mk (kept + value) total junior excess).absorb value).excess /
      ((Shares.Capital.mk (kept + value) total junior excess).absorb value).total := by positivity
  rw [sub_div] at h1
  linarith

/-! ## Archiving -/

/-- The price check of `settle_junior_archive_residual`: spot within `bps` of the average. -/
def close (spot average bps : ℕ) : Bool :=
  decide ((spot - average) + (average - spot) ≤ average * bps / 10000)

/-- `settle_junior_archive_residual`: the tranche's shares leave at the ordinary price, and what they
redeem for becomes growth on the retired receipts. Each growth comes with its remainder. -/
def archive (p : Deposit.Pool) (t : Tranche) (base quote : ℕ) : Deposit.Pool × (ℕ × ℕ) × (ℕ × ℕ) :=
  (p.remove t.backing, Growth.distribute (t.backing * p.base / p.supply) t.receipts base,
    Growth.distribute (t.backing * p.quote / p.supply) t.receipts quote)

/-- **Archiving is an ordinary withdrawal for the retired receipts.** Everything that leaves the pool is
credited to them, down to `2 ^ -64` of an atom, and no other share loses reserves. -/
theorem archive_fair {p : Deposit.Pool} {t : Tranche} {base quote : ℕ} (h : t.backing < p.supply) :
    let out := archive p t base quote
    out.2.1.1 * t.receipts + out.2.1.2 = (p.base - out.1.base) * 2 ^ 64 + base ∧
      out.2.2.1 * t.receipts + out.2.2.2 = (p.quote - out.1.quote) * 2 ^ 64 + quote ∧
      p.base * out.1.supply ≤ out.1.base * p.supply ∧ p.quote * out.1.supply ≤ out.1.quote * p.supply := by
  have hs : 0 < p.supply := by omega
  have h1 := (Deposit.Moves.remove (p := p) .start h).kept hs
  have h2 : ∀ r, t.backing * r / p.supply ≤ r := fun r =>
    Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ h.le)
  have e1 : p.base - (p.base - t.backing * p.base / p.supply) = t.backing * p.base / p.supply :=
    Nat.sub_sub_self (h2 _)
  have e2 : p.quote - (p.quote - t.backing * p.quote / p.supply) = t.backing * p.quote / p.supply :=
    Nat.sub_sub_self (h2 _)
  dsimp only [archive, Deposit.Pool.remove]
  rw [e1, e2]
  exact ⟨Growth.distribute_exact, Growth.distribute_exact, h1.2.1, h1.2.2⟩

/-! ## What the borrow rate reads -/

/-- The debt of one token: shares owed by borrowers, by leverage positions and by the vault it funds, their
index, and the cash left to lend. -/
structure Owed where
  borrowed : ℕ
  isolated : ℕ
  funding : ℕ
  index : ℕ
  cash : ℕ

/-- `total_cash_backed_borrowed` -/
def Owed.lent (N : ℕ) (d : Owed) : ℕ := Debt.ofShares N d.borrowed d.index + Debt.ofShares N d.isolated d.index
/-- `covered_debt` -/
def Owed.covered (N : ℕ) (d : Owed) : ℕ := d.lent N + Debt.ofShares N d.funding d.index
/-- `lending_utilization_bps` -/
def Owed.utilization (N : ℕ) (d : Owed) : ℕ := d.lent N * 10000 / (d.lent N + d.cash)

/-- `tranche_rate_inputs` for the token with debt `d`: junior's part of the reserves over all debt, both at
`mark`, times the part of the token that is not lent. `base` and `quote` are the reserves. -/
def signal (N S W : ℕ) (u : Deposit.Units) (mark : ℕ) (p : Deposit.Pool) (junior : ℕ) (b q d : Owed) : Option ℕ :=
  if d.covered N = 0 then none
  else if junior = 0 then some 0
  else
    Rate.coverage W ((p.base * u.base * mark / S + p.quote * u.quote) * junior / p.supply)
      (b.covered N * u.base * mark / S + q.covered N * u.quote) (d.utilization N)

theorem Owed.utilization_le {N : ℕ} {d : Owed} : d.utilization N ≤ 10000 := by
  unfold utilization
  exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (Nat.le_add_right _ _))

/-- More junior value, less debt or a less lent token never lower the signal. -/
theorem coverage_mono {W junior junior' debt debt' lent lent' s s' : ℕ} (hj : junior ≤ junior') (hd : debt' ≤ debt)
    (hl : lent' ≤ lent) (h : Rate.coverage W junior debt lent = some s)
    (h' : Rate.coverage W junior' debt' lent' = some s') : s ≤ s' := by
  unfold Rate.coverage at h h'
  split at h
  · cases h
  split at h'
  · cases h'
  rename_i h0
  have h1 := Option.some.inj h
  have h2 := Option.some.inj h'
  have h3 : junior * ((10000 - lent) * 100000) / debt ≤ junior' * ((10000 - lent') * 100000) / debt' :=
    Nat.div_le_div (Nat.mul_le_mul hj (Nat.mul_le_mul_right _ (Nat.sub_le_sub_left hl _))) hd h0
  generalize junior * ((10000 - lent) * 100000) / debt = a at *
  generalize junior' * ((10000 - lent') * 100000) / debt' = b at *
  split at h1 <;> split at h2 <;> omega

/-- **Without junior, the rate of a token with debt only rises.** -/
theorem wiped_rises {N S W mark lent : ℕ} {u : Deposit.Units} {p : Deposit.Pool} {b q d : Owed} {c : Rate.Bands}
    (hc : c.Valid) (hd : 0 < d.covered N) : c.move (signal N S W u mark p 0 b q d) lent = .up := by
  unfold signal Rate.Bands.move
  rw [ite_eq_right hd.ne', ite_eq_left rfl]
  dsimp only
  rw [ite_eq_left (Or.inl hc.1)]

end Junior

end Dusk
