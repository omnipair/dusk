import Dusk.Curve.Layers
import Dusk.Curve.Rounded

/-!
# The program's geometry fits a real curve

`Frame.Fits` collects what the program's solver and geometry have to do with one real curve:

* at every scale the solver accepts, the floored geometry is within a few units of it;
* the solver's equations are the curve's own, with claims that are off by at most `ε` per unit
  of scale: nothing for one band, `2 / 10^18` for a core with a shoulder;
* the solver's region test finds the region of a point.

`Curve/Band.lean` and `Curve/Nested.lean` prove it for the two shapes with liquidity layers. The
constants depend on the price range only, not on the size of the pool.
-/

namespace Dusk

/-! ## Layers -/

theorem Layer.X_mul (T L l u p : ℚ) :
    (⟨T * L, l, u⟩ : Layer).X p = T * (⟨L, l, u⟩ : Layer).X p := by
  unfold Layer.X Layer.clamp; ring
theorem Layer.Y_mul (T L l u p : ℚ) :
    (⟨T * L, l, u⟩ : Layer).Y p = T * (⟨L, l, u⟩ : Layer).Y p := by
  unfold Layer.Y Layer.clamp; ring
theorem Layer.baseClaim_mul (T L l u : ℚ) (s : Side) :
    (⟨T * L, l, u⟩ : Layer).baseClaim s = T * (⟨L, l, u⟩ : Layer).baseClaim s := by
  cases s <;> simp only [Layer.baseClaim] <;> ring
theorem Layer.quoteClaim_mul (T L l u : ℚ) (s : Side) :
    (⟨T * L, l, u⟩ : Layer).quoteClaim s = T * (⟨L, l, u⟩ : Layer).quoteClaim s := by
  cases s <;> simp only [Layer.quoteClaim] <;> ring

namespace IntLayer

variable {k : IntLayer} {L : ℚ}

theorem real_proper (hL : 0 ≤ L) (hl : 0 < k.lower) (hlu : k.lower < k.upper) :
    (k.real L).Proper where
  L_nonneg := hL
  lower_pos := div_pos (by exact_mod_cast hl) scale_pos
  lt := div_lt_div_of_pos_right (by exact_mod_cast hlu) scale_pos

/-- The reserves of a layer at the price `q`, floored at both ends of the part that is held. -/
theorem layerAt_error (hL : 0 ≤ L) (hl : 0 < k.lower) (hlu : k.lower < k.upper) (q : ℕ) :
    |((Native.layerAt k q).1 : ℚ) - (k.real L).X (q / sqrtScale)| ≤
        1 + |(k.L : ℚ) - L| / (k.real L).lower ∧
      |((Native.layerAt k q).2 : ℚ) - (k.real L).Y (q / sqrtScale)| ≤
        1 + |(k.L : ℚ) - L| * (k.real L).upper := by
  have hS := scale_pos
  have hd := abs_nonneg ((k.L : ℚ) - L)
  have hlq : (0 : ℚ) < k.lower := by exact_mod_cast hl
  have huq : (0 : ℚ) < k.upper := by exact_mod_cast hl.trans hlu
  have hlt : (k.real L).lower < (k.real L).upper :=
    div_lt_div_of_pos_right (by exact_mod_cast hlu) hS
  have hl' : 0 < (k.real L).lower := div_pos hlq hS
  have hu' : 0 < (k.real L).upper := div_pos huq hS
  have hb0 : (0 : ℚ) ≤ 1 + |(k.L : ℚ) - L| / (k.real L).lower := by positivity
  have hq0 : (0 : ℚ) ≤ 1 + |(k.L : ℚ) - L| * (k.real L).upper := by positivity
  have base_le : ∀ a b : ℕ, 0 < a → a ≤ b → k.baseAt b ≤ k.baseAt a := fun a b ha hab =>
    Nat.div_le_div_left hab ha
  have quote_le : ∀ a b : ℕ, a ≤ b → k.quoteAt a ≤ k.quoteAt b := fun a b hab =>
    Nat.div_le_div_right (Nat.mul_le_mul_left _ hab)
  have hmono : ∀ a b : ℕ, a ≤ b → (a : ℚ) / sqrtScale ≤ b / sqrtScale := fun a b hab =>
    div_le_div_of_nonneg_right (by exact_mod_cast hab) hS.le
  unfold Native.layerAt
  split
  · rename_i h
    have hc : (k.real L).clamp (q / sqrtScale) = (k.real L).lower :=
      (real_proper hL hl hlu).clamp_below (hmono _ _ h)
    constructor
    · have h1 := baseClaim_error (L := L) hl hlu .below
      simp only [baseClaim, Layer.baseClaim] at h1
      dsimp only
      rw [Nat.cast_sub (base_le _ _ hl hlu.le)]
      unfold Layer.X; rw [hc]
      push_cast at h1
      exact h1
    · unfold Layer.Y; rw [hc]; simpa using hq0
  split
  · rename_i h
    have hc : (k.real L).clamp (q / sqrtScale) = (k.real L).upper :=
      (real_proper hL hl hlu).clamp_above (hmono _ _ h)
    constructor
    · unfold Layer.X; rw [hc]; simpa using hb0
    · have h1 := quoteClaim_error (L := L) hlu .above
      simp only [quoteClaim, Layer.quoteClaim] at h1
      dsimp only
      rw [Nat.cast_sub (quote_le _ _ hlu.le)]
      unfold Layer.Y; rw [hc]
      push_cast at h1
      exact h1
  · rename_i h h'
    rw [not_le] at h h'
    have hq : 0 < q := hl.trans h
    have hqq : (0 : ℚ) < (q : ℚ) / sqrtScale := div_pos (by exact_mod_cast hq) hS
    have hc : (k.real L).clamp (q / sqrtScale) = q / sqrtScale :=
      Layer.Proper.clamp_inside (hmono _ _ h.le) (hmono _ _ h'.le)
    constructor
    · have h1 := baseClaim_error (k := ⟨k.L, q, k.upper⟩) (L := L) hq h' .below
      simp only [baseClaim, Layer.baseClaim] at h1
      dsimp only
      rw [Nat.cast_sub (base_le _ _ hq h'.le)]
      unfold Layer.X; rw [hc]
      push_cast at h1
      refine le_trans h1 ?_
      exact add_le_add_right (div_le_div_of_nonneg_left hd hl' (hmono _ _ h.le)) 1
    · have h1 := quoteClaim_error (k := ⟨k.L, k.lower, q⟩) (L := L) h .above
      simp only [quoteClaim, Layer.quoteClaim] at h1
      dsimp only
      rw [Nat.cast_sub (quote_le _ _ h.le)]
      unfold Layer.Y; rw [hc]
      push_cast at h1
      refine le_trans h1 ?_
      exact add_le_add_right (mul_le_mul_of_nonneg_left (hmono _ _ h'.le) hd) 1

end IntLayer

/-! ## The region test -/

namespace Native

theorem Geometry.region_spec {g : Geometry} (hord : g.boundaries.Pairwise fun a b => a.1 < b.1 ∧ b.2 < a.2)
    (x : ℕ) : g.region x ≤ g.boundaries.length ∧
      (∀ b, g.boundaries[g.region x]? = some b → x ≤ b.1) ∧
      ∀ j b, j < g.region x → g.boundaries[j]? = some b → b.1 ≤ x := by
  have general : ∀ l : List (ℕ × ℕ), (l.takeWhile fun b => b.1 < x).length ≤ l.length ∧
      (∀ b, l[(l.takeWhile fun b => b.1 < x).length]? = some b → x ≤ b.1) ∧
      ∀ j b, j < (l.takeWhile fun b => b.1 < x).length → l[j]? = some b → b.1 ≤ x := by
    intro l
    refine ⟨(List.takeWhile_prefix _).length_le, fun b hb => ?_, fun j b hj hb => ?_⟩
    · rw [List.getElem?_eq_some_iff] at hb
      obtain ⟨hlen, rfl⟩ := hb
      exact not_lt.1 (of_decide_eq_false
        (Directed.getElem_length_takeWhile (fun b : ℕ × ℕ => decide (b.1 < x)) l hlen))
    · rw [List.getElem?_eq_some_iff] at hb
      obtain ⟨hlen, rfl⟩ := hb
      have h1 := List.mem_takeWhile_imp (List.getElem_mem hj)
      rw [(List.takeWhile_prefix (fun b : ℕ × ℕ => decide (b.1 < x))).getElem hj] at h1
      exact (of_decide_eq_true h1).le
  unfold Geometry.region
  split
  · rename_i upper lower hb
    rw [hb] at hord ⊢
    simp only [List.pairwise_cons, List.mem_singleton, forall_eq] at hord
    have h1 := hord.1.1
    split
    · rename_i h
      refine ⟨le_rfl, fun b hb => by simp at hb, fun j b hj hb => ?_⟩
      interval_cases j
      · simp only [List.getElem?_cons_zero, Option.some.injEq] at hb; subst hb; omega
      · simp only [List.getElem?_cons_succ, List.getElem?_cons_zero, Option.some.injEq] at hb
        subst hb; exact h
    split
    · rename_i h h'
      refine ⟨by simp, fun b hb => ?_, fun j b hj => absurd hj (Nat.not_lt_zero _)⟩
      simp only [List.getElem?_cons_zero, Option.some.injEq] at hb; subst hb; exact h'
    · rename_i h h'
      refine ⟨by simp, fun b hb => ?_, fun j b hj hb => ?_⟩
      · simp only [List.getElem?_cons_succ, List.getElem?_cons_zero, Option.some.injEq] at hb
        subst hb; omega
      · interval_cases j
        simp only [List.getElem?_cons_zero, Option.some.injEq] at hb; subst hb; omega
  · exact general _

/-! ## What a fit is -/

/-- The point `(x, y)` is on or above the curve of region `i` at the scale `s`, for claims `a`,
`b` and liquidity `c` at scale one. -/
def Reaches (a b c : ℕ → ℚ) (x y i : ℕ) (s : ℚ) : Prop :=
  (s * c i) ^ 2 ≤ (x - s * a i) * (y - s * b i)

/-- The frame's program rounds the real curve `K`, whose boundary prices are between `l` and
`u`. Every region has at least the liquidity `τ`. -/
structure Frame.Fits (f : Frame) (K : Shape) (a b : ℕ → ℚ) (ε G H l u τ : ℚ) : Prop where
  valid : K.Valid
  strong : K.Strong τ
  within : K.Within l u
  regions : K.n ≤ 4
  tail_pos : 0 < τ
  tail : ∀ p, 0 < p → τ / p ≤ K.X p ∧ τ * p ≤ K.Y p
  tail_le : ∀ i, i ≤ K.n → τ ≤ K.c i
  whole : ∀ i, i ≤ K.n → K.c i ≤ 1
  worth : ∀ p, 0 < p → K.V p ≤ 2 * capital l u τ * p
  errors : 0 ≤ ε ∧ 1 ≤ G ∧ 1 ≤ H
  /-- The solver's claims. -/
  claims : ∀ i, i ≤ K.n → K.Off 1 ε ε i (a i) (b i)
  rounded : ∀ t, f.Accepts t → Rounded K t G H (f.geometry t)
  /-- The solver's root is the largest scale whose curve the point reaches. -/
  scale : ∀ x y i t, 0 < x → 0 < y → i ≤ K.n → f.scale x y i = some t →
    (∀ s : ℕ, Reaches a b K.c x y i s ↔ s ≤ t) ∧ (0 < t → 0 < x - t * a i ∧ 0 < y - t * b i)
  order : ∀ j, ∀ i ∈ f.order j, i ≤ K.n

section
variable {f : Frame} {K : Shape} {a b : ℕ → ℚ} {ε G H l u τ p : ℚ}

theorem Frame.Fits.tail_le_one (hf : f.Fits K a b ε G H l u τ) : τ ≤ 1 :=
  (hf.tail_le 0 (Nat.zero_le _)).trans (hf.whole 0 (Nat.zero_le _))

/-- The curve of scale one is worth between `2 τ p` and `2 p` at the price `p²`. -/
theorem Frame.Fits.le_worth (hf : f.Fits K a b ε G H l u τ) (hp : 0 < p) : 2 * τ * p ≤ K.V p := by
  obtain ⟨h1, h2⟩ := hf.tail p hp
  have h3 := mul_le_mul_of_nonneg_left h1 (sq_nonneg p)
  have e : p ^ 2 * (τ / p) = τ * p := by field_simp
  unfold Shape.V; linarith

theorem Frame.Fits.worth_le (hf : f.Fits K a b ε G H l u τ) (hp : 0 < p) : K.V p ≤ 2 * p := by
  have h1 := mul_le_mul_of_nonneg_right (capital_le_one hf.within.l_pos hf.within.l_le hf.tail_le_one) hp.le
  linarith [hf.worth p hp]

end

/-! ## Quadratics whose root is the scale -/

/-- Below its root a region's equation has positive effective reserves, on both sides. -/
theorem effective_pos {x y a b c s : ℚ} (hx : 0 < x) (hy : 0 < y) (hs : 0 < s) (hc : 0 < c)
    (hq : a * b < c ^ 2) (h : (s * c) ^ 2 ≤ (x - s * a) * (y - s * b)) :
    0 < x - s * a ∧ 0 < y - s * b := by
  have h0 : 0 < (x - s * a) * (y - s * b) := lt_of_lt_of_le (by positivity) h
  rcases mul_pos_iff.1 h0 with h1 | ⟨h1, h2⟩
  · exact h1
  · exfalso
    have h3 : (x - s * a) * (y - s * b) = (s * a - x) * (s * b - y) := by ring
    have h4 : (s * a - x) * (s * b - y) < s * a * (s * b) :=
      mul_lt_mul'' (by linarith) (by linarith) (by linarith) (by linarith)
    have h5 : s * a * (s * b) < (s * c) ^ 2 := by
      have := mul_lt_mul_of_pos_left hq (pow_pos hs 2)
      calc s * a * (s * b) = s ^ 2 * (a * b) := by ring
        _ < s ^ 2 * c ^ 2 := this
        _ = _ := by ring
    linarith

/-- The solver's root, once its quadratic is known to be a region's equation. -/
theorem root_reaches {e : Quadratic} {r : RegionCurve} {a b c : ℕ → ℚ} {x y i : ℕ}
    (hr : e.Represents r) (hx : 0 < x) (hy : 0 < y) (hc : 0 < c i) (hq : 0 < e.q)
    (hbase : ∀ s, r.base s = x - s * a i) (hquote : ∀ s, r.quote s = y - s * b i)
    (hact : ∀ s, r.active s = s * c i) :
    (∀ s : ℕ, Reaches a b c x y i s ↔ s ≤ e.floorRoot) ∧
      (0 < e.floorRoot → 0 < (x : ℚ) - e.floorRoot * a i ∧ 0 < (y : ℚ) - e.floorRoot * b i) := by
  have hiff : ∀ s : ℕ, Reaches a b c x y i s ↔ s ≤ e.floorRoot := by
    intro s
    rw [← hr.floor (Quadratic.floorRoot_spec hq) s]
    unfold Reaches RegionCurve.Reaches
    rw [hbase, hquote, hact]
  refine ⟨hiff, fun h0 => ?_⟩
  -- The second difference of the equation is twice its leading coefficient.
  have hlead : a i * b i < c i ^ 2 := by
    obtain ⟨k, hk, hev⟩ := hr
    have h1 := hev 0
    have h2 := hev 1
    have h3 := hev 2
    rw [hbase, hquote, hact] at h1 h2 h3
    unfold Quadratic.eval at h1 h2 h3
    push_cast at h1 h2 h3
    have hqq : (0 : ℚ) < e.q := by exact_mod_cast hq
    have h4 : 2 * (e.q : ℚ) = 2 * (k * (c i ^ 2 - a i * b i)) := by linear_combination h3 - 2 * h2 + h1
    have h5 : 0 < k * (c i ^ 2 - a i * b i) := by linarith
    linarith [(mul_pos_iff_of_pos_left hk).1 h5]
  exact effective_pos (by exact_mod_cast hx) (by exact_mod_cast hy) (by exact_mod_cast h0) hc hlead
    ((hiff _).2 le_rfl)

/-! ## Liquidity of the layers at a scale -/

namespace Frame

variable {f : Frame} {t : ℕ}

theorem shareScale_pos : (0 : ℚ) < shareScale := by unfold shareScale; positivity

/-- Share of the liquidity in the layers. -/
def sigma (f : Frame) : ℚ := f.share / shareScale

theorem sigma_nonneg : 0 ≤ f.sigma := div_nonneg (Nat.cast_nonneg _) shareScale_pos.le
theorem sigma_lt_one (h : f.share < shareScale) : f.sigma < 1 := by
  unfold sigma; rw [div_lt_one shareScale_pos]; exact_mod_cast h

theorem layers_floor : (f.layers t : ℚ) ≤ t * f.sigma ∧ t * f.sigma < f.layers t + 1 := by
  have h := floor_error (t * f.share) shareScale (by unfold shareScale; positivity)
  have e : (t : ℚ) * f.sigma = ((t * f.share : ℕ) : ℚ) / shareScale := by unfold sigma; push_cast; ring
  rw [e]; exact h

theorem layers_le (h : f.share < shareScale) : f.layers t ≤ t :=
  Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right t h.le)

end Frame

end Native

end Dusk
