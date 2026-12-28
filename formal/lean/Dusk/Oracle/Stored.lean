import Dusk.Oracle.Select

/-!
# What the program stores for a curve

`BoundedOracleCurve` keeps intervals for the layers, their logarithms, the price rule and the
breaks. This file models `raw_coefficients`, `build_bands`, `coefficients` and `exponent`, and
shows that they enclose the parameters of the cell's region.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval

/-- `I::integer`. -/
def whole (n : ℤ) : Interval := point (n * one)

theorem whole_has (n : ℤ) : (whole n).Has n := by
  constructor <;> norm_num [whole, point, one]

/-- What the program stores for a layer. -/
structure LayerI where
  weight : Interval
  lower : Interval
  upper : Interval
  logLower : Interval
  logUpper : Interval

structure LayerI.Has (i : LayerI) (L : Layer) : Prop where
  weight : i.weight.Has L.w
  lower : i.lower.Has L.l
  upper : i.upper.Has L.u
  logLower : i.logLower.Has (Real.log L.l)
  logUpper : i.logUpper.Has (Real.log L.u)

/-- The real curve and price rule behind the stored intervals. -/
structure Config where
  Ls : List Layer
  lam : ℝ
  r : ℝ
  c : ℝ
  lam_pos : 0 < lam
  lam_lt : lam < 1
  c_pos : 0 < c

namespace Config

variable (C : Config)

noncomputable def h (t : ℝ) : ℝ := integrand C.Ls C.lam C.r C.c t
noncomputable def region (m : ℝ) : Region := regionAt C.Ls C.lam C.r C.c m
noncomputable def curve : Guided := programCurve C.Ls C.lam C.r C.c
noncomputable def weights : ℝ := (C.Ls.map fun L => L.w).sum

theorem h_integrable (a b : ℝ) : IntervalIntegrable C.h MeasureTheory.volume a b :=
  integrand_integrable _ _ _ _ a b

theorem h_bound (t : ℝ) : |C.h t| ≤ 1 + C.weights := integrand_bound _ _ _ _ t

theorem weights_nonneg : 0 ≤ C.weights := sum_nonneg_map fun L => L.w_nonneg

end Config

/-! ## Band coefficients -/

/-- One round of `raw_coefficients`. -/
def rawStep (t : ℤ) (s : Interval × Interval × Interval) (L : LayerI) :
    Option (Interval × Interval × Interval) :=
  if t < L.logLower.lo then do
    let p ← unit.div L.lower
    let q ← unit.div L.upper
    let m ← L.weight.mul (p.sub q)
    return (s.1, s.2.1.add m, s.2.2)
  else if L.logUpper.hi < t then do
    let m ← L.weight.mul (L.upper.sub L.lower)
    return (s.1, s.2.1, s.2.2.add m)
  else do
    let p ← L.weight.div L.upper
    let m ← L.weight.mul L.lower
    return (s.1.add L.weight, s.2.1.sub p, s.2.2.sub m)

/-- `raw_coefficients`. -/
def rawCoefficients (Is : List LayerI) (t : ℤ) : Option (Interval × Interval × Interval) :=
  Is.foldlM (rawStep t) (unit, zero, zero)

/-- `t` is outside the interval of a break. -/
def Apart (cut : Interval) (t : ℤ) : Prop := t < cut.lo ∨ cut.hi < t

theorem lt_of_lt_lo {i : Interval} {x : ℝ} {t : ℤ} (hx : i.Has x) (h : t < i.lo) :
    (t : ℝ) / 2 ^ 56 < x := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  rw [div_lt_iff₀ hp]
  exact lt_of_lt_of_le (by exact_mod_cast h) hx.1

theorem lt_of_hi_lt {i : Interval} {x : ℝ} {t : ℤ} (hx : i.Has x) (h : i.hi < t) :
    x < (t : ℝ) / 2 ^ 56 := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  rw [lt_div_iff₀ hp]
  exact lt_of_le_of_lt hx.2 (by exact_mod_cast h)

theorem rawStep_has {t : ℤ} {s v : Interval × Interval × Interval} {I : LayerI} {L : Layer}
    {x y z : ℝ} (hL : I.Has L) (h1 : Apart I.logLower t) (h2 : Apart I.logUpper t)
    (hx : s.1.Has x) (hy : s.2.1.Has y) (hz : s.2.2.Has z) (h : rawStep t s I = some v) :
    v.1.Has (x + L.cA (t / 2 ^ 56)) ∧ v.2.1.Has (y + L.cB (t / 2 ^ 56)) ∧
      v.2.2.Has (z + L.cD (t / 2 ^ 56)) := by
  have hl := L.l_pos
  have hu : 0 < L.u := hl.trans L.l_lt
  have low : ∀ m : ℝ, Real.exp m < L.l ↔ m < Real.log L.l := fun m => (Real.lt_log_iff_exp_lt hl).symm
  have high : ∀ m : ℝ, L.u < Real.exp m ↔ Real.log L.u < m := fun m => (Real.log_lt_iff_lt_exp hu).symm
  unfold rawStep at h
  unfold Layer.cA Layer.cB Layer.cD
  simp only [low, high]
  split at h
  · rename_i h3
    have h4 := lt_of_lt_lo hL.logLower h3
    peel h with p hp
    peel h with q hq
    peel h with m hm
    cases h
    simp only [h4, ite_true, add_zero]
    exact ⟨hx, add_has hy (mul_has hL.weight (sub_has (div_has unit_has hL.lower hp)
      (div_has unit_has hL.upper hq)) hm), hz⟩
  rename_i h3
  have h4 : ¬(t : ℝ) / 2 ^ 56 < Real.log L.l :=
    not_lt.2 (lt_of_hi_lt hL.logLower (h1.resolve_left h3)).le
  split at h
  · rename_i h5
    have h6 := lt_of_hi_lt hL.logUpper h5
    peel h with m hm
    cases h
    simp only [h4, h6, ite_true, ite_false, add_zero]
    exact ⟨hx, hy, add_has hz (mul_has hL.weight (sub_has hL.upper hL.lower) hm)⟩
  · rename_i h5
    have h6 : ¬Real.log L.u < (t : ℝ) / 2 ^ 56 :=
      not_lt.2 (lt_of_lt_lo hL.logUpper (h2.resolve_right h5)).le
    peel h with p hp
    peel h with m hm
    cases h
    simp only [h4, h6, ite_false]
    refine ⟨add_has hx hL.weight, ?_, ?_⟩
    · have := sub_has hy (div_has hL.weight hL.upper hp)
      rwa [sub_eq_add_neg] at this
    · have := sub_has hz (mul_has hL.weight hL.lower hm)
      rwa [sub_eq_add_neg] at this

theorem rawFold_has {t : ℤ} {Is : List LayerI} {Ls : List Layer} (hL : List.Forall₂ LayerI.Has Is Ls) :
    ∀ {s v : Interval × Interval × Interval} {x y z : ℝ},
      (∀ I ∈ Is, Apart I.logLower t ∧ Apart I.logUpper t) →
      s.1.Has x → s.2.1.Has y → s.2.2.Has z → Is.foldlM (rawStep t) s = some v →
      v.1.Has (x + (Ls.map fun L => L.cA (t / 2 ^ 56)).sum) ∧
        v.2.1.Has (y + (Ls.map fun L => L.cB (t / 2 ^ 56)).sum) ∧
        v.2.2.Has (z + (Ls.map fun L => L.cD (t / 2 ^ 56)).sum) := by
  induction hL with
  | nil =>
    intro s v x y z _ hx hy hz h
    simp only [List.foldlM_nil, Option.pure_def, Option.some.injEq] at h
    subst h
    simpa using ⟨hx, hy, hz⟩
  | cons h1 _ ih =>
    intro s v x y z ha hx hy hz h
    rw [List.foldlM_cons, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨s', hs', h⟩ := h
    obtain ⟨a1, a2⟩ := ha _ List.mem_cons_self
    obtain ⟨e1, e2, e3⟩ := rawStep_has h1 a1 a2 hx hy hz hs'
    have := ih (fun I hI => ha I (List.mem_cons_of_mem _ hI)) e1 e2 e3 h
    simpa only [List.map_cons, List.sum_cons, ← add_assoc] using this

/-- `raw_coefficients` encloses the coefficients of the region at `t`. -/
theorem rawCoefficients_has {t : ℤ} {Is : List LayerI} {C : Config} {v : Interval × Interval × Interval}
    (hL : List.Forall₂ LayerI.Has Is C.Ls) (ha : ∀ I ∈ Is, Apart I.logLower t ∧ Apart I.logUpper t)
    (h : rawCoefficients Is t = some v) :
    v.1.Has (C.region (t / 2 ^ 56)).A ∧ v.2.1.Has (C.region (t / 2 ^ 56)).B ∧
      v.2.2.Has (C.region (t / 2 ^ 56)).D := by
  have := rawFold_has hL ha unit_has zero_has zero_has h
  rwa [zero_add, zero_add] at this

/-- The result depends only on which side of each layer bound the coordinate is. -/
theorem rawCoefficients_congr {t m : ℤ} {Is : List LayerI}
    (h : ∀ I ∈ Is, (t < I.logLower.lo ↔ m < I.logLower.lo) ∧ (I.logUpper.hi < t ↔ I.logUpper.hi < m)) :
    rawCoefficients Is t = rawCoefficients Is m := by
  unfold rawCoefficients
  generalize ((unit, zero, zero) : Interval × Interval × Interval) = s
  induction Is generalizing s with
  | nil => rfl
  | cons I Is ih =>
    obtain ⟨h1, h2⟩ := h I List.mem_cons_self
    have e : rawStep t s I = rawStep m s I := by unfold rawStep; simp only [h1, h2]
    rw [List.foldlM_cons, List.foldlM_cons, e]
    congr 1
    funext s'
    exact ih (fun I hI => h I (List.mem_cons_of_mem _ hI)) s'

/-! ## The band table -/

/-- One native band with its ends, its range of quote per base and its coefficients. The last
band has no upper ratio: the program stores `i128::MAX`. -/
structure Band where
  left : Interval
  right : Interval
  rLeft : Interval
  rRight : Option Interval
  a : Interval
  b : Interval
  d : Interval

/-- Where `build_bands` evaluates the coefficients between two cuts. -/
def middle (p q : Interval) : ℤ := p.hi + (q.lo - p.hi) / 2

/-- `(a u + d) / (a / u + b)`: quote per base at a cut. -/
def cutRatio (v : Interval × Interval × Interval) (u : Interval) : Option Interval := do
  let au ← v.1.mul u
  let q ← v.1.div u
  (au.add v.2.2).div (q.add v.2.1)

def leftRatio (first : Bool) (v : Interval × Interval × Interval) (u : Interval) : Option Interval :=
  if first then some zero else cutRatio v u

def rightRatio (last : Bool) (v : Interval × Interval × Interval) (u : Interval) :
    Option (Option Interval) :=
  if last then some none else (cutRatio v u).map some

/-- `build_bands` over the sorted cuts, each a pair of a logarithm and its exponential. -/
def buildBands (Is : List LayerI) (first : Bool) : List (Interval × Interval) → Option (List Band)
  | p :: q :: rest => do
    let v ← rawCoefficients Is (middle p.1 q.1)
    let l ← leftRatio first v p.2
    let r ← rightRatio rest.isEmpty v q.2
    let tail ← buildBands Is false (q :: rest)
    return ⟨p.1, q.1, l, r, v.1, v.2.1, v.2.2⟩ :: tail
  | _ => some []

/-- The stored curve. `cuts` are the layer bounds in order, between `-32` and `32`. -/
structure Stored where
  layers : List LayerI
  cuts : List (Interval × Interval)
  bands : List Band
  lambda : Interval
  logReference : Interval
  logCap : Interval
  low : Interval
  high : Interval
  maxH : Interval

/-- Stored cuts at real positions. The exponential matters except at the two sentinels. -/
inductive Positions : Bool → List (Interval × Interval) → List ℝ → Prop
  | last {p : Interval × Interval} : p.1.Has 32 → Positions false [p] [32]
  | cons {first : Bool} {p q : Interval × Interval} {x y : ℝ} {rest : List (Interval × Interval)}
      {xs : List ℝ} : p.1.Has x → (first = false → p.2.Has (Real.exp x)) →
      Positions false (q :: rest) (y :: xs) → Positions first (p :: q :: rest) (x :: y :: xs)

namespace Stored

variable (S : Stored)

/-- `breaks`: the layer bounds and the two ends of the unclipped range. -/
def breaks : List Interval := (S.layers.flatMap fun I => [I.logLower, I.logUpper]) ++ [S.low, S.high]

/-- `coefficients`: the first stored band that covers `t`. -/
def coefficients (t : ℤ) : Option (Interval × Interval × Interval) :=
  if S.layers.isEmpty then some (unit, zero, zero)
  else (S.bands.find? fun B => decide (B.left.lo ≤ t) && decide (t ≤ B.right.hi)).map
    fun B => (B.a, B.b, B.d)

def correction (t : ℤ) : Option Interval := (S.logReference.sub ((point t).scale 2)).mul S.lambda

/-- `exponent`: slope and offset of `ln p` in the coordinate. -/
def exponent (t : ℤ) : Option (Interval × Interval) := do
  let e ← S.correction t
  if S.logCap.hi < e.lo then return (whole 2, S.logCap)
  else if e.hi < -S.logCap.hi then return (whole 2, S.logCap.neg)
  else do
    let m ← S.logReference.mul S.lambda
    return ((unit.sub S.lambda).scale 2, m)

/-- The stored intervals enclose the real curve. -/
structure Encloses (C : Config) : Prop where
  layers : List.Forall₂ LayerI.Has S.layers C.Ls
  lambda : S.lambda.Has C.lam
  reference : S.logReference.Has C.r
  cap : S.logCap.Has C.c
  low : S.low.Has ((C.r - C.c / C.lam) / 2)
  high : S.high.Has ((C.r + C.c / C.lam) / 2)
  maxH : S.maxH.Has (2 + 2 * C.weights)
  /-- The band table. A curve without layers has none. -/
  bands : S.layers ≠ [] → buildBands S.layers true S.cuts = some S.bands
  positions : S.layers ≠ [] → ∃ xs, Positions true S.cuts (-32 :: xs) ∧
    ∀ L ∈ C.Ls, Real.log L.l ∈ xs ∧ Real.log L.u ∈ xs
  /-- The cuts are in order and do not overlap. -/
  sorted : S.cuts.Pairwise fun p q => p.1.hi + 2 ≤ q.1.lo
  ordered : ∀ p ∈ S.cuts, p.1.lo ≤ p.1.hi
  within : ∀ p ∈ S.cuts, -(32 * one) ≤ p.1.lo ∧ p.1.hi ≤ 32 * one
  mem : ∀ I ∈ S.layers, I.logLower ∈ S.cuts.map Prod.fst ∧ I.logUpper ∈ S.cuts.map Prod.fst
  /-- Every cut but the sentinels is a layer bound. -/
  source : ∀ p ∈ S.cuts, p.1 ∈ S.breaks ∨ p.1 = whole (-32) ∨ p.1 = whole 32
  bare : S.layers = [] → S.cuts = []

/-- The interval test at `t` found the branch the price rule is on. It can only miss it within
rounding distance of the end of the unclipped range. -/
def Settled (C : Config) (t : ℤ) : Prop :=
  ∀ e, S.correction t = some e → ¬S.logCap.hi < e.lo → ¬e.hi < -S.logCap.hi →
    C.lam * (C.r - 2 * (t / 2 ^ 56)) ≤ C.c ∧ -C.c ≤ C.lam * (C.r - 2 * (t / 2 ^ 56))

end Stored

/-- Opens a successful step of `buildBands`. -/
theorem buildBands_cons {Is : List LayerI} {first : Bool} {p q : Interval × Interval}
    {rest : List (Interval × Interval)} {bs : List Band}
    (h : buildBands Is first (p :: q :: rest) = some bs) :
    ∃ v l r tail, rawCoefficients Is (middle p.1 q.1) = some v ∧ leftRatio first v p.2 = some l ∧
      rightRatio rest.isEmpty v q.2 = some r ∧ buildBands Is false (q :: rest) = some tail ∧
      bs = ⟨p.1, q.1, l, r, v.1, v.2.1, v.2.2⟩ :: tail := by
  unfold buildBands at h
  peel h with v hv
  peel h with l hl
  peel h with r hr
  peel h with tail ht
  cases h
  exact ⟨v, l, r, tail, hv, hl, hr, ht, rfl⟩

/-- The band found lies in the same gap between cuts as `t`. -/
theorem find_spec {Is : List LayerI} {t : ℤ} {B : Band} : ∀ {rest : List (Interval × Interval)}
    {p : Interval × Interval} {first : Bool} {bs : List Band},
    (p :: rest).Pairwise (fun p q => p.1.hi + 2 ≤ q.1.lo) →
    (∀ c ∈ p :: rest, c.1.lo ≤ c.1.hi ∧ Apart c.1 t) → buildBands Is first (p :: rest) = some bs →
    bs.find? (fun B => decide (B.left.lo ≤ t) && decide (t ≤ B.right.hi)) = some B →
    ∃ m, rawCoefficients Is m = some (B.a, B.b, B.d) ∧ p.1.hi < t ∧ p.1.hi < m ∧
      ∀ c ∈ rest, (t < c.1.lo ∧ m < c.1.lo) ∨ (c.1.hi < t ∧ c.1.hi < m)
  | [], p, _, _, _, _, hb, h => by
    simp only [buildBands, Option.some.injEq] at hb
    rw [← hb] at h; simp at h
  | q :: rest, p, first, bs, hs, hc, hb, h => by
    obtain ⟨hs1, hs2⟩ := List.pairwise_cons.1 hs
    obtain ⟨hs3, -⟩ := List.pairwise_cons.1 hs2
    have hpq := hs1 q List.mem_cons_self
    obtain ⟨p1, p2⟩ := hc p List.mem_cons_self
    obtain ⟨q1, q2⟩ := hc q (List.mem_cons_of_mem _ List.mem_cons_self)
    obtain ⟨v, l, r, tail, hv, -, -, htail, rfl⟩ := buildBands_cons hb
    rw [List.find?_cons] at h
    split at h
    · rename_i ht
      simp only [Bool.and_eq_true, decide_eq_true_eq] at ht
      cases h
      have h1 : p.1.hi < t := p2.resolve_left (not_lt.2 ht.1)
      have h2 : t < q.1.lo := q2.resolve_right (not_lt.2 ht.2)
      have h3 : p.1.hi < middle p.1 q.1 ∧ middle p.1 q.1 < q.1.lo := by unfold middle; omega
      refine ⟨_, hv, h1, h3.1, fun c hcm => ?_⟩
      rcases List.mem_cons.1 hcm with rfl | hcm
      · exact Or.inl ⟨h2, h3.2⟩
      · have := hs3 c hcm
        exact Or.inl ⟨by omega, by omega⟩
    · obtain ⟨m, h1, h2, h3, h4⟩ :=
        find_spec hs2 (fun c hcm => hc c (List.mem_cons_of_mem _ hcm)) htail h
      refine ⟨m, h1, by omega, by omega, fun c hcm => ?_⟩
      rcases List.mem_cons.1 hcm with rfl | hcm
      · exact Or.inr ⟨h2, h3⟩
      · exact h4 c hcm

namespace Stored

variable {S : Stored} {C : Config}

theorem correction_has (hS : S.Encloses C) {t : ℤ} {e : Interval} (h : S.correction t = some e) :
    e.Has (C.lam * (C.r - 2 * (t / 2 ^ 56))) := by
  have := mul_has (sub_has hS.reference (scale_has (point_has t) 2)) hS.lambda h
  convert this using 1
  push_cast; ring

/-- **`coefficients` encloses the region's band.** -/
theorem coefficients_has (hS : S.Encloses C) {t : ℤ} {v : Interval × Interval × Interval}
    (ht : ∀ p ∈ S.cuts, Apart p.1 t) (h : S.coefficients t = some v) :
    v.1.Has (C.region (t / 2 ^ 56)).A ∧ v.2.1.Has (C.region (t / 2 ^ 56)).B ∧
      v.2.2.Has (C.region (t / 2 ^ 56)).D := by
  have hap : ∀ I ∈ S.layers, Apart I.logLower t ∧ Apart I.logUpper t := by
    intro I hI
    obtain ⟨m1, m2⟩ := hS.mem I hI
    obtain ⟨p, hp, e1⟩ := List.mem_map.1 m1
    obtain ⟨q, hq, e2⟩ := List.mem_map.1 m2
    exact ⟨e1 ▸ ht p hp, e2 ▸ ht q hq⟩
  unfold coefficients at h
  split at h
  · rename_i he
    have he : S.layers = [] := List.isEmpty_iff.1 he
    refine rawCoefficients_has hS.layers hap ?_
    rw [he, ← h]; rfl
  · -- The band found is in the same gap as `t`.
    rename_i he
    have hne : S.layers ≠ [] := fun h0 => he (List.isEmpty_iff.2 h0)
    obtain ⟨B, hB, rfl⟩ := Option.map_eq_some_iff.1 h
    have hbands := hS.bands hne
    cases hcuts : S.cuts with
    | nil =>
      rw [hcuts] at hbands
      simp only [buildBands, Option.some.injEq] at hbands
      rw [← hbands] at hB; simp at hB
    | cons p rest =>
      have hsort := hS.sorted
      have hmem := fun q hq => And.intro (hS.ordered q hq) (ht q hq)
      rw [hcuts] at hsort hmem hbands
      obtain ⟨m, h1, h2, h3, h4⟩ := find_spec hsort hmem hbands hB
      refine rawCoefficients_has hS.layers hap ?_
      rw [← h1]
      refine rawCoefficients_congr fun I hI => ?_
      have side : ∀ c ∈ S.cuts, (t < c.1.lo ∧ m < c.1.lo) ∨ (c.1.hi < t ∧ c.1.hi < m) := by
        intro c hc
        rw [hcuts] at hc
        rcases List.mem_cons.1 hc with rfl | hc
        · exact Or.inr ⟨h2, h3⟩
        · exact h4 c hc
      obtain ⟨m1, m2⟩ := hS.mem I hI
      obtain ⟨p1, hp1, e1⟩ := List.mem_map.1 m1
      obtain ⟨p2, hp2, e2⟩ := List.mem_map.1 m2
      have o1 := hS.ordered _ hp1
      have o2 := hS.ordered _ hp2
      rw [← e1, ← e2]
      constructor
      · rcases side _ hp1 with h | h <;> constructor <;> intro <;> omega
      · rcases side _ hp2 with h | h <;> constructor <;> intro <;> omega

/-- **`exponent` encloses the region's price branch.** -/
theorem exponent_has (hS : S.Encloses C) {t : ℤ} {v : Interval × Interval} (hset : S.Settled C t)
    (h : S.exponent t = some v) :
    v.1.Has (C.region (t / 2 ^ 56)).σ ∧ v.2.Has (C.region (t / 2 ^ 56)).κ := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  unfold exponent at h
  rw [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
  obtain ⟨e, he, h⟩ := h
  have hc := correction_has hS he
  have hcap := hS.cap
  unfold Config.region regionAt
  dsimp only
  split at h
  · rename_i h1
    cases h
    have h2 : C.c < C.lam * (C.r - 2 * (t / 2 ^ 56)) := by
      have h3 : (S.logCap.hi : ℝ) < e.lo := by exact_mod_cast h1
      exact lt_of_mul_lt_mul_right (hcap.2.trans_lt (h3.trans_le hc.1)) hp.le
    simp only [h2, ite_true]
    exact ⟨by exact_mod_cast whole_has 2, hcap⟩
  split at h
  · rename_i h1 h2
    cases h
    have hc0 := C.c_pos
    have h3 : C.lam * (C.r - 2 * (t / 2 ^ 56)) < -C.c := by
      have h4 : (e.hi : ℝ) < -S.logCap.hi := by exact_mod_cast h2
      have h5 := hcap.2
      refine lt_of_mul_lt_mul_right (a := 2 ^ 56) ?_ hp.le
      linarith [hc.2]
    have h4 : ¬C.c < C.lam * (C.r - 2 * (t / 2 ^ 56)) := by linarith
    simp only [h3, h4, ite_true, ite_false]
    exact ⟨by exact_mod_cast whole_has 2, neg_has hcap⟩
  · rename_i h1 h2
    obtain ⟨h3, h4⟩ := hset e he h1 h2
    obtain ⟨m, hm, h⟩ := Option.bind_eq_some_iff.1 h
    cases h
    simp only [not_lt.2 h3, not_lt.2 h4, ite_false]
    refine ⟨?_, ?_⟩
    · have := scale_has (sub_has unit_has hS.lambda) 2
      convert this using 1
      push_cast; ring
    · have := mul_has hS.reference hS.lambda hm
      rwa [mul_comm] at this

end Stored

end Oracle

end Dusk
