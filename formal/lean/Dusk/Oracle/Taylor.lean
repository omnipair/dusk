import Dusk.Interval.Exp
import Mathlib.RingTheory.PowerSeries.Inverse
import Mathlib.Analysis.SpecificLimits.Normed
import Mathlib.MeasureTheory.Integral.IntervalIntegral.FundThmCalculus

/-!
# Certified quadrature of a quotient

`op_gamm.rs` integrates `N / Z` over a cell by dividing two Taylor models. This file proves
the mathematics: the tail of an exponential series, the error of the quotient polynomial, and
the integral with its error. `Oracle.Cell` proves that the program computes these bounds.
-/

namespace Dusk

namespace Oracle

open Finset Nat

/-! ## Exponential tails -/

/-- The factor by which the program multiplies the last term of an exponential series to bound
everything after it. -/
noncomputable def tailFactor (n : ℕ) (s : ℝ) : ℝ := s / (n + 1) / (1 - s / (n + 2))

theorem tailFactor_mono {n : ℕ} {s S : ℝ} (h0 : 0 ≤ s) (h : s ≤ S) (hS : 0 < 1 - S / (n + 2)) :
    0 ≤ tailFactor n s ∧ tailFactor n s ≤ tailFactor n S := by
  unfold tailFactor
  have hn : (0 : ℝ) < n + 2 := by positivity
  have h1 : s / (n + 2) ≤ S / (n + 2) := by gcongr
  have h2 : 0 < 1 - s / (n + 2) := by linarith
  have h3 : 0 ≤ S := h0.trans h
  refine ⟨by positivity, ?_⟩
  gcongr

theorem exp_tail (n : ℕ) {s x : ℝ} (hs : 0 < 1 - s / (n + 2)) (hx : |x| ≤ s) :
    |Real.exp x - ∑ k ∈ range (n + 1), x ^ k / k !| ≤ s ^ n / n ! * tailFactor n s := by
  have h0 : 0 ≤ s := (abs_nonneg x).trans hx
  have hn : (0 : ℝ) < n + 2 := by positivity
  have hr0 : 0 ≤ s / (n + 2) := by positivity
  have hr1 : s / (n + 2) < 1 := by linarith
  have hsum := Real.summable_pow_div_factorial x
  have e : Real.exp x - ∑ k ∈ range (n + 1), x ^ k / k ! = ∑' k, x ^ (k + (n + 1)) / (k + (n + 1))! := by
    have h1 : Real.exp x = ∑' k : ℕ, x ^ k / k ! := by
      rw [Real.exp_eq_exp_ℝ, NormedSpace.exp_eq_tsum_div]
    rw [h1, ← hsum.sum_add_tsum_nat_add (n + 1)]; ring
  rw [e]
  have hg := (hasSum_geometric_of_lt_one hr0 hr1).mul_left (s ^ (n + 1) / (n + 1)!)
  have hb : ∀ k : ℕ, ‖x ^ (k + (n + 1)) / (k + (n + 1))!‖ ≤ s ^ (n + 1) / (n + 1)! * (s / (n + 2)) ^ k := by
    intro k
    rw [Real.norm_eq_abs, abs_div, abs_pow, abs_of_pos (by positivity : (0 : ℝ) < (k + (n + 1))!)]
    have hf : ((n + 1)! : ℝ) * (n + 2) ^ k ≤ (k + (n + 1))! := by
      have := Nat.factorial_mul_pow_le_factorial (m := n + 1) (n := k)
      rw [add_comm (n + 1) k] at this
      exact_mod_cast this
    have e2 : s ^ (n + 1) / (n + 1)! * (s / (n + 2)) ^ k = s ^ (k + (n + 1)) / ((n + 1)! * (n + 2) ^ k) := by
      rw [div_pow, pow_add s k]; field_simp
    rw [e2]
    gcongr
  refine (tsum_of_norm_bounded hg hb).trans (le_of_eq ?_)
  unfold tailFactor
  rw [Nat.factorial_succ, pow_succ]
  push_cast
  field_simp

/-- A scaled exponential on `[-1, 1]`: its first `n + 1` coefficients and the rest. -/
theorem term_tail (n : ℕ) {α s v : ℝ} (hv : |v| ≤ 1) (hs : 0 < 1 - |s| / (n + 2)) :
    |α * Real.exp (s * v) - ∑ k ∈ range (n + 1), α * s ^ k / k ! * v ^ k| ≤
      |α * s ^ n / n !| * tailFactor n |s| := by
  have hx : |s * v| ≤ |s| := by
    rw [abs_mul]; exact mul_le_of_le_one_right (abs_nonneg _) hv
  have h := exp_tail n hs hx
  have e : α * Real.exp (s * v) - ∑ k ∈ range (n + 1), α * s ^ k / k ! * v ^ k =
      α * (Real.exp (s * v) - ∑ k ∈ range (n + 1), (s * v) ^ k / k !) := by
    rw [mul_sub, mul_sum]; congr 1
    refine sum_congr rfl fun k _ => ?_
    rw [mul_pow]; ring
  rw [e, abs_mul]
  refine (mul_le_mul_of_nonneg_left h (abs_nonneg _)).trans (le_of_eq ?_)
  rw [abs_div, abs_mul, abs_pow, abs_of_pos (by positivity : (0 : ℝ) < n !)]
  ring

/-! ## The quotient polynomial -/

/-- Coefficients of `N / Z` as power series: the division the program carries out. -/
noncomputable def quotient (N Z : ℕ → ℝ) (k : ℕ) : ℝ :=
  PowerSeries.coeff k (PowerSeries.mk N * (PowerSeries.mk Z)⁻¹)

theorem quotient_spec {N Z : ℕ → ℝ} (hZ : Z 0 ≠ 0) (k : ℕ) :
    ∑ p ∈ antidiagonal k, quotient N Z p.1 * Z p.2 = N k := by
  have h : PowerSeries.mk N * (PowerSeries.mk Z)⁻¹ * PowerSeries.mk Z = PowerSeries.mk N := by
    rw [mul_assoc, PowerSeries.inv_mul_cancel _ (by simpa using hZ), mul_one]
  have := congrArg (PowerSeries.coeff k) h
  rw [PowerSeries.coeff_mul] at this
  simpa [quotient] using this

/-- The recursion of the program: subtract what the earlier coefficients account for, and
divide by the constant term. -/
theorem quotient_step {N Z : ℕ → ℝ} (hZ : Z 0 ≠ 0) (k : ℕ) :
    quotient N Z k = (N k + ∑ i ∈ range k, -(Z (i + 1) * quotient N Z (k - (i + 1)))) / Z 0 := by
  have h := quotient_spec (N := N) hZ k
  rw [← Nat.sum_antidiagonal_swap] at h
  simp only [Prod.fst_swap, Prod.snd_swap] at h
  rw [Nat.sum_antidiagonal_eq_sum_range_succ
    (fun i j => quotient N Z j * Z i) k, sum_range_succ'] at h
  rw [eq_div_iff hZ, sum_neg_distrib, ← h]
  simp only [Nat.sub_zero]
  rw [show ∑ i ∈ range k, Z (i + 1) * quotient N Z (k - (i + 1)) =
    ∑ i ∈ range k, quotient N Z (k - (i + 1)) * Z (i + 1) from sum_congr rfl fun _ _ => mul_comm _ _]
  ring

/-- A coefficient of degree above `n` in the product of two polynomials of degree `n`. -/
noncomputable def overflow (n : ℕ) (Q Z : ℕ → ℝ) (k : ℕ) : ℝ :=
  ∑ j ∈ Icc (k - n) n, Q j * Z (k - j)

/-- Truncating a quotient of power series: the low coefficients of `Q Z` are those of `N`,
and the others are listed one by one. -/
theorem truncated_product (n : ℕ) {N Z Q : ℕ → ℝ}
    (hQ : ∀ k ≤ n, ∑ p ∈ antidiagonal k, Q p.1 * Z p.2 = N k) (v : ℝ) :
    (∑ k ∈ range (n + 1), Q k * v ^ k) * (∑ k ∈ range (n + 1), Z k * v ^ k) =
      ∑ k ∈ range (n + 1), N k * v ^ k + ∑ k ∈ range n, overflow n Q Z (n + 1 + k) * v ^ (n + 1 + k) := by
  classical
  let poly : (ℕ → ℝ) → Polynomial ℝ := fun f => ∑ i ∈ range (n + 1), Polynomial.C (f i) * Polynomial.X ^ i
  have hcoeff : ∀ f k, (poly f).coeff k = if k < n + 1 then f k else 0 := by
    intro f k
    simp only [poly, Polynomial.finsetSum_coeff, Polynomial.coeff_C_mul_X_pow]
    rw [sum_ite_eq]; simp
  have heval : ∀ f, (poly f).eval v = ∑ k ∈ range (n + 1), f k * v ^ k := by
    intro f; simp [poly, Polynomial.eval_finsetSum]
  have hdeg : ∀ f, (poly f).natDegree ≤ n := by
    intro f
    rw [Polynomial.natDegree_le_iff_coeff_eq_zero]
    intro k hk; rw [hcoeff, ite_eq_right (by omega)]
  rw [← heval Q, ← heval Z, ← Polynomial.eval_mul,
    Polynomial.eval_eq_sum_range' (n := n + 1 + n)
      (lt_of_le_of_lt Polynomial.natDegree_mul_le (by have := hdeg Q; have := hdeg Z; omega)),
    sum_range_add]
  congr 1
  · refine sum_congr rfl fun k hk => ?_
    have hk' : k ≤ n := by have := mem_range.1 hk; omega
    rw [Polynomial.coeff_mul, ← hQ k hk']
    congr 1
    refine sum_congr rfl fun p hp => ?_
    have := mem_antidiagonal.1 hp
    rw [hcoeff, hcoeff, ite_eq_left (by omega), ite_eq_left (by omega)]
  · refine sum_congr rfl fun k hk => ?_
    have hk' := mem_range.1 hk
    congr 1
    rw [Polynomial.coeff_mul, Nat.sum_antidiagonal_eq_sum_range_succ
      (fun i j => (poly Q).coeff i * (poly Z).coeff j)]
    unfold overflow
    symm
    refine sum_subset_zero_on_sdiff (fun j hj => ?_) (fun j hj => ?_) (fun j hj => ?_)
    · have := mem_Icc.1 hj; exact mem_range.2 (by omega)
    · rw [mem_sdiff, mem_Icc, mem_range] at hj
      rw [hcoeff, hcoeff]
      by_cases h : j < n + 1
      · rw [ite_eq_right (show ¬ n + 1 + k - j < n + 1 by omega), mul_zero]
      · rw [ite_eq_right h, zero_mul]
    · have := mem_Icc.1 hj
      rw [hcoeff, hcoeff, ite_eq_left (by omega), ite_eq_left (by omega)]

/-- **Error of the quotient polynomial.** If `N` and `Z` are within `εN` and `εZ` of their
polynomials, and `m` is what is left of `Z 0` after everything that could cancel it, then `Z`
is positive and `N / Z` is within `ρ / m` of the quotient polynomial. -/
theorem quotient_error (n : ℕ) {N Z Q : ℕ → ℝ} {fN fZ v εN εZ m ρ : ℝ}
    (hQ : ∀ k ≤ n, ∑ p ∈ antidiagonal k, Q p.1 * Z p.2 = N k) (hv : |v| ≤ 1)
    (hN : |fN - ∑ k ∈ range (n + 1), N k * v ^ k| ≤ εN)
    (hZ : |fZ - ∑ k ∈ range (n + 1), Z k * v ^ k| ≤ εZ)
    (hm : 0 < m) (hmin : m ≤ Z 0 - (εZ + ∑ k ∈ range n, |Z (k + 1)|))
    (hρ : (∑ k ∈ range (n + 1), |Q k|) * εZ + εN + ∑ k ∈ range n, |overflow n Q Z (n + 1 + k)| ≤ ρ) :
    0 < fZ ∧ |fN / fZ - ∑ k ∈ range (n + 1), Q k * v ^ k| ≤ ρ / m := by
  have hpow : ∀ (f : ℕ → ℝ) k, |f k * v ^ k| ≤ |f k| := by
    intro f k
    rw [abs_mul, abs_pow]
    exact mul_le_of_le_one_right (abs_nonneg _) (pow_le_one₀ (abs_nonneg v) hv)
  -- `Z` stays above `m`.
  have hfZ : m ≤ fZ := by
    have h1 := (abs_le.1 hZ).1
    rw [sum_range_succ'] at h1
    have h2 : -∑ k ∈ range n, |Z (k + 1)| ≤ ∑ k ∈ range n, Z (k + 1) * v ^ (k + 1) := by
      rw [← sum_neg_distrib]
      exact sum_le_sum fun k _ => (abs_le.1 (hpow Z (k + 1))).1
    simp only [pow_zero, mul_one] at h1
    linarith
  have hpos : 0 < fZ := hm.trans_le hfZ
  refine ⟨hpos, ?_⟩
  set q := ∑ k ∈ range (n + 1), Q k * v ^ k with hq
  have hqn : |q| ≤ ∑ k ∈ range (n + 1), |Q k| :=
    (abs_sum_le_sum_abs _ _).trans (sum_le_sum fun k _ => hpow Q k)
  have e := truncated_product n hQ v
  have hdiff : fN - q * fZ = (fN - ∑ k ∈ range (n + 1), N k * v ^ k) -
      q * (fZ - ∑ k ∈ range (n + 1), Z k * v ^ k) -
      ∑ k ∈ range n, overflow n Q Z (n + 1 + k) * v ^ (n + 1 + k) := by
    rw [mul_sub, e]; ring
  have hover : |∑ k ∈ range n, overflow n Q Z (n + 1 + k) * v ^ (n + 1 + k)| ≤
      ∑ k ∈ range n, |overflow n Q Z (n + 1 + k)| :=
    (abs_sum_le_sum_abs _ _).trans (sum_le_sum fun k _ => hpow (overflow n Q Z) (n + 1 + k))
  have hεZ : 0 ≤ εZ := (abs_nonneg _).trans hZ
  have hbound : |fN - q * fZ| ≤ ρ := by
    refine le_trans ?_ hρ
    rw [hdiff]
    have h1 : |q * (fZ - ∑ k ∈ range (n + 1), Z k * v ^ k)| ≤ (∑ k ∈ range (n + 1), |Q k|) * εZ := by
      rw [abs_mul]; exact mul_le_mul hqn hZ (abs_nonneg _) ((abs_nonneg _).trans hqn)
    calc _ ≤ |fN - ∑ k ∈ range (n + 1), N k * v ^ k| + |q * (fZ - ∑ k ∈ range (n + 1), Z k * v ^ k)| +
          |∑ k ∈ range n, overflow n Q Z (n + 1 + k) * v ^ (n + 1 + k)| := by
            refine (abs_sub _ _).trans (by gcongr; exact abs_sub _ _)
      _ ≤ _ := by linarith
  have hρ0 : 0 ≤ ρ := (abs_nonneg _).trans hbound
  have e2 : fN / fZ - q = (fN - q * fZ) / fZ := by field_simp
  rw [e2, abs_div, abs_of_pos hpos]
  gcongr

/-! ## The integral over part of a cell -/

/-- An antiderivative of the quotient polynomial in the cell's own variable. -/
noncomputable def primitive (n : ℕ) (Q : ℕ → ℝ) (v : ℝ) : ℝ :=
  ∑ k ∈ range (n + 1), Q k * v ^ (k + 1) / (k + 1)

theorem primitive_hasDerivAt (n : ℕ) (Q : ℕ → ℝ) (v : ℝ) :
    HasDerivAt (primitive n Q) (∑ k ∈ range (n + 1), Q k * v ^ k) v := by
  unfold primitive
  refine HasDerivAt.fun_sum fun k _ => ?_
  have h := ((hasDerivAt_pow (k + 1) v).const_mul (Q k)).div_const ((k : ℝ) + 1)
  convert h using 1
  have : (k : ℝ) + 1 ≠ 0 := by positivity
  push_cast [Nat.add_sub_cancel]
  field_simp

open MeasureTheory in
/-- **Integral of a certified cell.** On a cell with midpoint `c` and half width `w`, if `h` is
within `δ` of the quotient polynomial, its integral over any part of the cell is within
`δ · width` of the polynomial's. -/
theorem cell_integral (n : ℕ) (Q : ℕ → ℝ) {h : ℝ → ℝ} {a b c w δ : ℝ} (hw : 0 < w) (hab : a ≤ b)
    (hc : ContinuousOn h (Set.Icc a b))
    (hδ : ∀ t ∈ Set.Icc a b, |h t - ∑ k ∈ range (n + 1), Q k * ((t - c) / w) ^ k| ≤ δ) :
    |(∫ t in a..b, h t) - w * (primitive n Q ((b - c) / w) - primitive n Q ((a - c) / w))| ≤ δ * (b - a) := by
  have hq : Continuous fun t => ∑ k ∈ range (n + 1), Q k * ((t - c) / w) ^ k := by fun_prop
  have hI : ∫ t in a..b, (∑ k ∈ range (n + 1), Q k * ((t - c) / w) ^ k) =
      w * primitive n Q ((b - c) / w) - w * primitive n Q ((a - c) / w) := by
    refine intervalIntegral.integral_eq_sub_of_hasDerivAt
      (f := fun t => w * primitive n Q ((t - c) / w)) (fun t _ => ?_) (hq.intervalIntegrable _ _)
    have h1 : HasDerivAt (fun t : ℝ => (t - c) / w) (1 / w) t :=
      ((hasDerivAt_id t).sub_const c).div_const w
    have h2 := ((primitive_hasDerivAt n Q ((t - c) / w)).comp t h1).const_mul w
    have e : w * ((∑ k ∈ range (n + 1), Q k * ((t - c) / w) ^ k) * (1 / w)) =
        ∑ k ∈ range (n + 1), Q k * ((t - c) / w) ^ k := by
      rw [mul_one_div, mul_div_cancel₀ _ hw.ne']
    rw [e] at h2
    exact h2
  have hh : IntervalIntegrable h volume a b := by
    apply ContinuousOn.intervalIntegrable; rwa [Set.uIcc_of_le hab]
  rw [mul_sub, ← hI, ← intervalIntegral.integral_sub hh (hq.intervalIntegrable _ _)]
  have := intervalIntegral.norm_integral_le_of_norm_le_const (a := a) (b := b) (C := δ)
    (f := fun t => h t - ∑ k ∈ range (n + 1), Q k * ((t - c) / w) ^ k) (fun t ht => by
      rw [Set.uIoc_of_le hab] at ht
      exact hδ t ⟨ht.1.le, ht.2⟩)
  rwa [Real.norm_eq_abs, abs_of_nonneg (sub_nonneg.2 hab)] at this

/-- Over the whole cell only even powers survive. -/
theorem primitive_whole (n : ℕ) (Q : ℕ → ℝ) :
    primitive n Q 1 - primitive n Q (-1) =
      2 * ∑ k ∈ range (n + 1), if k % 2 = 0 then Q k / (k + 1) else 0 := by
  unfold primitive
  rw [← sum_sub_distrib, mul_sum]
  refine sum_congr rfl fun k _ => ?_
  rcases Nat.even_or_odd k with h | h
  · rw [ite_eq_left (Nat.even_iff.1 h), one_pow, (h.add_one).neg_one_pow]; ring
  · rw [ite_eq_right (by have := Nat.odd_iff.1 h; omega), one_pow, (h.add_one).neg_one_pow]; ring

end Oracle

end Dusk
