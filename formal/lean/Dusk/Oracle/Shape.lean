import Dusk.Oracle.Segment
import Dusk.Oracle.Cell

/-!
# The program's curve and price rule

The native curve is a full-range layer plus at most two concentrated layers; the price rule is
`p = e^(2t + clamp(λ (r - 2t), -c, c))`. This file defines both as real functions, shows that
they satisfy what `Oracle.Invariant` assumes, and that between two break points they are one
`Region`, the form the program integrates.
-/

namespace Dusk

namespace Oracle

open Set MeasureTheory

/-- A concentrated layer: weight and square-root price bounds. -/
structure Layer where
  w : ℝ
  l : ℝ
  u : ℝ
  w_nonneg : 0 ≤ w
  l_pos : 0 < l
  l_lt : l < u

namespace Layer

variable (L : Layer)

/-- The price inside the layer nearest to `e^t`. -/
noncomputable def at' (t : ℝ) : ℝ := max L.l (min (Real.exp t) L.u)
/-- One while the layer is active. -/
noncomputable def active (t : ℝ) : ℝ := if L.l ≤ Real.exp t ∧ Real.exp t < L.u then 1 else 0
noncomputable def x (t : ℝ) : ℝ := L.w * (1 / L.at' t - 1 / L.u)
noncomputable def y (t : ℝ) : ℝ := L.w * (L.at' t - L.l)

theorem at'_mem (t : ℝ) : L.l ≤ L.at' t ∧ L.at' t ≤ L.u :=
  ⟨le_max_left _ _, max_le L.l_lt.le (min_le_right _ _)⟩

theorem at'_pos (t : ℝ) : 0 < L.at' t := L.l_pos.trans_le (L.at'_mem t).1

theorem at'_cont : Continuous L.at' := by unfold at'; fun_prop

theorem x_nonneg (t : ℝ) : 0 ≤ L.x t := by
  refine mul_nonneg L.w_nonneg (sub_nonneg.2 ?_)
  exact one_div_le_one_div_of_le (L.at'_pos t) (L.at'_mem t).2

theorem y_nonneg (t : ℝ) : 0 ≤ L.y t :=
  mul_nonneg L.w_nonneg (sub_nonneg.2 (L.at'_mem t).1)

theorem x_cont : Continuous L.x := by
  have := L.at'_cont
  unfold x
  exact continuous_const.mul ((continuous_const.div this fun t => (L.at'_pos t).ne').sub continuous_const)

theorem y_cont : Continuous L.y := by
  have := L.at'_cont
  unfold y; fun_prop

theorem at'_deriv (t : ℝ) : HasDerivWithinAt L.at' (L.active t * Real.exp t) (Ici t) t := by
  have hcont : ContinuousWithinAt Real.exp (Ici t) t := Real.continuous_exp.continuousWithinAt
  unfold active
  by_cases h1 : L.l ≤ Real.exp t
  · by_cases h2 : Real.exp t < L.u
    · -- Active: the price itself, up to the next break.
      rw [ite_eq_left ⟨h1, h2⟩, one_mul]
      refine (Real.hasDerivAt_exp t).hasDerivWithinAt.congr_of_eventuallyEq ?_ ?_
      · filter_upwards [self_mem_nhdsWithin, hcont.eventually (gt_mem_nhds h2)] with s hs hs2
        have : Real.exp t ≤ Real.exp s := Real.exp_le_exp.2 hs
        unfold at'; rw [min_eq_left hs2.le, max_eq_right (h1.trans this)]
      · unfold at'; rw [min_eq_left h2.le, max_eq_right h1]
    · rw [ite_eq_right (fun h => h2 h.2), zero_mul]
      rw [not_lt] at h2
      refine (hasDerivWithinAt_const t (Ici t) L.u).congr (fun s hs => ?_) ?_
      · have : Real.exp t ≤ Real.exp s := Real.exp_le_exp.2 hs
        unfold at'; rw [min_eq_right (h2.trans this), max_eq_right L.l_lt.le]
      · unfold at'; rw [min_eq_right h2, max_eq_right L.l_lt.le]
  · rw [ite_eq_right (fun h => h1 h.1), zero_mul]
    rw [not_le] at h1
    refine (hasDerivWithinAt_const t (Ici t) L.l).congr_of_eventuallyEq ?_ ?_
    · filter_upwards [hcont.eventually (gt_mem_nhds h1)] with s hs
      unfold at'; exact max_eq_left ((min_le_left _ _).trans hs.le)
    · unfold at'; exact max_eq_left ((min_le_left _ _).trans h1.le)

theorem y_deriv (t : ℝ) :
    HasDerivWithinAt L.y (L.w * L.active t * Real.exp t) (Ici t) t := by
  have h : HasDerivWithinAt L.y _ (Ici t) t := ((L.at'_deriv t).sub_const L.l).const_mul L.w
  exact h.congr_deriv (by ring)

theorem x_deriv (t : ℝ) :
    HasDerivWithinAt L.x (-(L.w * L.active t * Real.exp (-t))) (Ici t) t := by
  have h1 := ((L.at'_deriv t).inv (L.at'_pos t).ne').sub_const (1 / L.u)
  have h : HasDerivWithinAt L.x _ (Ici t) t :=
    ((h1.const_mul L.w).congr (fun s _ => by simp [x, one_div]) (by simp [x, one_div]))
  refine h.congr_deriv ?_
  unfold active
  split
  · rename_i h2
    have : L.at' t = Real.exp t := by unfold at'; rw [min_eq_left h2.2.le, max_eq_right h2.1]
    rw [this, Real.exp_neg]
    have := Real.exp_pos t
    field_simp
  · simp

/-- Active liquidity as a difference of two rising steps, which makes it integrable. -/
theorem active_eq (t : ℝ) : L.active t =
    (if L.l ≤ Real.exp t then 1 else 0) - (if L.u ≤ Real.exp t then 1 else 0) := by
  unfold active
  have := L.l_lt
  by_cases h1 : L.l ≤ Real.exp t <;> by_cases h2 : L.u ≤ Real.exp t
  · simp [h1, h2]
  · simp [h1, h2, not_le.1 h2]
  · exact absurd (this.le.trans h2) h1
  · simp [h1, h2]

theorem step_mono (c : ℝ) : Monotone fun t : ℝ => if c ≤ Real.exp t then (1 : ℝ) else 0 := by
  intro s t hst
  have : Real.exp s ≤ Real.exp t := Real.exp_le_exp.2 hst
  dsimp only
  split
  · rw [ite_eq_left (by linarith)]
  · split <;> norm_num

theorem active_measurable : Measurable L.active := by
  rw [show L.active = _ from funext L.active_eq]
  exact (step_mono _).measurable.sub (step_mono _).measurable

theorem active_integrable (a b : ℝ) : IntervalIntegrable L.active volume a b := by
  rw [show L.active = _ from funext L.active_eq]
  exact (step_mono _).intervalIntegrable.sub (step_mono _).intervalIntegrable

theorem active_rightCont (t : ℝ) : ContinuousWithinAt L.active (Ioi t) t := by
  have hcont : ContinuousWithinAt Real.exp (Ioi t) t := Real.continuous_exp.continuousWithinAt
  -- Constant just to the right of `t`.
  refine (continuousWithinAt_const (b := L.active t)).congr_of_eventuallyEq ?_ rfl
  unfold active
  by_cases h1 : L.l ≤ Real.exp t
  · by_cases h2 : Real.exp t < L.u
    · filter_upwards [self_mem_nhdsWithin, hcont.eventually (gt_mem_nhds h2)] with s hs hs2
      have : Real.exp t ≤ Real.exp s := Real.exp_le_exp.2 (le_of_lt hs)
      rw [ite_eq_left ⟨h1.trans this, hs2⟩, ite_eq_left ⟨h1, h2⟩]
    · filter_upwards [self_mem_nhdsWithin] with s hs
      have : Real.exp t ≤ Real.exp s := Real.exp_le_exp.2 (le_of_lt hs)
      rw [ite_eq_right (fun h => h2 (this.trans_lt h.2)), ite_eq_right (fun h => h2 h.2)]
  · filter_upwards [hcont.eventually (gt_mem_nhds (not_le.1 h1))] with s hs
    rw [ite_eq_right (fun h => absurd h.1 (not_le.2 hs)), ite_eq_right (fun h => h1 h.1)]

theorem active_bounds (t : ℝ) : 0 ≤ L.active t ∧ L.active t ≤ 1 := by
  unfold active; split <;> norm_num

end Layer

/-- Total liquidity `1 + Σ w` active at `t`, and the reserves it holds. -/
noncomputable def liquidity (Ls : List Layer) (t : ℝ) : ℝ := 1 + (Ls.map fun L => L.w * L.active t).sum
noncomputable def baseSide (Ls : List Layer) (t : ℝ) : ℝ := Real.exp (-t) + (Ls.map fun L => L.x t).sum
noncomputable def quoteSide (Ls : List Layer) (t : ℝ) : ℝ := Real.exp t + (Ls.map fun L => L.y t).sum

theorem sum_nonneg_map {Ls : List Layer} {f : Layer → ℝ} (h : ∀ L, 0 ≤ f L) : 0 ≤ (Ls.map f).sum :=
  List.sum_nonneg fun x hx => by obtain ⟨L, -, rfl⟩ := List.mem_map.1 hx; exact h L

/-- The layered curve meets the assumptions on a native curve. -/
noncomputable def layered (Ls : List Layer) : Native where
  X := baseSide Ls
  Y := quoteSide Ls
  A := liquidity Ls
  X_pos t := add_pos_of_pos_of_nonneg (Real.exp_pos _) (sum_nonneg_map fun L => L.x_nonneg t)
  Y_pos t := add_pos_of_pos_of_nonneg (Real.exp_pos _) (sum_nonneg_map fun L => L.y_nonneg t)
  A_pos t := add_pos_of_pos_of_nonneg one_pos
    (sum_nonneg_map fun L => mul_nonneg L.w_nonneg (L.active_bounds t).1)
  X_cont := by
    unfold baseSide
    refine Continuous.add (by fun_prop) ?_
    induction Ls with
    | nil => simp only [List.map_nil, List.sum_nil]; exact continuous_const
    | cons L Ls ih => simp only [List.map_cons, List.sum_cons]; exact L.x_cont.add ih
  Y_cont := by
    unfold quoteSide
    refine Continuous.add (by fun_prop) ?_
    induction Ls with
    | nil => simp only [List.map_nil, List.sum_nil]; exact continuous_const
    | cons L Ls ih => simp only [List.map_cons, List.sum_cons]; exact L.y_cont.add ih
  X_deriv t := by
    have h0 : HasDerivWithinAt (fun t => Real.exp (-t)) (-Real.exp (-t)) (Ici t) t := by
      have := (Real.hasDerivAt_exp (-t)).comp t (hasDerivAt_neg t)
      exact (this.congr_deriv (by ring)).hasDerivWithinAt
    have h1 : HasDerivWithinAt (fun t => (Ls.map fun L => L.x t).sum)
        (-((Ls.map fun L => L.w * L.active t).sum * Real.exp (-t))) (Ici t) t := by
      induction Ls with
      | nil => simpa using hasDerivWithinAt_const t (Ici t) (0 : ℝ)
      | cons L Ls ih =>
        simp only [List.map_cons, List.sum_cons]
        exact ((L.x_deriv t).add ih).congr_deriv (by ring)
    exact (h0.add h1).congr_deriv (by unfold liquidity; ring)
  Y_deriv t := by
    have h1 : HasDerivWithinAt (fun t => (Ls.map fun L => L.y t).sum)
        ((Ls.map fun L => L.w * L.active t).sum * Real.exp t) (Ici t) t := by
      induction Ls with
      | nil => simpa using hasDerivWithinAt_const t (Ici t) (0 : ℝ)
      | cons L Ls ih =>
        simp only [List.map_cons, List.sum_cons]
        exact ((L.y_deriv t).add ih).congr_deriv (by ring)
    exact ((Real.hasDerivAt_exp t).hasDerivWithinAt.add h1).congr_deriv (by unfold liquidity; ring)

/-! ## The price rule -/

/-- `P = N exp(clamp(λ ln(O/N), -c, c))` with `N = e^(2t)` and `ln O = r`. -/
noncomputable def boundedPrice (lam r c t : ℝ) : ℝ :=
  Real.exp (2 * t + max (-c) (min (lam * (r - 2 * t)) c))

theorem boundedPrice_pos (lam r c t : ℝ) : 0 < boundedPrice lam r c t := Real.exp_pos _

theorem boundedPrice_cont (lam r c : ℝ) : Continuous (boundedPrice lam r c) := by
  unfold boundedPrice; fun_prop

/-- The bounded price rises with the coordinate, because `λ ≤ 1`. -/
theorem boundedPrice_mono {lam r c : ℝ} (h1 : lam ≤ 1) : Monotone (boundedPrice lam r c) := by
  intro s t hst
  refine Real.exp_le_exp.2 ?_
  have h : lam * (r - 2 * s) ≤ lam * (r - 2 * t) + 2 * (t - s) := by nlinarith
  have h2 : max (-c) (min (lam * (r - 2 * s)) c) ≤ max (-c) (min (lam * (r - 2 * t)) c) + 2 * (t - s) := by
    have h3 : 0 ≤ 2 * (t - s) := by linarith
    refine max_le (by linarith [le_max_left (-c) (min (lam * (r - 2 * t)) c)]) ?_
    rcases le_total (lam * (r - 2 * t)) c with h4 | h4
    · rw [min_eq_left h4]
      exact (min_le_left _ _).trans (h.trans (by linarith [le_max_right (-c) (lam * (r - 2 * t))]))
    · rw [min_eq_right h4]
      exact (min_le_right _ _).trans (by linarith [le_max_right (-c) c])
  linarith

/-- It never leaves the band `[N/M, N M]` around the native price. -/
theorem boundedPrice_band {lam r c : ℝ} (hc : 0 ≤ c) (t : ℝ) :
    Real.exp (2 * t) / Real.exp c ≤ boundedPrice lam r c t ∧
      boundedPrice lam r c t ≤ Real.exp (2 * t) * Real.exp c := by
  unfold boundedPrice
  rw [← Real.exp_sub, ← Real.exp_add]
  constructor <;> refine Real.exp_le_exp.2 ?_
  · linarith [le_max_left (-c) (min (lam * (r - 2 * t)) c)]
  · have : max (-c) (min (lam * (r - 2 * t)) c) ≤ c := max_le (by linarith) (min_le_right _ _)
    linarith

/-! ## The invariant of the program's curve -/

/-- The integrand `A (u - p/u) / (Y + p X)`. -/
noncomputable def integrand (Ls : List Layer) (lam r c t : ℝ) : ℝ :=
  liquidity Ls t * (Real.exp t - boundedPrice lam r c t / Real.exp t) /
    (quoteSide Ls t + boundedPrice lam r c t * baseSide Ls t)

section Integrand

variable (Ls : List Layer) (lam r c : ℝ)

/-- Everything in the integrand except the active liquidity. -/
noncomputable def smooth (t : ℝ) : ℝ :=
  (Real.exp t - boundedPrice lam r c t / Real.exp t) /
    (quoteSide Ls t + boundedPrice lam r c t * baseSide Ls t)

theorem integrand_eq (t : ℝ) : integrand Ls lam r c t = liquidity Ls t * smooth Ls lam r c t := by
  unfold integrand smooth; ring

theorem smooth_cont : Continuous (smooth Ls lam r c) := by
  have h1 := boundedPrice_cont lam r c
  have h2 : Continuous (baseSide Ls) := (layered Ls).X_cont
  have h3 : Continuous (quoteSide Ls) := (layered Ls).Y_cont
  refine Continuous.div ?_ (h3.add (h1.mul h2)) fun t => ?_
  · exact Real.continuous_exp.sub (h1.div Real.continuous_exp fun t => (Real.exp_pos t).ne')
  · have := (layered Ls).X_pos t; have := (layered Ls).Y_pos t; have := boundedPrice_pos lam r c t
    exact (add_pos (by assumption) (mul_pos (by assumption) (by assumption))).ne'

theorem liquidity_facts : Measurable (liquidity Ls) ∧
    (∀ a b, IntervalIntegrable (liquidity Ls) volume a b) ∧
    ∀ t, ContinuousWithinAt (liquidity Ls) (Ioi t) t := by
  unfold liquidity
  induction Ls with
  | nil =>
    simp only [List.map_nil, List.sum_nil]
    exact ⟨measurable_const, fun a b => intervalIntegrable_const, fun t => continuousWithinAt_const⟩
  | cons L Ls ih =>
    simp only [List.map_cons, List.sum_cons]
    obtain ⟨h1, h2, h3⟩ := ih
    have e : (fun t => 1 + (L.w * L.active t + (Ls.map fun L => L.w * L.active t).sum)) =
        fun t => L.w * L.active t + (1 + (Ls.map fun L => L.w * L.active t).sum) := by
      funext t; ring
    rw [e]
    exact ⟨(L.active_measurable.const_mul _).add h1,
      fun a b => ((L.active_integrable a b).const_mul _).add (h2 a b),
      fun t => (continuousWithinAt_const.mul (L.active_rightCont t)).add (h3 t)⟩

theorem integrand_integrable (a b : ℝ) : IntervalIntegrable (integrand Ls lam r c) volume a b := by
  rw [show integrand Ls lam r c = _ from funext (integrand_eq Ls lam r c)]
  exact ((liquidity_facts Ls).2.1 a b).mul_continuousOn (smooth_cont Ls lam r c).continuousOn

/-- The curve and price rule of the program. -/
noncomputable def programCurve : Guided where
  toNative := layered Ls
  P := boundedPrice lam r c
  P_pos := boundedPrice_pos lam r c
  H t := ∫ s in (0 : ℝ)..t, integrand Ls lam r c s
  H_cont := intervalIntegral.continuous_primitive (integrand_integrable Ls lam r c) 0
  H_deriv t := by
    have hm : Measurable (integrand Ls lam r c) := by
      rw [show integrand Ls lam r c = _ from funext (integrand_eq Ls lam r c)]
      exact (liquidity_facts Ls).1.mul (smooth_cont Ls lam r c).measurable
    have hr : ContinuousWithinAt (integrand Ls lam r c) (Ioi t) t := by
      rw [show integrand Ls lam r c = _ from funext (integrand_eq Ls lam r c)]
      exact ((liquidity_facts Ls).2.2 t).mul (smooth_cont Ls lam r c).continuousWithinAt
    exact intervalIntegral.integral_hasDerivWithinAt_right (integrand_integrable Ls lam r c 0 t)
      hm.stronglyMeasurable.stronglyMeasurableAtFilter hr

theorem programCurve_H (s t : ℝ) :
    (programCurve Ls lam r c).H t - (programCurve Ls lam r c).H s = ∫ v in s..t, integrand Ls lam r c v :=
  intervalIntegral.integral_interval_sub_left (integrand_integrable Ls lam r c 0 t)
    (integrand_integrable Ls lam r c 0 s)

/-- `max_h`: the integrand is at most the total liquidity. -/
theorem integrand_bound (t : ℝ) : |integrand Ls lam r c t| ≤ 1 + (Ls.map fun L => L.w).sum := by
  have hP := boundedPrice_pos lam r c t
  have he := Real.exp_pos t
  have hA : 0 < liquidity Ls t := (layered Ls).A_pos t
  have hA2 : liquidity Ls t ≤ 1 + (Ls.map fun L => L.w).sum := by
    unfold liquidity
    have : (Ls.map fun L => L.w * L.active t).sum ≤ (Ls.map fun L => L.w).sum :=
      List.sum_le_sum fun L _ => mul_le_of_le_one_right L.w_nonneg (L.active_bounds t).2
    linarith
  have hY : Real.exp t ≤ quoteSide Ls t := le_add_of_nonneg_right (sum_nonneg_map fun L => L.y_nonneg t)
  have hX : 1 / Real.exp t ≤ baseSide Ls t := by
    rw [one_div, ← Real.exp_neg]
    exact le_add_of_nonneg_right (sum_nonneg_map fun L => L.x_nonneg t)
  have hden : Real.exp t + boundedPrice lam r c t / Real.exp t ≤
      quoteSide Ls t + boundedPrice lam r c t * baseSide Ls t := by
    rw [div_eq_mul_one_div]; gcongr
  have hq : 0 < boundedPrice lam r c t / Real.exp t := by positivity
  have hd0 : 0 < quoteSide Ls t + boundedPrice lam r c t * baseSide Ls t := by linarith
  refine le_trans ?_ hA2
  unfold integrand
  rw [abs_div, abs_of_pos hd0, div_le_iff₀ hd0, abs_mul, abs_of_pos hA]
  gcongr
  refine le_trans ?_ hden
  rw [abs_le]; constructor <;> linarith

end Integrand

end Oracle

end Dusk
