import Dusk.Accounting.Accrual

/-!
# Many accruals against one

Anyone can make the program accrue in every slot, so the rate after a stretch of time must not
depend on how often that happened. `flow` is the exact path of the rate under a fixed move, and
`path_near` bounds the rate after any number of accruals against it: `2` parts in `10 ^ 16` per
accrual, plus once at most `4` parts in `10 ^ 8` when the path meets the floor or the ceiling,
which the program engages up to two milliseconds early (`crossing_ge`). `path_year` puts a number
on it: `8` parts in `10 ^ 8` after accruing in every slot of a year.

The reading of risk is fixed here. When it changes between two accruals the rate rightly depends
on when each was made.
-/

namespace Dusk

namespace Rate

variable {t h start : ℕ}

/-! ## The crossing from below -/

/-- The bits are at most one unit short of the logarithm, apart from two parts in `S` for each of
the `2 ^ k` factors. -/
theorem bits_upper {S : ℕ} (hS : 2 < S) : ∀ (k r m g : ℕ), S ≤ r → r < 2 * S →
    bits S k r (m * 2 ^ k) = m * 2 ^ k + g →
    ((r : ℝ) / S) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1) < 2 ^ (g + 1) := by
  have hS0 : (0 : ℝ) < S := by exact_mod_cast (show 0 < S by omega)
  have hS2 : (2 : ℝ) < S := by exact_mod_cast hS
  have hη0 : (0 : ℝ) ≤ 1 - 2 / S := by
    rw [sub_nonneg, div_le_one hS0]; exact hS2.le
  intro k
  induction k with
  | zero =>
    intro r m g h1 h2 hg
    have hg0 : g = 0 := by
      unfold bits at hg; omega
    subst hg0
    simp only [pow_zero, pow_one, Nat.sub_self, mul_one, zero_add]
    rw [div_lt_iff₀ hS0]; exact_mod_cast h2
  | succ k ih =>
    intro r m g h1 h2 hg
    have hsq : S ≤ r * r / S := by
      rw [Nat.le_div_iff_mul_le (by omega)]; exact Nat.mul_le_mul h1 h1
    have hsq2 : r * r / S < 4 * S := by
      rw [Nat.div_lt_iff_lt_mul (by omega)]; nlinarith
    -- One squaring loses at most one part in `S`.
    have hr1 : (1 : ℝ) ≤ (r : ℝ) / S := by rw [le_div_iff₀ hS0, one_mul]; exact_mod_cast h1
    have hq : ((r : ℝ) / S) ^ 2 * (1 - 1 / S) ≤ ((r * r / S : ℕ) : ℝ) / S := by
      have h3 : ((r * r : ℕ) : ℝ) < ((r * r / S * S + S : ℕ) : ℝ) := by
        exact_mod_cast Nat.lt_div_mul_add (a := r * r) (show 0 < S by omega)
      push_cast at h3
      have h4 : ((r : ℝ) / S) ^ 2 - 1 / S ≤ ((r * r / S : ℕ) : ℝ) / S := by
        rw [div_pow, le_div_iff₀ hS0, sub_mul, one_div, inv_mul_cancel₀ hS0.ne',
          show (r : ℝ) ^ 2 / S ^ 2 * S = r * r / S by field_simp]
        rw [sub_le_iff_le_add, div_le_iff₀ hS0]
        linarith
      have h5 : (1 : ℝ) / S ≤ ((r : ℝ) / S) ^ 2 * (1 / S) := by
        have : (1 : ℝ) ≤ ((r : ℝ) / S) ^ 2 := one_le_pow₀ hr1
        exact le_mul_of_one_le_left (by positivity) this
      linarith
    have hsplit : 2 ^ (k + 1) - 1 = 2 ^ k + (2 ^ k - 1) := by
      have := Nat.one_le_two_pow (n := k)
      rw [pow_succ]; omega
    have hpow : ((r : ℝ) / S) ^ 2 ^ (k + 1) * (1 - 2 / S) ^ (2 ^ (k + 1) - 1) =
        (((r : ℝ) / S) ^ 2 * (1 - 2 / S)) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1) := by
      rw [hsplit, pow_add (1 - 2 / (S : ℝ)), mul_pow, ← pow_mul, pow_succ 2 k, mul_comm (2 ^ k) 2]
      ring
    rw [hpow]
    unfold bits at hg
    generalize r * r / S = q at *
    have hy0 : (0 : ℝ) ≤ ((r : ℝ) / S) ^ 2 := by positivity
    split at hg
    · rename_i hge
      have hor : m * 2 ^ (k + 1) ||| 2 ^ k = (2 * m + 1) * 2 ^ k := by
        rw [mul_comm m, ← Nat.two_pow_add_eq_or_of_lt (Nat.pow_lt_pow_right (by norm_num) (Nat.lt_succ_self k)),
          pow_succ]
        ring
      rw [hor] at hg
      obtain ⟨g', g1, -, -⟩ := bits_spec (S := S) (by omega) k (q / 2) (2 * m + 1) (by omega) (by omega)
      have hgg : g = 2 ^ k + g' := by
        rw [g1, pow_succ] at hg
        have : (2 * m + 1) * 2 ^ k = m * (2 ^ k * 2) + 2 ^ k := by ring
        omega
      have hi := ih (q / 2) (2 * m + 1) g' (by omega) (by omega) g1
      -- Halving loses at most half a part in `S` more.
      have hhalf : ((r : ℝ) / S) ^ 2 * (1 - 2 / S) ≤ 2 * (((q / 2 : ℕ) : ℝ) / S) := by
        have h6 : (q : ℝ) ≤ 2 * ((q / 2 : ℕ) : ℝ) + 1 := by
          exact_mod_cast (show q ≤ 2 * (q / 2) + 1 by omega)
        have h7 : (q : ℝ) / S - 1 / S ≤ 2 * (((q / 2 : ℕ) : ℝ) / S) := by
          rw [← sub_div, ← mul_div_assoc]
          exact div_le_div_of_nonneg_right (by linarith) hS0.le
        have h8 : (1 : ℝ) / S ≤ ((r : ℝ) / S) ^ 2 * (1 / S) :=
          le_mul_of_one_le_left (by positivity) (one_le_pow₀ hr1)
        have e : ((r : ℝ) / S) ^ 2 * (1 - 2 / S) =
            ((r : ℝ) / S) ^ 2 * (1 - 1 / S) - ((r : ℝ) / S) ^ 2 * (1 / S) := by ring
        rw [e]; linarith
      calc (((r : ℝ) / S) ^ 2 * (1 - 2 / S)) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1)
          ≤ (2 * (((q / 2 : ℕ) : ℝ) / S)) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1) := by gcongr
        _ = 2 ^ 2 ^ k * ((((q / 2 : ℕ) : ℝ) / S) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1)) := by
            rw [mul_pow]; ring
        _ < 2 ^ 2 ^ k * 2 ^ (g' + 1) := by gcongr
        _ = 2 ^ (g + 1) := by rw [hgg, ← pow_add]; congr 1
    · rename_i hlt
      have hm : m * 2 ^ (k + 1) = 2 * m * 2 ^ k := by rw [pow_succ]; ring
      rw [hm] at hg
      have hi := ih q (2 * m) g hsq (by omega) hg
      have hle : ((r : ℝ) / S) ^ 2 * (1 - 2 / S) ≤ (q : ℝ) / S := by
        refine le_trans (mul_le_mul_of_nonneg_left ?_ hy0) hq
        have : (1 : ℝ) / S ≤ 2 / S := div_le_div_of_nonneg_right (by norm_num) hS0.le
        linarith
      calc (((r : ℝ) / S) ^ 2 * (1 - 2 / S)) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1)
          ≤ ((q : ℝ) / S) ^ 2 ^ k * (1 - 2 / S) ^ (2 ^ k - 1) := by gcongr
        _ < 2 ^ (g + 1) := hi

/-- The time from `k` bits is at most one unit of time and one unit of the last bit short. -/
theorem time_upper {S k w high low : ℕ} (hS : 2 < S) (hl : 0 < low) (w1 : low * 2 ^ w ≤ high)
    (w2 : high < 2 * (low * 2 ^ w)) (hh : 0 < h) :
    (high : ℝ) * (1 - 2 / S) <
      low * (2 : ℝ) ^ (((((w * 2 ^ k + bits S k (high * S / (low * 2 ^ w)) 0) * h / 2 ^ k : ℕ) : ℝ) + 1) / h +
        1 / ((2 ^ k : ℕ) : ℝ)) * (1 + 1 / S) := by
  have hSn : 0 < S := by omega
  have hS0 : (0 : ℝ) < S := by exact_mod_cast hSn
  have hη0 : (0 : ℝ) < 1 - 2 / S := by
    rw [sub_pos, div_lt_one hS0]; exact_mod_cast hS
  have hη1 : 1 - 2 / (S : ℝ) ≤ 1 := by
    have : (0 : ℝ) ≤ 2 / S := by positivity
    linarith
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  have hlw : 0 < low * 2 ^ w := by positivity
  have hlw' : (0 : ℝ) < ((low * 2 ^ w : ℕ) : ℝ) := by exact_mod_cast hlw
  have r1 : S ≤ high * S / (low * 2 ^ w) := by
    rw [Nat.le_div_iff_mul_le hlw, mul_comm]; exact Nat.mul_le_mul_right _ w1
  have r2 : high * S / (low * 2 ^ w) < 2 * S := by
    rw [Nat.div_lt_iff_lt_mul hlw]
    calc high * S < 2 * (low * 2 ^ w) * S := Nat.mul_lt_mul_of_pos_right w2 hSn
      _ = _ := by ring
  obtain ⟨g, g1, -, -⟩ := bits_spec hSn k _ 0 r1 r2
  have hup := bits_upper hS k _ 0 g r1 r2 g1
  rw [Nat.zero_mul, Nat.zero_add] at g1
  rw [g1]
  -- The ratio of the bounds, a little above its stored value.
  have hrho : (high : ℝ) ≤ ((low * 2 ^ w : ℕ) : ℝ) *
      (((high * S / (low * 2 ^ w) : ℕ) : ℝ) / S * (1 + 1 / S)) := by
    have h1 : ((high * S : ℕ) : ℝ) < ((high * S / (low * 2 ^ w) * (low * 2 ^ w) + low * 2 ^ w : ℕ) : ℝ) := by
      exact_mod_cast Nat.lt_div_mul_add (a := high * S) hlw
    have h2 : (1 : ℝ) ≤ ((high * S / (low * 2 ^ w) : ℕ) : ℝ) / S := by
      rw [le_div_iff₀ hS0, one_mul]; exact_mod_cast r1
    generalize high * S / (low * 2 ^ w) = r at *
    generalize low * 2 ^ w = l at *
    push_cast at h1
    have h3 : (high : ℝ) < l * ((r : ℝ) / S + 1 / S) := by
      rw [← add_div, ← mul_div_assoc, lt_div_iff₀ hS0]; linarith
    refine h3.le.trans (mul_le_mul_of_nonneg_left ?_ hlw'.le)
    have h4 : (1 : ℝ) / S ≤ (r : ℝ) / S * (1 / S) := le_mul_of_one_le_left (by positivity) h2
    linarith
  -- Take the root.
  have hroot : ((high * S / (low * 2 ^ w) : ℕ) : ℝ) / S * (1 - 2 / S) <
      (2 : ℝ) ^ (((g : ℝ) + 1) / ((2 ^ k : ℕ) : ℝ)) := by
    generalize high * S / (low * 2 ^ w) = r at *
    have hN : (0 : ℝ) < ((2 ^ k : ℕ) : ℝ) := by positivity
    have hy0 : (0 : ℝ) ≤ (r : ℝ) / S := by positivity
    refine lt_of_pow_lt_pow_left₀ (2 ^ k) (by positivity) ?_
    have e : ((2 : ℝ) ^ (((g : ℝ) + 1) / ((2 ^ k : ℕ) : ℝ))) ^ 2 ^ k = 2 ^ (g + 1) := by
      rw [← Real.rpow_natCast ((2 : ℝ) ^ _), ← Real.rpow_mul (by norm_num), div_mul_cancel₀ _ hN.ne',
        ← Real.rpow_natCast]
      push_cast; rfl
    rw [e, mul_pow]
    refine lt_of_le_of_lt (mul_le_mul_of_nonneg_left ?_ (by positivity)) hup
    exact pow_le_pow_of_le_one hη0.le hη1 (Nat.sub_le _ _)
  have ht : (w : ℝ) + (g : ℝ) / ((2 ^ k : ℕ) : ℝ) ≤ ((((w * 2 ^ k + g) * h / 2 ^ k : ℕ) : ℝ) + 1) / h := by
    have hN : (0 : ℝ) < ((2 ^ k : ℕ) : ℝ) := by positivity
    have h1 : (((w * 2 ^ k + g) * h : ℕ) : ℝ) < (((w * 2 ^ k + g) * h / 2 ^ k * 2 ^ k + 2 ^ k : ℕ) : ℝ) := by
      exact_mod_cast Nat.lt_div_mul_add (a := (w * 2 ^ k + g) * h) (show 0 < 2 ^ k by positivity)
    rw [Nat.cast_add, Nat.cast_mul (_ / _), Nat.cast_mul (w * 2 ^ k + g), Nat.cast_add (w * 2 ^ k),
      Nat.cast_mul w] at h1
    generalize ((2 ^ k : ℕ) : ℝ) = N at *
    generalize (((w * 2 ^ k + g) * h / 2 ^ k : ℕ) : ℝ) = q at *
    rw [show (w : ℝ) + g / N = (w * N + g) / N by field_simp, div_le_div_iff₀ hN hh']
    linarith
  have e2 : (low : ℝ) * (2 : ℝ) ^ (((((w * 2 ^ k + g) * h / 2 ^ k : ℕ) : ℝ) + 1) / h + 1 / ((2 ^ k : ℕ) : ℝ)) ≥
      ((low * 2 ^ w : ℕ) : ℝ) * (2 : ℝ) ^ (((g : ℝ) + 1) / ((2 ^ k : ℕ) : ℝ)) := by
    have e3 : ((low * 2 ^ w : ℕ) : ℝ) = low * (2 : ℝ) ^ (w : ℝ) := by
      rw [Nat.cast_mul, Nat.cast_pow, Nat.cast_ofNat, Real.rpow_natCast]
    rw [e3, mul_assoc, ← Real.rpow_add (by norm_num)]
    refine mul_le_mul_of_nonneg_left ?_ (Nat.cast_nonneg _)
    refine Real.rpow_le_rpow_of_exponent_le (by norm_num) ?_
    rw [add_div, ← add_assoc]
    linarith
  have hp : (0 : ℝ) < 1 + 1 / S := by positivity
  calc (high : ℝ) * (1 - 2 / S)
      ≤ ((low * 2 ^ w : ℕ) : ℝ) * (((high * S / (low * 2 ^ w) : ℕ) : ℝ) / S * (1 + 1 / S)) * (1 - 2 / S) :=
        mul_le_mul_of_nonneg_right hrho hη0.le
    _ = ((low * 2 ^ w : ℕ) : ℝ) * (((high * S / (low * 2 ^ w) : ℕ) : ℝ) / S * (1 - 2 / S)) * (1 + 1 / S) := by ring
    _ < ((low * 2 ^ w : ℕ) : ℝ) * (2 : ℝ) ^ (((g : ℝ) + 1) / ((2 ^ k : ℕ) : ℝ)) * (1 + 1 / S) := by gcongr
    _ ≤ _ := mul_le_mul_of_nonneg_right e2 hp.le

/-- **The crossing time is at most two milliseconds early**: at two more the exact exponential has
passed the bound. -/
theorem crossing_ge {high low : ℕ} (hl : 0 < low) (hle : low ≤ high) (hh : 0 < h) (hh' : h ≤ 2592000000) :
    (high : ℝ) < low * (2 : ℝ) ^ (((crossing scale high low h : ℝ) + 2) / h) := by
  obtain ⟨w1, w2⟩ := wholePart_spec hl hle
  have hhq : (0 : ℝ) < h := by exact_mod_cast hh
  have h1 : (high : ℝ) * (1 - 2 / scale) < low * (2 : ℝ) ^ (((crossing scale high low h : ℝ) + 1) / h +
      1 / ((2 ^ 32 : ℕ) : ℝ)) * (1 + 1 / scale) :=
    time_upper (k := 32) (by unfold scale; norm_num) hl w1 w2 hh
  generalize (crossing scale high low h : ℝ) = c at *
  -- One millisecond of the longest half-life is worth more than the last bit.
  have h2 : (15 : ℝ) / 10 ^ 11 ≤ 1 / h - 1 / ((2 ^ 32 : ℕ) : ℝ) := by
    have h3 : (1 : ℝ) / 2592000000 ≤ 1 / h :=
      one_div_le_one_div_of_le hhq (by exact_mod_cast hh')
    have h4 : (15 : ℝ) / 10 ^ 11 ≤ 1 / 2592000000 - 1 / ((2 ^ 32 : ℕ) : ℝ) := by norm_num
    linarith
  have h5 : (1 : ℝ) + 1 / 10 ^ 10 ≤ (2 : ℝ) ^ (1 / (h : ℝ) - 1 / ((2 ^ 32 : ℕ) : ℝ)) := by
    have h6 := Real.log_two_gt_d9
    rw [Real.rpow_def_of_pos (by norm_num)]
    refine le_trans ?_ (Real.add_one_le_exp _)
    have h7 : (0.69 : ℝ) * (15 / 10 ^ 11) ≤ Real.log 2 * (1 / h - 1 / ((2 ^ 32 : ℕ) : ℝ)) :=
      mul_le_mul (by linarith) h2 (by norm_num) (by linarith)
    norm_num at h7 ⊢
    linarith
  have e : (2 : ℝ) ^ ((c + 2) / h) = (2 : ℝ) ^ ((c + 1) / h + 1 / ((2 ^ 32 : ℕ) : ℝ)) *
      (2 : ℝ) ^ (1 / (h : ℝ) - 1 / ((2 ^ 32 : ℕ) : ℝ)) := by
    rw [← Real.rpow_add (by norm_num)]; congr 1; ring
  rw [e, ← mul_assoc]
  have hA : (0 : ℝ) < low * (2 : ℝ) ^ ((c + 1) / h + 1 / ((2 ^ 32 : ℕ) : ℝ)) := by
    have : (0 : ℝ) < low := by exact_mod_cast hl
    positivity
  generalize (low : ℝ) * (2 : ℝ) ^ ((c + 1) / h + 1 / ((2 ^ 32 : ℕ) : ℝ)) = A at *
  have h8 := mul_le_mul_of_nonneg_left h5 hA.le
  refine lt_of_lt_of_le ?_ h8
  rw [scale_real] at h1
  have h9 : A * (1 + 1 / 10 ^ 18) ≤ A * (1 + 1 / 10 ^ 10) * (1 - 2 / 10 ^ 18) := by
    rw [mul_assoc]; exact mul_le_mul_of_nonneg_left (by norm_num) hA.le
  have h10 : (high : ℝ) * (1 - 2 / 10 ^ 18) < A * (1 + 1 / 10 ^ 10) * (1 - 2 / 10 ^ 18) := h1.trans_le h9
  exact lt_of_mul_lt_mul_right h10 (by norm_num)

/-! ## The exact path -/

variable {c : Bands} {utilization : ℕ} {signal : Option ℕ}

/-- The exact rate `T` milliseconds after `x` under one move: an exponential that stops at the
ceiling or at the floor. -/
noncomputable def flow (h : ℕ) : Move → ℝ → ℝ → ℝ
  | .up, x, T => min (x * (2 : ℝ) ^ (T / h)) ceilingRate
  | .hold, x, _ => x
  | .down, x, T => max (x / (2 : ℝ) ^ (T / h)) floorRate

/-- The exact path doesn't depend on where it is interrupted. -/
theorem flow_flow (m : Move) (x : ℝ) {T U : ℝ} (hU : 0 ≤ U) :
    flow h m (flow h m x T) U = flow h m x (T + U) := by
  have h1 : (1 : ℝ) ≤ (2 : ℝ) ^ (U / h) := Real.one_le_rpow (by norm_num) (by positivity)
  have e : (2 : ℝ) ^ ((T + U) / h) = (2 : ℝ) ^ (T / h) * (2 : ℝ) ^ (U / h) := by
    rw [add_div, Real.rpow_add (by norm_num)]
  have hT : (0 : ℝ) < (2 : ℝ) ^ (T / h) := by positivity
  cases m
  · simp only [flow]
    rw [e]
    have hC : (0 : ℝ) ≤ ceilingRate := Nat.cast_nonneg _
    generalize (2 : ℝ) ^ (U / h) = u at *
    generalize (2 : ℝ) ^ (T / h) = v at *
    generalize (ceilingRate : ℝ) = C at *
    rw [min_mul_of_nonneg _ _ (by linarith), min_assoc, min_eq_right (le_mul_of_one_le_right hC h1), mul_assoc]
  · rfl
  · simp only [flow]
    rw [e]
    have hC : (0 : ℝ) ≤ floorRate := Nat.cast_nonneg _
    generalize (2 : ℝ) ^ (U / h) = u at *
    generalize (2 : ℝ) ^ (T / h) = v at *
    generalize (floorRate : ℝ) = C at *
    have hu : 0 < u := by linarith
    rw [← max_div_div_right hu.le, max_assoc, max_eq_right (div_le_self hC h1), div_div]

/-- Two milliseconds are worth less than four parts in `10 ^ 8`. -/
theorem two_ms (hh : 43200000 ≤ h) : (2 : ℝ) ^ ((2 : ℝ) / h) ≤ 1 + 4 / 10 ^ 8 := by
  have hhq : (43200000 : ℝ) ≤ h := by exact_mod_cast hh
  have h1 := Real.log_two_lt_d9
  have h0 : 0 ≤ Real.log 2 := Real.log_nonneg (by norm_num)
  rw [Real.rpow_def_of_pos (by norm_num)]
  have h2 : Real.log 2 * (2 / h) ≤ 7 / 10 * (2 / 43200000) :=
    mul_le_mul (by linarith) (div_le_div_of_nonneg_left (by norm_num) (by norm_num) hhq) (by positivity)
      (by norm_num)
  refine (Real.exp_le_exp.2 h2).trans ?_
  refine (Real.exp_bound_div_one_sub_of_interval (by norm_num) (by norm_num)).trans ?_
  norm_num

/-- A rise that stays under its bound, against the exact path. -/
theorem rise_near {bound : ℕ} (hh : 0 < h) (hs : (10 : ℝ) ^ 16 ≤ start) (hle : rise start t h ≤ bound) :
    min ((start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h)) bound * (1 - 2 / 10 ^ 16) ≤ rise start t h ∧
      (rise start t h : ℝ) ≤ min ((start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h)) bound := by
  have h3 := rise_ge (start := start) (t := t) hh
  have h4 := (rise_bounds (start := start) (t := t) hh).2
  have h5 : (start : ℝ) ≤ start * (2 : ℝ) ^ ((t : ℝ) / h) :=
    le_mul_of_one_le_right (Nat.cast_nonneg _) (Real.one_le_rpow (by norm_num) (by positivity))
  generalize (start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h) = A at *
  refine ⟨?_, le_min h4 (by exact_mod_cast hle)⟩
  refine (mul_le_mul_of_nonneg_right (min_le_left _ _) (by norm_num)).trans ?_
  linarith

/-- One rising stretch, with a crossing at most two milliseconds early. -/
theorem riseUntil_near {bound cross : ℕ} (hh : 43200000 ≤ h) (hs : (10 : ℝ) ^ 16 ≤ start)
    (hc : ∀ s, s ≤ cross → rise start s h ≤ bound)
    (hge : (bound : ℝ) < start * (2 : ℝ) ^ (((cross : ℝ) + 2) / h)) :
    min ((start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h)) bound * (1 - 2 / 10 ^ 16) ≤ (riseUntil start bound t h cross).1 ∧
      (((riseUntil start bound t h cross).1 : ℝ) ≤ min ((start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h)) bound ∨
        (riseUntil start bound t h cross).1 = bound ∧
          (bound : ℝ) ≤ min ((start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h)) bound * (1 + 4 / 10 ^ 8)) := by
  have hC : (0 : ℝ) ≤ bound := Nat.cast_nonneg _
  have hh0 : 0 < h := lt_of_lt_of_le (by norm_num) hh
  unfold riseUntil
  dsimp only
  split
  · rename_i hx
    have h4 : (bound : ℝ) ≤ start * (2 : ℝ) ^ ((t : ℝ) / h) * (1 + 4 / 10 ^ 8) := by
      refine hge.le.trans ?_
      rw [mul_assoc]
      refine mul_le_mul_of_nonneg_left ?_ (Nat.cast_nonneg _)
      calc (2 : ℝ) ^ (((cross : ℝ) + 2) / h) ≤ (2 : ℝ) ^ ((t : ℝ) / h + 2 / h) := by
            refine Real.rpow_le_rpow_of_exponent_le (by norm_num) ?_
            rw [← add_div]
            have : (cross : ℝ) ≤ t := by exact_mod_cast hx
            gcongr
        _ = (2 : ℝ) ^ ((t : ℝ) / h) * (2 : ℝ) ^ ((2 : ℝ) / h) := Real.rpow_add (by norm_num) _ _
        _ ≤ _ := mul_le_mul_of_nonneg_left (two_ms hh) (by positivity)
    generalize (start : ℝ) * (2 : ℝ) ^ ((t : ℝ) / h) = A at *
    refine ⟨?_, Or.inr ⟨rfl, ?_⟩⟩
    · refine (mul_le_mul_of_nonneg_right (min_le_right _ _) (by norm_num)).trans ?_
      exact mul_le_of_le_one_right hC (by norm_num)
    · rw [min_mul_of_nonneg _ _ (by norm_num)]
      exact le_min h4 (le_mul_of_one_le_right hC (by norm_num))
  · rename_i hx
    have hmin : min t cross = t := min_eq_left (not_le.1 hx).le
    rw [hmin]
    have h3 := rise_near hh0 hs (hc t (not_le.1 hx).le)
    exact ⟨h3.1, Or.inl h3.2⟩

/-- One falling stretch, with a crossing at most two milliseconds early. -/
theorem fallUntil_near {bound cross : ℕ} (hh : 43200000 ≤ h) (hb : (10 : ℝ) ^ 16 ≤ bound)
    (hc : ∀ s, s < cross → bound ≤ fall start s h)
    (hle : (bound : ℝ) * (2 : ℝ) ^ ((cross : ℝ) / h) ≤ start)
    (hge : (start : ℝ) < bound * (2 : ℝ) ^ (((cross : ℝ) + 2) / h)) :
    (max ((start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h)) bound * (1 - 2 / 10 ^ 16) ≤ (fallUntil start bound t h cross).1 ∨
        (fallUntil start bound t h cross).1 = bound ∧
          max ((start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h)) bound ≤ bound * (1 + 4 / 10 ^ 8)) ∧
      ((fallUntil start bound t h cross).1 : ℝ) ≤
        max ((start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h)) bound * (1 + 1 / 10 ^ 16) := by
  have hC : (0 : ℝ) ≤ bound := Nat.cast_nonneg _
  have hh0 : 0 < h := lt_of_lt_of_le (by norm_num) hh
  have hhq : (0 : ℝ) < h := by exact_mod_cast hh0
  have hP : (0 : ℝ) < (2 : ℝ) ^ ((t : ℝ) / h) := by positivity
  unfold fallUntil
  dsimp only
  split
  · rename_i hx
    have h4 : (start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h) ≤ bound * (1 + 4 / 10 ^ 8) := by
      rw [div_le_iff₀ hP]
      refine hge.le.trans ?_
      rw [mul_assoc]
      refine mul_le_mul_of_nonneg_left ?_ hC
      calc (2 : ℝ) ^ (((cross : ℝ) + 2) / h) ≤ (2 : ℝ) ^ ((2 : ℝ) / h + (t : ℝ) / h) := by
            refine Real.rpow_le_rpow_of_exponent_le (by norm_num) ?_
            rw [← add_div]
            have : (cross : ℝ) ≤ t := by exact_mod_cast hx
            exact div_le_div_of_nonneg_right (by linarith) hhq.le
        _ = (2 : ℝ) ^ ((2 : ℝ) / h) * (2 : ℝ) ^ ((t : ℝ) / h) := Real.rpow_add (by norm_num) _ _
        _ ≤ _ := mul_le_mul_of_nonneg_right (two_ms hh) hP.le
    refine ⟨Or.inr ⟨rfl, max_le h4 (le_mul_of_one_le_right hC (by norm_num))⟩, ?_⟩
    exact (le_max_right _ _).trans (le_mul_of_one_le_right (hC.trans (le_max_right _ _)) (by norm_num))
  · rename_i hx
    have hmin : min t cross = t := min_eq_left (not_le.1 hx).le
    rw [hmin]
    have h3 := fall_le (start := start) (t := t) hh0
    have h4 := (fall_bounds (start := start) (t := t) hh0).2
    have h5 : (bound : ℝ) ≤ fall start t h := by exact_mod_cast hc t (not_le.1 hx)
    have h6 : (10 : ℝ) ^ 16 ≤ start / (2 : ℝ) ^ ((t : ℝ) / h) := by
      rw [le_div_iff₀ hP]
      refine le_trans (mul_le_mul hb ?_ hP.le hC) hle
      refine Real.rpow_le_rpow_of_exponent_le (by norm_num) ?_
      have : (t : ℝ) ≤ cross := by exact_mod_cast (not_le.1 hx).le
      gcongr
    generalize (start : ℝ) / (2 : ℝ) ^ ((t : ℝ) / h) = A at *
    refine ⟨Or.inl ?_, ?_⟩
    · rw [max_mul_of_nonneg _ _ (by norm_num)]
      refine max_le (by linarith) (le_trans ?_ h5)
      exact mul_le_of_le_one_right hC (by norm_num)
    · refine h3.trans ?_
      have h7 : A ≤ max A bound := le_max_left _ _
      have h8 : 0 ≤ A := by linarith [show (0 : ℝ) ≤ 10 ^ 16 by norm_num]
      calc A * (1 + 44 / 10 ^ 18) ≤ A * (1 + 1 / 10 ^ 16) := mul_le_mul_of_nonneg_left (by norm_num) h8
        _ ≤ _ := mul_le_mul_of_nonneg_right h7 (by norm_num)

variable {previous : ℕ}

theorem clampRate_big : (10 : ℝ) ^ 16 ≤ clampRate previous := by
  rw [← floorRate_real]; exact_mod_cast clampRate_bounds.1

/-- The two ways a rising accrual can end. -/
theorem accrue_up_cases (hm : c.move signal utilization = .up) (ht : 0 < t) :
    (rise (clampRate previous) t c.halfLife ≤ ceilingRate ∧
        (accrue c previous signal utilization t).1 = rise (clampRate previous) t c.halfLife) ∨
      (accrue c previous signal utilization t).1 = (riseUntil (clampRate previous) ceilingRate t c.halfLife
        (crossing scale ceilingRate (clampRate previous) c.halfLife)).1 := by
  unfold accrue
  rw [ite_eq_right ht.ne', hm]
  change (_ ∧ (if t / c.halfLife < 128 ∧ rise (clampRate previous) t c.halfLife ≤ ceilingRate then _
      else _ : ℕ × ℕ).1 = _) ∨
    (if t / c.halfLife < 128 ∧ rise (clampRate previous) t c.halfLife ≤ ceilingRate then _ else _ : ℕ × ℕ).1 = _
  by_cases h : t / c.halfLife < 128 ∧ rise (clampRate previous) t c.halfLife ≤ ceilingRate
  · rw [ite_eq_left h]
    exact Or.inl ⟨h.2, rfl⟩
  · rw [ite_eq_right h]
    exact Or.inr rfl

/-- Choosing the alternative first keeps the kernel from evaluating the crossing time. -/
theorem match_down {α : Type} (m : Move) (A B C : α) :
    m = .down → (match m with | .hold => A | .up => B | .down => C) = C := by rintro rfl; rfl

theorem match_hold {α : Type} (m : Move) (A B C : α) :
    m = .hold → (match m with | .hold => A | .up => B | .down => C) = A := by rintro rfl; rfl

theorem accrue_down_eq (hm : c.move signal utilization = .down) (ht : 0 < t) :
    (accrue c previous signal utilization t).1 = (fallUntil (clampRate previous) floorRate t c.halfLife
      (crossing scale (clampRate previous) floorRate c.halfLife)).1 := by
  unfold accrue
  rw [ite_eq_right ht.ne']
  exact congrArg Prod.fst (match_down _ _ _ _ hm)

theorem accrue_hold_eq (hm : c.move signal utilization = .hold) (ht : 0 < t) :
    (accrue c previous signal utilization t).1 = clampRate previous := by
  unfold accrue
  rw [ite_eq_right ht.ne']
  exact congrArg Prod.fst (match_hold _ _ _ _ hm)

/-- One rising accrual against the exact path. -/
theorem accrue_up (hc : c.Valid) (hm : c.move signal utilization = .up) (ht : 0 < t) :
    flow c.halfLife .up (clampRate previous) t * (1 - 2 / 10 ^ 16) ≤ (accrue c previous signal utilization t).1 ∧
      (((accrue c previous signal utilization t).1 : ℝ) ≤ flow c.halfLife .up (clampRate previous) t ∨
        (accrue c previous signal utilization t).1 = ceilingRate ∧
          (ceilingRate : ℝ) ≤ flow c.halfLife .up (clampRate previous) t * (1 + 4 / 10 ^ 8)) := by
  have hb := clampRate_bounds (previous := previous)
  have hh := hc.halfLife_pos
  have h0 : 0 < clampRate previous := lt_of_lt_of_le (by unfold floorRate; norm_num) hb.1
  have hs := clampRate_big (previous := previous)
  rcases accrue_up_cases (previous := previous) hm ht with ⟨h3, h4⟩ | h4
  · rw [h4]
    exact ⟨(rise_near hh hs h3).1, Or.inl (rise_near hh hs h3).2⟩
  · rw [h4]
    exact riseUntil_near hc.2.2.2.2.1 hs (fun s hs => rise_le_ceiling h0 hb.2 hh hs)
      (crossing_ge h0 hb.2 hh hc.2.2.2.2.2)

/-- One falling accrual against the exact path. -/
theorem accrue_down (hc : c.Valid) (hm : c.move signal utilization = .down) (ht : 0 < t) :
    (flow c.halfLife .down (clampRate previous) t * (1 - 2 / 10 ^ 16) ≤ (accrue c previous signal utilization t).1 ∨
        (accrue c previous signal utilization t).1 = floorRate ∧
          flow c.halfLife .down (clampRate previous) t ≤ floorRate * (1 + 4 / 10 ^ 8)) ∧
      ((accrue c previous signal utilization t).1 : ℝ) ≤
        flow c.halfLife .down (clampRate previous) t * (1 + 1 / 10 ^ 16) := by
  have hb := clampRate_bounds (previous := previous)
  have hh := hc.halfLife_pos
  have hf0 : 0 < floorRate := by unfold floorRate; norm_num
  have hf : (10 : ℝ) ^ 16 ≤ floorRate := floorRate_real.symm.le
  rw [accrue_down_eq hm ht]
  exact fallUntil_near hc.2.2.2.2.1 hf (fun s hs => fall_ge_floor hh hc.2.2.2.2.2 hb.1 hs)
    (crossing_le scale_pos hf0 hb.1 hh) (crossing_ge hf0 hb.1 hh hc.2.2.2.2.2)

/-! ## Many accruals -/

/-- The stored rate after one accrual per entry of `times`, under the same reading of risk. -/
def rateAfter (c : Bands) (signal : Option ℕ) (utilization : ℕ) (start : ℕ) : List ℕ → ℕ
  | [] => start
  | t :: times => rateAfter c signal utilization (accrue c start signal utilization t).1 times

/-- How far `n` accruals may be from the exact path. -/
def Near (m : Move) (n : ℕ) (rate : ℕ) (exact : ℝ) : Prop :=
  match m with
  | .up => exact * (1 - 2 / 10 ^ 16) ^ n ≤ rate ∧
      ((rate : ℝ) ≤ exact ∨ rate = ceilingRate ∧ (ceilingRate : ℝ) ≤ exact * (1 + 4 / 10 ^ 8))
  | .hold => (rate : ℝ) = exact
  | .down => (exact * (1 - 2 / 10 ^ 16) ^ n ≤ rate ∨
      rate = floorRate ∧ exact * (1 - 2 / 10 ^ 16) ^ n ≤ floorRate * (1 + 4 / 10 ^ 8)) ∧
        (rate : ℝ) ≤ exact * (1 + 1 / 10 ^ 16) ^ n

theorem min_scale {x B a : ℝ} (hB : 0 ≤ B) (ha : 0 ≤ a) (ha1 : a ≤ 1) : min x B * a ≤ min (x * a) B := by
  rw [min_mul_of_nonneg _ _ ha]
  exact min_le_min_left _ (mul_le_of_le_one_right hB ha1)

theorem max_scale {x B a : ℝ} (hB : 0 ≤ B) (ha : 1 ≤ a) : max (x * a) B ≤ max x B * a := by
  rw [max_mul_of_nonneg _ _ (by linarith)]
  exact max_le_max_left _ (le_mul_of_one_le_right hB ha)

theorem max_scale' {x B a : ℝ} (hB : 0 ≤ B) (ha : 0 ≤ a) (ha1 : a ≤ 1) : max x B * a ≤ max (x * a) B := by
  rw [max_mul_of_nonneg _ _ ha]
  exact max_le_max_left _ (mul_le_of_le_one_right hB ha1)

theorem clampRate_eq (h1 : floorRate ≤ start) (h2 : start ≤ ceilingRate) : clampRate start = start := by
  unfold clampRate; rw [max_eq_left h1, min_eq_left h2]

/-- One more accrual keeps the bound, for a generic bound `F ≤ C` and growth `P`. -/
theorem near_up {R R' n : ℕ} {E P C : ℝ} (hC : 0 ≤ C) (hE : 0 ≤ E) (hP : 1 ≤ P)
    (h1 : E * (1 - 2 / 10 ^ 16) ^ n ≤ R) (h2 : (R : ℝ) ≤ E ∨ (R : ℝ) = C ∧ C ≤ E * (1 + 4 / 10 ^ 8))
    (h3 : min (R * P) C * (1 - 2 / 10 ^ 16) ≤ R')
    (h4 : (R' : ℝ) ≤ min (R * P) C ∨ (R' : ℝ) = C ∧ C ≤ min (R * P) C * (1 + 4 / 10 ^ 8))
    (h5 : (R : ℝ) ≤ R') (h6 : (R' : ℝ) ≤ C) :
    min (E * P) C * (1 - 2 / 10 ^ 16) ^ (n + 1) ≤ R' ∧
      ((R' : ℝ) ≤ min (E * P) C ∨ (R' : ℝ) = C ∧ C ≤ min (E * P) C * (1 + 4 / 10 ^ 8)) := by
  have hP0 : 0 ≤ P := by linarith
  have ha0 : (0 : ℝ) ≤ (1 - 2 / 10 ^ 16) ^ n := pow_nonneg (by norm_num) n
  have ha1 : ((1 : ℝ) - 2 / 10 ^ 16) ^ n ≤ 1 := pow_le_one₀ (by norm_num) (by norm_num)
  rw [pow_succ (1 - 2 / 10 ^ 16 : ℝ) n]
  generalize ((1 : ℝ) - 2 / 10 ^ 16) ^ n = a at *
  constructor
  · rw [← mul_assoc]
    refine le_trans (mul_le_mul_of_nonneg_right ?_ (by norm_num)) h3
    refine (min_scale hC ha0 ha1).trans (min_le_min_right _ ?_)
    calc E * P * a = E * a * P := by ring
      _ ≤ R * P := mul_le_mul_of_nonneg_right h1 hP0
  · rcases h2 with h2 | ⟨h2, h7⟩
    · have h8 : min (R * P) C ≤ min (E * P) C := min_le_min_right _ (mul_le_mul_of_nonneg_right h2 hP0)
      rcases h4 with h4 | ⟨h4, h9⟩
      · exact Or.inl (h4.trans h8)
      · exact Or.inr ⟨h4, h9.trans (mul_le_mul_of_nonneg_right h8 (by norm_num))⟩
    · refine Or.inr ⟨le_antisymm h6 (h2 ▸ h5), ?_⟩
      rw [min_mul_of_nonneg _ _ (by norm_num)]
      refine le_min (h7.trans ?_) (le_mul_of_one_le_right hC (by norm_num))
      exact mul_le_mul_of_nonneg_right (le_mul_of_one_le_right hE hP) (by norm_num)

theorem near_down {R R' n : ℕ} {E P F : ℝ} (hF : 0 ≤ F) (hE : 0 ≤ E) (hP : 1 ≤ P)
    (h1 : E * (1 - 2 / 10 ^ 16) ^ n ≤ R ∨ (R : ℝ) = F ∧ E * (1 - 2 / 10 ^ 16) ^ n ≤ F * (1 + 4 / 10 ^ 8))
    (h2 : (R : ℝ) ≤ E * (1 + 1 / 10 ^ 16) ^ n)
    (h3 : max (R / P) F * (1 - 2 / 10 ^ 16) ≤ R' ∨ (R' : ℝ) = F ∧ max (R / P) F ≤ F * (1 + 4 / 10 ^ 8))
    (h4 : (R' : ℝ) ≤ max (R / P) F * (1 + 1 / 10 ^ 16)) (h5 : (R' : ℝ) ≤ R) (h6 : F ≤ R') :
    (max (E / P) F * (1 - 2 / 10 ^ 16) ^ (n + 1) ≤ R' ∨
      (R' : ℝ) = F ∧ max (E / P) F * (1 - 2 / 10 ^ 16) ^ (n + 1) ≤ F * (1 + 4 / 10 ^ 8)) ∧
        (R' : ℝ) ≤ max (E / P) F * (1 + 1 / 10 ^ 16) ^ (n + 1) := by
  have hP0 : 0 < P := by linarith
  have ha0 : (0 : ℝ) ≤ (1 - 2 / 10 ^ 16) ^ n := pow_nonneg (by norm_num) n
  have ha1 : ((1 : ℝ) - 2 / 10 ^ 16) ^ n ≤ 1 := pow_le_one₀ (by norm_num) (by norm_num)
  have hb1 : (1 : ℝ) ≤ (1 + 1 / 10 ^ 16) ^ n := one_le_pow₀ (by norm_num)
  rw [pow_succ (1 - 2 / 10 ^ 16 : ℝ) n, pow_succ (1 + 1 / 10 ^ 16 : ℝ) n]
  generalize ((1 : ℝ) - 2 / 10 ^ 16) ^ n = a at *
  generalize ((1 : ℝ) + 1 / 10 ^ 16) ^ n = b at *
  constructor
  · -- The exact path, less the error so far, continues below the path from `R`.
    rcases h1 with h1 | ⟨h1, h7⟩
    · have h8 : max (E / P) F * a ≤ max (R / P) F := by
        refine (max_scale' hF ha0 ha1).trans (max_le_max_right _ ?_)
        rw [div_mul_eq_mul_div]
        exact div_le_div_of_nonneg_right h1 hP0.le
      rcases h3 with h3 | ⟨h3, h9⟩
      · left
        rw [← mul_assoc]
        exact (mul_le_mul_of_nonneg_right h8 (by norm_num)).trans h3
      · refine Or.inr ⟨h3, ?_⟩
        rw [← mul_assoc]
        refine le_trans (mul_le_of_le_one_right ?_ (by norm_num)) (h8.trans h9)
        exact mul_nonneg (hF.trans (le_max_right _ _)) ha0
    · refine Or.inr ⟨le_antisymm (h1 ▸ h5) h6, ?_⟩
      rw [← mul_assoc]
      have h8 : max (E / P) F * a ≤ F * (1 + 4 / 10 ^ 8) := by
        refine (max_scale' hF ha0 ha1).trans (max_le (le_trans ?_ h7) (le_mul_of_one_le_right hF (by norm_num)))
        exact mul_le_mul_of_nonneg_right (div_le_self hE hP) ha0
      refine le_trans (mul_le_of_le_one_right ?_ (by norm_num)) h8
      exact mul_nonneg (hF.trans (le_max_right _ _)) ha0
  · refine h4.trans ?_
    rw [← mul_assoc]
    refine mul_le_mul_of_nonneg_right ?_ (by norm_num)
    refine le_trans (max_le_max_right _ ?_) (max_scale hF hb1)
    rw [div_mul_eq_mul_div]
    exact div_le_div_of_nonneg_right h2 hP0.le

/-- One more accrual under the same reading of risk. -/
theorem near_step (hc : c.Valid) {R n : ℕ} {E : ℝ} (h1 : floorRate ≤ R) (h2 : R ≤ ceilingRate) (ht : 0 < t)
    (hE : 0 ≤ E) (hn : Near (c.move signal utilization) n R E) :
    Near (c.move signal utilization) (n + 1) (accrue c R signal utilization t).1
      (flow c.halfLife (c.move signal utilization) E t) := by
  have hclamp := clampRate_eq h1 h2
  have hP : (1 : ℝ) ≤ (2 : ℝ) ^ ((t : ℝ) / c.halfLife) := Real.one_le_rpow (by norm_num) (by positivity)
  have hdir := accrue_direction (previous := R) (signal := signal) (utilization := utilization) hc ht
  have hrate := accrue_rate (previous := R) (signal := signal) (utilization := utilization) hc ht
  rw [hclamp] at hdir
  rcases hm : c.move signal utilization with _ | _ | _
  · have h := accrue_up (previous := R) hc hm ht
    rw [hm] at hn hdir
    rw [hclamp] at h
    unfold Near at hn ⊢
    unfold flow at h ⊢
    dsimp only at hn hdir h ⊢
    generalize (accrue c R signal utilization t).1 = R' at *
    have hC : (0 : ℝ) ≤ (ceilingRate : ℕ) := Nat.cast_nonneg _
    generalize ceilingRate = C at *
    have h3 := near_up (R := R) (R' := R') (n := n) hC hE hP hn.1 (hn.2.imp id fun x => ⟨by exact_mod_cast x.1, x.2⟩)
      h.1 (h.2.imp id fun x => ⟨by exact_mod_cast x.1, x.2⟩) (by exact_mod_cast hdir) (by exact_mod_cast hrate.2)
    exact ⟨h3.1, h3.2.imp id fun x => ⟨by exact_mod_cast x.1, x.2⟩⟩
  · rw [hm] at hn
    have h := accrue_hold_eq (previous := R) hm ht
    rw [hclamp] at h
    unfold Near at hn ⊢
    unfold flow
    dsimp only at hn ⊢
    rw [h]; exact hn
  · have h := accrue_down (previous := R) hc hm ht
    rw [hm] at hn hdir
    rw [hclamp] at h
    unfold Near at hn ⊢
    unfold flow at h ⊢
    dsimp only at hn hdir h ⊢
    generalize (accrue c R signal utilization t).1 = R' at *
    have hF : (0 : ℝ) ≤ (floorRate : ℕ) := Nat.cast_nonneg _
    generalize floorRate = F at *
    have h3 := near_down (R := R) (R' := R') (n := n) hF hE hP (hn.1.imp id fun x => ⟨by exact_mod_cast x.1, x.2⟩) hn.2
      (h.1.imp id fun x => ⟨by exact_mod_cast x.1, x.2⟩) h.2 (by exact_mod_cast hdir) (by exact_mod_cast hrate.1)
    exact ⟨h3.1.imp id fun x => ⟨by exact_mod_cast x.1, x.2⟩, h3.2⟩

theorem flow_range {m : Move} {E T : ℝ} (hT : 0 ≤ T) (h1 : (floorRate : ℝ) ≤ E) (h2 : E ≤ ceilingRate) :
    (floorRate : ℝ) ≤ flow h m E T ∧ flow h m E T ≤ ceilingRate := by
  have hP : (1 : ℝ) ≤ (2 : ℝ) ^ (T / h) := Real.one_le_rpow (by norm_num) (by positivity)
  have hF : (0 : ℝ) ≤ floorRate := Nat.cast_nonneg _
  cases m <;> unfold flow <;> dsimp only
  · exact ⟨le_min (h1.trans (le_mul_of_one_le_right (hF.trans h1) hP)) (h1.trans h2), min_le_right _ _⟩
  · exact ⟨h1, h2⟩
  · exact ⟨le_max_right _ _, max_le ((div_le_self (hF.trans h1) hP).trans h2) (h1.trans h2)⟩

theorem flow_zero {m : Move} {E : ℝ} (h1 : (floorRate : ℝ) ≤ E) (h2 : E ≤ ceilingRate) :
    flow h m E 0 = E := by
  cases m <;> unfold flow <;> dsimp only
  · rw [zero_div, Real.rpow_zero, mul_one, min_eq_left h2]
  · rw [zero_div, Real.rpow_zero, div_one, max_eq_left h1]

theorem path_aux (hc : c.Valid) : ∀ (times : List ℕ) (R n : ℕ) (E : ℝ), (∀ t ∈ times, 0 < t) →
    floorRate ≤ R → R ≤ ceilingRate → (floorRate : ℝ) ≤ E → E ≤ ceilingRate →
    Near (c.move signal utilization) n R E →
    Near (c.move signal utilization) (n + times.length) (rateAfter c signal utilization R times)
      (flow c.halfLife (c.move signal utilization) E times.sum) := by
  intro times
  induction times with
  | nil =>
    intro R n E _ _ _ h1 h2 hn
    rw [List.length_nil, List.sum_nil, Nat.cast_zero, flow_zero h1 h2]
    exact hn
  | cons t times ih =>
    intro R n E ht hR1 hR2 h1 h2 hn
    have ht0 : 0 < t := ht t List.mem_cons_self
    have hrate := accrue_rate (previous := R) (signal := signal) (utilization := utilization) hc ht0
    have hstep := near_step hc hR1 hR2 ht0 ((Nat.cast_nonneg _).trans h1) hn
    have hE := flow_range (h := c.halfLife) (m := c.move signal utilization) (T := t) (Nat.cast_nonneg _) h1 h2
    have h := ih _ (n + 1) _ (fun s hs => ht s (List.mem_cons_of_mem _ hs)) hrate.1 hrate.2 hE.1 hE.2 hstep
    rw [flow_flow _ _ (Nat.cast_nonneg _)] at h
    rw [List.length_cons, List.sum_cons, Nat.cast_add, Nat.add_comm times.length 1, ← Nat.add_assoc]
    exact h

variable {times : List ℕ}

/-- **Any number of accruals follow the exact path of the rate**, whatever the time between them.
Each accrual may add `2` parts in `10 ^ 16`, and meeting the floor or the ceiling adds at most `4`
parts in `10 ^ 8`, once. It holds while the reading of risk moves the rate the same way. -/
theorem path_near (hc : c.Valid) (h1 : floorRate ≤ start) (h2 : start ≤ ceilingRate) (ht : ∀ t ∈ times, 0 < t) :
    flow c.halfLife (c.move signal utilization) start times.sum * (1 - 2 / 10 ^ 16) ^ times.length ≤
        rateAfter c signal utilization start times * (1 + 4 / 10 ^ 8) ∧
      (rateAfter c signal utilization start times : ℝ) ≤
        flow c.halfLife (c.move signal utilization) start times.sum * (1 + 1 / 10 ^ 16) ^ times.length *
          (1 + 4 / 10 ^ 8) := by
  have h1' : (floorRate : ℝ) ≤ start := by exact_mod_cast h1
  have h2' : (start : ℝ) ≤ ceilingRate := by exact_mod_cast h2
  have h0 : Near (c.move signal utilization) 0 start start := by
    unfold Near
    cases c.move signal utilization <;> dsimp only
    · exact ⟨by rw [pow_zero, mul_one], Or.inl le_rfl⟩
    · exact ⟨Or.inl (by rw [pow_zero, mul_one]), by rw [pow_zero, mul_one]⟩
  have h := path_aux hc times start 0 start ht h1 h2 h1' h2' h0
  have hE := flow_range (h := c.halfLife) (m := c.move signal utilization) (T := times.sum) (Nat.cast_nonneg _) h1' h2'
  rw [Nat.zero_add] at h
  generalize flow c.halfLife (c.move signal utilization) start times.sum = E at *
  generalize rateAfter c signal utilization start times = R at *
  generalize times.length = n at *
  have hE0 : 0 ≤ E := (Nat.cast_nonneg _).trans hE.1
  have hR0 : (0 : ℝ) ≤ R := Nat.cast_nonneg _
  have ha1 : ((1 : ℝ) - 2 / 10 ^ 16) ^ n ≤ 1 := pow_le_one₀ (by norm_num) (by norm_num)
  have hb1 : (1 : ℝ) ≤ (1 + 1 / 10 ^ 16) ^ n := one_le_pow₀ (by norm_num)
  generalize c.move signal utilization = m at h
  unfold Near at h
  generalize ((1 : ℝ) - 2 / 10 ^ 16) ^ n = a at *
  generalize ((1 : ℝ) + 1 / 10 ^ 16) ^ n = b at *
  have hEb : E ≤ E * b := le_mul_of_one_le_right hE0 hb1
  have hup : ∀ x : ℝ, 0 ≤ x → x ≤ x * (1 + 4 / 10 ^ 8) := fun x hx => le_mul_of_one_le_right hx (by norm_num)
  cases m <;> dsimp only at h
  · refine ⟨h.1.trans (hup _ hR0), ?_⟩
    rcases h.2 with h3 | ⟨h3, h4⟩
    · exact h3.trans (hEb.trans (hup _ (hE0.trans hEb)))
    · rw [h3]
      exact h4.trans (mul_le_mul_of_nonneg_right hEb (by norm_num))
  · rw [h]
    exact ⟨(mul_le_of_le_one_right hE0 ha1).trans (hup _ hE0), hEb.trans (hup _ (hE0.trans hEb))⟩
  · refine ⟨?_, h.2.trans (hup _ (hE0.trans hEb))⟩
    rcases h.1 with h3 | ⟨h3, h4⟩
    · exact h3.trans (hup _ hR0)
    · rw [h3]; exact h4

/-- **After a year of accruing in every slot the rate is within `8` parts in `10 ^ 8`** of the exact
path. A slot is 200 ms, so a year has 157,680,000. -/
theorem path_year (hc : c.Valid) (h1 : floorRate ≤ start) (h2 : start ≤ ceilingRate) (ht : ∀ t ∈ times, 0 < t)
    (hn : times.length ≤ 157680000) :
    |(rateAfter c signal utilization start times : ℝ) -
        flow c.halfLife (c.move signal utilization) start times.sum| ≤
      flow c.halfLife (c.move signal utilization) start times.sum * (8 / 10 ^ 8) := by
  have h := path_near (signal := signal) (utilization := utilization) hc h1 h2 ht
  have hE := (flow_range (h := c.halfLife) (m := c.move signal utilization) (T := times.sum) (Nat.cast_nonneg _)
    (show (floorRate : ℝ) ≤ start by exact_mod_cast h1) (by exact_mod_cast h2)).1
  generalize flow c.halfLife (c.move signal utilization) start times.sum = E at *
  generalize (rateAfter c signal utilization start times : ℝ) = R at *
  generalize times.length = n at *
  have hE0 : 0 ≤ E := (Nat.cast_nonneg _).trans hE
  have hnq : (n : ℝ) ≤ 157680000 := by exact_mod_cast hn
  have ha : (1 : ℝ) - 32 / 10 ^ 9 ≤ (1 - 2 / 10 ^ 16) ^ n := by
    have h3 := one_add_mul_le_pow (show (-2 : ℝ) ≤ -(2 / 10 ^ 16) by norm_num) n
    rw [← sub_eq_add_neg] at h3
    refine le_trans ?_ h3
    linarith
  have hb : ((1 : ℝ) + 1 / 10 ^ 16) ^ n ≤ 1 + 16 / 10 ^ 9 := by
    have h3 : ((1 : ℝ) + 1 / 10 ^ 16) ^ n ≤ Real.exp (1 / 10 ^ 16) ^ n := by
      refine pow_le_pow_left₀ (by norm_num) ?_ n
      have := Real.add_one_le_exp (1 / 10 ^ 16 : ℝ)
      linarith
    rw [← Real.exp_nat_mul] at h3
    refine h3.trans ((Real.exp_le_exp.2 (show (n : ℝ) * (1 / 10 ^ 16) ≤ 15768 / 10 ^ 12 by linarith)).trans ?_)
    refine (Real.exp_bound_div_one_sub_of_interval (by norm_num) (by norm_num)).trans ?_
    norm_num
  have h3 := (mul_le_mul_of_nonneg_left ha hE0).trans h.1
  have h4 := h.2.trans (mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_left hb hE0) (by norm_num))
  rw [abs_le]
  constructor <;> linarith

end Rate

end Dusk
