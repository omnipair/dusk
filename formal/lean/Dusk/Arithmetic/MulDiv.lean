import Dusk.Arithmetic.Division

/-!
# `mul_div_rem_u128`, `mul_div_ceil_u128` and `ratio_lte_full_width`

`mulDivRem_eq` is a complete specification of the four-path multiply and
divide: it returns the exact quotient and remainder whenever the quotient fits
`u128`, errors otherwise, and never panics.
-/

namespace Dusk

/-! ## The bitwise path -/

/-- `if r >= d - a { r -= d - a; 1 } else { r += a; 0 }`: modular addition
that never forms `r + a`. Returns the new remainder and the carry. -/
def addMod (r a d : ℕ) : Res (ℕ × ℕ) :=
  psub d a >>= fun gap =>
  if gap ≤ r then psub r gap >>= fun r => .ok (r, 1)
  else padd 128 r a >>= fun r => .ok (r, 0)

theorem addMod_eq {r a d : ℕ} (hr : r < d) (ha : a < d) (hd : d < 2 ^ 128) :
    addMod r a d = .ok ((r + a) % d, (r + a) / d) := by
  unfold addMod
  rw [psub_ok ha.le, Res.ok_bind]
  by_cases h : d - a ≤ r
  · have h1 : (r + a) / d = 1 := by
      rw [Nat.div_eq_iff (by omega)]; omega
    have h2 : (r + a) % d = r - (d - a) := by
      rw [Nat.mod_eq_sub_mod (by omega), Nat.mod_eq_of_lt (by omega)]; omega
    rw [ite_eq_left h, psub_ok h, Res.ok_bind, h1, h2]
  · rw [ite_eq_right h, padd_ok (by omega), Res.ok_bind, Nat.mod_eq_of_lt (by omega),
      Nat.div_eq_of_lt (by omega)]

/-- One pass of the bit loop: double, then add the addend if the bit is set. -/
def mulDivStep (bit addend d q r : ℕ) : Res (ℕ × ℕ) :=
  addMod r r d >>= fun s =>
  cmul 128 q 2 >>= fun q =>
  cadd 128 q s.2 >>= fun q =>
  if bit = 1 then
    addMod s.1 addend d >>= fun t =>
    cadd 128 q t.2 >>= fun q => .ok (q, t.1)
  else .ok (q, s.1)

/-- `for bit in (0..k).rev() { .. }`. -/
def mulDivLoop (numerator addend d : ℕ) : ℕ → ℕ → ℕ → Res (ℕ × ℕ)
  | 0, q, r => .ok (q, r)
  | k + 1, q, r =>
    mulDivStep (numerator / 2 ^ k % 2) addend d q r >>= fun s =>
    mulDivLoop numerator addend d k s.1 s.2

/-- The outcome `mul_div_rem_u128` should have for the exact product `p`. -/
def exactQuotient (p d : ℕ) : Res (ℕ × ℕ) :=
  if p / d < 2 ^ 128 then .ok (p / d, p % d) else .err

theorem div_mod_unique' {p d q r : ℕ} (hr : r < d) (h : q * d + r = p) :
    p / d = q ∧ p % d = r := by
  subst h
  constructor
  · rw [mul_comm, Nat.mul_add_div (by omega), Nat.div_eq_of_lt hr, add_zero]
  · rw [mul_comm, Nat.mul_add_mod, Nat.mod_eq_of_lt hr]

/-- One step keeps `q * d + r` equal to the running product, or reports that
its quotient no longer fits. -/
theorem mulDivStep_eq {bit addend d q r : ℕ} (hb : bit < 2) (hr : r < d) (ha : addend < d)
    (hd : d < 2 ^ 128) :
    mulDivStep bit addend d q r = exactQuotient (2 * (q * d + r) + bit * addend) d := by
  have hd0 : 0 < d := by omega
  have e1 := Nat.div_add_mod' (r + r) d
  have hm1 := Nat.mod_lt (r + r) hd0
  unfold mulDivStep
  rw [addMod_eq hr hr hd, Res.ok_bind]
  dsimp only
  generalize (r + r) / d = c1 at *
  generalize (r + r) % d = r1 at *
  -- Doubling: exact, or an error because the final quotient is larger still.
  by_cases h1 : q * 2 + c1 < 2 ^ 128
  · rw [cmul_ok (by omega), Res.ok_bind, cadd_ok h1, Res.ok_bind]
    rcases (by omega : bit = 0 ∨ bit = 1) with rfl | rfl
    · rw [ite_eq_right (by norm_num)]
      have := div_mod_unique' (p := 2 * (q * d + r) + 0 * addend) (q := q * 2 + c1) hm1
        (by rw [add_mul, add_assoc, e1]; ring)
      unfold exactQuotient
      rw [this.1, this.2, ite_eq_left h1]
    · have e2 := Nat.div_add_mod' (r1 + addend) d
      have hm2 := Nat.mod_lt (r1 + addend) hd0
      rw [ite_eq_left rfl, addMod_eq hm1 ha hd, Res.ok_bind]
      dsimp only
      generalize (r1 + addend) / d = c2 at *
      generalize (r1 + addend) % d = r2 at *
      have := div_mod_unique' (p := 2 * (q * d + r) + 1 * addend) (q := q * 2 + c1 + c2) hm2
        (by rw [add_mul, add_assoc, e2, add_mul, add_assoc, ← add_assoc (c1 * d), e1]; ring)
      unfold exactQuotient
      rw [this.1, this.2]
      by_cases h2 : q * 2 + c1 + c2 < 2 ^ 128
      · rw [cadd_ok h2, Res.ok_bind, ite_eq_left h2]
      · rw [cadd_err h2, ite_eq_right h2]; rfl
  · have hbig : ¬ (2 * (q * d + r) + bit * addend) / d < 2 ^ 128 := by
      rw [not_lt] at *
      refine le_trans h1 ((Nat.le_div_iff_mul_le hd0).2 ?_)
      calc (q * 2 + c1) * d ≤ q * 2 * d + (c1 * d + r1) := by rw [add_mul]; omega
        _ = 2 * (q * d + r) := by rw [e1]; ring
        _ ≤ _ := Nat.le_add_right _ _
    unfold exactQuotient
    rw [ite_eq_right hbig]
    by_cases h2 : q * 2 < 2 ^ 128
    · rw [cmul_ok h2, Res.ok_bind, cadd_err h1]; rfl
    · rw [cmul_err h2]; rfl

theorem mulDivLoop_eq {numerator addend d : ℕ} (ha : addend < d) (hd : d < 2 ^ 128) :
    ∀ (k q r : ℕ), r < d → q < 2 ^ 128 → q * d + r = addend * (numerator / 2 ^ k) →
      mulDivLoop numerator addend d k q r = exactQuotient (addend * numerator) d := by
  intro k
  induction k with
  | zero =>
    intro q r hr hq h
    rw [pow_zero, Nat.div_one] at h
    obtain ⟨h1, h2⟩ := div_mod_unique' hr h
    unfold mulDivLoop exactQuotient
    rw [h1, h2, ite_eq_left hq]
  | succ k ih =>
    intro q r hr hq h
    have hd0 : 0 < d := by omega
    have hbit : numerator / 2 ^ k = 2 * (numerator / 2 ^ (k + 1)) + numerator / 2 ^ k % 2 := by
      rw [pow_succ, ← Nat.div_div_eq_div_mul]; omega
    have hstep : 2 * (q * d + r) + numerator / 2 ^ k % 2 * addend
        = addend * (numerator / 2 ^ k) := by
      conv_rhs => rw [hbit]
      rw [h]; ring
    unfold mulDivLoop
    rw [mulDivStep_eq (Nat.mod_lt _ (by norm_num)) hr ha hd, hstep]
    by_cases hfit : addend * (numerator / 2 ^ k) / d < 2 ^ 128
    · unfold exactQuotient
      rw [ite_eq_left hfit, Res.ok_bind]
      exact ih _ _ (Nat.mod_lt _ hd0) hfit (Nat.div_add_mod' _ _)
    · have hmono : addend * (numerator / 2 ^ k) / d ≤ addend * numerator / d :=
        Nat.div_le_div_right (Nat.mul_le_mul_left _ (Nat.div_le_self _ _))
      unfold exactQuotient
      rw [ite_eq_right hfit, ite_eq_right (by omega)]; rfl

/-! ## The whole function -/

/-- `mul_div_rem_u128`. -/
def mulDivRem (value numerator denominator : ℕ) : Res (ℕ × ℕ) :=
  require (0 < denominator) >>= fun _ =>
  if value = 0 ∨ numerator = 0 then .ok (0, 0)
  else if value < 2 ^ 64 ∧ numerator < 2 ^ 64 then
    wideningMul value numerator >>= fun product => divRemNative product denominator
  else if value * numerator < 2 ^ 128 then divRemNative (value * numerator) denominator
  else
    cmul 128 (value / denominator) numerator >>= fun baseQuotient =>
    (if value % denominator * numerator < 2 ^ 128 then
      divRemNative (value % denominator * numerator) denominator
    else
      mulDivLoop numerator (value % denominator) denominator
        (128 - leadingZeros 128 numerator) 0 0) >>= fun s =>
    cadd 128 baseQuotient s.1 >>= fun quotient => .ok (quotient, s.2)

/-- `mul_div_rem_u128` returns the exact quotient and remainder when the
quotient fits `u128` and an error otherwise. It never panics and never returns
a wrong value. -/
theorem mulDivRem_eq {v n d : ℕ} (hn : n < 2 ^ 128) (hd0 : 0 < d)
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
    rw [divRemNative_eq hd0, ite_eq_left (lt_of_le_of_lt (Nat.div_le_self _ _) h)]
  by_cases h1 : v < 2 ^ 64 ∧ n < 2 ^ 64
  · have hp : v * n < 2 ^ 128 := by
      calc v * n < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' h1.1 h1.2
        _ = 2 ^ 128 := by rw [← pow_add]
    rw [ite_eq_left h1, wideningMul_eq h1.1 h1.2, Res.ok_bind, narrow hp]
  rw [ite_eq_right h1]
  by_cases h2 : v * n < 2 ^ 128
  · rw [ite_eq_left h2, narrow h2]
  rw [ite_eq_right h2]
  -- Split `v = whole * d + addend`; the whole part is exact.
  have hsplit := Nat.div_add_mod' v d
  have hadd := Nat.mod_lt v hd0
  generalize v / d = whole at *
  generalize v % d = addend at *
  have hvn : v * n = whole * n * d + addend * n := by rw [← hsplit]; ring
  have hq : v * n / d = whole * n + addend * n / d := by
    rw [hvn, mul_comm (whole * n), Nat.mul_add_div hd0]
  have hr : v * n % d = addend * n % d := by
    rw [hvn, mul_comm (whole * n), Nat.mul_add_mod]
  have hrest : (if addend * n < 2 ^ 128 then divRemNative (addend * n) d
      else mulDivLoop n addend d (128 - leadingZeros 128 n) 0 0) = exactQuotient (addend * n) d := by
    by_cases h3 : addend * n < 2 ^ 128
    · rw [ite_eq_left h3, divRemNative_eq hd0]; unfold exactQuotient
      rw [ite_eq_left (lt_of_le_of_lt (Nat.div_le_self _ _) h3)]
    · rw [ite_eq_right h3]
      refine mulDivLoop_eq hadd hd _ 0 0 hd0 (by positivity) ?_
      have hsize : Nat.size n ≤ 128 := Nat.size_le.2 hn
      have : 128 - leadingZeros 128 n = Nat.size n := by unfold leadingZeros; omega
      rw [this, Nat.div_eq_of_lt (Nat.lt_size_self n)]; simp
  rw [hrest]
  unfold exactQuotient
  rw [hq, hr]
  by_cases h4 : whole * n < 2 ^ 128
  · rw [cmul_ok h4, Res.ok_bind]
    by_cases h5 : addend * n / d < 2 ^ 128
    · rw [ite_eq_left h5, Res.ok_bind]
      dsimp only
      by_cases h6 : whole * n + addend * n / d < 2 ^ 128
      · rw [cadd_ok h6, Res.ok_bind, ite_eq_left h6]
      · rw [cadd_err h6, ite_eq_right h6]; rfl
    · rw [ite_eq_right h5, ite_eq_right (by omega)]; rfl
  · have h7 : ¬ whole * n + addend * n / d < 2 ^ 128 :=
      fun h => h4 (lt_of_le_of_lt (Nat.le_add_right _ _) h)
    rw [cmul_err h4, Res.err_bind, ite_eq_right h7]

/-- `mul_div_u128`. -/
def mulDiv (v n d : ℕ) : Res ℕ := mulDivRem v n d >>= fun s => .ok s.1

/-- `mul_div_ceil_u128`. -/
def mulDivCeil (v n d : ℕ) : Res ℕ :=
  mulDivRem v n d >>= fun s => cadd 128 s.1 (if s.2 = 0 then 0 else 1)

/-- Rounded-up division, `⌈p / d⌉`. -/
def cdiv (p d : ℕ) : ℕ := p / d + if p % d = 0 then 0 else 1

theorem cdiv_le_iff {p d q : ℕ} (hd : 0 < d) : cdiv p d ≤ q ↔ p ≤ q * d := by
  unfold cdiv
  have h := Nat.div_add_mod' p d
  have hr := Nat.mod_lt p hd
  generalize p / d = a at *
  generalize p % d = r at *
  constructor
  · intro hle
    by_cases h0 : r = 0
    · rw [ite_eq_left h0] at hle
      calc p = a * d := by omega
        _ ≤ q * d := Nat.mul_le_mul_right _ (by omega)
    · rw [ite_eq_right h0] at hle
      calc p ≤ (a + 1) * d := by rw [add_mul]; omega
        _ ≤ q * d := Nat.mul_le_mul_right _ hle
  · intro hle
    by_contra hcon
    rw [not_le] at hcon
    by_cases h0 : r = 0
    · rw [ite_eq_left h0] at hcon
      have : (q + 1) * d ≤ a * d := Nat.mul_le_mul_right _ (by omega)
      rw [add_mul] at this; omega
    · rw [ite_eq_right h0] at hcon
      have : q * d ≤ a * d := Nat.mul_le_mul_right _ (by omega)
      omega

theorem mulDiv_eq {v n d : ℕ} (hn : n < 2 ^ 128) (hd0 : 0 < d)
    (hd : d < 2 ^ 128) :
    mulDiv v n d = if v * n / d < 2 ^ 128 then .ok (v * n / d) else .err := by
  unfold mulDiv; rw [mulDivRem_eq hn hd0 hd]; unfold exactQuotient; split <;> rfl

/-- `mul_div_ceil_u128` returns the exact ceiling when it fits `u128`. -/
theorem mulDivCeil_eq {v n d : ℕ} (hn : n < 2 ^ 128) (hd0 : 0 < d)
    (hd : d < 2 ^ 128) :
    mulDivCeil v n d = if cdiv (v * n) d < 2 ^ 128 then .ok (cdiv (v * n) d) else .err := by
  unfold mulDivCeil; rw [mulDivRem_eq hn hd0 hd]
  unfold exactQuotient cdiv
  by_cases h : v * n / d < 2 ^ 128
  · rw [ite_eq_left h, Res.ok_bind]; rfl
  · rw [ite_eq_right h, ite_eq_right (by omega)]; rfl

/-! ## `ratio_lte_full_width` -/

/-- The Euclidean comparison loop. Division by zero panics, as in Rust. -/
def ratioLteLoop (reversed : Bool) (leftN leftD rightN rightD : ℕ) : Res Bool :=
  if _h : leftD = 0 ∨ rightD = 0 then .panic
  else if leftN / leftD ≠ rightN / rightD then
    .ok (if reversed then decide (rightN / rightD < leftN / leftD)
      else decide (leftN / leftD < rightN / rightD))
  else if leftN % leftD = 0 ∧ rightN % rightD = 0 then .ok true
  else if leftN % leftD = 0 then .ok (!reversed)
  else if rightN % rightD = 0 then .ok reversed
  else ratioLteLoop (!reversed) leftD (leftN % leftD) rightD (rightN % rightD)
termination_by leftD
decreasing_by exact Nat.mod_lt _ (by omega)

/-- `ratio_lte_full_width`. -/
def ratioLte (leftN leftD rightN rightD : ℕ) : Res Bool :=
  require (0 < leftD ∧ 0 < rightD) >>= fun _ =>
  if leftN < 2 ^ 64 ∧ leftD < 2 ^ 64 ∧ rightN < 2 ^ 64 ∧ rightD < 2 ^ 64 then
    wideningMul leftN rightD >>= fun left =>
    wideningMul rightN leftD >>= fun right => .ok (decide (left ≤ right))
  else if leftN * rightD < 2 ^ 128 ∧ rightN * leftD < 2 ^ 128 then
    .ok (decide (leftN * rightD ≤ rightN * leftD))
  else ratioLteLoop false leftN leftD rightN rightD

/-- Comparing `a / b` with `c / d` when the whole parts agree is comparing the
fractional parts. -/
theorem frac_compare {ln ld rn rd : ℕ} (h : ln / ld = rn / rd) :
    ln * rd ≤ rn * ld ↔ (ln % ld) * rd ≤ (rn % rd) * ld := by
  have e1 := Nat.div_add_mod' ln ld
  have e2 := Nat.div_add_mod' rn rd
  rw [← h] at e2
  generalize ln / ld = w at *
  generalize ln % ld = lr at *
  generalize rn % rd = rr at *
  subst e1 e2
  constructor <;> intro hle <;> nlinarith

theorem whole_compare {ln ld rn rd : ℕ} (hl : 0 < ld) (hr : 0 < rd) (h : ln / ld < rn / rd) :
    ln * rd < rn * ld := by
  have h1 : ln < (ln / ld + 1) * ld := by
    have := Nat.div_add_mod' ln ld
    have := Nat.mod_lt ln hl
    rw [add_mul]; omega
  have h2 : rn / rd * rd ≤ rn := Nat.div_mul_le_self _ _
  calc ln * rd < (ln / ld + 1) * ld * rd := Nat.mul_lt_mul_of_pos_right h1 hr
    _ ≤ rn / rd * ld * rd := Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ h)
    _ = rn / rd * rd * ld := by ring
    _ ≤ rn * ld := Nat.mul_le_mul_right _ h2

theorem ratioLteLoop_eq : ∀ (leftD leftN rightN rightD : ℕ) (reversed : Bool),
    0 < leftD → 0 < rightD →
    ratioLteLoop reversed leftN leftD rightN rightD
      = .ok (if reversed then decide (rightN * leftD ≤ leftN * rightD)
        else decide (leftN * rightD ≤ rightN * leftD)) := by
  intro leftD
  induction leftD using Nat.strong_induction_on with
  | _ leftD ih =>
    intro leftN rightN rightD reversed hl hr
    unfold ratioLteLoop
    rw [dite_eq_right (by omega)]
    by_cases hw : leftN / leftD = rightN / rightD
    · rw [ite_eq_right (not_not.2 hw)]
      have fc := frac_compare hw
      have fc' := frac_compare hw.symm
      have hlm := Nat.mod_lt leftN hl
      have hrm := Nat.mod_lt rightN hr
      by_cases h0 : leftN % leftD = 0
      · by_cases h1 : rightN % rightD = 0
        · rw [ite_eq_left ⟨h0, h1⟩]
          rw [h0, h1] at fc fc'
          have a : leftN * rightD ≤ rightN * leftD := fc.2 (by simp)
          have b : rightN * leftD ≤ leftN * rightD := fc'.2 (by simp)
          cases reversed <;> simp [a, b]
        · rw [ite_eq_right (by tauto), ite_eq_left h0]
          rw [h0] at fc fc'
          have a : leftN * rightD ≤ rightN * leftD := fc.2 (by simp)
          have b : ¬ rightN * leftD ≤ leftN * rightD := by
            rw [fc', not_le, Nat.zero_mul]; exact Nat.mul_pos (Nat.pos_of_ne_zero h1) hl
          cases reversed <;> simp [a, b]
      · rw [ite_eq_right (by tauto), ite_eq_right h0]
        by_cases h1 : rightN % rightD = 0
        · rw [ite_eq_left h1]
          rw [h1] at fc fc'
          have a : rightN * leftD ≤ leftN * rightD := fc'.2 (by simp)
          have b : ¬ leftN * rightD ≤ rightN * leftD := by
            rw [fc, not_le, Nat.zero_mul]; exact Nat.mul_pos (Nat.pos_of_ne_zero h0) hr
          cases reversed <;> simp [a, b]
        · rw [ite_eq_right h1, ih _ hlm _ _ _ _ (Nat.pos_of_ne_zero h0) (Nat.pos_of_ne_zero h1)]
          -- Both fractions are inverted, so the comparison flips.
          have a : rightD * (leftN % leftD) ≤ leftD * (rightN % rightD)
              ↔ leftN * rightD ≤ rightN * leftD := by
            rw [fc, mul_comm rightD, mul_comm leftD]
          have b : leftD * (rightN % rightD) ≤ rightD * (leftN % leftD)
              ↔ rightN * leftD ≤ leftN * rightD := by
            rw [fc', mul_comm rightD, mul_comm leftD]
          cases reversed <;> simp [a, b]
    · rw [ite_eq_left hw]
      rcases Nat.lt_or_gt_of_ne hw with h | h
      · have a := whole_compare hl hr h
        cases reversed <;> simp [h, not_lt.2 h.le, a.le, not_le.2 a]
      · have a := whole_compare hr hl h
        cases reversed <;> simp [h, not_lt.2 h.le, a.le, not_le.2 a]

/-- `ratio_lte_full_width` decides `leftN / leftD ≤ rightN / rightD` exactly,
although the cross products may need 256 bits. -/
theorem ratioLte_eq {leftN leftD rightN rightD : ℕ} (hl : 0 < leftD) (hr : 0 < rightD) :
    ratioLte leftN leftD rightN rightD = .ok (decide (leftN * rightD ≤ rightN * leftD)) := by
  unfold ratioLte
  rw [require_of ⟨hl, hr⟩, Res.ok_bind]
  by_cases h1 : leftN < 2 ^ 64 ∧ leftD < 2 ^ 64 ∧ rightN < 2 ^ 64 ∧ rightD < 2 ^ 64
  · rw [ite_eq_left h1, wideningMul_eq h1.1 h1.2.2.2, Res.ok_bind,
      wideningMul_eq h1.2.2.1 h1.2.1, Res.ok_bind]
  rw [ite_eq_right h1]
  by_cases h2 : leftN * rightD < 2 ^ 128 ∧ rightN * leftD < 2 ^ 128
  · rw [ite_eq_left h2]
  rw [ite_eq_right h2, ratioLteLoop_eq _ _ _ _ _ hl hr]
  rfl

end Dusk
