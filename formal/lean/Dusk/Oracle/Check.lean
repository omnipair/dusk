import Dusk.Oracle.Solver

/-!
# The conditions as checks

The certificate theorem has side conditions: the cuts are apart, no band was dropped, every cell
picked its region from a conclusive test, and the price is within `e^64` of the center. This file
turns each one into a test on integers and proves that passing it is enough. The comparison with
the shipped code runs these tests on every recorded call.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval

variable {S : Stored} {C : Config}

namespace Stored

instance (S : Stored) : Decidable S.Separated :=
  decidable_of_iff ((S.cuts.Pairwise fun p q => p.1.hi + 2 ≤ q.1.lo) ∧
      (∀ p ∈ S.cuts, p.1.lo ≤ p.1.hi) ∧ ∀ p ∈ S.cuts, -(32 * one) ≤ p.1.lo ∧ p.1.hi ≤ 32 * one)
    ⟨fun h => ⟨h.1, h.2.1, h.2.2⟩, fun h => ⟨h.sorted, h.ordered, h.within⟩⟩

/-! ## The price branch -/

variable (S) in
/-- The clamp test at `t` is conclusive: the correction is clearly outside or clearly inside. -/
def settledCheck (t : ℤ) : Bool :=
  match S.correction t with
  | none => true
  | some e => decide (S.logCap.hi < e.lo) || decide (e.hi < -S.logCap.hi) ||
      (decide (e.hi ≤ S.logCap.lo) && decide (-S.logCap.lo ≤ e.lo))

theorem settled_of_check (hS : S.Encloses C) {t : ℤ} (h : S.settledCheck t = true) : S.Settled C t := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  intro e he h1 h2
  unfold settledCheck at h
  rw [he] at h
  simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at h
  rcases h with (h | h) | ⟨h3, h4⟩
  · exact absurd h h1
  · exact absurd h h2
  · have hc := correction_has hS he
    have hcap := hS.cap
    have h3 : (e.hi : ℝ) ≤ S.logCap.lo := by exact_mod_cast h3
    have h4 : -(S.logCap.lo : ℝ) ≤ e.lo := by exact_mod_cast h4
    constructor
    · exact le_of_mul_le_mul_right (hc.2.trans (h3.trans hcap.1)) hp
    · refine le_of_mul_le_mul_right (a := 2 ^ 56) ?_ hp
      linarith [hc.1, hcap.1]

variable (S) in
/-- Both conditions on a cell whose region was selected. -/
def cellCheck (x : ℤ × ℤ) : Bool := decide (x.1 + 2 ≤ x.2) && S.settledCheck (mid x.1 x.2)

theorem classified_of_check (hS : S.Encloses C) {x : ℤ × ℤ} (h : S.cellCheck x = true) :
    S.Classified C x.1 x.2 := by
  simp only [cellCheck, Bool.and_eq_true, decide_eq_true_eq] at h
  exact ⟨h.1, settled_of_check hS h.2⟩

/-! ## The price range -/

/-- The pool's price is within `2^92` of the center, on either side. -/
def rangeCheck (c : ℕ) (z : Reserves) : Bool :=
  decide (z.1 * c ≤ z.2 * priceScale * 2 ^ 92) && decide (z.2 * priceScale ≤ z.1 * c * 2 ^ 92)

/-- Layer bounds lie between `e^-32` and `e^32`. -/
theorem layer_range (hS : S.Encloses C) (hne : S.layers ≠ []) :
    ∀ L ∈ C.Ls, Real.exp (-32) ≤ L.l ∧ L.u ≤ Real.exp 32 := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  obtain ⟨xs, hpos, hmem⟩ := hS.positions hne
  have key : ∀ x ∈ xs, -32 ≤ x ∧ x ≤ 32 := by
    intro x hx
    obtain ⟨c, hc, hhas⟩ := positions_mem hpos x (List.mem_cons_of_mem _ hx)
    obtain ⟨h1, h2⟩ := hS.within c hc
    have h1 : (-(32 * one) : ℝ) ≤ (c.1.lo : ℝ) := by exact_mod_cast h1
    have h2 : (c.1.hi : ℝ) ≤ (32 * one : ℝ) := by exact_mod_cast h2
    have e1 : ((one : ℤ) : ℝ) = 2 ^ 56 := by norm_num [one]
    rw [e1] at h1 h2
    constructor
    · refine le_of_mul_le_mul_right (a := 2 ^ 56) ?_ hp
      linarith [hhas.1]
    · refine le_of_mul_le_mul_right (a := 2 ^ 56) ?_ hp
      linarith [hhas.2]
  intro L hL
  obtain ⟨h1, h2⟩ := hmem L hL
  have hl := L.l_pos
  exact ⟨(Real.le_log_iff_exp_le hl).1 (key _ h1).1, (Real.log_le_iff_le_exp (hl.trans L.l_lt)).1 (key _ h2).2⟩

/-- The price ratio at the two ends of the band table. -/
theorem ratio_range (hS : S.Encloses C) (hne : S.layers ≠ []) :
    C.curve.R (-32) ≤ Real.exp (-64) ∧ Real.exp 64 ≤ C.curve.R 32 := by
  have hrange := layer_range hS hne
  have hzero : ∀ f : Layer → ℝ, (∀ L ∈ C.Ls, f L = 0) → (C.Ls.map f).sum = 0 := by
    intro f hf
    refine List.sum_eq_zero fun x hx => ?_
    obtain ⟨L, hL, rfl⟩ := List.mem_map.1 hx
    exact hf L hL
  have hx : ∀ t : ℝ, 0 ≤ (C.Ls.map fun L => L.x t).sum := fun t => sum_nonneg_map fun L => L.x_nonneg t
  have hy : ∀ t : ℝ, 0 ≤ (C.Ls.map fun L => L.y t).sum := fun t => sum_nonneg_map fun L => L.y_nonneg t
  constructor
  · have h0 : (C.Ls.map fun L => L.y (-32)).sum = 0 := hzero _ fun L hL => by
      have h1 := (hrange L hL).1
      have : L.at' (-32) = L.l := max_eq_left ((min_le_left _ _).trans h1)
      unfold Layer.y; rw [this]; ring
    change quoteSide C.Ls (-32) / baseSide C.Ls (-32) ≤ _
    unfold quoteSide baseSide
    rw [h0, add_zero, div_le_iff₀ (add_pos_of_pos_of_nonneg (Real.exp_pos _) (hx _)), mul_add, ← Real.exp_add]
    have : (0 : ℝ) ≤ Real.exp (-64) * (C.Ls.map fun L => L.x (-32)).sum := mul_nonneg (Real.exp_pos _).le (hx _)
    norm_num at this ⊢
    exact this
  · have h0 : (C.Ls.map fun L => L.x 32).sum = 0 := hzero _ fun L hL => by
      have h1 := (hrange L hL).2
      have : L.at' 32 = L.u := by unfold Layer.at'; rw [min_eq_right h1, max_eq_right L.l_lt.le]
      unfold Layer.x; rw [this]; ring
    change _ ≤ quoteSide C.Ls 32 / baseSide C.Ls 32
    unfold quoteSide baseSide
    rw [h0, add_zero, le_div_iff₀ (Real.exp_pos _), ← Real.exp_add]
    have := hy 32
    norm_num at this ⊢
    exact this

theorem two_pow_le_exp : (2 : ℝ) ^ 92 ≤ Real.exp 64 := by
  have h := Real.log_two_lt_d9
  rw [← Real.exp_log (show (0 : ℝ) < 2 ^ 92 by positivity)]
  refine Real.exp_le_exp.2 ?_
  rw [Real.log_pow]; push_cast; linarith

theorem inRange_of_check (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {z : Reserves} {p : C.curve.Point}
    (hp : IsPoint C c z p) (h : rangeCheck c z = true) : S.InRange p.t := by
  intro hne
  simp only [rangeCheck, Bool.and_eq_true, decide_eq_true_eq] at h
  obtain ⟨h1, h2⟩ := h
  obtain ⟨r1, r2⟩ := ratio_range hS hne
  have hR := ratio_eq hc hp
  have hx : (0 : ℝ) < z.1 := by rw [← hp.x]; exact p.x_pos
  have hc' : (0 : ℝ) < c := by exact_mod_cast hc
  have hs : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
  have hxc : (0 : ℝ) < z.1 * c := mul_pos hx hc'
  have hR' : C.curve.R p.t * (z.1 * c) = z.2 * (priceScale : ℕ) := by rw [← hR]; field_simp
  have h1 : (z.1 : ℝ) * c ≤ z.2 * (priceScale : ℕ) * 2 ^ 92 := by exact_mod_cast h1
  have h2 : (z.2 : ℝ) * (priceScale : ℕ) ≤ z.1 * c * 2 ^ 92 := by exact_mod_cast h2
  have e64 : Real.exp (-64) * Real.exp 64 = 1 := by rw [← Real.exp_add]; norm_num
  constructor
  · refine C.curve.R_strictMono.le_iff_le.1 (r1.trans ?_)
    -- `e^-64 ≤ 2^-92 ≤ R`.
    have h3 : 1 ≤ C.curve.R p.t * 2 ^ 92 := by
      refine le_of_mul_le_mul_right (a := (z.1 : ℝ) * c) ?_ hxc
      calc 1 * ((z.1 : ℝ) * c) ≤ C.curve.R p.t * (z.1 * c) * 2 ^ 92 := by rw [hR']; linarith
        _ = _ := by ring
    have h4 : C.curve.R p.t * 2 ^ 92 ≤ C.curve.R p.t * Real.exp 64 :=
      mul_le_mul_of_nonneg_left two_pow_le_exp (C.curve.R_pos _).le
    refine le_of_mul_le_mul_right (a := Real.exp 64) ?_ (Real.exp_pos _)
    rw [e64]; exact h3.trans h4
  · refine C.curve.R_strictMono.le_iff_le.1 (le_trans ?_ r2)
    refine le_trans ?_ two_pow_le_exp
    refine le_of_mul_le_mul_right (a := (z.1 : ℝ) * c) ?_ hxc
    rw [hR']; linarith

/-! ## A checked certificate -/

variable (S) in
/-- `invariant_delta_bounds`, returning only when every condition is met. -/
def certify (c : ℕ) (z w : Reserves) (cache : List Cell) : Option Outcome := do
  let o ← S.deltaBounds c z w cache
  if o.dropped = false ∧ (∀ x ∈ o.seen, S.cellCheck x = true) ∧ 0 < w.1 ∧ 0 < w.2 ∧ rangeCheck c w = true then
    some o
  else none

theorem certified_of_certify (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {z w : Reserves} {cache : List Cell}
    {o : Outcome} (h : S.certify c z w cache = some o) : S.Certified C c z w cache o := by
  unfold certify at h
  peel h with o' ho
  split at h
  swap
  · cases h
  rename_i h1
  cases h
  obtain ⟨h2, h3, h4, h5, h6⟩ := h1
  exact ⟨⟨h4, h5⟩, fun q hq => inRange_of_check hS hc hq h6, ho, h2, fun x hx => classified_of_check hS (h3 x hx)⟩

variable (S) in
/-- The solver's walk over the given candidates, ending in the test that accepts an output. -/
def acceptable (c : ℕ) (required : ℤ) : Reserves → List Reserves → Interval → List Cell → Bool
  | _, [], total, _ => decide (0 ≤ (total.sub (point required)).lo)
  | z, w :: rest, total, cache => match S.certify c z w cache with
    | none => false
    | some o => acceptable c required w rest (total.add o.delta) o.cache

theorem reaches_pos {c : ℕ} {start w : Reserves} {cache0 cache : List Cell} {d : Interval}
    (hs : 0 < start.1 ∧ 0 < start.2) (h : Reaches S C c start cache0 w d cache) : 0 < w.1 ∧ 0 < w.2 := by
  cases h with
  | start => exact hs
  | step _ hcert => exact hcert.positive

theorem acceptable_reaches (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {required : ℤ} {start : Reserves} :
    ∀ {path : List Reserves} {z : Reserves} {total : Interval} {cache : List Cell},
      Reaches S C c start [] z total cache → S.acceptable c required z path total cache = true →
      ∃ total' cache', Reaches S C c start [] (path.getLast?.getD z) total' cache' ∧
        0 ≤ (total'.sub (point required)).lo
  | [], z, total, cache, hr, h => ⟨total, cache, hr, by simpa [acceptable] using h⟩
  | w :: rest, z, total, cache, hr, h => by
    unfold acceptable at h
    split at h
    · cases h
    rename_i o ho
    obtain ⟨t', c', h1, h2⟩ := acceptable_reaches hS hc (hr.step (certified_of_certify hS hc ho)) h
    refine ⟨t', c', ?_, h2⟩
    convert h1 using 1
    cases rest with
    | nil => rfl
    | cons a rest => simp [List.getLast?_cons]

/-- A swap: the candidates tried, ending with the one that settles. -/
abbrev Swap := List Reserves

variable (S) in
/-- Runs swaps one after another and returns the final reserves if every one is accepted. -/
def settle (c : ℕ) : Reserves → List Swap → Option Reserves
  | z, [] => some z
  | z, path :: rest =>
    if rangeCheck c z = true ∧ 0 < z.1 ∧ 0 < z.2 ∧ S.acceptable c 0 z path zero [] = true then
      settle c (path.getLast?.getD z) rest
    else none

theorem settle_chain (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {start : Reserves} :
    ∀ {swaps : List Swap} {z w : Reserves}, Chain C c start z → S.settle c z swaps = some w → Chain C c start w
  | [], z, w, hz, h => by cases h; exact hz
  | path :: rest, z, w, hz, h => by
    unfold settle at h
    split at h
    swap
    · cases h
    rename_i h1
    obtain ⟨h1, h2, h3, h4⟩ := h1
    obtain ⟨total, cache, hr, hacc⟩ := acceptable_reaches hS hc .start h4
    have hpos := reaches_pos ⟨h2, h3⟩ hr
    refine settle_chain hS hc (hz.tail hpos.1 hpos.2 ?_) h
    exact accepted_noLoss hS hc (by simp) (fun p hp => inRange_of_check hS hc hp h1) le_rfl hr hacc

/-- **End to end.** Set up the curve from the integer market parameters and run any swaps, each
with any candidates. If every check passes, no side of the pool shrinks unless the other grew. -/
theorem no_free_output {tail concentrated : ℕ} {highs : List ℕ} {reference center lambdaBps cap : ℕ}
    (hh : ∀ h ∈ highs, nad < h) (hlen : highs.length ≤ 2) (h1 : 0 < lambdaBps) (h2 : lambdaBps < 10000)
    (h3 : nad < cap) (hc : 0 < center) {S : Stored}
    (h : configure tail concentrated highs reference center lambdaBps cap = some S) (hsep : S.Separated)
    {z w : Reserves} (hz1 : 0 < z.1) (hz2 : 0 < z.2) {swaps : List Swap} (hrun : S.settle center z swaps = some w) :
    (w.1 ≤ z.1 → z.2 ≤ w.2) ∧ (w.2 ≤ z.2 → z.1 ≤ w.1) :=
  chain_no_extraction hc hz1 hz2
    (settle_chain (configure_encloses hh hlen h1 h2 h3 h hsep) hc (.refl z) hrun)

end Stored

end Oracle

end Dusk
