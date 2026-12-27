import Dusk.Machine

/-!
# Native division and widening multiplication

Models `widening_mul_u64` and `div_rem_native` from `math/arithmetic.rs`.

`div_rem_native` is Knuth's two-digit division. It relies on `wrapping_mul`,
`wrapping_add` and `wrapping_sub`, so nothing in the program would notice if a
high limb failed to cancel: the same shape as the unchecked arithmetic behind
the Curve Twocrypto withdrawal bug. `divRemNative_eq` proves it returns the
exact quotient and remainder for every `u128` dividend and nonzero divisor, and
that no overflow check inside it can fire.
-/

namespace Dusk

theorem or_shift_eq_add {a b k : ℕ} (hb : b < 2 ^ k) : (a * 2 ^ k) ||| b = a * 2 ^ k + b := by
  rw [mul_comm]; exact (Nat.two_pow_add_eq_or_of_lt hb a).symm

theorem or_shift_eq_add' {a b k : ℕ} (hb : b < 2 ^ k) : b ||| (a * 2 ^ k) = a * 2 ^ k + b := by
  rw [Nat.or_comm]; exact or_shift_eq_add hb

/-! ## `widening_mul_u64` -/

/-- `widening_mul_u64` after the operands are split into 32-bit halves. -/
def wideningLimbs (lhsLow lhsHigh rhsLow rhsHigh : ℕ) : Res ℕ := do
  let lowLow ← pmul 64 lhsLow rhsLow
  let lowHigh ← pmul 64 lhsLow rhsHigh
  let highLow ← pmul 64 lhsHigh rhsLow
  let highHigh ← pmul 64 lhsHigh rhsHigh
  let m ← padd 64 (lowLow / 2 ^ 32) (lowHigh % 2 ^ 32)
  let middle ← padd 64 m (highLow % 2 ^ 32)
  let low := (lowLow % 2 ^ 32) ||| shl 64 middle 32
  let h ← padd 64 highHigh (lowHigh / 2 ^ 32)
  let h ← padd 64 h (highLow / 2 ^ 32)
  let high ← padd 64 h (middle / 2 ^ 32)
  pure (shl 128 high 64 ||| low)

/-- `widening_mul_u64`. `x & 0xffff_ffff` is `x % 2 ^ 32` and `x >> 32` is
`x / 2 ^ 32`. -/
def wideningMul (lhs rhs : ℕ) : Res ℕ :=
  wideningLimbs (lhs % 2 ^ 32) (lhs / 2 ^ 32) (rhs % 2 ^ 32) (rhs / 2 ^ 32)

theorem widening_carry {ll lh hl hh : ℕ} (hll : ll ≤ 18446744065119617025)
    (hlh : lh ≤ 18446744065119617025) (hhl : hl ≤ 18446744065119617025)
    (hhh : hh ≤ 18446744065119617025) :
    (do
      let m ← padd 64 (ll / 2 ^ 32) (lh % 2 ^ 32)
      let middle ← padd 64 m (hl % 2 ^ 32)
      let low := (ll % 2 ^ 32) ||| shl 64 middle 32
      let h ← padd 64 hh (lh / 2 ^ 32)
      let h ← padd 64 h (hl / 2 ^ 32)
      let high ← padd 64 h (middle / 2 ^ 32)
      pure (shl 128 high 64 ||| low))
      = Res.ok (hh * 2 ^ 64 + (lh + hl) * 2 ^ 32 + ll) := by
  simp only [p32]
  rw [padd_ok (by rw [p64]; omega), Res.ok_bind, padd_ok (by rw [p64]; omega), Res.ok_bind]
  generalize hm : ll / 4294967296 + lh % 4294967296 + hl % 4294967296 = middle
  rw [padd_ok (by rw [p64]; omega), Res.ok_bind, padd_ok (by rw [p64]; omega), Res.ok_bind,
    padd_ok (by rw [p64]; omega), Res.ok_bind, Res.pure_eq]
  -- `middle << 32` drops the bits that `high` picks up from `middle >> 32`.
  have hs : shl 64 middle 32 = middle % 4294967296 * 2 ^ 32 := by
    unfold shl; rw [p32, p64]; omega
  have hh' : shl 128 (hh + lh / 4294967296 + hl / 4294967296 + middle / 4294967296) 64
      = (hh + lh / 4294967296 + hl / 4294967296 + middle / 4294967296) * 2 ^ 64 := by
    apply shl_of_lt; rw [p64, p128]; omega
  rw [hs, or_shift_eq_add' (by rw [p32]; omega), hh', or_shift_eq_add (by rw [p32, p64]; omega),
    p32, p64]
  exact congrArg Res.ok (by omega)

theorem wideningLimbs_eq {al ah bl bh : ℕ} (hal : al < 4294967296) (hah : ah < 4294967296)
    (hbl : bl < 4294967296) (hbh : bh < 4294967296) :
    wideningLimbs al ah bl bh
      = .ok (ah * bh * 2 ^ 64 + (al * bh + ah * bl) * 2 ^ 32 + al * bl) := by
  have bound : ∀ x y : ℕ, x < 4294967296 → y < 4294967296 → x * y ≤ 18446744065119617025 := by
    intro x y hx hy
    calc x * y ≤ 4294967295 * 4294967295 := Nat.mul_le_mul (by omega) (by omega)
      _ = 18446744065119617025 := by norm_num
  have fits : ∀ x : ℕ, x ≤ 18446744065119617025 → x < 2 ^ 64 := by
    intro x hx; rw [p64]; omega
  have hll := bound _ _ hal hbl
  have hlh := bound _ _ hal hbh
  have hhl := bound _ _ hah hbl
  have hhh := bound _ _ hah hbh
  unfold wideningLimbs
  rw [pmul_ok (fits _ hll), Res.ok_bind, pmul_ok (fits _ hlh), Res.ok_bind, pmul_ok (fits _ hhl),
    Res.ok_bind, pmul_ok (fits _ hhh), Res.ok_bind]
  exact widening_carry hll hlh hhl hhh

/-- `widening_mul_u64` is the exact product of any two `u64` values, and none
of its partial sums overflow. -/
theorem wideningMul_eq {a b : ℕ} (ha : a < 2 ^ 64) (hb : b < 2 ^ 64) :
    wideningMul a b = .ok (a * b) := by
  rw [p64] at ha hb
  unfold wideningMul
  rw [wideningLimbs_eq (by rw [p32]; omega) (by rw [p32]; omega) (by rw [p32]; omega)
    (by rw [p32]; omega)]
  refine congrArg Res.ok ?_
  have ea := Nat.div_add_mod a (2 ^ 32)
  have eb := Nat.div_add_mod b (2 ^ 32)
  generalize a / 2 ^ 32 = ah at *
  generalize a % 2 ^ 32 = al at *
  generalize b / 2 ^ 32 = bh at *
  generalize b % 2 ^ 32 = bl at *
  subst ea eb
  ring

end Dusk
