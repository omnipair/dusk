import Dusk.Arithmetic.Division
import Mathlib.Data.Nat.Sqrt

/-!
# `isqrt`

Newton's method on `u128` from an eight-bit table seed. `isqrt_eq` proves the
result is the exact floor square root of every `u128`, that the table index is
in range and that nothing overflows.
-/

namespace Dusk

/-- Entry `n` of the compile-time table, where `r` grows by at most one per
entry. -/
def rootsEntry : ℕ → ℕ
  | 0 => 0
  | n + 1 =>
    if (rootsEntry n + 1) * (rootsEntry n + 1) ≤ n + 1 then rootsEntry n + 1 else rootsEntry n

theorem rootsEntry_eq (n : ℕ) : rootsEntry n = Nat.sqrt n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    unfold rootsEntry
    rw [ih]
    have hlow : Nat.sqrt n * Nat.sqrt n ≤ n := Nat.sqrt_le n
    have hup : n < (Nat.sqrt n + 1) * (Nat.sqrt n + 1) := Nat.lt_succ_sqrt n
    symm
    split
    · exact (Nat.eq_sqrt.2 ⟨by assumption, by nlinarith⟩).symm
    · exact (Nat.eq_sqrt.2 ⟨by omega, by omega⟩).symm

/-- `loop { let next = (x + value / x) / 2; if next >= x { return x } x = next }`. -/
def isqrtLoop (value x : ℕ) : Res ℕ :=
  divRemNative value x >>= fun s =>
  padd 128 x s.1 >>= fun sum =>
  if _h : x ≤ sum / 2 then .ok x else isqrtLoop value (sum / 2)
termination_by x
decreasing_by omega

/-- `isqrt`. -/
def isqrt (value : ℕ) : Res ℕ :=
  if value < 2 then .ok value
  else
    -- `shift / 2`, where `shift = (bits.saturating_sub(7).div_ceil(2)) * 2`.
    let half := ((128 - leadingZeros 128 value) - 7 + 1) / 2
    let top := value / 2 ^ (half * 2)
    if top < 256 then isqrtLoop value (shl 128 (rootsEntry top + 1) half) else .panic

/-- AM-GM: a Newton step never goes below the floor root. -/
theorem sqrt_le_newton {value x : ℕ} (hx : 0 < x) : Nat.sqrt value ≤ (x + value / x) / 2 := by
  have hs : Nat.sqrt value * Nat.sqrt value ≤ value := Nat.sqrt_le value
  generalize Nat.sqrt value = s at *
  rw [Nat.le_div_iff_mul_le (by norm_num)]
  rcases Nat.le_total (s * 2) x with h | h
  · exact le_trans h (Nat.le_add_right _ _)
  · obtain ⟨t, ht⟩ : ∃ t, s * 2 = x + t := ⟨s * 2 - x, by omega⟩
    rw [ht]
    refine Nat.add_le_add_left ((Nat.le_div_iff_mul_le hx).2 (le_trans ?_ hs)) _
    zify at ht ⊢
    nlinarith [sq_nonneg ((s : ℤ) - x)]

theorem isqrtLoop_eq {value : ℕ} (hv : 0 < value) : ∀ x : ℕ, Nat.sqrt value ≤ x → x < 2 ^ 126 →
    isqrtLoop value x = .ok (Nat.sqrt value) := by
  have hroot : 0 < Nat.sqrt value := Nat.sqrt_pos.2 hv
  intro x
  induction x using Nat.strong_induction_on with
  | _ x ih =>
    intro hx hx'
    have hx0 : 0 < x := by omega
    have hvx : value < (x + 1) * (x + 1) :=
      lt_of_lt_of_le (Nat.lt_succ_sqrt value) (Nat.mul_le_mul (by omega) (by omega))
    have hq : value / x ≤ x + 2 := by
      rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hx0]; nlinarith
    unfold isqrtLoop
    rw [divRemNative_eq hx0, Res.ok_bind]
    dsimp only
    have h126 : (2 : ℕ) ^ 128 = 4 * 2 ^ 126 := by norm_num
    have h2 : (2 : ℕ) ≤ 2 ^ 126 := by norm_num
    rw [padd_ok (by omega), Res.ok_bind]
    have hlow := sqrt_le_newton (value := value) hx0
    by_cases h : x ≤ (x + value / x) / 2
    · rw [dite_eq_left h]
      refine congrArg Res.ok (le_antisymm ?_ hx)
      rw [Nat.le_sqrt]
      have : x ≤ value / x := by omega
      exact (Nat.le_div_iff_mul_le hx0).1 this
    · rw [dite_eq_right h]
      exact ih _ (by omega) hlow (by omega)

/-- `isqrt` is the exact floor square root of every `u128`. -/
theorem isqrt_eq {value : ℕ} (hv : value < 2 ^ 128) : isqrt value = .ok (Nat.sqrt value) := by
  unfold isqrt
  by_cases h2 : value < 2
  · rw [ite_eq_left h2]
    have : value = 0 ∨ value = 1 := by omega
    rcases this with rfl | rfl <;> simp
  rw [ite_eq_right h2]
  have hsize : Nat.size value ≤ 128 := Nat.size_le.2 hv
  have hbits : 128 - leadingZeros 128 value = Nat.size value := by unfold leadingZeros; omega
  have hlt := Nat.lt_size_self value
  rw [hbits]
  dsimp only
  generalize hh : (Nat.size value - 7 + 1) / 2 = half
  have h7 : Nat.size value ≤ 7 + half * 2 := by omega
  have h61 : half ≤ 61 := by omega
  have hp : 0 < 2 ^ (half * 2) := by positivity
  have htop : value / 2 ^ (half * 2) < 128 := by
    rw [Nat.div_lt_iff_lt_mul hp]
    calc value < 2 ^ Nat.size value := hlt
      _ ≤ 2 ^ (7 + half * 2) := Nat.pow_le_pow_right (by norm_num) h7
      _ = 128 * 2 ^ (half * 2) := by rw [pow_add]; norm_num
  have htop' := Nat.lt_succ_sqrt (value / 2 ^ (half * 2))
  have hval : value < (value / 2 ^ (half * 2) + 1) * 2 ^ (half * 2) := by
    have := Nat.div_add_mod' value (2 ^ (half * 2))
    have := Nat.mod_lt value hp
    rw [add_mul]; omega
  rw [ite_eq_left (by omega), rootsEntry_eq]
  have hs12 : Nat.sqrt (value / 2 ^ (half * 2)) < 12 := by
    rw [Nat.sqrt_lt']; omega
  generalize value / 2 ^ (half * 2) = top at *
  generalize Nat.sqrt top = s at *
  have hsmall : (s + 1) * 2 ^ half < 2 ^ 126 := by
    calc (s + 1) * 2 ^ half ≤ 12 * 2 ^ 61 :=
          Nat.mul_le_mul (by omega) (Nat.pow_le_pow_right (by norm_num) h61)
      _ < 2 ^ 126 := by norm_num
  have hseed : value < ((s + 1) * 2 ^ half) * ((s + 1) * 2 ^ half) := by
    calc value < (top + 1) * 2 ^ (half * 2) := hval
      _ ≤ ((s + 1) * (s + 1)) * 2 ^ (half * 2) := Nat.mul_le_mul_right _ htop'
      _ = _ := by rw [mul_comm half 2, pow_mul']; ring
  rw [shl_of_lt (lt_trans hsmall (by norm_num))]
  exact isqrtLoop_eq (by omega) _ (Nat.sqrt_lt.2 hseed).le hsmall

end Dusk
