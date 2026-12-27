import Dusk.Arithmetic.MulDiv
import Dusk.Arithmetic.Price
import Dusk.Accounting.Growth

/-!
# Division on `u64` limbs (`math/arithmetic.rs` since commit `32023b2d`)

Commit `32023b2d` replaced the software `u128` division and the bit-by-bit loop of
`mul_div_rem_u128` with long division on native `u64` words:

* `div_rem_u64` divides a `u128` by a `u64` whose quotient fits `u64`: two base-`2 ^ 32`
  digits, each estimated from the leading divisor half and corrected in a loop.
* `div_rem_digit` produces one base-`2 ^ 64` digit for a normalised `u128` divisor: it
  estimates from the leading limb (with `div_rem_u64`) and corrects in a second loop.
* `div_rem_native` is either of them plus a native division; `div_rem_wide` divides a
  256-bit number with two digits; `full_product` is the 256-bit product;
  `mul_div_rem_u128`, `ratio_lte_full_width`, `checked_product`, `checked_mul_div`,
  `rescale_amount` and `distribute_growth_q64` are built from them.

Every model here keeps the program's widths: plain `+`, `-`, `*`, `/`, `%` panic when they
overflow or divide by zero (`padd`, `psub`, `pmul`, `pdiv`, `pmod`), `<<` and `wrapping_*`
drop high bits (`shl`, `wmul`, `wsub`), and `as u64` is `% 2 ^ 64`. A loop runs on fuel, and
running out of fuel is a panic, so a theorem that the result is `.ok` also bounds the
number of passes.

Results, for every `u128` input that meets the stated condition:

* `divRemU64_eq`: `div_rem_u64 n d = (n / d, n % d)` when `n / 2 ^ 64 < d`, the only way it
  is called. Each digit's correction loop runs at most twice (`digit2_eq`).
* `divRemDigit_eq`: `div_rem_digit` returns the exact digit and remainder for a divisor with
  its top bit set and `rest < divisor`; its correction loop runs at most twice, and its
  `u64` decrement and `u128` subtraction never underflow.
* `divRemNative_eq`: `div_rem_native n d = (n / d, n % d)` for every nonzero `d`; it panics
  for `d = 0` (`divRemNative_zero`), like Rust's `/`. `divRemNative_eq_old`: it is equal, on
  every `u128` input, to the model of the code before the rewrite (`Dusk.divRemNative`),
  so every theorem stated about that model holds for the new code.
* `fullProduct_eq`: `full_product` is `(a * b / 2 ^ 128, a * b % 2 ^ 128)` and its partial
  sums never overflow.
* `divRemWide_eq`: `div_rem_wide` divides `high * 2 ^ 128 + low` exactly when `high < d`.
* `mulDivRem_eq`: `mul_div_rem_u128` returns the exact quotient and remainder when the
  quotient fits `u128`, `Err` otherwise, and never panics. `mulDivRem_eq_old`: equal to the
  model of the replaced code (`Dusk.mulDivRem`) on every `u128` input.
* `ratioLte_eq`: `ratio_lte_full_width` decides `a / b ≤ c / d` exactly.
* `checkedProduct_eq`, `checkedMulDiv_eq`: the product, or `None` past `u128`.
* `rescaleAmount_eq`: `rescale_amount` is `Price.rescale` when that fits `u128` and `Err`
  otherwise, also for scale differences beyond its table of powers of ten.
* `distributeGrowth_eq`: `distribute_growth_q64` is `Growth.distribute`, and its `u64`
  narrowing of the remainder never fails.
-/

namespace Dusk

namespace Limb

/-! ## `div_rem_u64` -/

/-- The `digit` closure of `div_rem_u64` with fuel for two corrections: a third pass
would be a panic. `Dusk.digitLoop` is the same `while` loop as before the rewrite. -/
def digit2 (v1 v0 upper next : ℕ) : Res ℕ := do
  let q ← pdiv upper v1
  let r ← pmod upper v1
  digitLoop v1 v0 next 2 q r

/-- The digit closure returns the true quotient digit after at most two corrections:
each correction adds `v1 ≥ 2 ^ 31` to the partial remainder, and the loop stops once that
reaches `2 ^ 32`. -/
theorem digit2_eq {v1 v0 upper next : ℕ} (hv1 : 2 ^ 31 ≤ v1) (hv1' : v1 < 2 ^ 32)
    (hv0 : v0 < 2 ^ 32) (hu : upper < v1 * 2 ^ 32 + v0) (hn : next < 2 ^ 32) :
    digit2 v1 v0 upper next
      = .ok ((upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0)) := by
  have hpos : 0 < v1 := lt_of_lt_of_le (by positivity) hv1
  unfold digit2
  rw [pdiv_ok hpos.ne', Res.ok_bind, pmod_ok hpos.ne', Res.ok_bind]
  have hinv : upper / v1 * v1 + upper % v1 = upper := Nat.div_add_mod' _ _
  have hr : upper % v1 < v1 := Nat.mod_lt _ hpos
  refine digitLoop_spec hv1 hv1' hv0 hu hn 2 _ _ hinv (by omega) ?_ ?_ ?_ (by norm_num)
  · rw [Nat.le_div_iff_mul_le hpos]
    set t := (upper * 2 ^ 32 + next) / (v1 * 2 ^ 32 + v0)
    have h1 : t * (v1 * 2 ^ 32 + v0) ≤ upper * 2 ^ 32 + next := Nat.div_mul_le_self _ _
    have h2 : t * v1 * 2 ^ 32 < (upper + 1) * 2 ^ 32 := by nlinarith [Nat.zero_le (t * v0)]
    have := Nat.lt_of_mul_lt_mul_right h2
    omega
  · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hpos]
    have : (2 ^ 32 + 1 + 1) * v1 = v1 * 2 ^ 32 + 2 * v1 := by ring
    rw [Nat.succ_eq_add_one, this]; omega
  · have : (2 : ℕ) ^ 31 = 2147483648 := by norm_num
    rw [p32]; rw [this] at hv1; omega

/-- The normalised two-digit division of `div_rem_u64`, with `digit2`. -/
def divRemNormalized2 (v upper lower : ℕ) : Res (ℕ × ℕ) :=
  digit2 (v / 2 ^ 32) (v % 2 ^ 32) upper (lower / 2 ^ 32) >>= fun q1 =>
  digit2 (v / 2 ^ 32) (v % 2 ^ 32) (reduceDigit upper (lower / 2 ^ 32) q1 v) (lower % 2 ^ 32)
    >>= fun q0 =>
  .ok (shl 64 q1 32 ||| q0,
    reduceDigit (reduceDigit upper (lower / 2 ^ 32) q1 v) (lower % 2 ^ 32) q0 v)

theorem divRemNormalized2_eq {v upper lower : ℕ} (hv : 2 ^ 63 ≤ v) (hv' : v < 2 ^ 64)
    (hu : upper < v) (hl : lower < 2 ^ 64) :
    divRemNormalized2 v upper lower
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
  unfold divRemNormalized2
  rw [digit2_eq hv1 hv1' hv0' (by rw [ev]; exact hu) hu1, Res.ok_bind, ev,
    reduceDigit_eq hv0 hv', digit2_eq hv1 hv1' hv0' (by rw [ev]; exact Nat.mod_lt _ hv0) hu0,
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

/-- `div_rem_u64(n, divisor)`. `(n >> 64) as u64` is `n / 2 ^ 64 % 2 ^ 64`, `n as u64` is
`n % 2 ^ 64`, `x & 0xffff_ffff` is `x % 2 ^ 32` and `x >> k` is `x / 2 ^ k`. -/
def divRemU64 (n divisor : ℕ) : Res (ℕ × ℕ) :=
  let high := n / 2 ^ 64 % 2 ^ 64
  let low := n % 2 ^ 64
  if divisor ≤ 2 ^ 32 - 1 then
    let upper := shl 64 high 32 ||| low / 2 ^ 32
    pmod upper divisor >>= fun m =>
    let lower := shl 64 m 32 ||| low % 2 ^ 32
    pdiv upper divisor >>= fun q1 =>
    pdiv lower divisor >>= fun q0 =>
    pmod lower divisor >>= fun r =>
    .ok (shl 64 q1 32 ||| q0, r)
  else
    let shift := leadingZeros 64 divisor
    let upper := if shift = 0 then high else shl 64 high shift ||| low / 2 ^ (64 - shift)
    divRemNormalized2 (shl 64 divisor shift) upper (shl 64 low shift) >>= fun s =>
    .ok (s.1, s.2 / 2 ^ shift)

/-- The quotient of a two-limb number whose high limb is below the divisor fits one limb. -/
theorem quotient_lt_base {B high low d : ℕ} (hd : 0 < d) (hhigh : high < d) (hlow : low < B) :
    (high * B + low) / d < B := by
  rw [Nat.div_lt_iff_lt_mul hd]
  calc high * B + low < high * B + B := by omega
    _ = (high + 1) * B := by ring
    _ ≤ d * B := Nat.mul_le_mul_right _ hhigh
    _ = B * d := by ring

/-- **`div_rem_u64` is exact** whenever the high half of `n` is below the divisor, which
every caller ensures. It never panics, and each digit loop runs at most twice. -/
theorem divRemU64_eq {n d : ℕ} (hn : n < 2 ^ 128) (hd : d < 2 ^ 64) (hhigh : n / 2 ^ 64 < d) :
    divRemU64 n d = .ok (n / d, n % d) := by
  have hd0 : 0 < d := by omega
  have hh : n / 2 ^ 64 % 2 ^ 64 = n / 2 ^ 64 := Nat.mod_eq_of_lt (by omega)
  have hn' : n / 2 ^ 64 * 2 ^ 64 + n % 2 ^ 64 = n := Nat.div_add_mod' _ _
  have hlow : n % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  unfold divRemU64
  simp only [hh]
  generalize n / 2 ^ 64 = high at *
  generalize n % 2 ^ 64 = low at *
  subst hn'
  by_cases hsmall : d ≤ 2 ^ 32 - 1
  · rw [ite_eq_left hsmall]
    have hd32 : d < 2 ^ 32 := by rw [p32] at *; omega
    have hl1 : low / 2 ^ 32 < 2 ^ 32 := by rw [p32]; rw [p64] at hlow; omega
    have hl0 : low % 2 ^ 32 < 2 ^ 32 := Nat.mod_lt _ (by positivity)
    have hsh : shl 64 high 32 = high * 2 ^ 32 := by
      apply shl_of_lt; rw [p32] at *; rw [p64]; nlinarith
    rw [hsh, or_shift_eq_add hl1]
    have hm : (high * 2 ^ 32 + low / 2 ^ 32) % d < d := Nat.mod_lt _ hd0
    have hsm : shl 64 ((high * 2 ^ 32 + low / 2 ^ 32) % d) 32
        = (high * 2 ^ 32 + low / 2 ^ 32) % d * 2 ^ 32 := by
      apply shl_of_lt; rw [p32] at *; rw [p64]; nlinarith
    rw [pmod_ok hd0.ne', Res.ok_bind, pdiv_ok hd0.ne', Res.ok_bind, pdiv_ok hd0.ne', Res.ok_bind,
      pmod_ok hd0.ne', Res.ok_bind, hsm, or_shift_eq_add hl0]
    have hq1 := quotient_lt_base hd0 hhigh hl1
    have hq0 := quotient_lt_base hd0 hm hl0
    have hs1 : shl 64 ((high * 2 ^ 32 + low / 2 ^ 32) / d) 32
        = (high * 2 ^ 32 + low / 2 ^ 32) / d * 2 ^ 32 := by
      apply shl_of_lt; rw [p32] at *; rw [p64]; nlinarith
    rw [hs1, or_shift_eq_add hq0]
    have hwhole : high * 2 ^ 64 + low = (high * 2 ^ 32 + low / 2 ^ 32) * 2 ^ 32 + low % 2 ^ 32 := by
      have el : low / 2 ^ 32 * 2 ^ 32 + low % 2 ^ 32 = low := Nat.div_add_mod' _ _
      conv_lhs => rw [← el]
      ring
    rw [hwhole, (long_division hd0).1, (long_division hd0).2]
  · rw [ite_eq_right hsmall]
    obtain ⟨hb1, hb2⟩ := normalize_bounds hd0 hd
    have hshift : leadingZeros 64 d ≤ 64 := Nat.sub_le _ _
    generalize leadingZeros 64 d = s at *
    have hhs : high * 2 ^ s < 2 ^ 64 :=
      lt_of_le_of_lt (Nat.mul_le_mul_right _ hhigh.le) hb2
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
    have hlower : shl 64 low s < 2 ^ 64 := Nat.mod_lt _ (by positivity)
    rw [hupper, shl_of_lt hb2, divRemNormalized2_eq hb1 hb2 hltv hlower, Res.ok_bind]
    have hdividend : (high * 2 ^ s + low / 2 ^ (64 - s)) * 2 ^ 64 + shl 64 low s
        = (high * 2 ^ 64 + low) * 2 ^ s := by
      rw [add_mul, add_assoc, ← hsplit]; ring
    rw [hdividend, Nat.mul_div_mul_right _ _ (by positivity), Nat.mul_mod_mul_right,
      Nat.mul_div_cancel _ (by positivity)]

/-! ## `div_rem_digit` -/

/-- The correction loop of `div_rem_digit`, `while partial <= u64::MAX && product > (partial
<< 64) | next { quotient -= 1; partial += d1; product -= d0 }`, on `(quotient, partial,
product)`. `fuel` is the number of passes allowed: a test that still holds after them is a
panic, so `.ok` from `correct _ _ _ 2` means at most two passes. -/
def correct (d1 d0 next : ℕ) : ℕ → ℕ → ℕ → ℕ → Res (ℕ × ℕ × ℕ)
  | 0, q, p, prod =>
    if p ≤ 2 ^ 64 - 1 ∧ (shl 128 p 64 ||| next) < prod then .panic else .ok (q, p, prod)
  | fuel + 1, q, p, prod =>
    if p ≤ 2 ^ 64 - 1 ∧ (shl 128 p 64 ||| next) < prod then
      psub q 1 >>= fun q =>
      padd 128 p d1 >>= fun p =>
      psub prod d0 >>= fun prod =>
      correct d1 d0 next fuel q p prod
    else .ok (q, p, prod)

theorem mul_base_lt {p : ℕ} (h : p < 2 ^ 64) : p * 2 ^ 64 < 2 ^ 128 := by omega

theorem limb_mul_lt {a b : ℕ} (ha : a < 2 ^ 64) (hb : b < 2 ^ 64) : a * b < 2 ^ 128 :=
  calc a * b < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' ha hb
    _ = 2 ^ 128 := by rw [← pow_add]

theorem correct_test {p next prod : ℕ} (hn : next < 2 ^ 64) :
    (p ≤ 2 ^ 64 - 1 ∧ (shl 128 p 64 ||| next) < prod) ↔ (p < 2 ^ 64 ∧ p * 2 ^ 64 + next < prod) := by
  constructor
  · rintro ⟨h1, h2⟩
    have hp : p < 2 ^ 64 := by omega
    rw [shl_of_lt (mul_base_lt hp), or_shift_eq_add hn] at h2
    exact ⟨hp, h2⟩
  · rintro ⟨h1, h2⟩
    refine ⟨by omega, ?_⟩
    rw [shl_of_lt (mul_base_lt h1), or_shift_eq_add hn]; exact h2

/-- A partial remainder of a full limb or more makes the estimate small enough. -/
theorem estimate_le {d1 d0 next q p rest : ℕ} (hd0 : d0 < 2 ^ 64) (hq : q < 2 ^ 64)
    (hinv : q * d1 + p = rest) (h : 2 ^ 64 ≤ p ∨ q * d0 ≤ p * 2 ^ 64 + next) :
    q * (d1 * 2 ^ 64 + d0) ≤ rest * 2 ^ 64 + next := by
  subst hinv
  rcases h with h | h
  · have : q * d0 < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' hq hd0
    nlinarith
  · nlinarith

/-- **The correction loop of `div_rem_digit`** lowers an estimate that is at least the
true digit `t` to `t` exactly. Each pass adds `d1` to the partial remainder, and the loop
stops once that reaches `2 ^ 64`; so with `d1 ≥ 2 ^ 63`, two passes always suffice. The
decrement of the `u64` quotient and the `u128` subtraction from the product never
underflow, and the partial remainder never overflows. -/
theorem correct_spec {d1 d0 next rest t : ℕ} (hd1 : d1 < 2 ^ 64) (hd0 : d0 < 2 ^ 64)
    (hn : next < 2 ^ 64) (ht' : rest * 2 ^ 64 + next < (t + 1) * (d1 * 2 ^ 64 + d0))
    (ht : t * (d1 * 2 ^ 64 + d0) ≤ rest * 2 ^ 64 + next) :
    ∀ fuel q p, q * d1 + p = rest → t ≤ q → q < 2 ^ 64 → 2 ^ 64 ≤ p + fuel * d1 →
      ∃ p', correct d1 d0 next fuel q p (q * d0) = .ok (t, p', t * d0) ∧ t * d1 + p' = rest := by
  have settle : ∀ q p, q * d1 + p = rest → t ≤ q → q < 2 ^ 64 →
      (2 ^ 64 ≤ p ∨ q * d0 ≤ p * 2 ^ 64 + next) → q = t := by
    intro q p hinv htq hq h
    have hle := estimate_le hd0 hq hinv h
    have : q < t + 1 := Nat.lt_of_mul_lt_mul_right (lt_of_le_of_lt hle ht')
    omega
  intro fuel
  induction fuel with
  | zero =>
    intro q p hinv htq hq hp
    rw [Nat.zero_mul, Nat.add_zero] at hp
    have hqt := settle q p hinv htq hq (Or.inl hp)
    subst hqt
    refine ⟨p, ?_, hinv⟩
    unfold correct
    rw [ite_eq_right (by rw [correct_test hn]; omega)]
  | succ f ih =>
    intro q p hinv htq hq hp
    unfold correct
    by_cases htest : p < 2 ^ 64 ∧ p * 2 ^ 64 + next < q * d0
    · rw [ite_eq_left ((correct_test hn).2 htest)]
      -- The test holds only for an estimate above the true digit.
      have hgt : t < q := by
        have : rest * 2 ^ 64 + next < q * (d1 * 2 ^ 64 + d0) := by
          rw [← hinv]; nlinarith [htest.2]
        exact Nat.lt_of_mul_lt_mul_right (lt_of_le_of_lt ht this)
      have hq1 : 1 ≤ q := by omega
      have hpd : p + d1 < 2 ^ 128 := by have := htest.1; omega
      have hprod : d0 ≤ q * d0 := Nat.le_mul_of_pos_left _ hq1
      rw [psub_ok hq1, Res.ok_bind, padd_ok hpd, Res.ok_bind, psub_ok hprod, Res.ok_bind,
        ← Nat.sub_one_mul]
      refine ih (q - 1) (p + d1) ?_ (by omega) (by omega) ?_
      · obtain ⟨k, rfl⟩ : ∃ k, q = k + 1 := ⟨q - 1, by omega⟩
        rw [Nat.add_sub_cancel, ← hinv]; ring
      · rw [Nat.succ_mul] at hp; omega
    · rw [ite_eq_right (mt (correct_test hn).1 htest)]
      have hqt : q = t := by
        refine settle q p hinv htq hq ?_
        by_cases hp' : p < 2 ^ 64
        · exact Or.inr (by rw [not_and, not_lt] at htest; exact htest hp')
        · exact Or.inl (by omega)
      subst hqt
      exact ⟨p, rfl, hinv⟩

/-- The wrapping steps at the end of `div_rem_digit` discard only bits that cancel:
`((partial << 64) | next).wrapping_sub(product)` is the exact remainder. -/
theorem wrap_remainder {p next T R : ℕ} (hn : next < 2 ^ 64) (hT : T < 2 ^ 128)
    (hR : R < 2 ^ 128) (h : p * 2 ^ 64 + next = T + R) :
    wsub 128 (shl 128 p 64 ||| next) T = R := by
  have hs : shl 128 p 64 = p % 2 ^ 64 * 2 ^ 64 := by
    unfold shl
    rw [show (2 : ℕ) ^ 128 = 2 ^ 64 * 2 ^ 64 by rw [← pow_add], Nat.mul_mod_mul_right]
  rw [hs, or_shift_eq_add hn]
  unfold wsub
  have hp := Nat.div_add_mod' p (2 ^ 64)
  have hpl : p % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  generalize p % 2 ^ 64 = P at *
  generalize p / 2 ^ 64 = k at *
  subst hp
  have e : (k * 2 ^ 64 + P) * 2 ^ 64 = k * 2 ^ 128 + P * 2 ^ 64 := by ring
  rw [e] at h
  rw [p64, p128] at *
  omega

/-- `div_rem_digit(rest, next, divisor)`. -/
def divRemDigit (rest next divisor : ℕ) : Res (ℕ × ℕ) :=
  let d1 := divisor / 2 ^ 64 % 2 ^ 64
  let d0 := divisor % 2 ^ 64
  (if d1 ≤ rest / 2 ^ 64 % 2 ^ 64 then
      padd 128 (rest % 2 ^ 64) d1 >>= fun p => .ok (2 ^ 64 - 1, p)
    else divRemU64 rest d1) >>= fun s =>
  wideningMul s.1 d0 >>= fun product =>
  correct d1 d0 next 2 s.1 s.2 product >>= fun t =>
  .ok (t.1, wsub 128 (shl 128 t.2.1 64 ||| next) t.2.2)

/-- The first estimate of `div_rem_digit`, from the leading limb alone, is at least the
true digit `t` and fits `u64`. -/
theorem first_estimate {rest d1 t : ℕ} (hd1 : 2 ^ 63 ≤ d1) (hd1' : d1 < 2 ^ 64)
    (hrest : rest < 2 ^ 128) (hr : rest < (d1 + 1) * 2 ^ 64) (htd : t * d1 ≤ rest) (htlt : t < 2 ^ 64) :
    ∃ q p, (if d1 ≤ rest / 2 ^ 64 then
          padd 128 (rest % 2 ^ 64) d1 >>= fun p => (.ok (2 ^ 64 - 1, p) : Res (ℕ × ℕ))
        else divRemU64 rest d1) = .ok (q, p) ∧ q * d1 + p = rest ∧ t ≤ q ∧ q < 2 ^ 64 := by
  have er : rest / 2 ^ 64 * 2 ^ 64 + rest % 2 ^ 64 = rest := Nat.div_add_mod' _ _
  have hr0 : rest % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  by_cases hc : d1 ≤ rest / 2 ^ 64
  · have hr1 : rest / 2 ^ 64 = d1 := by
      have : rest / 2 ^ 64 < d1 + 1 := by rw [Nat.div_lt_iff_lt_mul (by positivity)]; exact hr
      omega
    rw [hr1] at er
    refine ⟨2 ^ 64 - 1, rest % 2 ^ 64 + d1, ?_, ?_, by omega, by omega⟩
    · rw [ite_eq_left hc, padd_ok (by omega), Res.ok_bind]
    · rw [Nat.sub_mul, one_mul, mul_comm (2 ^ 64) d1]
      have : d1 ≤ d1 * 2 ^ 64 := Nat.le_mul_of_pos_right _ (by positivity)
      omega
  · rw [not_le] at hc
    have hd1pos : 0 < d1 := by omega
    refine ⟨rest / d1, rest % d1, ?_, Nat.div_add_mod' _ _, ?_, ?_⟩
    · rw [ite_eq_right (not_le.2 hc), divRemU64_eq hrest hd1' hc]
    · exact (Nat.le_div_iff_mul_le hd1pos).2 htd
    · have := quotient_lt_base hd1pos hc hr0
      rwa [er] at this

/-- **`div_rem_digit` is exact** for a divisor with its top bit set and `rest` below it,
as both callers ensure. Its correction loop runs at most twice and nothing in it panics. -/
theorem divRemDigit_eq {rest next D : ℕ} (hD : 2 ^ 127 ≤ D) (hD' : D < 2 ^ 128)
    (hr : rest < D) (hn : next < 2 ^ 64) :
    divRemDigit rest next D
      = .ok ((rest * 2 ^ 64 + next) / D, (rest * 2 ^ 64 + next) % D) := by
  have hD0 : 0 < D := lt_of_lt_of_le (by positivity) hD
  have htlt : (rest * 2 ^ 64 + next) / D < 2 ^ 64 := quotient_lt_base hD0 hr hn
  have hNd := Nat.div_add_mod' (rest * 2 ^ 64 + next) D
  have hNr := Nat.mod_lt (rest * 2 ^ 64 + next) hD0
  generalize (rest * 2 ^ 64 + next) / D = t at *
  generalize (rest * 2 ^ 64 + next) % D = R at *
  have eD : D / 2 ^ 64 * 2 ^ 64 + D % 2 ^ 64 = D := Nat.div_add_mod' _ _
  have hd1m : D / 2 ^ 64 % 2 ^ 64 = D / 2 ^ 64 := Nat.mod_eq_of_lt (by omega)
  have hrest : rest < 2 ^ 128 := lt_trans hr hD'
  have hr1m : rest / 2 ^ 64 % 2 ^ 64 = rest / 2 ^ 64 := Nat.mod_eq_of_lt (by omega)
  have hd0 : D % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have hd1 : 2 ^ 63 ≤ D / 2 ^ 64 := by omega
  have hd1' : D / 2 ^ 64 < 2 ^ 64 := by omega
  unfold divRemDigit
  simp only [hd1m, hr1m]
  generalize D / 2 ^ 64 = d1 at *
  generalize D % 2 ^ 64 = d0 at *
  subst eD
  have ht : t * (d1 * 2 ^ 64 + d0) ≤ rest * 2 ^ 64 + next := by linarith
  have ht' : rest * 2 ^ 64 + next < (t + 1) * (d1 * 2 ^ 64 + d0) := by
    rw [add_mul, one_mul]; linarith
  have htd : t * d1 ≤ rest := by
    have h2 : t * d1 * 2 ^ 64 < (rest + 1) * 2 ^ 64 := by
      rw [add_mul, one_mul]; nlinarith [Nat.zero_le (t * d0)]
    exact Nat.lt_succ_iff.1 (Nat.lt_of_mul_lt_mul_right h2)
  have hrd : rest < (d1 + 1) * 2 ^ 64 := by rw [add_mul, one_mul]; linarith
  obtain ⟨q, p, hs, hinv, htq, hq⟩ := first_estimate hd1 hd1' hrest hrd htd htlt
  rw [hs, Res.ok_bind, wideningMul_eq hq hd0, Res.ok_bind]
  obtain ⟨p', hc, hinv'⟩ := correct_spec hd1' hd0 hn ht' ht 2 q p hinv htq hq (by omega)
  rw [hc, Res.ok_bind]
  dsimp only
  have hT : t * d0 < 2 ^ 128 := limb_mul_lt htlt hd0
  have hsum : p' * 2 ^ 64 + next = t * d0 + R := by
    subst hinv'; linarith
  rw [wrap_remainder hn hT (lt_trans hNr hD') hsum]

/-! ## `div_rem_native` -/

/-- `div_rem_native(n, d)`. -/
def divRemNative (n d : ℕ) : Res (ℕ × ℕ) :=
  let high := n / 2 ^ 64 % 2 ^ 64
  let low := n % 2 ^ 64
  if d ≤ 2 ^ 64 - 1 then
    if high = 0 then pdivmod low d
    else
      pdiv high d >>= fun upper =>
      pmod high d >>= fun rest =>
      divRemU64 (shl 128 rest 64 ||| low) d >>= fun s =>
      .ok (shl 128 upper 64 ||| s.1, s.2)
  else
    let shift := leadingZeros 128 d
    divRemDigit (n / 2 ^ (64 - shift)) (shl 64 low shift) (shl 128 d shift) >>= fun s =>
    .ok (s.1, s.2 / 2 ^ shift)

/-- Rust's `/` by zero: `div_rem_native(n, 0)` panics. -/
theorem divRemNative_zero (n : ℕ) : divRemNative n 0 = .panic := by
  unfold divRemNative pdivmod
  simp [pdiv]

/-- **`div_rem_native` is exact division** for every `u128` dividend and nonzero `u128`
divisor, and never panics there. -/
theorem divRemNative_eq {n d : ℕ} (hn : n < 2 ^ 128) (hd0 : 0 < d) (hd : d < 2 ^ 128) :
    divRemNative n d = .ok (n / d, n % d) := by
  have hh : n / 2 ^ 64 % 2 ^ 64 = n / 2 ^ 64 := Nat.mod_eq_of_lt (by rw [p64, p128] at *; omega)
  have hn' : n / 2 ^ 64 * 2 ^ 64 + n % 2 ^ 64 = n := Nat.div_add_mod' _ _
  have hlow : n % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  unfold divRemNative
  simp only [hh]
  by_cases hsmall : d ≤ 2 ^ 64 - 1
  · rw [ite_eq_left hsmall]
    have hd64 : d < 2 ^ 64 := by rw [p64] at *; omega
    generalize n / 2 ^ 64 = high at *
    generalize n % 2 ^ 64 = low at *
    subst hn'
    by_cases h0 : high = 0
    · subst h0
      rw [ite_eq_left rfl]; unfold pdivmod; rw [ite_eq_right hd0.ne']; simp
    rw [ite_eq_right h0, pdiv_ok hd0.ne', Res.ok_bind, pmod_ok hd0.ne', Res.ok_bind]
    have hm : high % d < d := Nat.mod_lt _ hd0
    have hs1 : shl 128 (high % d) 64 = high % d * 2 ^ 64 := by
      apply shl_of_lt; rw [p64] at *; rw [p128]; nlinarith
    have hdiv : (high % d * 2 ^ 64 + low) / 2 ^ 64 = high % d := by
      rw [Nat.mul_comm, Nat.mul_add_div (by positivity), Nat.div_eq_of_lt hlow, Nat.add_zero]
    have hfit : high % d * 2 ^ 64 + low < 2 ^ 128 := by rw [p64] at *; rw [p128]; nlinarith
    rw [hs1, or_shift_eq_add hlow, divRemU64_eq hfit hd64 (by rw [hdiv]; exact hm), Res.ok_bind]
    have hhigh : high < 2 ^ 64 := by
      have : high * 2 ^ 64 < 2 ^ 64 * 2 ^ 64 := by norm_num; linarith
      exact Nat.lt_of_mul_lt_mul_right this
    have hs2 : shl 128 (high / d) 64 = high / d * 2 ^ 64 := by
      apply shl_of_lt
      have := Nat.div_le_self high d
      rw [p64] at *; rw [p128]; nlinarith
    rw [hs2, or_shift_eq_add (quotient_lt_base hd0 hm hlow)]
    have := long_division (B := 2 ^ 64) (u := 0) (a := high) (b := low) hd0
    simp only [Nat.zero_mul, Nat.zero_add] at this
    rw [this.1, this.2]
  · rw [ite_eq_right hsmall]
    obtain ⟨hb1, hb2⟩ := normalize_bounds hd0 hd
    have hsize : 65 ≤ Nat.size d := by
      show 64 < Nat.size d
      exact Nat.lt_size.2 (by omega)
    have hs63 : leadingZeros 128 d ≤ 63 := by
      have : Nat.size d ≤ 128 := Nat.size_le.2 hd
      unfold leadingZeros; omega
    generalize leadingZeros 128 d = s at *
    have hb1' : 2 ^ 127 ≤ d * 2 ^ s := by simpa using hb1
    have hpow : 2 ^ (64 - s) * 2 ^ s = 2 ^ 64 := by rw [← pow_add]; congr 1; omega
    -- The top 128 bits of `n * 2 ^ s` stay below `2 ^ 127`.
    have hrest : n / 2 ^ (64 - s) < d * 2 ^ s := by
      have : n / 2 ^ (64 - s) < 2 ^ (64 + s) := by
        rw [Nat.div_lt_iff_lt_mul (by positivity), ← pow_add]
        calc n < 2 ^ 128 := hn
          _ = 2 ^ (64 + s + (64 - s)) := by congr 1; omega
      calc n / 2 ^ (64 - s) < 2 ^ (64 + s) := this
        _ ≤ 2 ^ 127 := Nat.pow_le_pow_right (by norm_num) (by omega)
        _ ≤ d * 2 ^ s := hb1'
    have hnext : shl 64 (n % 2 ^ 64) s < 2 ^ 64 := Nat.mod_lt _ (by positivity)
    rw [shl_of_lt hb2, divRemDigit_eq hb1' hb2 hrest hnext, Res.ok_bind]
    have hshift : n / 2 ^ (64 - s) * 2 ^ 64 + shl 64 (n % 2 ^ 64) s = n * 2 ^ s := by
      unfold shl
      rw [Nat.mod_mul_mod, ← hpow, Nat.mul_mod_mul_right]
      have := Nat.div_add_mod' n (2 ^ (64 - s))
      conv_rhs => rw [← this]
      ring
    rw [hshift, Nat.mul_div_mul_right _ _ (by positivity), Nat.mul_mod_mul_right,
      Nat.mul_div_cancel _ (by positivity)]

/-- The rewritten `div_rem_native` agrees with the model of the code it replaced
(`Dusk.divRemNative`) on every pair of `u128` values, the zero divisor included. Every
theorem about callers that was stated with the old model carries over. -/
theorem divRemNative_eq_old {n d : ℕ} (hn : n < 2 ^ 128) (hd : d < 2 ^ 128) :
    divRemNative n d = Dusk.divRemNative n d := by
  rcases Nat.eq_zero_or_pos d with rfl | hd0
  · rw [divRemNative_zero]
    unfold Dusk.divRemNative pdivmod; simp
  · rw [divRemNative_eq hn hd0 hd, Dusk.divRemNative_eq hd0]

end Limb

end Dusk
