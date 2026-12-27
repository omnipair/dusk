import Dusk.Accounting.Hedge
import Dusk.Arithmetic.MulDiv
import Mathlib.Tactic.Linarith

/-!
# Entering a hedged vault

`deposit_single_sided` in `liquidity/hlp/engine.rs`, from `formal/SPEC-hlp.md`, *Entry*. An entry prices its
receipts on the vault's exact value (`hlp_exact_nav`, in parts of a market unit) before it and after its own
rebuild, with the leftover that rebuild holds for the vault. `mint` is that price; `Differential.lean`
compares it with the program on every recorded entry.

* `holders_keep`: new receipts never lower what a receipt is worth. `holders_keep_total`: the receipts
  already there keep at least their value and all the swap fees waiting for the payout, together.
* `entrant_total`: an entrant's part of the vault and of the waiting fees is worth at most what it paid.
  `entrant_ge`: and more than what the entry added to the vault less one receipt. What the entry adds
  (`min (after - before) paid`) is the backing, unless the entry's own rebuild added less: the entrant bears
  that, and keeps none of a surplus (see the spec's open point E-3).
* `premium_covers`: what a deposit pays into the retained surcharge is at least what its shares can claim
  from it later. `restart_dust`: a restart deposit is at least 10,000 times the dust receipts.

Retired with the code they described (the residual test with one debt step, `hlp_debt_step_residual_nad`,
and the canonical-debt settlement): `residual`, `Settled`, `enough`, `residual_mono`, `residual_le`,
`own_atoms`, `canonical_gap`, `settled_gap`, `Accepts`, `settled_reads`, `one_step_short`,
`one_step_refused` and the bitcoin example (see `formal/CLAIMS-hlp.md`).
-/

namespace Dusk

namespace Entry

/-! ## Values of borrowed amounts -/

/-- Distance between two amounts. -/
def gap (a b : ℕ) : ℕ := (a - b) + (b - a)

/-- `asset_value_in_target_nad_with_prices` for the borrowed token: `atoms` in units of the vault's own
token at the price `num / den`, rounded down. -/
def value (num den atoms : ℕ) : ℕ := atoms * num / den

theorem gap_comm (a b : ℕ) : gap a b = gap b a := Nat.add_comm _ _

theorem gap_mono_right {num den s c d : ℕ} (hd : 0 < den) (h : c ≤ d + s) :
    value num den c ≤ value num den d + (value num den s + 1) := by
  unfold value
  have h1 : c * num / den ≤ (d * num + s * num) / den :=
    Nat.div_le_div_right (by rw [← Nat.add_mul]; exact Nat.mul_le_mul_right _ h)
  refine h1.trans ?_
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hd]
  have h2 := Nat.lt_div_mul_add (a := d * num) hd
  have h3 := Nat.lt_div_mul_add (a := s * num) hd
  generalize d * num / den = x at *
  generalize s * num / den = y at *
  generalize d * num = u at *
  generalize s * num = w at *
  have e : (x + (y + 1)).succ * den = x * den + y * den + den + den := by
    rw [Nat.succ_eq_add_one]; ring
  omega

/-- Values of two amounts at most `s` atoms apart differ by at most the value of `s` atoms, and one. -/
theorem gap_value {num den s c d : ℕ} (hd : 0 < den) (h : gap c d ≤ s) :
    gap (value num den c) (value num den d) ≤ value num den s + 1 := by
  unfold gap at h
  have h1 := gap_mono_right (num := num) hd (show c ≤ d + s by omega)
  have h2 := gap_mono_right (num := num) hd (show d ≤ c + s by omega)
  unfold gap
  omega

/-! ## The price of new receipts -/

/-- Receipts for a later deposit. `before` and `after` are the vault's value at the price before the
entry, `paid` the value of the deposit, `waiting` the swap fees not yet paid out, scaled to `supply`. -/
def mint (before after paid waiting supply : ℕ) : ℕ :=
  min (after - before) paid * supply / (after - min (after - before) paid + waiting)

section Mint

variable {before after paid waiting supply : ℕ}

theorem mint_mul_le : mint before after paid waiting supply *
    (after - min (after - before) paid + waiting) ≤ min (after - before) paid * supply :=
  Nat.div_mul_le_self _ _

/-- **An entry never lowers what a receipt is worth.** -/
theorem holders_keep (h : before ≤ after) :
    before * (supply + mint before after paid waiting supply) ≤ after * supply := by
  have h1 := mint_mul_le (before := before) (after := after) (paid := paid) (waiting := waiting) (supply := supply)
  generalize mint before after paid waiting supply = m at *
  have h2 : min (after - before) paid ≤ after - before := min_le_left _ _
  generalize min (after - before) paid = d at *
  obtain ⟨rest, rfl⟩ := Nat.exists_eq_add_of_le (show d ≤ after by omega)
  rw [Nat.add_sub_cancel_left] at h1
  have h3 : before ≤ rest := by omega
  nlinarith [Nat.mul_le_mul_right (supply + m) h3]

/-- An entrant's receipts, and their part of the waiting fees, are worth at most what the entry added,
which is at most what was paid. -/
theorem entrant_le (h : before ≤ after) :
    mint before after paid waiting supply * (after + waiting) ≤
      min (after - before) paid * (supply + mint before after paid waiting supply) := by
  have h1 := mint_mul_le (before := before) (after := after) (paid := paid) (waiting := waiting) (supply := supply)
  generalize mint before after paid waiting supply = m at *
  have h2 : min (after - before) paid ≤ after := (min_le_left _ _).trans (Nat.sub_le _ _)
  generalize min (after - before) paid = d at *
  obtain ⟨rest, rfl⟩ := Nat.exists_eq_add_of_le h2
  rw [Nat.add_sub_cancel_left] at h1
  nlinarith

/-- **An entrant can't buy into fees others earned.** `live` receipts share the `fees` waiting, while the
vault's value is spread over `supply`, which also counts forfeited receipts. The program scales the fees up
by `supply / live`, rounded up. The entrant's part of both is at most `paid`. -/
theorem entrant_total {fees live : ℕ} (h : before ≤ after) (hl : 0 < live) (hs : live ≤ supply) :
    let m := mint before after paid (cdiv (fees * supply) live) supply
    (m * after : ℚ) / (supply + m) + (m * fees : ℚ) / (live + m) ≤ paid := by
  intro m
  have h1 := entrant_le (paid := paid) (waiting := cdiv (fees * supply) live) (supply := supply) h
  have h2 : fees * supply ≤ cdiv (fees * supply) live * live := by
    have := (cdiv_le_iff (p := fees * supply) (q := cdiv (fees * supply) live) hl).1 le_rfl
    linarith
  change m * (after + _) ≤ _ * (supply + m) at h1
  generalize cdiv (fees * supply) live = w at *
  have h3 : min (after - before) paid ≤ paid := min_le_right _ _
  generalize min (after - before) paid = d at *
  have hlq : (0 : ℚ) < live := by exact_mod_cast hl
  have hsq : (live : ℚ) ≤ supply := by exact_mod_cast hs
  have hm : (0 : ℚ) ≤ m := Nat.cast_nonneg _
  have hf : (0 : ℚ) ≤ fees := Nat.cast_nonneg _
  have h1q : (m : ℚ) * (after + w) ≤ d * (supply + m) := by exact_mod_cast h1
  have h2q : (fees : ℚ) * supply ≤ w * live := by exact_mod_cast h2
  have h3q : (d : ℚ) ≤ paid := by exact_mod_cast h3
  have hS : (0 : ℚ) < supply + m := by linarith
  have hL : (0 : ℚ) < live + m := by linarith
  -- The waiting fees are worth more per receipt in the charge than in the payout.
  have h4 : (fees : ℚ) / (live + m) ≤ w / (supply + m) := by
    rw [div_le_div_iff₀ hL hS]
    have h5 : (0 : ℚ) ≤ w - fees := by
      have : (fees : ℚ) * live ≤ w * live := (mul_le_mul_of_nonneg_left hsq hf).trans h2q
      linarith [le_of_mul_le_mul_right this hlq]
    nlinarith [mul_nonneg h5 hm]
  calc (m * after : ℚ) / (supply + m) + (m * fees : ℚ) / (live + m)
      = m * after / (supply + m) + m * (fees / (live + m)) := by rw [mul_div_assoc (m : ℚ) fees]
    _ ≤ m * after / (supply + m) + m * (w / (supply + m)) := by
        linarith [mul_le_mul_of_nonneg_left h4 hm]
    _ = m * (after + w) / (supply + m) := by field_simp
    _ ≤ d := by rw [div_le_iff₀ hS]; exact h1q
    _ ≤ paid := h3q

/-- What an entrant's receipts and its part of the waiting fees are worth, at most what the entry added to
the vault: the core of `entrant_total` and `holders_keep_total`. -/
theorem entrant_worth_le {fees live : ℕ} (h : before ≤ after) (hl : 0 < live) (hs : live ≤ supply) :
    let m := mint before after paid (cdiv (fees * supply) live) supply
    (m * after : ℚ) / (supply + m) + (m * fees : ℚ) / (live + m) ≤ min (after - before) paid := by
  intro m
  have h1 := entrant_le (paid := paid) (waiting := cdiv (fees * supply) live) (supply := supply) h
  have h2 : fees * supply ≤ cdiv (fees * supply) live * live := by
    have := (cdiv_le_iff (p := fees * supply) (q := cdiv (fees * supply) live) hl).1 le_rfl
    linarith
  change m * (after + _) ≤ _ * (supply + m) at h1
  generalize cdiv (fees * supply) live = w at *
  generalize min (after - before) paid = d at *
  have hlq : (0 : ℚ) < live := by exact_mod_cast hl
  have hsq : (live : ℚ) ≤ supply := by exact_mod_cast hs
  have hm : (0 : ℚ) ≤ m := Nat.cast_nonneg _
  have hf : (0 : ℚ) ≤ fees := Nat.cast_nonneg _
  have h1q : (m : ℚ) * (after + w) ≤ d * (supply + m) := by exact_mod_cast h1
  have h2q : (fees : ℚ) * supply ≤ w * live := by exact_mod_cast h2
  have hS : (0 : ℚ) < supply + m := by linarith
  have hL : (0 : ℚ) < live + m := by linarith
  have h4 : (fees : ℚ) / (live + m) ≤ w / (supply + m) := by
    rw [div_le_div_iff₀ hL hS]
    have h5 : (0 : ℚ) ≤ w - fees := by
      have : (fees : ℚ) * live ≤ w * live := (mul_le_mul_of_nonneg_left hsq hf).trans h2q
      linarith [le_of_mul_le_mul_right this hlq]
    nlinarith [mul_nonneg h5 hm]
  calc (m * after : ℚ) / (supply + m) + (m * fees : ℚ) / (live + m)
      = m * after / (supply + m) + m * (fees / (live + m)) := by rw [mul_div_assoc (m : ℚ) fees]
    _ ≤ m * after / (supply + m) + m * (w / (supply + m)) := by
        linarith [mul_le_mul_of_nonneg_left h4 hm]
    _ = m * (after + w) / (supply + m) := by field_simp
    _ ≤ d := by rw [div_le_iff₀ hS]; exact h1q

/-- **Existing holders keep theirs, waiting fees included.** The receipts already there, `supply` of them, own
`supply / (supply + m)` of the vault after the entry and `live / (live + m)` of the fees waiting for the payout;
together that is at least the value they had before and all of those fees. -/
theorem holders_keep_total {fees live : ℕ} (h : before ≤ after) (hl : 0 < live) (hs : live ≤ supply) :
    let m := mint before after paid (cdiv (fees * supply) live) supply
    (before : ℚ) + fees ≤ (supply * after : ℚ) / (supply + m) + (live * fees : ℚ) / (live + m) := by
  intro m
  have h1 := entrant_worth_le (paid := paid) (fees := fees) h hl hs
  change (m * after : ℚ) / (supply + m) + (m * fees : ℚ) / (live + m) ≤ _ at h1
  have h2 : ((min (after - before) paid : ℕ) : ℚ) ≤ after - before := by
    have := min_le_left (after - before) paid
    have h3 : ((after - before : ℕ) : ℚ) = after - before := by rw [Nat.cast_sub h]
    calc ((min (after - before) paid : ℕ) : ℚ) ≤ ((after - before : ℕ) : ℚ) := by exact_mod_cast this
      _ = _ := h3
  have hlq : (0 : ℚ) < live := by exact_mod_cast hl
  have hsq : (live : ℚ) ≤ supply := by exact_mod_cast hs
  have hm : (0 : ℚ) ≤ m := Nat.cast_nonneg _
  have hS : (0 : ℚ) < supply + m := by linarith
  have hL : (0 : ℚ) < live + m := by linarith
  have e1 : (supply * after : ℚ) / (supply + m) = after - m * after / (supply + m) := by field_simp; ring
  have e2 : (live * fees : ℚ) / (live + m) = fees - m * fees / (live + m) := by field_simp; ring
  rw [e1, e2]
  linarith

/-- **An entrant gets what it added, less at most one receipt.** Valued with the waiting fees as the price
charges them, `m` receipts and one more are worth more than what the entry added to the vault, `d`. With
`entrant_le`, the entrant's receipts are worth between `d` less one receipt and `d`. -/
theorem entrant_ge (h : 0 < after - min (after - before) paid + waiting) :
    min (after - before) paid * (supply + mint before after paid waiting supply) <
      (mint before after paid waiting supply + 1) * (after + waiting) := by
  have h1 : min (after - before) paid * supply < (mint before after paid waiting supply + 1) *
      (after - min (after - before) paid + waiting) := by
    unfold mint
    rw [Nat.mul_comm (_ / _ + 1)]
    exact Nat.lt_mul_div_succ _ h
  generalize mint before after paid waiting supply = m at *
  have h2 : min (after - before) paid ≤ after := (min_le_left _ _).trans (Nat.sub_le _ _)
  generalize min (after - before) paid = d at *
  obtain ⟨rest, rfl⟩ := Nat.exists_eq_add_of_le h2
  rw [Nat.add_sub_cancel_left] at h1
  nlinarith

end Mint

/-! ## The retained surcharge -/

/-- `bucket_premium`: the part of a deposit that goes to the retained surcharge `bucket`, next to a
reserve `reserve` of the same token. -/
def premium (deposit bucket reserve : ℕ) : ℕ := cdiv (deposit * bucket) (reserve + bucket)

/-- The premium is part of the deposit. -/
theorem premium_le (deposit bucket reserve : ℕ) (h : 0 < reserve + bucket) :
    premium deposit bucket reserve ≤ deposit := by
  unfold premium
  rw [cdiv_le_iff h]
  exact Nat.mul_le_mul_left _ (Nat.le_add_left _ _)

/-- **An entry pays for its claim on the surcharge.** The backing `k` that is left owns `k` of
`reserve + k`, and that part of the surcharge, with the premium in it, is at most the premium. -/
theorem premium_covers {deposit bucket reserve k : ℕ} (h : 0 < reserve + bucket)
    (hk : k + premium deposit bucket reserve = deposit) :
    (bucket + premium deposit bucket reserve) * k ≤ premium deposit bucket reserve * (reserve + k) := by
  have h1 := (cdiv_le_iff (p := deposit * bucket) (q := premium deposit bucket reserve) h).1 le_rfl
  generalize premium deposit bucket reserve = p at *
  subst hk
  nlinarith

/-- A deposit that restarts a rounded-down vault is at least 10,000 times the receipts left in it, so those
own at most one part in 10,001 of the new vault. -/
theorem restart_dust {left deposit : ℕ} (h : left * 10000 ≤ deposit) : left * 10001 ≤ left + deposit := by
  linarith

end Entry

end Dusk
