import Dusk.Arithmetic.MulDiv

/-!
# What the Kani harnesses assume of the division functions

A model checker can't reason about a 128-bit product divided by an unknown 128-bit number. So the harnesses in
`programs/dusk/src/tests/kani` that cover every input replace `mul_div_rem_u128` and `div_rem_native` by contracts
(`stubs.rs`): any result that a list of inequalities allows. `mulDivRem_contract` and `divRemNative_contract` prove
that the functions always return such a result, so what Kani proves with the contracts holds with the functions.
-/

namespace Dusk

variable {v n d q r : ℕ}

/-- `mul_div_facts` for one of the two factors. -/
def Bounded (d q r factor other : ℕ) : Prop :=
  (d ≤ factor ∨ q < other) ∧ (factor ≠ d ∨ q = other ∧ r = 0) ∧ (factor ≤ d ∨ other ≤ q) ∧
    (d ≤ factor / 2 ∨ q / 2 < other)

/-- `mul_div_facts` in `stubs.rs`. -/
def MulDivFacts (v n d q r : ℕ) : Prop :=
  r < d ∧ Bounded d q r v n ∧ Bounded d q r n v ∧ (d < v ∨ d < n ∨ n ≤ d - v ∨ n - (d - v) ≤ q)

theorem bounded_of_mul (h : q * d + r = v * n) (hr : r < d) (hn : 0 < n) : Bounded d q r v n := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · by_cases hv : d ≤ v
    · exact Or.inl hv
    refine Or.inr (lt_of_not_ge fun hc => ?_)
    have h1 : v * n < d * n := Nat.mul_lt_mul_of_pos_right (not_le.1 hv) hn
    have h2 : n * d ≤ q * d := Nat.mul_le_mul_right d hc
    nlinarith
  · by_cases hv : v = d
    · subst hv
      have h1 : q = n := by
        have h3 : (q * v + r) / v = q := by
          rw [Nat.mul_comm, Nat.mul_add_div (by omega), Nat.div_eq_of_lt hr, Nat.add_zero]
        rw [← h3, h, Nat.mul_div_cancel_left n (by omega)]
      refine Or.inr ⟨h1, ?_⟩
      subst h1
      rw [Nat.mul_comm] at h
      omega
    · exact Or.inl hv
  · by_cases hv : v ≤ d
    · exact Or.inl hv
    refine Or.inr (le_of_not_gt fun hc => ?_)
    have h1 : (q + 1) * d ≤ n * d := Nat.mul_le_mul_right d hc
    have h2 : d * n ≤ v * n := Nat.mul_le_mul_right n (le_of_not_ge hv)
    nlinarith
  · by_cases hv : d ≤ v / 2
    · exact Or.inl hv
    have hv : v < 2 * d := by omega
    have h1 : v * n < 2 * d * n := Nat.mul_lt_mul_of_pos_right hv hn
    refine Or.inr ?_
    have : q < 2 * n := by
      by_contra hc
      have h2 : 2 * n * d ≤ q * d := Nat.mul_le_mul_right d (not_lt.1 hc)
      nlinarith
    omega

/-- The exact quotient and remainder meet every inequality. -/
theorem mulDivFacts_of_mul (h : q * d + r = v * n) (hr : r < d) (hv : 0 < v) (hn : 0 < n) : MulDivFacts v n d q r := by
  refine ⟨hr, bounded_of_mul h hr hn, bounded_of_mul (by rw [h, Nat.mul_comm]) hr hv, ?_⟩
  by_cases h1 : d < v
  · exact Or.inl h1
  by_cases h2 : d < n
  · exact Or.inr (Or.inl h2)
  by_cases h3 : n ≤ d - v
  · exact Or.inr (Or.inr (Or.inl h3))
  refine Or.inr (Or.inr (Or.inr ?_))
  obtain ⟨a, rfl⟩ := Nat.exists_eq_add_of_le (not_lt.1 h1)
  rw [Nat.add_sub_cancel_left] at h3 ⊢
  obtain ⟨b, rfl⟩ := Nat.exists_eq_add_of_lt (not_le.1 h3)
  by_contra hq
  have h4 : q * (v + a) ≤ b * (v + a) := Nat.mul_le_mul_right _ (by omega)
  have h5 : a * (b + 1) ≤ a * v := Nat.mul_le_mul_left a (by omega)
  nlinarith

/-- **`mul_div_rem_u128` meets its contract.** It returns zeros when a factor is zero, and otherwise values that
meet every inequality. It returns an error only when both factors exceed the denominator. -/
theorem mulDivRem_contract (hv : v < 2 ^ 128) (hn : n < 2 ^ 128) (h0 : 0 < d) (hd : d < 2 ^ 128) :
    (mulDivRem v n d = .err ∧ d < v ∧ d < n) ∨
      ∃ q r, mulDivRem v n d = .ok (q, r) ∧
        if v = 0 ∨ n = 0 then q = 0 ∧ r = 0 else MulDivFacts v n d q r := by
  rw [mulDivRem_eq hn h0 hd]
  unfold exactQuotient
  split
  · refine Or.inr ⟨_, _, rfl, ?_⟩
    split
    · rename_i h
      rcases h with rfl | rfl <;> simp
    · rename_i h
      exact mulDivFacts_of_mul (by rw [Nat.mul_comm]; exact Nat.div_add_mod _ _) (Nat.mod_lt _ h0) (by omega) (by omega)
  · rename_i hbig
    refine Or.inl ⟨rfl, ?_, ?_⟩
    · by_contra hc
      refine hbig (lt_of_le_of_lt ?_ hn)
      exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right n (not_lt.1 hc))
    · by_contra hc
      refine hbig (lt_of_le_of_lt ?_ hv)
      rw [Nat.mul_comm]
      exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right v (not_lt.1 hc))

/-- **So does `div_rem_native`**, with `div_rem_contract`. -/
theorem divRemNative_contract (h0 : 0 < d) :
    ∃ q r, divRemNative n d = .ok (q, r) ∧ r < d ∧ q ≤ n ∧ (d ≤ n ∨ q = 0 ∧ r = n) := by
  refine ⟨_, _, divRemNative_eq h0, Nat.mod_lt _ h0, Nat.div_le_self _ _, ?_⟩
  rcases Nat.lt_or_ge n d with h | h
  · exact Or.inr ⟨Nat.div_eq_of_lt h, Nat.mod_eq_of_lt h⟩
  · exact Or.inl h

end Dusk
