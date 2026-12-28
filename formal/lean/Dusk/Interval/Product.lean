import Dusk.Interval.Callers

/-! Refine the interval product by imposing the rounding checks at every
corner. The fast product branch computes the same two integers as the
general nonnegative case for ordered 64-bit inputs. -/
namespace Dusk.Interval

def checkedAll (i j : Interval) : Option Interval := do
  let a ← checkedCorners i.lo j.lo i.lo j.lo
  let b ← checkedCorners i.lo j.hi i.lo j.hi
  let c ← checkedCorners i.hi j.lo i.hi j.lo
  let d ← checkedCorners i.hi j.hi i.hi j.hi
  return ⟨min (min a.lo b.lo) (min c.lo d.lo), max (max a.hi b.hi) (max c.hi d.hi)⟩

theorem all_refines {i j k : Interval} (hi : inputFits i) (hj : inputFits j)
    (ok : checkedAll i j = some k) : allCorners i j = some k := by
  unfold checkedAll at ok
  unfold allCorners
  rw [corners_narrow hi.1 hj.1 hi.1 hj.1, corners_narrow hi.1 hj.2 hi.1 hj.2,
      corners_narrow hi.2 hj.1 hi.2 hj.1, corners_narrow hi.2 hj.2 hi.2 hj.2] at ok
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq,
    narrowed_some] at ok ⊢
  obtain ⟨a, ha, b, hb, c, hc, d, hd, eq⟩ := ok
  exact ⟨a, ha.1, b, hb.1, c, hc.1, d, hd.1, eq⟩

def checkedMul (i j : Interval) : Option Interval :=
  if i = zero ∨ j = zero then some zero
  else if i = unit then some j
  else if j = unit then some i
  else if 0 ≤ i.lo ∧ 0 ≤ j.lo then checkedCorners i.lo j.lo i.hi j.hi
  else if i.hi ≤ 0 ∧ j.hi ≤ 0 then checkedCorners i.hi j.hi i.lo j.lo
  else if i.hi ≤ 0 ∧ 0 ≤ j.lo then checkedCorners i.lo j.hi i.hi j.lo
  else if 0 ≤ i.lo ∧ j.hi ≤ 0 then checkedCorners i.hi j.lo i.lo j.hi
  else checkedAll i j

theorem mul_refines {i j k : Interval} (hi : inputFits i) (hj : inputFits j)
    (ok : checkedMul i j = some k) : mul i j = some k := by
  unfold checkedMul at ok
  unfold mul
  rw [corners_narrow hi.1 hj.1 hi.2 hj.2, corners_narrow hi.2 hj.2 hi.1 hj.1,
    corners_narrow hi.1 hj.2 hi.2 hj.1, corners_narrow hi.2 hj.1 hi.1 hj.2] at ok
  split_ifs at ok ⊢ <;> first | exact ok | exact (narrowed_some.mp ok).1 | exact all_refines hi hj ok

theorem checked_mul_has {i j k : Interval} {x y : ℝ}
    (hi : inputFits i) (hj : inputFits j) (hx : i.Has x) (hy : j.Has y)
    (ok : checkedMul i j = some k) : k.Has (x*y) :=
  mul_has hx hy (mul_refines hi hj ok)

/-- A successful checked product can be passed to any of the existing
partial callers without changing their result. -/
theorem mul_caller {α : Type} {i j : Interval} (hi : inputFits i) (hj : inputFits j)
    (next : Interval → Option α) {result : α}
    (ok : (checkedMul i j).bind next = some result) :
    (mul i j).bind next = some result := by
  obtain ⟨k, hk, eq⟩ := Option.bind_eq_some_iff.mp ok
  exact Option.bind_eq_some_iff.mpr ⟨k, mul_refines hi hj hk, eq⟩

theorem div_caller {α : Type} {i j : Interval} (hi : inputFits i) (hj : inputFits j)
    (next : Interval → Option α) {result : α}
    (ok : (checkedDiv i j).bind next = some result) :
    (div i j).bind next = some result := by
  obtain ⟨k, hk, eq⟩ := Option.bind_eq_some_iff.mp ok
  exact Option.bind_eq_some_iff.mpr ⟨k, ((div_checked_iff hi hj).mp hk).2.1, eq⟩

def fastQ56 (a b : ℕ) (up : Bool) :=
  let p := a*b
  (p >>> 56) + if up && (p &&& (2^56 - 1)) != 0 then 1 else 0

theorem fast_eq {a b : ℕ} (ha : a < 2^64) (hb : b < 2^64) (up : Bool) :
    signedOne a b one up = some (fastQ56 a b up : ℤ) := by
  have h : a*b < 2^128 := by
    have h₁ := Nat.mul_le_mul (show a ≤ 2^64-1 by omega) (show b ≤ 2^64-1 by omega)
    omega
  have hq : a*b / 2^56 < 2^72 := by
    rw [Nat.div_lt_iff_lt_mul (by decide)]
    exact h
  have hu : 0 < (2:ℕ)^56 ∧ a*b / 2^56 < 2^128 := by omega
  have hs : (a:ℤ).natAbs < 2^128 := by simp only [Int.natAbs_natCast]; omega
  have ht : (b:ℤ).natAbs < 2^128 := by simp only [Int.natAbs_natCast]; omega
  rw [signedOne_eq up hs ht (by decide)]
  have hp : ¬one < 0 := by decide
  have ho : one.natAbs = 2^56 := by decide
  simp only [roundedRatio, hp, Int.natCast_nonneg, not_lt_of_ge, decide_false,
    Bool.xor_false, Bool.false_eq_true, ite_false, Int.natAbs_natCast, ho,
    unsigned_spec, hu]
  unfold fastQ56
  simp only [Nat.shiftRight_eq_div_pow, Nat.and_two_pow_sub_one_eq_mod]
  cases up
  · simp; omega
  · simp [cdiv]; split <;> omega

theorem fast_corners {a b c d : ℕ} (ha : a < 2^64) (hb : b < 2^64)
    (hc : c < 2^64) (hd : d < 2^64) :
    checkedCorners a b c d = some ⟨fastQ56 a b false, fastQ56 c d true⟩ := by
  unfold checkedCorners
  rw [fast_eq ha hb, fast_eq hc hd]
  rfl

/-- Rust only needs a nonzero remainder bit. This connection includes
the native, shift-and-mask and wide branches, plus every refusal. -/
def quotientBit (a b d : ℕ) : Option (ℕ × Bool) :=
  match branchDivision a b d with
  | .ok (q,r) => some (q, decide (r ≠ 0))
  | _ => none

theorem quotient_bit_eq {a b d : ℕ} (ha : a < 2^128) (hb : b < 2^128) (hd : d < 2^128) :
    quotientBit a b d =
      if 0 < d ∧ a*b/d < 2^128 then some (a*b/d, decide (a*b % d ≠ 0)) else none := by
  unfold quotientBit
  rw [branchDivision_eq ha hb, division_eq ha hb hd]
  by_cases h : d = 0
  · simp [h]
  have hp := Nat.pos_of_ne_zero h
  unfold exactQuotient
  simp only [h, ite_false, hp, true_and]
  by_cases hq : a*b/d < 2^128
  · simp only [hq, ite_true]
  · simp only [hq, ite_false]

end Dusk.Interval
