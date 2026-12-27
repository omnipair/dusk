import Dusk.Arithmetic.MulDiv
import Dusk.Oracle.Check

/-!
# Marks on the guided curve

What the program reads off a curve that follows an oracle, in units of `1e-18`:

* `priceBounds_has`: `price_bounds_e18` encloses the exact marginal price;
* `spotOf_near`: `spot_price_e18` is within half the width of those bounds, and half a unit, of it;
* `pastPrice_has`, `midway_near`: `historical_mark_nad`, the mark the same reserves had under an older
  report, which only feeds the volatility record;
* `pointAt_level`: `invariant_point_at_price_e18` returns no more of either reserve than the point where
  the exact price is the one asked for and the invariant is the same. A frozen vault's claims are read there.
-/

namespace Dusk

namespace Oracle

open Set Dusk.Interval

variable {S : Stored} {C : Config}

/-! ## An interval at the price scale -/

/-- Both ends, rounded outward. -/
def scaled (p : Interval) : ℕ × ℕ :=
  (p.lo.toNat * priceScale / 2 ^ 56, cdiv (p.hi.toNat * priceScale) (2 ^ 56))

theorem toNat_cast {z : ℤ} (h : 0 ≤ z) : ((z.toNat : ℕ) : ℝ) = z := by
  exact_mod_cast Int.toNat_of_nonneg h

theorem scaled_has {p : Interval} {x : ℝ} (h : p.Has x) (h0 : 0 < p.lo) :
    ((scaled p).1 : ℝ) ≤ x * priceScale ∧ x * priceScale ≤ (scaled p).2 := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have hs : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
  have h1 := toNat_cast h0.le
  have h2 := toNat_cast (h0.le.trans h.ordered)
  unfold scaled
  dsimp only
  generalize priceScale = s at *
  constructor
  · refine (Nat.cast_div_le).trans ?_
    rw [Nat.cast_mul, h1, Nat.cast_pow, Nat.cast_ofNat, div_le_iff₀ hp, mul_right_comm]
    exact mul_le_mul_of_nonneg_right h.1 hs.le
  · have h3 := (cdiv_le_iff (p := p.hi.toNat * s) (d := 2 ^ 56) (by positivity)).1 le_rfl
    have h4 : (p.hi : ℝ) * s ≤ (cdiv (p.hi.toNat * s) (2 ^ 56) : ℕ) * 2 ^ 56 := by
      rw [← h2]; exact_mod_cast h3
    refine le_of_mul_le_mul_right (a := (2 : ℝ) ^ 56) ?_ hp
    rw [mul_right_comm]
    exact (mul_le_mul_of_nonneg_right h.2 hs.le).trans h4

/-- The middle of two bounds, as the program reads it. -/
def spotOf (b : ℕ × ℕ) : ℕ := b.1 + (b.2 - b.1) / 2

/-- The middle is within half the width, and half a unit, of anything between the bounds. -/
theorem spotOf_near {b : ℕ × ℕ} {m : ℝ} (h1 : (b.1 : ℝ) ≤ m) (h2 : m ≤ b.2) :
    (b.1 ≤ spotOf b ∧ spotOf b ≤ b.2) ∧ |(spotOf b : ℝ) - m| ≤ ((b.2 : ℝ) - b.1 + 1) / 2 := by
  obtain ⟨lo, hi⟩ := b
  dsimp only at *
  have h3 : lo ≤ hi := by exact_mod_cast h1.trans h2
  obtain ⟨w, rfl⟩ := Nat.exists_eq_add_of_le h3
  unfold spotOf
  dsimp only
  rw [Nat.add_sub_cancel_left]
  have h4 : w ≤ 2 * (w / 2) + 1 := by omega
  have h5 : 2 * (w / 2) ≤ w := by omega
  refine ⟨by omega, ?_⟩
  generalize w / 2 = k at *
  have h4 : (w : ℝ) ≤ 2 * k + 1 := by exact_mod_cast h4
  have h5 : 2 * (k : ℝ) ≤ w := by exact_mod_cast h5
  push_cast at *
  rw [abs_le]
  constructor <;> linarith

/-- The middle of an interval, scaled and rounded down. -/
def midway (p : Interval) : ℕ := (Stored.center p).toNat * priceScale / 2 ^ 56

theorem midway_near {p : Interval} {x : ℝ} (h : p.Has x) (h0 : 0 ≤ p.lo) :
    |(midway p : ℝ) - x * priceScale| ≤ ((p.hi : ℝ) - p.lo + 1) / 2 * (priceScale / 2 ^ 56) + 1 := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have hs : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
  have h1 := Stored.center_mem h.ordered
  have h2 := toNat_cast (h0.trans h1.1)
  have h3 : p.hi - p.lo ≤ 2 * ((p.hi - p.lo) / 2) + 1 := by omega
  have h4 : 2 * ((p.hi - p.lo) / 2) ≤ p.hi - p.lo := by omega
  have h5 : |((Stored.center p : ℤ) : ℝ) - x * 2 ^ 56| ≤ ((p.hi : ℝ) - p.lo + 1) / 2 := by
    unfold Stored.center
    generalize (p.hi - p.lo) / 2 = k at *
    have h3 : (p.hi : ℝ) - p.lo ≤ 2 * k + 1 := by exact_mod_cast h3
    have h4 : 2 * (k : ℝ) ≤ p.hi - p.lo := by exact_mod_cast h4
    push_cast
    rw [abs_le]
    constructor <;> linarith [h.1, h.2]
  unfold midway
  generalize priceScale = s at *
  generalize Stored.center p = c at *
  have h6 : ((c.toNat * s / 2 ^ 56 : ℕ) : ℝ) ≤ c * s / 2 ^ 56 := by
    refine (Nat.cast_div_le).trans (le_of_eq ?_)
    rw [Nat.cast_mul, h2, Nat.cast_pow, Nat.cast_ofNat]
  have h7 : (c : ℝ) * s / 2 ^ 56 < (c.toNat * s / 2 ^ 56 : ℕ) + 1 := by
    rw [div_lt_iff₀ hp, ← h2]
    have := Nat.lt_div_mul_add (a := c.toNat * s) (b := 2 ^ 56) (by positivity)
    have h8 : ((c.toNat * s : ℕ) : ℝ) < ((c.toNat * s / 2 ^ 56 : ℕ) : ℝ) * 2 ^ 56 + 2 ^ 56 := by exact_mod_cast this
    rw [Nat.cast_mul] at h8
    linarith
  have h9 : (c : ℝ) * s / 2 ^ 56 - x * s = (c - x * 2 ^ 56) * (s / 2 ^ 56) := by field_simp
  have h10 : |(c : ℝ) * s / 2 ^ 56 - x * s| ≤ ((p.hi : ℝ) - p.lo + 1) / 2 * (s / 2 ^ 56) := by
    rw [h9, abs_mul, abs_of_pos (div_pos hs hp)]
    exact mul_le_mul_of_nonneg_right h5 (div_pos hs hp).le
  rw [abs_le] at *
  constructor <;> linarith [h10.1, h10.2]

namespace Stored

/-! ## The pool's own mark -/

variable (S) in
/-- `price_bounds_e18`, with the flag for a dropped band. -/
def priceBounds (c : ℕ) (z : Reserves) : Option ((ℕ × ℕ) × Bool) := do
  let t ← S.coordinate c z
  let p ← S.priceAt c t.1
  if 0 < p.lo then some (scaled p, t.2) else none

/-- **The bounds enclose the marginal price** of the exact curve at the pool's reserves. -/
theorem priceBounds_has (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {z : Reserves} {p : C.curve.Point}
    (hp : IsPoint C c z p) (hr : S.InRange p.t) {b : ℕ × ℕ} (h : S.priceBounds c z = some (b, false)) :
    (b.1 : ℝ) ≤ C.curve.P p.t * c ∧ C.curve.P p.t * c ≤ b.2 := by
  have hs : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
  unfold priceBounds at h
  peel h with t ht
  peel h with q hq
  split at h
  swap
  · cases h
  rename_i h0
  obtain ⟨t, f⟩ := t
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨rfl, rfl⟩ := h
  have := scaled_has (priceAt_has hS (coordinate_has hS hc hp hr ht) hq) h0
  rwa [mul_assoc, div_mul_cancel₀ _ hs.ne'] at this

variable (S) in
/-- `spot_price_e18`. -/
def spotPrice (c : ℕ) (z : Reserves) : Option ℕ := (S.priceBounds c z).map fun b => spotOf b.1

/-! ## The mark under another reference -/

variable (S) in
/-- The price that `historical_mark_nad` reads: these reserves under another reference. -/
def pastPrice (c : ℕ) (z : Reserves) (reference : ℕ) : Option (Interval × Bool) := do
  let q ← ratio reference c
  let log ← q.ln
  let t ← S.coordinate c z
  let n ← ({ S with logReference := log } : Stored).normalizedPrice t.1
  let k ← ratio c priceScale
  let p ← n.mul k
  return (p, t.2)

/-- It is the price rule of the same market with the old report in place of the current one. -/
theorem pastPrice_has (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {z : Reserves} {p : C.curve.Point}
    (hp : IsPoint C c z p) (hr : S.InRange p.t) {reference : ℕ} {i : Interval}
    (h : S.pastPrice c z reference = some (i, false)) :
    i.Has (boundedPrice C.lam (Real.log ((reference : ℝ) / c)) C.c p.t * (c / priceScale)) := by
  unfold pastPrice at h
  peel h with q hq
  peel h with log hlog
  peel h with t ht
  peel h with n hn
  peel h with k hk
  peel h with m hm
  obtain ⟨t, f⟩ := t
  simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨rfl, rfl⟩ := h
  exact mul_has (normalizedPrice_at (S := { S with logReference := log }) hS.lambda (ln_has (ratio_has hq) hlog).2
    hS.cap (coordinate_has hS hc hp hr ht) hn) (ratio_has hk) hm

/-! ## The coordinate of a price -/

variable (S) in
/-- The coordinate at which the price rule gives `e^target`. The flag says that the choice between the
clipped and the unclipped rule was conclusive. -/
def coordinateOf (target : Interval) : Option (Interval × Bool) := do
  let m ← S.logReference.mul S.lambda
  let free ← (target.sub m).div ((unit.sub S.lambda).scale 2)
  let e ← (S.logReference.sub (free.scale 2)).mul S.lambda
  if center S.logCap < center e then do
    let t ← (target.sub S.logCap).divideInteger 2
    return (t, decide (S.logCap.hi ≤ e.lo))
  else if center e < -center S.logCap then do
    let t ← (target.add S.logCap).divideInteger 2
    return (t, decide (e.hi ≤ -S.logCap.hi))
  else return (free, decide (e.hi ≤ S.logCap.lo) && decide (-S.logCap.lo ≤ e.lo))

/-- The root of the price rule, by the branch it is on. -/
theorem priceRule_root {lam r c T : ℝ} (h1 : lam < 1) (hc : 0 < c) :
    let f := (T - r * lam) / ((1 - lam) * 2)
    let e := (r - f * 2) * lam
    (c ≤ e → (T - c) / 2 * 2 + max (-c) (min (lam * (r - 2 * ((T - c) / 2))) c) = T) ∧
      (e ≤ -c → (T + c) / 2 * 2 + max (-c) (min (lam * (r - 2 * ((T + c) / 2))) c) = T) ∧
      (e ≤ c → -c ≤ e → f * 2 + max (-c) (min (lam * (r - 2 * f)) c) = T) := by
  intro f e
  have hm : 0 < 1 - lam := by linarith
  have ef : f * ((1 - lam) * 2) = T - r * lam := div_mul_cancel₀ _ (by positivity)
  -- `(1 - λ) e = λ (r - T)`.
  have ee : (1 - lam) * e = lam * (r - T) := by
    have : (1 - lam) * e = lam * ((1 - lam) * r - f * ((1 - lam) * 2)) := by simp only [e]; ring
    rw [this, ef]; ring
  refine ⟨fun h => ?_, fun h => ?_, fun h2 h3 => ?_⟩
  · have h4 := mul_le_mul_of_nonneg_left h hm.le
    rw [ee] at h4
    rw [min_eq_right (by nlinarith), max_eq_right (by linarith)]; ring
  · have h4 := mul_le_mul_of_nonneg_left h hm.le
    rw [ee] at h4
    rw [min_eq_left (by nlinarith), max_eq_left (by nlinarith)]; ring
  · have e1 : lam * (r - 2 * f) = e := by simp only [e]; ring
    rw [e1, min_eq_left h2, max_eq_right h3]
    have : f * 2 + e = T := by
      have h5 : (1 - lam) * (f * 2 + e) = (1 - lam) * T := by rw [mul_add, ee]; linarith
      exact mul_left_cancel₀ hm.ne' h5
    exact this

/-- **The computed coordinate encloses one whose price is exactly the target.** -/
theorem coordinateOf_has (hS : S.Encloses C) {target t : Interval} {T : ℝ} (ht : target.Has T)
    (h : S.coordinateOf target = some (t, true)) : ∃ x, t.Has x ∧ C.curve.P x = Real.exp T := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have key : ∀ x, x * 2 + max (-C.c) (min (C.lam * (C.r - 2 * x)) C.c) = T → C.curve.P x = Real.exp T := by
    intro x hx
    change Real.exp (2 * x + _) = _
    rw [← hx]; congr 1; ring
  obtain ⟨r1, r2, r3⟩ := priceRule_root (r := C.r) (T := T) C.lam_lt C.c_pos
  unfold coordinateOf at h
  peel h with m hm
  peel h with free hfree
  peel h with e he
  have e1 : free.Has ((T - C.r * C.lam) / ((1 - C.lam) * 2)) := by
    have := div_has (sub_has ht (mul_has hS.reference hS.lambda hm)) (scale_has (sub_has unit_has hS.lambda) 2) hfree
    simpa using this
  have e2 : e.Has ((C.r - (T - C.r * C.lam) / ((1 - C.lam) * 2) * 2) * C.lam) := by
    have := mul_has (sub_has hS.reference (scale_has e1 2)) hS.lambda he
    simpa using this
  obtain ⟨c1, c2⟩ := hS.cap
  split at h
  · peel h with v hv
    simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq, decide_eq_true_eq] at h
    obtain ⟨rfl, h1⟩ := h
    have h1 : (S.logCap.hi : ℝ) ≤ e.lo := by exact_mod_cast h1
    have h2 := (divideInteger_has (sub_has ht hS.cap) hv).2
    refine ⟨(T - C.c) / 2, by simpa using h2, key _ (r1 ?_)⟩
    exact le_of_mul_le_mul_right (c2.trans (h1.trans e2.1)) hp
  split at h
  · peel h with v hv
    simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq, decide_eq_true_eq] at h
    obtain ⟨rfl, h1⟩ := h
    have h1 : (e.hi : ℝ) ≤ -S.logCap.hi := by exact_mod_cast h1
    have h2 := (divideInteger_has (add_has ht hS.cap) hv).2
    refine ⟨(T + C.c) / 2, by simpa using h2, key _ (r2 ?_)⟩
    refine le_of_mul_le_mul_right (a := (2 : ℝ) ^ 56) ?_ hp
    linarith [e2.2]
  · simp only [Option.pure_def, Option.some.injEq, Prod.mk.injEq, Bool.and_eq_true, decide_eq_true_eq] at h
    obtain ⟨rfl, h1, h2⟩ := h
    have h1 : (e.hi : ℝ) ≤ S.logCap.lo := by exact_mod_cast h1
    have h2 : -(S.logCap.lo : ℝ) ≤ e.lo := by exact_mod_cast h2
    refine ⟨_, e1, key _ (r3 ?_ ?_)⟩
    · exact le_of_mul_le_mul_right (e2.2.trans (h1.trans c1)) hp
    · refine le_of_mul_le_mul_right (a := (2 : ℝ) ^ 56) ?_ hp
      linarith [e2.1]

/-! ## The point at a price -/

variable (S) in
/-- The interval lies in the table and touches no cut, so one band covers it. -/
def inOneBand (t : Interval) : Bool :=
  S.layers.isEmpty || (decide (-(32 * one) ≤ t.lo) && decide (t.hi ≤ 32 * one) &&
    S.cuts.all fun p => decide (t.hi < p.1.lo) || decide (p.1.hi < t.lo))

/-- What `invariant_point_at_price_e18` computes: the point, the two factors behind it and the record of
the run that the theorem reads. -/
structure Landing where
  point : Reserves
  growth : Interval
  ratio : Interval
  cache : List Cell
  seen : List (ℤ × ℤ)
  sure : Bool

variable (S) in
/-- `invariant_point_at_price_e18`. -/
def pointAt (c : ℕ) (z : Reserves) (price : ℕ) (cache : List Cell) : Option Landing := do
  let q ← ratio price c
  let target ← q.ln
  let t ← S.coordinateOf target
  let t0 ← S.coordinate c z
  let n0 ← S.primitive t0.1
  let n ← S.primitive t.1
  let i ← S.integral t0.1 t.1 cache
  let growth ← ((n0.sub n).sub i.1).exp
  let v ← S.coefficients (center t.1)
  let u ← t.1.exp
  let r ← cutRatio v u
  let k ← ratio c priceScale
  let r ← r.mul k
  let base := z.1 * growth.lo.toNat / 2 ^ 56
  let quote := base * r.lo.toNat / 2 ^ 56
  if 0 < base ∧ 0 < quote then
    some ⟨(base, quote), growth, r, i.2.1, i.2.2, t.2 && !t0.2 && S.inOneBand t.1⟩
  else none

/-- A layer's stored bounds are cuts, and a coordinate clear of every cut is on one side of each. -/
theorem side_of_clear (hS : S.Encloses C) {t : Interval} {x : ℝ} (hx : t.Has x)
    (h : ∀ p ∈ S.cuts, t.hi < p.1.lo ∨ p.1.hi < t.lo) :
    ∀ L ∈ C.Ls, L.Side ((center t : ℤ) / 2 ^ 56) x := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have hm := center_mem hx.ordered
  have aux : ∀ {Is : List LayerI} {Ls : List Layer}, List.Forall₂ LayerI.Has Is Ls →
      ∀ L ∈ Ls, ∃ I ∈ Is, I.Has L := by
    intro Is Ls hf
    induction hf with
    | nil => intro L hL; cases hL
    | cons h1 _ ih =>
      intro L hL
      rcases List.mem_cons.1 hL with rfl | hL
      · exact ⟨_, List.mem_cons_self, h1⟩
      · obtain ⟨I, hI, h2⟩ := ih L hL
        exact ⟨I, List.mem_cons_of_mem _ hI, h2⟩
  -- Both the coordinate and the midpoint are strictly on the same side of a cut.
  have cut : ∀ {i : Interval} {b : ℝ}, i ∈ S.cuts.map Prod.fst → i.Has b →
      (((center t : ℤ) : ℝ) / 2 ^ 56 < b ∧ x < b) ∨ (b < ((center t : ℤ) : ℝ) / 2 ^ 56 ∧ b < x) := by
    intro i b hi hb
    obtain ⟨p, hpc, rfl⟩ := List.mem_map.1 hi
    rcases h p hpc with h1 | h1
    · refine Or.inl ⟨lt_of_lt_lo hb (lt_of_le_of_lt hm.2 h1), ?_⟩
      have h2 : (t.hi : ℝ) < p.1.lo := by exact_mod_cast h1
      exact lt_of_mul_lt_mul_right (hx.2.trans_lt (h2.trans_le hb.1)) hp.le
    · refine Or.inr ⟨lt_of_hi_lt hb (lt_of_lt_of_le h1 hm.1), ?_⟩
      have h2 : (p.1.hi : ℝ) < t.lo := by exact_mod_cast h1
      exact lt_of_mul_lt_mul_right (hb.2.trans_lt (h2.trans_le hx.1)) hp.le
  intro L hL
  obtain ⟨I, hI, hh⟩ := aux hS.layers L hL
  obtain ⟨m1, m2⟩ := hS.mem I hI
  have hl := L.l_pos
  have hu : 0 < L.u := hl.trans L.l_lt
  generalize ((center t : ℤ) : ℝ) / 2 ^ 56 = m at *
  have c1 := cut m1 hh.logLower
  have c2 := cut m2 hh.logUpper
  rw [Real.lt_log_iff_exp_lt hl, Real.lt_log_iff_exp_lt hl, Real.log_lt_iff_lt_exp hl,
    Real.log_lt_iff_lt_exp hl] at c1
  rw [Real.lt_log_iff_exp_lt hu, Real.lt_log_iff_exp_lt hu, Real.log_lt_iff_lt_exp hu,
    Real.log_lt_iff_lt_exp hu] at c2
  refine ⟨fun h1 => ?_, fun h1 => ?_, fun h1 h2 => ⟨?_, ?_⟩⟩
  · rcases c1 with c | c
    · exact c.2.le
    · exact absurd c.1 (not_lt.2 h1.le)
  · rcases c2 with c | c
    · exact absurd c.1 (not_lt.2 h1.le)
    · exact c.2.le
  · rcases c1 with c | c
    · exact absurd c.1 (not_lt.2 h1)
    · exact c.2.le
  · rcases c2 with c | c
    · exact c.2.le
    · exact absurd c.1 (not_lt.2 h2)

/-- A reserve times the lower end of an enclosed factor, rounded down, is at most the exact product. -/
theorem part_le {g : Interval} {v m : ℝ} {n : ℕ} (h : g.Has v) (hv : 0 ≤ v) (hn : (n : ℝ) ≤ m) :
    ((n * g.lo.toNat / 2 ^ 56 : ℕ) : ℝ) ≤ m * v := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have h1 : ((g.lo.toNat : ℕ) : ℝ) ≤ v * 2 ^ 56 := by
    rcases le_total 0 g.lo with h2 | h2
    · rw [toNat_cast h2]; exact h.1
    · rw [Int.toNat_of_nonpos h2, Nat.cast_zero]; positivity
  refine (Nat.cast_div_le).trans ?_
  rw [Nat.cast_mul, Nat.cast_pow, Nat.cast_ofNat, div_le_iff₀ hp, mul_assoc]
  exact mul_le_mul hn h1 (Nat.cast_nonneg _) ((Nat.cast_nonneg n).trans hn)

/-- The point on the level curve through `p` at coordinate `x`. -/
noncomputable def along (p : C.curve.Point) (x : ℝ) : C.curve.Point :=
  ⟨Guided.levelX C.curve p x, Guided.levelY C.curve p x, x, Guided.levelX_pos p x, rfl⟩

theorem along_gain (p : C.curve.Point) (x : ℝ) : Guided.gain p (along p x) = 0 := by
  unfold Guided.gain Guided.Point.U along Guided.levelX
  dsimp only
  rw [Real.log_mul p.x_pos.ne' (Real.exp_pos _).ne', Real.log_exp]
  ring

/-- **The point at a price.** An exact point on the same level of the invariant has the price asked for,
and neither returned reserve is above it. The two enclosures bound how far below they are. -/
theorem pointAt_level (hS : S.Encloses C) {c : ℕ} (hc : 0 < c) {z : Reserves} {p : C.curve.Point}
    (hp : IsPoint C c z p) (hr : S.InRange p.t) {price : ℕ} (hprice : 0 < price) {cache : List Cell}
    (hcache : ∀ x ∈ cache, CellValid C x) {o : Landing} (h : S.pointAt c z price cache = some o)
    (hsure : o.sure = true) (hcls : ∀ x ∈ o.seen, S.Classified C x.1 x.2) :
    (∃ q : C.curve.Point, Guided.gain p q = 0 ∧ C.curve.P q.t * c = price ∧
      o.growth.Has (q.x / z.1) ∧ o.ratio.Has (q.y * (c / priceScale) / q.x) ∧
      (o.point.1 : ℝ) ≤ q.x ∧ (o.point.2 : ℝ) ≤ q.y * (c / priceScale)) ∧
      ∀ x ∈ o.cache, CellValid C x := by
  have h56 : (0 : ℝ) < 2 ^ 56 := by positivity
  have hs : (0 : ℝ) < (priceScale : ℕ) := by unfold priceScale; positivity
  have hc' : (0 : ℝ) < c := by exact_mod_cast hc
  have hprice' : (0 : ℝ) < price := by exact_mod_cast hprice
  unfold pointAt at h
  peel h with q hq
  peel h with target htarget
  peel h with t ht
  peel h with t0 ht0
  peel h with n0 hn0
  peel h with n hn
  peel h with i hi
  peel h with growth hgrowth
  peel h with v hv
  peel h with u hu
  peel h with r0 hr0
  peel h with k hk
  peel h with r hrr
  dsimp only at h
  split at h
  swap
  · cases h
  cases h
  dsimp only at hsure hcls ⊢
  simp only [Bool.and_eq_true, Bool.not_eq_true'] at hsure
  obtain ⟨⟨s1, s2⟩, s3⟩ := hsure
  obtain ⟨t, ft⟩ := t
  obtain ⟨t0, f0⟩ := t0
  dsimp only at *
  subst s1 s2
  -- The coordinate with the asked price, inside the table and clear of every cut.
  obtain ⟨x, hx, hP⟩ := coordinateOf_has hS (ln_has (ratio_has hq) htarget).2 ht
  rw [Real.exp_log (div_pos hprice' hc')] at hP
  have hclear : (S.layers ≠ [] → -(32 * one) ≤ t.lo ∧ t.hi ≤ 32 * one) ∧
      ∀ p ∈ S.cuts, t.hi < p.1.lo ∨ p.1.hi < t.lo := by
    unfold inOneBand at s3
    simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, List.all_eq_true, List.isEmpty_iff] at s3
    rcases s3 with s3 | s3
    · exact ⟨fun h0 => absurd s3 h0, by rw [hS.bare s3]; simp⟩
    · exact ⟨fun _ => s3.1, s3.2⟩
  have hin : S.InRange x := fun h0 => by
    obtain ⟨h1, h2⟩ := hclear.1 h0
    have h1 : -(32 * 2 ^ 56 : ℝ) ≤ t.lo := by unfold one at h1; exact_mod_cast h1
    have h2 : (t.hi : ℝ) ≤ 32 * 2 ^ 56 := by unfold one at h2; exact_mod_cast h2
    constructor
    · refine le_of_mul_le_mul_right (a := (2 : ℝ) ^ 56) ?_ h56; linarith [hx.1]
    · refine le_of_mul_le_mul_right (a := (2 : ℝ) ^ 56) ?_ h56; linarith [hx.2]
  have hst := coordinate_has hS hc hp hr ht0
  obtain ⟨hint, hcache'⟩ := integral_has hS hst hx (coordinate_inside hS ht0) hclear.1 hcache hi hcls
  refine ⟨⟨along p x, along_gain p x, ?_, ?_⟩, hcache'⟩
  · change C.curve.P x * c = price
    rw [hP, div_mul_cancel₀ _ hc'.ne']
  -- The two factors.
  have hz : (0 : ℝ) < z.1 := by rw [← hp.x]; exact p.x_pos
  have hg : growth.Has ((along p x).x / z.1) := by
    have h1 := exp_has (sub_has (sub_has (primitive_has hS hst hr hn0) (primitive_has hS hx hin hn)) hint) hgrowth
    convert h1 using 1
    change p.x * Real.exp (C.curve.Φ p.t - C.curve.Φ x) / z.1 = _
    rw [hp.x, mul_div_assoc, mul_div_cancel₀ _ hz.ne']
    congr 1
    unfold Guided.Φ
    ring
  have hqx : 0 < (along p x).x := (along p x).x_pos
  have hratio : r.Has ((along p x).y * (c / priceScale) / (along p x).x) := by
    have hm := center_mem hx.ordered
    have hap : ∀ p ∈ S.cuts, Apart p.1 (center t) := fun p hp => by
      rcases hclear.2 p hp with h1 | h1
      · exact Or.inl (lt_of_le_of_lt hm.2 h1)
      · exact Or.inr (lt_of_lt_of_le h1 hm.1)
    obtain ⟨a1, a2, a3⟩ := coefficients_has hS hap hv
    have h1 := mul_has (cutRatio_has a1 a2 a3 (exp_has hx hu) hr0) (ratio_has hk) hrr
    have hside := side_of_clear hS hx hclear.2
    have e : C.curve.R x = ((C.region (((center t : ℤ) : ℝ) / 2 ^ 56)).A * Real.exp x +
        (C.region (((center t : ℤ) : ℝ) / 2 ^ 56)).D) / ((C.region (((center t : ℤ) : ℝ) / 2 ^ 56)).A / Real.exp x +
        (C.region (((center t : ℤ) : ℝ) / 2 ^ 56)).B) := by
      change quoteSide C.Ls x / baseSide C.Ls x = _
      rw [baseSide_eq (lam := C.lam) (r := C.r) (c := C.c) hside,
        quoteSide_eq (lam := C.lam) (r := C.r) (c := C.c) hside]
      rfl
    rw [← e] at h1
    convert h1 using 1
    rw [(along p x).on]
    change C.curve.R x * (along p x).x * _ / _ = _
    field_simp
  refine ⟨hg, hratio, ?_⟩
  have hb : ((z.1 * growth.lo.toNat / 2 ^ 56 : ℕ) : ℝ) ≤ (along p x).x := by
    refine (part_le hg (div_pos hqx hz).le le_rfl).trans (le_of_eq ?_)
    exact mul_div_cancel₀ _ hz.ne'
  refine ⟨hb, ?_⟩
  have hy : 0 < (along p x).y * (c / priceScale) := mul_pos (along p x).y_pos (div_pos hc' hs)
  refine (part_le hratio (div_pos hy hqx).le hb).trans (le_of_eq ?_)
  exact mul_div_cancel₀ _ hqx.ne'

end Stored

end Oracle

end Dusk
