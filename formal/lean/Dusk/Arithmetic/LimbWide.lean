import Dusk.Arithmetic.Limb

/-!
# The 256-bit product and what is built on `u64`-limb division

Continues `Dusk.Arithmetic.Limb` with `full_product`, `div_rem_wide`, `mul_div_rem_u128`,
`ratio_lte_full_width`, `checked_product`, `checked_mul_div`, `rescale_amount` and
`distribute_growth_q64` from `math/arithmetic.rs`. The module summary of
`Dusk.Arithmetic.Limb` lists the theorems and their conditions.
-/

namespace Dusk

namespace Limb

/-! ## `full_product` -/

/-- `full_product` after its four partial products: the column sums. `x & LOW` is
`x % 2 ^ 64`, `x >> 64` is `x / 2 ^ 64`. -/
def productCarry (ll lh hl hh : ℕ) : Res (ℕ × ℕ) := do
  let m ← padd 128 (ll / 2 ^ 64) (lh % 2 ^ 64)
  let middle ← padd 128 m (hl % 2 ^ 64)
  let low := ll % 2 ^ 64 ||| shl 128 middle 64
  let h ← padd 128 hh (lh / 2 ^ 64)
  let h ← padd 128 h (hl / 2 ^ 64)
  let high ← padd 128 h (middle / 2 ^ 64)
  pure (high, low)

/-- `full_product(lhs, rhs)`. -/
def fullProduct (lhs rhs : ℕ) : Res (ℕ × ℕ) := do
  let lowLow ← wideningMul (lhs % 2 ^ 64) (rhs % 2 ^ 64)
  let lowHigh ← wideningMul (lhs % 2 ^ 64) (rhs / 2 ^ 64 % 2 ^ 64)
  let highLow ← wideningMul (lhs / 2 ^ 64 % 2 ^ 64) (rhs % 2 ^ 64)
  let highHigh ← wideningMul (lhs / 2 ^ 64 % 2 ^ 64) (rhs / 2 ^ 64 % 2 ^ 64)
  productCarry lowLow lowHigh highLow highHigh

/-- The largest product of two `u64` values. -/
abbrev limbMax : ℕ := (2 ^ 64 - 1) * (2 ^ 64 - 1)

/-- The column sums never overflow `u128`: the high half reaches `2 ^ 128 - 1` at most,
for the square of `u128::MAX`. -/
theorem productCarry_eq {ll lh hl hh : ℕ} (hll : ll ≤ limbMax) (hlh : lh ≤ limbMax)
    (hhl : hl ≤ limbMax) (hhh : hh ≤ limbMax) :
    productCarry ll lh hl hh
      = .ok ((hh * 2 ^ 128 + (lh + hl) * 2 ^ 64 + ll) / 2 ^ 128,
        (hh * 2 ^ 128 + (lh + hl) * 2 ^ 64 + ll) % 2 ^ 128) := by
  have hM : limbMax = 2 ^ 128 - 2 ^ 65 + 1 := by norm_num
  have q1 : ll / 2 ^ 64 < 2 ^ 64 - 1 :=
    Nat.div_lt_of_lt_mul (by rw [hM] at hll; omega)
  have q2 : lh / 2 ^ 64 < 2 ^ 64 - 1 :=
    Nat.div_lt_of_lt_mul (by rw [hM] at hlh; omega)
  have q3 : hl / 2 ^ 64 < 2 ^ 64 - 1 :=
    Nat.div_lt_of_lt_mul (by rw [hM] at hhl; omega)
  have r2 : lh % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have r3 : hl % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have r1 : ll % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  unfold productCarry
  rw [padd_ok (by omega), Res.ok_bind, padd_ok (by omega), Res.ok_bind]
  generalize hm : ll / 2 ^ 64 + lh % 2 ^ 64 + hl % 2 ^ 64 = middle
  have hmid : middle / 2 ^ 64 ≤ 2 := by
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul (by positivity)]; omega
  rw [padd_ok (by rw [hM] at hhh; omega), Res.ok_bind, padd_ok (by rw [hM] at hhh; omega),
    Res.ok_bind, padd_ok (by rw [hM] at hhh; omega), Res.ok_bind, Res.pure_eq]
  have hs : shl 128 middle 64 = middle % 2 ^ 64 * 2 ^ 64 := by
    unfold shl
    rw [show (2 : ℕ) ^ 128 = 2 ^ 64 * 2 ^ 64 by rw [← pow_add], Nat.mul_mod_mul_right]
  rw [hs, or_shift_eq_add' r1]
  have hlow : middle % 2 ^ 64 * 2 ^ 64 + ll % 2 ^ 64 < 2 ^ 128 := by
    have : middle % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
    have : middle % 2 ^ 64 * 2 ^ 64 + ll % 2 ^ 64 < (middle % 2 ^ 64 + 1) * 2 ^ 64 := by
      rw [add_mul, one_mul]; omega
    calc _ < (middle % 2 ^ 64 + 1) * 2 ^ 64 := this
      _ ≤ 2 ^ 64 * 2 ^ 64 := Nat.mul_le_mul_right _ (by omega)
      _ = 2 ^ 128 := by rw [← pow_add]
  obtain ⟨e1, e2⟩ := div_mod_unique' hlow (p := hh * 2 ^ 128 + (lh + hl) * 2 ^ 64 + ll)
    (q := hh + lh / 2 ^ 64 + hl / 2 ^ 64 + middle / 2 ^ 64) (by
      have a1 := Nat.div_add_mod' ll (2 ^ 64)
      have a2 := Nat.div_add_mod' lh (2 ^ 64)
      have a3 := Nat.div_add_mod' hl (2 ^ 64)
      have a4 := Nat.div_add_mod' middle (2 ^ 64)
      generalize ll / 2 ^ 64 = x1 at *
      generalize ll % 2 ^ 64 = y1 at *
      generalize lh / 2 ^ 64 = x2 at *
      generalize lh % 2 ^ 64 = y2 at *
      generalize hl / 2 ^ 64 = x3 at *
      generalize hl % 2 ^ 64 = y3 at *
      generalize middle / 2 ^ 64 = x4 at *
      generalize middle % 2 ^ 64 = y4 at *
      subst a1 a2 a3 hm
      linarith)
  rw [e1, e2]

/-- **`full_product` is the exact 256-bit product** of any two `u128` values, as high and
low halves, and none of its sums overflow. -/
theorem fullProduct_eq {a b : ℕ} (ha : a < 2 ^ 128) (hb : b < 2 ^ 128) :
    fullProduct a b = .ok (a * b / 2 ^ 128, a * b % 2 ^ 128) := by
  have bound : ∀ x y : ℕ, x < 2 ^ 64 → y < 2 ^ 64 → x * y ≤ limbMax := fun x y hx hy =>
    Nat.mul_le_mul (by omega) (by omega)
  have ha1 : a / 2 ^ 64 % 2 ^ 64 = a / 2 ^ 64 := Nat.mod_eq_of_lt (by omega)
  have hb1 : b / 2 ^ 64 % 2 ^ 64 = b / 2 ^ 64 := Nat.mod_eq_of_lt (by omega)
  have ha1' : a / 2 ^ 64 < 2 ^ 64 := by omega
  have hb1' : b / 2 ^ 64 < 2 ^ 64 := by omega
  have ha0 : a % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have hb0 : b % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  unfold fullProduct
  rw [ha1, hb1, wideningMul_eq ha0 hb0, Res.ok_bind, wideningMul_eq ha0 hb1', Res.ok_bind,
    wideningMul_eq ha1' hb0, Res.ok_bind, wideningMul_eq ha1' hb1', Res.ok_bind,
    productCarry_eq (bound _ _ ha0 hb0) (bound _ _ ha0 hb1') (bound _ _ ha1' hb0)
      (bound _ _ ha1' hb1')]
  have ea := Nat.div_add_mod' a (2 ^ 64)
  have eb := Nat.div_add_mod' b (2 ^ 64)
  have key : a / 2 ^ 64 * (b / 2 ^ 64) * 2 ^ 128
      + (a % 2 ^ 64 * (b / 2 ^ 64) + a / 2 ^ 64 * (b % 2 ^ 64)) * 2 ^ 64
      + a % 2 ^ 64 * (b % 2 ^ 64) = a * b := by
    conv_rhs => rw [← ea, ← eb]
    rw [show (2 : ℕ) ^ 128 = 2 ^ 64 * 2 ^ 64 by rw [← pow_add]]
    ring
  rw [key]

/-! ## `div_rem_wide` -/

/-- `join(upper, lower)`: `(u128::from(upper) << 64) | u128::from(lower)`. -/
def join (upper lower : ℕ) : ℕ := shl 128 upper 64 ||| lower

theorem join_eq {u l : ℕ} (hu : u < 2 ^ 64) (hl : l < 2 ^ 64) : join u l = u * 2 ^ 64 + l := by
  unfold join; rw [shl_of_lt (mul_base_lt hu), or_shift_eq_add hl]

/-- `div_rem_wide(high, low, divisor)`. -/
def divRemWide (high low divisor : ℕ) : Res (ℕ × ℕ) :=
  let lowHigh := low / 2 ^ 64 % 2 ^ 64
  let lowLow := low % 2 ^ 64
  if divisor ≤ 2 ^ 64 - 1 then
    divRemU64 (join (high % 2 ^ 64) lowHigh) divisor >>= fun s =>
    divRemU64 (join s.2 lowLow) divisor >>= fun t =>
    .ok (join s.1 t.1, t.2)
  else
    let shift := leadingZeros 128 divisor
    let high' := if shift = 0 then high else shl 128 high shift ||| low / 2 ^ (128 - shift)
    let low' := shl 128 low shift
    divRemDigit high' (low' / 2 ^ 64 % 2 ^ 64) (shl 128 divisor shift) >>= fun s =>
    divRemDigit s.2 (low' % 2 ^ 64) (shl 128 divisor shift) >>= fun t =>
    .ok (join s.1 t.1, t.2 / 2 ^ shift)

/-- Two digits of long division in base `2 ^ 64`, with a quotient below `2 ^ 128`. -/
theorem two_digits {D u l : ℕ} (hD : 0 < D) :
    (u * 2 ^ 128 + l) / D
        = (u * 2 ^ 64 + l / 2 ^ 64) / D * 2 ^ 64
          + ((u * 2 ^ 64 + l / 2 ^ 64) % D * 2 ^ 64 + l % 2 ^ 64) / D ∧
      (u * 2 ^ 128 + l) % D = ((u * 2 ^ 64 + l / 2 ^ 64) % D * 2 ^ 64 + l % 2 ^ 64) % D := by
  have hwhole : u * 2 ^ 128 + l = (u * 2 ^ 64 + l / 2 ^ 64) * 2 ^ 64 + l % 2 ^ 64 := by
    have el : l / 2 ^ 64 * 2 ^ 64 + l % 2 ^ 64 = l := Nat.div_add_mod' _ _
    conv_lhs => rw [← el]
    rw [show (2 : ℕ) ^ 128 = 2 ^ 64 * 2 ^ 64 by rw [← pow_add]]
    ring
  rw [hwhole]
  exact long_division hD

/-- **`div_rem_wide` is exact** for every 256-bit dividend whose high half is below the
divisor, the only case `mul_div_rem_u128` calls it in. It never panics. -/
theorem divRemWide_eq {high low D : ℕ} (hlow : low < 2 ^ 128) (hD : D < 2 ^ 128)
    (hh : high < D) :
    divRemWide high low D = .ok ((high * 2 ^ 128 + low) / D, (high * 2 ^ 128 + low) % D) := by
  have hD0 : 0 < D := by omega
  have hl1m : low / 2 ^ 64 % 2 ^ 64 = low / 2 ^ 64 := Nat.mod_eq_of_lt (by omega)
  have hl1 : low / 2 ^ 64 < 2 ^ 64 := by omega
  have hl0 : low % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  unfold divRemWide
  simp only [hl1m]
  by_cases hsmall : D ≤ 2 ^ 64 - 1
  · rw [ite_eq_left hsmall]
    have hD64 : D < 2 ^ 64 := by omega
    have hh64 : high < 2 ^ 64 := by omega
    rw [Nat.mod_eq_of_lt hh64, join_eq hh64 hl1]
    have hfit1 : high * 2 ^ 64 + low / 2 ^ 64 < 2 ^ 128 := by
      have := mul_base_lt (Nat.lt_of_lt_of_le hh64 (le_refl _)); nlinarith
    have hdiv1 : (high * 2 ^ 64 + low / 2 ^ 64) / 2 ^ 64 = high := by
      rw [mul_comm, Nat.mul_add_div (by positivity), Nat.div_eq_of_lt hl1, add_zero]
    rw [divRemU64_eq hfit1 hD64 (by rw [hdiv1]; exact hh), Res.ok_bind]
    have hr1 : (high * 2 ^ 64 + low / 2 ^ 64) % D < D := Nat.mod_lt _ hD0
    have hr1' : (high * 2 ^ 64 + low / 2 ^ 64) % D < 2 ^ 64 := lt_trans hr1 hD64
    dsimp only
    rw [join_eq hr1' hl0]
    have hfit2 : (high * 2 ^ 64 + low / 2 ^ 64) % D * 2 ^ 64 + low % 2 ^ 64 < 2 ^ 128 := by
      have := mul_base_lt hr1'; nlinarith
    have hdiv2 : ((high * 2 ^ 64 + low / 2 ^ 64) % D * 2 ^ 64 + low % 2 ^ 64) / 2 ^ 64
        = (high * 2 ^ 64 + low / 2 ^ 64) % D := by
      rw [mul_comm, Nat.mul_add_div (by positivity), Nat.div_eq_of_lt hl0, add_zero]
    rw [divRemU64_eq hfit2 hD64 (by rw [hdiv2]; exact hr1), Res.ok_bind]
    dsimp only
    rw [join_eq (quotient_lt_base hD0 hh hl1) (quotient_lt_base hD0 hr1 hl0),
      (two_digits hD0).1, (two_digits hD0).2]
  · rw [ite_eq_right hsmall]
    obtain ⟨hb1, hb2⟩ := normalize_bounds hD0 hD
    have hb1' : 2 ^ 127 ≤ D * 2 ^ leadingZeros 128 D := by simpa using hb1
    have hshift : leadingZeros 128 D ≤ 128 := Nat.sub_le _ _
    generalize leadingZeros 128 D = s at *
    have hhs : high * 2 ^ s < 2 ^ 128 :=
      lt_of_le_of_lt (Nat.mul_le_mul_right _ hh.le) hb2
    have hpow : 2 ^ (128 - s) * 2 ^ s = 2 ^ 128 := by rw [← pow_add]; congr 1; omega
    have hsplit : low * 2 ^ s = low / 2 ^ (128 - s) * 2 ^ 128 + shl 128 low s := by
      unfold shl
      have : low * 2 ^ s / 2 ^ 128 = low / 2 ^ (128 - s) := by
        rw [← hpow, Nat.mul_div_mul_right _ _ (by positivity)]
      rw [← this]; exact (Nat.div_add_mod' _ _).symm
    have hcarry : low / 2 ^ (128 - s) < 2 ^ s := by
      rw [Nat.div_lt_iff_lt_mul (by positivity), mul_comm, hpow]; exact hlow
    have hupper : (if s = 0 then high else shl 128 high s ||| low / 2 ^ (128 - s))
        = high * 2 ^ s + low / 2 ^ (128 - s) := by
      by_cases hs : s = 0
      · subst hs
        rw [ite_eq_left rfl, Nat.div_eq_of_lt (by simpa using hlow)]; simp
      · rw [ite_eq_right hs, shl_of_lt hhs, or_shift_eq_add hcarry]
    have hltv : high * 2 ^ s + low / 2 ^ (128 - s) < D * 2 ^ s := by
      calc high * 2 ^ s + low / 2 ^ (128 - s) < high * 2 ^ s + 2 ^ s := by omega
        _ = (high + 1) * 2 ^ s := by ring
        _ ≤ D * 2 ^ s := Nat.mul_le_mul_right _ hh
    have hL : shl 128 low s < 2 ^ 128 := Nat.mod_lt _ (by positivity)
    have hLm : shl 128 low s / 2 ^ 64 % 2 ^ 64 = shl 128 low s / 2 ^ 64 :=
      Nat.mod_eq_of_lt (by omega)
    have hL1 : shl 128 low s / 2 ^ 64 < 2 ^ 64 := by omega
    have hL0 : shl 128 low s % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
    have hD0' : 0 < D * 2 ^ s := by positivity
    rw [hupper, shl_of_lt hb2, hLm, divRemDigit_eq hb1' hb2 hltv hL1, Res.ok_bind]
    generalize hH : high * 2 ^ s + low / 2 ^ (128 - s) = H at *
    generalize hLL : shl 128 low s = L at *
    have hr1 : (H * 2 ^ 64 + L / 2 ^ 64) % (D * 2 ^ s) < D * 2 ^ s := Nat.mod_lt _ hD0'
    rw [divRemDigit_eq hb1' hb2 hr1 hL0, Res.ok_bind]
    dsimp only
    rw [join_eq (quotient_lt_base hD0' hltv hL1) (quotient_lt_base hD0' hr1 hL0),
      ← (two_digits (u := H) (l := L) hD0').1, ← (two_digits (u := H) (l := L) hD0').2]
    have hdividend : H * 2 ^ 128 + L = (high * 2 ^ 128 + low) * 2 ^ s := by
      rw [← hH, ← hLL]
      have := hsplit
      rw [← hLL] at this
      nlinarith [this]
    rw [hdividend, Nat.mul_div_mul_right _ _ (by positivity), Nat.mul_mod_mul_right,
      Nat.mul_div_cancel _ (by positivity)]

/-! ## `mul_div_rem_u128` -/

/-- `mul_div_rem_u128(value, numerator, denominator)`. -/
def mulDivRem (value numerator denominator : ℕ) : Res (ℕ × ℕ) :=
  require (0 < denominator) >>= fun _ =>
  if value = 0 ∨ numerator = 0 then .ok (0, 0)
  else if value ≤ 2 ^ 64 - 1 ∧ numerator ≤ 2 ^ 64 - 1 then
    wideningMul value numerator >>= fun product => divRemNative product denominator
  else
    fullProduct value numerator >>= fun p =>
    if p.1 = 0 then divRemNative p.2 denominator
    else require (p.1 < denominator) >>= fun _ => divRemWide p.1 p.2 denominator

/-- **`mul_div_rem_u128` returns the exact quotient and remainder** when the quotient fits
`u128` and an error otherwise; it never panics. -/
theorem mulDivRem_eq {v n d : ℕ} (hv : v < 2 ^ 128) (hn : n < 2 ^ 128) (hd0 : 0 < d)
    (hd : d < 2 ^ 128) : mulDivRem v n d = exactQuotient (v * n) d := by
  unfold mulDivRem
  rw [require_of hd0, Res.ok_bind]
  by_cases h0 : v = 0 ∨ n = 0
  · have : v * n = 0 := by rcases h0 with h | h <;> simp [h]
    rw [ite_eq_left h0, this]; unfold exactQuotient
    rw [Nat.zero_div, Nat.zero_mod, ite_eq_left (by positivity)]
  rw [ite_eq_right h0]
  have narrow : v * n < 2 ^ 128 → divRemNative (v * n) d = exactQuotient (v * n) d := by
    intro h; unfold exactQuotient
    rw [divRemNative_eq h hd0 hd, ite_eq_left (lt_of_le_of_lt (Nat.div_le_self _ _) h)]
  by_cases h1 : v ≤ 2 ^ 64 - 1 ∧ n ≤ 2 ^ 64 - 1
  · have hv64 : v < 2 ^ 64 := by omega
    have hn64 : n < 2 ^ 64 := by omega
    rw [ite_eq_left h1, wideningMul_eq hv64 hn64, Res.ok_bind, narrow (limb_mul_lt hv64 hn64)]
  rw [ite_eq_right h1, fullProduct_eq hv hn, Res.ok_bind]
  dsimp only
  have hP := Nat.div_add_mod' (v * n) (2 ^ 128)
  have hlow : v * n % 2 ^ 128 < 2 ^ 128 := Nat.mod_lt _ (by positivity)
  by_cases h2 : v * n / 2 ^ 128 = 0
  · rw [ite_eq_left h2]
    have hfit : v * n < 2 ^ 128 := by omega
    rw [Nat.mod_eq_of_lt hfit, narrow hfit]
  rw [ite_eq_right h2]
  have hiff : v * n / d < 2 ^ 128 ↔ v * n / 2 ^ 128 < d := by
    rw [Nat.div_lt_iff_lt_mul hd0, Nat.div_lt_iff_lt_mul (by positivity), Nat.mul_comm (2 ^ 128) d]
  by_cases h3 : v * n / 2 ^ 128 < d
  · rw [require_of h3, Res.ok_bind, divRemWide_eq hlow hd h3, hP]
    unfold exactQuotient; rw [ite_eq_left (hiff.2 h3)]
  · unfold require; rw [ite_eq_right h3]
    unfold exactQuotient; rw [ite_eq_right (mt hiff.1 h3)]; rfl

/-- The rewritten `mul_div_rem_u128` agrees with the model of the code it replaced
(`Dusk.mulDivRem`, with its bit-by-bit loop) on every triple of `u128` values. -/
theorem mulDivRem_eq_old {v n d : ℕ} (hv : v < 2 ^ 128) (hn : n < 2 ^ 128)
    (hd : d < 2 ^ 128) : mulDivRem v n d = Dusk.mulDivRem v n d := by
  rcases Nat.eq_zero_or_pos d with rfl | hd0
  · unfold mulDivRem Dusk.mulDivRem require; simp
  · rw [mulDivRem_eq hv hn hd0 hd, Dusk.mulDivRem_eq hn hd0 hd]

/-! ## `ratio_lte_full_width` -/

/-- `ratio_lte_full_width`. The wide path compares `(high, low)` tuples, which Rust orders
lexicographically. -/
def ratioLte (ln ld rn rd : ℕ) : Res Bool :=
  require (0 < ld ∧ 0 < rd) >>= fun _ =>
  if ln ≤ 2 ^ 64 - 1 ∧ ld ≤ 2 ^ 64 - 1 ∧ rn ≤ 2 ^ 64 - 1 ∧ rd ≤ 2 ^ 64 - 1 then
    wideningMul ln rd >>= fun a => wideningMul rn ld >>= fun b => .ok (decide (a ≤ b))
  else
    fullProduct ln rd >>= fun a => fullProduct rn ld >>= fun b =>
    .ok (decide (a.1 < b.1 ∨ a.1 = b.1 ∧ a.2 ≤ b.2))

/-- High and low halves order like the numbers. -/
theorem halves_le {x y B : ℕ} (hB : 0 < B) :
    (x / B < y / B ∨ x / B = y / B ∧ x % B ≤ y % B) ↔ x ≤ y := by
  have ex := Nat.div_add_mod' x B
  have ey := Nat.div_add_mod' y B
  have rx := Nat.mod_lt x hB
  have ry := Nat.mod_lt y hB
  constructor
  · rintro (h | ⟨h, h'⟩)
    · have : (x / B + 1) * B ≤ y / B * B := Nat.mul_le_mul_right _ h
      rw [add_mul, one_mul] at this; omega
    · rw [← ex, ← ey, h]; omega
  · intro h
    rcases lt_trichotomy (x / B) (y / B) with h1 | h1 | h1
    · exact Or.inl h1
    · refine Or.inr ⟨h1, ?_⟩; rw [← ex, ← ey, h1] at h; omega
    · exfalso
      have : (y / B + 1) * B ≤ x / B * B := Nat.mul_le_mul_right _ h1
      rw [add_mul, one_mul] at this; omega

/-- **`ratio_lte_full_width` decides `ln / ld ≤ rn / rd` exactly** for all `u128` operands
with nonzero denominators, although the cross products need 256 bits. -/
theorem ratioLte_eq {ln ld rn rd : ℕ} (h1 : ln < 2 ^ 128) (h2 : ld < 2 ^ 128) (h3 : rn < 2 ^ 128)
    (h4 : rd < 2 ^ 128) (hl : 0 < ld) (hr : 0 < rd) :
    ratioLte ln ld rn rd = .ok (decide (ln * rd ≤ rn * ld)) := by
  unfold ratioLte
  rw [require_of ⟨hl, hr⟩, Res.ok_bind]
  by_cases hs : ln ≤ 2 ^ 64 - 1 ∧ ld ≤ 2 ^ 64 - 1 ∧ rn ≤ 2 ^ 64 - 1 ∧ rd ≤ 2 ^ 64 - 1
  · obtain ⟨a, b, c, e⟩ := hs
    rw [ite_eq_left ⟨a, b, c, e⟩, wideningMul_eq (by omega) (by omega), Res.ok_bind,
      wideningMul_eq (by omega) (by omega), Res.ok_bind]
  rw [ite_eq_right hs, fullProduct_eq h1 h4, Res.ok_bind, fullProduct_eq h3 h2, Res.ok_bind]
  dsimp only
  have := halves_le (x := ln * rd) (y := rn * ld) (B := 2 ^ 128) (by positivity)
  simp only [this]

/-! ## `checked_product` and `checked_mul_div` -/

/-- `checked_product(lhs, rhs)`: the Rust `Option` inside `Res`. -/
def checkedProduct (lhs rhs : ℕ) : Res (Option ℕ) :=
  if lhs ≤ 2 ^ 32 - 1 ∧ rhs ≤ 2 ^ 32 - 1 then .ok (some (wmul 64 (lhs % 2 ^ 64) (rhs % 2 ^ 64)))
  else if lhs ≤ 2 ^ 64 - 1 ∧ rhs ≤ 2 ^ 64 - 1 then
    wideningMul lhs rhs >>= fun p => .ok (some p)
  else .ok (if lhs * rhs < 2 ^ 128 then some (lhs * rhs) else none)

/-- **`checked_product` is the exact product, or `None` past `u128`.** The `u64`
`wrapping_mul` of two 32-bit factors never wraps. -/
theorem checkedProduct_eq {a b : ℕ} (ha : a < 2 ^ 128) (hb : b < 2 ^ 128) :
    checkedProduct a b = .ok (if a * b < 2 ^ 128 then some (a * b) else none) := by
  unfold checkedProduct
  by_cases h1 : a ≤ 2 ^ 32 - 1 ∧ b ≤ 2 ^ 32 - 1
  · have ha32 : a < 2 ^ 32 := by omega
    have hb32 : b < 2 ^ 32 := by omega
    have hab : a * b < 2 ^ 64 := by
      calc a * b < 2 ^ 32 * 2 ^ 32 := Nat.mul_lt_mul'' ha32 hb32
        _ = 2 ^ 64 := by rw [← pow_add]
    rw [ite_eq_left h1, ite_eq_left (by omega)]
    unfold wmul
    rw [Nat.mod_eq_of_lt (by omega : a < 2 ^ 64), Nat.mod_eq_of_lt (by omega : b < 2 ^ 64),
      Nat.mod_eq_of_lt hab]
  rw [ite_eq_right h1]
  by_cases h2 : a ≤ 2 ^ 64 - 1 ∧ b ≤ 2 ^ 64 - 1
  · have ha64 : a < 2 ^ 64 := by omega
    have hb64 : b < 2 ^ 64 := by omega
    rw [ite_eq_left h2, wideningMul_eq ha64 hb64, Res.ok_bind,
      ite_eq_left (limb_mul_lt ha64 hb64)]
  rw [ite_eq_right h2]

/-- `checked_mul_div(lhs, rhs, divisor)`. -/
def checkedMulDiv (lhs rhs divisor : ℕ) : Res (Option ℕ) :=
  checkedProduct lhs rhs >>= fun p =>
  match p with
  | none => .ok none
  | some p => divRemNative p divisor >>= fun s => .ok (some s.1)

/-- **`checked_mul_div` is `⌊lhs · rhs / divisor⌋`, or `None` when the product passes
`u128`**, for a nonzero divisor. -/
theorem checkedMulDiv_eq {a b d : ℕ} (ha : a < 2 ^ 128) (hb : b < 2 ^ 128) (hd0 : 0 < d)
    (hd : d < 2 ^ 128) :
    checkedMulDiv a b d = .ok (if a * b < 2 ^ 128 then some (a * b / d) else none) := by
  unfold checkedMulDiv
  rw [checkedProduct_eq ha hb, Res.ok_bind]
  by_cases h : a * b < 2 ^ 128
  · rw [ite_eq_left h, ite_eq_left h]
    dsimp only
    rw [divRemNative_eq h hd0 hd, Res.ok_bind]
  · rw [ite_eq_right h, ite_eq_right h]

/-! ## `rescale_amount` -/

/-- `DECIMAL_SCALES.get(i)`: the powers of ten that fit `u128`. -/
def decimalScale (i : ℕ) : Option ℕ := if i < 39 then some (10 ^ i) else none

/-- `NATIVE_AMOUNTS[i]`: the largest amount whose product with `10 ^ i` fits `u64`, zero
for a power that does not fit `u64` itself. -/
def nativeAmount (i : ℕ) : ℕ := if 10 ^ i ≤ 2 ^ 64 - 1 then (2 ^ 64 - 1) / 10 ^ i else 0

/-- `rescale_amount(amount, from, to, round_up)` with `from = source`, `to = target`. -/
def rescaleAmount (amount source target : ℕ) (up : Bool) : Res ℕ :=
  if amount = 0 ∨ source = target then .ok amount
  else if source < target then
    match decimalScale (target - source) with
    | none => .err
    | some scale =>
      if amount ≤ nativeAmount (target - source) then
        .ok (wmul 64 (amount % 2 ^ 64) (scale % 2 ^ 64))
      else cmul 128 amount scale
  else
    match decimalScale (source - target) with
    | none => .ok (if up then 1 else 0)
    | some scale =>
      divRemNative amount scale >>= fun s => padd 128 s.1 (if up ∧ s.2 ≠ 0 then 1 else 0)

theorem pow_ten_gt {k : ℕ} (hk : 39 ≤ k) : 2 ^ 128 < 10 ^ k :=
  calc 2 ^ 128 < 10 ^ 39 := by norm_num
    _ ≤ 10 ^ k := Nat.pow_le_pow_right (by norm_num) hk

/-- **`rescale_amount` is `Price.rescale`, exactly, whenever that fits `u128`, and `Err`
otherwise.** Raising an amount multiplies it by the power of ten, natively when the
product fits `u64`; lowering it divides with the requested rounding, also for a scale
difference beyond the table, where the quotient is `0` or `1`. It never panics. -/
theorem rescaleAmount_eq {amount source target : ℕ} (up : Bool) (h : amount < 2 ^ 128) :
    rescaleAmount amount source target up
      = if Price.rescale amount source target up < 2 ^ 128 then
          .ok (Price.rescale amount source target up) else .err := by
  unfold rescaleAmount Price.rescale
  by_cases h0 : amount = 0
  · subst h0
    rw [ite_eq_left (Or.inl rfl)]
    have : (if source ≤ target then 0 * 10 ^ (target - source)
        else Price.quotient up 0 (10 ^ (source - target))) = 0 := by
      split
      · simp
      · unfold Price.quotient cdiv; split <;> simp
    rw [this, ite_eq_left (by positivity)]
  by_cases hst : source = target
  · subst hst
    rw [ite_eq_left (Or.inr rfl), ite_eq_left le_rfl, Nat.sub_self, pow_zero, mul_one,
      ite_eq_left h]
  rw [ite_eq_right (by tauto)]
  by_cases hlt : source < target
  · rw [ite_eq_left hlt, ite_eq_left hlt.le]
    unfold decimalScale
    by_cases hk : target - source < 39
    · rw [ite_eq_left hk]
      dsimp only
      by_cases hn : amount ≤ nativeAmount (target - source)
      · rw [ite_eq_left hn]
        unfold nativeAmount at hn
        by_cases hp : 10 ^ (target - source) ≤ 2 ^ 64 - 1
        · rw [ite_eq_left hp] at hn
          have hprod : amount * 10 ^ (target - source) ≤ 2 ^ 64 - 1 :=
            (Nat.le_div_iff_mul_le (by positivity)).1 hn
          have h64 : amount < 2 ^ 64 := by
            have : amount ≤ amount * 10 ^ (target - source) :=
              Nat.le_mul_of_pos_right _ (by positivity)
            omega
          unfold wmul
          rw [Nat.mod_eq_of_lt h64, Nat.mod_eq_of_lt (by omega : 10 ^ (target - source) < 2 ^ 64),
            Nat.mod_eq_of_lt (by omega : amount * 10 ^ (target - source) < 2 ^ 64),
            ite_eq_left (by omega)]
        · rw [ite_eq_right hp] at hn; omega
      · rw [ite_eq_right hn]
        unfold cmul; rfl
    · rw [ite_eq_right hk]
      have : 2 ^ 128 ≤ amount * 10 ^ (target - source) := by
        have := pow_ten_gt (by omega : 39 ≤ target - source)
        have : 10 ^ (target - source) ≤ amount * 10 ^ (target - source) :=
          Nat.le_mul_of_pos_left _ (by omega)
        omega
      rw [ite_eq_right (by omega)]
  · rw [ite_eq_right hlt, ite_eq_right (show ¬ source ≤ target by omega)]
    have hle : Price.quotient up amount (10 ^ (source - target)) ≤ amount := by
      unfold Price.quotient
      split
      · rw [cdiv_le_iff (by positivity)]; exact Nat.le_mul_of_pos_right _ (by positivity)
      · exact Nat.div_le_self _ _
    rw [ite_eq_left (lt_of_le_of_lt hle h)]
    unfold decimalScale
    by_cases hk : source - target < 39
    · rw [ite_eq_left hk]
      dsimp only
      have hs : 10 ^ (source - target) < 2 ^ 128 :=
        calc 10 ^ (source - target) ≤ 10 ^ 38 := Nat.pow_le_pow_right (by norm_num) (by omega)
          _ < 2 ^ 128 := by norm_num
      rw [divRemNative_eq h (by positivity) hs, Res.ok_bind]
      have hq : amount / 10 ^ (source - target) + 1 < 2 ^ 128 := by
        have h10 : 10 ≤ 10 ^ (source - target) :=
          calc 10 = 10 ^ 1 := by norm_num
            _ ≤ 10 ^ (source - target) := Nat.pow_le_pow_right (by norm_num) (by omega)
        have : amount / 10 ^ (source - target) ≤ amount / 10 := Nat.div_le_div_left h10 (by norm_num)
        omega
      rw [padd_ok (by split <;> omega)]
      unfold Price.quotient cdiv
      cases up <;> simp
    · rw [ite_eq_right hk]
      dsimp only
      have hbig := pow_ten_gt (by omega : 39 ≤ source - target)
      unfold Price.quotient cdiv
      rw [Nat.div_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]
      cases up <;> simp [h0]

/-! ## `distribute_growth_q64` -/

/-- `distribute_growth_q64(amount, supply, prior_remainder_scaled)`. -/
def distributeGrowth (amount supply prior : ℕ) : Res (ℕ × ℕ) :=
  require (0 < supply) >>= fun _ =>
  divRemNative (shl 128 amount 64 ||| prior) supply >>= fun s =>
  (if s.2 < 2 ^ 64 then .ok s.2 else .err) >>= fun r =>
  .ok (s.1, r)

/-- **`distribute_growth_q64` is `Growth.distribute`** for all `u64` inputs and a nonzero
supply, so `Growth.distribute_exact` and the funding bounds built on it hold for the new
code. The `u64` narrowing of the remainder never fails. -/
theorem distributeGrowth_eq {amount supply prior : ℕ} (ha : amount < 2 ^ 64)
    (hs : supply < 2 ^ 64) (hp : prior < 2 ^ 64) :
    distributeGrowth amount supply prior
      = if supply = 0 then .err else .ok (Growth.distribute amount supply prior) := by
  by_cases h0 : supply = 0
  · subst h0
    rw [ite_eq_left rfl]
    unfold distributeGrowth require
    rw [ite_eq_right (lt_irrefl 0)]
    rfl
  have h0' : 0 < supply := Nat.pos_of_ne_zero h0
  have key : divRemNative (shl 128 amount 64 ||| prior) supply
      = .ok (Growth.distribute amount supply prior) := by
    rw [shl_of_lt (mul_base_lt ha), or_shift_eq_add hp,
      divRemNative_eq (Growth.distribute_fits ha hp) h0' (by omega)]
    rfl
  have hr : (Growth.distribute amount supply prior).2 < 2 ^ 64 :=
    lt_trans (Growth.distribute_remainder_lt h0') hs
  unfold distributeGrowth
  rw [ite_eq_right h0, require_of h0', Res.ok_bind, key, Res.ok_bind]
  generalize Growth.distribute amount supply prior = g at *
  obtain ⟨q, r⟩ := g
  simp only at hr ⊢
  rw [ite_eq_left hr, Res.ok_bind]

end Limb

end Dusk
