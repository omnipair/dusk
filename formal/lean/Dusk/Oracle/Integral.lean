import Dusk.Oracle.Stored

/-!
# The integration loop

`integral_cached` cuts the range at the breaks, encloses each cell by a cached Taylor model, a
closed form or a new Taylor model, halves the cells whose enclosure is too wide, and bounds the
cells that lie inside a break's own interval by the largest possible rate. The main theorem says
that the interval it returns contains the integral between the real endpoints.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval MeasureTheory

/-- The integral between two stored coordinates. -/
noncomputable def Config.area (C : Config) (l r : ℤ) : ℝ :=
  ∫ t in ((l : ℝ) / 2 ^ 56)..((r : ℝ) / 2 ^ 56), C.h t

/-- `left + (right - left) / 2`. -/
def mid (l r : ℤ) : ℤ := l + (r - l) / 2

/-- `I::ONE / 1e9`. -/
def errorQ56 : ℤ := one / 1000000000

namespace Stored

variable (S : Stored)

/-- `analytic_residual`, with `cpmm_integral` for a curve without layers. -/
def analytic (l r : ℤ) : Option Interval :=
  let width := point (r - l)
  if S.layers.isEmpty then do
    let e ← S.correction (mid l r)
    if S.logCap.hi < e.lo then cpmmClipped S.logCap width
    else if e.hi < -S.logCap.hi then cpmmClipped S.logCap.neg width
    else do
      let m ← S.logReference.mul S.lambda
      let reference ← m.exp
      cpmmOpen S.lambda reference (point l) (point r) width
  else do
    let v ← S.coefficients (mid l r)
    let e ← S.exponent (mid l r)
    if e.1 = unit then do
      let k ← e.2.exp
      let u0 ← (point l).exp
      let u1 ← (point r).exp
      linearForm v.1 v.2.1 v.2.2 k u0 u1 width
    else if e.1 = whole 2 then do
      let k ← e.2.exp
      let u0 ← (point l).exp
      let u1 ← (point r).exp
      squareForm v.1 v.2.1 v.2.2 k u0 u1 width
    else none

/-- `taylor_cell` with the coefficients selected at the midpoint. -/
def taylor (l r : ℤ) (order : ℕ) : Option (Interval × Cell) := do
  let v ← S.coefficients (mid l r)
  let e ← S.exponent (mid l r)
  taylorCell v.1 v.2.1 v.2.2 e.1 e.2 l r order

/-- The polynomial order for a cell width. -/
def order (width : ℤ) : ℕ :=
  if width < one / 100 then 4 else if width < one / 10 then 6 else if width < one then 10 else 12

/-- What the loop does with a cell. `fresh` records a cell whose region was selected now. -/
inductive Verdict where
  | fail
  | split
  | accept (value : Interval) (cache : List Cell) (fresh : List (ℤ × ℤ))

def fits (tolerance : ℤ) (v : Interval) : Bool := v.hi - v.lo ≤ max tolerance 64

def taylorStep (cache : List Cell) (l r tolerance : ℤ) : Verdict :=
  match S.taylor l r (order (r - l)) with
  | some (v, cell) => if fits tolerance v then .accept v (cache ++ [cell]) [(l, r)] else .split
  | none => .split

def freshStep (cache : List Cell) (l r tolerance : ℤ) : Verdict :=
  match S.analytic l r with
  | some v => if fits tolerance v then .accept v cache [(l, r)] else S.taylorStep cache l r tolerance
  | none => S.taylorStep cache l r tolerance

def evaluate (cache : List Cell) (l r tolerance : ℤ) : Verdict :=
  match cache.find? fun c => decide (c.left ≤ l) && decide (r ≤ c.right) with
  | some c => match c.integral l r with
    | none => .fail
    | some v => if fits tolerance v then .accept v cache [] else S.freshStep cache l r tolerance
  | none => S.freshStep cache l r tolerance

def ambiguous (l r : ℤ) : Bool := S.breaks.any fun v => decide (v.lo ≤ l) && decide (r ≤ v.hi)

/-- The work loop. `fuel` is `MAX_CELLS`; `seen` lists the cells whose region was selected. -/
def loop (share : ℤ) : ℕ → List (ℤ × ℤ × ℕ) → Interval → List Cell → List (ℤ × ℤ) →
    Option (Interval × List Cell × List (ℤ × ℤ))
  | _, [], total, cache, seen => some (total, cache, seen)
  | 0, _ :: _, _, _, _ => none
  | fuel + 1, (l, r, depth) :: rest, total, cache, seen =>
    if 24 < depth then none
    else if S.ambiguous l r then
      match (⟨-S.maxH.hi, S.maxH.hi⟩ : Interval).mul (point (r - l)) with
      | none => none
      | some v => loop share fuel rest (total.add v) cache seen
    else match S.evaluate cache l r (share / 2 ^ depth) with
      | .fail => none
      | .accept v cache' fresh => loop share fuel rest (total.add v) cache' (fresh ++ seen)
      | .split =>
        if l < mid l r ∧ mid l r < r then
          loop share fuel ((l, mid l r, depth + 1) :: (mid l r, r, depth + 1) :: rest) total cache seen
        else none

/-! ## Cells -/

/-- No end of a break interval lies strictly inside the cell. -/
def Respects (l r : ℤ) : Prop :=
  (∀ v ∈ S.breaks, (v.lo ≤ l ∨ r ≤ v.lo) ∧ (v.hi ≤ l ∨ r ≤ v.hi)) ∧
    (S.layers ≠ [] → -(32 * one) ≤ l ∧ r ≤ 32 * one)

/-- The two conditions under which the selection at the midpoint is known to be right. They fail
only for a cell one unit wide or within rounding distance of the end of the unclipped range. -/
structure Classified (C : Config) (l r : ℤ) : Prop where
  wide : l + 2 ≤ r
  settled : S.Settled C (mid l r)

/-- A stored cell encloses the integral over any part of it. -/
def CellValid (C : Config) (c : Cell) : Prop :=
  ∀ l r v, c.left ≤ l → l ≤ r → r ≤ c.right → c.integral l r = some v → v.Has (C.area l r)

variable {S} {C : Config}

theorem exists_layer {Is : List LayerI} {Ls : List Layer} (h : List.Forall₂ LayerI.Has Is Ls) :
    ∀ L ∈ Ls, ∃ I ∈ Is, I.Has L := by
  induction h with
  | nil => intro L hL; cases hL
  | cons h1 _ ih =>
    intro L hL
    rcases List.mem_cons.1 hL with rfl | hL
    · exact ⟨_, List.mem_cons_self, h1⟩
    · obtain ⟨I, hI, h2⟩ := ih L hL
      exact ⟨I, List.mem_cons_of_mem _ hI, h2⟩

theorem break_side {v : Interval} {x : ℝ} {l r : ℤ} (hx : v.Has x)
    (h1 : (v.lo ≤ l ∨ r ≤ v.lo) ∧ (v.hi ≤ l ∨ r ≤ v.hi)) (h2 : ¬(v.lo ≤ l ∧ r ≤ v.hi)) :
    x ≤ (l : ℝ) / 2 ^ 56 ∨ (r : ℝ) / 2 ^ 56 ≤ x := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have ho := hx.ordered
  rcases h1.1 with h3 | h3
  · rcases h1.2 with h4 | h4
    · left; rw [le_div_iff₀ hp]; exact hx.2.trans (by exact_mod_cast h4)
    · exact absurd ⟨h3, h4⟩ h2
  · right; rw [div_le_iff₀ hp]; exact le_trans (by exact_mod_cast h3) hx.1

theorem not_ambiguous {l r : ℤ} (h : ¬S.ambiguous l r = true) : ∀ v ∈ S.breaks, ¬(v.lo ≤ l ∧ r ≤ v.hi) := by
  intro v hv h2
  exact h (List.any_eq_true.2 ⟨v, hv, by simp [h2.1, h2.2]⟩)

/-- A cell that is not ambiguous lies between breaks. -/
theorem clean (hS : S.Encloses C) {l r : ℤ} (hr : S.Respects l r) (ha : ¬S.ambiguous l r = true) :
    Clean C.Ls C.lam C.r C.c (l / 2 ^ 56) (r / 2 ^ 56) := by
  have ha := not_ambiguous ha
  have side : ∀ {v x}, v ∈ S.breaks → v.Has x → x ≤ (l : ℝ) / 2 ^ 56 ∨ (r : ℝ) / 2 ^ 56 ≤ x :=
    fun hv hx => break_side hx (hr.1 _ hv) (ha _ hv)
  constructor
  · intro L hL
    obtain ⟨I, hI, hIL⟩ := exists_layer hS.layers L hL
    have m1 : I.logLower ∈ S.breaks := by
      unfold breaks; exact List.mem_append_left _ (List.mem_flatMap.2 ⟨I, hI, by simp⟩)
    have m2 : I.logUpper ∈ S.breaks := by
      unfold breaks; exact List.mem_append_left _ (List.mem_flatMap.2 ⟨I, hI, by simp⟩)
    exact ⟨side m1 hIL.logLower, side m2 hIL.logUpper⟩
  · have hlam := C.lam_pos
    have m1 : S.low ∈ S.breaks := by unfold breaks; simp
    have m2 : S.high ∈ S.breaks := by unfold breaks; simp
    have e : C.lam * (C.c / C.lam) = C.c := by field_simp
    constructor
    · rcases side m1 hS.low with h | h
      · left; nlinarith
      · right; nlinarith
    · rcases side m2 hS.high with h | h
      · left; nlinarith
      · right; nlinarith

theorem mid_inside {l r : ℤ} (h : l + 2 ≤ r) : l < mid l r ∧ mid l r < r := by unfold mid; omega

theorem mid_mem {l r : ℤ} (h : l + 2 ≤ r) :
    ((mid l r : ℤ) : ℝ) / 2 ^ 56 ∈ Ioo ((l : ℝ) / 2 ^ 56) ((r : ℝ) / 2 ^ 56) := by
  obtain ⟨h1, h2⟩ := mid_inside h
  have h1 : (l : ℝ) < mid l r := by exact_mod_cast h1
  have h2 : (mid l r : ℝ) < r := by exact_mod_cast h2
  exact ⟨by gcongr, by gcongr⟩

theorem mid_apart (hS : S.Encloses C) {l r : ℤ} (h : l + 2 ≤ r) (hr : S.Respects l r)
    (ha : ¬S.ambiguous l r = true) : ∀ p ∈ S.cuts, Apart p.1 (mid l r) := by
  intro p hp
  obtain ⟨h1, h2⟩ := mid_inside h
  have hne : S.layers ≠ [] := fun h0 => by rw [hS.bare h0] at hp; cases hp
  have h5 := hr.2 hne
  unfold Apart
  rcases hS.source p hp with hb | hb | hb
  · have h3 := hr.1 p.1 hb
    have h4 := not_ambiguous ha p.1 hb
    omega
  · rw [hb]; simp only [whole, point]; omega
  · rw [hb]; simp only [whole, point]; omega

/-- Everything the evaluation of a cell needs. -/
structure Ready (S : Stored) (C : Config) (l r : ℤ) : Prop where
  lt : l < r
  respects : S.Respects l r
  clear : ¬S.ambiguous l r = true
  classified : S.Classified C l r

theorem Ready.region (hS : S.Encloses C) {l r : ℤ} (h : Ready S C l r) :
    (∀ t ∈ Icc ((l : ℝ) / 2 ^ 56) ((r : ℝ) / 2 ^ 56), 0 < (C.region (mid l r / 2 ^ 56)).den t) ∧
      ∀ l' r' : ℤ, l ≤ l' → l' ≤ r' → r' ≤ r →
        C.area l' r' = ∫ t in ((l' : ℝ) / 2 ^ 56)..((r' : ℝ) / 2 ^ 56), (C.region (mid l r / 2 ^ 56)).rate t := by
  obtain ⟨h1, h2⟩ := (clean hS h.respects h.clear).integral C.c_pos.le C.lam_pos (mid_mem h.classified.wide)
  refine ⟨h1, fun l' r' a1 a2 a3 => h2 _ _ ?_ ?_ ?_⟩
  · have : (l : ℝ) ≤ l' := by exact_mod_cast a1
    gcongr
  · have : (l' : ℝ) ≤ r' := by exact_mod_cast a2
    gcongr
  · have : (r' : ℝ) ≤ r := by exact_mod_cast a3
    gcongr

theorem width_has (l r : ℤ) : (point (r - l)).Has (((r : ℝ) - l) / 2 ^ 56) := by
  have := point_has (r - l); push_cast at this; exact this

/-- **A closed form encloses the cell's integral.** -/
theorem analytic_has (hS : S.Encloses C) {l r : ℤ} (h : Ready S C l r) {v : Interval}
    (hv : S.analytic l r = some v) : v.Has (C.area l r) := by
  obtain ⟨hpos, hint⟩ := h.region hS
  rw [hint l r le_rfl h.lt.le le_rfl]
  have hexp : ∀ {e}, S.exponent (mid l r) = some e → _ := fun he => exponent_has hS h.classified.settled he
  unfold analytic at hv
  dsimp only at hv
  split at hv
  · -- No layers.
    rename_i he
    have hnil : C.Ls = [] := by
      have := hS.layers
      rw [List.isEmpty_iff.1 he] at this
      exact List.forall₂_nil_left_iff.1 this
    have hA : (C.region (mid l r / 2 ^ 56)).A = 1 := by simp [Config.region, regionAt, hnil]
    have hB : (C.region (mid l r / 2 ^ 56)).B = 0 := by simp [Config.region, regionAt, hnil]
    have hD : (C.region (mid l r / 2 ^ 56)).D = 0 := by simp [Config.region, regionAt, hnil]
    peel hv with e hcorr
    unfold exponent at hexp
    rw [hcorr] at hexp
    simp only [Option.bind_eq_bind, Option.bind_some] at hexp
    split at hv
    · rename_i h1
      obtain ⟨h2, h3⟩ := hexp (e := (whole 2, S.logCap)) (by simp [h1])
      have h4 := whole_has 2
      have hσ : (C.region (mid l r / 2 ^ 56)).σ = 2 := by
        have hp : (0 : ℝ) < 2 ^ 56 := by positivity
        have e1 : ((whole 2).lo : ℝ) = 2 * 2 ^ 56 := by norm_num [whole, point, one]
        have e2 : ((whole 2).hi : ℝ) = 2 * 2 ^ 56 := by norm_num [whole, point, one]
        have := h2.1; have := h2.2
        dsimp only at *
        nlinarith
      exact cpmmClipped_has hA hB hD hσ h3 h.lt.le (width_has l r) hv
    split at hv
    · rename_i h1 h1'
      obtain ⟨h2, h3⟩ := hexp (e := (whole 2, S.logCap.neg)) (by simp [h1, h1'])
      have hσ : (C.region (mid l r / 2 ^ 56)).σ = 2 := by
        have hp : (0 : ℝ) < 2 ^ 56 := by positivity
        have e1 : ((whole 2).lo : ℝ) = 2 * 2 ^ 56 := by norm_num [whole, point, one]
        have e2 : ((whole 2).hi : ℝ) = 2 * 2 ^ 56 := by norm_num [whole, point, one]
        have := h2.1; have := h2.2
        dsimp only at *
        nlinarith
      exact cpmmClipped_has hA hB hD hσ h3 h.lt.le (width_has l r) hv
    · rename_i h1 h1'
      peel hv with m hm
      peel hv with reference href
      obtain ⟨-, h3⟩ := hexp (e := ((unit.sub S.lambda).scale 2, m)) (by simp [h1, h1', hm])
      have hσ : (C.region (mid l r / 2 ^ 56)).σ = 2 * (1 - C.lam) := by
        obtain ⟨h4, h5⟩ := h.classified.settled e hcorr h1 h1'
        unfold Config.region regionAt
        simp only [not_lt.2 h4, not_lt.2 h5, ite_false]
      exact cpmmOpen_has hA hB hD hσ hS.lambda (exp_has h3 href) h.lt.le (width_has l r) hv
  · peel hv with v hcoef
    peel hv with e hexpo
    obtain ⟨hA, hB, hD⟩ := coefficients_has hS (mid_apart hS h.classified.wide h.respects h.clear) hcoef
    obtain ⟨hσ, hκ⟩ := hexp hexpo
    split at hv
    · rename_i hs
      rw [hs] at hσ
      peel hv with k hk
      peel hv with u0 hu0
      peel hv with u1 hu1
      exact linearForm_has hA hB hD (exp_has hκ hk) (has_unit hσ) h.lt.le
        (exp_has (point_has l) hu0) (exp_has (point_has r) hu1) (width_has l r) hpos hv
    split at hv
    · rename_i hs
      rw [hs] at hσ
      have hσ : (C.region (mid l r / 2 ^ 56)).σ = 2 := by
        have hp : (0 : ℝ) < 2 ^ 56 := by positivity
        have e1 : ((whole 2).lo : ℝ) = 2 * 2 ^ 56 := by norm_num [whole, point, one]
        have e2 : ((whole 2).hi : ℝ) = 2 * 2 ^ 56 := by norm_num [whole, point, one]
        have := hσ.1; have := hσ.2
        nlinarith
      peel hv with k hk
      peel hv with u0 hu0
      peel hv with u1 hu1
      exact squareForm_has hA hB hD (exp_has hκ hk) hσ h.lt.le
        (exp_has (point_has l) hu0) (exp_has (point_has r) hu1) (width_has l r) hpos hv
    · cases hv

/-- **A Taylor cell encloses the integral over the cell and over any part of it.** -/
theorem taylor_has (hS : S.Encloses C) {l r : ℤ} (h : Ready S C l r) {n : ℕ}
    {v : Interval} {c : Cell} (hv : S.taylor l r n = some (v, c)) :
    v.Has (C.area l r) ∧ CellValid C c := by
  obtain ⟨-, hint⟩ := h.region hS
  unfold taylor at hv
  peel hv with w hcoef
  peel hv with e hexpo
  obtain ⟨hA, hB, hD⟩ := coefficients_has hS (mid_apart hS h.classified.wide h.respects h.clear) hcoef
  obtain ⟨hσ, hκ⟩ := exponent_has hS h.classified.settled hexpo
  obtain ⟨h1, h2, h3, h4⟩ := taylorCell_has hA hB hD hσ hκ h.lt hv
  constructor
  · rw [hint l r le_rfl h.lt.le le_rfl]; exact h4
  · intro l' r' v' a1 a2 a3 hv'
    rw [hint l' r' (h1 ▸ a1) a2 (h2 ▸ a3)]
    exact Cell.integral_has h3 hv'

/-- **Whatever the loop accepts encloses the cell's integral**, and the cache stays valid. -/
theorem evaluate_has (hS : S.Encloses C) {l r tol : ℤ} {cache cache' : List Cell}
    {v : Interval} {fresh : List (ℤ × ℤ)} (hlr : l < r) (hr : S.Respects l r)
    (ha : ¬S.ambiguous l r = true) (hcache : ∀ c ∈ cache, CellValid C c)
    (h : S.evaluate cache l r tol = .accept v cache' fresh)
    (hcls : ∀ p ∈ fresh, S.Classified C p.1 p.2) :
    v.Has (C.area l r) ∧ ∀ c ∈ cache', CellValid C c := by
  have hfresh : S.freshStep cache l r tol = .accept v cache' fresh →
      v.Has (C.area l r) ∧ ∀ c ∈ cache', CellValid C c := by
    intro h
    have htaylor : S.taylorStep cache l r tol = .accept v cache' fresh →
        v.Has (C.area l r) ∧ ∀ c ∈ cache', CellValid C c := by
      intro h
      unfold taylorStep at h
      split at h
      · rename_i w cell hw
        split at h
        · cases h
          have hready : Ready S C l r := ⟨hlr, hr, ha, hcls (l, r) (by simp)⟩
          obtain ⟨h1, h2⟩ := taylor_has hS hready hw
          refine ⟨h1, fun c hcm => ?_⟩
          rcases List.mem_append.1 hcm with hcm | hcm
          · exact hcache c hcm
          · rw [List.mem_singleton.1 hcm]; exact h2
        · cases h
      · cases h
    unfold freshStep at h
    split at h
    · rename_i w hw
      split at h
      · cases h
        have hready : Ready S C l r := ⟨hlr, hr, ha, hcls (l, r) (by simp)⟩
        exact ⟨analytic_has hS hready hw, hcache⟩
      · exact htaylor h
    · exact htaylor h
  unfold evaluate at h
  split at h
  · rename_i c hfind
    split at h
    · cases h
    · rename_i w hw
      split at h
      · cases h
        have hin := List.find?_some hfind
        simp only [Bool.and_eq_true, decide_eq_true_eq] at hin
        exact ⟨hcache c (List.mem_of_find?_eq_some hfind) l r _ hin.1 hlr.le hin.2 hw, hcache⟩
      · exact hfresh h
  · exact hfresh h

/-- Inside a break's own interval the rate is only bounded by `max_h`. -/
theorem ambiguous_has (hS : S.Encloses C) {l r : ℤ} (hlr : l < r) {v : Interval}
    (h : (⟨-S.maxH.hi, S.maxH.hi⟩ : Interval).mul (point (r - l)) = some v) : v.Has (C.area l r) := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have hw : (0 : ℝ) < ((r : ℝ) - l) / 2 ^ 56 := by
    have : (l : ℝ) < r := by exact_mod_cast hlr
    apply div_pos (by linarith) hp
  have hb : |C.area l r| ≤ (1 + C.weights) * (((r : ℝ) - l) / 2 ^ 56) := by
    have := intervalIntegral.norm_integral_le_of_norm_le_const (a := (l : ℝ) / 2 ^ 56) (b := (r : ℝ) / 2 ^ 56)
      (f := C.h) (C := 1 + C.weights) (fun t _ => by rw [Real.norm_eq_abs]; exact C.h_bound t)
    rw [Real.norm_eq_abs, ← sub_div, abs_of_pos hw] at this
    exact this
  have hm := hS.maxH.2
  have hw0 := C.weights_nonneg
  have key : (⟨-S.maxH.hi, S.maxH.hi⟩ : Interval).Has (C.area l r / (((r : ℝ) - l) / 2 ^ 56)) := by
    have h1 : |C.area l r / (((r : ℝ) - l) / 2 ^ 56)| ≤ 1 + C.weights := by
      rw [abs_div, abs_of_pos hw, div_le_iff₀ hw]; exact hb
    obtain ⟨h2, h3⟩ := abs_le.1 h1
    constructor
    · push_cast; nlinarith
    · dsimp only; nlinarith
  have := mul_has key (width_has l r) h
  rwa [div_mul_cancel₀ _ hw.ne'] at this

/-! ## The loop -/

/-- The integral over the cells still to do. -/
noncomputable def pendingArea (C : Config) (cells : List (ℤ × ℤ × ℕ)) : ℝ :=
  (cells.map fun p => C.area p.1 p.2.1).sum

theorem area_split (C : Config) (l m r : ℤ) : C.area l m + C.area m r = C.area l r :=
  intervalIntegral.integral_add_adjacent_intervals (C.h_integrable _ _) (C.h_integrable _ _)

theorem Respects.split {l r : ℤ} (h : S.Respects l r) (h1 : l < mid l r) (h2 : mid l r < r) :
    S.Respects l (mid l r) ∧ S.Respects (mid l r) r := by
  obtain ⟨h3, h4⟩ := h
  refine ⟨⟨fun v hv => ?_, fun h => ?_⟩, ⟨fun v hv => ?_, fun h => ?_⟩⟩
  · have := h3 v hv; omega
  · have := h4 h; omega
  · have := h3 v hv; omega
  · have := h4 h; omega

theorem loop_seen {share : ℤ} : ∀ {fuel : ℕ} {cells : List (ℤ × ℤ × ℕ)} {total res : Interval}
    {cache cache' : List Cell} {seen seen' : List (ℤ × ℤ)},
    S.loop share fuel cells total cache seen = some (res, cache', seen') → ∀ p ∈ seen, p ∈ seen' := by
  intro fuel
  induction fuel with
  | zero =>
    intro cells total res cache cache' seen seen' h
    cases cells with
    | nil => simp only [loop, Option.some.injEq, Prod.mk.injEq] at h; rw [h.2.2]; exact fun p hp => hp
    | cons _ _ => simp [loop] at h
  | succ fuel ih =>
    intro cells total res cache cache' seen seen' h
    cases cells with
    | nil => simp only [loop, Option.some.injEq, Prod.mk.injEq] at h; rw [h.2.2]; exact fun p hp => hp
    | cons cell rest =>
      obtain ⟨l, r, depth⟩ := cell
      unfold loop at h
      split at h
      · cases h
      split at h
      · split at h
        · cases h
        · exact ih h
      split at h
      · cases h
      · exact fun p hp => ih h p (List.mem_append_right _ hp)
      · split at h
        · exact ih h
        · cases h

/-- **The loop encloses the integral over its work list.** -/
theorem loop_has (hS : S.Encloses C) {share : ℤ} :
    ∀ {fuel : ℕ} {cells : List (ℤ × ℤ × ℕ)} {total res : Interval} {cache cache' : List Cell}
      {seen seen' : List (ℤ × ℤ)} {x : ℝ},
      (∀ p ∈ cells, p.1 < p.2.1 ∧ S.Respects p.1 p.2.1) → (∀ c ∈ cache, CellValid C c) → total.Has x →
      S.loop share fuel cells total cache seen = some (res, cache', seen') →
      (∀ p ∈ seen', S.Classified C p.1 p.2) →
      res.Has (x + pendingArea C cells) ∧ ∀ c ∈ cache', CellValid C c := by
  intro fuel
  induction fuel with
  | zero =>
    intro cells total res cache cache' seen seen' x _ hcache hx h _
    cases cells with
    | nil =>
      simp only [loop, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl, -⟩ := h
      exact ⟨by simpa [pendingArea] using hx, hcache⟩
    | cons _ _ => simp [loop] at h
  | succ fuel ih =>
    intro cells total res cache cache' seen seen' x hcells hcache hx h hcls
    cases cells with
    | nil =>
      simp only [loop, Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl, -⟩ := h
      exact ⟨by simpa [pendingArea] using hx, hcache⟩
    | cons cell rest =>
      obtain ⟨l, r, depth⟩ := cell
      obtain ⟨hlr, hresp⟩ := hcells _ List.mem_cons_self
      have hrest := fun p hp => hcells p (List.mem_cons_of_mem _ hp)
      dsimp only at hlr hresp
      have epend : pendingArea C ((l, r, depth) :: rest) = C.area l r + pendingArea C rest := by
        simp [pendingArea]
      unfold loop at h
      split at h
      · cases h
      split at h
      · split at h
        · cases h
        · rename_i v hv
          rw [epend, ← add_assoc]
          exact ih hrest hcache (add_has hx (ambiguous_has hS hlr hv)) h hcls
      rename_i hamb
      split at h
      · cases h
      · rename_i v cache1 fresh hev
        have hfresh : ∀ p ∈ fresh, S.Classified C p.1 p.2 := fun p hp =>
          hcls p (loop_seen h p (List.mem_append_left _ hp))
        obtain ⟨h1, h2⟩ := evaluate_has hS hlr hresp hamb hcache hev hfresh
        rw [epend, ← add_assoc]
        exact ih hrest h2 (add_has hx h1) h hcls
      · split at h
        · rename_i hm
          obtain ⟨r1, r2⟩ := hresp.split hm.1 hm.2
          have := ih (cells := (l, mid l r, depth + 1) :: (mid l r, r, depth + 1) :: rest)
            (by
              intro p hp
              rcases List.mem_cons.1 hp with rfl | hp
              · exact ⟨hm.1, r1⟩
              rcases List.mem_cons.1 hp with rfl | hp
              · exact ⟨hm.2, r2⟩
              · exact hrest p hp) hcache hx h hcls
          rw [epend]
          have e : pendingArea C ((l, mid l r, depth + 1) :: (mid l r, r, depth + 1) :: rest) =
              C.area l r + pendingArea C rest := by
            simp only [pendingArea, List.map_cons, List.sum_cons]
            rw [← area_split C l (mid l r) r]; ring
          rwa [e] at this
        · cases h

end Stored

end Oracle

end Dusk
