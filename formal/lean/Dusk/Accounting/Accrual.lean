import Dusk.Accounting.Controller

/-!
# One accrual

What `accrue_risk_rate` does to the rate and to the interest of an interval.

* `accrue_rate`: the rate ends between the floor of 1% and the numeric ceiling.
* `accrue_direction`: risk moves it one way only.
* `accrue_area`: interest is at least that of the floor rate and at most that of the highest rate
  on the path, up to ten units of `10^-9` per year and millisecond.

`AccrualChecks` shows that the step always completes, `RatePath` that accruing more often doesn't
steer the rate.
-/

namespace Dusk

namespace Rate

variable {t h start : ℕ}

/-! ## The factor and one evolution, from both sides -/

theorem scale_real : (scale : ℝ) = 10 ^ 18 := by unfold scale; norm_num

/-- The computed factor is at most 43 units of `10^-18` low. -/
theorem growthFactor_ge (hh : 0 < h) : (scale : ℝ) * partialGrowth t h ≤ growthFactor t h + 43 := by
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  obtain ⟨e1, e2⟩ := exponent_le (t := t) hh
  have h3 := (factor_bounds scale_pos le_rfl e2).2.2
  have hf0 : 0 ≤ ((t % h : ℕ) : ℝ) / h := by positivity
  have hf1 : ((t % h : ℕ) : ℝ) / h ≤ 1 := by
    rw [div_le_one hh']; exact_mod_cast (Nat.mod_lt _ hh).le
  have hlog : 0 ≤ Real.log 2 := Real.log_nonneg (by norm_num)
  -- The exponent is less than two units low.
  have h1 : Real.log 2 * (((t % h : ℕ) : ℝ) / h) ≤ (exponent t h : ℝ) / scale + 2 / scale := by
    have h2 : (ln2 : ℝ) * (((t % h : ℕ) : ℝ) / h) ≤ exponent t h + 1 := by
      have h4 := Nat.lt_div_mul_add (a := ln2 * (t % h)) hh
      have h5 : ((ln2 * (t % h) : ℕ) : ℝ) < ((ln2 * (t % h) / h * h + h : ℕ) : ℝ) := by exact_mod_cast h4
      rw [← mul_div_assoc, div_le_iff₀ hh']
      unfold exponent
      push_cast at h5 ⊢
      linarith
    have h4 := ln2_bounds.2
    rw [← add_div, scale_real, le_div_iff₀ (by norm_num)]
    have h5 := mul_le_mul_of_nonneg_right h4.le hf0
    linarith
  have h4 : Real.exp (2 / (scale : ℝ)) ≤ 1 + 3 / scale := by
    refine (Real.exp_bound_div_one_sub_of_interval (by positivity) ?_).trans ?_ <;> rw [scale_real] <;>
      norm_num
  have h5 : Real.exp ((exponent t h : ℝ) / scale) ≤ 2 := by
    calc Real.exp ((exponent t h : ℝ) / scale) ≤ Real.exp (Real.log 2) := by
          refine Real.exp_le_exp.2 (e1.trans ?_)
          calc Real.log 2 * (((t % h : ℕ) : ℝ) / h) ≤ Real.log 2 * 1 := mul_le_mul_of_nonneg_left hf1 hlog
            _ = Real.log 2 := mul_one _
      _ = 2 := Real.exp_log (by norm_num)
  have hs : (0 : ℝ) < scale := by exact_mod_cast scale_pos
  have h6 : 0 < Real.exp ((exponent t h : ℝ) / scale) := Real.exp_pos _
  change (scale : ℝ) * Real.exp ((exponent t h : ℝ) / scale) ≤ (growthFactor t h : ℝ) + 37 at h3
  calc (scale : ℝ) * partialGrowth t h
      ≤ scale * Real.exp ((exponent t h : ℝ) / scale + 2 / scale) :=
        mul_le_mul_of_nonneg_left (Real.exp_le_exp.2 h1) hs.le
    _ = scale * Real.exp ((exponent t h : ℝ) / scale) * Real.exp (2 / scale) := by rw [Real.exp_add]; ring
    _ ≤ scale * Real.exp ((exponent t h : ℝ) / scale) * (1 + 3 / scale) :=
        mul_le_mul_of_nonneg_left h4 (by positivity)
    _ = scale * Real.exp ((exponent t h : ℝ) / scale) + 3 * Real.exp ((exponent t h : ℝ) / scale) := by
        field_simp
    _ ≤ growthFactor t h + 43 := by linarith

/-- A rising rate follows the exact exponential to 43 parts in `10^18`, less one unit. -/
theorem rise_ge (hh : 0 < h) :
    (start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h) * (1 - 43 / 10 ^ 18) - 1 ≤ rise start t h := by
  have h1 := growthFactor_ge (t := t) hh
  have hE := one_le_growth (t := t) (h := h)
  have h2 : start * 2 ^ (t / h) * growthFactor t h < rise start t h * scale + scale :=
    Nat.lt_div_mul_add scale_pos
  have h3 : ((start * 2 ^ (t / h) * growthFactor t h : ℕ) : ℝ) < ((rise start t h * scale + scale : ℕ) : ℝ) := by
    exact_mod_cast h2
  rw [two_rpow hh, ← mul_assoc]
  push_cast at h3
  have hA : (0 : ℝ) ≤ start * 2 ^ (t / h) := by positivity
  generalize (start : ℝ) * 2 ^ (t / h) = A at *
  rw [scale_real] at h1 h3
  have h4 := mul_le_mul_of_nonneg_left h1 hA
  have h5 := mul_le_mul_of_nonneg_left hE hA
  linarith

/-- A falling rate is at most 44 parts in `10^18` above the exact one. -/
theorem fall_le (hh : 0 < h) :
    (fall start t h : ℝ) ≤ start / (2 : ℝ) ^ ((t : ℝ) / h) * (1 + 44 / 10 ^ 18) := by
  have h1 := growthFactor_ge (t := t) hh
  have hE := one_le_growth (t := t) (h := h)
  have hg : (0 : ℝ) < growthFactor t h := by
    exact_mod_cast scale_pos.trans_le (growthFactor_bounds (t := t) hh).1
  have h2 : (fall start t h : ℝ) ≤ ((start / 2 ^ (t / h) * scale : ℕ) : ℝ) / growthFactor t h := Nat.cast_div_le
  have h3 : ((start / 2 ^ (t / h) : ℕ) : ℝ) ≤ start / 2 ^ (t / h) := by
    refine Nat.cast_div_le.trans (le_of_eq ?_); push_cast; ring
  rw [two_rpow hh]
  push_cast at h2
  refine h2.trans ?_
  have hw : (0 : ℝ) < 2 ^ (t / h) := by positivity
  have hE0 : 0 < partialGrowth t h := by linarith
  have e : (start : ℝ) / (2 ^ (t / h) * partialGrowth t h) = start / 2 ^ (t / h) / partialGrowth t h := by
    rw [div_div]
  rw [e]
  have hA : (0 : ℝ) ≤ start / 2 ^ (t / h) := by positivity
  generalize (start : ℝ) / 2 ^ (t / h) = A at *
  rw [scale_real] at h1 ⊢
  -- `10^18 · E ≤ f (1 + 44 / 10^18)` as the factor is at least one.
  have h4 : (10 : ℝ) ^ 18 / growthFactor t h ≤ (1 + 44 / 10 ^ 18) / partialGrowth t h := by
    rw [div_le_div_iff₀ hg hE0]
    linarith
  calc _ ≤ A * 10 ^ 18 / growthFactor t h := by gcongr
    _ = A * (10 ^ 18 / growthFactor t h) := by ring
    _ ≤ A * ((1 + 44 / 10 ^ 18) / partialGrowth t h) := mul_le_mul_of_nonneg_left h4 hA
    _ = _ := by ring

/-! ## The time to a bound -/

/-- The rate range spans less than 41 doublings. -/
theorem crossing_lt {high low : ℕ} (hh : 0 < h) (hl : floorRate ≤ low) (hle : low ≤ high)
    (hu : high ≤ ceilingRate) : crossing scale high low h < 41 * h := by
  have hl0 : 0 < low := lt_of_lt_of_le (by unfold floorRate; norm_num) hl
  have h1 := crossing_le scale_pos hl0 hle hh
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  by_contra hcon
  rw [not_lt] at hcon
  have h2 : (41 : ℝ) ≤ (crossing scale high low h : ℝ) / h := by
    rw [le_div_iff₀ hh']; exact_mod_cast hcon
  have h3 : (2 : ℝ) ^ (41 : ℕ) ≤ (2 : ℝ) ^ ((crossing scale high low h : ℝ) / h) := by
    rw [← Real.rpow_natCast]
    exact Real.rpow_le_rpow_of_exponent_le (by norm_num) (by exact_mod_cast h2)
  have h4 : (10 : ℝ) ^ 16 ≤ low := by unfold floorRate at hl; exact_mod_cast hl
  have h5 : (high : ℝ) ≤ (2 ^ 64 - 1) * 10 ^ 9 := by
    have : (high : ℝ) ≤ (ceilingRate : ℕ) := by exact_mod_cast hu
    refine this.trans (le_of_eq ?_); unfold ceilingRate; norm_num
  have h6 : (10 : ℝ) ^ 16 * 2 ^ (41 : ℕ) ≤ high :=
    (mul_le_mul h4 h3 (by positivity) (Nat.cast_nonneg _)).trans h1
  have h7 := h6.trans h5
  norm_num at h7

/-- Before the crossing a falling rate is still above its floor. -/
theorem fall_ge_floor (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start)
    (ht : t < crossing scale start floorRate h) : floorRate ≤ fall start t h := by
  have hl0 : 0 < floorRate := by unfold floorRate; norm_num
  have h1 := crossing_le scale_pos hl0 hs hh
  have h2 := (fall_bounds (start := start) (t := t) hh).2
  have hhq : (0 : ℝ) < h := by exact_mod_cast hh
  have hhq' : (h : ℝ) ≤ 2592000000 := by exact_mod_cast hh'
  generalize crossing scale start floorRate h = c at *
  have hc : (t : ℝ) + 1 ≤ c := by exact_mod_cast ht
  -- One millisecond is worth more than the two units of rounding.
  have h3 : (1 : ℝ) + Real.log 2 / h ≤ (2 : ℝ) ^ ((c : ℝ) / h - t / h) := by
    have h4 : 1 / (h : ℝ) ≤ (c : ℝ) / h - t / h := by
      rw [← sub_div]; exact div_le_div_of_nonneg_right (by linarith) hhq.le
    calc (1 : ℝ) + Real.log 2 / h ≤ Real.exp (Real.log 2 / h) := by
          have := Real.add_one_le_exp (Real.log 2 / h); linarith
      _ = (2 : ℝ) ^ (1 / (h : ℝ)) := by rw [Real.rpow_def_of_pos (by norm_num)]; congr 1; ring
      _ ≤ _ := Real.rpow_le_rpow_of_exponent_le (by norm_num) h4
  have h5 : (floorRate : ℝ) * (1 + Real.log 2 / h) ≤ start / (2 : ℝ) ^ ((t : ℝ) / h) := by
    rw [le_div_iff₀ (by positivity)]
    calc (floorRate : ℝ) * (1 + Real.log 2 / h) * (2 : ℝ) ^ ((t : ℝ) / h)
        ≤ floorRate * (2 : ℝ) ^ ((c : ℝ) / h - t / h) * (2 : ℝ) ^ ((t : ℝ) / h) := by gcongr
      _ = floorRate * (2 : ℝ) ^ ((c : ℝ) / h) := by
          rw [mul_assoc, ← Real.rpow_add (by norm_num)]; congr 2; ring
      _ ≤ start := h1
  have h6 : (2 : ℝ) ≤ floorRate * (Real.log 2 / h) := by
    have h7 := Real.log_two_gt_d9
    have h8 : (floorRate : ℝ) = 10 ^ 16 := by unfold floorRate; norm_num
    rw [h8, ← mul_div_assoc, le_div_iff₀ hhq]
    linarith
  have h7 : (floorRate : ℝ) < fall start t h := by linarith
  exact_mod_cast h7.le

/-! ## The step -/

variable {c : Bands} {previous utilization : ℕ} {signal : Option ℕ}

/-- The stored rate, brought into range. -/
def clampRate (previous : ℕ) : ℕ := min (max previous floorRate) ceilingRate

theorem floor_le_ceiling : floorRate ≤ ceilingRate := by unfold floorRate ceilingRate; norm_num

theorem clampRate_bounds : floorRate ≤ clampRate previous ∧ clampRate previous ≤ ceilingRate :=
  ⟨le_min (le_max_right _ _) floor_le_ceiling, min_le_right _ _⟩

theorem Bands.Valid.halfLife_pos (hc : c.Valid) : 0 < c.halfLife :=
  lt_of_lt_of_le (by norm_num) hc.2.2.2.2.1

/-- The rate after a rise that may meet its bound. -/
theorem riseUntil_rate {bound cross : ℕ} (hh : 0 < h) (hs : start ≤ bound)
    (hc : ∀ s, s ≤ cross → rise start s h ≤ bound) :
    start ≤ (riseUntil start bound t h cross).1 ∧ (riseUntil start bound t h cross).1 ≤ bound := by
  unfold riseUntil
  dsimp only
  split
  · exact ⟨hs, le_rfl⟩
  · exact ⟨(rise_bounds hh).1, hc _ (min_le_right _ _)⟩

theorem fallUntil_rate {bound cross : ℕ} (hh : 0 < h) (hs : bound ≤ start)
    (hc : ∀ s, s < cross → bound ≤ fall start s h) :
    bound ≤ (fallUntil start bound t h cross).1 ∧ (fallUntil start bound t h cross).1 ≤ start := by
  unfold fallUntil
  dsimp only
  split
  · exact ⟨le_rfl, hs⟩
  · rename_i hlt
    exact ⟨hc _ (lt_of_le_of_lt (min_le_left _ _) (not_le.1 hlt)), (fall_bounds hh).1⟩

/-- The rate moves one way at most: up on thin coverage or high utilization, down on both being
comfortable, and not at all otherwise. -/
theorem accrue_direction (hc : c.Valid) (ht : 0 < t) :
    match c.move signal utilization with
    | .up => clampRate previous ≤ (accrue c previous signal utilization t).1
    | .hold => (accrue c previous signal utilization t).1 = clampRate previous
    | .down => (accrue c previous signal utilization t).1 ≤ clampRate previous := by
  have hb := clampRate_bounds (previous := previous)
  have hh := hc.halfLife_pos
  have h0 : 0 < clampRate previous := lt_of_lt_of_le (by unfold floorRate; norm_num) hb.1
  unfold accrue
  rw [ite_eq_right ht.ne']
  dsimp only
  change match c.move signal utilization with
    | .up => _
    | .hold => _
    | .down => _
  cases c.move signal utilization <;> dsimp only
  · split
    · exact (rise_bounds hh).1
    · exact (riseUntil_rate hh hb.2 (fun s hs => rise_le_ceiling h0 hb.2 hh hs)).1
  · rfl
  · exact (fallUntil_rate hh hb.1 (fun s hs => fall_ge_floor hh hc.2.2.2.2.2 hb.1 hs)).2

/-- Whatever was stored, the rate after a step is between the 1% floor and the ceiling. -/
theorem accrue_rate (hc : c.Valid) (ht : 0 < t) :
    floorRate ≤ (accrue c previous signal utilization t).1 ∧
      (accrue c previous signal utilization t).1 ≤ ceilingRate := by
  have hb := clampRate_bounds (previous := previous)
  have hh := hc.halfLife_pos
  have h0 : 0 < clampRate previous := lt_of_lt_of_le (by unfold floorRate; norm_num) hb.1
  unfold accrue
  rw [ite_eq_right ht.ne']
  dsimp only
  cases c.move signal utilization <;> dsimp only
  · split
    · rename_i h1
      exact ⟨hb.1.trans (rise_bounds hh).1, h1.2⟩
    · have := riseUntil_rate (t := t) hh hb.2 (fun s hs => rise_le_ceiling h0 hb.2 hh hs)
      exact ⟨hb.1.trans this.1, this.2⟩
  · exact hb
  · have := fallUntil_rate (t := t) hh hb.1 (fun s hs => fall_ge_floor hh hc.2.2.2.2.2 hb.1 hs)
    exact ⟨this.1, this.2.trans hb.2⟩

/-! ## The interest of a step -/

theorem floorRate_real : (floorRate : ℝ) = 10 ^ 16 := by unfold floorRate; norm_num
theorem ceilingRate_real : (ceilingRate : ℝ) = (2 ^ 64 - 1) * 10 ^ 9 := by unfold ceilingRate; norm_num

/-- `area` from both sides, for a change that is `y = log 2 · s / h` times some rate, off by `e`. -/
theorem area_ge {change : ℕ} {r e s : ℝ} (hh : 0 < h) (hh' : h ≤ 2592000000) (hr : 0 ≤ r) (he : 0 ≤ e)
    (hs : 0 ≤ s) (hc : r * (Real.log 2 * (s / h)) - e ≤ change) :
    r * s / 10 ^ 9 ≤ area change h + (4 * e + 1) := by
  have hhq : (0 : ℝ) < h := by exact_mod_cast hh
  have hhq' : (h : ℝ) ≤ 2592000000 := by exact_mod_cast hh'
  have hL : (0 : ℝ) < ln2 := by unfold ln2; norm_num
  have h1 : ((change * (h * 10 ^ 9) : ℕ) : ℝ) < ((area change h * ln2 + ln2 : ℕ) : ℝ) := by
    exact_mod_cast Nat.lt_div_mul_add (a := change * (h * 10 ^ 9)) (by unfold ln2; norm_num)
  push_cast at h1
  have h2 := mul_le_mul_of_nonneg_right hc (show (0 : ℝ) ≤ h * 10 ^ 9 by positivity)
  have e1 : (r * (Real.log 2 * (s / h)) - e) * (h * 10 ^ 9) = r * s * (Real.log 2 * 10 ^ 9) - e * h * 10 ^ 9 := by
    field_simp
  rw [e1] at h2
  have h3 : r * s / 10 ^ 9 * ln2 ≤ r * s * (Real.log 2 * 10 ^ 9) := by
    have h4 := mul_le_mul_of_nonneg_left ln2_bounds.1 (show 0 ≤ r * s / 10 ^ 9 by positivity)
    refine h4.trans (le_of_eq ?_)
    ring
  have h5 : e * h * 10 ^ 9 ≤ 4 * e * ln2 := by
    have h6 : e * h ≤ e * 2592000000 := mul_le_mul_of_nonneg_left hhq' he
    have h7 : (2592000000 : ℝ) * 10 ^ 9 ≤ 4 * ln2 := by unfold ln2; norm_num
    have h8 := mul_le_mul_of_nonneg_left h7 he
    linarith
  refine le_of_mul_le_mul_right ?_ hL
  linarith

theorem area_le' {change : ℕ} {r e s : ℝ} (hh : 0 < h) (hh' : h ≤ 2592000000) (hr : 0 ≤ r) (he : 0 ≤ e)
    (hs : 0 ≤ s) (hc : (change : ℝ) ≤ r * (Real.log 2 * (s / h)) + e) :
    (area change h : ℝ) ≤ r * s / 10 ^ 9 * (1 + 1 / 10 ^ 17) + 4 * e := by
  have hhq : (0 : ℝ) < h := by exact_mod_cast hh
  have hhq' : (h : ℝ) ≤ 2592000000 := by exact_mod_cast hh'
  have hL : (0 : ℝ) < ln2 := by unfold ln2; norm_num
  have h1 : (area change h : ℝ) ≤ ((change * (h * 10 ^ 9) : ℕ) : ℝ) / ln2 := Nat.cast_div_le
  refine h1.trans ?_
  rw [div_le_iff₀ hL]
  push_cast
  have h2 := mul_le_mul_of_nonneg_right hc (show (0 : ℝ) ≤ h * 10 ^ 9 by positivity)
  have e1 : (r * (Real.log 2 * (s / h)) + e) * (h * 10 ^ 9) = r * s * (Real.log 2 * 10 ^ 9) + e * h * 10 ^ 9 := by
    field_simp
  rw [e1] at h2
  have h3 : r * s * (Real.log 2 * 10 ^ 9) ≤ r * s / 10 ^ 9 * (1 + 1 / 10 ^ 17) * ln2 := by
    have h4 : Real.log 2 * 10 ^ 18 ≤ (1 + 1 / 10 ^ 17) * ln2 := by
      have h5 := ln2_bounds.2
      have : (10 : ℝ) ^ 17 ≤ ln2 := by unfold ln2; norm_num
      linarith
    have h5 := mul_le_mul_of_nonneg_left h4 (show 0 ≤ r * s / 10 ^ 9 by positivity)
    calc r * s * (Real.log 2 * 10 ^ 9) = r * s / 10 ^ 9 * (Real.log 2 * 10 ^ 18) := by ring
      _ ≤ _ := h5.trans (le_of_eq (by ring))
  have h5 : e * h * 10 ^ 9 ≤ 4 * e * ln2 := by
    have h6 : e * h ≤ e * 2592000000 := mul_le_mul_of_nonneg_left hhq' he
    have h7 : (2592000000 : ℝ) * 10 ^ 9 ≤ 4 * ln2 := by unfold ln2; norm_num
    have h8 := mul_le_mul_of_nonneg_left h7 he
    linarith
  linarith

/-- `2^z` as an exponential, with its tangent bounds. -/
theorem two_rpow_bounds {z : ℝ} (hz : 0 ≤ z) :
    1 + Real.log 2 * z + (Real.log 2 * z) ^ 2 / 2 ≤ (2 : ℝ) ^ z ∧
      (2 : ℝ) ^ z - 1 ≤ (2 : ℝ) ^ z * (Real.log 2 * z) := by
  have e : (2 : ℝ) ^ z = Real.exp (Real.log 2 * z) := Real.rpow_def_of_pos (by norm_num) _
  have hy : 0 ≤ Real.log 2 * z := mul_nonneg (Real.log_nonneg (by norm_num)) hz
  rw [e]
  generalize Real.log 2 * z = y at *
  refine ⟨Real.quadratic_le_exp_of_nonneg hy, ?_⟩
  have h1 := Real.add_one_le_exp (-y)
  have h2 := mul_le_mul_of_nonneg_left h1 (Real.exp_pos y).le
  rw [← Real.exp_add, add_neg_cancel, Real.exp_zero] at h2
  linarith

/-- The interest of a rising stretch: at least the floor rate's, at most the final rate's. -/
theorem rise_area (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start) :
    (floorRate : ℝ) * t / 10 ^ 9 ≤ area (rise start t h - start) h + 9 ∧
      (area (rise start t h - start) h : ℝ) ≤
        start * (2 : ℝ) ^ ((t : ℝ) / h) * t / 10 ^ 9 * (1 + 1 / 10 ^ 17) := by
  obtain ⟨r1, r2⟩ := rise_bounds (start := start) (t := t) hh
  have r3 := rise_ge (start := start) (t := t) hh
  obtain ⟨p1, p2⟩ := two_rpow_bounds (z := (t : ℝ) / h) (by positivity)
  have hf : (floorRate : ℝ) ≤ start := by exact_mod_cast hs
  have hcast : ((rise start t h - start : ℕ) : ℝ) = rise start t h - start := Nat.cast_sub r1
  have hs0 : (0 : ℝ) ≤ start := Nat.cast_nonneg _
  have hy : 0 ≤ Real.log 2 * ((t : ℝ) / h) := mul_nonneg (Real.log_nonneg (by norm_num)) (by positivity)
  constructor
  · have h1 := area_ge (r := floorRate) (e := 2) (s := t) (change := rise start t h - start) hh hh'
      (Nat.cast_nonneg _) (by norm_num) (Nat.cast_nonneg _) (by
        rw [hcast]
        rw [floorRate_real] at hf ⊢
        generalize Real.log 2 * ((t : ℝ) / h) = y at *
        generalize (2 : ℝ) ^ ((t : ℝ) / h) = P at *
        -- `P (1 - 43/10^18) - 1` is at least `y - 86/10^18`.
        have h2 : y - 86 / 10 ^ 18 ≤ P * (1 - 43 / 10 ^ 18) - 1 := by nlinarith [sq_nonneg (y - 1)]
        rcases le_total (86 / 10 ^ 18) y with h3 | h3
        · have h4 := mul_le_mul_of_nonneg_left h2 hs0
          have h5 := mul_le_mul_of_nonneg_right hf (sub_nonneg.2 h3)
          linarith
        · have h6 : (start : ℝ) ≤ rise start t h := by exact_mod_cast r1
          linarith)
    linarith
  · have h1 := area_le' (r := start * (2 : ℝ) ^ ((t : ℝ) / h)) (e := 0) (s := t)
      (change := rise start t h - start) hh hh' (by positivity) le_rfl (Nat.cast_nonneg _) (by
        rw [hcast]
        have := mul_le_mul_of_nonneg_left p2 hs0
        linarith)
    linarith

/-- The interest of a falling stretch before the floor: the same with the starting rate. -/
theorem fall_area (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start)
    (ht : t ≤ crossing scale start floorRate h) :
    (floorRate : ℝ) * t / 10 ^ 9 ≤ area (start - fall start t h) h + 5 ∧
      (area (start - fall start t h) h : ℝ) ≤ start * t / 10 ^ 9 * (1 + 1 / 10 ^ 17) + 8 := by
  obtain ⟨r1, r2⟩ := fall_bounds (start := start) (t := t) hh
  have r3 := fall_le (start := start) (t := t) hh
  obtain ⟨p1, p2⟩ := two_rpow_bounds (z := (t : ℝ) / h) (by positivity)
  have hcast : ((start - fall start t h : ℕ) : ℝ) = start - fall start t h := Nat.cast_sub r1
  have hs0 : (0 : ℝ) ≤ start := Nat.cast_nonneg _
  have hy : 0 ≤ Real.log 2 * ((t : ℝ) / h) := mul_nonneg (Real.log_nonneg (by norm_num)) (by positivity)
  have hP : (0 : ℝ) < (2 : ℝ) ^ ((t : ℝ) / h) := by positivity
  -- The exact rate is still above the floor.
  have hlow : (floorRate : ℝ) ≤ start / (2 : ℝ) ^ ((t : ℝ) / h) := by
    have hl0 : 0 < floorRate := by unfold floorRate; norm_num
    have h1 := crossing_le scale_pos hl0 hs hh
    have hhq : (0 : ℝ) < h := by exact_mod_cast hh
    have h2 : (t : ℝ) ≤ crossing scale start floorRate h := by exact_mod_cast ht
    generalize crossing scale start floorRate h = c at *
    rw [le_div_iff₀ hP]
    refine le_trans (mul_le_mul_of_nonneg_left ?_ (Nat.cast_nonneg _)) h1
    exact Real.rpow_le_rpow_of_exponent_le (by norm_num) (div_le_div_of_nonneg_right h2 hhq.le)
  have e : (start : ℝ) = start / (2 : ℝ) ^ ((t : ℝ) / h) * (2 : ℝ) ^ ((t : ℝ) / h) := by field_simp
  constructor
  · have h1 := area_ge (r := floorRate) (e := 1) (s := t) (change := start - fall start t h) hh hh'
      (Nat.cast_nonneg _) (by norm_num) (Nat.cast_nonneg _) (by
        rw [hcast]
        have h6 : (fall start t h : ℝ) ≤ start := by exact_mod_cast r1
        rw [floorRate_real] at hlow ⊢
        generalize (start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h) = F at *
        generalize Real.log 2 * ((t : ℝ) / h) = y at *
        generalize (2 : ℝ) ^ ((t : ℝ) / h) = P at *
        rcases le_total (44 / 10 ^ 18) y with h3 | h3
        · have hF : 0 ≤ F := by linarith
          have h4 := mul_le_mul_of_nonneg_left (show 1 + y ≤ P by nlinarith [sq_nonneg y]) hF
          have h5 := mul_le_mul_of_nonneg_right hlow (sub_nonneg.2 h3)
          linarith
        · linarith)
    linarith
  · have h1 := area_le' (r := start) (e := 2) (s := t) (change := start - fall start t h) hh hh' hs0
      (by norm_num) (Nat.cast_nonneg _) (by
        rw [hcast]
        have h3 : (start : ℝ) * (1 - Real.log 2 * ((t : ℝ) / h)) ≤ start / (2 : ℝ) ^ ((t : ℝ) / h) := by
          rw [le_div_iff₀ hP]
          have h4 : (1 - Real.log 2 * ((t : ℝ) / h)) * (2 : ℝ) ^ ((t : ℝ) / h) ≤ 1 := by linarith
          have := mul_le_mul_of_nonneg_left h4 hs0
          linarith
        linarith)
    linarith

theorem flat_bounds (rate t : ℕ) :
    (rate : ℝ) * t / 10 ^ 9 ≤ flat rate t + 1 ∧ (flat rate t : ℝ) ≤ rate * t / 10 ^ 9 := by
  have h1 := Nat.div_add_mod (rate * t) (10 ^ 9)
  have h2 := Nat.mod_lt (rate * t) (show 0 < 10 ^ 9 by norm_num)
  change 10 ^ 9 * flat rate t + _ = _ at h1
  generalize rate * t % 10 ^ 9 = m at h1 h2
  have h3 : ((10 ^ 9 * flat rate t + m : ℕ) : ℝ) = ((rate * t : ℕ) : ℝ) := by exact_mod_cast h1
  have h4 : (m : ℝ) < 10 ^ 9 := by exact_mod_cast h2
  have h5 : (0 : ℝ) ≤ m := Nat.cast_nonneg _
  push_cast at h3
  constructor
  · rw [div_le_iff₀ (by norm_num)]; linarith
  · rw [le_div_iff₀ (by norm_num)]; linarith

/-- The interest of a rise that may meet its bound. -/
theorem riseUntil_area {bound cross : ℕ} (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start)
    (hb : floorRate ≤ bound) (hc : (start : ℝ) * (2 : ℝ) ^ ((cross : ℝ) / h) ≤ bound) :
    (floorRate : ℝ) * t / 10 ^ 9 ≤ (riseUntil start bound t h cross).2 + 10 ∧
      ((riseUntil start bound t h cross).2 : ℝ) ≤
        ((riseUntil start bound t h cross).1 + 1) * t / 10 ^ 9 * (1 + 1 / 10 ^ 16) := by
  have hfc : (floorRate : ℝ) ≤ bound := by exact_mod_cast hb
  unfold riseUntil
  dsimp only
  split
  · rename_i hle
    rw [min_eq_right hle]
    obtain ⟨a1, a2⟩ := rise_area (start := start) (t := cross) hh hh' hs
    obtain ⟨b1, b2⟩ := flat_bounds bound (t - cross)
    have hsub : ((t - cross : ℕ) : ℝ) = t - cross := Nat.cast_sub hle
    have hle' : (cross : ℝ) ≤ t := by exact_mod_cast hle
    have hc0 : (0 : ℝ) ≤ cross := Nat.cast_nonneg _
    have hC : (0 : ℝ) ≤ bound := Nat.cast_nonneg _
    rw [hsub] at b1 b2
    rw [Nat.cast_add]
    generalize (floorRate : ℝ) = F at *
    generalize (bound : ℝ) = C at *
    generalize (start : ℝ) * (2 : ℝ) ^ ((cross : ℝ) / h) = P at *
    constructor
    · have := mul_le_mul_of_nonneg_right hfc (sub_nonneg.2 hle')
      linarith
    · have h1 : P * cross ≤ C * cross := mul_le_mul_of_nonneg_right hc hc0
      have h2 : 0 ≤ C * (t - cross) := mul_nonneg hC (sub_nonneg.2 hle')
      have h3 : 0 ≤ C * cross := mul_nonneg hC hc0
      have h4 : (0 : ℝ) ≤ t := hc0.trans hle'
      linarith
  · rename_i hlt
    rw [not_le] at hlt
    rw [min_eq_left hlt.le]
    obtain ⟨a1, a2⟩ := rise_area (start := start) (t := t) hh hh' hs
    refine ⟨by linarith, a2.trans ?_⟩
    have h1 := rise_ge (start := start) (t := t) hh
    generalize (start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h) = P at *
    have h2 : P * (1 + 1 / 10 ^ 17) ≤ (rise start t h + 1) * (1 + 1 / 10 ^ 16) := by linarith
    have h3 := mul_le_mul_of_nonneg_right h2 (show (0 : ℝ) ≤ t / 10 ^ 9 by positivity)
    linarith

/-- And of a fall that may meet the floor. -/
theorem fallUntil_area {cross : ℕ} (hs : floorRate ≤ start)
    (hc : ∀ s, s ≤ cross → (floorRate : ℝ) * s / 10 ^ 9 ≤ area (start - fall start s h) h + 5 ∧
      (area (start - fall start s h) h : ℝ) ≤ start * s / 10 ^ 9 * (1 + 1 / 10 ^ 17) + 8) :
    (floorRate : ℝ) * t / 10 ^ 9 ≤ (fallUntil start floorRate t h cross).2 + 10 ∧
      ((fallUntil start floorRate t h cross).2 : ℝ) ≤ start * t / 10 ^ 9 * (1 + 1 / 10 ^ 16) + 8 := by
  obtain ⟨a1, a2⟩ := hc (min t cross) (min_le_right _ _)
  have hs0 : (floorRate : ℝ) ≤ start := by exact_mod_cast hs
  have hF0 : (0 : ℝ) ≤ floorRate := Nat.cast_nonneg _
  unfold fallUntil
  dsimp only
  split
  · rename_i hle
    rw [min_eq_right hle] at a1 a2 ⊢
    obtain ⟨b1, b2⟩ := flat_bounds floorRate (t - cross)
    have hsub : ((t - cross : ℕ) : ℝ) = t - cross := Nat.cast_sub hle
    have hle' : (cross : ℝ) ≤ t := by exact_mod_cast hle
    have hc0 : (0 : ℝ) ≤ cross := Nat.cast_nonneg _
    rw [hsub] at b1 b2
    rw [Nat.cast_add]
    generalize (floorRate : ℝ) = F at *
    constructor
    · linarith
    · have h1 := mul_le_mul_of_nonneg_right hs0 (sub_nonneg.2 hle')
      have h2 : (0 : ℝ) ≤ start * (t - cross) := mul_nonneg (hF0.trans hs0) (sub_nonneg.2 hle')
      have h3 : (0 : ℝ) ≤ start * cross := mul_nonneg (hF0.trans hs0) hc0
      linarith
  · rename_i hlt
    rw [not_le] at hlt
    rw [min_eq_left hlt.le] at a1 a2 ⊢
    have h3 : (0 : ℝ) ≤ start * t := by positivity
    constructor <;> linarith

/-- Interest over any step, in units of `10^-9` per year and millisecond: at least the floor
rate's, at most that of the higher of the two end rates. -/
theorem accrue_area (hc : c.Valid) (ht : 0 < t) :
    (floorRate : ℝ) * t / 10 ^ 9 ≤ (accrue c previous signal utilization t).2 + 10 ∧
      ((accrue c previous signal utilization t).2 : ℝ) ≤
        (max (clampRate previous : ℝ) (accrue c previous signal utilization t).1 + 1) * t / 10 ^ 9 *
          (1 + 1 / 10 ^ 16) + 8 := by
  have hb := clampRate_bounds (previous := previous)
  have hh := hc.halfLife_pos
  have hh' := hc.2.2.2.2.2
  have hf : (floorRate : ℝ) ≤ clampRate previous := by exact_mod_cast hb.1
  have ht0 : (0 : ℝ) ≤ t := Nat.cast_nonneg _
  -- Weakens a bound by one of the two rates to the larger.
  have weaken : ∀ {a m b : ℝ}, b ≤ m → a ≤ (b + 1) * t / 10 ^ 9 * (1 + 1 / 10 ^ 16) + 8 →
      a ≤ (m + 1) * t / 10 ^ 9 * (1 + 1 / 10 ^ 16) + 8 := by
    intro a m b hbm hab
    have := mul_le_mul_of_nonneg_right hbm ht0
    linarith
  unfold accrue
  rw [ite_eq_right ht.ne']
  dsimp only
  change _ ∧ _
  rw [show min (max previous floorRate) ceilingRate = clampRate previous from rfl]
  cases c.move signal utilization <;> dsimp only
  · split
    · obtain ⟨a1, a2⟩ := rise_area (start := clampRate previous) (t := t) hh hh' hb.1
      refine ⟨by linarith, ?_⟩
      refine weaken (le_max_right _ _) (a2.trans ?_)
      have h1 := rise_ge (start := clampRate previous) (t := t) hh
      generalize (clampRate previous : ℝ) * (2 : ℝ) ^ ((t : ℝ) / c.halfLife) = P at *
      have h2 : P * (1 + 1 / 10 ^ 17) ≤ (rise (clampRate previous) t c.halfLife + 1) * (1 + 1 / 10 ^ 16) := by
        linarith
      have h3 := mul_le_mul_of_nonneg_right h2 (show (0 : ℝ) ≤ t / 10 ^ 9 by positivity)
      linarith
    · have h0 : 0 < clampRate previous := lt_of_lt_of_le (by unfold floorRate; norm_num) hb.1
      obtain ⟨a1, a2⟩ := riseUntil_area (t := t) hh hh' hb.1 floor_le_ceiling
        (crossing_le scale_pos h0 hb.2 hh)
      exact ⟨a1, weaken (le_max_right _ _) (by linarith)⟩
  · obtain ⟨a1, a2⟩ := flat_bounds (clampRate previous) t
    have h1 := mul_le_mul_of_nonneg_right hf ht0
    have h2 : (0 : ℝ) ≤ clampRate previous * t := by positivity
    exact ⟨by linarith, weaken (le_max_left _ _) (by linarith)⟩
  · obtain ⟨a1, a2⟩ := fallUntil_area (t := t) hb.1 (fun s hs => fall_area hh hh' hb.1 hs)
    have h2 : (0 : ℝ) ≤ clampRate previous * t := by positivity
    exact ⟨a1, weaken (le_max_left _ _) (by linarith)⟩

end Rate

end Dusk
