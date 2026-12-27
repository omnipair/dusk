import Dusk.Curve.Fit

/-!
# A core within a shoulder fits its real curve

`Nested.point_error` bounds the program's reserves at any price of the range, `rounded_nested`
every boundary and claim of `ConcentratedCurveCache::geometry`, and `fits_nested` adds the
solver's equations. The solver works with the claims of one fixed scale, `10^18`, where the
two halves of the liquidity are exact and only two floors per claim remain.
-/

namespace Dusk

namespace Native

namespace Frame

variable {f : Frame} {t : ℕ}

/-! ## A core within a shoulder -/

/-- The core of a frame at scale one, and its shoulder. The cache halves the liquidity. -/
def coreLayer (f : Frame) : Layer := ⟨f.sigma / 2, f.coreLower / sqrtScale, f.coreUpper / sqrtScale⟩
def outerLayer (f : Frame) : Layer := ⟨f.sigma / 2, f.outerLower / sqrtScale, f.outerUpper / sqrtScale⟩

/-- The real curve of a frame with a core and a shoulder. -/
def shoulderCurve (f : Frame) : Shape := nestedShape (1 - f.sigma) f.coreLayer f.outerLayer

/-- The integer layers at the scale `t`. -/
def coreInt (f : Frame) (t : ℕ) : IntLayer := ⟨(f.layers t + 1) / 2, f.coreLower, f.coreUpper⟩
def outerInt (f : Frame) (t : ℕ) : IntLayer :=
  ⟨f.layers t - (f.layers t + 1) / 2, f.outerLower, f.outerUpper⟩

theorem geometry_nested (hn : f.nested = true) :
    f.geometry t = .ofLayers (t - f.layers t) (f.coreInt t) (f.outerInt t) := by
  unfold geometry; rw [hn]; rfl

/-- The ranges a frame with two layers must have. -/
structure Nested (f : Frame) : Prop where
  pos : 0 < f.outerLower
  low : f.outerLower < f.coreLower
  mid : f.coreLower < f.coreUpper
  high : f.coreUpper < f.outerUpper

/-- At a price of zero a shoulder would hold no more base than its neighbour. -/
theorem point_zero {tail : ℕ} {core outer : IntLayer} (h : outer.lower = 0) :
    (Geometry.pointIn tail core outer outer.lower).1 ≤ (Geometry.pointIn tail core outer core.lower).1 := by
  have e1 : (layerAt core core.lower).1 = core.baseAt core.lower - core.baseAt core.upper := by
    unfold layerAt; rw [ite_eq_left le_rfl]
  have e2 : (layerAt core outer.lower).1 = core.baseAt core.lower - core.baseAt core.upper := by
    unfold layerAt; rw [ite_eq_left (h ▸ Nat.zero_le _)]
  have e3 : (layerAt outer outer.lower).1 = outer.baseAt outer.lower - outer.baseAt outer.upper := by
    unfold layerAt; rw [ite_eq_left le_rfl]
  have e4 : outer.baseAt outer.lower = 0 := by rw [h]; unfold IntLayer.baseAt; exact Nat.div_zero _
  have e5 : ∀ n : ℕ, n / outer.lower = 0 := by intro n; rw [h]; exact Nat.div_zero _
  unfold Geometry.pointIn
  dsimp only
  rw [e1, e2, e3, e4, e5, Nat.zero_add, Nat.zero_sub, Nat.add_zero]
  exact (Nat.le_add_left _ _).trans (Nat.le_add_right _ _)

theorem Accepts.nested (hn : f.nested = true) (h : f.Accepts t) : f.Nested := by
  unfold Accepts at h
  rw [geometry_nested hn, hn] at h
  simp only [ite_true] at h
  obtain ⟨hord, -, h1, h2, h3⟩ := h
  refine ⟨?_, h1, h2, h3⟩
  rcases Nat.eq_zero_or_pos f.outerLower with h0 | h0
  · exfalso
    have h4 := hord.1
    simp only [Geometry.ofLayers, List.map_cons, List.map_nil, List.pairwise_cons, List.mem_cons,
      List.not_mem_nil, or_false, forall_eq_or_imp, forall_eq] at h4
    exact absurd h4.2.2.1.1 (not_lt.2 (point_zero h0))
  · exact h0

namespace Nested

variable (h : f.Nested)
include h

theorem outer_pos : (0 : ℚ) < f.outerLower / sqrtScale :=
  div_pos (by exact_mod_cast h.pos) IntLayer.scale_pos
theorem low' : (f.outerLower : ℚ) / sqrtScale < f.coreLower / sqrtScale :=
  div_lt_div_of_pos_right (by exact_mod_cast h.low) IntLayer.scale_pos
theorem mid' : (f.coreLower : ℚ) / sqrtScale < f.coreUpper / sqrtScale :=
  div_lt_div_of_pos_right (by exact_mod_cast h.mid) IntLayer.scale_pos
theorem high' : (f.coreUpper : ℚ) / sqrtScale < f.outerUpper / sqrtScale :=
  div_lt_div_of_pos_right (by exact_mod_cast h.high) IntLayer.scale_pos

theorem core_proper : f.coreLayer.Proper :=
  ⟨div_nonneg sigma_nonneg (by norm_num), h.outer_pos.trans h.low', h.mid'⟩
theorem outer_proper : f.outerLayer.Proper :=
  ⟨div_nonneg sigma_nonneg (by norm_num), h.outer_pos, h.low'.trans (h.mid'.trans h.high')⟩

theorem valid (hs : f.share < shareScale) : f.shoulderCurve.Valid :=
  nestedShape_valid (by linarith [sigma_lt_one hs]) h.core_proper h.outer_proper h.low' h.high'

/-- Reserves at a price in the range: one floor for the tail, one for each layer, and the
liquidity that rounding moves between them. -/
theorem point_error (hs : f.share < shareScale) {q : ℕ} (hl : f.outerLower ≤ q) (hu : q ≤ f.outerUpper) :
    |((Geometry.pointIn (t - f.layers t) (f.coreInt t) (f.outerInt t) q).1 : ℚ) -
        t * f.shoulderCurve.X (q / sqrtScale)| ≤ 3 + 5 / 2 * (1 / (f.outerLower / sqrtScale)) ∧
      |((Geometry.pointIn (t - f.layers t) (f.coreInt t) (f.outerInt t) q).2 : ℚ) -
        t * f.shoulderCurve.Y (q / sqrtScale)| ≤ 3 + 5 / 2 * (f.outerUpper / sqrtScale) := by
  have hS := IntLayer.scale_pos
  have hq : 0 < q := h.pos.trans_le hl
  have hl0 := h.outer_pos
  have hlo := h.low'
  have hmid := h.mid'
  have hhi := h.high'
  have hlp : (f.outerLower : ℚ) / sqrtScale ≤ q / sqrtScale :=
    div_le_div_of_nonneg_right (by exact_mod_cast hl) hS.le
  have hpu : (q : ℚ) / sqrtScale ≤ f.outerUpper / sqrtScale :=
    div_le_div_of_nonneg_right (by exact_mod_cast hu) hS.le
  have hsg := sigma_nonneg (f := f)
  have hcf := layers_floor (f := f) (t := t)
  have hcle := layers_le (t := t) hs
  have ht0 : (0 : ℚ) ≤ t := Nat.cast_nonneg _
  obtain ⟨hcore, houter⟩ := split_error t f.share
  have e1 : ((t : ℚ) * f.share / shareScale) / 2 = t * (f.sigma / 2) := by unfold sigma; ring
  rw [e1] at hcore houter
  have hL : (0 : ℚ) ≤ t * (f.sigma / 2) := by positivity
  have c1 := (f.coreInt t).layerAt_error hL (h.pos.trans h.low) h.mid q
  have o1 := (f.outerInt t).layerAt_error hL h.pos (h.low.trans (h.mid.trans h.high)) q
  have x1 : ((f.coreInt t).real (t * (f.sigma / 2))).X (q / sqrtScale) =
    t * f.coreLayer.X (q / sqrtScale) := Layer.X_mul _ _ _ _ _
  have x2 : ((f.outerInt t).real (t * (f.sigma / 2))).X (q / sqrtScale) =
    t * f.outerLayer.X (q / sqrtScale) := Layer.X_mul _ _ _ _ _
  have y1 : ((f.coreInt t).real (t * (f.sigma / 2))).Y (q / sqrtScale) =
    t * f.coreLayer.Y (q / sqrtScale) := Layer.Y_mul _ _ _ _ _
  have y2 : ((f.outerInt t).real (t * (f.sigma / 2))).Y (q / sqrtScale) =
    t * f.outerLayer.Y (q / sqrtScale) := Layer.Y_mul _ _ _ _ _
  rw [x1, y1] at c1
  rw [x2, y2] at o1
  -- The tail, with the liquidity error `d`.
  have b := (⟨t - f.layers t, 0, 0⟩ : IntLayer).baseAt_floor hq
  have r := (⟨t - f.layers t, 0, 0⟩ : IntLayer).quoteAt_floor q
  have htail : ((t - f.layers t : ℕ) : ℚ) = t * (1 - f.sigma) + (t * f.sigma - f.layers t) := by
    push_cast [Nat.cast_sub hcle]; ring
  dsimp only at b r
  rw [htail] at b r
  have hd0 : 0 ≤ t * f.sigma - f.layers t := by linarith [hcf.1]
  have hd1 : t * f.sigma - f.layers t ≤ 1 := by linarith [hcf.2]
  generalize t * f.sigma - (f.layers t : ℚ) = d at b r hd0 hd1
  -- Errors at a price of the range, against the ends of the range.
  have inv : ∀ {a m p : ℚ}, 0 ≤ a → a ≤ m → (f.outerLower : ℚ) / sqrtScale ≤ p →
      a / p ≤ m * (1 / (f.outerLower / sqrtScale)) := by
    intro a m p ha ham hp
    refine (div_le_div_of_nonneg_left ha hl0 hp).trans ?_
    rw [div_eq_mul_one_div]
    exact mul_le_mul_of_nonneg_right ham (by positivity)
  have i1 := inv hd0 hd1 hlp
  have i1' : 0 ≤ d / ((q : ℚ) / sqrtScale) := div_nonneg hd0 (hl0.trans_le hlp).le
  have i2 := inv (abs_nonneg _) hcore hlo.le
  have i3 := inv (abs_nonneg _) houter le_rfl
  have j1 : d * ((q : ℚ) / sqrtScale) ≤ 1 * (f.outerUpper / sqrtScale) :=
    mul_le_mul hd1 hpu (hl0.trans_le hlp).le (by norm_num)
  have j1' : 0 ≤ d * ((q : ℚ) / sqrtScale) := mul_nonneg hd0 (hl0.trans_le hlp).le
  have j2 := mul_le_mul hcore hhi.le (hl0.trans (hlo.trans hmid)).le (by norm_num)
  have j3 := mul_le_mul_of_nonneg_right houter (hl0.trans (hlo.trans (hmid.trans hhi))).le
  have cx := abs_le.1 (c1.1.trans (add_le_add_right i2 1))
  have ox := abs_le.1 (o1.1.trans (add_le_add_right i3 1))
  have cy := abs_le.1 (c1.2.trans (add_le_add_right j2 1))
  have oy := abs_le.1 (o1.2.trans (add_le_add_right j3 1))
  have i0 : 0 < 1 / ((f.outerLower : ℚ) / sqrtScale) := by positivity
  have j0 : 0 < (f.outerUpper : ℚ) / sqrtScale := hl0.trans (hlo.trans (hmid.trans hhi))
  constructor
  · have hX : f.shoulderCurve.X (q / sqrtScale) = (1 - f.sigma) / (q / sqrtScale) +
        f.coreLayer.X (q / sqrtScale) + f.outerLayer.X (q / sqrtScale) := rfl
    have hP : ((Geometry.pointIn (t - f.layers t) (f.coreInt t) (f.outerInt t) q).1 : ℚ) =
        (⟨t - f.layers t, 0, 0⟩ : IntLayer).baseAt q + (layerAt (f.coreInt t) q).1 +
          (layerAt (f.outerInt t) q).1 := by
      unfold Geometry.pointIn IntLayer.baseAt; push_cast; rfl
    rw [hX, hP, abs_le]
    rw [add_div] at b
    have e2 : (t : ℚ) * (1 - f.sigma) / (q / sqrtScale) = t * ((1 - f.sigma) / (q / sqrtScale)) := by ring
    rw [e2] at b
    constructor <;> linarith [b.1, b.2, cx.1, cx.2, ox.1, ox.2]
  · have hY : f.shoulderCurve.Y (q / sqrtScale) = (1 - f.sigma) * (q / sqrtScale) +
        f.coreLayer.Y (q / sqrtScale) + f.outerLayer.Y (q / sqrtScale) := rfl
    have hP : ((Geometry.pointIn (t - f.layers t) (f.coreInt t) (f.outerInt t) q).2 : ℚ) =
        (⟨t - f.layers t, 0, 0⟩ : IntLayer).quoteAt q + (layerAt (f.coreInt t) q).2 +
          (layerAt (f.outerInt t) q).2 := by
      unfold Geometry.pointIn IntLayer.quoteAt; push_cast; rfl
    rw [hY, hP, abs_le]
    constructor <;> linarith [r.1, r.2, cy.1, cy.2, oy.1, oy.2]

/-- Claims of the integer layers of any liquidity, at any scale. -/
theorem claim_error {T e₁ e₂ : ℚ} {L₁ L₂ : ℕ} (h1 : |(L₁ : ℚ) - T * (f.sigma / 2)| ≤ e₁)
    (h2 : |(L₂ : ℚ) - T * (f.sigma / 2)| ≤ e₂) (i : ℕ) :
    let core : IntLayer := ⟨L₁, f.coreLower, f.coreUpper⟩
    let outer : IntLayer := ⟨L₂, f.outerLower, f.outerUpper⟩
    |((core.baseClaim (sides i).1 + outer.baseClaim (sides i).2 : ℤ) : ℚ) - T * f.shoulderCurve.a i| ≤
        2 + (e₁ + e₂) * (1 / (f.outerLower / sqrtScale)) ∧
      |((core.quoteClaim (sides i).1 + outer.quoteClaim (sides i).2 : ℤ) : ℚ) - T * f.shoulderCurve.b i| ≤
        2 + (e₁ + e₂) * (f.outerUpper / sqrtScale) := by
  intro core outer
  have hl0 := h.outer_pos
  have hlo := h.low'
  have hhi := h.high'
  have hu0 : (0 : ℚ) < f.coreUpper / sqrtScale := hl0.trans (hlo.trans h.mid')
  have a1 := core.baseClaim_error (L := T * (f.sigma / 2)) (h.pos.trans h.low) h.mid (sides i).1
  have a2 := outer.baseClaim_error (L := T * (f.sigma / 2)) h.pos (h.low.trans (h.mid.trans h.high)) (sides i).2
  have b1 := core.quoteClaim_error (L := T * (f.sigma / 2)) h.mid (sides i).1
  have b2 := outer.quoteClaim_error (L := T * (f.sigma / 2)) (h.low.trans (h.mid.trans h.high)) (sides i).2
  have x1 : (core.real (T * (f.sigma / 2))).baseClaim (sides i).1 = T * f.coreLayer.baseClaim (sides i).1 :=
    Layer.baseClaim_mul _ _ _ _ _
  have x2 : (outer.real (T * (f.sigma / 2))).baseClaim (sides i).2 = T * f.outerLayer.baseClaim (sides i).2 :=
    Layer.baseClaim_mul _ _ _ _ _
  have y1 : (core.real (T * (f.sigma / 2))).quoteClaim (sides i).1 = T * f.coreLayer.quoteClaim (sides i).1 :=
    Layer.quoteClaim_mul _ _ _ _ _
  have y2 : (outer.real (T * (f.sigma / 2))).quoteClaim (sides i).2 = T * f.outerLayer.quoteClaim (sides i).2 :=
    Layer.quoteClaim_mul _ _ _ _ _
  rw [x1] at a1
  rw [x2] at a2
  rw [y1] at b1
  rw [y2] at b2
  have i1 : |(core.L : ℚ) - T * (f.sigma / 2)| / (core.real (T * (f.sigma / 2))).lower ≤
      e₁ * (1 / (f.outerLower / sqrtScale)) := by
    rw [mul_one_div]
    exact div_le_div₀ ((abs_nonneg _).trans h1) h1 hl0 hlo.le
  have i2 : |(outer.L : ℚ) - T * (f.sigma / 2)| / (outer.real (T * (f.sigma / 2))).lower ≤
      e₂ * (1 / (f.outerLower / sqrtScale)) := by
    rw [mul_one_div]
    exact div_le_div₀ ((abs_nonneg _).trans h2) h2 hl0 le_rfl
  have j1 : |(core.L : ℚ) - T * (f.sigma / 2)| * (core.real (T * (f.sigma / 2))).upper ≤
      e₁ * (f.outerUpper / sqrtScale) := mul_le_mul h1 hhi.le hu0.le ((abs_nonneg _).trans h1)
  have j2 : |(outer.L : ℚ) - T * (f.sigma / 2)| * (outer.real (T * (f.sigma / 2))).upper ≤
      e₂ * (f.outerUpper / sqrtScale) := mul_le_mul_of_nonneg_right h2 (hu0.trans hhi).le
  have cx := abs_le.1 (a1.trans (add_le_add_right i1 1))
  have ox := abs_le.1 (a2.trans (add_le_add_right i2 1))
  have cy := abs_le.1 (b1.trans (add_le_add_right j1 1))
  have oy := abs_le.1 (b2.trans (add_le_add_right j2 1))
  have ea : f.shoulderCurve.a i = f.coreLayer.baseClaim (sides i).1 + f.outerLayer.baseClaim (sides i).2 := rfl
  have eb : f.shoulderCurve.b i = f.coreLayer.quoteClaim (sides i).1 + f.outerLayer.quoteClaim (sides i).2 := rfl
  constructor
  · rw [ea, abs_le]; push_cast; constructor <;> linarith [cx.1, cx.2, ox.1, ox.2]
  · rw [eb, abs_le]; push_cast; constructor <;> linarith [cy.1, cy.2, oy.1, oy.2]

end Nested

theorem claim_nested (hn : f.nested = true) {i : ℕ} (hi : i ≤ 4) :
    (f.geometry t).claim i =
      ((f.coreInt t).baseClaim (sides i).1 + (f.outerInt t).baseClaim (sides i).2,
        (f.coreInt t).quoteClaim (sides i).1 + (f.outerInt t).quoteClaim (sides i).2) := by
  rw [geometry_nested hn]
  interval_cases i <;> rfl

theorem rounded_nested (hn : f.nested = true) (hs : f.share < shareScale) (h : f.Accepts t) :
    Rounded f.shoulderCurve t (3 + 5 / 2 * (1 / (f.outerLower / sqrtScale)))
      (3 + 5 / 2 * (f.outerUpper / sqrtScale)) (f.geometry t) := by
  have hN := h.nested hn
  have hl0 := hN.outer_pos
  have hu0 : (0 : ℚ) < f.outerUpper / sqrtScale := hl0.trans (hN.low'.trans (hN.mid'.trans hN.high'))
  have h1 := hN.low
  have h2 := hN.mid
  have h3 := hN.high
  -- Boundary `i` is the point at boundary price `i`.
  have hb : ∀ i (b : ℕ × ℕ), (f.geometry t).boundaries[i]? = some b →
      ∃ q, f.outerLower ≤ q ∧ q ≤ f.outerUpper ∧ f.shoulderCurve.price i = q / sqrtScale ∧
        b = Geometry.pointIn (t - f.layers t) (f.coreInt t) (f.outerInt t) q := by
    intro i b hb
    rw [geometry_nested hn] at hb
    match i, hb with
    | 0, hb => cases hb; exact ⟨f.outerUpper, by omega, le_rfl, rfl, rfl⟩
    | 1, hb => cases hb; exact ⟨f.coreUpper, by omega, by omega, rfl, rfl⟩
    | 2, hb => cases hb; exact ⟨f.coreLower, by omega, by omega, rfl, rfl⟩
    | 3, hb => cases hb; exact ⟨f.outerLower, le_rfl, by omega, rfl, rfl⟩
    | i + 4, hb => simp [Geometry.ofLayers] at hb
  refine ⟨by rw [geometry_nested hn]; rfl, ?_, fun i b h => ?_, fun i b h => ?_, fun i hi => ?_⟩
  · unfold Accepts at h; exact h.1.1
  · obtain ⟨q, hq1, hq2, hp, rfl⟩ := hb i b h
    rw [hp]; exact (hN.point_error hs hq1 hq2).1
  · obtain ⟨q, hq1, hq2, hp, rfl⟩ := hb i b h
    rw [hp]; exact (hN.point_error hs hq1 hq2).2
  · change i ≤ 4 at hi
    obtain ⟨hcore, houter⟩ := split_error t f.share
    have e1 : ((t : ℚ) * f.share / shareScale) / 2 = t * (f.sigma / 2) := by unfold sigma; ring
    rw [e1] at hcore houter
    have hc := hN.claim_error hcore houter i
    have hpos : 0 < 1 / ((f.outerLower : ℚ) / sqrtScale) := by positivity
    rw [claim_nested hn hi]
    refine ⟨hc.1.trans (by linarith), hc.2.trans (by linarith), ?_, ?_⟩
    · rintro rfl; change ((0 + 0 : ℤ) : ℚ) = 0; norm_num
    · intro h4
      change i = 4 at h4
      subst h4; change ((0 + 0 : ℤ) : ℚ) = 0; norm_num

/-! ### The solver's own scale -/

theorem Signed.val_ofInt (z : ℤ) : (Signed.ofInt z).val = z := by
  unfold Signed.ofInt Signed.val
  by_cases h : z < 0 <;> simp only [h, decide_true, decide_false, ite_true, Bool.false_eq_true, ite_false] <;> omega

theorem shapeScale_pos : (0 : ℚ) < shapeScale := by unfold shapeScale; positivity

/-- At `10^18` the share of the layers is an even whole number, so nothing is rounded. -/
theorem shape_liquidity (hs : f.share < shareScale) :
    ((f.coreInt shapeScale).L : ℚ) = shapeScale * (f.sigma / 2) ∧
      ((f.outerInt shapeScale).L : ℚ) = shapeScale * (f.sigma / 2) ∧
      ((shapeScale - f.layers shapeScale : ℕ) : ℚ) = shapeScale * (1 - f.sigma) := by
  have h1 : f.layers shapeScale = 2 * (5 * 10 ^ 8 * f.share) := by
    unfold layers shapeScale shareScale
    rw [show 10 ^ 18 * f.share = 10 ^ 9 * (2 * (5 * 10 ^ 8 * f.share)) by ring]
    exact Nat.mul_div_cancel_left _ (by norm_num)
  have h2 : ((5 * 10 ^ 8 * f.share : ℕ) : ℚ) = shapeScale * (f.sigma / 2) := by
    unfold sigma shapeScale shareScale; push_cast; ring
  have h3 := layers_le (t := shapeScale) hs
  refine ⟨?_, ?_, ?_⟩
  · rw [← h2]; congr 1; unfold coreInt; dsimp only; rw [h1]; omega
  · rw [← h2]; congr 1; unfold outerInt; dsimp only; rw [h1]; omega
  · rw [Nat.cast_sub h3, h1]
    push_cast at h2 ⊢
    linear_combination -2 * h2

/-- The claims the solver uses, per unit of scale. -/
def shapeBase (f : Frame) (i : ℕ) : ℚ := ((f.geometry shapeScale).claim i).1 / shapeScale
def shapeQuote (f : Frame) (i : ℕ) : ℚ := ((f.geometry shapeScale).claim i).2 / shapeScale

theorem shape_claims (hn : f.nested = true) (hs : f.share < shareScale) (hN : f.Nested) {i : ℕ} (hi : i ≤ 4) :
    f.shoulderCurve.Off 1 (2 / shapeScale) (2 / shapeScale) i (f.shapeBase i) (f.shapeQuote i) := by
  have hS := shapeScale_pos
  obtain ⟨h1, h2, -⟩ := shape_liquidity hs
  have hc := hN.claim_error (T := shapeScale) (e₁ := 0) (e₂ := 0) (L₁ := (f.coreInt shapeScale).L)
    (L₂ := (f.outerInt shapeScale).L) (by rw [h1, sub_self, abs_zero]) (by rw [h2, sub_self, abs_zero]) i
  have hcl := claim_nested (t := shapeScale) hn hi
  have hdiv : ∀ z k w : ℚ, |z - shapeScale * k| ≤ 2 + (0 + 0) * w → |z / shapeScale - 1 * k| ≤ 2 / shapeScale := by
    intro z k w h
    rw [show z / shapeScale - 1 * k = (z - shapeScale * k) / shapeScale by field_simp, abs_div, abs_of_pos hS]
    exact div_le_div_of_nonneg_right (by linarith) hS.le
  refine ⟨?_, ?_, fun h0 => ?_, fun h4 => ?_⟩
  · unfold shapeBase; rw [hcl]; exact hdiv _ _ _ hc.1
  · unfold shapeQuote; rw [hcl]; exact hdiv _ _ _ hc.2
  · subst h0; unfold shapeBase; rw [hcl]; change ((0 + 0 : ℤ) : ℚ) / _ = 0; norm_num
  · change i = 4 at h4
    subst h4; unfold shapeQuote; rw [hcl]; change ((0 + 0 : ℤ) : ℚ) / _ = 0; norm_num

theorem shape_active (hn : f.nested = true) (hs : f.share < shareScale) {i : ℕ} (hi : i ≤ 4) :
    (((f.geometry shapeScale).active.getD i 0 : ℕ) : ℚ) = shapeScale * f.shoulderCurve.c i := by
  obtain ⟨h1, h2, h3⟩ := shape_liquidity hs
  rw [geometry_nested hn]
  have e0 : f.shoulderCurve.c 0 = 1 - f.sigma + 0 + 0 := rfl
  have e1 : f.shoulderCurve.c 1 = 1 - f.sigma + 0 + f.sigma / 2 := rfl
  have e2 : f.shoulderCurve.c 2 = 1 - f.sigma + f.sigma / 2 + f.sigma / 2 := rfl
  have e3 : f.shoulderCurve.c 3 = 1 - f.sigma + 0 + f.sigma / 2 := rfl
  have e4 : f.shoulderCurve.c 4 = 1 - f.sigma + 0 + 0 := rfl
  unfold Geometry.ofLayers
  interval_cases i
  · simp only [List.getD_cons_zero]; rw [e0, h3]; ring
  · simp only [List.getD_cons_succ, List.getD_cons_zero]; rw [e1, Nat.cast_add, h2, h3]; ring
  · simp only [List.getD_cons_succ, List.getD_cons_zero]; rw [e2, Nat.cast_add, Nat.cast_add, h1, h2, h3]; ring
  · simp only [List.getD_cons_succ, List.getD_cons_zero]; rw [e3, Nat.cast_add, h2, h3]; ring
  · simp only [List.getD_cons_succ, List.getD_cons_zero]; rw [e4, h3]; ring

theorem fits_nested (hn : f.nested = true) (hs : f.share < shareScale) (h0 : f.Accepts t) :
    f.Fits f.shoulderCurve f.shapeBase f.shapeQuote (2 / shapeScale)
      (3 + 5 / 2 * (1 / (f.outerLower / sqrtScale))) (3 + 5 / 2 * (f.outerUpper / sqrtScale))
      (f.outerLower / sqrtScale) (f.outerUpper / sqrtScale) (1 - f.sigma) := by
  have hN := h0.nested hn
  have hl := hN.outer_pos
  have h1 := hN.low'
  have h2 := hN.mid'
  have h3 := hN.high'
  have hS := shapeScale_pos
  have hsg1 := sigma_lt_one hs
  have hK := hN.valid hs
  have hu : (0 : ℚ) < f.outerUpper / sqrtScale := by linarith
  have hone : 1 - f.sigma + f.coreLayer.L + f.outerLayer.L = 1 := by
    change 1 - f.sigma + f.sigma / 2 + f.sigma / 2 = 1; ring
  have e1 : 0 < 1 / ((f.outerLower : ℚ) / sqrtScale) := by positivity
  refine ⟨hK, stack_strong hN.core_proper hN.outer_proper, ⟨hl, by linarith, fun i hi => ?_, fun i hi => ?_⟩,
    by change 4 ≤ 4; norm_num, by linarith,
    fun p hp => stack_tail hN.core_proper hN.outer_proper,
    fun i _ => stack_c hN.core_proper hN.outer_proper i,
    fun i _ => stack_c_le hN.core_proper hN.outer_proper hone i,
    fun p hp => stack_worth hN.core_proper hN.outer_proper hp hone h1.le h3.le le_rfl le_rfl,
    ⟨by positivity, by linarith, by linarith⟩, fun i hi => shape_claims hn hs hN hi,
    fun t ht => rounded_nested hn hs ht, ?_, ?_⟩
  · change i < 4 at hi
    interval_cases i
    · change _ ≤ (f.outerUpper : ℚ) / sqrtScale; linarith
    · change _ ≤ (f.coreUpper : ℚ) / sqrtScale; linarith
    · change _ ≤ (f.coreLower : ℚ) / sqrtScale; linarith
    · exact le_rfl
  · change i < 4 at hi
    interval_cases i
    · exact le_rfl
    · change (f.coreUpper : ℚ) / sqrtScale ≤ _; linarith
    · change (f.coreLower : ℚ) / sqrtScale ≤ _; linarith
    · change (f.outerLower : ℚ) / sqrtScale ≤ _; linarith
  · intro x y i t hx hy hi h
    obtain ⟨e, he, h⟩ := Option.bind_eq_some_iff.1 h
    split at h
    swap
    · cases h
    rename_i hq
    cases h
    unfold equation at he
    rw [hn] at he
    simp only [ite_true] at he
    refine root_reaches (nestedCoefficients_represents he) hx hy (hK.c_pos i hi) hq.1
      (fun s => ?_) (fun s => ?_) (fun s => ?_)
    · unfold nestedCurve shapeBase; dsimp only; rw [Signed.val_ofInt]; ring
    · unfold nestedCurve shapeQuote; dsimp only; rw [Signed.val_ofInt]; ring
    · unfold nestedCurve; dsimp only; rw [shape_active hn hs hi]; field_simp
  · intro j i hi
    unfold order at hi
    rw [hn] at hi
    simp only [ite_true] at hi
    change i ≤ 4
    match j, hi with
    | 0, hi | 1, hi | 2, hi | 3, hi | 4, hi =>
      simp only [List.getD_cons_zero, List.getD_cons_succ, List.mem_cons, List.not_mem_nil, or_false] at hi
      omega
    | j + 5, hi => simp at hi

end Frame

end Native

end Dusk
