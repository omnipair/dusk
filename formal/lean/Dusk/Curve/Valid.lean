import Dusk.Arithmetic.MulDiv
import Dusk.Curve.Nested
import Dusk.Curve.Search

/-!
# The curve accepts itself

`ConcentratedCurveGeometry::validate` runs on every geometry the program builds, and again before a
quote. Besides the order of the boundaries (`Geometry.Ordered`) it compares the prices of the two
sides of each boundary within their rounding. A curve that failed there would refuse every swap.

* `Frame.Accepts.checks_pass`: no curve that passes the other checks fails these.
* `rebuild_valid`: so every curve that `rebuild` returns passes all of them.
-/

namespace Dusk

namespace Native

/-! ## The comparisons -/

/-- `products_rounding_compatible`: `a * b` and `c * d` can be one product, rounded. -/
def compatible (a b c d : ℕ) : Res Bool :=
  ratioLte a c (d + 1) b >>= fun x => if x then ratioLte c a (b + 1) d else .ok false

/-- A product and its floored division by one factor always are. -/
theorem compatible_div {a b c : ℕ} (ha : 0 < a) (hb : 0 < b) (hc : 0 < c) (hd : 0 < a * b / c) :
    compatible a b c (a * b / c) = .ok true := by
  have h1 := Nat.div_mul_le_self (a * b) c
  have h2 := Nat.lt_div_mul_add (a := a * b) hc
  unfold compatible
  rw [ratioLte_eq hc hb, Res.ok_bind, decide_eq_true (by rw [add_mul, one_mul]; exact h2.le), ite_eq_left rfl,
    ratioLte_eq ha hd, decide_eq_true]
  rw [mul_comm c]
  exact h1.trans (by rw [mul_comm]; exact Nat.mul_le_mul_right _ (Nat.le_succ _))

/-- The test at a boundary of a curve with a fade: the price intervals of both sides overlap.
`k` and `m` are the numbers of layers that trade on either side. -/
def overlap (l r : ℕ × ℕ) (k m : ℕ) : Res Bool :=
  ratioLte (l.2 + k) l.1 r.2 (r.1 + m) >>= fun x =>
    if x then .ok false else ratioLte (r.2 + m) r.1 l.2 (l.1 + k) >>= fun y => .ok (!y)

/-- Reserves of the liquidity `A` at the square-root price `q`, floored in `k` parts. -/
structure Floors (A q k : ℕ) (e : ℕ × ℕ) : Prop where
  base : e.1 * q ≤ A * sqrtScale ∧ A * sqrtScale < (e.1 + k) * q
  quote : e.2 * sqrtScale ≤ A * q ∧ A * q < (e.2 + k) * sqrtScale

theorem Floors.add {A B q k m : ℕ} {e d : ℕ × ℕ} (h : Floors A q k e) (h' : Floors B q m d) :
    Floors (A + B) q (k + m) (e.1 + d.1, e.2 + d.2) := by
  obtain ⟨⟨a1, a2⟩, a3, a4⟩ := h
  obtain ⟨⟨b1, b2⟩, b3, b4⟩ := h'
  constructor <;> dsimp only <;> generalize sqrtScale = S at * <;> constructor <;> nlinarith

theorem floors_div {L q : ℕ} (hq : 0 < q) : Floors L q 1 (L * sqrtScale / q, L * q / sqrtScale) := by
  have hS : 0 < sqrtScale := by unfold sqrtScale; positivity
  refine ⟨⟨Nat.div_mul_le_self _ _, ?_⟩, Nat.div_mul_le_self _ _, ?_⟩ <;> dsimp only
  · rw [add_mul, one_mul]; exact Nat.lt_div_mul_add hq
  · rw [add_mul, one_mul]; exact Nat.lt_div_mul_add hS

/-- One product of one side stays below the other side's upper bound. -/
theorem Floors.cross {A B q k m : ℕ} {l r : ℕ × ℕ} (hl : Floors A q k l) (hr : Floors B q m r) :
    r.2 * l.1 < (l.2 + k) * (r.1 + m) := by
  have hS : 0 < sqrtScale := by unfold sqrtScale; positivity
  obtain ⟨⟨a1, _⟩, _, a4⟩ := hl
  obtain ⟨⟨_, b2⟩, b3, _⟩ := hr
  generalize sqrtScale = S at *
  have h1 : r.2 * S * (l.1 * q) ≤ B * q * (A * S) := Nat.mul_le_mul b3 a1
  have h2 : A * q * (B * S) < (l.2 + k) * S * ((r.1 + m) * q) := Nat.mul_lt_mul'' a4 b2
  refine Nat.lt_of_mul_lt_mul_right (a := S * q) ?_
  calc r.2 * l.1 * (S * q) = r.2 * S * (l.1 * q) := by ring
    _ ≤ B * q * (A * S) := h1
    _ = A * q * (B * S) := by ring
    _ < _ := h2
    _ = _ := by ring

/-- Two sides at one price always overlap. -/
theorem overlap_floors {A B q k m : ℕ} {l r : ℕ × ℕ} (hl : Floors A q k l) (hr : Floors B q m r)
    (h1 : 0 < l.1) (h2 : 0 < r.1) : overlap l r k m = .ok true := by
  unfold overlap
  rw [ratioLte_eq h1 (by omega), Res.ok_bind, decide_eq_false (not_le.2 (hl.cross hr)), ite_eq_right (by simp),
    ratioLte_eq h2 (by omega), Res.ok_bind, decide_eq_false (not_le.2 (hr.cross hl))]
  rfl

/-! ## The checks -/

/-- `active_layers`. -/
def trading (i : ℕ) : ℕ := [1, 2, 3, 2, 1].getD i 0

/-- The second half of `validate`. -/
def Geometry.checks (g : Geometry) : List (Res Bool) :=
  match g.boundaries with
  | [upper, lower] =>
    match g.effective 1 lower.1 lower.2, g.effective 1 upper.1 upper.2, g.effective 2 lower.1 lower.2,
      g.effective 0 upper.1 upper.2 with
    | some a, some b, some c, some d => [compatible a.1 a.2 b.1 b.2, compatible c.1 c.2 d.1 d.2]
    | _, _, _, _ => [.err]
  | boundaries => boundaries.zipIdx.map fun e =>
    match g.effective e.2 e.1.1 e.1.2, g.effective (e.2 + 1) e.1.1 e.1.2 with
    | some l, some r => overlap l r (trading e.2) (trading (e.2 + 1))
    | _, _ => .err

/-- `validate`. -/
def Geometry.Consistent (g : Geometry) : Prop := g.Ordered ∧ ∀ r ∈ g.checks, r = .ok true

theorem effective_some {g : Geometry} {i x y : ℕ} {e : ℕ × ℕ} (h : g.effective i x y = some e) :
    0 < e.1 ∧ 0 < e.2 ∧ (e.1 : ℤ) = x - (g.claim i).1 ∧ (e.2 : ℤ) = y - (g.claim i).2 := by
  unfold Geometry.effective at h
  dsimp only at h
  split at h
  · rename_i h1
    obtain rfl := Option.some.inj h
    dsimp only
    omega
  · cases h

/-! ### One band -/

/-- The checks in plain numbers: the two products are divided out exactly as the program computes them. -/
theorem checks_pair {g : Geometry} {ub uq qo lb lq bo bi tq : ℕ} {qi : ℤ}
    (hb : g.boundaries = [(ub, uq - qo), (lb, lq)])
    (c0 : g.claim 0 = (0, qi)) (c1 : g.claim 1 = (-(bo : ℤ), -(qo : ℤ))) (c2 : g.claim 2 = ((bi : ℤ), 0))
    (h1 : uq = (lb + bo) * (lq + qo) / (ub + bo)) (h2 : tq = (lb - bi) * lq / ub) (h3 : qi = (uq : ℤ) - qo - tq)
    (hq : 0 ≤ qi) (h : g.Ordered) : ∀ r ∈ g.checks, r = .ok true := by
  have ho := h.2
  rw [hb] at ho
  have k0 := ho ((ub, uq - qo), 0) (by simp)
  have k1 := ho ((lb, lq), 1) (by simp)
  obtain ⟨u0, hu0⟩ := Option.ne_none_iff_exists'.1 k0.1
  obtain ⟨u1, hu1⟩ := Option.ne_none_iff_exists'.1 k0.2
  obtain ⟨l1, hl1⟩ := Option.ne_none_iff_exists'.1 k1.1
  obtain ⟨l2, hl2⟩ := Option.ne_none_iff_exists'.1 k1.2
  dsimp only at hu0 hu1 hl1 hl2
  rw [zero_add] at hu1
  rw [one_add_one_eq_two] at hl2
  have e0 := effective_some hu0
  have e1 := effective_some hu1
  have e2 := effective_some hl1
  have e3 := effective_some hl2
  rw [c0] at e0
  rw [c1] at e1 e2
  rw [c2] at e3
  dsimp only at e0 e1 e2 e3
  have hc : g.checks = [compatible l1.1 l1.2 u1.1 u1.2, compatible l2.1 l2.2 u0.1 u0.2] := by
    unfold Geometry.checks
    rw [hb]
    dsimp only
    rw [hl1, hu1, hl2, hu0]
  have x1 : u1.2 = l1.1 * l1.2 / u1.1 := by
    rw [show l1.1 = lb + bo by omega, show l1.2 = lq + qo by omega, show u1.1 = ub + bo by omega, ← h1]; omega
  have x2 : u0.2 = l2.1 * l2.2 / u0.1 := by
    rw [show l2.1 = lb - bi by omega, show l2.2 = lq by omega, show u0.1 = ub by omega, ← h2]; omega
  intro r hr
  rw [hc, List.mem_cons, List.mem_singleton] at hr
  rcases hr with rfl | rfl
  · rw [x1]; exact compatible_div e2.1 e2.2.1 e1.1 (x1 ▸ e1.2.1)
  · rw [x2]; exact compatible_div e3.1 e3.2.1 e0.1 (x2 ▸ e0.2.1)

theorem checks_band {b : OneBand} (h : (Geometry.ofBand b).Ordered) (hq : 0 ≤ b.quoteInventory) :
    ∀ r ∈ (Geometry.ofBand b).checks, r = .ok true :=
  checks_pair (g := Geometry.ofBand b) (ub := b.upperBase) (uq := b.upperInnerQuote) (qo := b.quoteOffset)
    (lb := b.lowerBase) (lq := b.lowerQuote) (bo := b.baseOffset) (bi := b.baseInventory) (tq := b.upperTailQuote)
    (qi := b.quoteInventory) rfl rfl rfl rfl rfl rfl rfl hq h

/-! ### Two layers -/

/-- The price `q` is on this side of the layer, ends included. -/
def Meets (k : IntLayer) (q : ℕ) : Side → Prop
  | .above => k.upper ≤ q
  | .inside => k.lower ≤ q ∧ q ≤ k.upper
  | .below => q ≤ k.lower

/-- What a layer adds to the trading reserves on one side. -/
def held (k : IntLayer) (q : ℕ) : Side → ℕ × ℕ
  | .inside => (k.baseAt q, k.quoteAt q)
  | _ => (0, 0)

/-- Taking a side's claim off a layer leaves its floored trading reserves. -/
theorem layerAt_held {k : IntLayer} (hl : 0 < k.lower) (hlu : k.lower < k.upper) {q : ℕ} {s : Side} (h : Meets k q s) :
    ((layerAt k q).1 : ℤ) - k.baseClaim s = (held k q s).1 ∧
      ((layerAt k q).2 : ℤ) - k.quoteClaim s = (held k q s).2 := by
  have base_le : ∀ a b : ℕ, 0 < a → a ≤ b → k.baseAt b ≤ k.baseAt a := fun a b ha hab => Nat.div_le_div_left hab ha
  have quote_le : ∀ a b : ℕ, a ≤ b → k.quoteAt a ≤ k.quoteAt b := fun a b hab =>
    Nat.div_le_div_right (Nat.mul_le_mul_left _ hab)
  have b0 := base_le _ _ hl hlu.le
  have q0 := quote_le _ _ hlu.le
  unfold layerAt
  cases s with
  | above =>
    simp only [Meets] at h
    rw [ite_eq_right (by omega), ite_eq_left h]
    simp only [IntLayer.baseClaim, IntLayer.quoteClaim, held]
    omega
  | below =>
    simp only [Meets] at h
    rw [ite_eq_left h]
    simp only [IntLayer.baseClaim, IntLayer.quoteClaim, held]
    omega
  | inside =>
    simp only [Meets] at h
    obtain ⟨h1, h2⟩ := h
    simp only [IntLayer.baseClaim, IntLayer.quoteClaim, held]
    split
    · rename_i h3
      obtain rfl : q = k.lower := le_antisymm h3 h1
      dsimp only
      omega
    split
    · rename_i h3
      obtain rfl : q = k.upper := le_antisymm h2 h3
      dsimp only
      omega
    · have b1 := base_le q _ (hl.trans_le h1) h2
      have q1 := quote_le _ q h1
      dsimp only
      omega

/-- Number of parts in `held`. -/
def parts : Side → ℕ
  | .inside => 1
  | _ => 0

/-- A layer adds one floored part to a side where it trades, and nothing where it does not. -/
theorem Floors.layer {A q m : ℕ} {e : ℕ × ℕ} (h : Floors A q m e) (k : IntLayer) (hq : 0 < q) (s : Side) :
    Floors (A + k.L * parts s) q (m + parts s) (e.1 + (held k q s).1, e.2 + (held k q s).2) := by
  cases s with
  | inside =>
    have := h.add (floors_div (L := k.L) hq)
    simp only [parts, held, mul_one]
    exact this
  | above => simpa only [parts, held, mul_zero, add_zero] using h
  | below => simpa only [parts, held, mul_zero, add_zero] using h

/-- One side of a boundary with a fade: the trading reserves are floored in as many parts as layers trade. -/
theorem side_floors {tail : ℕ} {core shoulder : IntLayer} (hc : 0 < core.lower) (hc' : core.lower < core.upper)
    (hs : 0 < shoulder.lower) (hs' : shoulder.lower < shoulder.upper) {q i : ℕ} (hq : 0 < q) {s1 s2 : Side} {e : ℕ × ℕ}
    (m1 : Meets core q s1) (m2 : Meets shoulder q s2)
    (hclaim : (Geometry.ofLayers tail core shoulder).claim i =
      (core.baseClaim s1 + shoulder.baseClaim s2, core.quoteClaim s1 + shoulder.quoteClaim s2))
    (he : (Geometry.ofLayers tail core shoulder).effective i (Geometry.pointIn tail core shoulder q).1
      (Geometry.pointIn tail core shoulder q).2 = some e) :
    Floors (tail + core.L * parts s1 + shoulder.L * parts s2) q (1 + parts s1 + parts s2) e := by
  obtain ⟨_, _, h1, h2⟩ := effective_some he
  rw [hclaim] at h1 h2
  obtain ⟨c1, c2⟩ := layerAt_held hc hc' m1
  obtain ⟨d1, d2⟩ := layerAt_held hs hs' m2
  have h := ((floors_div (L := tail) hq).layer core hq s1).layer shoulder hq s2
  unfold Geometry.pointIn at h1 h2
  dsimp only at h1 h2 h
  have e1 : e = (tail * sqrtScale / q + (held core q s1).1 + (held shoulder q s2).1,
      tail * q / sqrtScale + (held core q s1).2 + (held shoulder q s2).2) := by
    refine Prod.ext ?_ ?_ <;> dsimp only <;> omega
  rw [e1]; exact h

theorem checks_layers {tail : ℕ} {core shoulder : IntLayer} (hpos : 0 < shoulder.lower)
    (h1 : shoulder.lower < core.lower)
    (h2 : core.lower < core.upper) (h3 : core.upper < shoulder.upper)
    (ho : (Geometry.ofLayers tail core shoulder).Ordered) :
    ∀ r ∈ (Geometry.ofLayers tail core shoulder).checks, r = .ok true := by
  set g := Geometry.ofLayers tail core shoulder with hg
  have hb : g.boundaries =
      [Geometry.pointIn tail core shoulder shoulder.upper, Geometry.pointIn tail core shoulder core.upper,
        Geometry.pointIn tail core shoulder core.lower, Geometry.pointIn tail core shoulder shoulder.lower] := rfl
  have hc : g.checks = g.boundaries.zipIdx.map fun e =>
      match g.effective e.2 e.1.1 e.1.2, g.effective (e.2 + 1) e.1.1 e.1.2 with
      | some l, some r => overlap l r (trading e.2) (trading (e.2 + 1))
      | _, _ => .err := by
    unfold Geometry.checks
    rw [hb]
  have hcl : ∀ i < 5, g.claim i =
      (core.baseClaim (sides i).1 + shoulder.baseClaim (sides i).2,
        core.quoteClaim (sides i).1 + shoulder.quoteClaim (sides i).2) := by
    intro i hi
    rcases i with _ | _ | _ | _ | _ | i
    all_goals first | rfl | omega
  have hsides : ∀ i < 5, trading i = 1 + parts (sides i).1 + parts (sides i).2 := by decide
  intro r hr
  rw [hc, List.mem_map] at hr
  obtain ⟨⟨b, i⟩, hm, rfl⟩ := hr
  obtain ⟨n1, n2⟩ := ho.2 _ hm
  obtain ⟨l, hl⟩ := Option.ne_none_iff_exists'.1 n1
  obtain ⟨m, hm'⟩ := Option.ne_none_iff_exists'.1 n2
  dsimp only at hl hm' ⊢
  rw [hl, hm']
  dsimp only
  -- The price of the boundary, and where it lies in both layers from either side.
  have key : ∃ q, 0 < q ∧ b = Geometry.pointIn tail core shoulder q ∧ i < 4 ∧
      (Meets core q (sides i).1 ∧ Meets shoulder q (sides i).2) ∧
        (Meets core q (sides (i + 1)).1 ∧ Meets shoulder q (sides (i + 1)).2) := by
    rw [hb] at hm
    simp only [List.zipIdx_cons, List.zipIdx_nil, List.mem_cons, Prod.mk.injEq, List.not_mem_nil, or_false] at hm
    rcases hm with ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩ | ⟨rfl, rfl⟩
    · refine ⟨shoulder.upper, ?_, rfl, ?_, ?_, ?_⟩ <;> (try simp only [Meets, sides]) <;> omega
    · refine ⟨core.upper, ?_, rfl, ?_, ?_, ?_⟩ <;> (try simp only [Meets, sides]) <;> omega
    · refine ⟨core.lower, ?_, rfl, ?_, ?_, ?_⟩ <;> (try simp only [Meets, sides]) <;> omega
    · refine ⟨shoulder.lower, ?_, rfl, ?_, ?_, ?_⟩ <;> (try simp only [Meets, sides]) <;> omega
  obtain ⟨q, hq, rfl, hi, ⟨a1, a2⟩, b1, b2⟩ := key
  have f1 := side_floors (by omega) h2 hpos (by omega) hq a1 a2 (hcl i (by omega)) hl
  have f2 := side_floors (by omega) h2 hpos (by omega) hq b1 b2 (hcl (i + 1) (by omega)) hm'
  rw [hsides i (by omega), hsides (i + 1) (by omega)]
  exact overlap_floors f1 f2 (effective_some hl).1 (effective_some hm').1

/-! ## Every curve that is built -/

/-- **No curve that passes the other checks fails the comparison of prices at its boundaries.** -/
theorem Frame.Accepts.checks_pass {f : Frame} {t : ℕ} (h : f.Accepts t) : (f.geometry t).Consistent := by
  refine ⟨h.1, ?_⟩
  cases hn : f.nested with
  | false =>
    have h' := h
    unfold Frame.Accepts at h'
    unfold Frame.geometry at h' ⊢
    dsimp only at h' ⊢
    rw [hn] at h' ⊢
    simp only [Bool.false_eq_true, ite_false] at h' ⊢
    exact checks_band h'.1 h'.2.2.2.2
  | true =>
    have hN := Frame.Accepts.nested hn h
    have h1 := h.1
    rw [Frame.geometry_nested hn] at h1 ⊢
    exact checks_layers hN.pos hN.low hN.mid hN.high h1

/-- **Whatever curve the program builds, it accepts.** -/
theorem rebuild_valid {p : Parameters} {center x y : ℕ} {c : Curve} (h : rebuild p center x y = some c) :
    c.geometry.Consistent := by
  unfold rebuild at h
  split at h
  · cases h
  split at h
  · dsimp only at h
    obtain rfl := Option.some.inj h
    exact ⟨⟨List.Pairwise.nil, by simp [Geometry.cpmm]⟩, by simp [Geometry.checks, Geometry.cpmm]⟩
  · dsimp only at h
    obtain ⟨t, ht, rfl⟩ := Option.map_eq_some_iff.1 h
    have hord : ∀ j, ∀ i ∈ (p.frame center).order j, i ≤ 4 := by
      intro j i hi
      unfold Frame.order at hi
      split at hi <;> rcases j with _ | _ | _ | _ | _ | j <;>
        simp only [List.getD_cons_zero, List.getD_cons_succ, List.getD_nil, List.mem_cons, List.not_mem_nil,
          or_false] at hi <;> omega
    obtain ⟨-, r, k, tk, -, -, hf⟩ := Frame.solve_found hord ht
    exact hf.accepts.checks_pass

end Native

end Dusk
