import Dusk.Arithmetic.Native
import Mathlib.Data.Nat.Size

/-!
# `div_rem_native`

Knuth's two-digit division, base `2 ^ 32`. The digit loop is shown to land on
the true quotient digit, and the three wrapping operations after it to cancel
exactly.
-/

namespace Dusk

/-! ## The digit loop -/

/-- `q >= BASE || q * v0 > BASE * r + next`. -/
def digitTest (v0 next q r : ℕ) : Res Bool :=
  if 2 ^ 32 ≤ q then .ok true else do
    let lhs ← pmul 64 q v0
    let shifted ← pmul 64 (2 ^ 32) r
    let rhs ← padd 64 shifted next
    pure (decide (rhs < lhs))

/-- `while <test> { q -= 1; r += v1; if r >= BASE { break } }`. Running out of
fuel is reported as a panic, so a proof that the result is `ok` also proves the
loop ends. -/
def digitLoop (v1 v0 next : ℕ) : ℕ → ℕ → ℕ → Res ℕ
  | 0, _, _ => .panic
  | fuel + 1, q, r =>
    digitTest v0 next q r >>= fun again =>
    if again then
      psub q 1 >>= fun q =>
      padd 64 r v1 >>= fun r =>
      if 2 ^ 32 ≤ r then .ok q else digitLoop v1 v0 next fuel q r
    else .ok q

/-- The `digit` closure. -/
def digit (v1 v0 upper next : ℕ) : Res ℕ := do
  let q ← pdiv upper v1
  let r ← pmod upper v1
  digitLoop v1 v0 next 3 q r

section Digit

variable {B v1 v0 upper next : ℕ}

/-- An estimate that fails the loop test is above the true digit. -/
theorem digit_too_big {q r : ℕ} (hinv : q * v1 + r = upper) (h : B * r + next < q * v0) :
    upper * B + next < q * (v1 * B + v0) := by
  subst hinv; nlinarith

/-- An estimate that passes the loop test is not above the true digit. -/
theorem digit_not_big {q r : ℕ} (hinv : q * v1 + r = upper) (h : q * v0 ≤ B * r + next) :
    q * (v1 * B + v0) ≤ upper * B + next := by
  subst hinv; nlinarith

theorem true_digit_lt (hv : 0 < v1 * B + v0) (hu : upper < v1 * B + v0) (hn : next < B) :
    (upper * B + next) / (v1 * B + v0) < B := by
  rw [Nat.div_lt_iff_lt_mul hv]
  calc upper * B + next < upper * B + B := by omega
    _ = (upper + 1) * B := by ring
    _ ≤ (v1 * B + v0) * B := Nat.mul_le_mul_right _ hu
    _ = B * (v1 * B + v0) := by ring

end Digit

/-- The loop test is evaluated without overflow. -/
theorem digitTest_eq {v0 next q r : ℕ} (hv0 : v0 < 2 ^ 32) (hr : r < 2 ^ 32)
    (hn : next < 2 ^ 32) :
    digitTest v0 next q r = .ok (decide (2 ^ 32 ≤ q ∨ 2 ^ 32 * r + next < q * v0)) := by
  unfold digitTest
  by_cases hq : 2 ^ 32 ≤ q
  · rw [ite_eq_left hq, decide_eq_true (Or.inl hq)]
  · have h1 : q * v0 < 2 ^ 64 := by
      calc q * v0 ≤ 2 ^ 32 * v0 := Nat.mul_le_mul_right _ (by omega)
        _ < 2 ^ 32 * 2 ^ 32 := Nat.mul_lt_mul_of_pos_left hv0 (by positivity)
        _ = 2 ^ 64 := by norm_num
    have h2 : 2 ^ 32 * r + next < 2 ^ 64 := by rw [p32, p64] at *; omega
    rw [ite_eq_right hq, pmul_ok h1, Res.ok_bind, pmul_ok (by omega), Res.ok_bind, padd_ok h2,
      Res.ok_bind, Res.pure_eq]
    simp only [hq, false_or]

theorem digitLoop_spec {v1 v0 upper next : ℕ} (hv1 : 2 ^ 31 ≤ v1) (hv1' : v1 < 2 ^ 32)
    (hv0 : v0 < 2 ^ 32) (hu : upper < v1 * 2 ^ 32 + v0) (hn : next < 2 ^ 32) :
    ∀ (fuel q r : ℕ), q * v1 + r = upper → r < 2 ^ 32 →
      (upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0) ≤ q → q ≤ 2 ^ 32 + 1 →
      2 ^ 32 ≤ r + fuel * v1 → 0 < fuel →
      digitLoop v1 v0 next fuel q r
        = .ok ((upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0)) := by
  have hvpos : 0 < v1 * 2 ^ 32 + v0 := by positivity
  have hlt := true_digit_lt hvpos hu hn
  set t := (upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0) with ht
  clear_value t
  intro fuel
  induction fuel with
  | zero => intro q r _ _ _ _ _ h; omega
  | succ fuel ih =>
    intro q r hinv hr hle hq hfuel _
    unfold digitLoop
    rw [digitTest_eq hv0 hr hn, Res.ok_bind]
    by_cases hc : 2 ^ 32 ≤ q ∨ 2 ^ 32 * r + next < q * v0
    · -- The estimate is too large: decrement.
      have hgt : t < q := by
        rcases hc with h | h
        · omega
        · have := digit_too_big hinv h
          rw [ht, Nat.div_lt_iff_lt_mul hvpos]; exact this
      have hq1 : 1 ≤ q := by omega
      have hr' : r + v1 < 2 ^ 64 := by rw [p32, p64] at *; omega
      rw [ite_eq_left (decide_eq_true hc), psub_ok hq1, Res.ok_bind, padd_ok hr', Res.ok_bind]
      have hinv' : (q - 1) * v1 + (r + v1) = upper := by
        obtain ⟨p, rfl⟩ : ∃ p, q = p + 1 := ⟨q - 1, by omega⟩
        simp only [Nat.add_sub_cancel]; rw [← hinv]; ring
      by_cases hb : 2 ^ 32 ≤ r + v1
      · -- Break: the remaining estimate can no longer be too large.
        rw [ite_eq_left hb]
        refine congrArg Res.ok (le_antisymm ?_ (by omega))
        rw [ht, Nat.le_div_iff_mul_le hvpos]
        apply digit_not_big hinv'
        calc (q - 1) * v0 ≤ 2 ^ 32 * v0 := Nat.mul_le_mul_right _ (by omega)
          _ ≤ 2 ^ 32 * (r + v1) := Nat.mul_le_mul_left _ (by omega)
          _ ≤ 2 ^ 32 * (r + v1) + next := Nat.le_add_right _ _
      · rw [ite_eq_right hb]
        have hf : 0 < fuel := by
          rcases Nat.eq_zero_or_pos fuel with h | h
          · subst h; omega
          · exact h
        exact ih (q - 1) (r + v1) hinv' (by omega) (by omega) (by omega)
          (by rw [Nat.succ_mul] at hfuel; omega) hf
    · -- The estimate passes: it is the true digit.
      rw [ite_eq_right (by rw [decide_eq_true_eq]; exact hc)]
      rw [not_or, not_lt] at hc
      refine congrArg Res.ok (le_antisymm ?_ hle)
      rw [ht, Nat.le_div_iff_mul_le hvpos]
      exact digit_not_big hinv hc.2

/-- The `digit` closure returns the true quotient digit. -/
theorem digit_eq {v1 v0 upper next : ℕ} (hv1 : 2 ^ 31 ≤ v1) (hv1' : v1 < 2 ^ 32)
    (hv0 : v0 < 2 ^ 32) (hu : upper < v1 * 2 ^ 32 + v0) (hn : next < 2 ^ 32) :
    digit v1 v0 upper next
      = .ok ((upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0)) := by
  have hpos : 0 < v1 := lt_of_lt_of_le (by positivity) hv1
  have hvpos : 0 < v1 * 2 ^ 32 + v0 := by positivity
  unfold digit
  rw [pdiv_ok hpos.ne', Res.ok_bind, pmod_ok hpos.ne', Res.ok_bind]
  have hinv : upper / v1 * v1 + upper % v1 = upper := Nat.div_add_mod' _ _
  have hr : upper % v1 < v1 := Nat.mod_lt _ hpos
  refine digitLoop_spec hv1 hv1' hv0 hu hn 3 _ _ hinv (by omega) ?_ ?_ ?_ (by norm_num)
  · -- The first estimate drops `v0`, so it is not below the true digit.
    rw [Nat.le_div_iff_mul_le hpos]
    set t := (upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0)
    have h1 : t * (v1 * 2 ^ 32 + v0) ≤ upper * 2 ^ 32 + next := Nat.div_mul_le_self _ _
    have h2 : t * v1 * 2 ^ 32 < (upper + 1) * 2 ^ 32 := by nlinarith [Nat.zero_le (t * v0)]
    have := Nat.lt_of_mul_lt_mul_right h2
    omega
  · -- Normalisation keeps it within two of the base.
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hpos]
    have : (2 ^ 32 + 1 + 1) * v1 = v1 * 2 ^ 32 + 2 * v1 := by ring
    rw [Nat.succ_eq_add_one, this]; omega
  · omega

/-! ## The whole function -/

/-- `x.leading_zeros()` at width `w`. -/
def leadingZeros (w x : ℕ) : ℕ := w - Nat.size x

theorem normalize_bounds {w x : ℕ} (hx : 0 < x) (hw : x < 2 ^ w) :
    2 ^ (w - 1) ≤ x * 2 ^ leadingZeros w x ∧ x * 2 ^ leadingZeros w x < 2 ^ w := by
  have hs : Nat.size x ≤ w := Nat.size_le.2 hw
  have hs0 : 0 < Nat.size x := Nat.size_pos.2 hx
  have h1 : 2 ^ (Nat.size x - 1) ≤ x := Nat.lt_size.1 (by omega)
  have h2 : x < 2 ^ Nat.size x := Nat.lt_size_self x
  unfold leadingZeros
  constructor
  · calc 2 ^ (w - 1) = 2 ^ (Nat.size x - 1) * 2 ^ (w - Nat.size x) := by
          rw [← pow_add]; congr 1; omega
      _ ≤ _ := Nat.mul_le_mul_right _ h1
  · calc x * 2 ^ (w - Nat.size x) < 2 ^ Nat.size x * 2 ^ (w - Nat.size x) :=
          Nat.mul_lt_mul_of_pos_right h2 (by positivity)
      _ = 2 ^ w := by rw [← pow_add]; congr 1; omega

/-- `n / d` and `n % d`, which panic together when `d = 0`. -/
def pdivmod (n d : ℕ) : Res (ℕ × ℕ) := if d = 0 then .panic else .ok (n / d, n % d)

/-- `x.wrapping_mul(BASE).wrapping_add(next).wrapping_sub(q.wrapping_mul(v))`. -/
def reduceDigit (x next q v : ℕ) : ℕ :=
  wsub 64 (wadd 64 (wmul 64 x (2 ^ 32)) next) (wmul 64 q v)

/-- The normalised two-digit division at the end of `div_rem_native`. -/
def divRemNormalized (v upper lower : ℕ) : Res (ℕ × ℕ) :=
  digit (v / 2 ^ 32) (v % 2 ^ 32) upper (lower / 2 ^ 32) >>= fun q1 =>
  digit (v / 2 ^ 32) (v % 2 ^ 32) (reduceDigit upper (lower / 2 ^ 32) q1 v) (lower % 2 ^ 32)
    >>= fun q0 =>
  .ok (shl 64 q1 32 ||| q0,
    reduceDigit (reduceDigit upper (lower / 2 ^ 32) q1 v) (lower % 2 ^ 32) q0 v)

/-- `div_rem_native`. -/
def divRemNative (n d : ℕ) : Res (ℕ × ℕ) :=
  if n < 2 ^ 64 ∧ d < 2 ^ 64 then pdivmod n d
  else if 2 ^ 64 ≤ d ∨ d ≤ n / 2 ^ 64 then pdivmod n d
  else
    let high := n / 2 ^ 64
    let low := n % 2 ^ 64
    let shift := leadingZeros 64 d
    let upper := if shift = 0 then high else shl 64 high shift ||| low / 2 ^ (64 - shift)
    divRemNormalized (shl 64 d shift) upper (shl 64 low shift) >>= fun (q, r) =>
    .ok (q, r / 2 ^ shift)

/-- The high limbs dropped by the wrapping operations cancel, so the wrapped
result is the exact remainder. -/
theorem reduceDigit_eq {x next v : ℕ} (hv0 : 0 < v) (hv : v < 2 ^ 64) :
    reduceDigit x next ((x * 2 ^ 32 + next) / v) v = (x * 2 ^ 32 + next) % v := by
  unfold reduceDigit wsub wadd wmul
  have hmod := Nat.mod_lt (x * 2 ^ 32 + next) hv0
  have hdiv := Nat.div_add_mod' (x * 2 ^ 32 + next) v
  rw [Nat.mod_add_mod]
  generalize (x * 2 ^ 32 + next) / v * v = p at *
  generalize x * 2 ^ 32 + next = a at *
  generalize a % v = r at *
  rw [p64] at *
  omega

/-- Long division: two digits and the last remainder recompose the dividend. -/
theorem long_division {B u a b v : ℕ} (hv : 0 < v) :
    ((u * B + a) * B + b) / v = (u * B + a) / v * B + ((u * B + a) % v * B + b) / v ∧
    ((u * B + a) * B + b) % v = ((u * B + a) % v * B + b) % v := by
  have e1 := Nat.div_add_mod' (u * B + a) v
  have key : (u * B + a) * B + b = v * ((u * B + a) / v * B) + ((u * B + a) % v * B + b) := by
    conv_lhs => rw [← e1]
    ring
  constructor
  · conv_lhs => rw [key, Nat.mul_add_div hv]
  · conv_lhs => rw [key, Nat.mul_add_mod]

theorem divRemNormalized_eq {v upper lower : ℕ} (hv : 2 ^ 63 ≤ v) (hv' : v < 2 ^ 64)
    (hu : upper < v) (hl : lower < 2 ^ 64) :
    divRemNormalized v upper lower
      = .ok ((upper * 2 ^ 64 + lower) / v, (upper * 2 ^ 64 + lower) % v) := by
  have hv0 : 0 < v := lt_of_lt_of_le (by positivity) hv
  have ev : v / 2 ^ 32 * 2 ^ 32 + v % 2 ^ 32 = v := Nat.div_add_mod' _ _
  have h31 : (2 : ℕ) ^ 31 = 2147483648 := by norm_num
  have h63 : (2 : ℕ) ^ 63 = 9223372036854775808 := by norm_num
  have hv1 : 2 ^ 31 ≤ v / 2 ^ 32 := by rw [h31, p32]; rw [h63] at hv; omega
  have hv1' : v / 2 ^ 32 < 2 ^ 32 := by rw [p32]; rw [p64] at hv'; omega
  have hv0' : v % 2 ^ 32 < 2 ^ 32 := Nat.mod_lt _ (by positivity)
  have hu1 : lower / 2 ^ 32 < 2 ^ 32 := by rw [p32]; rw [p64] at hl; omega
  have hu0 : lower % 2 ^ 32 < 2 ^ 32 := Nat.mod_lt _ (by positivity)
  unfold divRemNormalized
  rw [digit_eq hv1 hv1' hv0' (by rw [ev]; exact hu) hu1, Res.ok_bind, ev,
    reduceDigit_eq hv0 hv', digit_eq hv1 hv1' hv0' (by rw [ev]; exact Nat.mod_lt _ hv0) hu0,
    Res.ok_bind, ev, reduceDigit_eq hv0 hv']
  have hq0 : ((upper * 2 ^ 32 + lower / 2 ^ 32) % v * 2 ^ 32 + lower % 2 ^ 32) / v < 2 ^ 32 := by
    have := true_digit_lt (B := 2 ^ 32) (v1 := v / 2 ^ 32) (v0 := v % 2 ^ 32)
      (upper := (upper * 2 ^ 32 + lower / 2 ^ 32) % v) (next := lower % 2 ^ 32)
      (by rw [ev]; exact hv0) (by rw [ev]; exact Nat.mod_lt _ hv0) hu0
    rwa [ev] at this
  have hq1 : (upper * 2 ^ 32 + lower / 2 ^ 32) / v < 2 ^ 32 := by
    have := true_digit_lt (B := 2 ^ 32) (v1 := v / 2 ^ 32) (v0 := v % 2 ^ 32)
      (upper := upper) (next := lower / 2 ^ 32) (by rw [ev]; exact hv0) (by rw [ev]; exact hu) hu1
    rwa [ev] at this
  have hs : shl 64 ((upper * 2 ^ 32 + lower / 2 ^ 32) / v) 32
      = (upper * 2 ^ 32 + lower / 2 ^ 32) / v * 2 ^ 32 := by
    apply shl_of_lt; rw [p32] at *; rw [p64]; omega
  rw [hs, or_shift_eq_add hq0]
  have hwhole : upper * 2 ^ 64 + lower
      = (upper * 2 ^ 32 + lower / 2 ^ 32) * 2 ^ 32 + lower % 2 ^ 32 := by
    have el : lower / 2 ^ 32 * 2 ^ 32 + lower % 2 ^ 32 = lower := Nat.div_add_mod' _ _
    conv_lhs => rw [← el]
    ring
  rw [hwhole, (long_division hv0).1, (long_division hv0).2]

/-- `div_rem_native` is exact division for every dividend and every nonzero
divisor. It never panics. -/
theorem divRemNative_eq {n d : ℕ} (hd : 0 < d) :
    divRemNative n d = .ok (n / d, n % d) := by
  have hexact : pdivmod n d = .ok (n / d, n % d) := by unfold pdivmod; rw [ite_eq_right hd.ne']
  unfold divRemNative
  by_cases h1 : n < 2 ^ 64 ∧ d < 2 ^ 64
  · rw [ite_eq_left h1, hexact]
  by_cases h2 : 2 ^ 64 ≤ d ∨ d ≤ n / 2 ^ 64
  · rw [ite_eq_right h1, ite_eq_left h2, hexact]
  rw [ite_eq_right h1, ite_eq_right h2]
  rw [not_or, not_le, not_le] at h2
  obtain ⟨hd64, hhigh⟩ := h2
  obtain ⟨hb1, hb2⟩ := normalize_bounds hd hd64
  have hshift : leadingZeros 64 d ≤ 64 := Nat.sub_le _ _
  generalize leadingZeros 64 d = s at *
  have hlow : n % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have hn' : n / 2 ^ 64 * 2 ^ 64 + n % 2 ^ 64 = n := Nat.div_add_mod' _ _
  generalize n / 2 ^ 64 = high at *
  generalize n % 2 ^ 64 = low at *
  have hhs : high * 2 ^ s < 2 ^ 64 :=
    lt_of_le_of_lt (Nat.mul_le_mul_right _ hhigh.le) hb2
  -- `upper:lower` is the dividend shifted left by `s`.
  have hpow : 2 ^ (64 - s) * 2 ^ s = 2 ^ 64 := by rw [← pow_add]; congr 1; omega
  have hsplit : low * 2 ^ s = low / 2 ^ (64 - s) * 2 ^ 64 + shl 64 low s := by
    unfold shl
    have : low * 2 ^ s / 2 ^ 64 = low / 2 ^ (64 - s) := by
      rw [← hpow, Nat.mul_div_mul_right _ _ (by positivity)]
    rw [← this]; exact (Nat.div_add_mod' _ _).symm
  have hcarry : low / 2 ^ (64 - s) < 2 ^ s := by
    rw [Nat.div_lt_iff_lt_mul (by positivity), mul_comm, hpow]; exact hlow
  have hupper : (if s = 0 then high else shl 64 high s ||| low / 2 ^ (64 - s))
      = high * 2 ^ s + low / 2 ^ (64 - s) := by
    by_cases hs : s = 0
    · subst hs
      rw [ite_eq_left rfl, Nat.div_eq_of_lt (by simpa using hlow)]; simp
    · rw [ite_eq_right hs, shl_of_lt hhs, or_shift_eq_add hcarry]
  have hltv : high * 2 ^ s + low / 2 ^ (64 - s) < d * 2 ^ s := by
    calc high * 2 ^ s + low / 2 ^ (64 - s) < high * 2 ^ s + 2 ^ s := by omega
      _ = (high + 1) * 2 ^ s := by ring
      _ ≤ d * 2 ^ s := Nat.mul_le_mul_right _ hhigh
  dsimp only
  have hlower : shl 64 low s < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  rw [hupper, shl_of_lt hb2, divRemNormalized_eq hb1 hb2 hltv hlower, Res.ok_bind]
  have hdividend : (high * 2 ^ s + low / 2 ^ (64 - s)) * 2 ^ 64 + shl 64 low s = n * 2 ^ s := by
    rw [add_mul, add_assoc, ← hsplit, ← hn']; ring
  rw [hdividend, Nat.mul_div_mul_right _ _ (by positivity), Nat.mul_mod_mul_right,
    Nat.mul_div_cancel _ (by positivity)]

end Dusk
