import Dusk.Arithmetic.MulDiv
import Mathlib.Basic.Real.Basic
import Mathlib.Data.Int.Cast.Lemmas

/-!
# Q56 intervals

`math/op_gamm/interval.rs`: outward-rounded interval arithmetic. The theorem for
each operation is the same: if the inputs contain two real numbers and the
operation returns, the result contains the real answer.

`none` stands for every rejection. Overflow checks and range checks in the Rust
only turn results into rejections, so the model leaves them out unless a proof
needs them: each theorem then covers at least every result the program returns.
Shifts and casts, which could change a result silently, are modelled as they are.
-/

namespace Dusk

/-- `Interval`. The endpoints are integers at scale `2^56`. -/
@[ext] structure Interval where
  lo : ℤ
  hi : ℤ
  deriving DecidableEq, Repr

namespace Interval

/-- `ONE`. -/
def one : ℤ := 2 ^ 56

/-- The interval contains the real number `x`. -/
def Has (i : Interval) (x : ℝ) : Prop := (i.lo : ℝ) ≤ x * 2 ^ 56 ∧ x * 2 ^ 56 ≤ i.hi

theorem Has.ordered {i : Interval} {x : ℝ} (h : i.Has x) : i.lo ≤ i.hi := by
  exact_mod_cast h.1.trans h.2

def zero : Interval := ⟨0, 0⟩
def unit : Interval := ⟨one, one⟩
def point (v : ℤ) : Interval := ⟨v, v⟩

theorem zero_has : zero.Has 0 := by simp [zero, Has]
theorem unit_has : unit.Has 1 := by norm_num [unit, Has, one]
theorem point_has (v : ℤ) : (point v).Has (v / 2 ^ 56) := by
  have : (v : ℝ) / 2 ^ 56 * 2 ^ 56 = v := by field_simp
  simp [point, Has, this]

theorem has_zero {x : ℝ} (h : zero.Has x) : x = 0 := by
  have h1 := h.1; have h2 := h.2
  simp only [zero, Int.cast_zero] at h1 h2
  nlinarith

theorem has_unit {x : ℝ} (h : unit.Has x) : x = 1 := by
  have h1 := h.1; have h2 := h.2
  simp only [unit, one, Int.cast_pow, Int.cast_ofNat] at h1 h2
  nlinarith

/-! ## Rounded ratios -/

/-- `unsigned_ratio_wide`: a 256-bit product divided by a 128-bit divisor. One
branch multiplies by a truncated inverse and corrects the quotient. -/
def unsignedRatioWide (a b d : ℕ) (up : Bool) : Option ℕ :=
  let product := a * b
  let quotient :=
    if d = 2 ^ 56 then product / 2 ^ 56
    else if b = 2 ^ 56 then
      let inverse := (2 ^ 128 - 1) / d
      let seed := a * inverse / 2 ^ 72
      let residual := product - seed * d
      seed + residual / d
    else product / d
  if quotient < 2 ^ 128 then
    some (quotient + if up && product != quotient * d then 1 else 0)
  else none

/-- `unsigned_ratio`. The shift and mask are the quotient and remainder by
`2^56`. `div_rem_native` is exact by `divRemNative_eq`. -/
def unsignedRatio (a b d : ℕ) (up : Bool) : Option ℕ :=
  if d = 0 then none
  else if a * b < 2 ^ 128 then
    let s := if d = 2 ^ 56 then (a * b / 2 ^ 56, a * b % 2 ^ 56) else (a * b / d, a * b % d)
    some (s.1 + if up && s.2 != 0 then 1 else 0)
  else unsignedRatioWide a b d up

theorem unsignedRatioWide_eq {a b d q : ℕ} {up : Bool} (hd : 0 < d)
    (h : unsignedRatioWide a b d up = some q) : q = if up then cdiv (a * b) d else a * b / d := by
  -- Every branch computes the exact floor.
  have hfloor : (if d = 2 ^ 56 then a * b / 2 ^ 56
      else if b = 2 ^ 56 then
        a * ((2 ^ 128 - 1) / d) / 2 ^ 72 + (a * b - a * ((2 ^ 128 - 1) / d) / 2 ^ 72 * d) / d
      else a * b / d) = a * b / d := by
    split
    · rename_i h1; rw [h1]
    split
    · rename_i h1 h2
      subst h2
      set seed := a * ((2 ^ 128 - 1) / d) / 2 ^ 72 with hseed
      have hs : seed * d ≤ a * 2 ^ 56 := by
        have e1 : seed * 2 ^ 72 ≤ a * ((2 ^ 128 - 1) / d) := Nat.div_mul_le_self _ _
        have e2 : (2 ^ 128 - 1) / d * d ≤ 2 ^ 128 := (Nat.div_mul_le_self _ _).trans (by norm_num)
        have e3 : seed * d * 2 ^ 72 ≤ a * 2 ^ 56 * 2 ^ 72 := by
          calc seed * d * 2 ^ 72 = seed * 2 ^ 72 * d := by ring
            _ ≤ a * ((2 ^ 128 - 1) / d) * d := Nat.mul_le_mul_right d e1
            _ = a * ((2 ^ 128 - 1) / d * d) := by ring
            _ ≤ a * 2 ^ 128 := Nat.mul_le_mul_left a e2
            _ = a * 2 ^ 56 * 2 ^ 72 := by rw [mul_assoc, ← pow_add]
        exact Nat.le_of_mul_le_mul_right e3 (by positivity)
      conv_rhs => rw [← Nat.sub_add_cancel hs, Nat.add_mul_div_right _ _ hd]
      exact add_comm _ _
    · rfl
  unfold unsignedRatioWide at h
  dsimp only at h
  rw [hfloor] at h
  split at h
  swap
  · cases h
  simp only [Option.some.injEq] at h
  subst h
  cases up
  · simp
  · unfold cdiv
    have := Nat.div_add_mod' (a * b) d
    by_cases hr : a * b % d = 0
    · have h3 : a * b = a * b / d * d := by omega
      simp [hr, ← h3]
    · have h3 : a * b ≠ a * b / d * d := by omega
      simp [hr, h3]

theorem unsignedRatio_eq {a b d q : ℕ} {up : Bool} (h : unsignedRatio a b d up = some q) :
    0 < d ∧ q = if up then cdiv (a * b) d else a * b / d := by
  unfold unsignedRatio at h
  split at h
  · cases h
  rename_i hd
  have hd' : 0 < d := by omega
  refine ⟨hd', ?_⟩
  split at h
  · have hs : (if d = 2 ^ 56 then (a * b / 2 ^ 56, a * b % 2 ^ 56) else (a * b / d, a * b % d)) =
        (a * b / d, a * b % d) := by split <;> simp_all
    dsimp only at h
    rw [hs] at h
    simp only [Option.some.injEq] at h
    subst h
    cases up
    · simp
    · unfold cdiv; by_cases hr : a * b % d = 0 <;> simp [hr]
  · exact unsignedRatioWide_eq hd' h

/-- `rounded_ratio`: magnitudes are divided and the sign restored. Rounding up
a negative value rounds its magnitude down. -/
def roundedRatio (a b d : ℤ) (up : Bool) : Option ℤ :=
  let negative := decide (a < 0) ^^ decide (b < 0) ^^ decide (d < 0)
  (unsignedRatio a.natAbs b.natAbs d.natAbs (up ^^ negative)).map
    fun m : ℕ => if negative then -(m : ℤ) else m

theorem cdiv_bound {p d : ℕ} (hd : 0 < d) :
    ((p / d : ℕ) : ℝ) ≤ (p : ℝ) / d ∧ (p : ℝ) / d ≤ cdiv p d := by
  have hdr : (0 : ℝ) < d := by exact_mod_cast hd
  constructor
  · rw [le_div_iff₀ hdr]; exact_mod_cast Nat.div_mul_le_self p d
  · rw [div_le_iff₀ hdr]; exact_mod_cast (cdiv_le_iff hd).1 le_rfl

/-- A rounded ratio is on the requested side of the real ratio. -/
theorem roundedRatio_bound {a b d q : ℤ} {up : Bool} (h : roundedRatio a b d up = some q) :
    d ≠ 0 ∧ if up then (a : ℝ) * b / d ≤ q else (q : ℝ) ≤ (a : ℝ) * b / d := by
  unfold roundedRatio at h
  simp only [Option.map_eq_some_iff] at h
  obtain ⟨m, hm, hq⟩ := h
  obtain ⟨hd, hm⟩ := unsignedRatio_eq hm
  refine ⟨by omega, ?_⟩
  have hb := cdiv_bound (p := a.natAbs * b.natAbs) hd
  -- The magnitude of the real ratio.
  have habs : ((a.natAbs * b.natAbs : ℕ) : ℝ) / d.natAbs = |(a : ℝ)| * |(b : ℝ)| / |(d : ℝ)| := by
    push_cast [Nat.cast_natAbs, Int.cast_abs]; rfl
  rw [habs] at hb
  have hsign : (a : ℝ) * b / d =
      (if (decide (a < 0) ^^ decide (b < 0) ^^ decide (d < 0)) then (-1 : ℝ) else 1) *
        (|(a : ℝ)| * |(b : ℝ)| / |(d : ℝ)|) := by
    have sgn : ∀ z : ℤ, (z : ℝ) = (if decide (z < 0) then (-1 : ℝ) else 1) * |(z : ℝ)| := by
      intro z
      by_cases hz : z < 0
      · have : (z : ℝ) < 0 := by exact_mod_cast hz
        simp [hz, abs_of_neg this]
      · have : (0 : ℝ) ≤ z := by exact_mod_cast not_lt.1 hz
        simp [hz, abs_of_nonneg this]
    conv_lhs => rw [sgn a, sgn b, sgn d]
    cases decide (a < 0) <;> cases decide (b < 0) <;> cases decide (d < 0) <;>
      simp [neg_div, div_neg]
  rw [hsign]
  subst hq
  cases hn : (decide (a < 0) ^^ decide (b < 0) ^^ decide (d < 0)) <;> rw [hn] at hm <;>
    cases up <;> simp at hm ⊢ <;> subst hm <;> first | exact hb.1 | exact hb.2

/-! ## Arithmetic -/

variable {i j k : Interval} {x y : ℝ}

def add (i j : Interval) : Interval := ⟨i.lo + j.lo, i.hi + j.hi⟩
def neg (i : Interval) : Interval := ⟨-i.hi, -i.lo⟩
def sub (i j : Interval) : Interval := i.add j.neg

theorem add_has (hx : i.Has x) (hy : j.Has y) : (i.add j).Has (x + y) := by
  unfold Has add at *; push_cast; constructor <;> linarith [hx.1, hx.2, hy.1, hy.2]

theorem neg_has (hx : i.Has x) : i.neg.Has (-x) := by
  unfold Has neg at *; push_cast; constructor <;> linarith [hx.1, hx.2]

theorem sub_has (hx : i.Has x) (hy : j.Has y) : (i.sub j).Has (x - y) := by
  rw [sub_eq_add_neg]; exact add_has hx (neg_has hy)

/-- The sign-specific corner of a product, rounded outward. -/
def corners (a b c d : ℤ) : Option Interval := do
  let lo ← roundedRatio a b one false
  let hi ← roundedRatio c d one true
  return ⟨lo, hi⟩

/-- The general case of `mul`: all four corners. -/
def allCorners (i j : Interval) : Option Interval := do
  let a ← corners i.lo j.lo i.lo j.lo
  let b ← corners i.lo j.hi i.lo j.hi
  let c ← corners i.hi j.lo i.hi j.lo
  let d ← corners i.hi j.hi i.hi j.hi
  return ⟨min (min a.lo b.lo) (min c.lo d.lo), max (max a.hi b.hi) (max c.hi d.hi)⟩

def mul (i j : Interval) : Option Interval :=
  if i = zero ∨ j = zero then some zero
  else if i = unit then some j
  else if j = unit then some i
  else if 0 ≤ i.lo ∧ 0 ≤ j.lo then corners i.lo j.lo i.hi j.hi
  else if i.hi ≤ 0 ∧ j.hi ≤ 0 then corners i.hi j.hi i.lo j.lo
  else if i.hi ≤ 0 ∧ 0 ≤ j.lo then corners i.lo j.hi i.hi j.lo
  else if 0 ≤ i.lo ∧ j.hi ≤ 0 then corners i.hi j.lo i.lo j.hi
  else allCorners i j

theorem corners_bound {a b c d : ℤ} (h : corners a b c d = some k) :
    (k.lo : ℝ) * 2 ^ 56 ≤ a * b ∧ (c : ℝ) * d ≤ k.hi * 2 ^ 56 := by
  unfold corners at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
  obtain ⟨lo, hlo, hi, hhi, rfl⟩ := h
  have h1 := (roundedRatio_bound hlo).2
  have h2 := (roundedRatio_bound hhi).2
  simp only [Bool.false_eq_true, ite_false, ite_true, one, Int.cast_pow, Int.cast_ofNat] at h1 h2
  rw [le_div_iff₀ (by positivity)] at h1
  rw [div_le_iff₀ (by positivity)] at h2
  exact ⟨h1, h2⟩

/-- A product over a segment lies between the products at its ends. -/
theorem mul_between {a b c t : ℝ} (h1 : a ≤ t) (h2 : t ≤ b) :
    min (c * a) (c * b) ≤ c * t ∧ c * t ≤ max (c * a) (c * b) := by
  rcases le_total 0 c with hc | hc
  · exact ⟨min_le_of_left_le (mul_le_mul_of_nonneg_left h1 hc),
      le_max_of_le_right (mul_le_mul_of_nonneg_left h2 hc)⟩
  · exact ⟨min_le_of_right_le (mul_le_mul_of_nonpos_left h2 hc),
      le_max_of_le_left (mul_le_mul_of_nonpos_left h1 hc)⟩

theorem mul_has (hx : i.Has x) (hy : j.Has y) (h : mul i j = some k) : k.Has (x * y) := by
  -- Work with the scaled values `X = x 2^56` and `Y = y 2^56`.
  obtain ⟨X, hX⟩ : ∃ X, x * 2 ^ 56 = X := ⟨_, rfl⟩
  obtain ⟨Y, hY⟩ : ∃ Y, y * 2 ^ 56 = Y := ⟨_, rfl⟩
  have hXY : x * y * 2 ^ 56 * 2 ^ 56 = X * Y := by rw [← hX, ← hY]; ring
  have goal : (k.lo : ℝ) * 2 ^ 56 ≤ X * Y → X * Y ≤ k.hi * 2 ^ 56 → k.Has (x * y) := by
    intro h1 h2
    rw [← hXY] at h1 h2
    exact ⟨le_of_mul_le_mul_right h1 (by positivity), le_of_mul_le_mul_right h2 (by positivity)⟩
  have hx' := hx
  have hy' := hy
  unfold Has at hx' hy'
  rw [hX] at hx'
  rw [hY] at hy'
  obtain ⟨x1, x2⟩ := hx'
  obtain ⟨y1, y2⟩ := hy'
  unfold mul at h
  split at h
  · rename_i h0
    cases h
    rcases h0 with h0 | h0
    · subst h0; rw [has_zero hx, zero_mul]; exact zero_has
    · subst h0; rw [has_zero hy, mul_zero]; exact zero_has
  split at h
  · rename_i h0; cases h; subst h0; rw [has_unit hx, one_mul]; exact hy
  split at h
  · rename_i h0; cases h; subst h0; rw [has_unit hy, mul_one]; exact hx
  split at h
  · rename_i h0
    have a1 : (0 : ℝ) ≤ i.lo := by exact_mod_cast h0.1
    have a2 : (0 : ℝ) ≤ j.lo := by exact_mod_cast h0.2
    obtain ⟨h1, h2⟩ := corners_bound h
    exact goal (h1.trans (mul_le_mul x1 y1 a2 (a1.trans x1)))
      ((mul_le_mul x2 y2 (a2.trans y1) ((a1.trans x1).trans x2)).trans h2)
  split at h
  · rename_i h0
    have a1 : (i.hi : ℝ) ≤ 0 := by exact_mod_cast h0.1
    have a2 : (j.hi : ℝ) ≤ 0 := by exact_mod_cast h0.2
    obtain ⟨h1, h2⟩ := corners_bound h
    exact goal (h1.trans (by nlinarith)) (le_trans (by nlinarith) h2)
  split at h
  · rename_i h0
    have a1 : (i.hi : ℝ) ≤ 0 := by exact_mod_cast h0.1
    have a2 : (0 : ℝ) ≤ j.lo := by exact_mod_cast h0.2
    obtain ⟨h1, h2⟩ := corners_bound h
    exact goal (h1.trans (by nlinarith)) (le_trans (by nlinarith) h2)
  split at h
  · rename_i h0
    have a1 : (0 : ℝ) ≤ i.lo := by exact_mod_cast h0.1
    have a2 : (j.hi : ℝ) ≤ 0 := by exact_mod_cast h0.2
    obtain ⟨h1, h2⟩ := corners_bound h
    exact goal (h1.trans (by nlinarith)) (le_trans (by nlinarith) h2)
  · unfold allCorners at h
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
    obtain ⟨a, ha, b, hb, c, hc, d, hd, rfl⟩ := h
    obtain ⟨a1, a2⟩ := corners_bound ha
    obtain ⟨b1, b2⟩ := corners_bound hb
    obtain ⟨c1, c2⟩ := corners_bound hc
    obtain ⟨d1, d2⟩ := corners_bound hd
    have e1 := mul_between (c := Y) x1 x2
    have e2 := mul_between (c := (i.lo : ℝ)) y1 y2
    have e3 := mul_between (c := (i.hi : ℝ)) y1 y2
    have hp : (0 : ℝ) < 2 ^ 56 := by positivity
    apply goal
    · push_cast
      have l1 : min (min (a.lo : ℝ) b.lo) (min c.lo d.lo) * 2 ^ 56 ≤ i.lo * Y := by
        refine le_trans ?_ e2.1
        rw [le_min_iff]
        exact ⟨(mul_le_mul_of_nonneg_right ((min_le_left _ _).trans (min_le_left _ _)) hp.le).trans a1,
          (mul_le_mul_of_nonneg_right ((min_le_left _ _).trans (min_le_right _ _)) hp.le).trans b1⟩
      have l2 : min (min (a.lo : ℝ) b.lo) (min c.lo d.lo) * 2 ^ 56 ≤ i.hi * Y := by
        refine le_trans ?_ e3.1
        rw [le_min_iff]
        exact ⟨(mul_le_mul_of_nonneg_right ((min_le_right _ _).trans (min_le_left _ _)) hp.le).trans c1,
          (mul_le_mul_of_nonneg_right ((min_le_right _ _).trans (min_le_right _ _)) hp.le).trans d1⟩
      rw [mul_comm X Y]
      refine le_trans ?_ e1.1
      rw [le_min_iff, mul_comm Y, mul_comm Y]
      exact ⟨l1, l2⟩
    · push_cast
      have l1 : (i.lo : ℝ) * Y ≤ max (max (a.hi : ℝ) b.hi) (max c.hi d.hi) * 2 ^ 56 := by
        refine e2.2.trans ?_
        rw [max_le_iff]
        exact ⟨a2.trans (mul_le_mul_of_nonneg_right ((le_max_left _ _).trans (le_max_left _ _)) hp.le),
          b2.trans (mul_le_mul_of_nonneg_right ((le_max_right _ _).trans (le_max_left _ _)) hp.le)⟩
      have l2 : (i.hi : ℝ) * Y ≤ max (max (a.hi : ℝ) b.hi) (max c.hi d.hi) * 2 ^ 56 := by
        refine e3.2.trans ?_
        rw [max_le_iff]
        exact ⟨c2.trans (mul_le_mul_of_nonneg_right ((le_max_left _ _).trans (le_max_right _ _)) hp.le),
          d2.trans (mul_le_mul_of_nonneg_right ((le_max_right _ _).trans (le_max_right _ _)) hp.le)⟩
      rw [mul_comm X Y]
      refine e1.2.trans ?_
      rw [max_le_iff, mul_comm Y, mul_comm Y]
      exact ⟨l1, l2⟩

end Interval

end Dusk
