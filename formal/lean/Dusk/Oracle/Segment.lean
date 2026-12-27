import Dusk.Oracle.Invariant

/-!
# Two nearby points

For reserves that moved by less than a thousandth, `invariant_delta_bounds` skips the
quadrature. It bounds the gain by bounding `(Δy + P Δx) / (y + P x)` over the straight segment
between the points. This file proves that bound for the exact gain.
-/

namespace Dusk

namespace Oracle

namespace Guided

open Set

variable {G : Guided}

/-- The rate of gain along the segment from `p` to `q`, at a point `s` of the way. -/
noncomputable def slopeAt (p q : G.Point) (s t : ℝ) : ℝ :=
  ((q.y - p.y) + G.P t * (q.x - p.x)) / ((p.y + s * (q.y - p.y)) + G.P t * (p.x + s * (q.x - p.x)))

theorem slopeAt_swap (p q : G.Point) (s t : ℝ) : slopeAt q p s t = -slopeAt p q (1 - s) t := by
  unfold slopeAt
  rw [← neg_div]
  congr 1 <;> ring

theorem between_pos {a b s : ℝ} (ha : 0 < a) (hb : 0 < b) (h : s ∈ Icc (0 : ℝ) 1) :
    0 < a + s * (b - a) := by
  rw [show a + s * (b - a) = (1 - s) * a + s * b by ring]
  rcases h.2.lt_or_eq with h1 | h1
  · have := mul_pos (sub_pos.2 h1) ha; have := mul_nonneg h.1 hb.le; linarith
  · rw [h1]; linarith

/-- The bound when the coordinate rises along the segment. -/
theorem segment_rising {p q : G.Point} {m M : ℝ} (hlt : p.t < q.t)
    (h : ∀ s ∈ Icc (0 : ℝ) 1, ∀ t ∈ Icc p.t q.t, m ≤ slopeAt p q s t ∧ slopeAt p q s t ≤ M) :
    m ≤ gain p q ∧ gain p q ≤ M := by
  obtain ⟨x0, hx0⟩ : ∃ x0, p.x = x0 := ⟨_, rfl⟩
  obtain ⟨x1, hx1⟩ : ∃ x1, q.x = x1 := ⟨_, rfl⟩
  have p0 : 0 < x0 := hx0 ▸ p.x_pos
  have p1 : 0 < x1 := hx1 ▸ q.x_pos
  have ey0 : p.y = G.R p.t * x0 := by rw [p.on, hx0]
  have ey1 : q.y = G.R q.t * x1 := by rw [q.on, hx1]
  -- `s t` is where the ray at coordinate `t` meets the segment.
  let D : ℝ → ℝ := fun t => G.R t * (x1 - x0) - (q.y - p.y)
  let s : ℝ → ℝ := fun t => (p.y - G.R t * x0) / D t
  have hRlt : G.R p.t < G.R q.t := G.R_strictMono hlt
  have hD : ∀ t ∈ Icc p.t q.t, D t < 0 := by
    intro t ht
    have a1 : G.R p.t ≤ G.R t := G.R_strictMono.monotone ht.1
    have a2 : G.R t ≤ G.R q.t := G.R_strictMono.monotone ht.2
    have e : D t = -(x1 * (G.R q.t - G.R t) + x0 * (G.R t - G.R p.t)) := by
      simp only [D, ey0, ey1]; ring
    rw [e, neg_lt_zero]
    rcases a1.lt_or_eq with a1 | a1
    · have := mul_pos p0 (sub_pos.2 a1)
      have := mul_nonneg p1.le (sub_nonneg.2 a2)
      linarith
    · rw [← a1]; have := mul_pos p1 (sub_pos.2 hRlt); linarith
  have hs : ∀ t ∈ Icc p.t q.t, s t ∈ Icc (0 : ℝ) 1 := by
    intro t ht
    have a1 : G.R p.t ≤ G.R t := G.R_strictMono.monotone ht.1
    have a2 : G.R t ≤ G.R q.t := G.R_strictMono.monotone ht.2
    have hDt := hD t ht
    constructor
    · refine div_nonneg_of_nonpos ?_ hDt.le
      rw [ey0]; nlinarith
    · rw [div_le_one_of_neg hDt]
      simp only [D, ey0, ey1]; nlinarith
  have hxs : ∀ t ∈ Icc p.t q.t, 0 < x0 + s t * (x1 - x0) := by
    exact fun t ht => between_pos p0 p1 (hs t ht)
  have hon : ∀ t ∈ Icc p.t q.t, p.y + s t * (q.y - p.y) = G.R t * (x0 + s t * (x1 - x0)) := by
    intro t ht
    have : s t * D t = p.y - G.R t * x0 := div_mul_cancel₀ _ (hD t ht).ne
    simp only [D] at this
    linear_combination -this
  -- Derivatives.
  let s' : ℝ → ℝ := fun t => -(G.R' t * (x0 + s t * (x1 - x0))) / D t
  have hDd : ∀ t, HasDerivWithinAt D (G.R' t * (x1 - x0)) (Ici t) t := fun t =>
    ((G.R_deriv t).mul_const _).sub_const _
  have hsd : ∀ t ∈ Icc p.t q.t, HasDerivWithinAt s (s' t) (Ici t) t := by
    intro t ht
    have hDt := (hD t ht).ne
    have h1 : HasDerivWithinAt s _ (Ici t) t :=
      (((G.R_deriv t).mul_const x0).const_sub p.y).div (hDd t) hDt
    refine h1.congr_deriv ?_
    have : s t * D t = p.y - G.R t * x0 := div_mul_cancel₀ _ hDt
    simp only [s']
    rw [← this]
    field_simp
    ring
  have hsc : ContinuousOn s (Icc p.t q.t) := by
    refine ContinuousOn.div (by have := G.R_cont; fun_prop) (by have := G.R_cont; fun_prop) ?_
    exact fun t ht => (hD t ht).ne
  let f : ℝ → ℝ := fun t => Real.log (x0 + s t * (x1 - x0)) + G.Φ t
  have hfc : ContinuousOn f (Icc p.t q.t) :=
    ((continuousOn_const.add (hsc.mul continuousOn_const)).log fun t ht => (hxs t ht).ne').add
      G.Φ_cont.continuousOn
  have hs'pos : ∀ t ∈ Icc p.t q.t, 0 ≤ s' t := by
    intro t ht
    have := mul_pos (G.R'_pos t) (hxs t ht)
    exact div_nonneg_of_nonpos (by linarith) (hD t ht).le
  have hfd : ∀ t ∈ Icc p.t q.t, HasDerivWithinAt f (s' t * slopeAt p q (s t) t) (Ici t) t := by
    intro t ht
    have hx := hxs t ht
    have h1 : HasDerivWithinAt f _ (Ici t) t :=
      ((((hsd t ht).mul_const (x1 - x0)).const_add x0).log hx.ne').add (G.Φ_deriv t)
    refine h1.congr_deriv ?_
    unfold slopeAt
    rw [hon t ht, hx0, hx1]
    have hP := G.P_pos t; have hR := G.R_pos t
    have e : G.R t * (x0 + s t * (x1 - x0)) + G.P t * (x0 + s t * (x1 - x0)) =
        (G.P t + G.R t) * (x0 + s t * (x1 - x0)) := by ring
    rw [e]
    have hPR : G.P t + G.R t ≠ 0 := by positivity
    have hDt := (hD t ht).ne
    have hR' : G.R' t * (x0 + s t * (x1 - x0)) = -(s' t * D t) := by
      simp only [s']; rw [div_mul_cancel₀ _ hDt]; ring
    rw [div_add_div _ _ hx.ne' hPR, ← mul_div_assoc, mul_comm (x0 + s t * (x1 - x0)) (G.P t + G.R t)]
    congr 1
    rw [mul_comm (x0 + s t * (x1 - x0)) (G.R' t), hR']
    simp only [D]; ring
  -- Endpoints.
  have s0 : s p.t = 0 := by simp only [s, ey0, sub_self, zero_div]
  have s1 : s q.t = 1 := by
    have hDt := (hD q.t ⟨hlt.le, le_rfl⟩).ne
    simp only [s]
    rw [div_eq_one_iff_eq hDt]
    simp only [D, ey1]; ring
  have hf0 : f p.t = p.U := by simp only [f, s0, Point.U, hx0]; simp
  have hf1 : f q.t = q.U := by simp only [f, s1, Point.U, hx1]; simp
  constructor
  · have := le_of_right_deriv (f := fun t => f t - m * s t)
      (f' := fun t => s' t * slopeAt p q (s t) t - m * s' t) hlt.le
      (hfc.sub (continuousOn_const.mul hsc))
      (fun t ht => (hfd t ⟨ht.1, ht.2.le⟩).sub ((hsd t ⟨ht.1, ht.2.le⟩).const_mul m))
      (fun t ht => by
        have ht' : t ∈ Icc p.t q.t := ⟨ht.1, ht.2.le⟩
        nlinarith [(h (s t) (hs t ht') t ht').1, hs'pos t ht'])
    rw [hf0, hf1, s0, s1] at this
    unfold gain; linarith
  · have := le_of_right_deriv (f := fun t => M * s t - f t)
      (f' := fun t => M * s' t - s' t * slopeAt p q (s t) t) hlt.le
      ((continuousOn_const.mul hsc).sub hfc)
      (fun t ht => ((hsd t ⟨ht.1, ht.2.le⟩).const_mul M).sub (hfd t ⟨ht.1, ht.2.le⟩))
      (fun t ht => by
        have ht' : t ∈ Icc p.t q.t := ⟨ht.1, ht.2.le⟩
        nlinarith [(h (s t) (hs t ht') t ht').2, hs'pos t ht'])
    rw [hf0, hf1, s0, s1] at this
    unfold gain; linarith

/-- The bound when both points have one coordinate. -/
theorem segment_level {p q : G.Point} {m M : ℝ} (heq : p.t = q.t)
    (h : ∀ s ∈ Icc (0 : ℝ) 1, m ≤ slopeAt p q s p.t ∧ slopeAt p q s p.t ≤ M) :
    m ≤ gain p q ∧ gain p q ≤ M := by
  have p0 := p.x_pos; have p1 := q.x_pos
  have hx : ∀ s ∈ Icc (0 : ℝ) 1, 0 < p.x + s * (q.x - p.x) := fun s hs => between_pos p0 p1 hs
  have hslope : ∀ s ∈ Icc (0 : ℝ) 1, slopeAt p q s p.t = (q.x - p.x) / (p.x + s * (q.x - p.x)) := by
    intro s hs
    have h1 := hx s hs
    have hP := G.P_pos p.t; have hR := G.R_pos p.t
    unfold slopeAt
    rw [q.on, p.on, ← heq]
    rw [show G.R p.t * q.x - G.R p.t * p.x + G.P p.t * (q.x - p.x) =
        (G.R p.t + G.P p.t) * (q.x - p.x) by ring,
      show G.R p.t * p.x + s * (G.R p.t * q.x - G.R p.t * p.x) + G.P p.t * (p.x + s * (q.x - p.x)) =
        (G.R p.t + G.P p.t) * (p.x + s * (q.x - p.x)) by ring]
    exact mul_div_mul_left _ _ (by positivity)
  have hc : ContinuousOn (fun s => Real.log (p.x + s * (q.x - p.x))) (Icc 0 1) :=
    ContinuousOn.log (by fun_prop) fun s hs => (hx s hs).ne'
  have hd : ∀ s ∈ Ico (0 : ℝ) 1, HasDerivWithinAt (fun s => Real.log (p.x + s * (q.x - p.x)))
      (slopeAt p q s p.t) (Ici s) s := by
    intro s hs
    have hs' : s ∈ Icc (0 : ℝ) 1 := ⟨hs.1, hs.2.le⟩
    rw [hslope s hs']
    have h1 : HasDerivAt (fun s => p.x + s * (q.x - p.x)) (1 * (q.x - p.x)) s :=
      ((hasDerivAt_id s).mul_const _).const_add _
    rw [one_mul] at h1
    exact (h1.log (hx s hs').ne').hasDerivWithinAt
  have hg : gain p q = Real.log q.x - Real.log p.x := by unfold gain Point.U; rw [heq]; ring
  constructor
  · have := le_of_right_deriv (f := fun s => Real.log (p.x + s * (q.x - p.x)) - m * s)
      (f' := fun s => slopeAt p q s p.t - m * 1) zero_le_one (hc.sub (by fun_prop))
      (fun s hs => (hd s hs).sub ((hasDerivWithinAt_id s _).const_mul m))
      (fun s hs => by have := (h s ⟨hs.1, hs.2.le⟩).1; linarith)
    simp at this
    rw [hg]; linarith
  · have := le_of_right_deriv (f := fun s => M * s - Real.log (p.x + s * (q.x - p.x)))
      (f' := fun s => M * 1 - slopeAt p q s p.t) zero_le_one ((by fun_prop : ContinuousOn _ _).sub hc)
      (fun s hs => ((hasDerivWithinAt_id s _).const_mul M).sub (hd s hs))
      (fun s hs => by have := (h s ⟨hs.1, hs.2.le⟩).2; linarith)
    simp at this
    rw [hg]; linarith

/-- **The nearby bound.** The exact gain lies between any bounds on the segment's slope. -/
theorem segment_gain {p q : G.Point} {m M : ℝ}
    (h : ∀ s ∈ Icc (0 : ℝ) 1, ∀ t ∈ uIcc p.t q.t, m ≤ slopeAt p q s t ∧ slopeAt p q s t ≤ M) :
    m ≤ gain p q ∧ gain p q ≤ M := by
  rcases lt_trichotomy p.t q.t with hlt | heq | hlt
  · exact segment_rising hlt (by rwa [uIcc_of_le hlt.le] at h)
  · exact segment_level heq fun s hs => h s hs _ left_mem_uIcc
  · have := segment_rising (p := q) (q := p) (m := -M) (M := -m) hlt (fun s hs t ht => by
      rw [slopeAt_swap]
      have := h (1 - s) ⟨by linarith [hs.2], by linarith [hs.1]⟩ t (by rwa [uIcc_of_ge hlt.le])
      constructor <;> linarith [this.1, this.2])
    have e : gain p q = -gain q p := by unfold gain; ring
    rw [e]; constructor <;> linarith [this.1, this.2]

end Guided

end Oracle

end Dusk
