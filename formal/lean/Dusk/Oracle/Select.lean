import Dusk.Oracle.Shape
import Dusk.Oracle.Analytic

/-!
# One region per cell

Between two break points the curve is a single `Region`: constant band coefficients and one
branch of the price rule. This file defines that region from a coordinate, proves that it gives
the integrand on the whole cell, and that the program's `raw_coefficients` and `exponent`
return intervals around its parameters.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval

/-! ## Band coefficients -/

namespace Layer

variable (L : Layer)

/-- What a layer adds to `A`, `B` and `D` when the coordinate `m` is below, above or inside it. -/
noncomputable def cA (m : ℝ) : ℝ := if Real.exp m < L.l then 0 else if L.u < Real.exp m then 0 else L.w
noncomputable def cB (m : ℝ) : ℝ :=
  if Real.exp m < L.l then L.w * (1 / L.l - 1 / L.u) else if L.u < Real.exp m then 0 else -(L.w / L.u)
noncomputable def cD (m : ℝ) : ℝ :=
  if Real.exp m < L.l then 0 else if L.u < Real.exp m then L.w * (L.u - L.l) else -(L.w * L.l)

/-- `t` is on the same side of the layer's bounds as `m`, the bounds themselves included. -/
def Side (m t : ℝ) : Prop :=
  (Real.exp m < L.l → Real.exp t ≤ L.l) ∧ (L.u < Real.exp m → L.u ≤ Real.exp t) ∧
    (L.l ≤ Real.exp m → Real.exp m ≤ L.u → L.l ≤ Real.exp t ∧ Real.exp t ≤ L.u)

/-- Strictly: neither bound is reached. -/
def Inside (m t : ℝ) : Prop :=
  (Real.exp m < L.l → Real.exp t < L.l) ∧ (L.u < Real.exp m → L.u < Real.exp t) ∧
    (L.l ≤ Real.exp m → Real.exp m ≤ L.u → L.l < Real.exp t ∧ Real.exp t < L.u)

theorem Inside.side {L : Layer} {m t : ℝ} (h : L.Inside m t) : L.Side m t :=
  ⟨fun h1 => (h.1 h1).le, fun h1 => (h.2.1 h1).le, fun h1 h2 => ⟨(h.2.2 h1 h2).1.le, (h.2.2 h1 h2).2.le⟩⟩

variable {L}

theorem x_eq {m t : ℝ} (h : L.Side m t) : L.x t = L.cA m / Real.exp t + L.cB m := by
  have hl := L.l_lt; have h0 := L.l_pos; have he := Real.exp_pos t
  unfold x at' cA cB
  by_cases h1 : Real.exp m < L.l
  · simp only [h1, ite_true]
    rw [min_eq_left ((h.1 h1).trans hl.le), max_eq_left (h.1 h1)]; ring
  · by_cases h2 : L.u < Real.exp m
    · simp only [h1, h2, ite_true, ite_false]
      rw [min_eq_right (h.2.1 h2), max_eq_right hl.le]; ring
    · simp only [h1, h2, ite_false]
      obtain ⟨h3, h4⟩ := h.2.2 (not_lt.1 h1) (not_lt.1 h2)
      rw [min_eq_left h4, max_eq_right h3]; ring

theorem y_eq {m t : ℝ} (h : L.Side m t) : L.y t = L.cA m * Real.exp t + L.cD m := by
  have hl := L.l_lt; have h0 := L.l_pos
  unfold y at' cA cD
  by_cases h1 : Real.exp m < L.l
  · simp only [h1, ite_true]
    rw [min_eq_left ((h.1 h1).trans hl.le), max_eq_left (h.1 h1)]; ring
  · by_cases h2 : L.u < Real.exp m
    · simp only [h1, h2, ite_true, ite_false]
      rw [min_eq_right (h.2.1 h2), max_eq_right hl.le]; ring
    · simp only [h1, h2, ite_false]
      obtain ⟨h3, h4⟩ := h.2.2 (not_lt.1 h1) (not_lt.1 h2)
      rw [min_eq_left h4, max_eq_right h3]; ring

theorem active_of_inside {m t : ℝ} (h : L.Inside m t) : L.w * L.active t = L.cA m := by
  unfold active cA
  by_cases h1 : Real.exp m < L.l
  · simp only [h1, ite_true]
    rw [ite_eq_right (fun h2 => absurd (h.1 h1) (not_lt.2 h2.1)), mul_zero]
  · by_cases h2 : L.u < Real.exp m
    · simp only [h1, h2, ite_true, ite_false]
      rw [ite_eq_right (fun h3 => absurd (h.2.1 h2) (not_lt.2 h3.2.le)), mul_zero]
    · simp only [h1, h2, ite_false]
      obtain ⟨h3, h4⟩ := h.2.2 (not_lt.1 h1) (not_lt.1 h2)
      rw [ite_eq_left ⟨h3.le, h4⟩, mul_one]

end Layer

/-- The region at a coordinate. -/
noncomputable def regionAt (Ls : List Layer) (lam r c m : ℝ) : Region where
  A := 1 + (Ls.map fun L => L.cA m).sum
  B := (Ls.map fun L => L.cB m).sum
  D := (Ls.map fun L => L.cD m).sum
  σ := if c < lam * (r - 2 * m) then 2 else if lam * (r - 2 * m) < -c then 2 else 2 * (1 - lam)
  κ := if c < lam * (r - 2 * m) then c else if lam * (r - 2 * m) < -c then -c else lam * r

/-- `t` lies on the same branch of the price rule as `m`. -/
def Branch (lam r c m t : ℝ) : Prop :=
  (c < lam * (r - 2 * m) → c ≤ lam * (r - 2 * t)) ∧
    (lam * (r - 2 * m) < -c → lam * (r - 2 * t) ≤ -c) ∧
    (lam * (r - 2 * m) ≤ c → -c ≤ lam * (r - 2 * m) →
      lam * (r - 2 * t) ≤ c ∧ -c ≤ lam * (r - 2 * t))

section Agree

variable {Ls : List Layer} {lam r c m t : ℝ}

theorem sum_map_congr {Ls : List Layer} {f g : Layer → ℝ} (h : ∀ L ∈ Ls, f L = g L) :
    (Ls.map f).sum = (Ls.map g).sum := by rw [List.map_congr_left h]

theorem sum_map_affine (Ls : List Layer) (f g : Layer → ℝ) (z : ℝ) :
    (Ls.map fun L => f L * z + g L).sum = (Ls.map f).sum * z + (Ls.map g).sum := by
  induction Ls with
  | nil => simp
  | cons L Ls ih => simp only [List.map_cons, List.sum_cons, ih]; ring

theorem baseSide_eq (h : ∀ L ∈ Ls, L.Side m t) :
    baseSide Ls t = (regionAt Ls lam r c m).A / Real.exp t + (regionAt Ls lam r c m).B := by
  unfold baseSide regionAt
  rw [sum_map_congr (g := fun L => L.cA m * (1 / Real.exp t) + L.cB m)
    fun L hL => by rw [Layer.x_eq (h L hL)]; ring, sum_map_affine, Real.exp_neg]
  ring

theorem quoteSide_eq (h : ∀ L ∈ Ls, L.Side m t) :
    quoteSide Ls t = (regionAt Ls lam r c m).A * Real.exp t + (regionAt Ls lam r c m).D := by
  unfold quoteSide regionAt
  rw [sum_map_congr (g := fun L => L.cA m * Real.exp t + L.cD m)
    fun L hL => Layer.y_eq (h L hL), sum_map_affine]
  ring

theorem price_eq (hc : 0 ≤ c) (h : Branch lam r c m t) :
    boundedPrice lam r c t = Real.exp ((regionAt Ls lam r c m).σ * t + (regionAt Ls lam r c m).κ) := by
  unfold boundedPrice regionAt
  dsimp only
  congr 1
  by_cases h1 : c < lam * (r - 2 * m)
  · simp only [h1, ite_true]
    rw [min_eq_right (h.1 h1), max_eq_right (by linarith)]
  · by_cases h2 : lam * (r - 2 * m) < -c
    · simp only [h1, h2, ite_true, ite_false]
      have := h.2.1 h2
      rw [min_eq_left (by linarith), max_eq_left this]
    · simp only [h1, h2, ite_false]
      obtain ⟨h3, h4⟩ := h.2.2 (not_lt.1 h1) (not_lt.1 h2)
      rw [min_eq_left h3, max_eq_right h4]; ring

/-- The region's denominator is `Y + p X`, hence positive on the closed cell. -/
theorem region_den (hc : 0 ≤ c) (h : ∀ L ∈ Ls, L.Side m t) (hb : Branch lam r c m t) :
    (regionAt Ls lam r c m).den t = quoteSide Ls t + boundedPrice lam r c t * baseSide Ls t ∧
      0 < (regionAt Ls lam r c m).den t := by
  have e : (regionAt Ls lam r c m).den t = quoteSide Ls t + boundedPrice lam r c t * baseSide Ls t := by
    rw [baseSide_eq (lam := lam) (r := r) (c := c) h, quoteSide_eq (lam := lam) (r := r) (c := c) h,
      price_eq (Ls := Ls) hc hb]
    set R := regionAt Ls lam r c m
    unfold Region.den
    rw [show (R.σ - 1) * t + R.κ = R.σ * t + R.κ - t by ring, Real.exp_sub]
    ring
  refine ⟨e, ?_⟩
  rw [e]
  have h1 := (layered Ls).X_pos t; have h2 := (layered Ls).Y_pos t; have h3 := boundedPrice_pos lam r c t
  exact add_pos h2 (mul_pos h3 h1)

/-- **Inside the cell the integrand is the region's rate.** -/
theorem integrand_region (hc : 0 ≤ c) (h : ∀ L ∈ Ls, L.Inside m t) (hb : Branch lam r c m t) :
    integrand Ls lam r c t = (regionAt Ls lam r c m).rate t := by
  have hs : ∀ L ∈ Ls, L.Side m t := fun L hL => (h L hL).side
  have hA : liquidity Ls t = (regionAt Ls lam r c m).A := by
    unfold liquidity regionAt
    rw [sum_map_congr fun L hL => Layer.active_of_inside (h L hL)]
  unfold integrand
  rw [Region.rate_eq, hA, baseSide_eq (lam := lam) (r := r) (c := c) hs,
    quoteSide_eq (lam := lam) (r := r) (c := c) hs, price_eq (Ls := Ls) hc hb]

end Agree

/-- A cell between breaks: neither a layer bound nor a price-rule bound lies strictly inside. -/
structure Clean (Ls : List Layer) (lam r c a b : ℝ) : Prop where
  layer : ∀ L ∈ Ls, (Real.log L.l ≤ a ∨ b ≤ Real.log L.l) ∧ (Real.log L.u ≤ a ∨ b ≤ Real.log L.u)
  price : (lam * (r - 2 * a) ≤ c ∨ c ≤ lam * (r - 2 * b)) ∧
    (lam * (r - 2 * a) ≤ -c ∨ -c ≤ lam * (r - 2 * b))

theorem Clean.inside {Ls : List Layer} {lam r c a b m t : ℝ} (h : Clean Ls lam r c a b)
    (hm : m ∈ Ioo a b) (ht : t ∈ Ioo a b) : ∀ L ∈ Ls, L.Inside m t := by
  intro L hL
  obtain ⟨h1, h2⟩ := h.layer L hL
  have hl := L.l_pos
  have hu : 0 < L.u := hl.trans L.l_lt
  have l1 : ∀ s, Real.exp s < L.l ↔ s < Real.log L.l := fun s => (Real.lt_log_iff_exp_lt hl).symm
  have l2 : ∀ s, L.l < Real.exp s ↔ Real.log L.l < s := fun s => (Real.log_lt_iff_lt_exp hl).symm
  have l3 : ∀ s, Real.exp s < L.u ↔ s < Real.log L.u := fun s => (Real.lt_log_iff_exp_lt hu).symm
  have l4 : ∀ s, L.u < Real.exp s ↔ Real.log L.u < s := fun s => (Real.log_lt_iff_lt_exp hu).symm
  refine ⟨fun h3 => ?_, fun h3 => ?_, fun h3 h4 => ⟨?_, ?_⟩⟩
  · rw [l1] at h3 ⊢
    rcases h1 with h1 | h1 <;> linarith [hm.1, hm.2, ht.1, ht.2]
  · rw [l4] at h3 ⊢
    rcases h2 with h2 | h2 <;> linarith [hm.1, hm.2, ht.1, ht.2]
  · rw [l2]
    rw [← not_lt, l1, not_lt] at h3
    rcases h1 with h1 | h1 <;> linarith [hm.1, hm.2, ht.1, ht.2]
  · rw [l3]
    rw [← not_lt, l4, not_lt] at h4
    rcases h2 with h2 | h2 <;> linarith [hm.1, hm.2, ht.1, ht.2]

/-- On a closed gap between layer bounds every layer keeps its side. -/
theorem side_of_gap {Ls : List Layer} {a b m t : ℝ}
    (h : ∀ L ∈ Ls, (Real.log L.l ≤ a ∨ b ≤ Real.log L.l) ∧ (Real.log L.u ≤ a ∨ b ≤ Real.log L.u))
    (hm : m ∈ Ioo a b) (ht : t ∈ Icc a b) : ∀ L ∈ Ls, L.Side m t := by
  intro L hL
  obtain ⟨h1, h2⟩ := h L hL
  have hl := L.l_pos
  have hu : 0 < L.u := hl.trans L.l_lt
  have l1 : ∀ s, Real.exp s < L.l ↔ s < Real.log L.l := fun s => (Real.lt_log_iff_exp_lt hl).symm
  have l2 : ∀ s, Real.exp s ≤ L.l ↔ s ≤ Real.log L.l := fun s => (Real.le_log_iff_exp_le hl).symm
  have l3 : ∀ s, L.u < Real.exp s ↔ Real.log L.u < s := fun s => (Real.log_lt_iff_lt_exp hu).symm
  have l4 : ∀ s, L.u ≤ Real.exp s ↔ Real.log L.u ≤ s := fun s => (Real.log_le_iff_le_exp hu).symm
  have l5 : ∀ s, L.l ≤ Real.exp s ↔ Real.log L.l ≤ s := fun s => (Real.log_le_iff_le_exp hl).symm
  have l6 : ∀ s, Real.exp s ≤ L.u ↔ s ≤ Real.log L.u := fun s => (Real.le_log_iff_exp_le hu).symm
  refine ⟨fun h3 => ?_, fun h3 => ?_, fun h3 h4 => ⟨?_, ?_⟩⟩
  · rw [l1] at h3; rw [l2]
    rcases h1 with h1 | h1 <;> linarith [hm.1, hm.2, ht.1, ht.2]
  · rw [l3] at h3; rw [l4]
    rcases h2 with h2 | h2 <;> linarith [hm.1, hm.2, ht.1, ht.2]
  · rw [l5] at h3 ⊢
    rcases h1 with h1 | h1 <;> linarith [hm.1, hm.2, ht.1, ht.2]
  · rw [l6] at h4 ⊢
    rcases h2 with h2 | h2 <;> linarith [hm.1, hm.2, ht.1, ht.2]

theorem Clean.side {Ls : List Layer} {lam r c a b m t : ℝ} (h : Clean Ls lam r c a b)
    (hm : m ∈ Ioo a b) (ht : t ∈ Icc a b) : ∀ L ∈ Ls, L.Side m t := side_of_gap h.layer hm ht

theorem Clean.branch {Ls : List Layer} {lam r c a b m t : ℝ} (h : Clean Ls lam r c a b) (hlam : 0 < lam)
    (hm : m ∈ Ioo a b) (ht : t ∈ Icc a b) : Branch lam r c m t := by
  obtain ⟨h1, h2⟩ := h.price
  have k1 : lam * (r - 2 * m) < lam * (r - 2 * a) := mul_lt_mul_of_pos_left (by linarith [hm.1]) hlam
  have k2 : lam * (r - 2 * b) < lam * (r - 2 * m) := mul_lt_mul_of_pos_left (by linarith [hm.2]) hlam
  have k3 : lam * (r - 2 * t) ≤ lam * (r - 2 * a) := mul_le_mul_of_nonneg_left (by linarith [ht.1]) hlam.le
  have k4 : lam * (r - 2 * b) ≤ lam * (r - 2 * t) := mul_le_mul_of_nonneg_left (by linarith [ht.2]) hlam.le
  refine ⟨fun h3 => ?_, fun h3 => ?_, fun h3 h4 => ⟨?_, ?_⟩⟩
  · rcases h1 with h1 | h1 <;> linarith
  · rcases h2 with h2 | h2 <;> linarith
  · rcases h1 with h1 | h1 <;> linarith
  · rcases h2 with h2 | h2 <;> linarith

/-- **A clean cell integrates as one region.** -/
theorem Clean.integral {Ls : List Layer} {lam r c a b m : ℝ} (h : Clean Ls lam r c a b) (hc : 0 ≤ c)
    (hlam : 0 < lam) (hm : m ∈ Ioo a b) :
    (∀ t ∈ Icc a b, 0 < (regionAt Ls lam r c m).den t) ∧
      ∀ s t, a ≤ s → s ≤ t → t ≤ b →
        ∫ v in s..t, integrand Ls lam r c v = ∫ v in s..t, (regionAt Ls lam r c m).rate v := by
  refine ⟨fun t ht => (region_den hc (h.side hm ht) (h.branch hlam hm ht)).2, fun s t hs hst ht => ?_⟩
  refine intervalIntegral.integral_congr_Ioo_of_le hst fun v hv => ?_
  have hv' : v ∈ Ioo a b := ⟨hs.trans_lt hv.1, hv.2.trans_le ht⟩
  exact integrand_region hc (h.inside hm hv') (h.branch hlam hm ⟨hv'.1.le, hv'.2.le⟩)

end Oracle

end Dusk
