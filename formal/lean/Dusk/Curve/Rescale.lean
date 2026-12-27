import Dusk.Curve.Search

/-!
# Reserves just short of a curve

The solver returns the largest whole scale `T` whose curve the reserves reach, so they are short of the
curve at `T + 1` in the region it solved. The two lemmas bound what such reserves are worth.

* `Off.worth_of_near`: they lie in that region, up to rounding. At the price that holds their base they
  are worth no more than the curve they are short of, except for the claims' errors.
* `Off.worth_of_far`: rounding can also place them in the next region, whose own root is larger than the
  scale returned. Then they are worth little more than the curve at the boundary between the two.
-/

namespace Dusk

namespace Shape

variable {K : Shape} {t g h m l u α β x y : ℚ} {r : ℕ}

/-- The second factor of a product below `A²`, when the first one is at least `A - R`. -/
theorem factor_le {A R z w : ℚ} (hA : 0 < A) (hR : 0 ≤ R) (big : 2 * R ≤ A) (hz : A - R ≤ z)
    (h : z * w < A ^ 2) : w ≤ A + R + 2 * R ^ 2 / A := by
  have hR2 : 0 ≤ 2 * R ^ 2 / A := by positivity
  rcases le_total w 0 with hw | hw
  · linarith
  have h1 := mul_le_mul_of_nonneg_right hz hw
  refine le_of_mul_le_mul_left ?_ (show 0 < A - R by linarith)
  have e : (A - R) * (A + R + 2 * R ^ 2 / A) = A ^ 2 + R ^ 2 * (A - 2 * R) / A := by field_simp; ring
  have h2 : 0 ≤ R ^ 2 * (A - 2 * R) / A := div_nonneg (mul_nonneg (sq_nonneg R) (by linarith)) hA.le
  rw [e]
  linarith

/-- Reserves short of the curve of region `r` at the scale `t`, with about the base of one of its prices. -/
theorem Off.worth_of_near {q : ℚ} (hK : K.Valid) (hw : K.Within l u) (hr : r ≤ K.n)
    (ho : K.Off t g h r α β) (hg : 0 ≤ g) (hh : 0 ≤ h) (hA : 0 < t * K.c r) (hq : K.In r q)
    (hx : |t * K.X q - x| * q ≤ m) (hshort : (x - α) * (y - β) < (t * K.c r) ^ 2)
    (big : 2 * (m + (g * u + h / l)) ≤ t * K.c r) :
    y + q ^ 2 * x ≤
      t * K.V q + (2 * (m + (g * u + h / l)) ^ 2 / (t * K.c r) + (g * u + h / l)) * q := by
  have hq0 := hq.pos
  have hwt := hw.weight hg hh hr hq
  have ho := ho.exact hK
  have hX := hK.X_eq r hr q hq
  have hVq := hK.V_eq hr hq
  have hg' : 0 ≤ if r = 0 then 0 else g := by split <;> positivity
  have hh' : 0 ≤ if r = K.n then 0 else h := by split <;> positivity
  generalize g * u + h / l = W at *
  generalize (if r = 0 then 0 else g) = g' at *
  generalize (if r = K.n then 0 else h) = h' at *
  set A := t * K.c r with hAdef
  set d := (t * K.X q - x) * q with hd
  set a := (α - t * K.a r) * q with ha
  have hd1 : |d| ≤ m := by rw [hd, abs_mul, abs_of_pos hq0]; exact hx
  have ha1 : |a| ≤ g' * q := by
    rw [ha, abs_mul, abs_of_pos hq0]; exact mul_le_mul_of_nonneg_right ho.base hq0.le
  have hgq : 0 ≤ g' * q := by positivity
  have hhq : 0 ≤ h' / q := by positivity
  have hm : 0 ≤ m := (abs_nonneg d).trans hd1
  have e1 : (x - α) * q = A - (d + a) := by rw [hd, ha, hX, hAdef]; field_simp; ring
  have hda : |d + a| ≤ m + W := (abs_add_le d a).trans (by linarith)
  obtain ⟨h1, h2⟩ := abs_le.1 hda
  -- The other factor, with the same error of the opposite sign.
  have h3 : (y - β) / q ≤ A + (d + a) + 2 * (m + W) ^ 2 / A := by
    have hz : 0 < A - (d + a) := by linarith
    refine le_of_mul_le_mul_left ?_ hz
    have e2 : (A - (d + a)) * ((y - β) / q) = (x - α) * (y - β) := by rw [← e1]; field_simp
    have e3 : (A - (d + a)) * (A + (d + a) + 2 * (m + W) ^ 2 / A) =
        A ^ 2 + ((m + W) ^ 2 - (d + a) ^ 2) + (m + W) ^ 2 * (A - 2 * (d + a)) / A := by field_simp; ring
    have h4 : (d + a) ^ 2 ≤ (m + W) ^ 2 := sq_le_sq' h1 h2
    have h5 : 0 ≤ (m + W) ^ 2 * (A - 2 * (d + a)) / A :=
      div_nonneg (mul_nonneg (sq_nonneg _) (by linarith)) hA.le
    rw [e2, e3]
    linarith
  have h4 := mul_le_mul_of_nonneg_right h3 hq0.le
  have h5 := mul_le_mul_of_nonneg_left (abs_le.1 ho.base).2 (sq_nonneg q)
  have h6 := (abs_le.1 ho.quote).2
  have h7 := mul_le_mul_of_nonneg_right hwt hq0.le
  have e4 : (y - β) / q * q = y - β := by field_simp
  have e5 : (g' * q + h' / q) * q = q ^ 2 * g' + h' := by field_simp
  have e6 : t * K.V q = t * K.b r + q ^ 2 * (t * K.a r) + 2 * A * q := by rw [hVq, hAdef]; ring
  have e7 : q ^ 2 * x = q * ((x - α) * q) + q ^ 2 * α := by ring
  rw [e4] at h4
  rw [e5] at h7
  rw [e6, e7, e1]
  linarith

/-- Reserves short of the curve of region `r` at the scale `t`, but with about the base of the boundary
`P` behind it at least, which reach the curve at the scale `tk` there. -/
theorem Off.worth_of_far {G tk S τ : ℚ} (hK : K.Valid) (hw : K.Within l u) (hr : r < K.n)
    (ho : K.Off t g h r α β) (hg : 0 ≤ g) (hh : 0 ≤ h) (hG : 0 ≤ G) (hm : 0 ≤ m) (hS : 0 ≤ S) (hτ : 0 < τ)
    (htail : ∀ p, 0 < p → τ * p ≤ K.Y p) (hA : 0 < t * K.c r)
    (hshort : (x - α) * (y - β) < (t * K.c r) ^ 2)
    (hlo : t * K.X (K.price r) * K.price r ≤ x * K.price r + m) (hhi : x ≤ tk * K.X (K.price r) + G)
    (hvalue : tk * K.V (K.price r) ≤ y + K.price r ^ 2 * x + S * K.price r)
    (big : 2 * (m + (g * u + h / l)) ≤ t * K.c r) :
    let Z := m + G * u + (g * u + h / l) + 2 * (m + (g * u + h / l)) ^ 2 / (t * K.c r) + S
    (tk - t) * τ ≤ Z ∧ y + K.price r ^ 2 * x ≤ (t + Z / τ) * K.V (K.price r) := by
  intro Z
  have hin := hK.in_lower hr
  have hwt := hw.weight hg hh hr.le hin
  have hPu := mul_le_mul_of_nonneg_left (hw.upper r hr) hG
  have hu := hw.u_pos
  have hl := hw.l_pos
  have ho := ho.exact hK
  have hW : 0 ≤ g * u + h / l := by positivity
  have hZ : Z = m + G * u + (g * u + h / l) + 2 * (m + (g * u + h / l)) ^ 2 / (t * K.c r) + S := rfl
  clear_value Z
  generalize g * u + h / l = W at *
  generalize (if r = 0 then 0 else g) = g' at *
  generalize (if r = K.n then 0 else h) = h' at *
  set P := K.price r
  have hP : 0 < P := hin.pos
  have hX := hK.X_pos P hP
  have hY := htail P hP
  have eX : t * K.X P = t * K.a r + t * K.c r / P := by rw [hK.X_eq r hr.le _ hin]; ring
  have eY : t * K.Y P = t * K.b r + t * K.c r * P := by rw [hK.Y_eq r hr.le _ hin]; ring
  set A := t * K.c r with hAdef
  have hg' : 0 ≤ g' := (abs_nonneg _).trans ho.base
  have hh' : 0 ≤ h' := (abs_nonneg _).trans ho.quote
  have hgP : 0 ≤ g' * P := by positivity
  have hhP : 0 ≤ h' / P := by positivity
  -- Little quote is left above region `r`'s claim.
  have h1 : (y - β) / P ≤ A + (m + g' * P) + 2 * (m + g' * P) ^ 2 / A := by
    refine factor_le (z := (x - α) * P) hA (by positivity) (by linarith) ?_ ?_
    · have h2 := mul_le_mul_of_nonneg_right (abs_le.1 ho.base).2 hP.le
      have e : t * K.X P * P = t * K.a r * P + A := by rw [eX]; field_simp
      linarith
    · have e : (x - α) * P * ((y - β) / P) = (x - α) * (y - β) := by field_simp
      rwa [e]
  have h2 : 2 * (m + g' * P) ^ 2 / A ≤ 2 * (m + W) ^ 2 / A := by
    refine div_le_div_of_nonneg_right ?_ hA.le
    have : (m + g' * P) ^ 2 ≤ (m + W) ^ 2 := pow_le_pow_left₀ (by positivity) (by linarith) 2
    linarith
  have h3 : y ≤ t * K.Y P + (Z - G * u - S) * P := by
    have h4 := mul_le_mul_of_nonneg_right h1 hP.le
    have h5 := mul_le_mul_of_nonneg_right hwt hP.le
    have h6 := mul_le_mul_of_nonneg_right h2 hP.le
    have h7 := (abs_le.1 ho.quote).2
    have e1 : (y - β) / P * P = y - β := by field_simp
    have e2 : (g' * P + h' / P) * P = g' * P * P + h' := by field_simp
    rw [e1] at h4
    rw [e2] at h5
    rw [eY, hZ]
    linarith
  have hZ0 : 0 ≤ Z := by rw [hZ]; positivity
  have h4 := mul_le_mul_of_nonneg_left hhi (sq_nonneg P)
  have h5 := mul_le_mul_of_nonneg_right hPu hP.le
  unfold V at hvalue ⊢
  have h6 : (tk - t) * K.Y P ≤ Z * P := by linarith
  have hfirst : (tk - t) * τ ≤ Z := by
    rcases le_total tk t with h7 | h7
    · have := mul_nonpos_of_nonpos_of_nonneg (sub_nonpos.2 h7) hτ.le; linarith
    · have := mul_le_mul_of_nonneg_left hY (sub_nonneg.2 h7)
      exact le_of_mul_le_mul_right (by linarith) hP
  refine ⟨hfirst, ?_⟩
  have h7 : (tk - t) * (P ^ 2 * K.X P) ≤ Z / τ * (P ^ 2 * K.X P) := by
    refine mul_le_mul_of_nonneg_right ?_ (by positivity)
    rwa [le_div_iff₀ hτ]
  have h8 : Z * P ≤ Z / τ * K.Y P := by
    have := mul_le_mul_of_nonneg_left hY (show 0 ≤ Z / τ by positivity)
    have e : Z / τ * (τ * P) = Z * P := by field_simp
    linarith
  have h9 : 0 ≤ S * P := by positivity
  have e : (t + Z / τ) * (K.Y P + P ^ 2 * K.X P) =
      t * K.Y P + t * (P ^ 2 * K.X P) + Z / τ * K.Y P + Z / τ * (P ^ 2 * K.X P) := by ring
  rw [e]
  linarith

end Shape

end Dusk
