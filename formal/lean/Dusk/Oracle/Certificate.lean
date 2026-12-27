import Dusk.Oracle.Coordinate

/-!
# The certificate

`invariant_delta_bounds` returns an interval for `U(end) - U(start)`, and `solve_output` returns
an output only when the lower end of that interval covers the required gain. This file puts the
pieces together: the interval contains the exact gain, so an accepted swap never lowers the
pool's invariant and no sequence of accepted swaps takes a reserve out for free.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval MeasureTheory

variable {S : Stored} {C : Config}

namespace Stored

/-! ## Price and native primitive -/

/-- Rust's `clamp`. -/
def clamp (x lo hi : ℤ) : ℤ := max lo (min x hi)

variable (S) in
/-- `normalized_price` at the current reference. -/
def normalizedPrice (t : Interval) : Option Interval := do
  let e ← (S.logReference.sub (t.scale 2)).mul S.lambda
  let clipped : Interval := ⟨clamp e.lo (-S.logCap.hi) S.logCap.lo, clamp e.hi (-S.logCap.lo) S.logCap.hi⟩
  ((t.scale 2).add clipped).exp

/-- The price rule, for any reference: it reads the reference only through its logarithm. -/
theorem normalizedPrice_at {lam r c : ℝ} (hlam : S.lambda.Has lam) (href : S.logReference.Has r)
    (hcap : S.logCap.Has c) {t i : Interval} {x : ℝ} (ht : t.Has x) (h : S.normalizedPrice t = some i) :
    i.Has (boundedPrice lam r c x) := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  unfold normalizedPrice at h
  peel h with e he
  have h1 := mul_has (sub_has href (scale_has ht 2)) hlam he
  have h2 := scale_has ht 2
  rw [show (r - x * (2 : ℤ)) * lam = lam * (r - 2 * x) by push_cast; ring] at h1
  obtain ⟨c1, c2⟩ := hcap
  have h3 : (⟨clamp e.lo (-S.logCap.hi) S.logCap.lo, clamp e.hi (-S.logCap.lo) S.logCap.hi⟩ : Interval).Has
      (max (-c) (min (lam * (r - 2 * x)) c)) := by
    constructor
    · simp only [clamp, Int.cast_max, Int.cast_min, Int.cast_neg]
      rw [max_mul_of_nonneg _ _ hp.le, min_mul_of_nonneg _ _ hp.le]
      exact max_le_max (by linarith) (min_le_min h1.1 c1)
    · simp only [clamp, Int.cast_max, Int.cast_min, Int.cast_neg]
      rw [max_mul_of_nonneg _ _ hp.le, min_mul_of_nonneg _ _ hp.le]
      exact max_le_max (by linarith) (min_le_min h1.2 c2)
  have := exp_has (add_has h2 h3) h
  convert this using 1
  change Real.exp (2 * x + _) = _
  congr 1; push_cast; ring

theorem normalizedPrice_has (hS : S.Encloses C) {t i : Interval} {x : ℝ} (ht : t.Has x)
    (h : S.normalizedPrice t = some i) : i.Has (C.curve.P x) :=
  normalizedPrice_at hS.lambda hS.reference hS.cap ht h

variable (S) in
/-- `price_at_coordinate`: quote per base in raw units. -/
def priceAt (center : ℕ) (t : Interval) : Option Interval := do
  let p ← S.normalizedPrice t
  let k ← ratio center priceScale
  p.mul k

theorem priceAt_has (hS : S.Encloses C) {center : ℕ} {t i : Interval} {x : ℝ} (ht : t.Has x)
    (h : S.priceAt center t = some i) : i.Has (C.curve.P x * (center / priceScale)) := by
  unfold priceAt at h
  peel h with p hp
  peel h with k hk
  exact mul_has (normalizedPrice_has hS ht hp) (ratio_has hk) h

/-- One band of `native_primitive_uncached`. -/
def primitiveStep (t inverse : Interval) (s : Option Interval) (B : Band) : Option (Option Interval) :=
  if t.hi < B.left.lo ∨ B.right.hi < t.lo then some s
  else do
    let m ← B.a.mul inverse
    let l ← (m.add B.b).ln
    return join s l.neg

variable (S) in
/-- `native_primitive`: `-ln X`. -/
def primitive (t : Interval) : Option Interval :=
  if S.layers.isEmpty then some t
  else do
    let inverse ← t.neg.exp
    let s ← S.bands.foldlM (primitiveStep t inverse) none
    s

theorem primitiveFold_mono {t inverse : Interval} {x : ℝ} : ∀ {bs : List Band} {s s' : Option Interval},
    bs.foldlM (primitiveStep t inverse) s = some s' →
      (∃ i, s = some i ∧ i.Has x) → ∃ i, s' = some i ∧ i.Has x
  | [], s, s', h, hs => by
    simp only [List.foldlM_nil, Option.pure_def, Option.some.injEq] at h
    subst h; exact hs
  | B :: bs, s, s', h, hs => by
    rw [List.foldlM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨m, hm, h⟩ := h
    refine primitiveFold_mono h ?_
    unfold primitiveStep at hm
    split at hm
    · cases hm; exact hs
    · peel hm with a ha
      peel hm with l hl
      cases hm
      obtain ⟨i, rfl, hx⟩ := hs
      exact join_old hx

theorem primitiveFold_has {t inverse : Interval} {x : ℝ} {B : Band} (hB : Holds C B x) (ht : t.Has x)
    (hi : inverse.Has (Real.exp (-x))) : ∀ {bs : List Band} {s s' : Option Interval}, B ∈ bs →
      bs.foldlM (primitiveStep t inverse) s = some s' →
      ∃ i, s' = some i ∧ i.Has (-Real.log (C.curve.X x))
  | [], _, _, hm, _ => by cases hm
  | B' :: bs, s, s', hm, h => by
    rw [List.foldlM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨m, hstep, h⟩ := h
    rcases List.mem_cons.1 hm with rfl | hm
    · refine primitiveFold_mono h ?_
      obtain ⟨A, b, d, -, ha, hb, -, hX, -⟩ := hB.sides
      unfold primitiveStep at hstep
      split at hstep
      · rename_i hskip
        exfalso
        rcases hskip with h1 | h1
        · have h2 : (t.hi : ℝ) < B.left.lo := by exact_mod_cast h1
          linarith [hB.left, ht.2]
        · have h2 : (B.right.hi : ℝ) < t.lo := by exact_mod_cast h1
          linarith [hB.right, ht.1]
      · peel hstep with a haa
        peel hstep with l hl
        cases hstep
        have := (ln_has (add_has (mul_has ha hi haa) hb) hl).2
        rw [Real.exp_neg, ← div_eq_mul_inv, ← hX] at this
        exact join_new (neg_has this)
    · exact primitiveFold_has hB ht hi hm h

theorem primitive_has (hS : S.Encloses C) {t i : Interval} {x : ℝ} (ht : t.Has x)
    (hr : S.InRange x) (h : S.primitive t = some i) : i.Has (-Real.log (C.curve.X x)) := by
  unfold primitive at h
  split at h
  · rename_i he
    cases h
    have hnil : C.Ls = [] := by
      have := hS.layers
      rw [List.isEmpty_iff.1 he] at this
      exact List.forall₂_nil_left_iff.1 this
    have : C.curve.X x = Real.exp (-x) := by
      change baseSide C.Ls x = _
      rw [hnil]; simp [baseSide]
    rw [this, Real.log_exp, neg_neg]; exact ht
  · rename_i he
    have hne : S.layers ≠ [] := fun h0 => he (List.isEmpty_iff.2 h0)
    obtain ⟨h1, h2⟩ := hr hne
    obtain ⟨B, hB, hold⟩ := exists_band hS hne h1 h2
    peel h with inverse hinv
    peel h with s hs
    obtain ⟨j, hj, h3⟩ := primitiveFold_has hold ht (exp_has (neg_has ht) hinv) hB hs
    rw [h] at hj; cases hj; exact h3

/-! ## The integral between two coordinates -/

/-- Midpoint of an interval, rounded down. -/
def center (i : Interval) : ℤ := i.lo + (i.hi - i.lo) / 2

variable (S) in
/-- Both ends and every break end strictly between them, in order and without repeats. -/
def points (a b : ℤ) : List ℤ :=
  (List.mergeSort (a :: b :: (S.breaks.flatMap fun v => [v.lo, v.hi]).filter
    fun p => decide (a < p) && decide (p < b)) (fun x y => decide (x ≤ y))).dedup

/-- Neighbouring points as cells of depth zero. -/
def segments : List ℤ → List (ℤ × ℤ × ℕ)
  | p :: q :: rest => (p, q, 0) :: segments (q :: rest)
  | _ => []

variable (S) in
/-- `integral_cached` for ordered midpoints. -/
def integralOrdered (start stop : Interval) (cache : List Cell) :
    Option (Interval × List Cell × List (ℤ × ℤ)) := do
  let cells := (segments (S.points (center start) (center stop))).reverse
  let s ← S.loop (errorQ56 / max cells.length 1) 128 cells zero cache []
  let e ← S.maxH.mul (point (start.hi - start.lo + stop.hi - stop.lo))
  let r ← s.1.widen e.hi
  return (r, s.2.1, s.2.2)

variable (S) in
/-- `integral`, with the cells whose region was selected during the run. -/
def integral (start stop : Interval) (cache : List Cell) :
    Option (Interval × List Cell × List (ℤ × ℤ)) :=
  let cache := if cache.length ≥ 128 then [] else cache
  if center stop < center start then do
    let s ← S.integralOrdered stop start cache
    return (s.1.neg, s.2.1, s.2.2)
  else S.integralOrdered start stop cache

theorem mem_points {a b p : ℤ} : p ∈ S.points a b ↔
    p = a ∨ p = b ∨ ((∃ v ∈ S.breaks, p = v.lo ∨ p = v.hi) ∧ a < p ∧ p < b) := by
  unfold points
  simp only [List.mem_dedup, List.mem_mergeSort, List.mem_cons, List.mem_filter, List.mem_flatMap,
    Bool.and_eq_true, decide_eq_true_eq, List.not_mem_nil, or_false]

theorem points_sorted (a b : ℤ) : (S.points a b).Pairwise (· < ·) := by
  unfold points
  have h1 := List.pairwise_mergeSort' (· ≤ ·) (a :: b :: (S.breaks.flatMap fun v => [v.lo, v.hi]).filter
    fun p => decide (a < p) && decide (p < b))
  generalize List.mergeSort _ _ = l at h1 ⊢
  have h2 : l.dedup.Pairwise (· ≤ ·) := h1.sublist (List.dedup_sublist l)
  exact (h2.and (List.nodup_dedup l)).imp fun h => lt_of_le_of_ne h.1 h.2

theorem segments_spec : ∀ {rest : List ℤ} {p : ℤ}, (p :: rest).Pairwise (· < ·) →
    ∀ s ∈ segments (p :: rest), s.1 < s.2.1 ∧ p ≤ s.1 ∧ s.2.1 ∈ rest ∧
      ∀ e ∈ p :: rest, e ≤ s.1 ∨ s.2.1 ≤ e
  | [], p, _, s, hs => by cases hs
  | q :: rest, p, hp, s, hs => by
    obtain ⟨h1, h2⟩ := List.pairwise_cons.1 hp
    obtain ⟨h3, -⟩ := List.pairwise_cons.1 h2
    have hpq := h1 q List.mem_cons_self
    rcases List.mem_cons.1 hs with rfl | hs
    · refine ⟨hpq, le_rfl, List.mem_cons_self, fun e he => ?_⟩
      rcases List.mem_cons.1 he with rfl | he
      · exact Or.inl le_rfl
      rcases List.mem_cons.1 he with rfl | he
      · exact Or.inr le_rfl
      · exact Or.inr (h3 e he).le
    · obtain ⟨a1, a2, a3, a4⟩ := segments_spec h2 s hs
      refine ⟨a1, hpq.le.trans a2, List.mem_cons_of_mem _ a3, fun e he => ?_⟩
      rcases List.mem_cons.1 he with rfl | he
      · exact Or.inl (hpq.le.trans a2)
      · exact a4 e he

theorem segments_area {b : ℤ} : ∀ {rest : List ℤ} {p : ℤ}, (p :: rest).Pairwise (· < ·) →
    b ∈ p :: rest → (∀ e ∈ p :: rest, e ≤ b) → pendingArea C (segments (p :: rest)) = C.area p b
  | [], p, _, hb, _ => by
    rw [List.mem_singleton.1 hb]
    simp [segments, pendingArea, Config.area]
  | q :: rest, p, hp, hb, hle => by
    obtain ⟨h1, h2⟩ := List.pairwise_cons.1 hp
    have hpq := h1 q List.mem_cons_self
    have hqb := hle q (List.mem_cons_of_mem _ List.mem_cons_self)
    have hb' : b ∈ q :: rest := by
      rcases List.mem_cons.1 hb with rfl | hb
      · omega
      · exact hb
    have := segments_area h2 hb' fun e he => hle e (List.mem_cons_of_mem _ he)
    unfold pendingArea at this ⊢
    simp only [segments, List.map_cons, List.sum_cons]
    rw [this, area_split]

theorem center_mem {i : Interval} (h : i.lo ≤ i.hi) : i.lo ≤ center i ∧ center i ≤ i.hi := by
  unfold center; omega

theorem integral_near {s a : ℝ} : |∫ t in s..a, C.h t| ≤ (1 + C.weights) * |a - s| := by
  have := intervalIntegral.norm_integral_le_of_norm_le_const (a := s) (b := a)
    (f := C.h) (C := 1 + C.weights) (fun t _ => by rw [Real.norm_eq_abs]; exact C.h_bound t)
  rwa [Real.norm_eq_abs] at this

/-- Coordinates stay in the range of the band table. -/
def Inside (S : Stored) (t : Interval) : Prop := S.layers ≠ [] → -(32 * one) ≤ t.lo ∧ t.hi ≤ 32 * one

theorem integralOrdered_has (hS : S.Encloses C) {start stop r : Interval} {x y : ℝ}
    {cache cache' : List Cell} {seen : List (ℤ × ℤ)} (hx : start.Has x) (hy : stop.Has y)
    (hle : center start ≤ center stop) (hxr : S.Inside start) (hyr : S.Inside stop)
    (hcache : ∀ c ∈ cache, CellValid C c)
    (h : S.integralOrdered start stop cache = some (r, cache', seen))
    (hcls : ∀ p ∈ seen, S.Classified C p.1 p.2) :
    r.Has (∫ t in x..y, C.h t) ∧ ∀ c ∈ cache', CellValid C c := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  unfold integralOrdered at h
  peel h with s hs
  peel h with e he
  peel h with w hw
  cases h
  obtain ⟨total, cache1, seen1⟩ := s
  dsimp only at hw hcls ⊢
  have ax := center_mem hx.ordered
  have ay := center_mem hy.ordered
  -- The work list covers the range between the midpoints.
  have hsort := points_sorted (S := S) (center start) (center stop)
  have hmem : ∀ p, p ∈ S.points (center start) (center stop) → center start ≤ p ∧ p ≤ center stop := by
    intro p hp
    rcases mem_points.1 hp with rfl | rfl | ⟨-, h1, h2⟩
    · exact ⟨le_rfl, hle⟩
    · exact ⟨hle, le_rfl⟩
    · exact ⟨h1.le, h2.le⟩
  have hsa : center start ∈ S.points (center start) (center stop) := mem_points.2 (Or.inl rfl)
  have hsb : center stop ∈ S.points (center start) (center stop) := mem_points.2 (Or.inr (Or.inl rfl))
  have hbreak : ∀ v ∈ S.breaks, ∀ p, p = v.lo ∨ p = v.hi → center start < p → p < center stop →
      p ∈ S.points (center start) (center stop) := fun v hv p h1 h2 h3 =>
    mem_points.2 (Or.inr (Or.inr ⟨⟨v, hv, h1⟩, h2, h3⟩))
  cases hpts : S.points (center start) (center stop) with
  | nil => rw [hpts] at hsa; cases hsa
  | cons p rest =>
    rw [hpts] at hsort hmem hsa hsb hbreak hs
    have hhead : p = center start := by
      refine le_antisymm ?_ (hmem p List.mem_cons_self).1
      rcases List.mem_cons.1 hsa with h1 | h1
      · exact h1.ge
      · exact ((List.pairwise_cons.1 hsort).1 _ h1).le
    have hcells : ∀ q ∈ (segments (p :: rest)).reverse, q.1 < q.2.1 ∧ S.Respects q.1 q.2.1 := by
      intro q hq
      obtain ⟨h1, h2, h3, h4⟩ := segments_spec hsort q (List.mem_reverse.1 hq)
      have h5 := hmem q.2.1 (List.mem_cons_of_mem _ h3)
      have key : ∀ v ∈ S.breaks, ∀ z, z = v.lo ∨ z = v.hi → z ≤ q.1 ∨ q.2.1 ≤ z := by
        intro v hv z hz
        by_cases h6 : center start < z
        · by_cases h7 : z < center stop
          · exact h4 z (hbreak v hv z hz h6 h7)
          · right; omega
        · left; omega
      refine ⟨h1, fun v hv => ⟨key v hv _ (Or.inl rfl), key v hv _ (Or.inr rfl)⟩, fun hne => ?_⟩
      have := hxr hne; have := hyr hne
      omega
    obtain ⟨h1, h2⟩ := loop_has hS hcells hcache zero_has hs hcls
    have hsum : pendingArea C (segments (p :: rest)).reverse = C.area (center start) (center stop) := by
      rw [← hhead, ← segments_area hsort hsb fun e he => (hmem e he).2]
      unfold pendingArea
      rw [List.map_reverse, List.sum_reverse]
    rw [zero_add, hsum] at h1
    refine ⟨widen_has h1 hw ?_, h2⟩
    -- Moving the ends inside their intervals costs at most `max_h` times the widths.
    set a := (center start : ℝ) / 2 ^ 56
    set b := (center stop : ℝ) / 2 ^ 56
    have hsplit : (∫ t in x..y, C.h t) - C.area (center start) (center stop) =
        (∫ t in x..a, C.h t) + ∫ t in b..y, C.h t := by
      have e1 := intervalIntegral.integral_add_adjacent_intervals (C.h_integrable x a) (C.h_integrable a b)
      have e2 := intervalIntegral.integral_add_adjacent_intervals (C.h_integrable x b) (C.h_integrable b y)
      have e3 : C.area (center start) (center stop) = ∫ t in a..b, C.h t := rfl
      rw [e3]; linarith
    have hclose : ∀ {i : Interval} {z : ℝ}, i.Has z →
        |(center i : ℝ) / 2 ^ 56 - z| * 2 ^ 56 ≤ (i.hi : ℝ) - i.lo := by
      intro i z hz
      obtain ⟨c1, c2⟩ := center_mem hz.ordered
      have c1 : (i.lo : ℝ) ≤ center i := by exact_mod_cast c1
      have c2 : (center i : ℝ) ≤ i.hi := by exact_mod_cast c2
      have e : |(center i : ℝ) / 2 ^ 56 - z| * 2 ^ 56 = |(center i : ℝ) - z * 2 ^ 56| := by
        rw [show (center i : ℝ) - z * 2 ^ 56 = ((center i : ℝ) / 2 ^ 56 - z) * 2 ^ 56 by field_simp,
          abs_mul, abs_of_pos hp]
      rw [e, abs_le]
      constructor <;> linarith [hz.1, hz.2]
    have hw0 := C.weights_nonneg
    have n1 := integral_near (C := C) (s := x) (a := a)
    have n2 := integral_near (C := C) (s := b) (a := y)
    have d1 := hclose hx
    have d2 := hclose hy
    rw [abs_sub_comm] at d2
    have d1' : |a - x| * 2 ^ 56 ≤ (start.hi : ℝ) - start.lo := d1
    have d2' : |y - b| * 2 ^ 56 ≤ (stop.hi : ℝ) - stop.lo := d2
    have herr := (mul_has hS.maxH (point_has _) he).2
    rw [mul_assoc, div_mul_cancel₀ _ hp.ne'] at herr
    push_cast at herr
    have hwx : (0 : ℝ) ≤ (start.hi : ℝ) - start.lo := by
      have : (start.lo : ℝ) ≤ start.hi := by exact_mod_cast hx.ordered
      linarith
    have hwy : (0 : ℝ) ≤ (stop.hi : ℝ) - stop.lo := by
      have : (stop.lo : ℝ) ≤ stop.hi := by exact_mod_cast hy.ordered
      linarith
    calc |(∫ t in x..y, C.h t) - C.area (center start) (center stop)| * 2 ^ 56
        ≤ ((1 + C.weights) * |a - x| + (1 + C.weights) * |y - b|) * 2 ^ 56 := by
          rw [hsplit]
          have := abs_add_le (∫ t in x..a, C.h t) (∫ t in b..y, C.h t)
          gcongr; linarith
      _ = (1 + C.weights) * (|a - x| * 2 ^ 56 + |y - b| * 2 ^ 56) := by ring
      _ ≤ (1 + C.weights) * (((start.hi : ℝ) - start.lo) + ((stop.hi : ℝ) - stop.lo)) := by gcongr
      _ ≤ e.hi := by nlinarith

/-- **`integral` encloses the integral between the exact coordinates.** -/
theorem integral_has (hS : S.Encloses C) {start stop r : Interval} {x y : ℝ}
    {cache cache' : List Cell} {seen : List (ℤ × ℤ)} (hx : start.Has x) (hy : stop.Has y)
    (hxr : S.Inside start) (hyr : S.Inside stop) (hcache : ∀ c ∈ cache, CellValid C c)
    (h : S.integral start stop cache = some (r, cache', seen))
    (hcls : ∀ p ∈ seen, S.Classified C p.1 p.2) :
    r.Has (C.curve.H y - C.curve.H x) ∧ ∀ c ∈ cache', CellValid C c := by
  have eH : ∀ s t, C.curve.H t - C.curve.H s = ∫ v in s..t, C.h v := programCurve_H _ _ _ _
  have hcache' : ∀ c ∈ (if cache.length ≥ 128 then [] else cache), CellValid C c := by
    split
    · intro c hc; cases hc
    · exact hcache
  unfold integral at h
  dsimp only at h
  split at h
  · rename_i hlt
    peel h with s hs
    cases h
    obtain ⟨h1, h2⟩ := integralOrdered_has hS hy hx hlt.le hyr hxr hcache' hs hcls
    refine ⟨?_, h2⟩
    have := neg_has h1
    rwa [← eH, neg_sub] at this
  · rename_i hle
    rw [eH]
    exact integralOrdered_has hS hx hy (not_lt.1 hle) hxr hyr hcache' h hcls

/-! ## The gain of a swap -/

/-- What `invariant_delta_bounds` returns, with the record of the run that the theorem reads. -/
structure Outcome where
  delta : Interval
  cache : List Cell
  seen : List (ℤ × ℤ)
  dropped : Bool

/-- The enclosure over the straight segment between two nearby points. -/
def nearby (z w : Reserves) (p0 p1 : Interval) : Option Interval := do
  let x1 ← ratio w.1 z.1
  let y0 ← ratio z.2 z.1
  let y1 ← ratio w.2 z.1
  let price : Interval := ⟨min p0.lo p1.lo, max p0.hi p1.hi⟩
  let x : Interval := ⟨min one x1.lo, max one x1.hi⟩
  let y : Interval := ⟨min y0.lo y1.lo, max y0.hi y1.hi⟩
  let n ← price.mul (x1.sub unit)
  let m ← price.mul x
  (n.add (y1.sub y0)).div (y.add m)

/-- Reserves within a thousandth of each other. -/
def isNear (z w : Reserves) : Bool :=
  decide (max w.1 z.1 - min w.1 z.1 ≤ z.1 / 1000) && decide (max w.2 z.2 - min w.2 z.2 ≤ z.2 / 1000)

variable (S) in
/-- The shortcut: `none` for a failed step, `some none` when it does not apply. -/
def shortcut (c : ℕ) (z w : Reserves) (a b : Interval) : Option (Option Interval) :=
  if isNear z w then do
    let p0 ← S.priceAt c a
    let p1 ← S.priceAt c b
    let d ← nearby z w p0 p1
    return if d.hi - d.lo ≤ errorQ56 then some d else none
  else some none

variable (S) in
/-- `invariant_delta_bounds`. -/
def deltaBounds (c : ℕ) (z w : Reserves) (cache : List Cell) : Option Outcome :=
  if z = w then some ⟨zero, cache, [], false⟩
  else do
    let a ← S.coordinate c z
    let b ← S.coordinate c w
    let s ← S.shortcut c z w a.1 b.1
    match s with
    | some d => some ⟨d, cache, [], a.2 || b.2⟩
    | none => do
      let q ← ratio w.1 z.1
      let x ← q.ln
      let i ← S.integral a.1 b.1 cache
      let nb ← S.primitive b.1
      let na ← S.primitive a.1
      return ⟨(x.add (nb.sub na)).add i.1, i.2.1, i.2.2, a.2 || b.2⟩

theorem between_has {u v : ℝ} {i j : Interval} (hi : i.Has u) (hj : j.Has v) {s : ℝ} (hs : s ∈ Icc (0 : ℝ) 1) :
    (⟨min i.lo j.lo, max i.hi j.hi⟩ : Interval).Has (u + s * (v - u)) := by
  have e : (u + s * (v - u)) * 2 ^ 56 = (1 - s) * (u * 2 ^ 56) + s * (v * 2 ^ 56) := by ring
  have h0 := hs.1
  have h1 : 0 ≤ 1 - s := by linarith [hs.2]
  constructor
  · rw [e, Int.cast_min]
    have a1 := (min_le_left (i.lo : ℝ) j.lo).trans hi.1
    have a2 := (min_le_right (i.lo : ℝ) j.lo).trans hj.1
    nlinarith
  · rw [e, Int.cast_max]
    have a1 := hi.2.trans (le_max_left (i.hi : ℝ) j.hi)
    have a2 := hj.2.trans (le_max_right (i.hi : ℝ) j.hi)
    nlinarith

/-- **The shortcut encloses the exact gain.** -/
theorem nearby_has (hc : C.lam ≤ 1) {c : ℕ} (hc0 : 0 < c) {z w : Reserves} {p q : C.curve.Point}
    (hz : IsPoint C c z p) (hw : IsPoint C c w q) {p0 p1 d : Interval}
    (h0 : p0.Has (C.curve.P p.t * (c / priceScale))) (h1 : p1.Has (C.curve.P q.t * (c / priceScale)))
    (h : nearby z w p0 p1 = some d) : d.Has (Guided.gain p q) := by
  have hp56 : (0 : ℝ) < 2 ^ 56 := by positivity
  have hk : (0 : ℝ) < (c : ℝ) / (priceScale : ℕ) := by
    have h2 : (0 : ℝ) < c := by exact_mod_cast hc0
    have h3 : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
    positivity
  set k := (c : ℝ) / (priceScale : ℕ)
  have hpx := p.x_pos
  have hqx := q.x_pos
  have hpy := p.y_pos
  have hqy := q.y_pos
  unfold nearby at h
  peel h with x1 hx1
  peel h with y0 hy0
  peel h with y1 hy1
  peel h with n hn
  peel h with m hm
  have ex1 := ratio_has hx1
  have ey0 := ratio_has hy0
  have ey1 := ratio_has hy1
  rw [← hz.x, ← hw.x] at ex1
  rw [← hz.x, ← hz.y] at ey0
  rw [← hz.x, ← hw.y] at ey1
  -- Every slope along the segment is in the returned interval.
  have key : ∀ s ∈ Icc (0 : ℝ) 1, ∀ t ∈ uIcc p.t q.t, d.Has (Guided.slopeAt p q s t) := by
    intro s hs t ht
    have hP := C.curve.P_pos t
    have hprice : (⟨min p0.lo p1.lo, max p0.hi p1.hi⟩ : Interval).Has (C.curve.P t * k) := by
      have hmono : Monotone C.curve.P := boundedPrice_mono hc
      have h2 := hmono.image_uIcc_subset (mem_image_of_mem _ ht)
      obtain ⟨l1, l2⟩ := h2
      constructor
      · rw [Int.cast_min]
        rcases min_le_iff.1 l1 with h3 | h3
        · exact (min_le_left _ _).trans (h0.1.trans (by gcongr))
        · exact (min_le_right _ _).trans (h1.1.trans (by gcongr))
      · rw [Int.cast_max]
        rcases le_max_iff.1 l2 with h3 | h3
        · exact le_trans (by gcongr) (h0.2.trans (le_max_left _ _))
        · exact le_trans (by gcongr) (h1.2.trans (le_max_right _ _))
    have hx : (⟨min one x1.lo, max one x1.hi⟩ : Interval).Has (1 + s * (q.x / p.x - 1)) :=
      between_has (i := unit) unit_has ex1 hs
    have hy := between_has ey0 ey1 hs
    have hd := div_has (add_has (mul_has hprice (sub_has ex1 unit_has) hn) (sub_has ey1 ey0))
      (add_has hy (mul_has hprice hx hm)) h
    convert hd using 1
    unfold Guided.slopeAt
    have d1 := Guided.between_pos hpx hqx hs
    have d2 := Guided.between_pos hpy hqy hs
    have hden : 0 < p.y + s * (q.y - p.y) + C.curve.P t * (p.x + s * (q.x - p.x)) := by positivity
    have e1 : C.curve.P t * k * (q.x / p.x - 1) + (q.y * k / p.x - p.y * k / p.x) =
        k / p.x * (q.y - p.y + C.curve.P t * (q.x - p.x)) := by field_simp; ring
    have e2 : p.y * k / p.x + s * (q.y * k / p.x - p.y * k / p.x) +
        C.curve.P t * k * (1 + s * (q.x / p.x - 1)) =
        k / p.x * (p.y + s * (q.y - p.y) + C.curve.P t * (p.x + s * (q.x - p.x))) := by field_simp
    rw [e1, e2, mul_div_mul_left _ _ (by positivity)]
  have := Guided.segment_gain (m := (d.lo : ℝ) / 2 ^ 56) (M := (d.hi : ℝ) / 2 ^ 56) fun s hs t ht => by
    have := key s hs t ht
    exact ⟨(div_le_iff₀ hp56).2 this.1, (le_div_iff₀ hp56).2 this.2⟩
  exact ⟨(div_le_iff₀ hp56).1 this.1, (le_div_iff₀ hp56).1 this.2⟩

/-- A computed coordinate never leaves the band table. -/
theorem coordinate_inside (hS : S.Encloses C) {c : ℕ} {z : Reserves} {i : Interval} {f : Bool}
    (h : S.coordinate c z = some (i, f)) : S.Inside i := by
  intro hne
  unfold coordinate at h
  peel h with r hr
  rw [ite_eq_right (fun h0 => hne (List.isEmpty_iff.1 h0))] at h
  peel h with s hs
  peel h with t ht
  simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨rfl, -⟩ := h
  -- Every band lies inside the table.
  have hbands : ∀ B ∈ S.bands, -(32 * one) ≤ B.left.lo ∧ B.right.hi ≤ 32 * one := by
    have hw := hS.within
    have hb := hS.bands hne
    have aux : ∀ {cuts : List (Interval × Interval)} {first : Bool} {bs : List Band},
        (∀ p ∈ cuts, -(32 * one) ≤ p.1.lo ∧ p.1.hi ≤ 32 * one) → buildBands S.layers first cuts = some bs →
        ∀ B ∈ bs, -(32 * one) ≤ B.left.lo ∧ B.right.hi ≤ 32 * one := by
      intro cuts
      induction cuts with
      | nil => intro first bs _ hb B hB; simp only [buildBands, Option.some.injEq] at hb; rw [← hb] at hB; cases hB
      | cons p rest ih =>
        intro first bs hw hb B hB
        cases rest with
        | nil => simp only [buildBands, Option.some.injEq] at hb; rw [← hb] at hB; cases hB
        | cons q rest =>
          obtain ⟨v, l, r, tail, -, -, -, htail, rfl⟩ := buildBands_cons hb
          rcases List.mem_cons.1 hB with rfl | hB
          · exact ⟨(hw p List.mem_cons_self).1, (hw q (List.mem_cons_of_mem _ List.mem_cons_self)).2⟩
          · exact ih (fun c hc => hw c (List.mem_cons_of_mem _ hc)) htail B hB
    exact aux hw hb
  have aux : ∀ {bs : List Band} {s s' : Option Interval × Bool},
      (∀ B ∈ bs, -(32 * one) ≤ B.left.lo ∧ B.right.hi ≤ 32 * one) →
      (∀ i, s.1 = some i → -(32 * one) ≤ i.lo ∧ i.hi ≤ 32 * one) →
      bs.foldlM (coordinateStep r) s = some s' →
      ∀ i, s'.1 = some i → -(32 * one) ≤ i.lo ∧ i.hi ≤ 32 * one := by
    intro bs
    induction bs with
    | nil =>
      intro s s' _ hs h
      simp only [List.foldlM_nil, Option.pure_def, Option.some.injEq] at h
      subst h; exact hs
    | cons B bs ih =>
      intro s s' hb hs h
      rw [List.foldlM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
      obtain ⟨m, hm, h⟩ := h
      refine ih (fun B' hB' => hb B' (List.mem_cons_of_mem _ hB')) ?_ h
      obtain ⟨b1, b2⟩ := hb B List.mem_cons_self
      unfold coordinateStep at hm
      split at hm
      · cases hm; exact hs
      peel hm with u hu
      split at hm
      · cases hm
      peel hm with t ht
      split at hm
      · cases hm
        intro i hi
        dsimp only at hi
        cases hs1 : s.1 with
        | none =>
          rw [hs1] at hi
          simp only [join, Option.some.injEq] at hi
          subst hi
          exact ⟨b1.trans (le_max_right _ _), (min_le_right _ _).trans b2⟩
        | some j =>
          rw [hs1] at hi
          simp only [join, Option.some.injEq] at hi
          subst hi
          obtain ⟨j1, j2⟩ := hs j hs1
          exact ⟨le_min j1 (b1.trans (le_max_right _ _)), max_le j2 ((min_le_right _ _).trans b2)⟩
      · cases hm; exact hs
  exact aux hbands (by intro i hi; cases hi) hs t ht

/-- No certificate reports a dropped band: each coordinate's flag is `false` (`coordinate_flag`). -/
theorem deltaBounds_dropped {c : ℕ} {z w : Reserves} {cache : List Cell} {o : Outcome}
    (h : S.deltaBounds c z w cache = some o) : o.dropped = false := by
  unfold deltaBounds at h
  split at h
  · cases h; rfl
  peel h with a ha
  peel h with b hb
  peel h with s hs
  obtain ⟨a, fa⟩ := a
  obtain ⟨b, fb⟩ := b
  rw [coordinate_flag ha] at h
  rw [coordinate_flag hb] at h
  split at h
  · cases h; rfl
  · peel h with r hr
    peel h with x hx
    peel h with i hi
    peel h with nb hnb
    peel h with na hna
    cases h; rfl

/-- **The certificate is sound.** Whenever `invariant_delta_bounds` returns, the interval
contains the exact gain `U(w) - U(z)`. -/
theorem deltaBounds_has (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {z w : Reserves}
    {p q : C.curve.Point} (hz : IsPoint C c z p) (hw : IsPoint C c w q) (hzr : S.InRange p.t)
    (hwr : S.InRange q.t) {cache : List Cell} (hcache : ∀ x ∈ cache, CellValid C x) {o : Outcome}
    (h : S.deltaBounds c z w cache = some o) (hd : o.dropped = false)
    (hcls : ∀ x ∈ o.seen, S.Classified C x.1 x.2) :
    o.delta.Has (Guided.gain p q) ∧ ∀ x ∈ o.cache, CellValid C x := by
  unfold deltaBounds at h
  split at h
  · -- The same reserves.
    rename_i he
    cases h
    subst he
    have ht : p.t = q.t := by
      apply C.curve.R_strictMono.injective
      rw [← ratio_eq hc hz, ← ratio_eq hc hw]
    have hx : p.x = q.x := by rw [hz.x, hw.x]
    have : Guided.gain p q = 0 := by
      unfold Guided.gain Guided.Point.U; rw [ht, hx, sub_self]
    rw [this]
    exact ⟨zero_has, hcache⟩
  peel h with a ha
  peel h with b hb
  peel h with s hs
  obtain ⟨a, fa⟩ := a
  obtain ⟨b, fb⟩ := b
  split at h
  · -- The nearby shortcut.
    rename_i d
    cases h
    simp only [Bool.or_eq_false_iff] at hd
    obtain ⟨rfl, rfl⟩ := hd
    have hta := coordinate_has hS hc hz hzr ha
    have htb := coordinate_has hS hc hw hwr hb
    refine ⟨?_, hcache⟩
    unfold shortcut at hs
    split at hs
    · peel hs with p0 hp0
      peel hs with p1 hp1
      peel hs with d' hd'
      simp only [Option.pure_def, Option.some.injEq] at hs
      split at hs
      · cases hs
        exact nearby_has C.lam_lt.le hc hz hw (priceAt_has hS hta hp0) (priceAt_has hS htb hp1) hd'
      · cases hs
    · cases hs
  · -- The three-term certificate.
    peel h with r hr
    peel h with x hx
    peel h with i hi
    peel h with nb hnb
    peel h with na hna
    cases h
    simp only [Bool.or_eq_false_iff] at hd
    obtain ⟨rfl, rfl⟩ := hd
    have hta := coordinate_has hS hc hz hzr ha
    have htb := coordinate_has hS hc hw hwr hb
    obtain ⟨h1, h2⟩ := integral_has hS hta htb (coordinate_inside hS ha) (coordinate_inside hS hb)
      hcache hi hcls
    refine ⟨?_, h2⟩
    have hlog := (ln_has (ratio_has hr) hx).2
    rw [← hz.x, ← hw.x] at hlog
    rw [Guided.gain_eq]
    exact add_has (add_has hlog (sub_has (primitive_has hS htb hwr hnb) (primitive_has hS hta hzr hna))) h1

end Stored

end Oracle

end Dusk
