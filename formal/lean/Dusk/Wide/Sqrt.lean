import Dusk.Arithmetic.Sqrt
import Dusk.Wide.Div

/-!
# `sqrt_floor_u512`

Newton's method on 512-bit values, seeded from the leading 128 bits and capped
at 16 iterations. `sqrtFloorU512_eq` proves the result is the exact floor
square root of every 512-bit value, so the cap is never the reason to stop.
-/

namespace Dusk

set_option exponentiation.threshold 600

/-- `for _ in 0..fuel { next = (root + value / root) >> 1; .. }`. Running out
of iterations is the `InvariantOverflow` error at the end of the function. -/
def sqrtLoopU512 (value : ℕ) : ℕ → ℕ → Res ℕ
  | 0, _ => .err
  | fuel + 1, root =>
    divFloorU512 value root >>= fun quotient =>
    cadd 512 root quotient >>= fun sum =>
    if root ≤ sum / 2 then .ok root else sqrtLoopU512 value fuel (sum / 2)

/-- `value.as_u128()`, which panics when the value is wider. -/
def asU128 (value : ℕ) : Res ℕ := if value < 2 ^ 128 then .ok value else .panic

/-- `sqrt_floor_u512`. -/
def sqrtFloorU512 (value : ℕ) : Res ℕ :=
  if value = 0 then .ok 0
  else if Nat.size value ≤ 128 then asU128 value >>= isqrt
  else
    -- `shift / 2`, where `shift = (bits - 128).div_ceil(2) * 2`.
    let half := (Nat.size value - 128 + 1) / 2
    asU128 (value / 2 ^ (half * 2)) >>= fun top =>
    isqrt top >>= fun r =>
    padd 128 r 1 >>= fun r => sqrtLoopU512 value 16 (shl 512 r half)

section Newton

variable {v x : ℕ}

/-- One iteration from at or above the root either returns the root or moves
strictly down without passing it, and closes the gap quadratically. -/
theorem sqrtLoop_step (hx : Nat.sqrt v ≤ x) (hx0 : 0 < x) (hx' : x < 2 ^ 500) (fuel : ℕ) :
    sqrtLoopU512 v (fuel + 1) x = .ok (Nat.sqrt v) ∨
    ∃ y, sqrtLoopU512 v (fuel + 1) x = sqrtLoopU512 v fuel y ∧ Nat.sqrt v ≤ y ∧ y < x ∧
      2 * x * y ≤ 2 * x * (Nat.sqrt v + 1) + (x - Nat.sqrt v) ^ 2 := by
  have hv : v < (Nat.sqrt v + 1) * (Nat.sqrt v + 1) := Nat.lt_succ_sqrt v
  have hlow := sqrt_le_newton (value := v) hx0
  have hq : v / x ≤ x + 2 := by
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hx0]
    have : (Nat.sqrt v + 1) * (Nat.sqrt v + 1) ≤ (x + 1) * (x + 1) :=
      Nat.mul_le_mul (by omega) (by omega)
    nlinarith
  have hfit : x + v / x < 2 ^ 512 := by
    calc x + v / x ≤ 2 * (x + 1) := by omega
      _ ≤ 2 * 2 ^ 500 := Nat.mul_le_mul_left _ hx'
      _ = 2 ^ 501 := (pow_succ' 2 500).symm
      _ < 2 ^ 512 := Nat.pow_lt_pow_right (by norm_num) (by norm_num)
  have hrun : sqrtLoopU512 v (fuel + 1) x = if x ≤ (x + v / x) / 2 then .ok x
      else sqrtLoopU512 v fuel ((x + v / x) / 2) := by
    rw [sqrtLoopU512, divFloorU512_eq hx0, Res.ok_bind, cadd_ok hfit, Res.ok_bind]
  rw [hrun]
  by_cases h : x ≤ (x + v / x) / 2
  · left
    rw [ite_eq_left h]
    refine congrArg Res.ok (le_antisymm ?_ hx)
    rw [Nat.le_sqrt]
    exact (Nat.le_div_iff_mul_le hx0).1 (by omega)
  · right
    rw [ite_eq_right h]
    refine ⟨_, rfl, hlow, by omega, ?_⟩
    have h1 : 2 * ((x + v / x) / 2) ≤ x + v / x := by omega
    have h2 : x * (v / x) ≤ v := Nat.mul_div_le v x
    obtain ⟨e, he⟩ : ∃ e, x = Nat.sqrt v + e := ⟨x - Nat.sqrt v, by omega⟩
    generalize (x + v / x) / 2 = y at *
    generalize v / x = q at *
    generalize Nat.sqrt v = s at *
    have h3 : x - s = e := by omega
    rw [h3]
    have h4 : 2 * x * y ≤ x * x + v := by
      calc 2 * x * y = x * (2 * y) := by ring
        _ ≤ x * (x + q) := Nat.mul_le_mul_left _ h1
        _ = x * x + x * q := by ring
        _ ≤ x * x + v := by omega
    subst he
    nlinarith

/-- Within `e` of the root, `e + 1` more iterations suffice. -/
theorem sqrtLoop_tail (hv : 0 < Nat.sqrt v) : ∀ (fuel e x : ℕ), Nat.sqrt v ≤ x →
    x ≤ Nat.sqrt v + e → x < 2 ^ 500 → e < fuel → sqrtLoopU512 v fuel x = .ok (Nat.sqrt v) := by
  intro fuel
  induction fuel with
  | zero => intro e x _ _ _ h; omega
  | succ fuel ih =>
    intro e x h1 h2 h4 h5
    rcases sqrtLoop_step h1 (by omega) h4 fuel with h | ⟨y, h, hy1, hy2, -⟩
    · exact h
    · rw [h]
      exact ih (e - 1) y hy1 (by omega) (lt_trans hy2 h4) (by omega)

/-- From the 128-bit seed, 16 iterations are more than enough. `H` is
`2 ^ (shift / 2)`. -/
theorem sqrtLoop_seed {H : ℕ} (hH : 0 < H) (hH' : H ≤ 2 ^ 192) (hs : 2 ^ 63 * H ≤ Nat.sqrt v)
    (hx : Nat.sqrt v ≤ x) (hxH : x ≤ Nat.sqrt v + H) (hx' : x < 2 ^ 500) :
    sqrtLoopU512 v 16 x = .ok (Nat.sqrt v) := by
  have hspos : 0 < Nat.sqrt v := lt_of_lt_of_le (Nat.mul_pos (by positivity) hH) hs
  rcases sqrtLoop_step hx (by omega) hx' 15 with h | ⟨y, h, hy1, hy2, hy3⟩
  · exact h
  rw [h]
  rcases sqrtLoop_step hy1 (by omega) (lt_trans hy2 hx') 14 with h' | ⟨z, h', hz1, hz2, hz3⟩
  · exact h'
  rw [h']
  refine sqrtLoop_tail hspos 14 5 z hz1 ?_ (lt_trans hz2 (lt_trans hy2 hx')) (by norm_num)
  -- Two quadratic steps take a gap of `H ≤ 2 ^ 192` below five.
  generalize Nat.sqrt v = s at *
  by_contra hcon
  obtain ⟨k, rfl⟩ : ∃ k, z = s + 1 + k := ⟨z - (s + 1), by omega⟩
  obtain ⟨j, rfl⟩ : ∃ j, y = s + 1 + j := ⟨y - (s + 1), by omega⟩
  have hk : 5 ≤ k := by omega
  have e1 : 2 * x * j ≤ H ^ 2 := by
    have : (x - s) ^ 2 ≤ H ^ 2 := Nat.pow_le_pow_left (by omega) 2
    nlinarith
  have e2 : 2 * (s + 1 + j) * k ≤ (j + 1) ^ 2 := by
    have : s + 1 + j - s = j + 1 := by omega
    rw [this] at hz3
    nlinarith
  have e3 : 2 ^ 64 * j ≤ H := by
    have h5 : H * (2 ^ 64 * j) ≤ H * H := by
      calc H * (2 ^ 64 * j) = 2 * (2 ^ 63 * H) * j := by ring
        _ ≤ 2 * x * j := Nat.mul_le_mul_right _ (Nat.mul_le_mul_left _ (by omega))
        _ ≤ H ^ 2 := e1
        _ = H * H := by ring
    exact Nat.le_of_mul_le_mul_left h5 hH
  have e4 : 2 ^ 64 * H * k ≤ (j + 1) ^ 2 := by
    calc 2 ^ 64 * H * k = 2 * (2 ^ 63 * H) * k := by ring
      _ ≤ 2 * (s + 1 + j) * k := Nat.mul_le_mul_right _ (Nat.mul_le_mul_left _ (by omega))
      _ ≤ _ := e2
  rcases Nat.eq_zero_or_pos j with h0 | h0
  · subst h0
    have : 2 ^ 64 * 1 * 5 ≤ 2 ^ 64 * H * k := Nat.mul_le_mul (Nat.mul_le_mul_left _ hH) hk
    omega
  · have e5 : (2 ^ 64 * (j + 1)) ^ 2 ≤ 4 * H ^ 2 := by
      have h6 : 2 ^ 64 * (j + 1) ≤ 2 * H := by nlinarith
      calc (2 ^ 64 * (j + 1)) ^ 2 ≤ (2 * H) ^ 2 := Nat.pow_le_pow_left h6 2
        _ = 4 * H ^ 2 := by ring
    have e6 : H * (2 ^ 192 * k) ≤ H * (4 * H) := by
      calc H * (2 ^ 192 * k) = (2 ^ 64) ^ 2 * (2 ^ 64 * H * k) := by ring
        _ ≤ (2 ^ 64) ^ 2 * (j + 1) ^ 2 := Nat.mul_le_mul_left _ e4
        _ = (2 ^ 64 * (j + 1)) ^ 2 := by ring
        _ ≤ 4 * H ^ 2 := e5
        _ = H * (4 * H) := by ring
    have e7 := Nat.le_of_mul_le_mul_left e6 hH
    have e8 : 2 ^ 192 * 5 ≤ 2 ^ 192 * k := Nat.mul_le_mul_left _ hk
    omega

end Newton

/-- `sqrt_floor_u512` is the exact floor square root of every 512-bit value. -/
theorem sqrtFloorU512_eq {v : ℕ} (hv : v < 2 ^ 512) :
    sqrtFloorU512 v = .ok (Nat.sqrt v) := by
  unfold sqrtFloorU512
  by_cases h0 : v = 0
  · subst h0; simp
  rw [ite_eq_right h0]
  by_cases h1 : Nat.size v ≤ 128
  · have h2 : v < 2 ^ 128 := Nat.size_le.1 h1
    rw [ite_eq_left h1]; unfold asU128; rw [ite_eq_left h2, Res.ok_bind, isqrt_eq h2]
  rw [ite_eq_right h1]
  dsimp only
  have hL : Nat.size v ≤ 512 := Nat.size_le.2 hv
  have hlow : 2 ^ (Nat.size v - 1) ≤ v := Nat.lt_size.1 (by omega)
  have hhigh : v < 2 ^ Nat.size v := Nat.lt_size_self v
  obtain ⟨h, hh⟩ : ∃ h, (Nat.size v - 128 + 1) / 2 = h := ⟨_, rfl⟩
  rw [hh]
  have hp : 0 < 2 ^ (h * 2) := by positivity
  have htop : v / 2 ^ (h * 2) < 2 ^ 128 := by
    rw [Nat.div_lt_iff_lt_mul hp, ← pow_add]
    exact lt_of_lt_of_le hhigh (Nat.pow_le_pow_right (by norm_num) (by omega))
  have htop' : 2 ^ 126 ≤ v / 2 ^ (h * 2) := by
    rw [Nat.le_div_iff_mul_le hp, ← pow_add]
    exact le_trans (Nat.pow_le_pow_right (by norm_num) (by omega)) hlow
  unfold asU128
  rw [ite_eq_left htop, Res.ok_bind, isqrt_eq htop, Res.ok_bind]
  have hr63 : 2 ^ 63 ≤ Nat.sqrt (v / 2 ^ (h * 2)) := by
    rw [Nat.le_sqrt, ← pow_add]; exact htop'
  have hr64 : Nat.sqrt (v / 2 ^ (h * 2)) < 2 ^ 64 := by
    rw [Nat.sqrt_lt, ← pow_add]; exact htop
  have hle := Nat.sqrt_le (v / 2 ^ (h * 2))
  have hlt := Nat.lt_succ_sqrt (v / 2 ^ (h * 2))
  have hd1 : v / 2 ^ (h * 2) * 2 ^ (h * 2) ≤ v := Nat.div_mul_le_self _ _
  have hd2 : v < (v / 2 ^ (h * 2) + 1) * 2 ^ (h * 2) := by
    have := Nat.div_add_mod' v (2 ^ (h * 2))
    have := Nat.mod_lt v hp
    rw [add_mul]; omega
  generalize v / 2 ^ (h * 2) = top at *
  generalize Nat.sqrt top = r at *
  rw [padd_ok (by omega), Res.ok_bind]
  have hsq : 2 ^ (h * 2) = 2 ^ h * 2 ^ h := by rw [← pow_add]; congr 1; omega
  have hH' : 2 ^ h ≤ 2 ^ 192 := Nat.pow_le_pow_right (by norm_num) (by omega)
  have hsmall : (r + 1) * 2 ^ h < 2 ^ 500 := by
    calc (r + 1) * 2 ^ h ≤ 2 ^ 64 * 2 ^ 192 := Nat.mul_le_mul (by omega) hH'
      _ = 2 ^ 256 := by rw [← pow_add]
      _ < 2 ^ 500 := Nat.pow_lt_pow_right (by norm_num) (by norm_num)
  have hs1 : r * 2 ^ h ≤ Nat.sqrt v := by
    rw [Nat.le_sqrt]
    calc r * 2 ^ h * (r * 2 ^ h) = r * r * 2 ^ (h * 2) := by rw [hsq]; ring
      _ ≤ top * 2 ^ (h * 2) := Nat.mul_le_mul_right _ hle
      _ ≤ v := hd1
  have hs2 : Nat.sqrt v < (r + 1) * 2 ^ h := by
    rw [Nat.sqrt_lt]
    calc v < (top + 1) * 2 ^ (h * 2) := hd2
      _ ≤ (r + 1) * (r + 1) * 2 ^ (h * 2) := Nat.mul_le_mul_right _ hlt
      _ = _ := by rw [hsq]; ring
  rw [shl_of_lt (lt_trans hsmall (Nat.pow_lt_pow_right (by norm_num) (by norm_num)))]
  refine sqrtLoop_seed (H := 2 ^ h) (by positivity) hH' ?_ hs2.le ?_ hsmall
  · exact le_trans (Nat.mul_le_mul_right _ hr63) hs1
  · rw [add_mul, one_mul]; omega

end Dusk
