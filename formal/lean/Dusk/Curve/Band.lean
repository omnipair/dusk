import Dusk.Curve.Fit

/-!
# One band fits its real curve

`rounded_band` bounds every floored reserve and claim of `ConcentratedCurveCache::geometry` for a
curve without a fade, and `fits_band` adds the solver's equations.
-/

namespace Dusk

namespace Native

namespace Frame

variable {f : Frame} {t : ℕ}

/-! ## One band -/

/-- The real curve of a frame with one band. -/
def bandCurve (f : Frame) : Shape :=
  bandShape (1 - f.sigma) ⟨f.sigma, f.coreLower / sqrtScale, f.coreUpper / sqrtScale⟩

theorem rounded_band (hn : f.nested = false) (hs : f.share < shareScale) (h : f.Accepts t) :
    let l : ℚ := f.coreLower / sqrtScale
    let u : ℚ := f.coreUpper / sqrtScale
    0 < f.coreLower ∧ f.coreLower < f.coreUpper ∧
      Rounded f.bandCurve t (2 + 1 / l) (3 + u + 8 * u ^ 2 + 3 * (u / l + l * u)) (f.geometry t) := by
  intro l u
  have hS := IntLayer.scale_pos
  unfold Accepts at h
  rw [hn] at h
  simp only [Bool.false_eq_true, ite_false] at h
  obtain ⟨hord, hlu, hbo, hqo, hqi⟩ := h
  have hgeo : f.geometry t = .ofBand ⟨t - f.layers t, f.layers t, f.coreLower, f.coreUpper⟩ := by
    unfold geometry; rw [hn]; rfl
  rw [hgeo] at hord ⊢
  have hcle := layers_le (t := t) hs
  have hcf := layers_floor (f := f) (t := t)
  set g : OneBand := ⟨t - f.layers t, f.layers t, f.coreLower, f.coreUpper⟩ with hg
  have hl : 0 < g.l := by
    rcases Nat.eq_zero_or_pos g.l with h0 | h0
    · exfalso
      unfold OneBand.quoteOffset IntLayer.quoteAt at hqo
      rw [h0, Nat.mul_zero, Nat.zero_div] at hqo
      exact lt_irrefl _ hqo
    · exact h0
  have hlu' : g.l < g.u := hlu
  have hu : 0 < g.u := hl.trans hlu'
  -- The upper boundary holds base.
  have hW : 1 ≤ g.upperBase := by
    have h1 := (hord.2 ((g.upperBase, g.upperInnerQuote - g.quoteOffset), 0) (by
      simp [Geometry.ofBand, List.zipIdx])).1
    by_contra hcon
    refine h1 ?_
    unfold Geometry.effective
    rw [ite_eq_right]
    rintro ⟨h2, -⟩
    have h3 : (Geometry.ofBand g).claim 0 = (0, g.quoteInventory) := rfl
    rw [h3] at h2
    simp only [sub_zero] at h2
    omega
  refine ⟨hl, hlu, ?_⟩
  have hlq : 0 < l := div_pos (by exact_mod_cast hl) hS
  have huq : 0 < u := div_pos (by exact_mod_cast hu) hS
  have hluq : l < u := div_lt_div_of_pos_right (by exact_mod_cast hlu) hS
  have hinv : 1 / u ≤ 1 / l := one_div_le_one_div_of_le hlq hluq.le
  have hinv0 : 0 < 1 / u := by positivity
  have hsg := sigma_nonneg (f := f)
  have hsg1 := sigma_lt_one hs
  have hK : f.bandCurve.Valid := bandShape_valid (by linarith) ⟨hsg, hlq, hluq⟩
  -- The liquidity error `d`, which is less than one unit.
  obtain ⟨d, hd0, hd1, hc⟩ : ∃ d : ℚ, 0 ≤ d ∧ d < 1 ∧ (g.c : ℚ) = t * f.sigma - d :=
    ⟨t * f.sigma - f.layers t, by linarith [hcf.1], by linarith [hcf.2], by
      change (f.layers t : ℚ) = _; ring⟩
  have ht : (g.t : ℚ) = t * (1 - f.sigma) + d := by
    have : (g.t : ℚ) = t - g.c := by rw [hg]; push_cast [Nat.cast_sub hcle]; rfl
    rw [this, hc]; ring
  have dl : 0 ≤ d * (1 / l) := by positivity
  have dl' : d * (1 / l) ≤ 1 / l := mul_le_of_le_one_left (by positivity) hd1.le
  have du : 0 ≤ d * (1 / u) := by positivity
  have du' : d * (1 / u) ≤ 1 / u := mul_le_of_le_one_left (by positivity) hd1.le
  have dv : 0 ≤ d * l := by positivity
  have dv' : d * l ≤ l := mul_le_of_le_one_left hlq.le hd1.le
  have dw : 0 ≤ d * u := by positivity
  have dw' : d * u ≤ u := mul_le_of_le_one_left huq.le hd1.le
  have hx2 : 0 < u ^ 2 := by positivity
  have hx3 : 0 < u / l + l * u := by positivity
  -- Every floored reserve against its real value.
  have b1 : (g.tail.baseAt g.l : ℚ) ≤ g.t / l ∧ (g.t : ℚ) / l < g.tail.baseAt g.l + 1 :=
    IntLayer.baseAt_floor hl
  have b2 : (g.band.baseAt g.l : ℚ) ≤ g.c / l ∧ (g.c : ℚ) / l < g.band.baseAt g.l + 1 :=
    IntLayer.baseAt_floor hl
  have w1 : (g.upperBase : ℚ) ≤ g.t / u ∧ (g.t : ℚ) / u < g.upperBase + 1 := IntLayer.baseAt_floor hu
  have w2 : (g.baseOffset : ℚ) ≤ g.c / u ∧ (g.c : ℚ) / u < g.baseOffset + 1 := IntLayer.baseAt_floor hu
  have q1 : (g.lowerQuote : ℚ) ≤ g.t * l ∧ (g.t : ℚ) * l < g.lowerQuote + 1 := IntLayer.quoteAt_floor _
  have q2 : (g.quoteOffset : ℚ) ≤ g.c * l ∧ (g.c : ℚ) * l < g.quoteOffset + 1 := IntLayer.quoteAt_floor _
  have q3 : _ ≤ (g.upperInnerQuote : ℚ) - (g.t + g.c) * u ∧ _ ≤ 1 + 6 * u ^ 2 + 2 * (u / l + l * u) :=
    abs_le.1 (g.upperInnerQuote_error hl hlu' hW)
  have q4 : _ ≤ (g.quoteInventory : ℚ) - (g.c * u - g.c * l) ∧ _ ≤ 3 + 8 * u ^ 2 + 3 * (u / l + l * u) :=
    abs_le.1 (g.quoteInventory_error hl hlu' hW)
  have hsub1 : g.baseOffset ≤ g.band.baseAt g.l := Nat.div_le_div_left hlu'.le hl
  have hbi : (g.baseInventory : ℚ) = g.band.baseAt g.l - g.baseOffset := by
    unfold OneBand.baseInventory; rw [Nat.cast_sub hsub1]
  have hlb : (g.lowerBase : ℚ) = g.tail.baseAt g.l + g.baseInventory := by
    unfold OneBand.lowerBase; push_cast; ring
  have hsub2 : g.quoteOffset ≤ g.upperInnerQuote := by
    have : (0 : ℤ) ≤ g.quoteInventory := hqi
    unfold OneBand.quoteInventory at this
    omega
  -- The real curve at the two boundaries and in the three regions.
  have a0 : f.bandCurve.a 0 = 0 := hK.first
  have a1 : f.bandCurve.a 1 = -(f.sigma / u) := by
    change -(f.sigma / u) + -(0 / u) = _; ring
  have a2 : f.bandCurve.a 2 = f.sigma / l - f.sigma / u := by
    change f.sigma / l - f.sigma / u + (0 / l - 0 / u) = _; ring
  have k0 : f.bandCurve.b 0 = f.sigma * u - f.sigma * l := by
    change f.sigma * u - f.sigma * l + (0 * u - 0 * l) = _; ring
  have k1 : f.bandCurve.b 1 = -(f.sigma * l) := by
    change -(f.sigma * l) + -(0 * l) = _; ring
  have k2 : f.bandCurve.b 2 = 0 := hK.last
  have c0 : f.bandCurve.c 0 = 1 - f.sigma := by change 1 - f.sigma + 0 + 0 = _; ring
  have c2 : f.bandCurve.c 2 = 1 - f.sigma := by change 1 - f.sigma + 0 + 0 = _; ring
  have p0 : f.bandCurve.price 0 = u := rfl
  have p1 : f.bandCurve.price 1 = l := rfl
  have in0 : f.bandCurve.In 0 (f.bandCurve.price 0) := hK.in_lower (by change 0 < 2; norm_num)
  have in1 : f.bandCurve.In 2 (f.bandCurve.price 1) :=
    hK.in_upper (i := 2) (by norm_num) (by change 2 ≤ 2; norm_num)
  have X0 := hK.X_eq 0 (Nat.zero_le _) _ in0
  have Y0 := hK.Y_eq 0 (Nat.zero_le _) _ in0
  have X1 := hK.X_eq 2 le_rfl _ in1
  have Y1 := hK.Y_eq 2 le_rfl _ in1
  rw [a0, c0, p0] at X0
  rw [k0, c0, p0] at Y0
  rw [a2, c2, p1] at X1
  rw [k2, c2, p1] at Y1
  -- Divisions as products with the inverse price.
  rw [div_eq_mul_one_div _ l] at b1 b2
  rw [div_eq_mul_one_div _ u] at w1 w2
  rw [div_eq_mul_one_div _ u] at X0
  rw [div_eq_mul_one_div _ l, div_eq_mul_one_div _ u, div_eq_mul_one_div (1 - f.sigma) l] at X1
  rw [div_eq_mul_one_div _ u] at a1
  rw [div_eq_mul_one_div _ l, div_eq_mul_one_div _ u] at a2
  rw [ht] at b1 w1 q1 q3
  rw [hc] at b2 w2 q2 q3 q4
  refine ⟨rfl, hord.1, ?_, ?_, ?_⟩
  · intro i b hb
    match i, hb with
    | 0, hb =>
      simp only [Geometry.ofBand, List.getElem?_cons_zero, Option.some.injEq] at hb
      subst hb
      rw [p0, X0, abs_le]
      constructor <;> linarith
    | 1, hb =>
      simp only [Geometry.ofBand, List.getElem?_cons_succ, List.getElem?_cons_zero, Option.some.injEq] at hb
      subst hb
      rw [p1, X1, abs_le]
      dsimp only
      rw [hlb, hbi]
      constructor <;> linarith
    | i + 2, hb => simp [Geometry.ofBand] at hb
  · intro i b hb
    match i, hb with
    | 0, hb =>
      simp only [Geometry.ofBand, List.getElem?_cons_zero, Option.some.injEq] at hb
      subst hb
      rw [p0, Y0, abs_le]
      dsimp only
      rw [Nat.cast_sub hsub2]
      constructor <;> linarith
    | 1, hb =>
      simp only [Geometry.ofBand, List.getElem?_cons_succ, List.getElem?_cons_zero, Option.some.injEq] at hb
      subst hb
      rw [p1, Y1, abs_le]
      constructor <;> linarith
    | i + 2, hb => simp [Geometry.ofBand] at hb
  · intro i hi
    change i ≤ 2 at hi
    interval_cases i
    · refine ⟨?_, ?_, fun _ => by change ((0 : ℤ) : ℚ) = 0; norm_num, fun h => by
        change (0 : ℕ) = 2 at h; omega⟩
      · change |((0 : ℤ) : ℚ) - _| ≤ _
        rw [a0, abs_le]; push_cast; constructor <;> linarith
      · change |(g.quoteInventory : ℚ) - _| ≤ _
        rw [k0, abs_le]; constructor <;> linarith
    · refine ⟨?_, ?_, fun h => by omega, fun h => by change (1 : ℕ) = 2 at h; omega⟩
      · change |((-(g.baseOffset : ℤ) : ℤ) : ℚ) - _| ≤ _
        rw [a1, abs_le]; push_cast; constructor <;> linarith
      · change |((-(g.quoteOffset : ℤ) : ℤ) : ℚ) - _| ≤ _
        rw [k1, abs_le]; push_cast; constructor <;> linarith
    · refine ⟨?_, ?_, fun h => by omega, fun _ => by change ((0 : ℤ) : ℚ) = 0; norm_num⟩
      · change |((g.baseInventory : ℤ) : ℚ) - _| ≤ _
        rw [a2, abs_le, Int.cast_natCast, hbi]; constructor <;> linarith
      · change |((0 : ℤ) : ℚ) - _| ≤ _
        rw [k2, abs_le]; push_cast; constructor <;> linarith

theorem fits_band (hn : f.nested = false) (hs : f.share < shareScale) (h0 : f.Accepts t) :
    let l : ℚ := f.coreLower / sqrtScale
    let u : ℚ := f.coreUpper / sqrtScale
    f.Fits f.bandCurve f.bandCurve.a f.bandCurve.b 0 (2 + 1 / l)
      (3 + u + 8 * u ^ 2 + 3 * (u / l + l * u)) l u (1 - f.sigma) := by
  intro l u
  have hS := IntLayer.scale_pos
  obtain ⟨hl, hlu, -⟩ := rounded_band hn hs h0
  have hu : 0 < f.coreUpper := hl.trans hlu
  have hlq : 0 < l := div_pos (by exact_mod_cast hl) hS
  have huq : 0 < u := div_pos (by exact_mod_cast hu) hS
  have hluq : l < u := div_lt_div_of_pos_right (by exact_mod_cast hlu) hS
  have hsg := sigma_nonneg (f := f)
  have hsg1 := sigma_lt_one hs
  have hcore : (⟨f.sigma, l, u⟩ : Layer).Proper := ⟨hsg, hlq, hluq⟩
  have hempty : (⟨0, l, u⟩ : Layer).Proper := ⟨le_rfl, hlq, hluq⟩
  have hK : f.bandCurve.Valid := bandShape_valid (by linarith) hcore
  have hone : 1 - f.sigma + (⟨f.sigma, l, u⟩ : Layer).L + (⟨0, l, u⟩ : Layer).L = 1 := by
    change 1 - f.sigma + f.sigma + 0 = 1; ring
  have e1 : 0 < 1 / l := by positivity
  have e2 : 0 < u + 8 * u ^ 2 + 3 * (u / l + l * u) := by positivity
  refine ⟨hK, stack_strong hcore hempty, ⟨hlq, hluq.le, fun i hi => ?_, fun i hi => ?_⟩,
    by change 2 ≤ 4; norm_num, by linarith,
    fun p hp => stack_tail hcore hempty, fun i _ => stack_c hcore hempty i,
    fun i _ => stack_c_le hcore hempty hone i,
    fun p hp => stack_worth hcore hempty hp hone le_rfl le_rfl le_rfl le_rfl,
    ⟨le_rfl, by linarith, by linarith⟩, fun i hi => ⟨by simp, by simp, fun h => by rw [h]; exact hK.first,
      fun h => by rw [h]; exact hK.last⟩, fun t ht => (rounded_band hn hs ht).2.2, ?_, ?_⟩
  · change i < 2 at hi
    interval_cases i
    · exact hluq.le
    · exact le_rfl
  · change i < 2 at hi
    interval_cases i
    · exact le_rfl
    · exact hluq.le
  · intro x y i t hx hy hi h
    obtain ⟨e, he, h⟩ := Option.bind_eq_some_iff.1 h
    split at h
    swap
    · cases h
    rename_i hq
    cases h
    unfold equation at he
    rw [hn] at he
    simp only [Bool.false_eq_true, ite_false] at he
    have hsS := shareScale_pos
    change i ≤ 2 at hi
    interval_cases i
    · refine root_reaches (upperTailCoefficients_represents he) hx hy (hK.c_pos 0 (Nat.zero_le _)) hq.1
        (fun s => ?_) (fun s => ?_) (fun s => ?_)
      · rw [hK.first]; change (x : ℚ) = _; ring
      · change (y : ℚ) - _ = y - s * (f.sigma * u - f.sigma * l + (0 * u - 0 * l))
        unfold concentratedAt sigma; ring
      · change tailAt f.share s = s * (1 - f.sigma + 0 + 0)
        unfold tailAt sigma; field_simp; ring
    · refine root_reaches (innerCoefficients_represents hu he) hx hy (hK.c_pos 1 (by change 1 ≤ 2; norm_num))
        hq.1 (fun s => ?_) (fun s => ?_) (fun s => ?_)
      · change (x : ℚ) + _ = x - s * (-(f.sigma / u) + -(0 / u))
        unfold concentratedAt sigma u; field_simp; ring
      · change (y : ℚ) + _ = y - s * (-(f.sigma * l) + -(0 * l))
        unfold concentratedAt sigma l; ring
      · change s = s * (1 - f.sigma + f.sigma + 0); ring
    · refine root_reaches (lowerTailCoefficients_represents hl hu he) hx hy (hK.c_pos 2 le_rfl) hq.1
        (fun s => ?_) (fun s => ?_) (fun s => ?_)
      · change (x : ℚ) - _ = x - s * (f.sigma / l - f.sigma / u + (0 / l - 0 / u))
        unfold concentratedAt sigma l u; field_simp; ring
      · have := hK.last
        change f.bandCurve.b 2 = 0 at this
        rw [this]; change (y : ℚ) = _; ring
      · change tailAt f.share s = s * (1 - f.sigma + 0 + 0)
        unfold tailAt sigma; field_simp; ring
  · intro j i hi
    unfold order at hi
    rw [hn] at hi
    simp only [Bool.false_eq_true, ite_false] at hi
    change i ≤ 2
    match j, hi with
    | 0, hi | 1, hi | 2, hi =>
      simp only [List.getD_cons_zero, List.getD_cons_succ, List.mem_cons, List.not_mem_nil, or_false] at hi
      omega
    | j + 3, hi => simp at hi

end Frame

end Native

end Dusk
