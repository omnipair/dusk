import Dusk.Accounting.Debt
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Positivity
import Mathlib.Data.Rat.Defs
import Mathlib.Algebra.Order.Field.Rat

/-!
# Pool shares, tranches and hLP funding headroom

`transitions/liquidity/mod.rs`, `transitions/ledger.rs`, `tranches/tranche_capital.rs`
and `hlp_funding_headroom`.
-/

namespace Dusk

namespace Shares

/-! ## Shares of a reserve

One lemma pair covers srLP over each curve reserve and junior receipts over junior
reserve shares: `S` shares own `R`. -/

variable {R S r s : ℕ}

/-- `reserve_for_srlp_mint_ceil`, and any mint whose shares are floored: the reserve per
share never falls. -/
theorem mint_price (h : s * R ≤ r * S) : R * (S + s) ≤ (R + r) * S := by
  nlinarith

/-- `reserve_for_burn`: a floored payout never lowers the reserve per share. -/
theorem burn_price : R * (S - s) ≤ (R - s * R / S) * S := by
  have h1 : s * R / S * S ≤ s * R := Nat.div_mul_le_self _ _
  rw [Nat.mul_sub, Nat.sub_mul, mul_comm s R] at *
  exact Nat.sub_le_sub_left h1 _

/-- Minting and burning the same shares never returns more than was paid in. -/
theorem mint_burn (h : s * R ≤ r * S) : s * (R + r) / (S + s) ≤ r := by
  apply Nat.div_le_of_le_mul
  nlinarith

/-- The ceiled charge for a floored mint stays within the depositor's maximum, so the two
`require_gte!` checks of `preview_add_liquidity` cannot fail. -/
theorem mint_within_max {maxCredit : ℕ} (hS : 0 < S) (h : s ≤ maxCredit * S / R) :
    cdiv (s * R) S ≤ maxCredit := by
  rw [cdiv_le_iff hS]
  exact (Nat.mul_le_mul_right _ h).trans (Nat.div_mul_le_self _ _)

/-- `TrancheCapital::issue`: receipts for `s` shares when `Q` receipts own `J` shares. -/
theorem issue_price {J Q : ℕ} : J * (Q + s * Q / J) ≤ (J + s) * Q := by
  apply mint_price
  exact Nat.div_mul_le_self _ _

/-! ## hLP funding headroom -/

/-- `hlp_funding_headroom`. -/
def headroom (N cash debtShares index : ℕ) : ℕ :=
  (cdiv ((cash + 1) * N) index - 1 - debtShares) * index / N

/-- The headroom is exact: an amount is within it if and only if the shares it mints
keep the vault's indexed debt within cash. -/
theorem headroom_exact {N cash debtShares index amount : ℕ} (hN : 0 < N) (hi : 0 < index)
    (h0 : 0 < amount) :
    amount ≤ headroom N cash debtShares index ↔
      Debt.ofShares N (debtShares + Debt.toShares N amount index) index ≤ cash := by
  unfold headroom Debt.ofShares Debt.toShares
  rw [Nat.le_div_iff_mul_le hN, ← Nat.lt_succ_iff (n := cash), Nat.div_lt_iff_lt_mul hN,
    Nat.succ_eq_add_one]
  -- Both sides say that `debtShares + ceil (amount N / index)` stays below the ceiling.
  have hc : ∀ q, cdiv ((cash + 1) * N) index ≤ q ↔ (cash + 1) * N ≤ q * index :=
    fun q => cdiv_le_iff hi
  generalize cdiv ((cash + 1) * N) index = c at *
  have hk : ∀ k, amount * N ≤ k * index ↔ (amount * N + (index - 1)) / index ≤ k := by
    intro k
    rw [← Nat.lt_succ_iff (n := k), Nat.div_lt_iff_lt_mul hi, Nat.succ_mul]
    omega
  rw [hk]
  have hpos : 0 < (amount * N + (index - 1)) / index := by
    apply Nat.div_pos _ hi
    have : 0 < amount * N := Nat.mul_pos h0 hN
    omega
  generalize (amount * N + (index - 1)) / index = k at *
  have h2 := hc (debtShares + k)
  constructor
  · intro h
    by_contra hcon
    push Not at hcon
    have := h2.2 hcon
    omega
  · intro h
    have : ¬ c ≤ debtShares + k := fun hcon => absurd (h2.1 hcon) (not_le.2 h)
    omega

/-! ## Losses fall on junior first -/

/-- State of `TrancheCapital::absorb_loss`: funded value, all shares, junior shares and
value already burned in excess. -/
structure Capital where
  value : ℕ
  total : ℕ
  junior : ℕ
  excess : ℕ

/-- `absorb_loss`, together with the loss leaving the funded value. -/
def Capital.absorb (c : Capital) (loss : ℕ) : Capital :=
  let credit := min c.excess loss
  let uncovered := loss - credit
  if uncovered = 0 then
    { c with value := c.value - loss, excess := if c.junior = 0 then 0 else c.excess - credit }
  else
    let burn := cdiv (uncovered * c.total) c.value
    if burn ≤ c.junior then
      { value := c.value - loss, total := c.total - burn, junior := c.junior - burn,
        excess := if c.junior - burn = 0 then 0
          else c.excess - credit + (burn * c.value / c.total - uncovered) }
    else { value := c.value - loss, total := c.total - c.junior, junior := 0, excess := 0 }

namespace Capital

variable {c : Capital} {loss : ℕ}

/-- Senior shares are never burned. -/
theorem absorb_senior (h : c.junior ≤ c.total) :
    (c.absorb loss).total - (c.absorb loss).junior = c.total - c.junior ∧
      (c.absorb loss).junior ≤ (c.absorb loss).total := by
  unfold absorb
  dsimp only
  split
  · exact ⟨rfl, h⟩
  split
  · dsimp only; omega
  · dsimp only; omega

/-- The proportional burn never exceeds the supply, so its `u64` conversion cannot fail. -/
theorem burn_le_total (hV : 0 < c.value) (hl : loss ≤ c.value) :
    cdiv ((loss - min c.excess loss) * c.total) c.value ≤ c.total := by
  rw [cdiv_le_iff hV, mul_comm]
  exact Nat.mul_le_mul_left _ ((Nat.sub_le _ _).trans hl)

/-- `absorb` when the loss is larger than the carried excess. -/
theorem absorb_of_lt (hu : c.excess < loss) :
    c.absorb loss =
      let burn := cdiv ((loss - c.excess) * c.total) c.value
      if burn ≤ c.junior then
        { value := c.value - loss, total := c.total - burn, junior := c.junior - burn,
          excess := if c.junior - burn = 0 then 0
            else burn * c.value / c.total - (loss - c.excess) }
      else { value := c.value - loss, total := c.total - c.junior, junior := 0, excess := 0 } := by
  have hmin : min c.excess loss = c.excess := min_eq_left hu.le
  unfold absorb
  simp only [hmin, Nat.sub_self, Nat.zero_add]
  rw [ite_eq_right (by omega : ¬ loss - c.excess = 0)]

/-- While junior survives, the shares burned are worth the loss exactly, up to the excess
carried to the next loss; and that excess is below the value of one share. -/
theorem absorb_exact (hV : 0 < c.value) (hS : 0 < c.total) (hl : loss ≤ c.value)
    (hj : 0 < (c.absorb loss).junior) (hu : c.excess < loss) :
    ∃ burn, c.total = (c.absorb loss).total + burn ∧
      (c.absorb loss).excess + loss = c.excess + burn * c.value / c.total ∧
      (c.absorb loss).excess * c.total < c.value := by
  have hburn := burn_le_total (c := c) (loss := loss) hV hl
  rw [min_eq_left hu.le] at hburn
  rw [absorb_of_lt hu] at hj ⊢
  dsimp only at hj ⊢
  have h1 : (loss - c.excess) * c.total ≤ cdiv ((loss - c.excess) * c.total) c.value * c.value :=
    (cdiv_le_iff hV).1 le_rfl
  have h3 : cdiv ((loss - c.excess) * c.total) c.value * c.value <
      (loss - c.excess) * c.total + c.value := by
    by_contra hc
    push Not at hc
    have h4 : 0 < cdiv ((loss - c.excess) * c.total) c.value := by
      rcases Nat.eq_zero_or_pos (cdiv ((loss - c.excess) * c.total) c.value) with h | h
      · rw [h] at hc; omega
      · exact h
    have h5 : cdiv ((loss - c.excess) * c.total) c.value ≤
        cdiv ((loss - c.excess) * c.total) c.value - 1 := by
      rw [cdiv_le_iff hV]
      generalize (loss - c.excess) * c.total = p at *
      rw [Nat.sub_mul, one_mul]; omega
    omega
  generalize cdiv ((loss - c.excess) * c.total) c.value = burn at *
  split at hj
  · rename_i hb
    dsimp only at hj
    rw [ite_eq_left hb]
    dsimp only
    rw [ite_eq_right (by omega : ¬ c.junior - burn = 0)]
    have h2 : loss - c.excess ≤ burn * c.value / c.total := (Nat.le_div_iff_mul_le hS).2 h1
    refine ⟨burn, by omega, by omega, ?_⟩
    have h6 := Nat.div_mul_le_self (burn * c.value) c.total
    rw [Nat.sub_mul]
    omega
  · exact absurd hj (lt_irrefl 0)

/-- Reserve value per share. -/
def price (c : Capital) : ℚ := c.value / c.total

/-- One loss changes the price per share by at least the change in excess per share. -/
theorem absorb_price (hS : 0 < c.total) (hV : 0 < c.value) (hl : loss ≤ c.value)
    (hj : 0 < (c.absorb loss).junior) (hc : c.junior ≤ c.total) :
    c.price + ((c.absorb loss).excess - c.excess : ℚ) / (c.absorb loss).total ≤ (c.absorb loss).price := by
  by_cases hu : c.excess < loss
  · obtain ⟨burn, h1, h2, -⟩ := absorb_exact hV hS hl hj hu
    have hval : (c.absorb loss).value = c.value - loss := by
      unfold absorb; dsimp only; split
      · rfl
      split <;> rfl
    have hT : 0 < (c.absorb loss).total := lt_of_lt_of_le hj (absorb_senior hc).2
    unfold price
    rw [hval]
    generalize (c.absorb loss).total = T at *
    generalize (c.absorb loss).excess = E at *
    have hfloor : ((burn * c.value / c.total : ℕ) : ℚ) ≤ (burn : ℚ) * c.value / c.total := by
      rw [le_div_iff₀ (by exact_mod_cast hS)]
      exact_mod_cast Nat.div_mul_le_self (burn * c.value) c.total
    have h2' : (E : ℚ) + loss = c.excess + ((burn * c.value / c.total : ℕ) : ℚ) := by exact_mod_cast h2
    have h1' : (c.total : ℚ) = T + burn := by exact_mod_cast h1
    rw [Nat.cast_sub hl]
    have hT' : (0 : ℚ) < T := by exact_mod_cast hT
    have hS' : (0 : ℚ) < c.total := by exact_mod_cast hS
    rw [le_div_iff₀ hT', add_mul, div_mul_cancel₀ _ hT'.ne']
    have h3 : (c.value : ℚ) / c.total * T = c.value - burn * c.value / c.total := by
      rw [div_mul_eq_mul_div, eq_sub_iff_add_eq, ← add_div, div_eq_iff hS'.ne', h1']; ring
    rw [h3]
    linarith
  · push Not at hu
    have hz : loss - min c.excess loss = 0 := by omega
    have hj0 : c.junior ≠ 0 := by
      intro h0
      apply absurd hj
      unfold absorb; dsimp only; rw [ite_eq_left hz]; dsimp only; omega
    have hform : c.absorb loss = { c with value := c.value - loss, excess := c.excess - loss } := by
      unfold absorb; dsimp only; rw [ite_eq_left hz, min_eq_right hu, ite_eq_right hj0]
    rw [hform]
    unfold price
    dsimp only
    rw [Nat.cast_sub hl, Nat.cast_sub hu, ← add_div]
    apply le_of_eq; congr 1; ring

/-- **Loss splitting.** Across any sequence of losses that junior survives, the price per
share falls by at most `M · (1/Sₙ − 1/S₀)`, where `M` bounds the carried excess. Since the
excess is below one share's value, all splitting together costs the senior holders less
than one share. -/
theorem absorb_sequence {M : ℚ} (losses : List ℕ) :
    ∀ c : Capital, (∀ k ≤ losses.length, let d := (losses.take k).foldl absorb c
        0 < d.junior ∧ d.junior ≤ d.total ∧ (d.excess : ℚ) ≤ M ∧ losses.sum ≤ c.value ∧ 0 < d.value) →
      c.price - c.excess / c.total - M * (1 / (losses.foldl absorb c).total - 1 / c.total) ≤
        (losses.foldl absorb c).price - (losses.foldl absorb c).excess / (losses.foldl absorb c).total := by
  induction losses with
  | nil => intro c _; simp
  | cons loss rest ih =>
    intro c h
    rw [List.foldl_cons]
    have h0 := h 0 (Nat.zero_le _)
    have h1 := h 1 (by simp)
    simp only [List.take_zero, List.foldl_nil, List.sum_cons, List.take_succ_cons, List.foldl_cons] at h0 h1
    obtain ⟨hj0, ht0, hm0, hs0, hv0⟩ := h0
    obtain ⟨hj1, ht1, hm1, -, hv1⟩ := h1
    have hval : (c.absorb loss).value = c.value - loss := by
      unfold absorb; dsimp only; split
      · rfl
      split <;> rfl
    have hstep := absorb_price (loss := loss) (lt_of_lt_of_le hj0 ht0) hv0 (by omega) hj1 ht0
    have hrest := ih (c.absorb loss) (by
      intro k hk
      have := h (k + 1) (by simpa using hk)
      simp only [List.take_succ_cons, List.foldl_cons, List.sum_cons] at this
      obtain ⟨a, b, d, e, f⟩ := this
      exact ⟨a, b, d, by rw [hval]; omega, f⟩)
    have hT0 : (0 : ℚ) < c.total := by exact_mod_cast lt_of_lt_of_le hj0 ht0
    have hT1 : (0 : ℚ) < (c.absorb loss).total := by exact_mod_cast lt_of_lt_of_le hj1 ht1
    have hle : ((c.absorb loss).total : ℚ) ≤ c.total := by
      have : (c.absorb loss).total ≤ c.total := by
        unfold absorb; dsimp only; split
        · exact le_rfl
        split
        · exact Nat.sub_le _ _
        · exact Nat.sub_le _ _
      exact_mod_cast this
    have hinv : 0 ≤ 1 / ((c.absorb loss).total : ℚ) - 1 / c.total :=
      sub_nonneg.2 (one_div_le_one_div_of_le hT1 hle)
    -- `excess₀ / S₁ - excess₀ / S₀ ≤ M (1 / S₁ - 1 / S₀)`.
    have h3 : (c.excess : ℚ) * (1 / (c.absorb loss).total - 1 / c.total) ≤
        M * (1 / (c.absorb loss).total - 1 / c.total) := mul_le_mul_of_nonneg_right hm0 hinv
    have h4 : (((c.absorb loss).excess : ℚ) - c.excess) / (c.absorb loss).total =
        (c.absorb loss).excess / (c.absorb loss).total - c.excess * (1 / (c.absorb loss).total) := by ring
    have h5 : (c.excess : ℚ) / c.total = c.excess * (1 / c.total) := by ring
    rw [h4] at hstep
    rw [h5]
    linarith

end Capital

end Shares

end Dusk
