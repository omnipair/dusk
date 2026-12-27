import Mathlib.Analysis.Calculus.MeanValue
import Mathlib.Analysis.SpecialFunctions.Log.Deriv
import Mathlib.MeasureTheory.Integral.IntervalIntegral.FundThmCalculus

/-!
# What the oracle-guided invariant means

An oracle-guided swap is accepted when `U(end) ≥ U(start)`, where

`U(x, y) = ln x + Φ(t)`, `t` is the coordinate with `y / x = Y(t) / X(t)`, and
`Φ' = -(ln X)' + A (u - p/u) / (Y + p X)`.

This file proves what that buys. Along a level curve of `U` the marginal price is exactly the
bounded oracle price `p`. An accepted endpoint is a point of the level curve scaled up by
`e^gain`. Gains add up over any sequence of swaps, and no sequence with a nonnegative total
gain can lower one reserve without raising the other: no round trip takes anything out.

The native curve enters only through the properties in `Native`; `Oracle.Shape` proves them for
the program's layered curve.
-/

namespace Dusk

namespace Oracle

open Set

/-! ## Functions with a right derivative -/

theorem le_of_right_deriv {f f' : ℝ → ℝ} {a b : ℝ} (hab : a ≤ b) (hf : ContinuousOn f (Icc a b))
    (hf' : ∀ t ∈ Ico a b, HasDerivWithinAt f (f' t) (Ici t) t) (h0 : ∀ t ∈ Ico a b, 0 ≤ f' t) :
    f a ≤ f b :=
  image_le_of_deriv_right_le_deriv_boundary (f := fun _ => f a) (f' := fun _ => 0) (B := f) (B' := f')
    continuousOn_const (fun t _ => hasDerivWithinAt_const t _ _) le_rfl hf hf' h0 ⟨hab, le_rfl⟩

theorem lt_of_right_deriv {f f' : ℝ → ℝ} {a b : ℝ} (hab : a < b) (hf : ContinuousOn f (Icc a b))
    (hf' : ∀ t ∈ Ico a b, HasDerivWithinAt f (f' t) (Ici t) t) (h0 : ∀ t ∈ Ico a b, 0 < f' t) :
    f a < f b := by
  have hmono : ∀ s ∈ Icc a b, f a ≤ f s ∧ f s ≤ f b := by
    intro s hs
    exact ⟨le_of_right_deriv hs.1 (hf.mono (Icc_subset_Icc le_rfl hs.2))
        (fun t ht => hf' t ⟨ht.1, ht.2.trans_le hs.2⟩) (fun t ht => (h0 t ⟨ht.1, ht.2.trans_le hs.2⟩).le),
      le_of_right_deriv hs.2 (hf.mono (Icc_subset_Icc hs.1 le_rfl))
        (fun t ht => hf' t ⟨hs.1.trans ht.1, ht.2⟩) (fun t ht => (h0 t ⟨hs.1.trans ht.1, ht.2⟩).le)⟩
  refine lt_of_le_of_ne (hmono b ⟨hab.le, le_rfl⟩).1 fun heq => ?_
  -- Otherwise `f` is constant on the interval and its right derivative at `a` vanishes.
  have hconst : ∀ s ∈ Icc a b, f s = f a := fun s hs =>
    le_antisymm ((hmono s hs).2.trans heq.symm.le) (hmono s hs).1
  have h1 := (hf' a ⟨le_rfl, hab⟩).mono (Icc_subset_Ici_self : Icc a b ⊆ Ici a)
  have h2 : HasDerivWithinAt f 0 (Icc a b) a :=
    (hasDerivWithinAt_const a (Icc a b) (f a)).congr (fun s hs => hconst s hs) rfl
  have h3 := (uniqueDiffOn_Icc hab a ⟨le_rfl, hab.le⟩).eq_deriv _ h1 h2
  exact (h0 a ⟨le_rfl, hab⟩).ne' h3

/-! ## The invariant -/

/-- What the invariant needs to know about the native curve: reserves `X`, `Y` along the
coordinate `t = ln √price`, moving with active liquidity `A`. -/
structure Native where
  X : ℝ → ℝ
  Y : ℝ → ℝ
  A : ℝ → ℝ
  X_pos : ∀ t, 0 < X t
  Y_pos : ∀ t, 0 < Y t
  A_pos : ∀ t, 0 < A t
  X_cont : Continuous X
  Y_cont : Continuous Y
  X_deriv : ∀ t, HasDerivWithinAt X (-(A t * Real.exp (-t))) (Ici t) t
  Y_deriv : ∀ t, HasDerivWithinAt Y (A t * Real.exp t) (Ici t) t

/-- A native curve with a price rule, both normalized to center price one. `h` integrates the
departure of the invariant from the native one. -/
structure Guided extends Native where
  P : ℝ → ℝ
  P_pos : ∀ t, 0 < P t
  H : ℝ → ℝ
  H_cont : Continuous H
  H_deriv : ∀ t, HasDerivWithinAt H
    (A t * (Real.exp t - P t / Real.exp t) / (Y t + P t * X t)) (Ici t) t

namespace Guided

variable (G : Guided)

/-- Quote per base held at coordinate `t`. -/
noncomputable def R (t : ℝ) : ℝ := G.Y t / G.X t
/-- `U(x, y) - ln x`. -/
noncomputable def Φ (t : ℝ) : ℝ := -Real.log (G.X t) + G.H t
noncomputable def R' (t : ℝ) : ℝ :=
  G.A t * (Real.exp t * G.X t + Real.exp (-t) * G.Y t) / G.X t ^ 2

theorem R_pos (t : ℝ) : 0 < G.R t := div_pos (G.Y_pos t) (G.X_pos t)
theorem R'_pos (t : ℝ) : 0 < G.R' t := by
  have := G.X_pos t; have := G.Y_pos t; have := G.A_pos t
  unfold R'; positivity

theorem R_cont : Continuous G.R := G.Y_cont.div G.X_cont fun t => (G.X_pos t).ne'
theorem Φ_cont : Continuous G.Φ :=
  (G.X_cont.log fun t => (G.X_pos t).ne').neg.add G.H_cont

theorem R_deriv (t : ℝ) : HasDerivWithinAt G.R (G.R' t) (Ici t) t := by
  have h : HasDerivWithinAt G.R _ (Ici t) t := (G.Y_deriv t).div (G.X_deriv t) (G.X_pos t).ne'
  exact h.congr_deriv (by unfold R'; ring)

/-- `Φ' = R' / (P + R)`: the differential equation that makes `P` the marginal price. -/
theorem Φ_deriv (t : ℝ) : HasDerivWithinAt G.Φ (G.R' t / (G.P t + G.R t)) (Ici t) t := by
  have h : HasDerivWithinAt G.Φ _ (Ici t) t :=
    ((G.X_deriv t).log (G.X_pos t).ne').neg.add (G.H_deriv t)
  refine h.congr_deriv ?_
  have hX := G.X_pos t; have hY := G.Y_pos t; have hP := G.P_pos t
  have he := Real.exp_pos t
  unfold R' R
  rw [Real.exp_neg]
  have h1 : G.Y t + G.P t * G.X t ≠ 0 := by positivity
  have h2 : G.P t + G.Y t / G.X t ≠ 0 := by positivity
  have h3 : G.P t * G.X t + G.Y t ≠ 0 := by positivity
  field_simp
  ring

theorem R_strictMono : StrictMono G.R := fun _ _ hab =>
  lt_of_right_deriv hab G.R_cont.continuousOn (fun t _ => G.R_deriv t) fun t _ => G.R'_pos t

theorem Φ_strictMono : StrictMono G.Φ := fun _ _ hab =>
  lt_of_right_deriv hab G.Φ_cont.continuousOn (fun t _ => G.Φ_deriv t) fun t _ =>
    div_pos (G.R'_pos t) (add_pos (G.P_pos t) (G.R_pos t))

/-- Seen from the quote side the same function falls. -/
theorem quoteSide_strictAnti : StrictAnti fun t => G.Φ t - Real.log (G.R t) := by
  intro a b hab
  have h := lt_of_right_deriv (f := fun t => Real.log (G.R t) - G.Φ t)
    (f' := fun t => G.R' t / G.R t - G.R' t / (G.P t + G.R t)) hab
    ((G.R_cont.log fun t => (G.R_pos t).ne').sub G.Φ_cont).continuousOn
    (fun t _ => ((G.R_deriv t).log (G.R_pos t).ne').sub (G.Φ_deriv t))
    (fun t _ => by
      have hR := G.R_pos t; have hP := G.P_pos t; have hR' := G.R'_pos t
      rw [sub_pos]
      exact div_lt_div_of_pos_left hR' hR (by linarith))
  dsimp only at h ⊢
  linarith

/-- A pair of reserves and its coordinate. -/
structure Point where
  x : ℝ
  y : ℝ
  t : ℝ
  x_pos : 0 < x
  on : y = G.R t * x

variable {G}

theorem Point.y_pos (p : G.Point) : 0 < p.y := by
  rw [p.on]; exact mul_pos (G.R_pos _) p.x_pos

/-- `U` at a point, and the gain of a swap. -/
noncomputable def Point.U (p : G.Point) : ℝ := Real.log p.x + G.Φ p.t
noncomputable def gain (p q : G.Point) : ℝ := q.U - p.U

/-- The certificate's three terms: `ln (x₁/x₀)`, the native primitive and the integral. -/
theorem gain_eq (p q : G.Point) : gain p q =
    Real.log (q.x / p.x) + (-Real.log (G.X q.t) - -Real.log (G.X p.t)) + (G.H q.t - G.H p.t) := by
  unfold gain Point.U Φ
  rw [Real.log_div q.x_pos.ne' p.x_pos.ne']; ring

/-- Gains add up over a sequence of swaps, however a trade is split. -/
theorem gain_trans (p q r : G.Point) : gain p r = gain p q + gain q r := by unfold gain; ring

theorem U_quoteSide (p : G.Point) : p.U = Real.log p.y + (G.Φ p.t - Real.log (G.R p.t)) := by
  unfold Point.U
  rw [p.on, Real.log_mul (G.R_pos _).ne' p.x_pos.ne']; ring

/-- **Nothing leaves for free.** If neither reserve grew and one shrank, the gain is negative. -/
theorem gain_neg {p q : G.Point} (hx : q.x ≤ p.x) (hy : q.y ≤ p.y) (hne : q.x < p.x ∨ q.y < p.y) :
    gain p q < 0 := by
  have lx : Real.log q.x ≤ Real.log p.x := Real.log_le_log q.x_pos hx
  have ly : Real.log q.y ≤ Real.log p.y := Real.log_le_log q.y_pos hy
  unfold gain
  rcases lt_trichotomy q.t p.t with h | h | h
  · have := G.Φ_strictMono h
    unfold Point.U; linarith
  · -- Same ratio: both reserves shrank together.
    have hx' : q.x < p.x := by
      rcases hne with hx' | hy'
      · exact hx'
      · rw [q.on, p.on, h] at hy'
        exact lt_of_mul_lt_mul_left hy' (G.R_pos _).le
    have := Real.log_lt_log q.x_pos hx'
    unfold Point.U; rw [h]; linarith
  · have := G.quoteSide_strictAnti h
    dsimp only at this
    rw [U_quoteSide, U_quoteSide]; linarith

/-- **No round trip takes anything out.** After any sequence of swaps with a nonnegative total
gain, a reserve that is not higher than at the start is paid for by the other one. -/
theorem no_extraction {p q : G.Point} (h : 0 ≤ gain p q) :
    (q.x ≤ p.x → p.y ≤ q.y) ∧ (q.y ≤ p.y → p.x ≤ q.x) := by
  constructor
  · intro hx; by_contra hy
    exact absurd (gain_neg hx (not_le.1 hy).le (Or.inr (not_le.1 hy))) (not_lt.2 h)
  · intro hy; by_contra hx
    exact absurd (gain_neg (not_le.1 hx).le hy (Or.inl (not_le.1 hx))) (not_lt.2 h)

/-! ## The price along a level curve -/

variable (G) in
/-- The level curve of `U` through a point, by coordinate. -/
noncomputable def levelX (p : G.Point) (t : ℝ) : ℝ := p.x * Real.exp (G.Φ p.t - G.Φ t)
variable (G) in
noncomputable def levelY (p : G.Point) (t : ℝ) : ℝ := G.R t * levelX G p t

theorem levelX_pos (p : G.Point) (t : ℝ) : 0 < levelX G p t := mul_pos p.x_pos (Real.exp_pos _)

theorem level_start (p : G.Point) : levelX G p p.t = p.x ∧ levelY G p p.t = p.y := by
  constructor
  · simp [levelX]
  · simp [levelY, levelX, p.on]

/-- **The marginal price is the bounded oracle price.** Moving along the level curve, `dy = -P dx`. -/
theorem level_price (p : G.Point) (t : ℝ) : ∃ dx : ℝ, dx < 0 ∧
    HasDerivWithinAt (levelX G p) dx (Ici t) t ∧ HasDerivWithinAt (levelY G p) (-(G.P t * dx)) (Ici t) t := by
  have hR := G.R_pos t; have hP := G.P_pos t; have hR' := G.R'_pos t
  have hx := levelX_pos p t
  have h1 : HasDerivWithinAt (levelX G p) (-(G.R' t / (G.P t + G.R t)) * levelX G p t) (Ici t) t := by
    have h : HasDerivWithinAt (levelX G p) _ (Ici t) t :=
      (((G.Φ_deriv t).const_sub (G.Φ p.t)).exp).const_mul p.x
    exact h.congr_deriv (by unfold levelX; ring)
  refine ⟨_, ?_, h1, ?_⟩
  · have : 0 < G.R' t / (G.P t + G.R t) := by positivity
    nlinarith
  · have h2 : HasDerivWithinAt (levelY G p) _ (Ici t) t := (G.R_deriv t).mul h1
    refine h2.congr_deriv ?_
    have : G.P t + G.R t ≠ 0 := by positivity
    field_simp
    ring

/-- An endpoint is the level curve's point on the same ray, scaled by `e^gain`. An accepted
swap therefore leaves at least the reserves that trading at the marginal price would leave. -/
theorem endpoint_eq (p q : G.Point) :
    q.x = Real.exp (gain p q) * levelX G p q.t ∧ q.y = Real.exp (gain p q) * levelY G p q.t := by
  have h : q.x = Real.exp (gain p q) * levelX G p q.t := by
    unfold gain levelX Point.U
    rw [mul_left_comm, ← Real.exp_add]
    rw [show Real.log q.x + G.Φ q.t - (Real.log p.x + G.Φ p.t) + (G.Φ p.t - G.Φ q.t) =
      Real.log q.x - Real.log p.x by ring, Real.exp_sub, Real.exp_log q.x_pos, Real.exp_log p.x_pos]
    field_simp [p.x_pos.ne']
  refine ⟨h, ?_⟩
  rw [q.on, h]; unfold levelY; ring

theorem accepted_reserves {p q : G.Point} (h : 0 ≤ gain p q) :
    levelX G p q.t ≤ q.x ∧ levelY G p q.t ≤ q.y := by
  obtain ⟨h1, h2⟩ := endpoint_eq p q
  have he : 1 ≤ Real.exp (gain p q) := Real.one_le_exp h
  have hx := levelX_pos p q.t
  have hy : 0 < levelY G p q.t := mul_pos (G.R_pos _) hx
  constructor
  · rw [h1]; exact le_mul_of_one_le_left hx.le he
  · rw [h2]; exact le_mul_of_one_le_left hy.le he

end Guided

end Oracle

end Dusk
