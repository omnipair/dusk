import Dusk.Arithmetic.Risk
import Dusk.Interval.Log
import Mathlib.Analysis.SpecialFunctions.Pow.Real
import Mathlib.Analysis.Complex.ExponentialBounds

/-!
# Borrow-rate controller

`math/borrow_controller.rs`. The rate doubles or halves once per half-life. Growth over a
partial half-life uses an eighteen-term series, and the time at which the rate meets its
bound comes from a bitwise base-two logarithm.
-/

namespace Dusk

namespace Rate

open Finset

/-! ## `fractional_factor` -/

/-- `LN_TWO`. -/
def ln2 : ℕ := 693147180559945309

theorem ln2_bounds : (ln2 : ℝ) ≤ Real.log 2 * 10 ^ 18 ∧ Real.log 2 * 10 ^ 18 < ln2 + 1 := by
  have h := Interval.logSeries_bounds (z := 1 / 3) (by norm_num) (by norm_num) 20
  have e : Real.log (1 + 1 / 3) - Real.log (1 - 1 / 3) = Real.log 2 := by
    rw [← Real.log_div (by norm_num) (by norm_num)]; norm_num
  dsimp only at h
  rw [e] at h
  obtain ⟨h1, h2⟩ := h
  simp only [sum_range_succ, sum_range_zero] at h1 h2
  unfold ln2
  constructor
  · refine le_trans ?_ (mul_le_mul_of_nonneg_right h1 (by positivity)); norm_num
  · refine (mul_le_mul_of_nonneg_right h2 (by positivity)).trans_lt ?_; norm_num

/-- The loop, with its early exit. -/
def loop (S x : ℕ) : ℕ → ℕ → ℕ → ℕ
  | 0, _, _ => 0
  | fuel + 1, n, t =>
    if t * x / (S * n) = 0 then 0
    else t * x / (S * n) + loop S x fuel (n + 1) (t * x / (S * n))

/-- `2^(fraction)` at scale `S`, for `x = ln 2 · fraction · S`. -/
def factor (S x : ℕ) : ℕ := S + loop S x 18 1 S

def term (S x : ℕ) : ℕ → ℕ
  | 0 => S
  | n + 1 => term S x n * x / (S * (n + 1))

theorem loop_eq (S x : ℕ) : ∀ fuel n, loop S x fuel (n + 1) (term S x n) =
    ∑ m ∈ range fuel, term S x (n + 1 + m) := by
  intro fuel
  induction fuel with
  | zero => intro n; rfl
  | succ fuel ih =>
    intro n
    change (if term S x (n + 1) = 0 then 0
      else term S x (n + 1) + loop S x fuel (n + 1 + 1) (term S x (n + 1))) = _
    rw [sum_range_succ', Nat.add_zero, ih (n + 1)]
    split
    · rename_i h0
      have hz : ∀ m, term S x (n + 1 + m) = 0 := by
        intro m
        induction m with
        | zero => exact h0
        | succ m ihm => rw [show n + 1 + (m + 1) = n + 1 + m + 1 by ring, term, ihm]; simp
      rw [h0, sum_eq_zero (fun m _ => by rw [show n + 1 + (m + 1) = n + 1 + (m + 1) from rfl, hz])]
    · rw [add_comm]
      congr 1
      exact sum_congr rfl (fun m _ => by rw [show n + 1 + 1 + m = n + 1 + (m + 1) by ring])

theorem factor_eq (S x : ℕ) : factor S x = ∑ m ∈ range 19, term S x m := by
  rw [factor, show loop S x 18 1 S = loop S x 18 (0 + 1) (term S x 0) from rfl, loop_eq,
    sum_range_succ' _ 18, add_comm, show term S x 0 = S from rfl,
    sum_congr rfl (fun m _ => by rw [show 0 + 1 + m = m + 1 by ring])]

theorem term_error {S x : ℕ} (hS : 0 < S) (hx : (x : ℝ) / S ≤ 7 / 10) (n : ℕ) :
    (term S x n : ℝ) ≤ S * (((x : ℝ) / S) ^ n / n.factorial) ∧
      S * (((x : ℝ) / S) ^ n / n.factorial) ≤ term S x n + if n = 0 then 0 else 2 := by
  have hS' : (0 : ℝ) < S := by exact_mod_cast hS
  set ρ : ℝ := (x : ℝ) / S with hρ
  have hρ0 : 0 ≤ ρ := by positivity
  have hxρ : (x : ℝ) = ρ * S := by rw [hρ]; field_simp
  induction n with
  | zero => simp [term]
  | succ n ih =>
    obtain ⟨u, l⟩ := ih
    have hn : (0 : ℝ) < n + 1 := by positivity
    have hd : 0 < S * (n + 1) := by positivity
    have e : (S : ℝ) * (ρ ^ (n + 1) / (n + 1).factorial) = S * (ρ ^ n / n.factorial) * (ρ / (n + 1)) := by
      rw [Nat.factorial_succ, pow_succ]; push_cast; field_simp
    have hquot : (term S x n : ℝ) * x / ((S * (n + 1) : ℕ) : ℝ) = term S x n * (ρ / (n + 1)) := by
      rw [hxρ]; push_cast; field_simp
    have h1 : (term S x (n + 1) : ℝ) ≤ term S x n * (ρ / (n + 1)) := by
      rw [term, ← hquot]; exact_mod_cast Nat.cast_div_le (α := ℝ)
    have h2 : (term S x n : ℝ) * (ρ / (n + 1)) < term S x (n + 1) + 1 := by
      rw [term, ← hquot, div_lt_iff₀ (by exact_mod_cast hd)]
      have := Nat.lt_div_mul_add (a := term S x n * x) hd
      have h3 : ((term S x n * x : ℕ) : ℝ) <
          ((term S x n * x / (S * (n + 1)) * (S * (n + 1)) + S * (n + 1) : ℕ) : ℝ) := by
        exact_mod_cast this
      push_cast at h3 ⊢
      linarith
    have hr0 : 0 ≤ ρ / (n + 1) := by positivity
    rw [e]
    constructor
    · exact h1.trans (mul_le_mul_of_nonneg_right u hr0)
    · rw [ite_eq_right (Nat.succ_ne_zero n)]
      have h4 := mul_le_mul_of_nonneg_right l hr0
      have h5 : (if n = 0 then (0 : ℝ) else 2) * (ρ / (n + 1)) ≤ 1 := by
        split
        · simp
        · rename_i hn0
          have : (2 : ℝ) ≤ n + 1 := by
            have : 1 ≤ n := Nat.one_le_iff_ne_zero.2 hn0
            have : (1 : ℝ) ≤ n := by exact_mod_cast this
            linarith
          rw [mul_div_assoc', div_le_one hn]
          linarith
      rw [add_mul] at h4
      linarith

/-- The factor never exceeds the exact exponential and is at most 37 units low. -/
theorem factor_bounds {S x : ℕ} (hS : 0 < S) (hS' : S ≤ 10 ^ 18) (hx : (x : ℝ) / S ≤ 7 / 10) :
    S ≤ factor S x ∧ (factor S x : ℝ) ≤ S * Real.exp ((x : ℝ) / S) ∧
      (S : ℝ) * Real.exp ((x : ℝ) / S) ≤ factor S x + 37 := by
  refine ⟨Nat.le_add_right _ _, ?_⟩
  have ht := term_error hS hx
  have hρ0 : (0 : ℝ) ≤ (x : ℝ) / S := by positivity
  have hS0 : (0 : ℝ) ≤ S := Nat.cast_nonneg _
  have hS1 : (S : ℝ) ≤ 10 ^ 18 := by exact_mod_cast hS'
  generalize (x : ℝ) / S = ρ at *
  rw [factor_eq, Nat.cast_sum]
  constructor
  · calc (∑ m ∈ range 19, (term S x m : ℝ))
        ≤ ∑ m ∈ range 19, (S : ℝ) * (ρ ^ m / m.factorial) := sum_le_sum fun m _ => (ht m).1
      _ = (S : ℝ) * ∑ m ∈ range 19, ρ ^ m / m.factorial := (mul_sum _ _ _).symm
      _ ≤ S * Real.exp ρ := mul_le_mul_of_nonneg_left (Real.sum_le_exp_of_nonneg hρ0 _) hS0
  · have h1 := Real.exp_bound' hρ0 (hx.trans (by norm_num)) (n := 19) (by norm_num)
    have h2 : (S : ℝ) * ∑ m ∈ range 19, ρ ^ m / m.factorial ≤
        (∑ m ∈ range 19, (term S x m : ℝ)) + 36 := by
      rw [mul_sum]
      calc ∑ m ∈ range 19, (S : ℝ) * (ρ ^ m / m.factorial)
          ≤ ∑ m ∈ range 19, ((term S x m : ℝ) + if m = 0 then 0 else 2) := sum_le_sum fun m _ => (ht m).2
        _ = (∑ m ∈ range 19, (term S x m : ℝ)) + 36 := by
            rw [sum_add_distrib]; congr 1
            rw [sum_range_succ']; simp; norm_num
    generalize (∑ m ∈ range 19, (term S x m : ℝ)) = total at *
    have h3 : ρ ^ 19 ≤ (7 / 10) ^ 19 := pow_le_pow_left₀ hρ0 hx _
    have hf : ((Nat.factorial 19 : ℕ) : ℝ) = 121645100408832000 := by norm_num [Nat.factorial]
    have h4 : ρ ^ 19 * ((19 : ℕ) + 1) / ((19 : ℕ).factorial * (19 : ℕ)) ≤ 1 / 10 ^ 18 := by
      rw [hf]
      calc ρ ^ 19 * ((19 : ℕ) + 1) / (121645100408832000 * (19 : ℕ))
          ≤ (7 / 10) ^ 19 * ((19 : ℕ) + 1) / (121645100408832000 * (19 : ℕ)) := by gcongr
        _ ≤ 1 / 10 ^ 18 := by norm_num
    generalize ρ ^ 19 * (((19 : ℕ) : ℝ) + 1) / ((19 : ℕ).factorial * (19 : ℕ)) = tail at *
    have h5 : (S : ℝ) * tail ≤ 1 := by
      rcases le_or_gt tail 0 with h | h
      · exact (mul_nonpos_of_nonneg_of_nonpos hS0 h).trans (by norm_num)
      · calc (S : ℝ) * tail ≤ 10 ^ 18 * (1 / 10 ^ 18) := by gcongr
          _ = 1 := by norm_num
    calc (S : ℝ) * Real.exp ρ ≤ S * (∑ m ∈ range 19, ρ ^ m / m.factorial + tail) :=
          mul_le_mul_of_nonneg_left h1 hS0
      _ = S * ∑ m ∈ range 19, ρ ^ m / m.factorial + S * tail := mul_add _ _ _
      _ ≤ total + 37 := by linarith

/-! ## `evolve` -/

section Evolve

variable {t h start : ℕ}

/-- `RATE_SCALE`. -/
def scale : ℕ := 10 ^ 18

theorem scale_pos : 0 < scale := by unfold scale; norm_num

/-- `x` for the part of `t` past the last whole half-life. -/
def exponent (t h : ℕ) : ℕ := ln2 * (t % h) / h

/-- The exact growth over the part of `t` past the last whole half-life. -/
noncomputable def partialGrowth (t h : ℕ) : ℝ := Real.exp (Real.log 2 * (((t % h : ℕ) : ℝ) / h))

theorem exponent_le (hh : 0 < h) :
    (exponent t h : ℝ) / scale ≤ Real.log 2 * (((t % h : ℕ) : ℝ) / h) ∧ (exponent t h : ℝ) / scale ≤ 7 / 10 := by
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  have hs : (0 : ℝ) < scale := by exact_mod_cast scale_pos
  have h1 : (exponent t h : ℝ) ≤ ln2 * ((t % h : ℕ) : ℝ) / h := by
    unfold exponent; refine Nat.cast_div_le.trans (le_of_eq ?_); push_cast; ring
  have hlt : ((t % h : ℕ) : ℝ) / h ≤ 1 := by
    rw [div_le_one hh']; exact_mod_cast (Nat.mod_lt _ hh).le
  have h0 : (0 : ℝ) ≤ ((t % h : ℕ) : ℝ) / h := by positivity
  have hln : (ln2 : ℝ) ≤ Real.log 2 * scale := by
    refine ln2_bounds.1.trans (le_of_eq ?_); unfold scale; push_cast; ring
  have h2 : (exponent t h : ℝ) / scale ≤ Real.log 2 * (((t % h : ℕ) : ℝ) / h) := by
    rw [div_le_iff₀ hs]
    calc (exponent t h : ℝ) ≤ ln2 * (((t % h : ℕ) : ℝ) / h) := by rw [← mul_div_assoc]; exact h1
      _ ≤ Real.log 2 * scale * (((t % h : ℕ) : ℝ) / h) := mul_le_mul_of_nonneg_right hln h0
      _ = _ := by ring
  refine ⟨h2, h2.trans ?_⟩
  have h3 := Real.log_two_lt_d9
  have h4 : 0 ≤ Real.log 2 := Real.log_nonneg (by norm_num)
  calc Real.log 2 * (((t % h : ℕ) : ℝ) / h) ≤ Real.log 2 * 1 := mul_le_mul_of_nonneg_left hlt h4
    _ ≤ 7 / 10 := by linarith

/-- `2^(t/h)` splits into whole half-lives and the rest. -/
theorem two_rpow (hh : 0 < h) : (2 : ℝ) ^ ((t : ℝ) / h) = 2 ^ (t / h) * partialGrowth t h := by
  have hh' : (h : ℝ) ≠ 0 := by positivity
  have e : (t : ℝ) / h = ((t / h : ℕ) : ℝ) + ((t % h : ℕ) : ℝ) / h := by
    have := Nat.div_add_mod t h
    have h2 : (t : ℝ) = h * ((t / h : ℕ) : ℝ) + ((t % h : ℕ) : ℝ) := by exact_mod_cast this.symm
    rw [h2]; field_simp
  rw [e, Real.rpow_add (by norm_num), Real.rpow_natCast]
  congr 1
  rw [Real.rpow_def_of_pos (by norm_num), partialGrowth]

theorem one_le_growth : 1 ≤ partialGrowth t h := by
  unfold partialGrowth
  rw [← Real.exp_zero]
  exact Real.exp_le_exp.2 (mul_nonneg (Real.log_nonneg (by norm_num)) (by positivity))

/-- The computed factor for the partial half-life. -/
def growthFactor (t h : ℕ) : ℕ := factor scale (exponent t h)

theorem growthFactor_bounds (hh : 0 < h) :
    scale ≤ growthFactor t h ∧ (growthFactor t h : ℝ) ≤ scale * partialGrowth t h := by
  obtain ⟨e1, e2⟩ := exponent_le (t := t) hh
  obtain ⟨f1, f2, -⟩ := factor_bounds scale_pos le_rfl e2
  exact ⟨f1, f2.trans (mul_le_mul_of_nonneg_left (Real.exp_le_exp.2 e1) (Nat.cast_nonneg _))⟩

/-- `evolve` upward and downward. -/
def rise (start t h : ℕ) : ℕ := start * 2 ^ (t / h) * growthFactor t h / scale
def fall (start t h : ℕ) : ℕ := start / 2 ^ (t / h) * scale / growthFactor t h

/-- **A rising rate never outruns the exact exponential and never drops**, so
`end - start` cannot underflow. -/
theorem rise_bounds (hh : 0 < h) :
    start ≤ rise start t h ∧ (rise start t h : ℝ) ≤ start * (2 : ℝ) ^ ((t : ℝ) / h) := by
  obtain ⟨f1, f2⟩ := growthFactor_bounds (t := t) hh
  have hs : (0 : ℝ) < scale := by exact_mod_cast scale_pos
  unfold rise
  constructor
  · rw [Nat.le_div_iff_mul_le scale_pos]
    exact Nat.mul_le_mul (Nat.le_mul_of_pos_right _ (by positivity)) f1
  · refine Nat.cast_div_le.trans ?_
    rw [div_le_iff₀ hs, two_rpow hh]
    push_cast
    calc (start : ℝ) * 2 ^ (t / h) * growthFactor t h
        ≤ start * 2 ^ (t / h) * (scale * partialGrowth t h) :=
          mul_le_mul_of_nonneg_left f2 (by positivity)
      _ = _ := by ring

/-- **A falling rate never rises and is at most two units of `1e-18` below the exact one.** -/
theorem fall_bounds (hh : 0 < h) :
    fall start t h ≤ start ∧ (start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h) - 2 < fall start t h := by
  obtain ⟨f1, f2⟩ := growthFactor_bounds (t := t) hh
  have hE := one_le_growth (t := t) (h := h)
  have hs := scale_pos
  unfold fall
  have hw : 0 < 2 ^ (t / h) := by positivity
  have h1 := Nat.div_le_self start (2 ^ (t / h))
  have h2 := Nat.lt_div_mul_add (a := start) hw
  rw [two_rpow hh]
  have ew : ((2 ^ (t / h) : ℕ) : ℝ) = 2 ^ (t / h) := by push_cast; ring
  rw [← ew]
  generalize start / 2 ^ (t / h) = s at *
  generalize 2 ^ (t / h) = w at *
  generalize growthFactor t h = f at *
  generalize partialGrowth t h = E at *
  generalize scale = S at *
  have hf0 : 0 < f := by omega
  have h3 := Nat.lt_div_mul_add (a := s * S) hf0
  constructor
  · apply Nat.div_le_of_le_mul
    calc s * S ≤ start * f := Nat.mul_le_mul h1 f1
      _ = _ := mul_comm _ _
  generalize s * S / f = q at *
  have hE0 : 0 < E := by linarith
  have h2' : (start : ℝ) < s * w + w := by exact_mod_cast h2
  have h3' : (s : ℝ) * S < q * f + f := by exact_mod_cast h3
  have hw' : (0 : ℝ) < w := by exact_mod_cast hw
  have hS' : (0 : ℝ) < S := by exact_mod_cast hs
  have hq0 : (0 : ℝ) ≤ q := Nat.cast_nonneg _
  rw [sub_lt_iff_lt_add, div_lt_iff₀ (mul_pos hw' hE0)]
  -- `s < (q + 1) E` and `start < (s + 1) w`.
  have h4 : (s : ℝ) < (q + 1) * E := by
    have h5 : (q : ℝ) * f + f ≤ (q + 1) * (S * E) := by nlinarith
    have h6 : (s : ℝ) * S < (q + 1) * E * S := by linarith
    exact lt_of_mul_lt_mul_right h6 hS'.le
  calc (start : ℝ) < (s + 1) * w := by linarith
    _ ≤ ((q + 1) * E + E) * w := by gcongr
    _ = (q + 2) * (w * E) := by ring

end Evolve

/-! ## `half_life_crossing_ms` -/

section Crossing

/-- The normalization shift. -/
def wholePart (high low : ℕ) : ℕ :=
  let whole := Nat.log2 high - Nat.log2 low
  if high / 2 ^ whole < low then whole - 1 else whole

/-- The bit loop. -/
def bits (S : ℕ) : ℕ → ℕ → ℕ → ℕ
  | 0, _, f => f
  | k + 1, r, f =>
    if 2 * S ≤ r * r / S then bits S k (r * r / S / 2) (f ||| 2 ^ k) else bits S k (r * r / S) f

/-- The ratio is normalized to `[1, 2)`, and the shift of `low` drops no bit. -/
theorem wholePart_spec {high low : ℕ} (hl : 0 < low) (hle : low ≤ high) :
    low * 2 ^ wholePart high low ≤ high ∧ high < 2 * (low * 2 ^ wholePart high low) := by
  have hh : 0 < high := lt_of_lt_of_le hl hle
  have a1 := Nat.log2_self_le hh.ne'
  have a2 := Nat.lt_log2_self (n := high)
  have b1 := Nat.log2_self_le hl.ne'
  have b2 := Nat.lt_log2_self (n := low)
  have hmono : Nat.log2 low ≤ Nat.log2 high := by
    by_contra hc
    push Not at hc
    have : 2 ^ (Nat.log2 high + 1) ≤ 2 ^ Nat.log2 low := Nat.pow_le_pow_right (by norm_num) hc
    omega
  unfold wholePart
  dsimp only
  obtain ⟨w, hw⟩ := Nat.exists_eq_add_of_le hmono
  rw [hw] at a1 a2 ⊢
  rw [Nat.add_sub_cancel_left]
  generalize Nat.log2 low = m at *
  have ew : 2 ^ (m + w) = 2 ^ m * 2 ^ w := pow_add _ _ _
  have ew1 : 2 ^ (m + w + 1) = 2 ^ m * 2 ^ w * 2 := by rw [pow_succ, pow_add]
  have em1 : 2 ^ (m + 1) = 2 ^ m * 2 := pow_succ _ _
  rw [ew] at a1
  rw [ew1] at a2
  rw [em1] at b2
  have hpos : 0 < 2 ^ w := by positivity
  split
  · rename_i h
    rw [Nat.div_lt_iff_lt_mul hpos] at h
    have hw0 : w ≠ 0 := by rintro rfl; simp at h; omega
    obtain ⟨v, rfl⟩ := Nat.exists_eq_succ_of_ne_zero hw0
    rw [Nat.succ_eq_add_one, Nat.add_sub_cancel]
    rw [Nat.succ_eq_add_one, pow_succ] at a1 h
    constructor
    · nlinarith [Nat.mul_lt_mul_of_pos_right b2 (show 0 < 2 ^ v by positivity)]
    · nlinarith
  · rename_i h
    rw [not_lt, Nat.le_div_iff_mul_le hpos] at h
    refine ⟨h, ?_⟩
    nlinarith [Nat.mul_le_mul_right (2 ^ w) b1]

/-- The loop returns bits of a lower bound on the base-two logarithm. -/
theorem bits_spec {S : ℕ} (hS : 0 < S) : ∀ (k r m : ℕ), S ≤ r → r < 2 * S →
    ∃ g, bits S k r (m * 2 ^ k) = m * 2 ^ k + g ∧ g < 2 ^ k ∧
      (2 : ℝ) ^ g ≤ ((r : ℝ) / S) ^ 2 ^ k := by
  have hS' : (0 : ℝ) < S := by exact_mod_cast hS
  intro k
  induction k with
  | zero =>
    intro r m h1 _
    refine ⟨0, by simp [bits], by norm_num, ?_⟩
    simp only [pow_zero, pow_one]
    rw [le_div_iff₀ hS', one_mul]; exact_mod_cast h1
  | succ k ih =>
    intro r m h1 h2
    have hsq : S ≤ r * r / S := by
      rw [Nat.le_div_iff_mul_le hS]; exact Nat.mul_le_mul h1 h1
    have hsq2 : r * r / S < 4 * S := by
      rw [Nat.div_lt_iff_lt_mul hS]; nlinarith
    have hr : ((r * r / S : ℕ) : ℝ) / S ≤ ((r : ℝ) / S) ^ 2 := by
      rw [div_le_iff₀ hS']
      refine Nat.cast_div_le.trans (le_of_eq ?_)
      push_cast; field_simp
    have hpow : ((r : ℝ) / S) ^ 2 ^ (k + 1) = (((r : ℝ) / S) ^ 2) ^ 2 ^ k := by
      rw [← pow_mul, pow_succ 2 k, mul_comm (2 ^ k) 2]
    unfold bits
    rw [hpow]
    generalize r * r / S = q at *
    split
    · rename_i hge
      have hor : m * 2 ^ (k + 1) ||| 2 ^ k = (2 * m + 1) * 2 ^ k := by
        rw [mul_comm m, ← Nat.two_pow_add_eq_or_of_lt (Nat.pow_lt_pow_right (by norm_num) (Nat.lt_succ_self k)),
          pow_succ]
        ring
      rw [hor]
      obtain ⟨g, g1, g2, g3⟩ := ih (q / 2) (2 * m + 1) (by omega) (by omega)
      refine ⟨2 ^ k + g, ?_, by rw [pow_succ]; omega, ?_⟩
      · rw [g1, pow_succ]; ring
      · have hhalf : 2 * (((q / 2 : ℕ) : ℝ) / S) ≤ ((r : ℝ) / S) ^ 2 := by
          refine le_trans ?_ hr
          rw [← mul_div_assoc]
          have : (2 : ℝ) * ((q / 2 : ℕ) : ℝ) ≤ q := by exact_mod_cast Nat.mul_div_le q 2
          gcongr
        calc (2 : ℝ) ^ (2 ^ k + g) = 2 ^ 2 ^ k * 2 ^ g := pow_add _ _ _
          _ ≤ 2 ^ 2 ^ k * (((q / 2 : ℕ) : ℝ) / S) ^ 2 ^ k := by gcongr
          _ = (2 * (((q / 2 : ℕ) : ℝ) / S)) ^ 2 ^ k := (mul_pow _ _ _).symm
          _ ≤ _ := by gcongr
    · rename_i hlt
      have hm : m * 2 ^ (k + 1) = 2 * m * 2 ^ k := by rw [pow_succ]; ring
      rw [hm]
      obtain ⟨g, g1, g2, g3⟩ := ih q (2 * m) hsq (by omega)
      refine ⟨g, g1, by rw [pow_succ]; omega, ?_⟩
      exact g3.trans (by gcongr)

theorem root_le {y : ℝ} {g N : ℕ} (hN : 0 < N) (hy : 0 ≤ y) (h : (2 : ℝ) ^ g ≤ y ^ N) :
    (2 : ℝ) ^ ((g : ℝ) / N) ≤ y := by
  have hN' : (N : ℝ) ≠ 0 := by positivity
  rw [← pow_le_pow_iff_left₀ (by positivity) hy hN.ne', ← Real.rpow_natCast ((2 : ℝ) ^ ((g : ℝ) / N)),
    ← Real.rpow_mul (by norm_num), div_mul_cancel₀ _ hN', Real.rpow_natCast]
  exact h

/-- `half_life_crossing_ms`. -/
def crossing (S high low h : ℕ) : ℕ :=
  let whole := wholePart high low
  (whole * 2 ^ 32 + bits S 32 (high * S / (low * 2 ^ whole)) 0) * h / 2 ^ 32

/-- **The crossing time is never late**: at the returned time the exact exponential has
not passed the bound. -/
theorem crossing_le {S high low h : ℕ} (hS : 0 < S) (hl : 0 < low) (hle : low ≤ high) (hh : 0 < h) :
    (low : ℝ) * (2 : ℝ) ^ ((crossing S high low h : ℝ) / h) ≤ high := by
  obtain ⟨w1, w2⟩ := wholePart_spec hl hle
  unfold crossing
  dsimp only
  generalize wholePart high low = w at *
  have hS' : (0 : ℝ) < S := by exact_mod_cast hS
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  have hlw : 0 < low * 2 ^ w := by positivity
  have r1 : S ≤ high * S / (low * 2 ^ w) := by
    rw [Nat.le_div_iff_mul_le hlw, mul_comm]; exact Nat.mul_le_mul_right _ w1
  have r2 : high * S / (low * 2 ^ w) < 2 * S := by
    rw [Nat.div_lt_iff_lt_mul hlw]
    calc high * S < 2 * (low * 2 ^ w) * S := Nat.mul_lt_mul_of_pos_right w2 hS
      _ = _ := by ring
  obtain ⟨g, g1, -, g3⟩ := bits_spec hS 32 _ 0 r1 r2
  rw [Nat.zero_mul, Nat.zero_add] at g1
  rw [g1]
  have hratio : ((high * S / (low * 2 ^ w) : ℕ) : ℝ) / S ≤ high / (low * 2 ^ w) := by
    rw [div_le_iff₀ hS']
    refine Nat.cast_div_le.trans (le_of_eq ?_)
    push_cast; ring
  have hlw' : (0 : ℝ) < low * 2 ^ w := by exact_mod_cast hlw
  have hx0 : (0 : ℝ) ≤ high / (low * 2 ^ w) := by positivity
  have g4 : (2 : ℝ) ^ g ≤ ((high : ℝ) / (low * 2 ^ w)) ^ 2 ^ 32 := g3.trans (by gcongr)
  -- Take the `2^32`-th root.
  have g5 : (2 : ℝ) ^ ((g : ℝ) / (2 ^ 32 : ℕ)) ≤ high / (low * 2 ^ w) :=
    root_le (by positivity) hx0 g4
  have ht : ((((w * 2 ^ 32 + g) * h / 2 ^ 32 : ℕ) : ℝ)) / h ≤ w + (g : ℝ) / (2 ^ 32 : ℕ) := by
    rw [div_le_iff₀ hh']
    refine Nat.cast_div_le.trans (le_of_eq ?_)
    push_cast; ring
  calc (low : ℝ) * (2 : ℝ) ^ ((((w * 2 ^ 32 + g) * h / 2 ^ 32 : ℕ) : ℝ) / h)
      ≤ low * (2 : ℝ) ^ ((w : ℝ) + (g : ℝ) / (2 ^ 32 : ℕ)) := by
        gcongr
        · norm_num
    _ = low * 2 ^ w * (2 : ℝ) ^ ((g : ℝ) / (2 ^ 32 : ℕ)) := by
        rw [Real.rpow_add (by norm_num), Real.rpow_natCast]; ring
    _ ≤ low * 2 ^ w * (high / (low * 2 ^ w)) := by gcongr
    _ = high := by field_simp

/-- **A rate evolved up to the crossing never exceeds its ceiling.** -/
theorem rise_le_ceiling {start bound h t : ℕ} (hs : 0 < start) (hb : start ≤ bound) (hh : 0 < h)
    (ht : t ≤ crossing scale bound start h) : rise start t h ≤ bound := by
  have h1 := (rise_bounds (start := start) (t := t) hh).2
  have h2 := crossing_le scale_pos hs hb hh
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  have h3 : (start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h) ≤
      start * (2 : ℝ) ^ ((crossing scale bound start h : ℝ) / h) := by
    gcongr
    norm_num
  exact_mod_cast h1.trans (h3.trans h2)

end Crossing

/-! ## The area under the rate -/

/-- `mul_div_u128(change, half_life · RATE_TO_NAD, LN_TWO)`. -/
def area (change h : ℕ) : ℕ := change * (h * 10 ^ 9) / ln2

/-- **Interest over a rising interval is at most the exact integral of the rate**, up to one
part in `10^17`. The integral of `r · 2^(s/h)` over `[0, t]` is `r · h / ln 2 · (2^(t/h) - 1)`. -/
theorem area_le {start t h : ℕ} (hh : 0 < h) :
    (area (rise start t h - start) h : ℝ) ≤
      start * h / Real.log 2 * ((2 : ℝ) ^ ((t : ℝ) / h) - 1) / 10 ^ 9 * (1 + 1 / 10 ^ 17) := by
  obtain ⟨r1, r2⟩ := rise_bounds (start := start) (t := t) hh
  unfold area
  refine Nat.cast_div_le.trans ?_
  push_cast [Nat.cast_sub r1]
  have hl0 : (0 : ℝ) < Real.log 2 := Real.log_pos (by norm_num)
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  have hln : (0 : ℝ) < ln2 := by unfold ln2; norm_num
  have h1 := ln2_bounds.2
  have hX : (rise start t h : ℝ) - start ≤ start * ((2 : ℝ) ^ ((t : ℝ) / h) - 1) := by
    rw [mul_sub, mul_one]; linarith
  have hX0 : (0 : ℝ) ≤ start * ((2 : ℝ) ^ ((t : ℝ) / h) - 1) := by
    refine le_trans ?_ hX
    have : (start : ℝ) ≤ rise start t h := by exact_mod_cast r1
    linarith
  generalize (rise start t h : ℝ) - start = c at *
  have e : (start : ℝ) * h / Real.log 2 * ((2 : ℝ) ^ ((t : ℝ) / h) - 1) / 10 ^ 9 * (1 + 1 / 10 ^ 17) =
      start * ((2 : ℝ) ^ ((t : ℝ) / h) - 1) * (h * 1000000000) * ((1 + 1 / 10 ^ 17) / (Real.log 2 * 10 ^ 18)) := by
    field_simp
    ring
  rw [e]
  generalize (start : ℝ) * ((2 : ℝ) ^ ((t : ℝ) / h) - 1) = X at *
  rw [div_eq_mul_inv]
  have h2 : (ln2 : ℝ)⁻¹ ≤ (1 + 1 / 10 ^ 17) / (Real.log 2 * 10 ^ 18) := by
    rw [inv_eq_one_div, div_le_div_iff₀ hln (by positivity)]
    have : (10 : ℝ) ^ 17 ≤ ln2 := by unfold ln2; norm_num
    nlinarith
  calc c * (h * 1000000000) * (ln2 : ℝ)⁻¹ ≤ X * (h * 1000000000) * (ln2 : ℝ)⁻¹ := by gcongr
    _ ≤ X * (h * 1000000000) * ((1 + 1 / 10 ^ 17) / (Real.log 2 * 10 ^ 18)) := by gcongr

end Rate

end Dusk
