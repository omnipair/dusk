import Dusk.Curve.Shape

/-!
# One region of the integer curve against the real one

The program trades on a constant product between reserves less integer claims. This file
relates that product to the value of the reserves on the real curve, in both directions.

* `Off.held`: reserves that are worth the curve at a price of the region have nearly its product.
* `Off.value`: reserves with nearly that product are worth the curve at every price of the region.
* `Within.exists_price`: some price of the region holds the base of any reserves placed in it.

Errors are absolute: `G` base units, `H` quote units. With all square-root boundary prices
between `l` and `u` their weight is at most `G * u + H / l`, in units of the geometric mean of the
reserves.
-/

namespace Dusk

namespace Shape

variable {K : Shape} {T G H u l : ℚ} {i : ℕ}

/-- The square-root prices of the boundaries lie between `l` and `u`. -/
structure Within (K : Shape) (l u : ℚ) : Prop where
  l_pos : 0 < l
  l_le : l ≤ u
  lower : ∀ i, i < K.n → l ≤ K.price i
  upper : ∀ i, i < K.n → K.price i ≤ u

theorem Within.u_pos (h : K.Within l u) : 0 < u := h.l_pos.trans_le h.l_le

theorem Within.mirror (h : K.Within l u) : K.mirror.Within u⁻¹ l⁻¹ where
  l_pos := inv_pos.2 h.u_pos
  l_le := inv_anti₀ h.l_pos h.l_le
  lower i hi := by
    change i < K.n at hi
    exact inv_anti₀ (h.l_pos.trans_le (h.lower _ (by omega))) (h.upper _ (by omega))
  upper i hi := by
    change i < K.n at hi
    exact inv_anti₀ h.l_pos (h.lower _ (by omega))

/-- Claims `α` and `β` of region `i`, within `g` base and `h` quote of the real ones at the
scale `T`. Claims the real curve does not have are exactly zero. -/
structure Off (K : Shape) (T g h : ℚ) (i : ℕ) (α β : ℚ) : Prop where
  base : |α - T * K.a i| ≤ g
  quote : |β - T * K.b i| ≤ h
  first : i = 0 → α = 0
  last : i = K.n → β = 0

/-- Two factors with a product of nearly `A²` add up to nearly `2 A`. With a negative `F` the product and the
sum are larger. -/
theorem two_mul_le_add {A F z w : ℚ} (hA : 0 < A) (hF : -A ≤ F) (hFA : F ≤ A) (hz : 0 < z)
    (h : A * (A - F) ≤ z * w) : 2 * A - F - F ^ 2 / A ≤ z + w := by
  have hw : 0 ≤ w := nonneg_of_mul_nonneg_right ((mul_nonneg hA.le (sub_nonneg.2 hFA)).trans h) hz
  obtain ⟨f, rfl⟩ : ∃ f, F = f * A := ⟨F / A, by field_simp⟩
  have hf0 : -1 ≤ f := le_of_mul_le_mul_right (by linarith) hA
  have hf1 : f ≤ 1 := le_of_mul_le_mul_right (by linarith) hA
  have hf2 : 0 ≤ 2 + f := by linarith
  have hf3 : 0 ≤ 3 + f := by linarith
  have e : 2 * A - f * A - (f * A) ^ 2 / A = A * ((1 - f) * (2 + f)) := by field_simp; ring
  rw [e]
  refine le_of_sq_le_sq ?_ (by positivity)
  have h1 : (1 - f) * (2 + f) ^ 2 ≤ 4 := by
    have : 0 ≤ f ^ 2 * (3 + f) := by positivity
    linarith
  calc (A * ((1 - f) * (2 + f))) ^ 2 = A ^ 2 * (1 - f) * ((1 - f) * (2 + f) ^ 2) := by ring
    _ ≤ A ^ 2 * (1 - f) * 4 := mul_le_mul_of_nonneg_left h1 (mul_nonneg (sq_nonneg A) (sub_nonneg.2 hf1))
    _ = 4 * (A * (A - f * A)) := by ring
    _ ≤ 4 * (z * w) := by linarith
    _ ≤ (z + w) ^ 2 := by linarith [sq_nonneg (z - w)]

/-- Claims the real curve does not have are exact, so only the other errors count. -/
theorem Off.exact {α β : ℚ} (hK : K.Valid) (ho : K.Off T G H i α β) :
    K.Off T (if i = 0 then 0 else G) (if i = K.n then 0 else H) i α β := by
  refine ⟨?_, ?_, ho.first, ho.last⟩
  · split
    · rename_i h
      rw [ho.first h, h, hK.first]; simp
    · exact ho.base
  · split
    · rename_i h
      rw [ho.last h, h, hK.last]; simp
    · exact ho.quote

/-- The weight of the errors that count, at a price of the region. -/
theorem Within.weight {q : ℚ} (hw : K.Within l u) (hG : 0 ≤ G) (hH : 0 ≤ H) (hi : i ≤ K.n) (hq : K.In i q) :
    (if i = 0 then 0 else G) * q + (if i = K.n then 0 else H) / q ≤ G * u + H / l := by
  have hl := hw.l_pos
  have hu := hw.u_pos
  refine add_le_add ?_ ?_
  · split
    · rw [zero_mul]; positivity
    · rename_i h
      have := hw.upper (i - 1) (by omega)
      exact mul_le_mul_of_nonneg_left ((hq.upper (by omega)).trans this) hG
  · split
    · rw [zero_div]; positivity
    · rename_i h
      exact div_le_div_of_nonneg_left hH hl ((hw.lower i (by omega)).trans (hq.lower (by omega)))

/-- Reserves with the product of region `i`, less at most `F` of one factor, are worth the curve at every
price of the region, less that and what the claims are off. -/
theorem Off.value {α β x y q F : ℚ} (hK : K.Valid) (hw : K.Within l u) (hi : i ≤ K.n)
    (ho : K.Off T G H i α β) (hG : 0 ≤ G) (hH : 0 ≤ H) (hq : K.In i q) (hA : 0 < T * K.c i)
    (hF : -(T * K.c i) ≤ F) (hFA : F ≤ T * K.c i) (hx : 0 < x - α)
    (hprod : T * K.c i * (T * K.c i - F) ≤ (x - α) * (y - β)) :
    T * K.V q ≤ y + q ^ 2 * x + (F + F ^ 2 / (T * K.c i) + (G * u + H / l)) * q := by
  have hq0 := hq.pos
  have hwt := mul_le_mul_of_nonneg_right (hw.weight hG hH hi hq) hq0.le
  have ho := ho.exact hK
  generalize (if i = 0 then 0 else G) = G' at *
  generalize (if i = K.n then 0 else H) = H' at *
  have ha := mul_le_mul_of_nonneg_left (abs_le.1 ho.base).1 (sq_nonneg q)
  have hb := (abs_le.1 ho.quote).1
  have e : (x - α) * q * ((y - β) / q) = (x - α) * (y - β) := by field_simp
  have h1 := mul_le_mul_of_nonneg_right
    (two_mul_le_add hA hF hFA (mul_pos hx hq0) (w := (y - β) / q) (by rwa [e])) hq0.le
  have e1 : ((x - α) * q + (y - β) / q) * q = q ^ 2 * (x - α) + (y - β) := by field_simp
  have e2 : (G' * q + H' / q) * q = q ^ 2 * G' + H' := by field_simp
  rw [e1] at h1
  rw [e2] at hwt
  have e3 : T * K.V q = T * K.b i + q ^ 2 * (T * K.a i) + 2 * (T * K.c i) * q := by
    rw [hK.V_eq hi hq]; ring
  rw [e3]
  linarith

/-- Reserves that are worth the curve at a price `q` of region `i`, less at most `E q`, and hold about its
base have nearly the region's product. -/
theorem Off.held {α β x y q E e : ℚ} (hK : K.Valid) (hw : K.Within l u) (hi : i ≤ K.n)
    (ho : K.Off T G H i α β) (hG : 0 ≤ G) (hH : 0 ≤ H) (hq : K.In i q) (hE : |E| ≤ e)
    (hx : |T * K.X q - x| * q ≤ G * u) (hv : T * K.V q ≤ y + q ^ 2 * x + E * q)
    (big : 2 * (G * u + H / l) < T * K.c i) :
    T * K.c i * (T * K.c i - (E + (G * u + H / l))) - 2 * (G * u + H / l) * (e + 2 * (G * u + H / l)) ≤
      (x - α) * (y - β) := by
  have hq0 := hq.pos
  have hl := hw.l_pos
  have hwt := hw.weight hG hH hi hq
  have hm : G * u ≤ G * u + H / l := le_add_of_nonneg_right (by positivity)
  have hM : 0 ≤ G * u + H / l := by have := hw.u_pos; positivity
  have ho := ho.exact hK
  have hX := hK.X_eq i hi q hq
  have hVq := hK.V_eq hi hq
  generalize G * u + H / l = M at *
  generalize (if i = 0 then 0 else G) = G' at *
  generalize (if i = K.n then 0 else H) = H' at *
  set A := T * K.c i with hA
  -- The three errors, in units of the region's factor.
  set d := (T * K.X q - x) * q with hd
  set a := (α - T * K.a i) * q with ha
  set b := (β - T * K.b i) / q with hb
  have hd1 : |d| ≤ M := by rw [hd, abs_mul, abs_of_pos hq0]; exact hx.trans hm
  have ha1 : |a| ≤ G' * q := by
    rw [ha, abs_mul, abs_of_pos hq0]; exact mul_le_mul_of_nonneg_right ho.base hq0.le
  have hb1 : |b| ≤ H' / q := by
    rw [hb, abs_div, abs_of_pos hq0]; exact div_le_div_of_nonneg_right ho.quote hq0.le
  have hab : |a| + |b| ≤ M := by linarith
  have e1 : (x - α) * q = A - d - a := by
    rw [hd, ha, hX, hA]; field_simp; ring
  have h2 : A + d - E - b ≤ (y - β) / q := by
    rw [le_div_iff₀ hq0]
    have e2 : (A + d - E - b) * q = T * K.V q - q ^ 2 * x - E * q - β := by
      rw [hd, hb, hVq, hX, hA]; field_simp; ring
    rw [e2]; linarith
  have e3 : (x - α) * (y - β) = (A - d - a) * ((y - β) / q) := by rw [← e1]; field_simp
  have ha0 := abs_nonneg a
  have hb0 := abs_nonneg b
  have hs : 0 ≤ A - d - a := by linarith [le_abs_self d, le_abs_self a]
  rw [e3]
  refine le_trans ?_ (mul_le_mul_of_nonneg_left h2 hs)
  have k1 : A * (a + b) ≤ A * M :=
    mul_le_mul_of_nonneg_left (by linarith [le_abs_self a, le_abs_self b]) (by linarith)
  have k2 : d ^ 2 ≤ M ^ 2 := sq_le_sq' (by linarith [neg_abs_le d]) ((le_abs_self d).trans hd1)
  have k3 : -(M * (e + M)) ≤ d * (E + b - a) := by
    refine (abs_le.1 ?_).1
    rw [abs_mul]
    refine mul_le_mul hd1 (abs_le.2 ⟨?_, ?_⟩) (abs_nonneg _) hM <;>
      linarith [le_abs_self a, le_abs_self b, neg_abs_le a, neg_abs_le b, le_abs_self E, neg_abs_le E]
  have k4 : -(M * (e + M)) ≤ a * (E + b) := by
    refine (abs_le.1 ?_).1
    rw [abs_mul]
    refine mul_le_mul (by linarith) (abs_le.2 ⟨?_, ?_⟩) (abs_nonneg _) hM <;>
      linarith [le_abs_self b, neg_abs_le b, le_abs_self E, neg_abs_le E]
  have e4 : (A - d - a) * (A + d - E - b) =
      A * (A - E) - A * (a + b) - d ^ 2 + d * (E + b - a) + a * (E + b) := by ring
  rw [e4]
  have k5 := sq_nonneg M
  linarith

/-- Some price of region `i` holds the given base, or nearly if the base is just outside the region. -/
theorem Within.exists_price {x : ℚ} (hw : K.Within l u) (hK : K.Valid) (hT : 0 < T) (hi : i ≤ K.n)
    (hG : 0 ≤ G) (hx : i = 0 → 0 < x) (hlo : 0 < i → T * K.X (K.price (i - 1)) ≤ x + G)
    (hhi : i < K.n → x ≤ T * K.X (K.price i) + G) :
    ∃ q, K.In i q ∧ |T * K.X q - x| * q ≤ G * u := by
  have hA : 0 < T * K.c i := mul_pos hT (hK.c_pos i hi)
  have hu := hw.u_pos
  by_cases h1 : i < K.n ∧ T * K.X (K.price i) < x
  · obtain ⟨hlt, h1⟩ := h1
    exact ⟨_, hK.in_lower hlt, mul_le_mul (abs_le.2 ⟨by linarith [hhi hlt], by linarith⟩)
      (hw.upper i hlt) (hK.price_pos i hlt).le hG⟩
  by_cases h2 : 0 < i ∧ x < T * K.X (K.price (i - 1))
  · obtain ⟨h0, h2⟩ := h2
    exact ⟨_, hK.in_upper h0 hi, mul_le_mul (abs_le.2 ⟨by linarith, by linarith [hlo h0]⟩)
      (hw.upper (i - 1) (by omega)) (hK.price_pos _ (by omega)).le hG⟩
  -- The base above the region's claim, between its values at the two ends.
  have e : ∀ q, K.In i q → T * K.X q = T * K.a i + T * K.c i / q := by
    intro q hq; rw [hK.X_eq i hi q hq]; ring
  have hx0 : 0 < x - T * K.a i := by
    rcases Nat.eq_zero_or_pos i with h0 | h0
    · have := hx h0
      rw [h0, hK.first]; linarith
    · have h3 : T * K.X (K.price (i - 1)) ≤ x := not_lt.1 fun h => h2 ⟨h0, h⟩
      have hP := hK.in_upper h0 hi
      rw [e _ hP] at h3
      have := div_pos hA hP.pos
      linarith
  have hq0 : 0 < T * K.c i / (x - T * K.a i) := div_pos hA hx0
  have hin : K.In i (T * K.c i / (x - T * K.a i)) := by
    refine ⟨hq0, fun hlt => ?_, fun h0 => ?_⟩
    · have h3 : x ≤ T * K.X (K.price i) := not_lt.1 fun h => h1 ⟨hlt, h⟩
      have hP := hK.in_lower hlt
      rw [e _ hP] at h3
      have h4 := (le_div_iff₀ hP.pos).1 (show x - T * K.a i ≤ T * K.c i / K.price i by linarith)
      rw [le_div_iff₀ hx0]
      linarith
    · have h3 : T * K.X (K.price (i - 1)) ≤ x := not_lt.1 fun h => h2 ⟨h0, h⟩
      have hP := hK.in_upper h0 hi
      rw [e _ hP] at h3
      have h4 := (div_le_iff₀ hP.pos).1 (show T * K.c i / K.price (i - 1) ≤ x - T * K.a i by linarith)
      rw [div_le_iff₀ hx0]
      linarith
  refine ⟨_, hin, ?_⟩
  rw [e _ hin, div_div_cancel₀ hA.ne', add_sub_cancel, sub_self, abs_zero, zero_mul]
  positivity

end Shape

end Dusk
