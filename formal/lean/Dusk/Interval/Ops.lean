import Dusk.Interval.Basic
import Dusk.Arithmetic.Sqrt
import Mathlib.Analysis.SpecialFunctions.Sqrt

/-!
# Division, scaling and square roots of intervals
-/

namespace Dusk

namespace Interval

variable {i j k : Interval} {x y : ℝ}

def narrowEnds (o : Option Interval) : Option Interval := o.bind fun i =>
  if i.lo.natAbs < 2^127 ∧ i.hi.natAbs < 2^127 then some i else none

theorem narrowed_some {o : Option Interval} {k : Interval} :
    narrowEnds o = some k ↔ o = some k ∧ k.lo.natAbs < 2^127 ∧ k.hi.natAbs < 2^127 := by
  cases o with
  | none => simp [narrowEnds]
  | some i =>
    by_cases h : i = k
    · subst i; simp [narrowEnds]
    · simp [narrowEnds, h]

/-- Intermediate bounds, before conversion into signed endpoints. -/
def unsignedEndpoints (n d : ℕ) : Option Interval := do
  let lo ← unsignedRatio n (2 ^ 56) d false
  let hi ← unsignedRatio n (2 ^ 56) d true
  return ⟨lo, hi⟩

/-- Every caller, including the oracle models, checks both endpoints. -/
def ratio (n d : ℕ) := narrowEnds (unsignedEndpoints n d)

theorem ratio_has {n d : ℕ} (h : ratio n d = some k) : k.Has ((n : ℝ) / d) := by
  have h := (narrowed_some.mp h).1
  unfold unsignedEndpoints at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
  obtain ⟨lo, hlo, hi, hhi, rfl⟩ := h
  obtain ⟨hd, rfl⟩ := unsignedRatio_eq hlo
  obtain ⟨-, rfl⟩ := unsignedRatio_eq hhi
  have h := cdiv_bound (p := n * 2 ^ 56) hd
  have e : ((n * 2 ^ 56 : ℕ) : ℝ) / d = (n : ℝ) / d * 2 ^ 56 := by push_cast; ring
  rw [e] at h
  simp only [Bool.false_eq_true, ite_false, ite_true, Has, Int.cast_natCast]
  exact h

/-- `Interval::ratio_of_products`: `n1 n2 / (d1 d2)` as one quotient, within a unit. The numerator
`n1 n2 2^56` must fit 256 bits, the denominator must not be zero, and the quotient must have fewer
than 127 bits. The upper end is the floor plus one when the division leaves a remainder. -/
def ratioOfProducts (n1 n2 d1 d2 : ℕ) : Option Interval :=
  let numerator := n1 * n2 * 2 ^ 56
  let denominator := d1 * d2
  if numerator < 2 ^ 256 ∧ 0 < denominator ∧ numerator / denominator < 2 ^ 126 then
    some ⟨(numerator / denominator : ℕ), (cdiv numerator denominator : ℕ)⟩
  else none

theorem ratioOfProducts_has {n1 n2 d1 d2 : ℕ} (h : ratioOfProducts n1 n2 d1 d2 = some k) :
    k.Has ((n1 : ℝ) * n2 / (d1 * d2)) := by
  unfold ratioOfProducts at h
  dsimp only at h
  split at h
  swap
  · cases h
  rename_i hc
  cases h
  have h := cdiv_bound (p := n1 * n2 * 2 ^ 56) hc.2.1
  have e : ((n1 * n2 * 2 ^ 56 : ℕ) : ℝ) / ((d1 * d2 : ℕ) : ℝ) = (n1 : ℝ) * n2 / (d1 * d2) * 2 ^ 56 := by
    push_cast; ring
  rw [e] at h
  simp only [Has, Int.cast_natCast]
  exact h

/-- `div` with a positive divisor. -/
def divPositive (i j : Interval) : Option Interval :=
  if 0 ≤ i.lo then do
    let lo ← roundedRatio i.lo one j.hi false
    let hi ← roundedRatio i.hi one j.lo true
    return ⟨lo, hi⟩
  else do
    let lo ← roundedRatio i.lo one j.lo false
    let hi ← roundedRatio i.hi one (if i.hi ≤ 0 then j.hi else j.lo) true
    return ⟨lo, hi⟩

def div (i j : Interval) : Option Interval :=
  if 0 < j.lo ∨ j.hi < 0 then
    if j.hi < 0 then divPositive i.neg j.neg else divPositive i j
  else none

theorem divPositive_has (hj : 0 < j.lo) (hx : i.Has x) (hy : j.Has y)
    (h : divPositive i j = some k) : k.Has (x / y) := by
  have hord := hy.ordered
  obtain ⟨X, hX⟩ : ∃ X, x * 2 ^ 56 = X := ⟨_, rfl⟩
  obtain ⟨Y, hY⟩ : ∃ Y, y * 2 ^ 56 = Y := ⟨_, rfl⟩
  obtain ⟨x1, x2⟩ := hx
  obtain ⟨y1, y2⟩ := hy
  rw [hX] at x1 x2
  rw [hY] at y1 y2
  have hjr : (0 : ℝ) < j.lo := by exact_mod_cast hj
  have hhr : (0 : ℝ) < j.hi := by exact_mod_cast hj.trans_le hord
  have hYp : 0 < Y := hjr.trans_le y1
  have hq : x / y * 2 ^ 56 = X * 2 ^ 56 / Y := by rw [← hX, ← hY]; field_simp
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  -- Compare `X / Y` with a ratio of endpoints.
  have lower : ∀ {a b q : ℤ}, roundedRatio a one b false = some q → (0 : ℝ) < b →
      (a : ℝ) * Y ≤ X * b → (q : ℝ) ≤ x / y * 2 ^ 56 := by
    intro a b q hr hb hab
    have h1 := (roundedRatio_bound hr).2
    simp only [Bool.false_eq_true, ite_false, one, Int.cast_pow, Int.cast_ofNat] at h1
    rw [hq]
    refine h1.trans ?_
    rw [div_le_div_iff₀ hb hYp]
    nlinarith
  have upper : ∀ {a b q : ℤ}, roundedRatio a one b true = some q → (0 : ℝ) < b →
      X * b ≤ (a : ℝ) * Y → x / y * 2 ^ 56 ≤ (q : ℝ) := by
    intro a b q hr hb hab
    have h1 := (roundedRatio_bound hr).2
    simp only [ite_true, one, Int.cast_pow, Int.cast_ofNat] at h1
    rw [hq]
    refine le_trans ?_ h1
    rw [div_le_div_iff₀ hYp hb]
    nlinarith
  unfold divPositive at h
  split at h
  · rename_i h0
    have h0r : (0 : ℝ) ≤ i.lo := by exact_mod_cast h0
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
    obtain ⟨lo, hlo, hi, hhi, rfl⟩ := h
    exact ⟨lower hlo hhr (by nlinarith), upper hhi hjr (by nlinarith)⟩
  · rename_i h0
    have h0r : (i.lo : ℝ) < 0 := by exact_mod_cast not_le.1 h0
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
    obtain ⟨lo, hlo, hi, hhi, rfl⟩ := h
    refine ⟨lower hlo hjr (by nlinarith), ?_⟩
    split at hhi
    · rename_i h1
      have h1r : (i.hi : ℝ) ≤ 0 := by exact_mod_cast h1
      exact upper hhi hhr (by nlinarith)
    · rename_i h1
      have h1r : (0 : ℝ) < i.hi := by exact_mod_cast not_le.1 h1
      exact upper hhi hjr (by nlinarith)

theorem div_has (hx : i.Has x) (hy : j.Has y) (h : div i j = some k) : k.Has (x / y) := by
  unfold div at h
  split at h
  swap
  · cases h
  rename_i h0
  split at h
  · rename_i h1
    have hn : 0 < j.neg.lo := by unfold neg; dsimp only; omega
    have := divPositive_has hn (neg_has hx) (neg_has hy) h
    rwa [neg_div_neg_eq] at this
  · rename_i h1
    exact divPositive_has (h0.resolve_right h1) hx hy h

/-- A nonzero divisor is certified by the check itself. -/
theorem div_ne_zero (hy : j.Has y) (h : div i j = some k) : y ≠ 0 := by
  unfold div at h
  split at h
  swap
  · cases h
  rename_i h0
  rintro rfl
  have h1 := hy.1; have h2 := hy.2
  rw [zero_mul] at h1 h2
  have h1' : j.lo ≤ 0 := by exact_mod_cast h1
  have h2' : 0 ≤ j.hi := by exact_mod_cast h2
  omega

/-- `scale`. -/
def scale (i : Interval) (n : ℤ) : Interval := ⟨min (i.lo * n) (i.hi * n), max (i.lo * n) (i.hi * n)⟩

theorem scale_has (hx : i.Has x) (n : ℤ) : (i.scale n).Has (x * n) := by
  have h := mul_between (c := (n : ℝ)) hx.1 hx.2
  have e : x * n * 2 ^ 56 = n * (x * 2 ^ 56) := by ring
  unfold Has scale
  push_cast
  rw [e, mul_comm (i.lo : ℝ), mul_comm (i.hi : ℝ)]
  exact h

/-- `divide_integer`. Both paths of the program are Euclidean division. -/
def divideInteger (i : Interval) (n : ℤ) : Option Interval :=
  if 0 < n then some ⟨i.lo / n, i.hi / n + if i.hi % n = 0 then 0 else 1⟩ else none

theorem divideInteger_has {n : ℤ} (hx : i.Has x) (h : divideInteger i n = some k) :
    0 < n ∧ k.Has (x / n) := by
  unfold divideInteger at h
  split at h
  swap
  · cases h
  rename_i hn
  cases h
  refine ⟨hn, ?_⟩
  have hnr : (0 : ℝ) < n := by exact_mod_cast hn
  have e : x / n * 2 ^ 56 = x * 2 ^ 56 / n := by ring
  constructor
  · rw [e, le_div_iff₀ hnr]
    refine le_trans ?_ hx.1
    exact_mod_cast Int.ediv_mul_le i.lo hn.ne'
  · rw [e, div_le_iff₀ hnr]
    refine hx.2.trans ?_
    have h1 : i.hi ≤ (i.hi / n + if i.hi % n = 0 then 0 else 1) * n := by
      have h2 := Int.emod_add_mul_ediv i.hi n
      have h3 := Int.emod_lt_of_pos i.hi hn
      split <;> nlinarith
    exact_mod_cast h1

/-- `widen`. -/
def widen (i : Interval) (r : ℤ) : Option Interval :=
  if 0 ≤ r then some ⟨i.lo - r, i.hi + r⟩ else none

/-- Widening by `r` units keeps every value within `r` units of a member. -/
theorem widen_has {r : ℤ} (hx : i.Has x) (h : widen i r = some k)
    (hy : |y - x| * 2 ^ 56 ≤ r) : k.Has y := by
  unfold widen at h
  split at h
  swap
  · cases h
  cases h
  have h1 := abs_le.1 (le_refl |y - x|)
  unfold Has at *
  push_cast
  constructor <;> nlinarith [hx.1, hx.2]

/-! ## Square root -/

/-- Newton iteration from above, as both paths of `sqrt_q56` run it. -/
def newtonRoot (n : ℕ) : ℕ → ℕ → Option ℕ
  | 0, _ => none
  | fuel + 1, x =>
    let y := (x + n / x) / 2
    if x ≤ y then some x else newtonRoot n fuel y

theorem newtonRoot_eq {n r : ℕ} (hn : 0 < n) : ∀ (fuel x : ℕ), Nat.sqrt n ≤ x →
    newtonRoot n fuel x = some r → r = Nat.sqrt n := by
  intro fuel
  induction fuel with
  | zero => intro x _ h; cases h
  | succ fuel ih =>
    intro x hx h
    have hx0 : 0 < x := lt_of_lt_of_le (Nat.sqrt_pos.2 hn) hx
    unfold newtonRoot at h
    dsimp only at h
    split at h
    · rename_i hxy
      cases h
      apply le_antisymm _ hx
      rw [Nat.le_sqrt]
      have h1 : r ≤ n / r := by omega
      exact (Nat.le_div_iff_mul_le hx0).1 h1
    · exact ih _ (sqrt_le_newton hx0) h

/-- `sqrt_q56`: the root of a Q56 number, rounded down or up. -/
def sqrtQ56 (value : ℕ) (up : Bool) : Option ℕ :=
  if value = 0 then some 0
  else
    let n := value * 2 ^ 56
    let seed :=
      if n < 2 ^ 128 then 2 ^ ((Nat.size n + 1) / 2)
      else
        let half := (Nat.size n - 128 + 1) / 2
        (Nat.sqrt (n / 2 ^ (half * 2)) + 1) * 2 ^ half
    (newtonRoot n 16 seed).map fun x => x + if up && x * x != n then 1 else 0

theorem sqrtQ56_eq {value r : ℕ} {up : Bool} (h : sqrtQ56 value up = some r) :
    r = Nat.sqrt (value * 2 ^ 56) +
      if up ∧ Nat.sqrt (value * 2 ^ 56) * Nat.sqrt (value * 2 ^ 56) ≠ value * 2 ^ 56 then 1 else 0 := by
  unfold sqrtQ56 at h
  split at h
  · rename_i h0; cases h; subst h0; simp
  rename_i h0
  have hn : 0 < value * 2 ^ 56 := Nat.mul_pos (by omega) (by positivity)
  dsimp only at h
  generalize value * 2 ^ 56 = n at *
  rw [Option.map_eq_some_iff] at h
  obtain ⟨x, hx, h⟩ := h
  have hseed : Nat.sqrt n ≤ (if n < 2 ^ 128 then 2 ^ ((Nat.size n + 1) / 2)
      else (Nat.sqrt (n / 2 ^ ((Nat.size n - 128 + 1) / 2 * 2)) + 1) * 2 ^ ((Nat.size n - 128 + 1) / 2)) := by
    split
    · apply le_of_lt
      rw [Nat.sqrt_lt, ← pow_add]
      exact lt_of_lt_of_le (Nat.lt_size_self n) (Nat.pow_le_pow_right (by norm_num) (by omega))
    · generalize (Nat.size n - 128 + 1) / 2 = half
      apply le_of_lt
      rw [Nat.sqrt_lt]
      have h1 : n / 2 ^ (half * 2) < (Nat.sqrt (n / 2 ^ (half * 2)) + 1) * (Nat.sqrt (n / 2 ^ (half * 2)) + 1) :=
        Nat.lt_succ_sqrt _
      rw [Nat.div_lt_iff_lt_mul (by positivity)] at h1
      calc n < _ := h1
        _ = _ := by rw [mul_comm half 2, two_mul, pow_add]; ring
  have := newtonRoot_eq hn 16 _ hseed hx
  subst this
  rw [← h]
  cases up <;> simp

/-- The upper end of `Interval::sqrt`. A positive lower root `L` is reused
through `√n ≤ L + (n - L²) / 2L`. -/
def upperRoot (hi lower : ℕ) : Option ℕ :=
  let residual := hi * 2 ^ 56 - lower * lower
  if 0 < lower ∧ residual < 2 ^ 128 then
    some (lower + residual / (2 * lower) + if residual % (2 * lower) = 0 then 0 else 1)
  else sqrtQ56 hi true

/-- `Interval::sqrt`. -/
def sqrt (i : Interval) : Option Interval :=
  if 0 ≤ i.lo then do
    let lower ← sqrtQ56 i.lo.toNat false
    let upper ← upperRoot i.hi.toNat lower
    return ⟨lower, upper⟩
  else none

theorem sqrtQ56_down {value r : ℕ} (h : sqrtQ56 value false = some r) :
    (r : ℝ) ≤ √(value * 2 ^ 56) := by
  have := sqrtQ56_eq h
  simp only [Bool.false_eq_true, false_and, ite_false, add_zero] at this
  subst this
  apply Real.le_sqrt_of_sq_le
  rw [sq]
  exact_mod_cast Nat.sqrt_le (value * 2 ^ 56)

theorem sqrtQ56_up {value r : ℕ} (h : sqrtQ56 value true = some r) :
    √(value * 2 ^ 56 : ℝ) ≤ r := by
  have := sqrtQ56_eq h
  subst this
  rw [Real.sqrt_le_left (Nat.cast_nonneg _)]
  have h1 : value * 2 ^ 56 < (Nat.sqrt (value * 2 ^ 56) + 1) * (Nat.sqrt (value * 2 ^ 56) + 1) :=
    Nat.lt_succ_sqrt _
  have h2 : (value * 2 ^ 56 : ℝ) = ((value * 2 ^ 56 : ℕ) : ℝ) := by
    simp only [Nat.cast_mul, Nat.cast_pow, Nat.cast_ofNat]
  rw [h2]
  generalize value * 2 ^ 56 = n at *
  rw [sq]
  split
  · exact_mod_cast h1.le
  · rename_i h3
    have h3 : Nat.sqrt n * Nat.sqrt n = n := by simpa using h3
    rw [add_zero]
    exact_mod_cast h3.ge

theorem upperRoot_up {hi lower r : ℕ} (hle : lower * lower ≤ hi * 2 ^ 56)
    (h : upperRoot hi lower = some r) : √(hi * 2 ^ 56 : ℝ) ≤ r := by
  unfold upperRoot at h
  dsimp only at h
  split at h
  swap
  · exact sqrtQ56_up h
  rename_i h0
  have hL : 0 < 2 * lower := by omega
  have hLr : (0 : ℝ) < lower := by exact_mod_cast h0.1
  cases h
  -- The integer ceiling of the residual term.
  have h1 : hi * 2 ^ 56 - lower * lower ≤
      cdiv (hi * 2 ^ 56 - lower * lower) (2 * lower) * (2 * lower) := (cdiv_le_iff hL).1 le_rfl
  unfold cdiv at h1
  rw [add_assoc]
  generalize (hi * 2 ^ 56 - lower * lower) / (2 * lower) +
    (if (hi * 2 ^ 56 - lower * lower) % (2 * lower) = 0 then 0 else 1) = c at *
  have h2 : hi * 2 ^ 56 ≤ lower * lower + c * (2 * lower) := by omega
  have h3 : (hi * 2 ^ 56 : ℝ) ≤ lower * lower + c * (2 * lower) := by exact_mod_cast h2
  rw [Real.sqrt_le_left (by positivity)]
  push_cast
  nlinarith [sq_nonneg (c : ℝ)]

theorem sqrt_has (hx : i.Has x) (h : sqrt i = some k) : k.Has (√x) := by
  unfold sqrt at h
  split at h
  swap
  · cases h
  rename_i h0
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
  obtain ⟨lower, hlo, upper, hup, rfl⟩ := h
  have hord := hx.ordered
  obtain ⟨a, ha⟩ : ∃ a : ℕ, i.lo = a := ⟨_, (Int.toNat_of_nonneg h0).symm⟩
  obtain ⟨b, hb⟩ : ∃ b : ℕ, i.hi = b := ⟨_, (Int.toNat_of_nonneg (h0.trans hord)).symm⟩
  obtain ⟨x1, x2⟩ := hx
  rw [ha] at hlo x1 hord
  rw [hb] at hup x2 hord
  simp only [Int.toNat_natCast, Int.cast_natCast] at hlo hup x1 x2
  have hab : a ≤ b := by exact_mod_cast hord
  have hroot : √x * 2 ^ 56 = √(x * 2 ^ 56 * 2 ^ 56) := by
    rw [mul_assoc, ← sq, Real.sqrt_mul' _ (by positivity), Real.sqrt_sq (by positivity)]
  have hle : lower * lower ≤ b * 2 ^ 56 := by
    have := sqrtQ56_eq hlo
    simp only [Bool.false_eq_true, false_and, ite_false, add_zero] at this
    subst this
    exact (Nat.sqrt_le _).trans (Nat.mul_le_mul_right _ hab)
  unfold Has
  rw [hroot]
  simp only [Int.cast_natCast]
  constructor
  · exact (sqrtQ56_down hlo).trans (Real.sqrt_le_sqrt (by gcongr))
  · exact le_trans (Real.sqrt_le_sqrt (by gcongr)) (upperRoot_up hle hup)

end Interval

end Dusk
