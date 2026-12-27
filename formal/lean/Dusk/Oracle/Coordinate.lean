import Dusk.Oracle.Integral

/-!
# Coordinate, native primitive and price

`coordinate` solves `Y(t)/X(t) = quote/base` band by band and joins the solutions,
`native_primitive` encloses `-ln X(t)`, and `price_at_coordinate` evaluates the bounded price.
Each is shown to enclose the exact quantity of the real curve.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval

variable {S : Stored} {C : Config}

/-! ## Reserves on the real curve -/

theorem region_A_pos (C : Config) (m : ℝ) : 0 < (C.region m).A := by
  refine add_pos_of_pos_of_nonneg one_pos (sum_nonneg_map fun L => ?_)
  unfold Layer.cA
  split
  · exact le_rfl
  split
  · exact le_rfl
  · exact L.w_nonneg

/-- Every pair of positive reserves is a point of the curve, and only one. -/
theorem exists_point (C : Config) {x y : ℝ} (hx : 0 < x) (hy : 0 < y) :
    ∃ p : C.curve.Point, p.x = x ∧ p.y = y := by
  set G := C.curve
  have hG : ∀ t, G.R t = quoteSide C.Ls t / baseSide C.Ls t := fun t => rfl
  have hr : 0 < y / x := div_pos hy hx
  -- Bounds on the concentrated reserves that do not depend on the coordinate.
  obtain ⟨M, hM0, hM⟩ : ∃ M : ℝ, 0 < M ∧ ∀ t, (C.Ls.map fun L => L.x t).sum ≤ M ∧
      (C.Ls.map fun L => L.y t).sum ≤ M := by
    refine ⟨1 + (C.Ls.map fun L => L.w * (1 / L.l)).sum + (C.Ls.map fun L => L.w * L.u).sum, ?_, fun t => ?_⟩
    · have h1 : 0 ≤ (C.Ls.map fun L => L.w * (1 / L.l)).sum := sum_nonneg_map fun L =>
        mul_nonneg L.w_nonneg (one_div_nonneg.2 L.l_pos.le)
      have h2 : 0 ≤ (C.Ls.map fun L => L.w * L.u).sum := sum_nonneg_map fun L =>
        mul_nonneg L.w_nonneg (L.l_pos.trans L.l_lt).le
      linarith
    · have h1 : 0 ≤ (C.Ls.map fun L => L.w * (1 / L.l)).sum := sum_nonneg_map fun L =>
        mul_nonneg L.w_nonneg (one_div_nonneg.2 L.l_pos.le)
      have h2 : 0 ≤ (C.Ls.map fun L => L.w * L.u).sum := sum_nonneg_map fun L =>
        mul_nonneg L.w_nonneg (L.l_pos.trans L.l_lt).le
      have h3 : (C.Ls.map fun L => L.x t).sum ≤ (C.Ls.map fun L => L.w * (1 / L.l)).sum := by
        refine List.sum_le_sum fun L _ => mul_le_mul_of_nonneg_left ?_ L.w_nonneg
        have h4 := one_div_le_one_div_of_le L.l_pos (L.at'_mem t).1
        have h5 : 0 < 1 / L.u := one_div_pos.2 (L.l_pos.trans L.l_lt)
        linarith
      have h4 : (C.Ls.map fun L => L.y t).sum ≤ (C.Ls.map fun L => L.w * L.u).sum := by
        refine List.sum_le_sum fun L _ => mul_le_mul_of_nonneg_left ?_ L.w_nonneg
        linarith [(L.at'_mem t).2, L.l_pos]
      constructor <;> linarith
  have hs : ∀ t, 0 ≤ (C.Ls.map fun L => L.x t).sum ∧ 0 ≤ (C.Ls.map fun L => L.y t).sum := fun t =>
    ⟨sum_nonneg_map fun L => L.x_nonneg t, sum_nonneg_map fun L => L.y_nonneg t⟩
  -- Far left the ratio is small, far right it is large.
  obtain ⟨a, ha⟩ : ∃ a, G.R a ≤ y / x := by
    refine ⟨min 0 (Real.log (y / x / (1 + M))), ?_⟩
    set a := min 0 (Real.log (y / x / (1 + M)))
    have h0 : Real.exp a ≤ 1 := Real.exp_le_one_iff.2 (min_le_left _ _)
    have h1 : Real.exp a ≤ y / x / (1 + M) := by
      rw [← Real.exp_log (show 0 < y / x / (1 + M) by positivity)]
      exact Real.exp_le_exp.2 (min_le_right _ _)
    rw [hG, div_le_iff₀ (show 0 < baseSide C.Ls a from G.X_pos a)]
    have h2 : 1 / Real.exp a ≤ baseSide C.Ls a := by
      unfold baseSide; rw [Real.exp_neg, one_div]; linarith [(hs a).1]
    have h3 : quoteSide C.Ls a ≤ 1 + M := by unfold quoteSide; linarith [(hM a).2]
    have h4 : 1 + M ≤ y / x * (1 / Real.exp a) := by
      rw [mul_one_div, le_div_iff₀ (Real.exp_pos a)]
      rw [le_div_iff₀ (by positivity)] at h1
      linarith
    exact h3.trans (h4.trans (by gcongr))
  obtain ⟨b, hb⟩ : ∃ b, y / x ≤ G.R b := by
    refine ⟨max 0 (Real.log (y / x * (1 + M))), ?_⟩
    set b := max 0 (Real.log (y / x * (1 + M)))
    have h0 : Real.exp (-b) ≤ 1 := Real.exp_le_one_iff.2 (by linarith [le_max_left 0 (Real.log (y / x * (1 + M)))])
    have h1 : y / x * (1 + M) ≤ Real.exp b := by
      rw [← Real.exp_log (show 0 < y / x * (1 + M) by positivity)]
      exact Real.exp_le_exp.2 (le_max_right _ _)
    rw [hG, le_div_iff₀ (show 0 < baseSide C.Ls b from G.X_pos b)]
    have h2 : baseSide C.Ls b ≤ 1 + M := by unfold baseSide; linarith [(hM b).1]
    have h3 : Real.exp b ≤ quoteSide C.Ls b := by unfold quoteSide; linarith [(hs b).2]
    exact (mul_le_mul_of_nonneg_left h2 hr.le).trans (h1.trans h3)
  obtain ⟨t, ht⟩ := mem_range_of_exists_le_of_exists_ge G.R_cont ⟨a, ha⟩ ⟨b, hb⟩
  exact ⟨⟨x, y, t, hx, by rw [ht]; field_simp⟩, rfl, rfl⟩

/-! ## The band of a coordinate -/

/-- What the loops read from the band that holds the coordinate `t`. -/
structure Holds (C : Config) (B : Band) (t : ℝ) : Prop where
  left : (B.left.lo : ℝ) ≤ t * 2 ^ 56
  right : t * 2 ^ 56 ≤ B.right.hi
  sides : ∃ a b d : ℝ, 0 < a ∧ B.a.Has a ∧ B.b.Has b ∧ B.d.Has d ∧
    C.curve.X t = a / Real.exp t + b ∧ C.curve.Y t = a * Real.exp t + d
  low : (B.rLeft.lo : ℝ) ≤ C.curve.R t * 2 ^ 56
  high : ∀ q, B.rRight = some q → C.curve.R t * 2 ^ 56 ≤ q.hi

theorem positions_mem {first : Bool} {cuts : List (Interval × Interval)} {xs : List ℝ}
    (h : Positions first cuts xs) : ∀ z ∈ xs, ∃ c ∈ cuts, c.1.Has z := by
  induction h with
  | last h =>
    intro z hz
    rw [List.mem_singleton.1 hz]
    exact ⟨_, List.mem_cons_self, h⟩
  | cons h _ _ ih =>
    intro z hz
    rcases List.mem_cons.1 hz with rfl | hz
    · exact ⟨_, List.mem_cons_self, h⟩
    · obtain ⟨c, hc, h2⟩ := ih z hz
      exact ⟨c, List.mem_cons_of_mem _ hc, h2⟩

theorem lt_of_separated {p q : Interval} {x y : ℝ} (hx : p.Has x) (hy : q.Has y) (h : p.hi + 2 ≤ q.lo) :
    x < y := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have h1 : (p.hi : ℝ) + 2 ≤ q.lo := by exact_mod_cast h
  refine lt_of_mul_lt_mul_right (a := 2 ^ 56) ?_ hp.le
  linarith [hx.2, hy.1]

theorem cutRatio_has {v : Interval × Interval × Interval} {u i : Interval} {a b d x : ℝ}
    (ha : v.1.Has a) (hb : v.2.1.Has b) (hd : v.2.2.Has d) (hu : u.Has x) (h : cutRatio v u = some i) :
    i.Has ((a * x + d) / (a / x + b)) := by
  unfold cutRatio at h
  peel h with au hau
  peel h with q hq
  exact div_has (add_has (mul_has ha hu hau) hd) (add_has (div_has ha hu hq) hb) h

/-- **Some stored band holds the coordinate**, and its entries enclose the curve there. -/
theorem holds_band {Is : List LayerI} (hL : List.Forall₂ LayerI.Has Is C.Ls) {t : ℝ} (ht : t ≤ 32) :
    ∀ {rest : List (Interval × Interval)} {p : Interval × Interval} {first : Bool} {x : ℝ}
      {xs : List ℝ} {bs : List Band}, rest ≠ [] → Positions first (p :: rest) (x :: xs) →
      (p :: rest).Pairwise (fun p q => p.1.hi + 2 ≤ q.1.lo) → (∀ c ∈ p :: rest, c.1.lo ≤ c.1.hi) →
      (∀ I ∈ Is, (I.logLower ∈ (p :: rest).map Prod.fst ∨ I.logLower.hi ≤ p.1.hi) ∧
        (I.logUpper ∈ (p :: rest).map Prod.fst ∨ I.logUpper.hi ≤ p.1.hi)) →
      (∀ L ∈ C.Ls, (Real.log L.l ∈ xs ∨ Real.log L.l ≤ x) ∧ (Real.log L.u ∈ xs ∨ Real.log L.u ≤ x)) →
      buildBands Is first (p :: rest) = some bs → x ≤ t → ∃ B ∈ bs, Holds C B t
  | [], _, _, _, _, _, hne, _, _, _, _, _, _, _ => absurd rfl hne
  | q :: rest, p, first, x, xs, bs, _, hpos, hs, ho, hI, hLs, hb, hx => by
    have hp56 : (0 : ℝ) < 2 ^ 56 := by positivity
    obtain ⟨hs1, hs2⟩ := List.pairwise_cons.1 hs
    obtain ⟨hs3, -⟩ := List.pairwise_cons.1 hs2
    have hpq := hs1 q List.mem_cons_self
    obtain ⟨v, l, r, tail, hv, hl, hr, htail, rfl⟩ := buildBands_cons hb
    cases hpos with
    | @cons _ _ _ _ y _ ys hpx hpe hrest =>
    -- The next cut and everything after it.
    have hqy : q.1.Has y := by cases hrest with | last h => exact h | cons h _ _ => exact h
    have hxy : x < y := lt_of_separated hpx hqy hpq
    have hafter : ∀ z ∈ y :: ys, y ≤ z := by
      intro z hz
      rcases List.mem_cons.1 hz with rfl | hz'
      · exact le_rfl
      · cases hrest with
        | last _ => cases hz'
        | cons _ _ hrest' =>
          obtain ⟨c, hc, h2⟩ := positions_mem hrest' z hz'
          exact (lt_of_separated hqy h2 (hs3 c hc)).le
    by_cases hty : t ≤ y
    · -- This band. Its coefficients are taken at a point `m` strictly inside.
      refine ⟨_, List.mem_cons_self, ?_⟩
      have hm : p.1.hi < middle p.1 q.1 ∧ middle p.1 q.1 < q.1.lo := by unfold middle; omega
      generalize middle p.1 q.1 = m at hv hm
      have hgap : ∀ L ∈ C.Ls, (Real.log L.l ≤ x ∨ y ≤ Real.log L.l) ∧ (Real.log L.u ≤ x ∨ y ≤ Real.log L.u) := by
        intro L hLm
        obtain ⟨h1, h2⟩ := hLs L hLm
        exact ⟨h1.symm.imp id (hafter _), h2.symm.imp id (hafter _)⟩
      have hmid : (m : ℝ) / 2 ^ 56 ∈ Ioo x y :=
        ⟨lt_of_hi_lt hpx hm.1, lt_of_lt_lo hqy hm.2⟩
      have hap : ∀ c ∈ (p :: q :: rest).map Prod.fst, Apart c m := by
        intro c hc
        obtain ⟨c', hc', rfl⟩ := List.mem_map.1 hc
        have h0 := ho c' hc'
        unfold Apart
        rcases List.mem_cons.1 hc' with rfl | hc'
        · omega
        rcases List.mem_cons.1 hc' with rfl | hc'
        · omega
        · have := hs3 c' hc'
          have := ho q (List.mem_cons_of_mem _ List.mem_cons_self)
          omega
      have hIm : ∀ I ∈ Is, Apart I.logLower m ∧ Apart I.logUpper m := by
        intro I hIm
        obtain ⟨h1, h2⟩ := hI I hIm
        constructor
        · rcases h1 with h1 | h1
          · exact hap _ h1
          · exact Or.inr (by omega)
        · rcases h2 with h2 | h2
          · exact hap _ h2
          · exact Or.inr (by omega)
      obtain ⟨hA, hB, hD⟩ := rawCoefficients_has hL hIm hv
      have hsides : ∀ z ∈ Icc x y, C.curve.X z = (C.region (m / 2 ^ 56)).A / Real.exp z + (C.region (m / 2 ^ 56)).B ∧
          C.curve.Y z = (C.region (m / 2 ^ 56)).A * Real.exp z + (C.region (m / 2 ^ 56)).D := fun z hz =>
        ⟨baseSide_eq (side_of_gap hgap hmid hz), quoteSide_eq (side_of_gap hgap hmid hz)⟩
      have hratio : ∀ z ∈ Icc x y, ∀ {u i : Interval}, u.Has (Real.exp z) → cutRatio v u = some i →
          i.Has (C.curve.R z) := by
        intro z hz u i hu hi
        have := cutRatio_has hA hB hD hu hi
        rwa [← (hsides z hz).1, ← (hsides z hz).2] at this
      have hmono := C.curve.R_strictMono.monotone
      refine ⟨?_, ?_, ⟨_, _, _, region_A_pos C _, hA, hB, hD, (hsides t ⟨hx, hty⟩).1, (hsides t ⟨hx, hty⟩).2⟩, ?_, ?_⟩
      · exact hpx.1.trans (by gcongr)
      · exact le_trans (by gcongr) hqy.2
      · unfold leftRatio at hl
        split at hl
        · cases hl
          have := C.curve.R_pos t
          simp only [zero, Int.cast_zero]; positivity
        · rename_i hf
          have h1 := hratio x ⟨le_rfl, hxy.le⟩ (hpe (by simpa using hf)) hl
          exact h1.1.trans (mul_le_mul_of_nonneg_right (hmono hx) hp56.le)
      · intro w hw
        unfold rightRatio at hr
        split at hr
        · cases hr; cases hw
        · rename_i hf
          obtain ⟨i, hi, rfl⟩ := Option.map_eq_some_iff.1 hr
          cases hw
          have hqe : q.2.Has (Real.exp y) := by
            cases hrest with
            | last _ => simp at hf
            | cons _ h _ => exact h rfl
          have h1 := hratio y ⟨hxy.le, le_rfl⟩ hqe hi
          exact le_trans (mul_le_mul_of_nonneg_right (hmono hty) hp56.le) h1.2
    · -- A later band.
      rw [not_le] at hty
      have hne : rest ≠ [] := by
        rintro rfl
        cases hrest with
        | last _ => linarith
      have hq := ho q (List.mem_cons_of_mem _ List.mem_cons_self)
      obtain ⟨B, hB, h⟩ := holds_band hL ht hne hrest hs2 (fun c hc => ho c (List.mem_cons_of_mem _ hc))
        (by
          intro I hIm
          obtain ⟨h1, h2⟩ := hI I hIm
          constructor
          · rcases h1 with h1 | h1
            · rw [List.map_cons] at h1
              rcases List.mem_cons.1 h1 with h1 | h1
              · right; rw [h1]; omega
              · exact Or.inl h1
            · right; omega
          · rcases h2 with h2 | h2
            · rw [List.map_cons] at h2
              rcases List.mem_cons.1 h2 with h2 | h2
              · right; rw [h2]; omega
              · exact Or.inl h2
            · right; omega)
        (by
          intro L hLm
          obtain ⟨h1, h2⟩ := hLs L hLm
          constructor
          · rcases h1 with h1 | h1
            · rcases List.mem_cons.1 h1 with h1 | h1
              · right; rw [h1]
              · exact Or.inl h1
            · right; linarith
          · rcases h2 with h2 | h2
            · rcases List.mem_cons.1 h2 with h2 | h2
              · right; rw [h2]
              · exact Or.inl h2
            · right; linarith) htail hty.le
      exact ⟨B, List.mem_cons_of_mem _ hB, h⟩

namespace Stored

theorem exists_band (hS : S.Encloses C) (hne : S.layers ≠ []) {t : ℝ} (h1 : -32 ≤ t) (h2 : t ≤ 32) :
    ∃ B ∈ S.bands, Holds C B t := by
  obtain ⟨xs, hpos, hLs⟩ := hS.positions hne
  have hb := hS.bands hne
  have hsort := hS.sorted
  have hord := hS.ordered
  have hmem := hS.mem
  cases hcuts : S.cuts with
  | nil => rw [hcuts] at hpos; cases hpos
  | cons p rest =>
    rw [hcuts] at hpos hb hsort hord hmem
    have hr : rest ≠ [] := by rintro rfl; cases hpos
    exact holds_band hS.layers h2 hr hpos hsort hord
      (fun I hI => ⟨Or.inl (hmem I hI).1, Or.inl (hmem I hI).2⟩)
      (fun L hL => ⟨Or.inl (hLs L hL).1, Or.inl (hLs L hL).2⟩) hb h1

end Stored

/-! ## The coordinate of a reserve pair -/

/-- `u` on one band: the positive root of `a u² + (d - r b) u - r a`. -/
def bandRoot (r a b d : Interval) : Option Interval := do
  let rb ← r.mul b
  let v := d.sub rb
  let vv ← v.mul v
  let aa ← a.mul a
  let ra2 ← r.mul aa
  let root ← (vv.add (ra2.scale 4)).sqrt
  if 0 < v.lo then do
    let ra ← r.mul a
    (ra.scale 2).div (v.add root)
  else (root.sub v).div (a.scale 2)

theorem bandRoot_has {r a b d i : Interval} {ρ A B D u : ℝ} (hr : r.Has ρ) (ha : a.Has A) (hb : b.Has B)
    (hd : d.Has D) (hA : 0 < A) (hρ : 0 < ρ) (hu : 0 < u) (he : A * u + D = ρ * (A / u + B))
    (h : bandRoot r a b d = some i) : i.Has u := by
  unfold bandRoot at h
  peel h with rb hrb
  peel h with vv hvv
  peel h with aa haa
  peel h with ra2 hra2
  peel h with root hroot
  have e1 := sub_has hd (mul_has hr hb hrb)
  have e2 := add_has (mul_has e1 e1 hvv) (scale_has (mul_has hr (mul_has ha ha haa) hra2) 4)
  have e3 := sqrt_has e2 hroot
  -- The root of the discriminant is `2 A u + v`.
  have hroot' : √((D - ρ * B) * (D - ρ * B) + ρ * (A * A) * (4 : ℤ)) = 2 * A * u + (D - ρ * B) := by
    have hv : D - ρ * B = ρ * A / u - A * u := by
      rw [mul_add, ← mul_div_assoc] at he; linarith
    have hpos : 0 < 2 * A * u + (D - ρ * B) := by
      rw [hv]
      have := div_pos (mul_pos hρ hA) hu
      have := mul_pos hA hu
      linarith
    rw [show (D - ρ * B) * (D - ρ * B) + ρ * (A * A) * (4 : ℤ) = (2 * A * u + (D - ρ * B)) ^ 2 by
      rw [hv]; push_cast; field_simp; ring]
    exact Real.sqrt_sq hpos.le
  rw [hroot'] at e3
  have hsum : u * (D - ρ * B + (2 * A * u + (D - ρ * B))) = ρ * A * 2 := by
    have : D - ρ * B = ρ * A / u - A * u := by
      rw [mul_add, ← mul_div_assoc] at he; linarith
    rw [this]; field_simp; ring
  split at h
  · peel h with ra hra
    have h0 := add_has e1 e3
    have := div_has (scale_has (mul_has hr ha hra) 2) h0 h
    convert this using 1
    rw [eq_div_iff (div_ne_zero h0 h), hsum]; push_cast; ring
  · have := div_has (sub_has e3 e1) (scale_has ha 2) h
    convert this using 1
    push_cast; field_simp; ring

/-- Joins the hull so far with one more interval. -/
def join : Option Interval → Interval → Option Interval
  | none, i => some i
  | some h, i => some ⟨min h.lo i.lo, max h.hi i.hi⟩

theorem join_new {h : Option Interval} {i : Interval} {x : ℝ} (hx : i.Has x) :
    ∃ k, join h i = some k ∧ k.Has x := by
  cases h with
  | none => exact ⟨i, rfl, hx⟩
  | some h =>
    refine ⟨_, rfl, ?_, ?_⟩
    · exact le_trans (by exact_mod_cast min_le_right h.lo i.lo) hx.1
    · exact hx.2.trans (by exact_mod_cast le_max_right h.hi i.hi)

theorem join_old {h i : Interval} {x : ℝ} (hx : h.Has x) : ∃ k, join (some h) i = some k ∧ k.Has x := by
  refine ⟨_, rfl, ?_, ?_⟩
  · exact le_trans (by exact_mod_cast min_le_left h.lo i.lo) hx.1
  · exact hx.2.trans (by exact_mod_cast le_max_left h.hi i.hi)

def Band.below (B : Band) (r : Interval) : Prop := r.hi < B.rLeft.lo
def Band.above (B : Band) (r : Interval) : Prop := ∃ q, B.rRight = some q ∧ q.hi < r.lo

instance (B : Band) (r : Interval) : Decidable (B.below r) := by unfold Band.below; infer_instance
instance (B : Band) (r : Interval) : Decidable (B.above r) :=
  match h : B.rRight with
  | none => isFalse (by rintro ⟨q, hq, -⟩; rw [h] at hq; cases hq)
  | some q => if h2 : q.hi < r.lo then isTrue ⟨q, h, h2⟩ else
      isFalse (by rintro ⟨q', hq, h3⟩; rw [h] at hq; cases hq; exact h2 h3)

/-- One band of `coordinate_uncached`. A band whose enclosure of `u` reaches zero refuses the
call (`none`): the other bands' union need not hold the point. The flag in the state, which once
recorded a dropped band, is passed through unchanged and so is never raised. -/
def coordinateStep (r : Interval) (s : Option Interval × Bool) (B : Band) :
    Option (Option Interval × Bool) :=
  if B.below r ∨ B.above r then some s
  else do
    let u ← bandRoot r B.a B.b B.d
    if u.lo ≤ 0 then none
    else do
      let t ← u.ln
      if B.left.lo ≤ t.hi ∧ t.lo ≤ B.right.hi then
        return (join s.1 ⟨max t.lo B.left.lo, min t.hi B.right.hi⟩, s.2)
      else return s

theorem coordinateStep_mono {r : Interval} {s s' : Option Interval × Bool} {B : Band} {x : ℝ}
    (h : coordinateStep r s B = some s') : s'.2 = s.2 ∧
      ((∃ i, s.1 = some i ∧ i.Has x) → ∃ i, s'.1 = some i ∧ i.Has x) := by
  unfold coordinateStep at h
  split at h
  · cases h; exact ⟨rfl, id⟩
  peel h with u hu
  split at h
  · cases h
  peel h with t ht
  split at h
  · cases h
    refine ⟨rfl, ?_⟩
    rintro ⟨i, hi, hx⟩
    dsimp only
    rw [hi]; exact join_old hx
  · cases h; exact ⟨rfl, id⟩

theorem coordinateFold_mono {r : Interval} {x : ℝ} : ∀ {bs : List Band} {s s' : Option Interval × Bool},
    bs.foldlM (coordinateStep r) s = some s' → s'.2 = s.2 ∧
      ((∃ i, s.1 = some i ∧ i.Has x) → ∃ i, s'.1 = some i ∧ i.Has x)
  | [], s, s', h => by
    simp only [List.foldlM_nil, Option.pure_def, Option.some.injEq] at h
    subst h; exact ⟨rfl, id⟩
  | B :: bs, s, s', h => by
    rw [List.foldlM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨m, hm, h⟩ := h
    obtain ⟨a1, a2⟩ := coordinateStep_mono (x := x) hm
    obtain ⟨b1, b2⟩ := coordinateFold_mono (x := x) h
    exact ⟨b1.trans a1, fun hs => b2 (a2 hs)⟩

/-- At the band that holds `t`, the hull catches `t`: the step refuses otherwise. -/
theorem coordinateStep_has {r : Interval} {s s' : Option Interval × Bool} {B : Band} {t : ℝ}
    (hB : Holds C B t) (hr : r.Has (C.curve.R t)) (h : coordinateStep r s B = some s') :
    ∃ i, s'.1 = some i ∧ i.Has t := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  obtain ⟨A, b, d, hA, ha, hb, hd, hX, hY⟩ := hB.sides
  have hR := C.curve.R_pos t
  unfold coordinateStep at h
  split at h
  · -- The ratio lies in the band's range, so the band is not skipped.
    rename_i hskip
    exfalso
    rcases hskip with h1 | ⟨q, hq, h1⟩
    · have h2 : (r.hi : ℝ) < B.rLeft.lo := by exact_mod_cast h1
      linarith [hB.low, hr.2]
    · have h2 : (q.hi : ℝ) < r.lo := by exact_mod_cast h1
      linarith [hB.high q hq, hr.1]
  peel h with u hu
  have hroot : u.Has (Real.exp t) := by
    refine bandRoot_has hr ha hb hd hA hR (Real.exp_pos t) ?_ hu
    rw [← hX, ← hY]
    unfold Guided.R
    field_simp [(C.curve.X_pos t).ne']
  split at h
  · cases h
  peel h with v hv
  have hlog := (ln_has hroot hv).2
  rw [Real.log_exp] at hlog
  split at h
  · cases h
    refine join_new ⟨?_, ?_⟩
    · simp only [Int.cast_max]; exact max_le hlog.1 hB.left
    · simp only [Int.cast_min]; exact le_min hlog.2 hB.right
  · rename_i hout
    exfalso
    refine hout ⟨?_, ?_⟩
    · exact_mod_cast hB.left.trans hlog.2
    · exact_mod_cast hlog.1.trans hB.right

theorem coordinateFold_has {r : Interval} {B : Band} {t : ℝ} (hB : Holds C B t)
    (hr : r.Has (C.curve.R t)) : ∀ {bs : List Band} {s s' : Option Interval × Bool}, B ∈ bs →
      bs.foldlM (coordinateStep r) s = some s' → ∃ i, s'.1 = some i ∧ i.Has t
  | [], _, _, hm, _ => by cases hm
  | B' :: bs, s, s', hm, h => by
    rw [List.foldlM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨m, hstep, h⟩ := h
    rcases List.mem_cons.1 hm with rfl | hm
    · exact (coordinateFold_mono (x := t) h).2 (coordinateStep_has hB hr hstep)
    · exact coordinateFold_has hB hr hm h

/-- `PRICE_SCALE`. -/
def priceScale : ℕ := 10 ^ 18

/-- A reserve pair as the program holds it: base and quote. -/
abbrev Reserves := ℕ × ℕ

/-- The curve point of a reserve pair, for a curve centred at `center / PRICE_SCALE`. -/
structure IsPoint (C : Config) (center : ℕ) (z : Reserves) (p : C.curve.Point) : Prop where
  x : p.x = z.1
  y : p.y * (center / priceScale) = z.2

/-- The ratio that `coordinate_uncached` solves for, `quote / base · PRICE_SCALE / center`: the
product of two ratios, or, when that product rounds down to zero, the single quotient. -/
def reserveRatio (center : ℕ) (z : Reserves) : Option Interval := do
  let q ← ratio z.2 z.1
  let k ← ratio priceScale center
  let p ← q.mul k
  if p.lo = 0 then ratioOfProducts z.2 priceScale z.1 center else some p

/-- Either quotient encloses the exact ratio. -/
theorem reserveRatio_has {center : ℕ} {z : Reserves} {r : Interval} (h : reserveRatio center z = some r) :
    r.Has ((z.2 : ℝ) / z.1 * (priceScale / center)) := by
  unfold reserveRatio at h
  peel h with q hq
  peel h with k hk
  peel h with p hp
  split at h
  · have := ratioOfProducts_has h
    rwa [mul_div_mul_comm] at this
  · cases h
    exact mul_has (ratio_has hq) (ratio_has hk) hp

namespace Stored

variable (S) in
/-- `coordinate_uncached`. When the product of the two ratios rounds down to zero, the ratio is the
single quotient instead. The flag, once set for a dropped band, is always `false` now
(`coordinate_flag`): a band that cannot enclose its root refuses the call. -/
def coordinate (center : ℕ) (z : Reserves) : Option (Interval × Bool) := do
  let r ← reserveRatio center z
  if S.layers.isEmpty then do
    let l ← r.ln
    let t ← l.divideInteger 2
    return (t, false)
  else do
    let s ← S.bands.foldlM (coordinateStep r) (none, false)
    let t ← s.1
    return (t, s.2)

variable (C) in
/-- The range in which the band table covers the curve: a price within `e^64` of the center. -/
def InRange (S : Stored) (t : ℝ) : Prop := S.layers ≠ [] → -32 ≤ t ∧ t ≤ 32

theorem ratio_eq {center : ℕ} (hc : 0 < center) {z : Reserves} {p : C.curve.Point}
    (hp : IsPoint C center z p) : (z.2 : ℝ) / z.1 * (priceScale / center) = C.curve.R p.t := by
  have h1 := p.x_pos
  have h2 : (0 : ℝ) < center := by exact_mod_cast hc
  have h3 : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
  rw [← hp.x, ← hp.y, p.on]
  field_simp

/-- **The flag for a dropped band is never raised**: every band is enclosed or the call refuses. -/
theorem coordinate_flag {center : ℕ} {z : Reserves} {i : Interval} {f : Bool}
    (h : S.coordinate center z = some (i, f)) : f = false := by
  unfold coordinate at h
  peel h with r hr
  split at h
  · peel h with l hl
    peel h with t ht
    cases h; rfl
  · peel h with s hs
    peel h with t ht
    simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨-, rfl⟩ := h
    exact (coordinateFold_mono (x := 0) hs).1

/-- **The computed coordinate encloses the exact one**, for either flag (it is always `false`,
`coordinate_flag`). -/
theorem coordinate_has (hS : S.Encloses C) {center : ℕ} (hc : 0 < center) {z : Reserves}
    {p : C.curve.Point} (hp : IsPoint C center z p) (hrange : S.InRange p.t) {i : Interval} {f : Bool}
    (h : S.coordinate center z = some (i, f)) : i.Has p.t := by
  unfold coordinate at h
  peel h with r hr
  have hrho := reserveRatio_has hr
  rw [ratio_eq hc hp] at hrho
  split at h
  · rename_i he
    peel h with l hl
    peel h with t ht
    cases h
    have hnil : C.Ls = [] := by
      have := hS.layers
      rw [List.isEmpty_iff.1 he] at this
      exact List.forall₂_nil_left_iff.1 this
    have hR : C.curve.R p.t = Real.exp (2 * p.t) := by
      change quoteSide C.Ls p.t / baseSide C.Ls p.t = _
      rw [hnil]
      simp only [quoteSide, baseSide, List.map_nil, List.sum_nil, add_zero]
      rw [← Real.exp_sub]; congr 1; ring
    rw [hR] at hrho
    have := (divideInteger_has (ln_has hrho hl).2 ht).2
    rw [Real.log_exp] at this
    convert this using 1
    push_cast; ring
  · rename_i he
    have hne : S.layers ≠ [] := fun h0 => he (List.isEmpty_iff.2 h0)
    obtain ⟨h1, h2⟩ := hrange hne
    obtain ⟨B, hB, hold⟩ := exists_band hS hne h1 h2
    peel h with s hs
    peel h with t ht
    simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, -⟩ := h
    obtain ⟨j, hj, h3⟩ := coordinateFold_has hold hrho hB hs
    rw [ht] at hj; cases hj; exact h3

end Stored

end Oracle

end Dusk
