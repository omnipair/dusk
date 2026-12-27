import Dusk.Curve.Root
import Mathlib.Tactic.FieldSimp
import Mathlib.Data.Rat.Cast.Order
import Mathlib.Algebra.Order.Field.Basic

/-!
# Region equations

`concentrated_total_liquidity_root` and `nested_total_liquidity_root` turn a
reserve point into the coefficients of one quadratic in the curve scale `T`.

In a region with active liquidity `A` and inactive claims `α`, `β`, the curve
is `(x - α) (y - β) = A²`, all three proportional to `T`. Each theorem here says
that the integer coefficients are that equation, up to a positive factor and
with no rounding. Together with `rootFloor_sound`, the solver returns the
largest integer scale whose curve the reserves reach.
-/

namespace Dusk

set_option exponentiation.threshold 600

/-- Share scale, `NAD`. -/
def shareScale : ℕ := 10 ^ 9
/-- `SQRT_PRICE_SCALE`. -/
def sqrtScale : ℕ := 10 ^ 18
/-- `NESTED_SHAPE_SCALE`. -/
def shapeScale : ℕ := 10 ^ 18

/-- The curve of one region at scale `t`: effective base, effective quote and
active liquidity. -/
structure RegionCurve where
  base : ℚ → ℚ
  quote : ℚ → ℚ
  active : ℚ → ℚ

/-- The reserve point is on or above the region's curve at scale `t`. -/
def RegionCurve.Reaches (r : RegionCurve) (t : ℚ) : Prop := r.active t ^ 2 ≤ r.base t * r.quote t

/-- A quadratic is a region's equation when it is a positive multiple of
`active² - base · quote` at every scale. -/
def Quadratic.Represents (e : Quadratic) (r : RegionCurve) : Prop :=
  ∃ k : ℚ, 0 < k ∧ ∀ t : ℕ, (e.eval t : ℚ) = k * (r.active t ^ 2 - r.base t * r.quote t)

/-- The solver's result for a region's equation is the largest integer scale
the reserves reach. -/
theorem Quadratic.Represents.floor {e : Quadratic} {r : RegionCurve} (h : e.Represents r)
    {t : ℕ} (ht : e.IsFloorRoot t) (s : ℕ) : r.Reaches s ↔ s ≤ t := by
  obtain ⟨k, hk, heval⟩ := h
  rw [← ht.le_iff s, RegionCurve.Reaches]
  have := heval s
  constructor
  · intro hs
    have : (e.eval s : ℚ) ≤ 0 := by rw [this]; nlinarith
    exact_mod_cast this
  · intro hs
    have h0 : (e.eval s : ℚ) ≤ 0 := by exact_mod_cast hs
    rw [this] at h0
    by_contra hcon
    rw [not_le] at hcon
    have : 0 < k * (r.active s ^ 2 - r.base s * r.quote s) := mul_pos hk (by linarith)
    linarith

/-- For every estimate, the solver returns the largest integer scale whose
curve the reserves reach. -/
theorem Quadratic.Represents.rootFloor {e : Quadratic} {r : RegionCurve} (h : e.Represents r)
    {estimate : ℕ → Option ℕ} {t : ℕ} (hq : 0 < e.q) (hc : 0 < e.c)
    (ht : e.rootFloor estimate = .ok t) (s : ℕ) : r.Reaches s ↔ s ≤ t :=
  h.floor (rootFloor_sound hq hc ht) s

/-! ## One band -/

section SingleBand

variable (x y rho lower upper : ℕ)

/-- Concentrated liquidity at scale `t`. -/
def concentratedAt (t : ℚ) : ℚ := rho * t / shareScale
/-- Tail liquidity at scale `t`. -/
def tailAt (t : ℚ) : ℚ := (shareScale - rho) * t / shareScale

/-- Both layers active: the band's virtual reserves are added to the real ones. -/
def innerCurve : RegionCurve where
  base t := x + concentratedAt rho t * sqrtScale / upper
  quote t := y + concentratedAt rho t * lower / sqrtScale
  active t := t

/-- Below the band all its liquidity is base. Only the rest trades. -/
def lowerTailCurve : RegionCurve where
  base t := x - (concentratedAt rho t * sqrtScale / lower - concentratedAt rho t * sqrtScale / upper)
  quote _ := y
  active t := tailAt rho t

/-- Above the band all its liquidity is quote. -/
def upperTailCurve : RegionCurve where
  base _ := x
  quote t := y - (concentratedAt rho t * upper / sqrtScale - concentratedAt rho t * lower / sqrtScale)
  active t := tailAt rho t

/-- The `Inner` arm of `concentrated_total_liquidity_root`. -/
def innerCoefficients : Option Quadratic := do
  let a ← mulO upper (shareScale * shareScale)
  let square ← mulO rho rho
  let square ← mulO square lower
  let a ← subO a square
  let a ← mulO a (sqrtScale / shareScale)
  let xl ← mulO x lower
  let xlu ← mulO xl upper
  let ys ← mulO y (sqrtScale * sqrtScale)
  let linearShape ← addO xlu ys
  let b ← mulO rho linearShape
  let xy ← mulO x y
  let xyu ← mulO xy upper
  let c ← mulO xyu (shareScale * sqrtScale)
  return { q := a, linear := b, negativeLinear := true, c := c }

/-- The `LowerTail` arm. -/
def lowerTailCoefficients : Option Quadratic := do
  let tailShare ← subO shareScale rho
  let width ← subO upper lower
  let square ← mulO tailShare tailShare
  let square ← mulO square lower
  let a ← mulO square upper
  let rw' ← mulO rho width
  let rwy ← mulO rw' y
  let b ← mulO rwy (shareScale * sqrtScale)
  let xy ← mulO x y
  let xyn ← mulO xy (shareScale * shareScale)
  let xynl ← mulO xyn lower
  let c ← mulO xynl upper
  return { q := a, linear := b, negativeLinear := false, c := c }

/-- The `UpperTail` arm. -/
def upperTailCoefficients : Option Quadratic := do
  let tailShare ← subO shareScale rho
  let width ← subO upper lower
  let square ← mulO tailShare tailShare
  let a ← mulO square (sqrtScale / shareScale)
  let xr ← mulO x rho
  let b ← mulO xr width
  let xy ← mulO x y
  let c ← mulO xy (shareScale * sqrtScale)
  return { q := a, linear := b, negativeLinear := false, c := c }

variable {x y rho lower upper}

theorem innerCoefficients_represents {e : Quadratic} (hu : 0 < upper)
    (h : innerCoefficients x y rho lower upper = some e) :
    e.Represents (innerCurve x y rho lower upper) := by
  unfold innerCoefficients at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, addO_eq_some, subO_eq_some,
    mulO_eq_some, Option.pure_def, Option.some.injEq] at h
  obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨hle, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _,
    ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := h
  have huq : (0 : ℚ) < upper := by exact_mod_cast hu
  refine ⟨shareScale * upper * sqrtScale, by unfold shareScale sqrtScale; positivity, fun t => ?_⟩
  unfold Quadratic.eval Quadratic.b innerCurve concentratedAt
  dsimp only
  rw [ite_eq_left rfl]
  push_cast [Nat.cast_sub hle]
  unfold shareScale sqrtScale
  norm_num
  field_simp
  ring

theorem lowerTailCoefficients_represents {e : Quadratic} (hl : 0 < lower) (hu : 0 < upper)
    (h : lowerTailCoefficients x y rho lower upper = some e) :
    e.Represents (lowerTailCurve x y rho lower upper) := by
  unfold lowerTailCoefficients at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, subO_eq_some, mulO_eq_some,
    Option.pure_def, Option.some.injEq] at h
  obtain ⟨_, ⟨hr, rfl⟩, _, ⟨hw, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _,
    ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := h
  have hlq : (0 : ℚ) < lower := by exact_mod_cast hl
  have huq : (0 : ℚ) < upper := by exact_mod_cast hu
  refine ⟨shareScale * shareScale * lower * upper, by unfold shareScale; positivity, fun t => ?_⟩
  unfold Quadratic.eval Quadratic.b lowerTailCurve concentratedAt tailAt
  dsimp only
  rw [ite_eq_right (by simp)]
  push_cast [Nat.cast_sub hr, Nat.cast_sub hw]
  unfold shareScale sqrtScale
  norm_num
  field_simp
  ring

theorem upperTailCoefficients_represents {e : Quadratic}
    (h : upperTailCoefficients x y rho lower upper = some e) :
    e.Represents (upperTailCurve x y rho lower upper) := by
  unfold upperTailCoefficients at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, subO_eq_some, mulO_eq_some,
    Option.pure_def, Option.some.injEq] at h
  obtain ⟨_, ⟨hr, rfl⟩, _, ⟨hw, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _,
    ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := h
  refine ⟨shareScale * sqrtScale, by unfold shareScale sqrtScale; positivity, fun t => ?_⟩
  unfold Quadratic.eval Quadratic.b upperTailCurve concentratedAt tailAt
  dsimp only
  rw [ite_eq_right (by simp)]
  push_cast [Nat.cast_sub hr, Nat.cast_sub hw]
  unfold shareScale sqrtScale
  norm_num
  field_simp
  ring

end SingleBand

/-! ## Core and shoulders -/

/-- `ConcentratedSignedReserve`, and `SignedWide` in the solver. -/
structure Signed where
  negative : Bool
  magnitude : ℕ

namespace Signed

def val (s : Signed) : ℤ := if s.negative then -(s.magnitude : ℤ) else s.magnitude

/-- `SignedWide::from_product`. Zero is stored without a sign. -/
def ofProduct (negative : Bool) (a b : ℕ) : Signed :=
  { negative := negative && a * b != 0, magnitude := a * b }

/-- The three-way signed addition of `nested_total_liquidity_root`. -/
def add (l r : Signed) : Option Signed :=
  if l.negative = r.negative then do
    let m ← addO l.magnitude r.magnitude
    return { negative := l.negative && m != 0, magnitude := m }
  else if r.magnitude ≤ l.magnitude then do
    let m ← subO l.magnitude r.magnitude
    return { negative := l.negative && m != 0, magnitude := m }
  else do
    let m ← subO r.magnitude l.magnitude
    return { negative := r.negative && m != 0, magnitude := m }

theorem val_ofProduct (n : Bool) (a b : ℕ) :
    (ofProduct n a b).val = a * (Signed.mk n b).val := by
  unfold ofProduct val
  cases n
  · simp
  · by_cases h : a * b = 0
    · have h' : (a : ℤ) * b = 0 := by exact_mod_cast h
      simp [h, h']
    · simp [h]

theorem val_mk_and (n : Bool) (m : ℕ) :
    val { negative := n && m != 0, magnitude := m } = if n then -(m : ℤ) else m := by
  unfold val
  cases n
  · simp
  · by_cases h : m = 0 <;> simp [h]

theorem val_add {l r s : Signed} (h : add l r = some s) : s.val = l.val + r.val := by
  unfold add at h
  split at h
  · rename_i hs
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, addO_eq_some, Option.pure_def,
      Option.some.injEq] at h
    obtain ⟨_, ⟨-, rfl⟩, rfl⟩ := h
    rw [val_mk_and]; unfold val; rw [← hs]
    cases l.negative <;> push_cast <;> simp
    ring
  · rename_i hs
    split at h
    · rename_i hm
      simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, subO_eq_some, Option.pure_def,
        Option.some.injEq] at h
      obtain ⟨_, ⟨-, rfl⟩, rfl⟩ := h
      rw [val_mk_and]; unfold val
      cases hl : l.negative <;> cases hr : r.negative <;> simp_all <;> ring
    · rename_i hm
      rw [not_le] at hm
      simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, subO_eq_some, Option.pure_def,
        Option.some.injEq] at h
      obtain ⟨_, ⟨-, rfl⟩, rfl⟩ := h
      rw [val_mk_and]; unfold val
      cases hl : l.negative <;> cases hr : r.negative <;> simp_all [Nat.cast_sub hm.le] <;> ring

end Signed

section Nested

/-- A region of the nested curve at scale `t`. `cb` and `cq` are the shape's
constants for the inactive claims, at `shapeScale`. -/
def nestedCurve (x y : ℕ) (cb cq : ℤ) (active : ℕ) : RegionCurve where
  base t := x - cb * t / shapeScale
  quote t := y - cq * t / shapeScale
  active t := active * t / shapeScale

/-- The squared active liquidity less the signed product of the constants. -/
def nestedLeading (cb cq : Signed) (active : ℕ) : Option ℕ :=
  if cb.negative ^^ cq.negative then addO (active * active) (cb.magnitude * cq.magnitude)
  else subO (active * active) (cb.magnitude * cq.magnitude)

/-- The coefficients of `nested_total_liquidity_root`. -/
def nestedCoefficients (x y : ℕ) (cb cq : Signed) (active : ℕ) : Option Quadratic := do
  let q ← nestedLeading cb cq active
  let linear ← Signed.add (Signed.ofProduct cq.negative x cq.magnitude)
    (Signed.ofProduct cb.negative y cb.magnitude)
  let scaledLinear ← mulO linear.magnitude shapeScale
  let c ← mulO (x * y) (shapeScale * shapeScale)
  return { q := q, linear := scaledLinear, negativeLinear := linear.negative, c := c }

theorem nestedCoefficients_represents {x y : ℕ} {cb cq : Signed} {active : ℕ} {e : Quadratic}
    (h : nestedCoefficients x y cb cq active = some e) :
    e.Represents (nestedCurve x y cb.val cq.val active) := by
  unfold nestedCoefficients at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, mulO_eq_some, Option.pure_def,
    Option.some.injEq] at h
  obtain ⟨q, hq, linear, hlin, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := h
  have hqv : (q : ℤ) = active * active - cb.val * cq.val := by
    unfold nestedLeading at hq
    unfold Signed.val
    cases hb : cb.negative <;> cases hc : cq.negative <;>
      simp only [hb, hc, Bool.xor_self, Bool.xor_false, Bool.xor_true, Bool.not_false,
        Bool.false_eq_true, ite_true, ite_false, addO_eq_some, subO_eq_some] at hq ⊢ <;>
      obtain ⟨h1, rfl⟩ := hq <;> push_cast [Nat.cast_sub h1] <;> ring
  have hlv : linear.val = x * cq.val + y * cb.val := by
    rw [Signed.val_add hlin, Signed.val_ofProduct, Signed.val_ofProduct]
  refine ⟨shapeScale * shapeScale, by unfold shapeScale; positivity, fun t => ?_⟩
  have hb : ∀ c, Quadratic.b ⟨q, linear.magnitude * shapeScale, linear.negative, c⟩ =
      linear.val * shapeScale := by
    intro c
    unfold Quadratic.b Signed.val
    cases linear.negative <;> simp
  have hqq : (q : ℚ) = active * active - cb.val * cq.val := by exact_mod_cast hqv
  have hlq : (linear.val : ℚ) = x * cq.val + y * cb.val := by exact_mod_cast hlv
  unfold Quadratic.eval nestedCurve
  rw [hb]
  dsimp only
  push_cast
  rw [hqq, hlq]
  unfold shapeScale
  norm_num
  field_simp
  ring

end Nested

end Dusk
