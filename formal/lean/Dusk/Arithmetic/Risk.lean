import Dusk.Arithmetic.MulDiv
import Mathlib.Analysis.Complex.Exponential
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Positivity

/-!
# Averages, decay and health ratios

`math/risk.rs` and `taylor_exp`.
-/

namespace Dusk

namespace Risk

open Finset

/-! ## `ema_u128` -/

/-- One step for a decay factor `a` out of `N`. -/
def ema (N a last input : ℕ) : ℕ :=
  if last ≤ input then last + (input - last) * (N - a) / N else input + (last - input) * a / N

/-- The difference form is the floored weighted mean. -/
theorem ema_eq {N a last input : ℕ} (hN : 0 < N) (ha : a ≤ N) :
    ema N a last input = (input * (N - a) + last * a) / N := by
  obtain ⟨w, rfl⟩ := Nat.exists_eq_add_of_le ha
  rw [ema, Nat.add_sub_cancel_left]
  split
  · rename_i h
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le h
    rw [Nat.add_sub_cancel_left, show (last + d) * w + last * a = (a + w) * last + d * w by ring,
      Nat.mul_add_div hN]
  · rename_i h
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le (not_le.1 h).le
    rw [Nat.add_sub_cancel_left, show input * w + (input + d) * a = (a + w) * input + d * a by ring,
      Nat.mul_add_div hN]

/-- The average never leaves the range between the old value and the input. -/
theorem ema_between {N a last input : ℕ} (ha : a ≤ N) :
    min last input ≤ ema N a last input ∧ ema N a last input ≤ max last input := by
  have h1 : (input - last) * (N - a) / N ≤ input - last := by
    apply Nat.div_le_of_le_mul; rw [mul_comm N]; exact Nat.mul_le_mul_left _ (Nat.sub_le _ _)
  have h2 : (last - input) * a / N ≤ last - input := by
    apply Nat.div_le_of_le_mul; rw [mul_comm N]; exact Nat.mul_le_mul_left _ ha
  unfold ema
  generalize (input - last) * (N - a) / N = p at *
  generalize (last - input) * a / N = q at *
  rcases le_or_gt last input with h | h
  · rw [ite_eq_left h, min_eq_left h, max_eq_right h]; omega
  · rw [ite_eq_right (not_le.2 h), min_eq_right h.le, max_eq_left h.le]; omega

/-! ## `price_ema` -/

section PriceEma

variable {N v o r a : ℤ}

theorem pos_right {a b : ℤ} (h : 0 < a * b) (ha : 0 < a) : 0 < b := (mul_pos_iff_of_pos_left ha).1 h

/-- Rounding half away from zero, as `(w + signum(w) · N/2) / N` with truncation. -/
def retained (N w : ℤ) : ℤ := (w + w.sign * (N / 2)).tdiv N

theorem retained_nonneg {w : ℤ} (hN : 0 < N) (hw : 0 ≤ w) :
    N * retained N w ≤ w + N / 2 ∧ w + N / 2 < N * retained N w + N ∧ (w = 0 → retained N w = 0) := by
  unfold retained
  rcases hw.lt_or_eq with h | h
  · rw [Int.sign_eq_one_of_pos h, one_mul, Int.tdiv_eq_ediv_of_nonneg (by omega)]
    have h1 := Int.mul_ediv_add_emod (w + N / 2) N
    have h2 := Int.emod_nonneg (w + N / 2) hN.ne'
    have h3 := Int.emod_lt_of_pos (w + N / 2) hN
    exact ⟨by omega, by omega, by omega⟩
  · subst h
    have hz : ((0 : ℤ) + Int.sign 0 * (N / 2)).tdiv N = 0 := by simp
    rw [hz]
    refine ⟨by omega, by omega, fun _ => rfl⟩

theorem retained_neg {w : ℤ} (hN : 0 < N) (hw : w < 0) :
    w - N / 2 ≤ N * retained N w ∧ N * retained N w < w - N / 2 + N := by
  unfold retained
  have h0 : w + w.sign * (N / 2) = -(-w + N / 2) := by rw [Int.sign_eq_neg_one_of_neg hw]; ring
  rw [h0, Int.neg_tdiv, Int.tdiv_eq_ediv_of_nonneg (by omega)]
  have h1 := Int.mul_ediv_add_emod (-w + N / 2) N
  have h2 := Int.emod_nonneg (-w + N / 2) hN.ne'
  have h3 := Int.emod_lt_of_pos (-w + N / 2) hN
  rw [mul_neg]
  constructor <;> omega

/-- `price_ema` past its early returns, for the pair `(v, r)` read as `v + r / N`. -/
def priceEma (N v r o a : ℤ) : ℤ × ℤ :=
  let w := N - a
  let units := |v - o| / N
  let sub := |v - o| % N
  let billionths := (if o > v then sub * w else -(sub * w)) + retained N (r * a)
  let whole := (billionths + N / 2) / N
  let base := if o > v then v + units * w else v - units * w
  (base + whole, billionths - whole * N)

/-- In billionths, the next average is the exact weighted mean, with only the old
remainder's part rounded. -/
theorem priceEma_value :
    let n := priceEma N v r o a
    n.1 * N + n.2 = v * N + (o - v) * (N - a) + retained N (r * a) := by
  intro n
  simp only [n, priceEma]
  have h1 := Int.mul_ediv_add_emod |v - o| N
  generalize |v - o| / N = units at *
  generalize |v - o| % N = sub at *
  split
  · rename_i h
    rw [abs_of_neg (by omega)] at h1
    have : o - v = N * units + sub := by omega
    rw [this]; ring
  · rename_i h
    rw [abs_of_nonneg (by omega)] at h1
    have : o - v = -(N * units + sub) := by omega
    rw [this]; ring

/-- The stored remainder stays in `[-N/2, N/2)`. -/
theorem priceEma_remainder (hN : 0 < N) (he : N % 2 = 0) :
    -(N / 2) ≤ (priceEma N v r o a).2 ∧ (priceEma N v r o a).2 < N / 2 := by
  simp only [priceEma]
  generalize (if o > v then |v - o| % N * (N - a) else -(|v - o| % N * (N - a))) + retained N (r * a) = b
  have h1 := Int.mul_ediv_add_emod (b + N / 2) N
  have h2 := Int.emod_nonneg (b + N / 2) hN.ne'
  have h3 := Int.emod_lt_of_pos (b + N / 2) hN
  rw [mul_comm] at h1
  omega

/-- **The average moves toward the observation and never past it.** With any new
observation it moves by at least one billionth. -/
theorem priceEma_moves (hN : 0 < N) (he : N % 2 = 0) (ha0 : 0 ≤ a) (haN : a < N)
    (hr0 : -(N / 2) ≤ r) (hr1 : r < N / 2) :
    let n := priceEma N v r o a
    (v < o → v * N + r < n.1 * N + n.2 ∧ n.1 * N + n.2 ≤ o * N) ∧
      (o < v → o * N ≤ n.1 * N + n.2 ∧ n.1 * N + n.2 < v * N + r) ∧
        (o = v → |n.1 * N + n.2 - o * N| ≤ |r|) := by
  intro n
  have hval : n.1 * N + n.2 = v * N + (o - v) * (N - a) + retained N (r * a) := priceEma_value
  rw [hval]
  obtain ⟨h, rfl⟩ : ∃ h, N = 2 * h := ⟨N / 2, by omega⟩
  have hh : 0 < h := by omega
  have hhalf : 2 * h / 2 = h := by omega
  rw [hhalf] at hr0 hr1
  obtain ⟨w, rfl⟩ : ∃ w, a = 2 * h - w := ⟨2 * h - a, by ring⟩
  have hw : 1 ≤ w := by omega
  have hsub : 2 * h - (2 * h - w) = w := by ring
  rw [hsub]
  -- Two-sided bounds on the rounded remainder, strict on the side ties do not take.
  have hret : 2 * h * retained (2 * h) (r * (2 * h - w)) ≤ r * (2 * h - w) + h ∧
      r * (2 * h - w) - h ≤ 2 * h * retained (2 * h) (r * (2 * h - w)) ∧
      (r < 0 → 0 < 2 * h - w →
        2 * h * retained (2 * h) (r * (2 * h - w)) < r * (2 * h - w) + h) ∧
      (2 * h - w = 0 → retained (2 * h) (r * (2 * h - w)) = 0) ∧
      (r = 0 → retained (2 * h) (r * (2 * h - w)) = 0) := by
    rcases le_or_gt 0 (r * (2 * h - w)) with hs | hs
    · obtain ⟨b1, b2, b3⟩ := retained_nonneg hN hs
      rw [hhalf] at b1 b2
      refine ⟨b1, by omega, fun hr hpos => ?_, fun hz => b3 (by rw [hz, mul_zero]),
        fun hz => b3 (by rw [hz, zero_mul])⟩
      exact absurd hs (not_le.2 (mul_neg_of_neg_of_pos hr hpos))
    · obtain ⟨b1, b2⟩ := retained_neg hN hs
      rw [hhalf] at b1 b2
      refine ⟨by omega, b1, fun _ _ => by omega, fun hz => ?_, fun hz => ?_⟩
      · rw [hz, mul_zero] at hs; exact absurd hs (lt_irrefl _)
      · rw [hz, zero_mul] at hs; exact absurd hs (lt_irrefl _)
  obtain ⟨u1, u2, u3, u4, u5⟩ := hret
  generalize retained (2 * h) (r * (2 * h - w)) = q at *
  have hpos2 : 0 < 2 * h := hN
  refine ⟨fun hvo => ?_, fun hov => ?_, fun heq => ?_⟩
  · obtain ⟨x, hx⟩ : ∃ x, o - v = x := ⟨_, rfl⟩
    have hx1 : 1 ≤ x := by omega
    rw [hx]
    constructor
    · -- `N (x w + q - r) > 0`.
      have h1 : 0 < 2 * h * (x * w + q - r) := by nlinarith [mul_le_mul_of_nonneg_right hx1 (by omega : 0 ≤ w)]
      have h2 := pos_right h1 hpos2
      omega
    · have ho : o * (2 * h) = v * (2 * h) + x * (2 * h) := by rw [← hx]; ring
      rcases ha0.lt_or_eq with hap | hap
      · have h1 : 0 < 2 * h * (x * (2 * h - w) - q) := by
          nlinarith [mul_le_mul_of_nonneg_right hx1 hap.le]
        have h2 := pos_right h1 hpos2
        nlinarith
      · rw [u4 hap.symm]
        have : w = 2 * h := by omega
        rw [this]; omega
  · obtain ⟨x, hx⟩ : ∃ x, v - o = x := ⟨_, rfl⟩
    have hx1 : 1 ≤ x := by omega
    have hx' : o - v = -x := by omega
    rw [hx']
    have ho : o * (2 * h) = v * (2 * h) - x * (2 * h) := by rw [← hx]; ring
    constructor
    · rcases ha0.lt_or_eq with hap | hap
      · have h1 : 0 ≤ 2 * h * (x * (2 * h - w) + q) := by
          nlinarith [mul_le_mul_of_nonneg_right hx1 hap.le]
        have h2 := nonneg_of_mul_nonneg_right h1 hpos2
        nlinarith
      · rw [u4 hap.symm]
        have : w = 2 * h := by omega
        rw [this]; nlinarith
    · have hxw : w ≤ x * w := by nlinarith
      have h1 : 0 < 2 * h * (w + r - q) := by
        rcases lt_or_ge r 0 with hrn | hrp
        · rcases ha0.lt_or_eq with hap | hap
          · have := u3 hrn hap; nlinarith
          · rw [u4 hap.symm]
            have : w = 2 * h := by omega
            rw [this]; nlinarith
        · nlinarith
      have h2 := pos_right h1 hpos2
      linarith
  · subst heq
    have hz : o * (2 * h) + (o - o) * w + q - o * (2 * h) = q := by ring
    rw [hz]
    rcases lt_trichotomy r 0 with hr | hr | hr
    · rw [abs_of_neg hr, abs_le]
      constructor
      · have h1 : 0 < 2 * h * (q - r + 1) := by nlinarith
        have h2 := pos_right h1 hpos2
        omega
      · have h1 : 0 < 2 * h * (-r - q + 1) := by nlinarith
        have h2 := pos_right h1 hpos2
        omega
    · rw [u5 hr, hr]
    · rw [abs_of_pos hr, abs_le]
      constructor
      · have h1 : 0 < 2 * h * (q + r + 1) := by nlinarith
        have h2 := pos_right h1 hpos2
        omega
      · have h1 : 0 < 2 * h * (r - q + 1) := by nlinarith
        have h2 := pos_right h1 hpos2
        omega

/-- **The stored price stays between the previous price and the observation.** A price
that starts at one unit or more can never reach zero. -/
theorem priceEma_between (hN : 0 < N) (he : N % 2 = 0) (ha0 : 0 ≤ a) (haN : a < N)
    (hr0 : -(N / 2) ≤ r) (hr1 : r < N / 2) :
    min v o ≤ (priceEma N v r o a).1 ∧ (priceEma N v r o a).1 ≤ max v o := by
  obtain ⟨m1, m2, m3⟩ := priceEma_moves (v := v) (o := o) hN he ha0 haN hr0 hr1
  obtain ⟨r1, r2⟩ := priceEma_remainder (v := v) (r := r) (o := o) (a := a) hN he
  have hv : (priceEma N v r o a).1 * N + (priceEma N v r o a).2 =
      v * N + (o - v) * (N - a) + retained N (r * a) := priceEma_value
  generalize (priceEma N v r o a).1 = p at *
  generalize (priceEma N v r o a).2 = q at *
  -- Bounds on `p N + q` give bounds on `p`, since `q` is within half a unit.
  have key : ∀ m : ℤ, m * N - N / 2 ≤ p * N + q → m ≤ p := by
    intro m hm
    have h1 : 0 < N * (p - m + 1) := by
      have : N * (p - m + 1) = p * N - m * N + N := by ring
      omega
    have h2 := pos_right h1 hN
    omega
  have key' : ∀ m : ℤ, p * N + q < m * N + N / 2 → p ≤ m := by
    intro m hm
    have h1 : 0 < N * (m - p + 1) := by
      have : N * (m - p + 1) = m * N - p * N + N := by ring
      omega
    have h2 := pos_right h1 hN
    omega
  rcases lt_trichotomy v o with h | h | h
  · obtain ⟨l, u⟩ := m1 h
    rw [min_eq_left h.le, max_eq_right h.le]
    exact ⟨key v (by omega), key' o (by omega)⟩
  · have hb := m3 h.symm
    subst h
    rw [min_self, max_self]
    have hrabs : |r| ≤ N / 2 := by rw [abs_le]; omega
    rw [abs_le] at hb
    refine ⟨key v (by omega), ?_⟩
    rcases hrabs.lt_or_eq with hlt | heq
    · exact key' v (by omega)
    · -- Only `r = -N/2` attains the bound, and then the average cannot rise above `v`.
      have hrn : r = -(N / 2) := by
        rcases abs_cases r with ⟨h1, -⟩ | ⟨h1, -⟩ <;> omega
      by_contra hc
      push Not at hc
      have hneg : retained N (r * a) ≤ 0 := by
        rcases ha0.lt_or_eq with hap | hap
        · have hw : r * a < 0 := mul_neg_of_neg_of_pos (by omega) hap
          obtain ⟨-, b2⟩ := retained_neg hN hw
          have : 0 < N * (1 - retained N (r * a)) := by nlinarith
          have h2 := pos_right this hN
          omega
        · rw [← hap, mul_zero, (retained_nonneg hN le_rfl).2.2 rfl]
      have hge : (v + 1) * N ≤ p * N := mul_le_mul_of_nonneg_right (by omega) hN.le
      rw [sub_self, zero_mul, add_zero] at hv
      have h3 : (v + 1) * N = v * N + N := by ring
      omega
  · obtain ⟨l, u⟩ := m2 h
    rw [min_eq_right h.le, max_eq_left h.le]
    exact ⟨key o (by omega), key' v (by omega)⟩

end PriceEma

/-! ## `health_bps` -/

/-- `health_bps` with `limit = u64::MAX`, scale `B` and word bound `W = 2^128`. -/
def health (W B limit value debt : ℕ) : ℕ :=
  if debt = 0 then limit
  else if value * B < W then min (value * B / debt) limit
  else if limit / B < value / debt then limit
  else min (value * B / debt) limit

/-- The overflow path only skips a division whose result is over the limit. -/
theorem health_eq {W B limit value debt : ℕ} (hB : 0 < B) (hd : 0 < debt) :
    health W B limit value debt = min (value * B / debt) limit := by
  unfold health
  rw [ite_eq_right hd.ne']
  split
  · rfl
  split
  · rename_i h
    symm; rw [min_eq_right_iff, Nat.le_div_iff_mul_le hd]
    have h1 := Nat.lt_div_mul_add (a := limit) hB
    have h2 : value / debt * debt ≤ value := Nat.div_mul_le_self _ _
    calc limit * debt ≤ (limit / B * B + B) * debt := Nat.mul_le_mul_right _ h1.le
      _ = (limit / B + 1) * debt * B := by ring
      _ ≤ value / debt * debt * B := Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ h)
      _ ≤ value * B := Nat.mul_le_mul_right _ h2
  · rfl

/-! ## `taylor_exp` for a negative argument -/

/-- The terms, dropped to zero if a product leaves the word. -/
def term (W N y : ℕ) : ℕ → ℕ
  | 0 => N
  | i + 1 => if term W N y i * y < W then term W N y i * y / ((i + 1) * N) else 0

/-- The saturating partial sum. -/
def partialSum (W N y : ℕ) : ℕ → ℕ
  | 0 => N
  | i + 1 => min (partialSum W N y i + term W N y (i + 1)) (W - 1)

/-- The power loop, pinned to the word maximum on overflow. -/
def power (W N s : ℕ) : ℕ → ℕ
  | 0 => N
  | k + 1 => if power W N s k * s < W then power W N s k * s / N else W - 1

/-- `taylor_exp(-x, N, terms)`. -/
def decay (W N terms x : ℕ) : ℕ := N * N / power W N (partialSum W N (x / 10) terms) 10

section Decay

variable {W N : ℕ}

theorem term_le (hN : 0 < N) (y : ℕ) : ∀ i, (term W N y i : ℝ) ≤ N * (((y : ℝ) / N) ^ i / i.factorial) := by
  intro i
  have hN' : (0 : ℝ) < N := by exact_mod_cast hN
  induction i with
  | zero => simp [term]
  | succ i ih =>
    unfold term
    split
    · have hd : (0 : ℝ) < ((i + 1) * N : ℕ) := by positivity
      refine (Nat.cast_div_le).trans ?_
      rw [div_le_iff₀ hd]
      push_cast
      calc (term W N y i : ℝ) * y ≤ N * (((y : ℝ) / N) ^ i / i.factorial) * y := by gcongr
        _ = N * (((y : ℝ) / N) ^ (i + 1) / (i + 1).factorial) * ((i + 1) * N) := by
            rw [Nat.factorial_succ, pow_succ]; push_cast; field_simp
    · simp only [Nat.cast_zero]; positivity

theorem partialSum_le (hN : 0 < N) (y : ℕ) (n : ℕ) :
    (partialSum W N y n : ℝ) ≤ N * Real.exp ((y : ℝ) / N) := by
  have hN' : (0 : ℝ) < N := by exact_mod_cast hN
  have hsum : ∀ n, (partialSum W N y n : ℝ) ≤ N * ∑ i ∈ range (n + 1), ((y : ℝ) / N) ^ i / i.factorial := by
    intro n
    induction n with
    | zero => simp [partialSum]
    | succ n ih =>
      rw [sum_range_succ, mul_add]
      have h1 : (partialSum W N y (n + 1) : ℝ) ≤ partialSum W N y n + term W N y (n + 1) := by
        have : partialSum W N y (n + 1) ≤ partialSum W N y n + term W N y (n + 1) := by
          rw [partialSum]; exact min_le_left _ _
        exact_mod_cast this
      exact h1.trans (add_le_add ih (term_le hN y (n + 1)))
  refine (hsum n).trans ?_
  gcongr
  exact Real.sum_le_exp_of_nonneg (by positivity) _

theorem le_partialSum (hW : N < W) (y n : ℕ) : N ≤ partialSum W N y n := by
  induction n with
  | zero => exact le_rfl
  | succ n ih => rw [partialSum]; exact le_min (ih.trans (Nat.le_add_right _ _)) (by omega)

theorem le_power (hN : 0 < N) (hW : N < W) {s : ℕ} (hs : N ≤ s) (k : ℕ) : N ≤ power W N s k := by
  induction k with
  | zero => exact le_rfl
  | succ k ih =>
    rw [power]; split
    · rw [Nat.le_div_iff_mul_le hN]; exact Nat.mul_le_mul ih hs
    · omega

/-- **The decay factor is a proper weight and never decays too fast.** It lies in
`[0, N]`, and is at least the exact `N · e^(-x/N)` rounded down, for every argument. -/
theorem decay_bounds (hN : 0 < N) (hW : N * N * N < W) (terms x : ℕ) :
    decay W N terms x ≤ N ∧ ⌊(N : ℝ) * Real.exp (-(x / N : ℝ))⌋₊ ≤ decay W N terms x := by
  have hN' : (0 : ℝ) < N := by exact_mod_cast hN
  have hNW : N < W := lt_of_le_of_lt (by nlinarith [Nat.mul_pos hN hN]) hW
  unfold decay
  have hs := partialSum_le (W := W) hN (x / 10) terms
  have hs' := le_partialSum (W := W) (N := N) hNW (x / 10) terms
  generalize partialSum W N (x / 10) terms = s at *
  have hpos : 0 < power W N s 10 := lt_of_lt_of_le hN (le_power hN hNW hs' 10)
  constructor
  · apply Nat.div_le_of_le_mul
    exact Nat.mul_le_mul_right _ (le_power hN hNW hs' 10)
  set z : ℝ := ((x / 10 : ℕ) : ℝ) / N with hz
  have hz0 : 0 ≤ z := by positivity
  have hzx : 10 * z ≤ x / N := by
    rw [hz, ← mul_div_assoc]
    gcongr
    exact_mod_cast Nat.mul_div_le x 10
  -- Either every product fits and the power is bounded by the exponential, or the exact
  -- factor is already below one unit.
  have hcase : ∀ k ≤ 10, (power W N s k : ℝ) ≤ N * Real.exp (k * z) ∨ (N : ℝ) * Real.exp (-(10 * z)) < 1 := by
    intro k
    induction k with
    | zero => intro _; left; simp [power]
    | succ k ih =>
      intro hk
      rcases ih (by omega) with h | h
      · have hprod : (power W N s k : ℝ) * s ≤ N * N * Real.exp ((k + 1 : ℕ) * z) := by
          calc (power W N s k : ℝ) * s ≤ (N * Real.exp (k * z)) * (N * Real.exp z) := by gcongr
            _ = N * N * Real.exp ((k + 1 : ℕ) * z) := by
                rw [show ((k + 1 : ℕ) : ℝ) * z = k * z + z by push_cast; ring, Real.exp_add]; ring
        rw [power]
        split
        · left
          refine (Nat.cast_div_le).trans ?_
          rw [div_le_iff₀ hN']; push_cast
          refine hprod.trans (le_of_eq ?_)
          push_cast; ring
        · rename_i hover
          right
          have h1 : (W : ℝ) ≤ N * N * Real.exp ((k + 1 : ℕ) * z) := by
            refine le_trans ?_ hprod
            exact_mod_cast not_lt.1 hover
          have h2 : Real.exp ((k + 1 : ℕ) * z) ≤ Real.exp (10 * z) := by
            apply Real.exp_le_exp.2
            have : ((k + 1 : ℕ) : ℝ) ≤ 10 := by exact_mod_cast hk
            exact mul_le_mul_of_nonneg_right this hz0
          have h3 : (N : ℝ) * N * N < N * N * Real.exp (10 * z) := by
            have h4 : (N : ℝ) * N * N < W := by exact_mod_cast hW
            exact h4.trans_le (h1.trans (by gcongr))
          have h5 : (N : ℝ) < Real.exp (10 * z) := lt_of_mul_lt_mul_left h3 (by positivity)
          rw [Real.exp_neg, ← div_eq_mul_inv, div_lt_one (Real.exp_pos _)]
          exact h5
      · right; exact h
  have hmono : (N : ℝ) * Real.exp (-(x / N : ℝ)) ≤ N * Real.exp (-(10 * z)) := by
    gcongr
  rcases hcase 10 le_rfl with h | h
  · rw [Nat.le_div_iff_mul_le hpos]
    have h1 : (⌊(N : ℝ) * Real.exp (-(x / N : ℝ))⌋₊ : ℝ) ≤ N * Real.exp (-(10 * z)) :=
      (Nat.floor_le (by positivity)).trans hmono
    have h2 : (⌊(N : ℝ) * Real.exp (-(x / N : ℝ))⌋₊ : ℝ) * power W N s 10 ≤ N * N := by
      calc _ ≤ (N * Real.exp (-(10 * z))) * (N * Real.exp ((10 : ℕ) * z)) := by gcongr
        _ = N * N * (Real.exp (-(10 * z)) * Real.exp (10 * z)) := by push_cast; ring
        _ = N * N := by rw [← Real.exp_add]; simp
    exact_mod_cast h2
  · have h0 : ⌊(N : ℝ) * Real.exp (-(x / N : ℝ))⌋₊ = 0 := by
      rw [Nat.floor_eq_zero]; exact hmono.trans_lt h
    rw [h0]; exact Nat.zero_le _

end Decay

end Risk

end Dusk
