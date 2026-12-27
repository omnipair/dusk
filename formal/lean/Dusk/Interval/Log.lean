import Dusk.Interval.Ops
import Mathlib.Analysis.SpecialFunctions.Log.Deriv

/-!
# Logarithm

`ln_point` sums 24 floored terms of `2 atanh z` and adds a fixed allowance of
192 units plus three times the width of `z`. The allowance is proved sufficient:
floors cost at most 144 units and the omitted tail at most 7.
-/

namespace Dusk

namespace Interval

open Finset

variable {i k : Interval} {x : ℝ}

/-- `LN2_LO`. -/
def ln2Lo : ℤ := 49946518145322873

/-- The program's interval for `ln 2`. -/
def ln2 : Interval := ⟨ln2Lo, ln2Lo + 1⟩

/-- Difference between the series for `log ((1 + z) / (1 - z))` and its first
`n` terms, for `0 ≤ z ≤ 1/2`. -/
theorem logSeries_bounds {z : ℝ} (h0 : 0 ≤ z) (h1 : z ≤ 1 / 2) (n : ℕ) :
    let partialSum := ∑ k ∈ range n, 2 * (1 / (2 * (k : ℝ) + 1)) * z ^ (2 * k + 1)
    partialSum ≤ Real.log (1 + z) - Real.log (1 - z) ∧
      Real.log (1 + z) - Real.log (1 - z) ≤
        partialSum + 2 * (1 / (2 * (n : ℝ) + 1)) * z ^ (2 * n + 1) * (4 / 3) := by
  intro partialSum
  have hz : |z| < 1 := by rw [abs_of_nonneg h0]; linarith
  have hs := Real.hasSum_log_sub_log_of_abs_lt_one hz
  constructor
  · exact sum_le_hasSum _ (fun k _ => by positivity) hs
  · have ht := (hasSum_nat_add_iff' n).2 hs
    have hg : HasSum (fun k : ℕ => 2 * (1 / (2 * (n : ℝ) + 1)) * z ^ (2 * n + 1) * (1 / 4) ^ k)
        (2 * (1 / (2 * (n : ℝ) + 1)) * z ^ (2 * n + 1) * (4 / 3)) := by
      have := (hasSum_geometric_of_lt_one (r := (1 / 4 : ℝ)) (by norm_num) (by norm_num)).mul_left
        (2 * (1 / (2 * (n : ℝ) + 1)) * z ^ (2 * n + 1))
      convert this using 2
      norm_num
    have := hasSum_le (fun k => ?_) ht hg
    · change _ ≤ partialSum + _
      linarith
    · have e : z ^ (2 * (k + n) + 1) = z ^ (2 * n + 1) * (z ^ 2) ^ k := by
        rw [← pow_mul, ← pow_add]; congr 1; ring
      rw [e]
      have hz2 : (z ^ 2) ^ k ≤ (1 / 4) ^ k := by
        apply pow_le_pow_left₀ (by positivity)
        nlinarith
      have hc : 1 / (2 * ((k + n : ℕ) : ℝ) + 1) ≤ 1 / (2 * (n : ℝ) + 1) := by
        apply one_div_le_one_div_of_le (by positivity)
        push_cast
        have : (0 : ℝ) ≤ k := Nat.cast_nonneg _
        linarith
      calc 2 * (1 / (2 * ((k + n : ℕ) : ℝ) + 1)) * (z ^ (2 * n + 1) * (z ^ 2) ^ k)
          ≤ 2 * (1 / (2 * (n : ℝ) + 1)) * (z ^ (2 * n + 1) * (1 / 4) ^ k) := by gcongr
        _ = _ := by ring

/-- `LN2_LO` and `LN2_LO + 1` enclose `ln 2` at scale `2^56`. -/
theorem ln2_has : ln2.Has (Real.log 2) := by
  have h := logSeries_bounds (z := 1 / 3) (by norm_num) (by norm_num) 20
  have e : Real.log (1 + 1 / 3) - Real.log (1 - 1 / 3) = Real.log 2 := by
    rw [← Real.log_div (by norm_num) (by norm_num)]; norm_num
  dsimp only at h
  rw [e] at h
  obtain ⟨h1, h2⟩ := h
  unfold Has ln2 ln2Lo
  simp only [sum_range_succ, sum_range_zero] at h1 h2
  constructor
  · refine le_trans ?_ (mul_le_mul_of_nonneg_right h1 (by positivity))
    norm_num
  · refine (mul_le_mul_of_nonneg_right h2 (by positivity)).trans ?_
    norm_num

/-! ## The series loop -/

/-- The loop of `ln_point` from term `k`. The `as u64` cast after the shift is
the reduction modulo `2^64`. -/
def lnLoop (square : ℕ) : ℕ → ℕ → ℕ → ℕ
  | 0, _, _ => 0
  | fuel + 1, k, term =>
    if term = 0 then 0
    else term / (2 * k + 1) + lnLoop square fuel (k + 1) (term * square / 2 ^ 56 % 2 ^ 64)

/-- Term `k`, without the early exit or the cast. -/
def lnTerm (Z : ℕ) : ℕ → ℕ
  | 0 => Z
  | k + 1 => lnTerm Z k * (Z * Z / 2 ^ 56) / 2 ^ 56

theorem lnTerm_le (Z : ℕ) (hZ : Z < 2 ^ 55) (k : ℕ) : lnTerm Z k ≤ Z := by
  induction k with
  | zero => exact le_rfl
  | succ k ih =>
    unfold lnTerm
    apply Nat.div_le_of_le_mul
    have h1 : Z * Z / 2 ^ 56 ≤ 2 ^ 56 := by
      apply Nat.div_le_of_le_mul
      calc Z * Z ≤ 2 ^ 55 * 2 ^ 55 := Nat.mul_le_mul hZ.le hZ.le
        _ ≤ 2 ^ 56 * 2 ^ 56 := by norm_num
    calc lnTerm Z k * (Z * Z / 2 ^ 56) ≤ Z * 2 ^ 56 := Nat.mul_le_mul ih h1
      _ = 2 ^ 56 * Z := mul_comm _ _

theorem lnLoop_eq {Z : ℕ} (hZ : Z < 2 ^ 55) : ∀ fuel k : ℕ,
    lnLoop (Z * Z / 2 ^ 56) fuel k (lnTerm Z k) =
      ∑ m ∈ range fuel, lnTerm Z (k + m) / (2 * (k + m) + 1) := by
  intro fuel
  induction fuel with
  | zero => intro k; rfl
  | succ fuel ih =>
    intro k
    unfold lnLoop
    have hcast : lnTerm Z k * (Z * Z / 2 ^ 56) / 2 ^ 56 % 2 ^ 64 = lnTerm Z (k + 1) := by
      apply Nat.mod_eq_of_lt
      have h1 : lnTerm Z (k + 1) ≤ Z := lnTerm_le Z hZ (k + 1)
      unfold lnTerm at h1
      omega
    rw [hcast, ih, sum_range_succ']
    split
    · rename_i h0
      -- Once a term is zero, all later terms are.
      have hz : ∀ m, lnTerm Z (k + m) = 0 := by
        intro m
        induction m with
        | zero => exact h0
        | succ m ihm => rw [← add_assoc]; unfold lnTerm; rw [ihm]; simp
      simp [hz, h0]
    · rw [add_comm]
      congr 1
      apply sum_congr rfl
      intro m _
      rw [show k + 1 + m = k + (m + 1) by ring]

/-- Every floored term is within two units of the exact one. -/
theorem lnTerm_error {Z : ℕ} (hZ : Z < 2 ^ 55) (k : ℕ) :
    (lnTerm Z k : ℝ) ≤ ((Z : ℝ) / 2 ^ 56) ^ (2 * k + 1) * 2 ^ 56 ∧
      ((Z : ℝ) / 2 ^ 56) ^ (2 * k + 1) * 2 ^ 56 ≤ lnTerm Z k + 2 := by
  have hZr : (Z : ℝ) < 2 ^ 55 := by exact_mod_cast hZ
  have hZ0 : (0 : ℝ) ≤ Z := Nat.cast_nonneg _
  set z : ℝ := (Z : ℝ) / 2 ^ 56 with hz
  have hz0 : 0 ≤ z := by positivity
  have hz1 : z ≤ 1 / 2 := by rw [hz, div_le_iff₀ (by positivity)]; norm_num; linarith
  induction k with
  | zero =>
    have : z ^ (2 * 0 + 1) * 2 ^ 56 = Z := by
      rw [hz, show 2 * 0 + 1 = 1 from rfl, pow_one]; field_simp
    rw [this]; unfold lnTerm; constructor <;> linarith
  | succ k ih =>
    obtain ⟨ih1, ih2⟩ := ih
    have hsq := cdiv_bound (p := Z * Z) (d := 2 ^ 56) (by positivity)
    have hsq' : (Z * Z : ℝ) / 2 ^ 56 < (Z * Z / 2 ^ 56 : ℕ) + 1 := by
      rw [div_lt_iff₀ (by positivity)]
      exact_mod_cast (Nat.div_lt_iff_lt_mul (by positivity)).1 (Nat.lt_succ_self (Z * Z / 2 ^ 56))
    have hs1 : ((Z * Z / 2 ^ 56 : ℕ) : ℝ) ≤ z ^ 2 * 2 ^ 56 := by
      refine hsq.1.trans (le_of_eq ?_)
      rw [hz]; simp only [Nat.cast_mul, Nat.cast_pow, Nat.cast_ofNat]; field_simp
    have hs2 : z ^ 2 * 2 ^ 56 < ((Z * Z / 2 ^ 56 : ℕ) : ℝ) + 1 := by
      refine lt_of_le_of_lt (le_of_eq ?_) hsq'
      rw [hz]; field_simp
    have hterm : (lnTerm Z k : ℝ) ≤ 2 ^ 55 := by
      have := lnTerm_le Z hZ k
      exact_mod_cast this.trans hZ.le
    have ht0 : (0 : ℝ) ≤ lnTerm Z k := Nat.cast_nonneg _
    generalize hS : Z * Z / 2 ^ 56 = S at *
    have hdef : lnTerm Z (k + 1) = lnTerm Z k * S / 2 ^ 56 := by rw [← hS]; rfl
    rw [hdef]
    generalize lnTerm Z k = t at *
    have hf := cdiv_bound (p := t * S) (d := 2 ^ 56) (by positivity)
    have hf' : ((t * S : ℕ) : ℝ) / 2 ^ 56 < (t * S / 2 ^ 56 : ℕ) + 1 := by
      rw [div_lt_iff₀ (by positivity)]
      exact_mod_cast (Nat.div_lt_iff_lt_mul (by positivity)).1 (Nat.lt_succ_self (t * S / 2 ^ 56))
    simp only [Nat.cast_mul, Nat.cast_pow, Nat.cast_ofNat] at hf hf'
    have hS0 : (0 : ℝ) ≤ S := Nat.cast_nonneg _
    have e : z ^ (2 * (k + 1) + 1) * 2 ^ 56 = z ^ (2 * k + 1) * 2 ^ 56 * z ^ 2 := by ring
    rw [e]
    set w := z ^ (2 * k + 1) * 2 ^ 56 with hw
    have hw0 : 0 ≤ w := by positivity
    have hz2 : z ^ 2 ≤ 1 / 4 := by nlinarith
    have hz2' : 0 ≤ z ^ 2 := by positivity
    constructor
    · refine hf.1.trans ?_
      rw [div_le_iff₀ (by positivity)]
      calc (t : ℝ) * S ≤ w * (z ^ 2 * 2 ^ 56) := mul_le_mul ih1 hs1 hS0 hw0
        _ = w * z ^ 2 * 2 ^ 56 := by ring
    · rw [div_lt_iff₀ (by positivity)] at hf'
      -- `w z² ≤ (t + 2) z² ≤ t z² + 1/2` and `t z² 2^56 < t S + t`.
      have h1 : w * z ^ 2 ≤ t * z ^ 2 + 1 / 2 := by nlinarith
      have h2 : (t : ℝ) * (z ^ 2 * 2 ^ 56) ≤ t * S + t := by nlinarith
      have h3 : (t : ℝ) * z ^ 2 * 2 ^ 56 ≤ ((t * S / 2 ^ 56 : ℕ) + 1) * 2 ^ 56 + 2 ^ 55 := by nlinarith
      have h4 : (t : ℝ) * z ^ 2 ≤ (t * S / 2 ^ 56 : ℕ) + 1 + 1 / 2 := by
        rw [← mul_le_mul_iff_left₀ (show (0 : ℝ) < 2 ^ 56 by positivity)]
        norm_num at h3 ⊢
        linarith
      linarith

/-- The doubled sum is a lower bound, short by less than 192 units. -/
theorem lnSeries_error {Z : ℕ} (hZ : Z < 2 ^ 55) :
    let z : ℝ := (Z : ℝ) / 2 ^ 56
    let sum := lnLoop (Z * Z / 2 ^ 56) 24 0 Z
    ((2 * sum : ℕ) : ℝ) ≤ (Real.log (1 + z) - Real.log (1 - z)) * 2 ^ 56 ∧
      (Real.log (1 + z) - Real.log (1 - z)) * 2 ^ 56 ≤ (2 * sum : ℕ) + 192 := by
  intro z sum
  have hZr : (Z : ℝ) < 2 ^ 55 := by exact_mod_cast hZ
  have hz0 : 0 ≤ z := by positivity
  have hz1 : z ≤ 1 / 2 := by
    change (Z : ℝ) / 2 ^ 56 ≤ 1 / 2
    rw [div_le_iff₀ (by positivity)]; norm_num; linarith
  have hsum : sum = ∑ m ∈ range 24, lnTerm Z m / (2 * m + 1) := by
    have := lnLoop_eq hZ 24 0
    simp only [zero_add] at this
    exact this
  obtain ⟨hl, hu⟩ := logSeries_bounds hz0 hz1 24
  -- Term by term: `2 ⌊t / (2k + 1)⌋` against `2 z^(2k+1) / (2k+1)`.
  have hterm : ∀ m : ℕ, (2 * (lnTerm Z m / (2 * m + 1) : ℕ) : ℝ) ≤
        2 * (1 / (2 * (m : ℝ) + 1)) * z ^ (2 * m + 1) * 2 ^ 56 ∧
      2 * (1 / (2 * (m : ℝ) + 1)) * z ^ (2 * m + 1) * 2 ^ 56 ≤
        2 * (lnTerm Z m / (2 * m + 1) : ℕ) + 6 := by
    intro m
    obtain ⟨e1, e2⟩ := lnTerm_error hZ m
    change (lnTerm Z m : ℝ) ≤ z ^ (2 * m + 1) * 2 ^ 56 at e1
    change z ^ (2 * m + 1) * 2 ^ 56 ≤ _ at e2
    have hd : (0 : ℝ) < 2 * (m : ℝ) + 1 := by positivity
    have hd1 : (1 : ℝ) ≤ 2 * (m : ℝ) + 1 := by
      have : (0 : ℝ) ≤ m := Nat.cast_nonneg _
      linarith
    have hf := (cdiv_bound (p := lnTerm Z m) (d := 2 * m + 1) (by omega)).1
    have hf' : (lnTerm Z m : ℝ) / (2 * m + 1) < (lnTerm Z m / (2 * m + 1) : ℕ) + 1 := by
      rw [div_lt_iff₀ hd]
      exact_mod_cast (Nat.div_lt_iff_lt_mul (by omega)).1 (Nat.lt_succ_self (lnTerm Z m / (2 * m + 1)))
    push_cast at hf
    generalize z ^ (2 * m + 1) = w at *
    generalize lnTerm Z m = t at *
    have e : 2 * (1 / (2 * (m : ℝ) + 1)) * w * 2 ^ 56 = 2 * (w * 2 ^ 56 / (2 * m + 1)) := by ring
    rw [e]
    have g1 : (t : ℝ) / (2 * m + 1) ≤ w * 2 ^ 56 / (2 * m + 1) := by gcongr
    have g2 : w * 2 ^ 56 / (2 * m + 1) ≤ (t : ℝ) / (2 * m + 1) + 2 := by
      have : w * 2 ^ 56 / (2 * m + 1) ≤ ((t : ℝ) + 2) / (2 * m + 1) := by gcongr
      have h2 : (2 : ℝ) / (2 * m + 1) ≤ 2 := by rw [div_le_iff₀ hd]; linarith
      rw [add_div] at this; linarith
    constructor <;> linarith
  have hcast : ((2 * sum : ℕ) : ℝ) = ∑ m ∈ range 24, (2 * (lnTerm Z m / (2 * m + 1) : ℕ) : ℝ) := by
    rw [hsum]; push_cast; rw [mul_sum]
  rw [hcast]
  constructor
  · refine le_trans ?_ (mul_le_mul_of_nonneg_right hl (by positivity))
    rw [sum_mul]
    exact sum_le_sum fun m _ => (hterm m).1
  · refine (mul_le_mul_of_nonneg_right hu (by positivity)).trans ?_
    have h1 : (∑ m ∈ range 24, 2 * (1 / (2 * (m : ℝ) + 1)) * z ^ (2 * m + 1)) * 2 ^ 56 ≤
        (∑ m ∈ range 24, (2 * (lnTerm Z m / (2 * m + 1) : ℕ) : ℝ)) + 24 * 6 := by
      rw [sum_mul]
      calc _ ≤ ∑ m ∈ range 24, ((2 * (lnTerm Z m / (2 * m + 1) : ℕ) : ℝ) + 6) :=
            sum_le_sum fun m _ => (hterm m).2
        _ = _ := by rw [sum_add_distrib]; simp
    have h2 : 2 * (1 / (2 * ((24 : ℕ) : ℝ) + 1)) * z ^ (2 * 24 + 1) * (4 / 3) * 2 ^ 56 ≤ 7 := by
      have : z ^ (2 * 24 + 1) ≤ (1 / 2) ^ (2 * 24 + 1) := pow_le_pow_left₀ hz0 hz1 _
      calc _ ≤ 2 * (1 / (2 * ((24 : ℕ) : ℝ) + 1)) * (1 / 2) ^ (2 * 24 + 1) * (4 / 3) * 2 ^ 56 := by gcongr
        _ ≤ 7 := by norm_num
    rw [add_mul]
    linarith

/-! ## `ln_point` and `ln` -/

/-- The value scaled into `[1, 2)` by a power of two. -/
def normalize (value power : ℤ) : Option Interval :=
  if 0 ≤ power then divideInteger (point value) (2 ^ power.toNat)
  else some ((point value).scale (2 ^ (-power).toNat))

/-- The series part of `ln_point`. -/
def lnSeries (z : Interval) : Option Interval :=
  if 0 ≤ z.lo ∧ z.hi < 2 ^ 55 then
    let Z := z.lo.toNat % 2 ^ 64
    let lower : ℤ := (2 * lnLoop (Z * Z / 2 ^ 56) 24 0 Z : ℕ)
    some ⟨lower, lower + 192 + 3 * (z.hi - z.lo)⟩
  else none

/-- `ln_point`. `power` is the position of the leading bit less 56. -/
def lnPoint (value : ℤ) : Option Interval :=
  if 0 < value then
    let power : ℤ := (Nat.size value.toNat : ℤ) - 1 - 56
    (normalize value power).bind fun normalized =>
    if normalized = unit then some (ln2.scale power)
    else
      (div (normalized.sub unit) (normalized.add unit)).bind fun z =>
      (lnSeries z).map fun s => s.add (ln2.scale power)
  else none

/-- `Interval::ln`. The upper end adds `(hi - lo) / lo` to the lower one's. -/
def ln (i : Interval) : Option Interval :=
  (lnPoint i.lo).bind fun lower =>
  if i.lo = i.hi then some lower
  else (div (point (i.hi - i.lo)) (point i.lo)).map fun growth => ⟨lower.lo, lower.hi + growth.hi⟩

theorem normalize_has {value power : ℤ} (h : normalize value power = some k) :
    k.Has ((value : ℝ) / 2 ^ 56 / (2 : ℝ) ^ power) := by
  unfold normalize at h
  split at h
  · rename_i h0
    have := (divideInteger_has (point_has value) h).2
    convert this using 2
    conv_lhs => rw [← Int.toNat_of_nonneg h0]
    push_cast
    exact zpow_natCast _ _
  · rename_i h0
    cases h
    have := scale_has (point_has value) (2 ^ (-power).toNat)
    convert this using 1
    have e : power = -(((-power).toNat : ℕ) : ℤ) := by rw [Int.toNat_of_nonneg (by omega)]; ring
    conv_lhs => rw [e]
    rw [zpow_neg, zpow_natCast, div_inv_eq_mul]
    push_cast
    rfl

theorem log_sub_le {a b : ℝ} (ha : 0 < a) (hb : 0 < b) : Real.log a - Real.log b ≤ (a - b) / b := by
  rw [← Real.log_div ha.ne' hb.ne']
  have := Real.log_le_sub_one_of_pos (div_pos ha hb)
  calc _ ≤ a / b - 1 := this
    _ = _ := by field_simp

theorem lnSeries_has {z : Interval} {t : ℝ} (hz : z.Has t) (h : lnSeries z = some k) :
    k.Has (Real.log (1 + t) - Real.log (1 - t)) := by
  unfold lnSeries at h
  split at h
  swap
  · cases h
  rename_i hc
  obtain ⟨h0, h1⟩ := hc
  have hord := hz.ordered
  obtain ⟨Z, hZ⟩ : ∃ Z : ℕ, z.lo = Z := ⟨_, (Int.toNat_of_nonneg h0).symm⟩
  have hZlt : Z < 2 ^ 55 := by
    have : (Z : ℤ) < 2 ^ 55 := by rw [← hZ]; omega
    exact_mod_cast this
  dsimp only at h
  rw [hZ, Int.toNat_natCast, Nat.mod_eq_of_lt (lt_trans hZlt (by norm_num))] at h
  cases h
  obtain ⟨e1, e2⟩ := lnSeries_error hZlt
  generalize 2 * lnLoop (Z * Z / 2 ^ 56) 24 0 Z = S at *
  obtain ⟨t1, t2⟩ := hz
  rw [hZ] at t1
  simp only [Int.cast_natCast] at t1
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  set a : ℝ := (Z : ℝ) / 2 ^ 56 with ha
  have ha0 : 0 ≤ a := by positivity
  have hat : a ≤ t := by rw [ha, div_le_iff₀ hp]; exact t1
  have ht : t < 1 / 2 := by
    have h1r : (z.hi : ℝ) < 2 ^ 55 := by exact_mod_cast h1
    rw [← mul_lt_mul_iff_left₀ hp]
    calc t * 2 ^ 56 ≤ z.hi := t2
      _ < 2 ^ 55 := h1r
      _ = 1 / 2 * 2 ^ 56 := by norm_num
  -- The derivative of the series is below three on `[0, 1/2)`.
  have g1 : Real.log (1 + a) ≤ Real.log (1 + t) := Real.log_le_log (by linarith) (by linarith)
  have g2 : Real.log (1 - t) ≤ Real.log (1 - a) := Real.log_le_log (by linarith) (by linarith)
  have g3 : Real.log (1 + t) - Real.log (1 + a) ≤ t - a := by
    refine (log_sub_le (by linarith) (by linarith)).trans ?_
    rw [div_le_iff₀ (by linarith)]; nlinarith
  have g4 : Real.log (1 - a) - Real.log (1 - t) ≤ 2 * (t - a) := by
    refine (log_sub_le (by linarith) (by linarith)).trans ?_
    rw [div_le_iff₀ (by linarith)]; nlinarith
  have hwidth : (t - a) * 2 ^ 56 ≤ z.hi - Z := by
    rw [sub_mul, ha, div_mul_cancel₀ _ hp.ne']; linarith
  unfold Has
  simp only [Int.cast_add, Int.cast_mul, Int.cast_sub, Int.cast_ofNat, Int.cast_natCast]
  constructor
  · refine e1.trans (mul_le_mul_of_nonneg_right (by linarith) hp.le)
  · have : (Real.log (1 + t) - Real.log (1 - t)) * 2 ^ 56 ≤
        (Real.log (1 + a) - Real.log (1 - a)) * 2 ^ 56 + 3 * ((t - a) * 2 ^ 56) := by nlinarith
    linarith

/-- `ln_point` encloses the logarithm of its argument. -/
theorem lnPoint_has {value : ℤ} (h : lnPoint value = some k) :
    0 < value ∧ k.Has (Real.log (value / 2 ^ 56)) := by
  unfold lnPoint at h
  split at h
  swap
  · cases h
  rename_i hv
  refine ⟨hv, ?_⟩
  dsimp only at h
  generalize (Nat.size value.toNat : ℤ) - 1 - 56 = power at h
  rw [Option.bind_eq_some_iff] at h
  obtain ⟨n, hn, h⟩ := h
  have hvr : (0 : ℝ) < value := by exact_mod_cast hv
  have hm := normalize_has hn
  have hpow : (0 : ℝ) < (2 : ℝ) ^ power := by positivity
  set m : ℝ := (value : ℝ) / 2 ^ 56 / (2 : ℝ) ^ power with hmdef
  have hm0 : 0 < m := by positivity
  have hlog : Real.log (value / 2 ^ 56) = Real.log m + Real.log 2 * power := by
    have : (value : ℝ) / 2 ^ 56 = m * (2 : ℝ) ^ power := by rw [hmdef]; field_simp
    rw [this, Real.log_mul hm0.ne' hpow.ne', Real.log_zpow]; ring
  rw [hlog]
  split at h
  · rename_i hu
    cases h
    subst hu
    rw [has_unit hm, Real.log_one, zero_add]
    exact scale_has ln2_has power
  · rw [Option.bind_eq_some_iff] at h
    obtain ⟨z, hz, h⟩ := h
    rw [Option.map_eq_some_iff] at h
    obtain ⟨s, hs, rfl⟩ := h
    have hzt := div_has (sub_has hm unit_has) (add_has hm unit_has) hz
    have hsum := lnSeries_has hzt hs
    have e : Real.log (1 + (m - 1) / (m + 1)) - Real.log (1 - (m - 1) / (m + 1)) = Real.log m := by
      have h1 : 1 + (m - 1) / (m + 1) = 2 * m / (m + 1) := by field_simp; ring
      have h2 : 1 - (m - 1) / (m + 1) = 2 / (m + 1) := by field_simp; ring
      rw [h1, h2, ← Real.log_div (by positivity) (by positivity)]
      congr 1; field_simp
    rw [e] at hsum
    exact add_has hsum (scale_has ln2_has power)

/-- `Interval::ln` encloses the logarithm of every member. -/
theorem ln_has (hx : i.Has x) (h : ln i = some k) : 0 < x ∧ k.Has (Real.log x) := by
  unfold ln at h
  rw [Option.bind_eq_some_iff] at h
  obtain ⟨lower, hl, h⟩ := h
  obtain ⟨hlo, hlow⟩ := lnPoint_has hl
  have hlor : (0 : ℝ) < i.lo := by exact_mod_cast hlo
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  obtain ⟨x1, x2⟩ := hx
  have hx0 : 0 < x := by
    by_contra hcon
    have : x * 2 ^ 56 ≤ 0 := mul_nonpos_of_nonpos_of_nonneg (not_lt.1 hcon) hp.le
    linarith
  refine ⟨hx0, ?_⟩
  have hge : (i.lo : ℝ) / 2 ^ 56 ≤ x := by rw [div_le_iff₀ hp]; exact x1
  split at h
  · rename_i heq
    cases h
    have : x = i.lo / 2 ^ 56 := by
      rw [← heq] at x2
      rw [eq_div_iff hp.ne']; linarith
    rw [this]; exact hlow
  · rw [Option.map_eq_some_iff] at h
    obtain ⟨g, hg, rfl⟩ := h
    have hgr := (div_has (point_has _) (point_has _) hg).2
    constructor
    · exact hlow.1.trans (mul_le_mul_of_nonneg_right (Real.log_le_log (by positivity) hge) hp.le)
    · -- `log x - log lo ≤ (x - lo) / lo ≤ (hi - lo) / lo`.
      have h1 := log_sub_le hx0 (show 0 < (i.lo : ℝ) / 2 ^ 56 by positivity)
      have h2 : (x - i.lo / 2 ^ 56) / (i.lo / 2 ^ 56) ≤
          ((i.hi - i.lo : ℤ) : ℝ) / 2 ^ 56 / (i.lo / 2 ^ 56) := by
        apply div_le_div_of_nonneg_right _ (by positivity)
        rw [Int.cast_sub, sub_div]
        have : x ≤ (i.hi : ℝ) / 2 ^ 56 := by rw [le_div_iff₀ hp]; exact x2
        linarith
      have h3 : Real.log x ≤ Real.log (i.lo / 2 ^ 56) +
          ((i.hi - i.lo : ℤ) : ℝ) / 2 ^ 56 / (i.lo / 2 ^ 56) := by linarith
      calc Real.log x * 2 ^ 56 ≤ _ := mul_le_mul_of_nonneg_right h3 hp.le
        _ ≤ lower.hi + g.hi := by rw [add_mul]; exact add_le_add hlow.2 hgr
        _ = _ := by push_cast; rfl

end Interval

end Dusk
