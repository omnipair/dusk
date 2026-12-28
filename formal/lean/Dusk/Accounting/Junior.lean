import Mathlib.Tactic

/-!
# Entering and leaving the junior tranche

`TrancheCapital::issue` and `convert_queued`. A receipt is a claim on the junior backing.
Both directions round against the caller, so neither can move value from the holders who
stay.
-/

namespace Dusk

namespace Shares

/-- Junior reserve shares and the receipts on them. -/
structure Pool where
  backing : ℕ
  receipts : ℕ

namespace Pool

variable (p : Pool)

/-- `issue`: receipts for `a` reserve shares. -/
def enter (a : ℕ) : ℕ := if p.receipts = 0 then a else a * p.receipts / p.backing
/-- `convert_queued`: reserve shares for `r` receipts. -/
def exit (r : ℕ) : ℕ := r * p.backing / p.receipts

variable {p}

/-- An entry never lowers the backing of a receipt that was there before. -/
theorem enter_backing {a : ℕ} (h : 0 < p.receipts) :
    p.backing * (p.receipts + p.enter a) ≤ (p.backing + a) * p.receipts := by
  unfold enter
  rw [ite_eq_right h.ne']
  have := Nat.div_mul_le_self (a * p.receipts) p.backing
  nlinarith

/-- An exit never lowers the backing of a receipt that stays. -/
theorem exit_backing {r : ℕ} (hr : r ≤ p.receipts) :
    p.exit r ≤ p.backing ∧ p.backing * (p.receipts - r) ≤ (p.backing - p.exit r) * p.receipts := by
  unfold exit
  have h1 := Nat.div_mul_le_self (r * p.backing) p.receipts
  have h2 : r * p.backing / p.receipts ≤ p.backing := by
    apply Nat.div_le_of_le_mul
    exact Nat.mul_le_mul_right _ hr
  refine ⟨h2, ?_⟩
  obtain ⟨k, hk⟩ := Nat.exists_eq_add_of_le hr
  obtain ⟨m, hm⟩ := Nat.exists_eq_add_of_le h2
  generalize r * p.backing / p.receipts = s at *
  rw [show p.receipts - r = k by omega, show p.backing - s = m by omega]
  have e1 : p.backing * p.receipts = p.backing * r + p.backing * k := by rw [hk]; ring
  have e2 : p.backing * p.receipts = s * p.receipts + m * p.receipts := by rw [hm]; ring
  nlinarith

/-- Entering and leaving again returns at most what went in. -/
theorem enter_exit {a : ℕ} :
    (Pool.mk (p.backing + a) (p.receipts + p.enter a)).exit (p.enter a) ≤ a ∨ p.receipts = 0 := by
  rcases Nat.eq_zero_or_pos p.receipts with h | h
  · exact Or.inr h
  left
  unfold exit
  dsimp only
  have hb : p.enter a * p.backing ≤ a * p.receipts := by
    unfold enter; rw [ite_eq_right h.ne']; exact Nat.div_mul_le_self _ _
  apply Nat.div_le_of_le_mul
  nlinarith

/-- Leaving and entering again returns at most the receipts given up. -/
theorem exit_enter {r : ℕ} (hr : r < p.receipts) (hs : p.exit r < p.backing) :
    (Pool.mk (p.backing - p.exit r) (p.receipts - r)).enter (p.exit r) ≤ r := by
  have h1 : p.exit r * p.receipts ≤ r * p.backing := Nat.div_mul_le_self _ _
  unfold enter
  dsimp only
  rw [ite_eq_right (by omega)]
  obtain ⟨k, hk⟩ := Nat.exists_eq_add_of_le hr.le
  obtain ⟨m, hm⟩ := Nat.exists_eq_add_of_le hs.le
  generalize p.exit r = s at *
  rw [show p.receipts - r = k by omega, show p.backing - s = m by omega]
  apply Nat.div_le_of_le_mul
  rw [hk, hm] at h1
  nlinarith

/-- A first entry gets one receipt per reserve share. -/
theorem enter_first {a : ℕ} (h : p.receipts = 0) : p.enter a = a := by
  unfold enter; rw [ite_eq_left h]

/-- An entrant loses less than the backing of one receipt to rounding. -/
theorem enter_loss {a : ℕ} (h : 0 < p.receipts) (hb : 0 < p.backing) :
    a * p.receipts < (p.enter a + 1) * p.backing := by
  unfold enter
  rw [ite_eq_right h.ne']
  exact Nat.lt_succ_iff.2 le_rfl |> (Nat.div_lt_iff_lt_mul hb).1

end Pool

end Shares

end Dusk
