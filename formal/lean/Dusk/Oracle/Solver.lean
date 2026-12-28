import Dusk.Oracle.Certificate

/-!
# Accepted swaps

`solve_output` tries candidate outputs, adds up the certificate between consecutive candidates
and returns one only when the lower end of the total covers the required gain. How it picks the
candidates does not matter for safety, so the theorem allows any choice. The setup step
`reconfigure` is modelled here too, so the result starts from the integer market parameters.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval

variable {S : Stored} {C : Config}

namespace Stored

/-- One certified move between two reserve pairs, with every condition the theorem reads. -/
structure Certified (S : Stored) (C : Config) (c : ℕ) (z w : Reserves) (cache : List Cell) (o : Outcome) :
    Prop where
  positive : 0 < w.1 ∧ 0 < w.2
  range : ∀ q : C.curve.Point, IsPoint C c w q → S.InRange q.t
  run : S.deltaBounds c z w cache = some o
  kept : o.dropped = false
  classified : ∀ x ∈ o.seen, S.Classified C x.1 x.2

/-- The states `solve_output` passes through: the last candidate's reserves, the total enclosure
so far and the cache. -/
inductive Reaches (S : Stored) (C : Config) (c : ℕ) (start : Reserves) (cache0 : List Cell) :
    Reserves → Interval → List Cell → Prop
  | start : Reaches S C c start cache0 start zero cache0
  | step {z w : Reserves} {d : Interval} {cache : List Cell} {o : Outcome} :
      Reaches S C c start cache0 z d cache → S.Certified C c z w cache o →
      Reaches S C c start cache0 w (d.add o.delta) o.cache

theorem isPoint_exists {c : ℕ} (hc : 0 < c) {z : Reserves} (h1 : 0 < z.1) (h2 : 0 < z.2) :
    ∃ p : C.curve.Point, IsPoint C c z p := by
  have hk : (0 : ℝ) < (c : ℝ) / (priceScale : ℕ) := by
    have h3 : (0 : ℝ) < c := by exact_mod_cast hc
    have h4 : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
    positivity
  have hx : (0 : ℝ) < z.1 := by exact_mod_cast h1
  have hy : (0 : ℝ) < z.2 := by exact_mod_cast h2
  obtain ⟨p, e1, e2⟩ := exists_point C hx (div_pos hy hk)
  exact ⟨p, e1, by rw [e2]; exact div_mul_cancel₀ _ hk.ne'⟩

/-- The running total encloses the exact gain since the start. -/
theorem reaches_has (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {start : Reserves} {cache0 : List Cell}
    (hcache : ∀ x ∈ cache0, CellValid C x) {p : C.curve.Point} (hp : IsPoint C c start p)
    (hrange : S.InRange p.t) {w : Reserves} {d : Interval} {cache : List Cell}
    (h : Reaches S C c start cache0 w d cache) :
    (∀ x ∈ cache, CellValid C x) ∧ ∃ q : C.curve.Point, IsPoint C c w q ∧ S.InRange q.t ∧
      d.Has (Guided.gain p q) := by
  induction h with
  | start =>
    refine ⟨hcache, p, hp, hrange, ?_⟩
    have : Guided.gain p p = 0 := by unfold Guided.gain; ring
    rw [this]; exact zero_has
  | step _ hcert ih =>
    obtain ⟨hvalid, q, hq, hqr, hd⟩ := ih
    obtain ⟨q', hq'⟩ := isPoint_exists (C := C) hc hcert.positive.1 hcert.positive.2
    have hqr' := hcert.range q' hq'
    obtain ⟨h1, h2⟩ := deltaBounds_has hS hc hq hq' hqr hqr' hvalid hcert.run hcert.kept hcert.classified
    refine ⟨h2, q', hq', hqr', ?_⟩
    rw [Guided.gain_trans p q q']
    exact add_has hd h1

/-- **An accepted output has the required gain.** `required` is in units of `2^-56`. -/
theorem accepted_gain (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {start w : Reserves}
    {cache0 cache : List Cell} (hcache : ∀ x ∈ cache0, CellValid C x) {p : C.curve.Point}
    (hp : IsPoint C c start p) (hrange : S.InRange p.t) {d : Interval} {required : ℤ}
    (h : Reaches S C c start cache0 w d cache) (hacc : 0 ≤ (d.sub (point required)).lo) :
    ∃ q : C.curve.Point, IsPoint C c w q ∧ (required : ℝ) / 2 ^ 56 ≤ Guided.gain p q := by
  obtain ⟨-, q, hq, -, hd⟩ := reaches_has hS hc hcache hp hrange h
  refine ⟨q, hq, ?_⟩
  rw [div_le_iff₀ (by positivity)]
  have h1 : (required : ℝ) ≤ d.lo := by
    have : required ≤ d.lo := by simp only [sub, neg, add, point] at hacc; omega
    exact_mod_cast this
  exact h1.trans hd.1

/-- The exact gain between two reserve pairs is nonnegative. -/
def NoLoss (C : Config) (c : ℕ) (z w : Reserves) : Prop :=
  ∀ p q : C.curve.Point, IsPoint C c z p → IsPoint C c w q → 0 ≤ Guided.gain p q

theorem isPoint_unique {c : ℕ} (hc : 0 < c) {z : Reserves} {p q : C.curve.Point}
    (hp : IsPoint C c z p) (hq : IsPoint C c z q) : p.U = q.U := by
  have ht : p.t = q.t := by
    apply C.curve.R_strictMono.injective
    rw [← ratio_eq hc hp, ← ratio_eq hc hq]
  have hx : p.x = q.x := by rw [hp.x, hq.x]
  unfold Guided.Point.U; rw [ht, hx]

/-- **Accepted swaps never lose.** With a nonnegative requirement the exact gain is
nonnegative. -/
theorem accepted_noLoss (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {start w : Reserves}
    {cache0 cache : List Cell} (hcache : ∀ x ∈ cache0, CellValid C x)
    (hrange : ∀ p : C.curve.Point, IsPoint C c start p → S.InRange p.t) {d : Interval} {required : ℤ}
    (hreq : 0 ≤ required) (h : Reaches S C c start cache0 w d cache)
    (hacc : 0 ≤ (d.sub (point required)).lo) : NoLoss C c start w := by
  intro p q hp hq
  obtain ⟨q', hq', hg⟩ := accepted_gain hS hc hcache hp (hrange p hp) h hacc
  have h3 : (0 : ℝ) ≤ (required : ℝ) / 2 ^ 56 := by
    have : (0 : ℝ) ≤ required := by exact_mod_cast hreq
    positivity
  have e := isPoint_unique hc hq hq'
  unfold Guided.gain at hg ⊢
  rw [e]; linarith

/-- A sequence of swaps, each without loss. -/
inductive Chain (C : Config) (c : ℕ) : Reserves → Reserves → Prop
  | refl (z : Reserves) : Chain C c z z
  | tail {z w v : Reserves} : Chain C c z w → 0 < v.1 → 0 < v.2 → NoLoss C c w v → Chain C c z v

/-- **No sequence of accepted swaps takes a reserve out for free.** However trades are split,
ordered or reversed, while the curve and the oracle reference stay the same: if base did not
grow, quote did not shrink, and the other way round. -/
theorem chain_no_extraction {c : ℕ} (hc : 0 < c) {z w : Reserves} (h1 : 0 < z.1) (h2 : 0 < z.2)
    (h : Chain C c z w) : (w.1 ≤ z.1 → z.2 ≤ w.2) ∧ (w.2 ≤ z.2 → z.1 ≤ w.1) := by
  have hk : (0 : ℝ) < (c : ℝ) / (priceScale : ℕ) := by
    have h3 : (0 : ℝ) < c := by exact_mod_cast hc
    have h4 : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
    positivity
  obtain ⟨p, hp⟩ := isPoint_exists (C := C) hc h1 h2
  have key : ∃ q : C.curve.Point, IsPoint C c w q ∧ 0 ≤ Guided.gain p q := by
    induction h with
    | refl => exact ⟨p, hp, by unfold Guided.gain; simp⟩
    | tail _ hv1 hv2 hstep ih =>
      obtain ⟨q, hq, hg⟩ := ih
      obtain ⟨q', hq'⟩ := isPoint_exists (C := C) hc hv1 hv2
      refine ⟨q', hq', ?_⟩
      rw [Guided.gain_trans p q q']
      linarith [hstep q q' hq hq']
  obtain ⟨q, hq, hg⟩ := key
  obtain ⟨a1, a2⟩ := Guided.no_extraction hg
  have ey : ∀ {u v : ℝ}, u * ((c : ℝ) / (priceScale : ℕ)) ≤ v * ((c : ℝ) / (priceScale : ℕ)) ↔ u ≤ v :=
    fun {u v} => mul_le_mul_iff_of_pos_right hk
  rw [hp.x, hq.x, ← ey (u := p.y), hp.y, hq.y] at a1
  rw [hp.x, hq.x, ← ey (u := q.y), hp.y, hq.y] at a2
  exact ⟨fun h => by exact_mod_cast a1 (by exact_mod_cast h), fun h => by exact_mod_cast a2 (by exact_mod_cast h)⟩

/-! ## From integer parameters -/

/-- `NAD`. -/
def nad : ℕ := 10 ^ 9

def storedLayer (weight : Interval) (high : ℕ) : Option LayerI := do
  let upper ← ratio high nad
  let lower ← unit.div upper
  let logLower ← lower.ln
  let logUpper ← upper.ln
  return ⟨weight, lower, upper, logLower, logUpper⟩

/-- The layers of a market: none, a core, or a core and a wider fade. `core` and `outer` are the
NAD square roots of the upper prices. -/
def storedLayers (weight : Interval) : List ℕ → Option (List LayerI)
  | [] => some []
  | high :: rest => do
    let L ← storedLayer weight high
    let tail ← storedLayers weight rest
    return L :: tail

/-- The sorted cuts of nested layers. -/
def nestedCuts (Is : List LayerI) : List (Interval × Interval) :=
  if Is.isEmpty then []
  else (whole (-32), zero) :: (Is.reverse.map fun I => (I.logLower, I.lower)) ++
    (Is.map fun I => (I.logUpper, I.upper)) ++ [(whole 32, zero)]

/-- `reconfigure`. `highs` lists the layers' upper bounds, core first. -/
def configure (tail concentrated : ℕ) (highs : List ℕ) (reference centre lambdaBps cap : ℕ) :
    Option Stored := do
  let lambda ← ratio lambdaBps 10000
  let rr ← ratio reference centre
  let logReference ← rr.ln
  let cc ← ratio cap nad
  let logCap ← cc.ln
  let share ← ratio concentrated tail
  let weight ← share.divideInteger (max highs.length 1)
  let layers ← storedLayers weight highs
  let reach ← logCap.div lambda
  let low ← (logReference.sub reach).divideInteger 2
  let high ← (logReference.add reach).divideInteger 2
  let bands ← buildBands layers true (nestedCuts layers)
  return ⟨layers, nestedCuts layers, bands, lambda, logReference, logCap, low, high,
    layers.foldl (fun m L => m.add (L.weight.scale 2)) (whole 2)⟩

/-- The real layer of an integer upper bound. -/
noncomputable def realLayer (w : ℝ) (hw : 0 ≤ w) (high : ℕ) (h : nad < high) : Layer where
  w := w
  l := nad / high
  u := high / nad
  w_nonneg := hw
  l_pos := by
    have h1 : (0 : ℝ) < (nad : ℕ) := by unfold nad; positivity
    have h2 : (0 : ℝ) < high := h1.trans (by exact_mod_cast h)
    positivity
  l_lt := by
    have h1 : (0 : ℝ) < (nad : ℕ) := by unfold nad; positivity
    have h2 : ((nad : ℕ) : ℝ) < high := by exact_mod_cast h
    rw [div_lt_div_iff₀ (h1.trans h2) h1]
    nlinarith

theorem storedLayer_has {weight : Interval} {w : ℝ} (hw : 0 ≤ w) (hwt : weight.Has w) {high : ℕ}
    (hh : nad < high) {I : LayerI} (h : storedLayer weight high = some I) :
    I.Has (realLayer w hw high hh) := by
  unfold storedLayer at h
  peel h with upper h1
  peel h with lower h2
  peel h with logLower h3
  peel h with logUpper h4
  cases h
  have e1 := ratio_has h1
  have e2 := div_has unit_has e1 h2
  rw [one_div_div] at e2
  exact ⟨hwt, e2, e1, (ln_has e2 h3).2, (ln_has e1 h4).2⟩

noncomputable def realLayers (w : ℝ) (hw : 0 ≤ w) : (highs : List ℕ) → (∀ h ∈ highs, nad < h) → List Layer
  | [], _ => []
  | high :: rest, h => realLayer w hw high (h high List.mem_cons_self) ::
      realLayers w hw rest fun x hx => h x (List.mem_cons_of_mem _ hx)

theorem storedLayers_has {weight : Interval} {w : ℝ} (hw : 0 ≤ w) (hwt : weight.Has w) :
    ∀ {highs : List ℕ} (hh : ∀ h ∈ highs, nad < h) {Is : List LayerI},
      storedLayers weight highs = some Is → List.Forall₂ LayerI.Has Is (realLayers w hw highs hh)
  | [], _, Is, h => by
    simp only [storedLayers, Option.some.injEq] at h
    subst h; exact List.Forall₂.nil
  | high :: rest, hh, Is, h => by
    unfold storedLayers at h
    peel h with L hL
    peel h with tail ht
    cases h
    exact List.Forall₂.cons (storedLayer_has hw hwt _ hL) (storedLayers_has hw hwt _ ht)

theorem maxH_has {Is : List LayerI} {Ls : List Layer} (h : List.Forall₂ LayerI.Has Is Ls) :
    ∀ {m : Interval} {x : ℝ}, m.Has x →
      (Is.foldl (fun m L => m.add (L.weight.scale 2)) m).Has (x + 2 * (Ls.map fun L => L.w).sum) := by
  induction h with
  | nil => intro m x hm; simpa using hm
  | cons h1 _ ih =>
    intro m x hm
    have := ih (add_has hm (scale_has h1.weight 2))
    simp only [List.foldl_cons, List.map_cons, List.sum_cons]
    convert this using 1
    push_cast; ring

/-- The condition on the stored cuts. `configure_separated` proves it for every admitted shape. -/
structure Separated (S : Stored) : Prop where
  sorted : S.cuts.Pairwise fun p q => p.1.hi + 2 ≤ q.1.lo
  ordered : ∀ p ∈ S.cuts, p.1.lo ≤ p.1.hi
  within : ∀ p ∈ S.cuts, -(32 * one) ≤ p.1.lo ∧ p.1.hi ≤ 32 * one

theorem nested_positions {Is : List LayerI} {Ls : List Layer} (h : List.Forall₂ LayerI.Has Is Ls)
    (hne : Is ≠ []) (hlen : Is.length ≤ 2) : ∃ xs, Positions true (nestedCuts Is) (-32 :: xs) ∧
      ∀ L ∈ Ls, Real.log L.l ∈ xs ∧ Real.log L.u ∈ xs := by
  have m32 : (whole (-32)).Has (-32 : ℝ) := by exact_mod_cast whole_has (-32)
  have p32 : (whole 32).Has (32 : ℝ) := by exact_mod_cast whole_has 32
  have pos : ∀ L : Layer, 0 < L.l ∧ 0 < L.u := fun L => ⟨L.l_pos, L.l_pos.trans L.l_lt⟩
  have el : ∀ {I : LayerI} {L : Layer}, I.Has L → I.lower.Has (Real.exp (Real.log L.l)) := fun hI => by
    rw [Real.exp_log (pos _).1]; exact hI.lower
  have eu : ∀ {I : LayerI} {L : Layer}, I.Has L → I.upper.Has (Real.exp (Real.log L.u)) := fun hI => by
    rw [Real.exp_log (pos _).2]; exact hI.upper
  cases h with
  | nil => exact absurd rfl hne
  | @cons I L Is Ls h1 hrest =>
    cases hrest with
    | nil =>
      refine ⟨[Real.log L.l, Real.log L.u, 32], ?_, ?_⟩
      · exact .cons m32 (by simp) (.cons h1.logLower (fun _ => el h1) (.cons h1.logUpper (fun _ => eu h1) (.last p32)))
      · intro L' hL'
        rw [List.mem_singleton.1 hL']; simp
    | @cons I' L' Is Ls h2 hrest =>
      cases hrest with
      | nil =>
        refine ⟨[Real.log L'.l, Real.log L.l, Real.log L.u, Real.log L'.u, 32], ?_, ?_⟩
        · exact .cons m32 (by simp) (.cons h2.logLower (fun _ => el h2) (.cons h1.logLower (fun _ => el h1)
            (.cons h1.logUpper (fun _ => eu h1) (.cons h2.logUpper (fun _ => eu h2) (.last p32)))))
        · intro M hM
          rcases List.mem_cons.1 hM with rfl | hM
          · simp
          · rw [List.mem_singleton.1 hM]; simp
      | cons _ _ => simp at hlen

/-- The real curve of a market: a unit full-range layer and equal concentrated layers holding
`concentrated / tail`, with the price rule's λ, reference and cap. -/
noncomputable def market (tail concentrated : ℕ) (highs : List ℕ) (hh : ∀ h ∈ highs, nad < h)
    (reference centre lambdaBps cap : ℕ) (h1 : 0 < lambdaBps) (h2 : lambdaBps < 10000) (h3 : nad < cap) :
    Config where
  Ls := realLayers ((concentrated : ℝ) / tail / (max highs.length 1 : ℕ)) (by positivity) highs hh
  lam := lambdaBps / 10000
  r := Real.log (reference / centre)
  c := Real.log (cap / nad)
  lam_pos := by
    have : (0 : ℝ) < lambdaBps := by exact_mod_cast h1
    positivity
  lam_lt := by
    have : (lambdaBps : ℝ) < 10000 := by exact_mod_cast h2
    rw [div_lt_one (by norm_num)]; exact this
  c_pos := by
    have h4 : (0 : ℝ) < (nad : ℕ) := by unfold nad; positivity
    have h5 : ((nad : ℕ) : ℝ) < cap := by exact_mod_cast h3
    exact Real.log_pos ((one_lt_div h4).2 h5)

/-- **The setup step is sound.** The stored curve encloses the market's real curve. -/
theorem configure_encloses {tail concentrated : ℕ} {highs : List ℕ} {reference centre lambdaBps cap : ℕ}
    (hh : ∀ h ∈ highs, nad < h) (hlen : highs.length ≤ 2) (h1 : 0 < lambdaBps) (h2 : lambdaBps < 10000)
    (h3 : nad < cap) {S : Stored}
    (h : configure tail concentrated highs reference centre lambdaBps cap = some S) (hsep : Separated S) :
    S.Encloses (market tail concentrated highs hh reference centre lambdaBps cap h1 h2 h3) := by
  unfold configure at h
  peel h with lambda hlam
  peel h with rr hrr
  peel h with logReference hlr
  peel h with cc hcc
  peel h with logCap hlc
  peel h with share hshare
  peel h with weight hweight
  peel h with layers hlayers
  peel h with reach hreach
  peel h with low hlow
  peel h with high hhigh
  peel h with bands hbands
  cases h
  have hl := ratio_has hlam
  have hr := (ln_has (ratio_has hrr) hlr).2
  have hc := (ln_has (ratio_has hcc) hlc).2
  have hw := (divideInteger_has (ratio_has hshare) hweight).2
  have hreach' := div_has hc hl hreach
  have hL := storedLayers_has (w := (concentrated : ℝ) / tail / (max highs.length 1 : ℕ)) (by positivity)
    (by convert hw using 2; push_cast; rfl) hh hlayers
  have hlen' : ∀ {hs : List ℕ} {Is : List LayerI}, storedLayers weight hs = some Is → Is.length = hs.length := by
    intro hs
    induction hs with
    | nil => intro Is h; simp only [storedLayers, Option.some.injEq] at h; subst h; rfl
    | cons a hs ih =>
      intro Is h
      unfold storedLayers at h
      peel h with L hL
      peel h with tl ht
      cases h
      simp [ih ht]
  have two : ((2 : ℤ) : ℝ) = 2 := by norm_num
  refine ⟨hL, ?_, hr, hc, ?_, ?_, ?_, fun _ => hbands, fun hne => nested_positions hL hne (hlen' hlayers ▸ hlen),
    hsep.sorted, hsep.ordered, hsep.within, ?_, ?_, ?_⟩
  · simpa [market] using hl
  · have := (divideInteger_has (sub_has hr hreach') hlow).2
    rw [two] at this; simpa [market] using this
  · have := (divideInteger_has (add_has hr hreach') hhigh).2
    rw [two] at this; simpa [market] using this
  · have := maxH_has hL (whole_has 2)
    simpa [market, Config.weights] using this
  · intro I hI
    have hne : layers.isEmpty = false := by cases layers with
      | nil => cases hI
      | cons _ _ => rfl
    simp only [nestedCuts, hne, Bool.false_eq_true, ite_false, List.map_append, List.map_cons, List.map_map,
      List.cons_append, List.mem_cons, List.mem_append, List.mem_map, List.mem_reverse, Function.comp]
    exact ⟨Or.inr (Or.inl (Or.inl ⟨I, hI, rfl⟩)), Or.inr (Or.inl (Or.inr ⟨I, hI, rfl⟩))⟩
  · intro p hp
    dsimp only at hp
    unfold nestedCuts at hp
    split at hp
    · cases hp
    · simp only [List.cons_append, List.mem_cons, List.mem_append, List.mem_map, List.mem_reverse,
        List.not_mem_nil, or_false] at hp
      rcases hp with rfl | (⟨I, hI, rfl⟩ | ⟨I, hI, rfl⟩) | rfl
      · exact Or.inr (Or.inl rfl)
      · left; unfold breaks; exact List.mem_append_left _ (List.mem_flatMap.2 ⟨I, hI, by simp⟩)
      · left; unfold breaks; exact List.mem_append_left _ (List.mem_flatMap.2 ⟨I, hI, by simp⟩)
      · exact Or.inr (Or.inr rfl)
  · intro h0
    dsimp only at h0 ⊢
    rw [h0]; rfl

end Stored

end Oracle

end Dusk
