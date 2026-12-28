import Dusk.Accounting.Debt
import Dusk.Arithmetic.MulDiv
import Mathlib.Tactic.Positivity

/-!
# The debt an hLP exit burns

`hlp_exit_debt_shares` and `hlp_exit_debt_repaid` in `liquidity/hlp/engine.rs`: an exit burns at least its
fraction of the vault's debt, rounded up, so those who stay never owe more per receipt.

Retired with the code they described (removed in 3b83a06e and later): `claimError`, `step`
(`hlp_debt_step_atoms`), `continuousLive`, `canonical` and `choose`/`tried`
(`canonical_debt_for_proportional_claim_with_carry`), their theorems, and `Ownership`
(`reconstruct_hlp_ownership`). See `formal/CLAIMS-hlp.md`.
-/

namespace Dusk

namespace HlpDebt

variable {N i : ℕ}

/-! ## Exits -/

/-- `hlp_exit_debt_shares`: the debt shares burned with `amount` of `supply` receipts. -/
def exitShares (N shares i amount supply : ℕ) : ℕ :=
  let debt := Debt.ofShares N shares i
  let owed := min (cdiv (shares * i * amount) (supply * N)) debt
  max (shares * amount / supply) (shares - ((debt - owed + 1) * N - 1) / i)

section Exit

variable {shares amount supply : ℕ}

theorem exitShares_le (h : amount ≤ supply) : exitShares N shares i amount supply ≤ shares := by
  unfold exitShares
  refine max_le ?_ (Nat.sub_le _ _)
  apply Nat.div_le_of_le_mul
  rw [mul_comm supply]
  exact Nat.mul_le_mul_left _ h

/-- Enough shares are burned: the debt removed reaches the exiting holder's part. -/
theorem exitShares_covers (hN : 0 < N) (h : amount ≤ supply) :
    Debt.ofShares N (shares - exitShares N shares i amount supply) i ≤
      Debt.ofShares N shares i -
        min (cdiv (shares * i * amount) (supply * N)) (Debt.ofShares N shares i) := by
  have hle := exitShares_le (N := N) (i := i) (shares := shares) h
  unfold exitShares at *
  dsimp only at *
  generalize Debt.ofShares N shares i -
    min (cdiv (shares * i * amount) (supply * N)) (Debt.ofShares N shares i) = left at *
  have h1 : shares - max (shares * amount / supply) (shares - ((left + 1) * N - 1) / i) ≤
      ((left + 1) * N - 1) / i := by omega
  unfold Debt.ofShares
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hN, Nat.succ_eq_add_one]
  have h2 := (Nat.mul_le_mul_right i h1).trans (Nat.div_mul_le_self _ _)
  have h3 : 0 < (left + 1) * N := by positivity
  omega

/-- The remaining holders never owe more per receipt than before the exit. -/
theorem exit_protects_remaining (hN : 0 < N) (h : amount ≤ supply) (hs : 0 < supply) :
    Debt.ofShares N (shares - exitShares N shares i amount supply) i * (N * supply) ≤
      shares * i * (supply - amount) := by
  have h1 := exitShares_covers (i := i) (shares := shares) hN h
  have h2 : Debt.ofShares N shares i * N ≤ shares * i := Nat.div_mul_le_self _ _
  have h3 : shares * i * amount ≤ cdiv (shares * i * amount) (supply * N) * (supply * N) :=
    (cdiv_le_iff (Nat.mul_pos hs hN)).1 le_rfl
  refine (Nat.mul_le_mul_right _ h1).trans ?_
  generalize Debt.ofShares N shares i = debt at *
  generalize cdiv (shares * i * amount) (supply * N) = owed at *
  generalize shares * i = X at *
  rcases le_total owed debt with hod | hod
  · rw [min_eq_left hod, Nat.sub_mul, Nat.mul_sub]
    have h4 : debt * (N * supply) ≤ X * supply := by
      calc debt * (N * supply) = debt * N * supply := by ring
        _ ≤ X * supply := Nat.mul_le_mul_right _ h2
    have h5 : X * amount ≤ owed * (N * supply) := by
      calc X * amount ≤ owed * (supply * N) := h3
        _ = owed * (N * supply) := by ring
    omega
  · rw [min_eq_right hod, Nat.sub_self, Nat.zero_mul]
    exact Nat.zero_le _

/-- Fewer shares, down to the floored proportion, would not have been enough. -/
theorem exitShares_minimal (hN : 0 < N) (hi : 0 < i) {n : ℕ}
    (hn : shares * amount / supply ≤ n) (hns : n ≤ shares)
    (hc : Debt.ofShares N (shares - n) i ≤ Debt.ofShares N shares i -
      min (cdiv (shares * i * amount) (supply * N)) (Debt.ofShares N shares i)) :
    exitShares N shares i amount supply ≤ n := by
  unfold exitShares
  dsimp only
  refine max_le hn ?_
  generalize Debt.ofShares N shares i -
    min (cdiv (shares * i * amount) (supply * N)) (Debt.ofShares N shares i) = left at *
  have h1 : shares - n ≤ ((left + 1) * N - 1) / i := by
    rw [Nat.le_div_iff_mul_le hi]
    unfold Debt.ofShares at hc
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hN, Nat.succ_eq_add_one] at hc
    omega
  omega

end Exit

end HlpDebt

end Dusk
