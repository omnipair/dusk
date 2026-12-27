import Dusk.Curve.Fit

/-!
# What the solver's search returns

The solver tries regions until one places the point in itself. Rounding can make two
neighbours place it in each other, and the smaller scale is then kept. `Found` describes both
outcomes with one statement: `r` is the region whose root is the returned scale, `k` the region
the returned geometry places the point in, and they are equal or neighbours.
-/

namespace Dusk

namespace Native

namespace Frame

variable {f : Frame} {x y : ℕ}

/-- The returned scale `T` is the root of region `r`. The geometry at `T` places the point in
region `k`, whose own root `tk` is not smaller, and the geometry at `tk` places it in `r`. -/
structure Found (f : Frame) (x y T r k tk : ℕ) : Prop where
  pos : 0 < T
  accepts : f.Accepts T
  scale_r : f.scale x y r = some T
  region : (f.geometry T).region x = k
  le : T ≤ tk
  accepts_k : f.Accepts tk
  scale_k : f.scale x y k = some tk
  region_k : (f.geometry tk).region x = r
  near : (r = k ∧ tk = T) ∨ k + 1 = r ∨ r + 1 = k

/-- A candidate that placed the point in another region. -/
structure Missed (f : Frame) (x y n : ℕ) (m : ℕ × ℕ × ℕ) : Prop where
  le : m.1 ≤ n
  pos : 0 < m.2.1
  accepts : f.Accepts m.2.1
  scale : f.scale x y m.1 = some m.2.1
  region : (f.geometry m.2.1).region x = m.2.2

theorem search_found {n T : ℕ} : ∀ (order : List ℕ) (misplaced : List (ℕ × ℕ × ℕ)),
    (∀ i ∈ order, i ≤ n) → (∀ m ∈ misplaced, f.Missed x y n m) →
    f.search x y order misplaced = some T → ∃ r k tk, r ≤ n ∧ k ≤ n ∧ f.Found x y T r k tk := by
  intro order
  induction order with
  | nil => intro mis _ _ h; cases h
  | cons i rest ih =>
    intro mis hord hmis h
    unfold search at h
    obtain ⟨t, ht, h⟩ := Option.bind_eq_some_iff.1 h
    have hi := hord i List.mem_cons_self
    have hrest : ∀ j ∈ rest, j ≤ n := fun j hj => hord j (List.mem_cons_of_mem _ hj)
    split at h
    · exact ih mis hrest hmis h
    rename_i hlayers
    have hpos : 0 < t := by omega
    split at h
    · cases h
    rename_i hacc
    rw [not_not] at hacc
    dsimp only at h
    split at h
    · rename_i hreg
      cases h
      exact ⟨i, i, T, hi, hi, hpos, hacc, ht, hreg, le_rfl, hacc, ht, hreg, .inl ⟨rfl, rfl⟩⟩
    split at h
    · rename_i m hm
      cases h
      have hmem := List.mem_of_find?_eq_some hm
      have hdec := List.find?_some hm
      obtain ⟨h1, h2, h3⟩ := of_decide_eq_true hdec
      obtain ⟨hle, hmpos, hmacc, hmscale, hmreg⟩ := hmis m hmem
      rw [h1] at hle hmscale
      rw [h2] at hmreg
      rcases le_total t m.2.1 with hmin | hmin
      · rw [min_eq_left hmin]
        exact ⟨i, _, m.2.1, hi, hle, hpos, hacc, ht, rfl, hmin, hmacc, hmscale, hmreg, .inr h3⟩
      · rw [min_eq_right hmin]
        exact ⟨_, i, t, hle, hi, hmpos, hmacc, hmscale, hmreg, hmin, hacc, ht, rfl, .inr h3.symm⟩
    · refine ih _ hrest (fun m hm => ?_) h
      rcases List.mem_append.1 hm with hm | hm
      · exact hmis m hm
      · rw [List.mem_singleton] at hm
        subst hm
        exact ⟨hi, hpos, hacc, ht, rfl⟩

theorem solve_found {n T : ℕ} (hord : ∀ j, ∀ i ∈ f.order j, i ≤ n) (h : f.solve x y = some T) :
    f.Accepts shapeScale ∧ ∃ r k tk, r ≤ n ∧ k ≤ n ∧ f.Found x y T r k tk := by
  unfold solve at h
  split at h
  · rename_i hacc
    exact ⟨hacc, search_found _ _ (hord _) (fun m hm => by simp at hm) h⟩
  · cases h

end Frame

/-! ## The start of a quote -/

variable {f : Frame} {K : Shape} {a b : ℕ → ℚ} {ε G H l u τ : ℚ} {x y T r k tk : ℕ}

theorem Frame.Fits.off (hf : f.Fits K a b ε G H l u τ) {i : ℕ} (hi : i ≤ K.n) {t : ℚ} (ht : 0 ≤ t) :
    K.Off t (ε * t) (ε * t) i (t * a i) (t * b i) := by
  have h := hf.claims i hi
  have scale : ∀ z k : ℚ, |z - 1 * k| ≤ ε → |t * z - t * k| ≤ ε * t := by
    intro z k h
    rw [show t * z - t * k = t * (z - 1 * k) by ring, abs_mul, abs_of_nonneg ht, mul_comm ε]
    exact mul_le_mul_of_nonneg_left h ht
  exact ⟨scale _ _ h.base, scale _ _ h.quote, fun h0 => by rw [h.first h0, mul_zero],
    fun hn => by rw [h.last hn, mul_zero]⟩

/-- Rounding of the solver's claims, as value at a price of the range. -/
def claimLoss (ε l u : ℚ) (t : ℚ) : ℚ := ε * t * (u + 1 / l)

/-- On or above a region's curve, a point is worth that curve at the region's prices. -/
theorem Frame.Fits.value (hf : f.Fits K a b ε G H l u τ) {i : ℕ} (hi : i ≤ K.n) {t p : ℚ} (ht : 0 < t)
    (hreach : Reaches a b K.c x y i t) (hx : 0 < (x : ℚ) - t * a i) (hp : K.In i p) :
    t * K.V p ≤ y + p ^ 2 * x + claimLoss ε l u t * p := by
  have he := mul_nonneg hf.errors.1 ht.le
  have hA : 0 < t * K.c i := mul_pos ht (hf.valid.c_pos i hi)
  have h := (hf.off hi ht.le).value (y := y) (F := 0) hf.valid hf.within hi he he hp hA (neg_nonpos.2 hA.le)
    hA.le hx
    (by have := hreach; unfold Reaches at this; linarith)
  have e : 0 + 0 ^ 2 / (t * K.c i) + (ε * t * u + ε * t / l) = claimLoss ε l u t := by
    unfold claimLoss; ring
  rwa [e] at h

/-- The point is inside the claims at every scale up to the root. -/
theorem Frame.Fits.inside (hf : f.Fits K a b ε G H l u τ) {i t : ℕ} (hx : 0 < x) (hy : 0 < y)
    (hi : i ≤ K.n) (h : f.scale x y i = some t) (ht : 0 < t) {s : ℚ} (hs : 0 ≤ s) (hst : s ≤ t) :
    0 < (x : ℚ) - s * a i ∧ 0 < (y : ℚ) - s * b i := by
  obtain ⟨h1, h2⟩ := (hf.scale x y i t hx hy hi h).2 ht
  have hxq : (0 : ℚ) < x := by exact_mod_cast hx
  have hyq : (0 : ℚ) < y := by exact_mod_cast hy
  have aux : ∀ z k : ℚ, 0 < z → 0 < z - t * k → 0 < z - s * k := by
    intro z k hz hk
    rcases le_total k 0 with h0 | h0
    · have := mul_nonpos_of_nonneg_of_nonpos hs h0; linarith
    · have := mul_le_mul_of_nonneg_right hst h0; linarith
  exact ⟨aux _ _ hxq h1, aux _ _ hyq h2⟩

/-- The region a point is placed in starts at no more base than the point's, up to rounding. -/
theorem _root_.Dusk.Rounded.place_lower {T G H : ℚ} {g : Geometry} (h : Rounded K T G H g) {x j : ℕ}
    (hj : j < g.region x) :
    T * K.X (K.price j) ≤ x + G := by
  have hspec := g.region_spec h.ordered x
  obtain ⟨b, hb⟩ := h.exists_boundary (show j < K.n by have := hspec.1; rw [h.length] at this; omega)
  have h1 : (b.1 : ℚ) ≤ x := by exact_mod_cast hspec.2.2 j b hj hb
  linarith [(abs_le.1 (h.base j b hb)).1]

/-- And ends at no less. -/
theorem _root_.Dusk.Rounded.place_upper {T G H : ℚ} {g : Geometry} (h : Rounded K T G H g) {x : ℕ}
    (hj : g.region x < K.n) :
    x ≤ T * K.X (K.price (g.region x)) + G := by
  have hspec := g.region_spec h.ordered x
  obtain ⟨b, hb⟩ := h.exists_boundary hj
  have h1 : (x : ℚ) ≤ b.1 := by exact_mod_cast hspec.2.1 b hb
  linarith [(abs_le.1 (h.base _ b hb)).2]

/-- **The start of a series.** The reserves a curve was fitted to back it, up to the rounding of the
solver's claims. -/
theorem Frame.Found.backed (hf : f.Fits K a b ε G H l u τ) (h : f.Found x y T r k tk) (hx : 0 < x) (hy : 0 < y)
    (hk : k ≤ K.n) {B δ : ℚ} (hδ : 0 < δ) (hB : claimLoss ε l u T + 2 * (G * u + H / l) + δ ≤ B)
    (deep : 11 * B ^ 2 ≤ δ * (T * τ)) : K.Backed T (claimLoss ε l u T + δ / 11) x y := by
  have hT : (0 : ℚ) < T := by exact_mod_cast h.pos
  have hw := hf.within
  have hl := hw.l_pos
  have hu := hw.u_pos
  obtain ⟨he, hG, hH⟩ := hf.errors
  have hA : 0 < T * τ := mul_pos hT hf.tail_pos
  have hS : 0 ≤ claimLoss ε l u T := by unfold claimLoss; positivity
  have hM : 0 < G * u + H / l := by positivity
  have hlarge := large_of_deep hδ (by linarith) deep
  have hR := hf.rounded T h.accepts
  have hreach : Reaches a b K.c x y k T := ((hf.scale x y k tk hx hy hk h.scale_k).1 T).2 h.le
  have hin := hf.inside hx hy hk h.scale_k (h.pos.trans_le h.le) hT.le (by exact_mod_cast h.le)
  obtain ⟨q, hq, hq'⟩ := hw.exists_price (G := G) (i := k) (x := x) hf.valid hT hk (by linarith)
    (fun _ => by exact_mod_cast hx) (fun h0 => hR.place_lower (by rw [h.region]; omega))
    (fun hlt => by have := hR.place_upper (x := x) (by rwa [h.region]); rwa [h.region] at this)
  have hm : G * u ≤ G * u + H / l := le_add_of_nonneg_right (by positivity)
  generalize G * u + H / l = M at *
  refine (Shape.Backed.of_price hf.strong hT hf.tail_pos hq.pos (hf.value hk hT hreach hin.1 hq)
    (e := claimLoss ε l u T) (m := M) (by rw [abs_of_nonneg hS]) (hq'.trans hm) (by linarith)).mono ?_ le_rfl le_rfl
  have h5 : (claimLoss ε l u T + 2 * M) ^ 2 / (T * τ) ≤ δ / 11 := by
    rw [div_le_iff₀ hA]
    have : (claimLoss ε l u T + 2 * M) ^ 2 ≤ B ^ 2 := pow_le_pow_left₀ (by positivity) (by linarith) 2
    linarith
  linarith

end Native

end Dusk
