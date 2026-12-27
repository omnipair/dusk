import Dusk.Interval.Log
import Mathlib.Analysis.Complex.ExponentialBounds

/-!
# Exponential

`exp_point` removes a multiple of `ln 2`, sums 24 floored Taylor terms on
`[0, 0.7)` and adds a fixed allowance of 128 units plus three times the width of
the reduced argument. Floors cost at most 48 units and the omitted tail less than
one, so the allowance is sufficient.
-/

namespace Dusk

namespace Interval

open Finset

variable {i k : Interval} {x : ℝ}

/-! ## The series loop -/

/-- The loop of `exp_point` from step `k`, without the leading `ONE`. -/
def expLoop (r : ℕ) : ℕ → ℕ → ℕ → ℕ
  | 0, _, _ => 0
  | fuel + 1, k, term =>
    if term = 0 then 0
    else
      let term := term * r / 2 ^ 56 % 2 ^ 64 / k
      term + expLoop r fuel (k + 1) term

/-- Term `k`, without the early exit or the cast. -/
def expTerm (r : ℕ) : ℕ → ℕ
  | 0 => 2 ^ 56
  | k + 1 => expTerm r k * r / 2 ^ 56 / (k + 1)

theorem expTerm_le {r : ℕ} (hr : r < 2 ^ 56) (k : ℕ) : expTerm r k ≤ 2 ^ 56 := by
  induction k with
  | zero => exact le_rfl
  | succ k ih =>
    unfold expTerm
    refine (Nat.div_le_self _ _).trans ?_
    apply Nat.div_le_of_le_mul
    exact Nat.mul_le_mul ih hr.le

theorem expLoop_eq {r : ℕ} (hr : r < 2 ^ 56) : ∀ fuel k : ℕ,
    expLoop r fuel (k + 1) (expTerm r k) = ∑ m ∈ range fuel, expTerm r (k + 1 + m) := by
  intro fuel
  induction fuel with
  | zero => intro k; rfl
  | succ fuel ih =>
    intro k
    unfold expLoop
    have hcast : expTerm r k * r / 2 ^ 56 % 2 ^ 64 / (k + 1) = expTerm r (k + 1) := by
      have h1 : expTerm r k * r / 2 ^ 56 ≤ 2 ^ 56 := by
        apply Nat.div_le_of_le_mul
        exact Nat.mul_le_mul (expTerm_le hr k) hr.le
      rw [Nat.mod_eq_of_lt (lt_of_le_of_lt h1 (by norm_num))]
      rfl
    dsimp only
    rw [hcast, ih, sum_range_succ']
    split
    · rename_i h0
      have hz : ∀ m, expTerm r (k + 1 + m) = 0 := by
        intro m
        induction m with
        | zero => rw [add_zero]; unfold expTerm; rw [h0]; simp
        | succ m ihm => rw [← add_assoc]; unfold expTerm; rw [ihm]; simp
      have hz' : expTerm r (k + 1) = 0 := hz 0
      simp [hz, hz']
    · rw [add_comm, add_zero]
      congr 1
      apply sum_congr rfl
      intro m _
      rw [show k + 1 + 1 + m = k + 1 + (m + 1) by ring]

/-- Every floored term is within two units of the exact one. -/
theorem expTerm_error {r : ℕ} (hr : (r : ℝ) / 2 ^ 56 ≤ 7 / 10) (k : ℕ) :
    (expTerm r k : ℝ) ≤ ((r : ℝ) / 2 ^ 56) ^ k / k.factorial * 2 ^ 56 ∧
      ((r : ℝ) / 2 ^ 56) ^ k / k.factorial * 2 ^ 56 ≤ expTerm r k + if k = 0 then 0 else 2 := by
  have hr0 : (0 : ℝ) ≤ r := Nat.cast_nonneg _
  set ρ : ℝ := (r : ℝ) / 2 ^ 56 with hρ
  have hρ0 : 0 ≤ ρ := by positivity
  have hrρ : (r : ℝ) = ρ * 2 ^ 56 := by rw [hρ]; field_simp
  induction k with
  | zero => unfold expTerm; norm_num
  | succ k ih =>
    obtain ⟨ih1, ih2⟩ := ih
    have hdef : expTerm r (k + 1) = expTerm r k * r / (2 ^ 56 * (k + 1)) := by
      change expTerm r k * r / 2 ^ 56 / (k + 1) = _
      rw [Nat.div_div_eq_div_mul]
    have hd : 0 < 2 ^ 56 * (k + 1) := by positivity
    have hk : (0 : ℝ) < (k : ℝ) + 1 := by positivity
    have hf := (cdiv_bound (p := expTerm r k * r) hd).1
    have hf' : ((expTerm r k * r : ℕ) : ℝ) / ((2 ^ 56 * (k + 1) : ℕ) : ℝ) <
        (expTerm r k * r / (2 ^ 56 * (k + 1)) : ℕ) + 1 := by
      rw [div_lt_iff₀ (by exact_mod_cast hd)]
      exact_mod_cast (Nat.div_lt_iff_lt_mul hd).1 (Nat.lt_succ_self _)
    rw [hdef]
    have e : ((expTerm r k * r : ℕ) : ℝ) / ((2 ^ 56 * (k + 1) : ℕ) : ℝ) = expTerm r k * ρ / (k + 1) := by
      simp only [Nat.cast_mul, Nat.cast_pow, Nat.cast_ofNat, Nat.cast_add, Nat.cast_one, hrρ]
      field_simp
    rw [e] at hf hf'
    have e2 : ρ ^ (k + 1) / (k + 1).factorial * 2 ^ 56 = ρ ^ k / k.factorial * 2 ^ 56 * ρ / (k + 1) := by
      rw [Nat.factorial_succ, pow_succ]; push_cast; field_simp
    rw [e2, ite_eq_right (Nat.succ_ne_zero k)]
    have ht0 : (0 : ℝ) ≤ expTerm r k := Nat.cast_nonneg _
    generalize expTerm r k * r / (2 ^ 56 * (k + 1)) = n at *
    generalize ρ ^ k / k.factorial * 2 ^ 56 = w at *
    constructor
    · refine hf.trans ?_
      gcongr
    · -- `w ρ / (k + 1) ≤ (t + ε) ρ / (k + 1) < n + 1 + ε ρ / (k + 1)`.
      have h1 : w * ρ / (k + 1) ≤ (expTerm r k + if k = 0 then 0 else 2) * ρ / (k + 1) := by gcongr
      have h2 : ((expTerm r k + if k = 0 then 0 else 2) * ρ / (k + 1) : ℝ) ≤
          expTerm r k * ρ / (k + 1) + 1 := by
        rw [div_add' _ _ _ hk.ne', div_le_div_iff_of_pos_right hk]
        by_cases h0 : k = 0
        · simp [h0]
        · have : (1 : ℝ) ≤ k := by exact_mod_cast Nat.one_le_iff_ne_zero.2 h0
          rw [ite_eq_right h0]; nlinarith
      linarith

/-- The floored sum is a lower bound, short by at most 49 units. -/
theorem expSeries_error {r : ℕ} (hr : (r : ℝ) / 2 ^ 56 ≤ 7 / 10) :
    let sum : ℕ := 2 ^ 56 + expLoop r 24 1 (2 ^ 56)
    (sum : ℝ) ≤ Real.exp ((r : ℝ) / 2 ^ 56) * 2 ^ 56 ∧
      Real.exp ((r : ℝ) / 2 ^ 56) * 2 ^ 56 ≤ (sum : ℝ) + 49 := by
  intro sum
  have hr0 : (0 : ℝ) ≤ r := Nat.cast_nonneg _
  have hrn : r < 2 ^ 56 := by
    have : (r : ℝ) < 2 ^ 56 := by
      rw [div_le_iff₀ (by positivity)] at hr
      exact lt_of_le_of_lt hr (by norm_num)
    exact_mod_cast this
  have hsum : sum = ∑ m ∈ range 25, expTerm r m := by
    have := expLoop_eq hrn 24 0
    rw [sum_range_succ', add_comm]
    change 2 ^ 56 + expLoop r 24 (0 + 1) (expTerm r 0) = _
    rw [this]
    congr 1
  have hρ0 : 0 ≤ (r : ℝ) / 2 ^ 56 := by positivity
  have hl := Real.sum_le_exp_of_nonneg hρ0 25
  have hu := Real.exp_bound' hρ0 (hr.trans (by norm_num)) (n := 25) (by norm_num)
  have hcast : (sum : ℝ) = ∑ m ∈ range 25, (expTerm r m : ℝ) := by rw [hsum]; push_cast; rfl
  rw [hcast]
  constructor
  · refine le_trans ?_ (mul_le_mul_of_nonneg_right hl (by positivity))
    rw [sum_mul]
    exact sum_le_sum fun m _ => (expTerm_error hr m).1
  · refine (mul_le_mul_of_nonneg_right hu (by positivity)).trans ?_
    have h1 : (∑ m ∈ range 25, ((r : ℝ) / 2 ^ 56) ^ m / m.factorial) * 2 ^ 56 ≤
        (∑ m ∈ range 25, (expTerm r m : ℝ)) + 48 := by
      rw [sum_mul]
      calc _ ≤ ∑ m ∈ range 25, ((expTerm r m : ℝ) + if m = 0 then 0 else 2) :=
            sum_le_sum fun m _ => (expTerm_error hr m).2
        _ = (∑ m ∈ range 25, (expTerm r m : ℝ)) + 48 := by
            rw [sum_add_distrib]; congr 1; norm_num [sum_range_succ]
    have h2 : ((r : ℝ) / 2 ^ 56) ^ 25 * (((25 : ℕ) : ℝ) + 1) /
        ((Nat.factorial 25 : ℕ) * ((25 : ℕ) : ℝ)) * 2 ^ 56 ≤ 1 := by
      have : ((r : ℝ) / 2 ^ 56) ^ 25 ≤ (7 / 10) ^ 25 := pow_le_pow_left₀ hρ0 hr _
      calc _ ≤ (7 / 10 : ℝ) ^ 25 * (((25 : ℕ) : ℝ) + 1) / ((Nat.factorial 25 : ℕ) * ((25 : ℕ) : ℝ)) * 2 ^ 56 := by
            gcongr
        _ ≤ 1 := by norm_num [Nat.factorial]
    rw [add_mul]
    linarith

/-! ## `exp_point` and `exp` -/

/-- `exp_point` on a positive argument. -/
def expPositive (value : ℤ) : Option Interval :=
  let power := value / (ln2Lo + 1)
  if power ≤ 60 then
    let reduced := (point value).sub (ln2.scale power)
    if 0 ≤ reduced.lo ∧ reduced.hi < 7 * one / 10 then
      let r := reduced.lo.toNat % 2 ^ 64
      let lower : ℤ := (2 ^ 56 + expLoop r 24 1 (2 ^ 56) : ℕ)
      some ((⟨lower, lower + 128 + 3 * (reduced.hi - reduced.lo)⟩ : Interval).scale (2 ^ power.toNat))
    else none
  else none

/-- `exp_point`. -/
def expPoint (value : ℤ) : Option Interval :=
  if value = 0 then some unit
  else if value < 0 then (expPositive (-value)).bind fun e => div unit e
  else expPositive value

/-- `Interval::exp`. A narrow argument reuses the lower end through
`exp d ≤ 1 / (1 - d)`. -/
def exp (i : Interval) : Option Interval :=
  (expPoint i.lo).bind fun lower =>
  if i.lo = i.hi then some lower
  else
    let width := i.hi - i.lo
    if width < one / 1000 then
      (div (point lower.hi) (point (one - width))).map fun u => ⟨lower.lo, u.hi⟩
    else (expPoint i.hi).map fun u => ⟨lower.lo, u.hi⟩

theorem expPositive_has {value : ℤ} (hv : 0 ≤ value) (h : expPositive value = some k) :
    k.Has (Real.exp (value / 2 ^ 56)) := by
  unfold expPositive at h
  have hp0 : 0 ≤ value / (ln2Lo + 1) := Int.ediv_nonneg hv (by unfold ln2Lo; norm_num)
  dsimp only at h
  generalize value / (ln2Lo + 1) = power at *
  split at h
  swap
  · cases h
  have hred : ((point value).sub (ln2.scale power)).Has (value / 2 ^ 56 - Real.log 2 * power) :=
    sub_has (point_has value) (scale_has ln2_has power)
  generalize (point value).sub (ln2.scale power) = red at *
  split at h
  swap
  · cases h
  rename_i hc
  obtain ⟨h0, h1⟩ := hc
  obtain ⟨p, hpn⟩ : ∃ p : ℕ, power = p := ⟨_, (Int.toNat_of_nonneg hp0).symm⟩
  obtain ⟨r, hr⟩ : ∃ r : ℕ, red.lo = r := ⟨_, (Int.toNat_of_nonneg h0).symm⟩
  subst hpn
  have hord := hred.ordered
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  obtain ⟨t1, t2⟩ := hred
  set t : ℝ := (value : ℝ) / 2 ^ 56 - Real.log 2 * ((p : ℤ) : ℝ) with ht
  have hhi : (red.hi : ℝ) / 2 ^ 56 ≤ 7 / 10 := by
    have : red.hi * 10 ≤ 7 * one := by unfold one at *; omega
    have h2 : (red.hi : ℝ) * 10 ≤ 7 * 2 ^ 56 := by
      have h3 : ((red.hi * 10 : ℤ) : ℝ) ≤ ((7 * one : ℤ) : ℝ) := by exact_mod_cast this
      norm_num [one] at h3 ⊢; linarith
    rw [div_le_iff₀ hp]; linarith
  have hrlt : r < 2 ^ 64 := by
    have : (r : ℤ) < 2 ^ 64 := by rw [← hr]; unfold one at *; omega
    exact_mod_cast this
  rw [hr] at t1 h
  rw [Int.toNat_natCast, Int.toNat_natCast, Nat.mod_eq_of_lt hrlt] at h
  simp only [Int.cast_natCast] at t1
  have hrt : (r : ℝ) / 2 ^ 56 ≤ t := by rw [div_le_iff₀ hp]; exact t1
  have hthi : t ≤ (red.hi : ℝ) / 2 ^ 56 := by rw [le_div_iff₀ hp]; exact t2
  obtain ⟨e1, e2⟩ := expSeries_error ((hrt.trans hthi).trans hhi)
  simp only [Option.some.injEq] at h
  subst h
  generalize 2 ^ 56 + expLoop r 24 1 (2 ^ 56) = S at *
  -- The reduced exponential.
  have hreduced : (⟨(S : ℤ), (S : ℤ) + 128 + 3 * (red.hi - r)⟩ : Interval).Has (Real.exp t) := by
    constructor
    · simp only [Int.cast_natCast]
      exact e1.trans (mul_le_mul_of_nonneg_right (Real.exp_le_exp.2 hrt) hp.le)
    · -- `exp t - exp a ≤ (t - a) exp t ≤ 3 (t - a)`.
      have h3 : Real.exp t ≤ 3 := by
        have : Real.exp t ≤ Real.exp 1 := Real.exp_le_exp.2 ((hthi.trans hhi).trans (by norm_num))
        exact this.trans (Real.exp_one_lt_d9.le.trans (by norm_num))
      have h4 : Real.exp t - Real.exp (r / 2 ^ 56) ≤ 3 * (t - r / 2 ^ 56) := by
        have h5 := Real.add_one_le_exp ((r : ℝ) / 2 ^ 56 - t)
        have h6 : Real.exp (r / 2 ^ 56) = Real.exp t * Real.exp (r / 2 ^ 56 - t) := by
          rw [← Real.exp_add]; congr 1; ring
        have h7 : 0 < Real.exp t := Real.exp_pos t
        rw [h6]
        nlinarith
      have h8 : (t - r / 2 ^ 56) * 2 ^ 56 ≤ red.hi - r := by
        rw [sub_mul, div_mul_cancel₀ _ hp.ne']; linarith
      simp only [Int.cast_add, Int.cast_mul, Int.cast_sub, Int.cast_ofNat, Int.cast_natCast]
      nlinarith
  have := scale_has hreduced (2 ^ p)
  convert this using 1
  rw [ht]
  push_cast
  have h9 : Real.exp (Real.log 2 * p) = 2 ^ p := by
    rw [mul_comm, Real.exp_nat_mul, Real.exp_log (by norm_num)]
  rw [Real.exp_sub, h9]
  field_simp

/-- `exp_point` encloses the exponential of its argument. -/
theorem expPoint_has {value : ℤ} (h : expPoint value = some k) :
    k.Has (Real.exp (value / 2 ^ 56)) := by
  unfold expPoint at h
  split at h
  · rename_i h0; cases h; subst h0; simpa using unit_has
  split at h
  · rename_i h0
    rw [Option.bind_eq_some_iff] at h
    obtain ⟨e, he, h⟩ := h
    have h1 := div_has unit_has (expPositive_has (by omega) he) h
    convert h1 using 1
    rw [one_div, ← Real.exp_neg]
    congr 1; push_cast; ring
  · exact expPositive_has (by omega) h

/-- `Interval::exp` encloses the exponential of every member. -/
theorem exp_has (hx : i.Has x) (h : exp i = some k) : k.Has (Real.exp x) := by
  unfold exp at h
  rw [Option.bind_eq_some_iff] at h
  obtain ⟨lower, hl, h⟩ := h
  have hlow := expPoint_has hl
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  have hord := hx.ordered
  obtain ⟨x1, x2⟩ := hx
  have hge : (i.lo : ℝ) / 2 ^ 56 ≤ x := by rw [div_le_iff₀ hp]; exact x1
  have hle : x ≤ (i.hi : ℝ) / 2 ^ 56 := by rw [le_div_iff₀ hp]; exact x2
  have hlower : (lower.lo : ℝ) ≤ Real.exp x * 2 ^ 56 :=
    hlow.1.trans (mul_le_mul_of_nonneg_right (Real.exp_le_exp.2 hge) hp.le)
  split at h
  · rename_i heq
    cases h
    have : x = i.lo / 2 ^ 56 := by
      rw [← heq] at hle; exact le_antisymm hle hge
    rw [this]; exact hlow
  dsimp only at h
  split at h
  · rename_i hw
    rw [Option.map_eq_some_iff] at h
    obtain ⟨u, hu, rfl⟩ := h
    refine ⟨hlower, ?_⟩
    have hdiv := (div_has (point_has _) (point_has _) hu).2
    -- With `w` the width, `exp x ≤ exp lo · exp w ≤ exp lo / (1 - w)`.
    set w : ℝ := ((i.hi - i.lo : ℤ) : ℝ) / 2 ^ 56 with hwdef
    have hw1 : w < 1 := by
      have : i.hi - i.lo < one := by unfold one at *; omega
      have h2 : ((i.hi - i.lo : ℤ) : ℝ) < ((one : ℤ) : ℝ) := by exact_mod_cast this
      rw [hwdef, div_lt_one hp]; norm_num [one] at h2 ⊢; linarith
    have hsub : ((one - (i.hi - i.lo) : ℤ) : ℝ) / 2 ^ 56 = 1 - w := by
      rw [hwdef]; unfold one
      simp only [Int.cast_sub, Int.cast_pow, Int.cast_ofNat]; field_simp
    rw [hsub] at hdiv
    have h1w : 0 < 1 - w := by linarith
    have hexpw : Real.exp w ≤ 1 / (1 - w) := by
      have h3 := Real.add_one_le_exp (-w)
      rw [le_div_iff₀ h1w]
      calc Real.exp w * (1 - w) ≤ Real.exp w * Real.exp (-w) :=
            mul_le_mul_of_nonneg_left (by linarith) (Real.exp_pos w).le
        _ = 1 := by rw [← Real.exp_add]; simp
    have hx' : Real.exp x ≤ Real.exp (i.lo / 2 ^ 56) * Real.exp w := by
      rw [← Real.exp_add, Real.exp_le_exp, hwdef, Int.cast_sub, sub_div]; linarith
    have hlo2 : Real.exp (i.lo / 2 ^ 56) ≤ (lower.hi : ℝ) / 2 ^ 56 := by
      rw [le_div_iff₀ hp]; exact hlow.2
    calc Real.exp x * 2 ^ 56 ≤ Real.exp (i.lo / 2 ^ 56) * Real.exp w * 2 ^ 56 :=
          mul_le_mul_of_nonneg_right hx' hp.le
      _ ≤ (lower.hi : ℝ) / 2 ^ 56 * (1 / (1 - w)) * 2 ^ 56 := by
          have : 0 ≤ (lower.hi : ℝ) / 2 ^ 56 := (Real.exp_pos _).le.trans hlo2
          gcongr
      _ = (lower.hi : ℝ) / 2 ^ 56 / (1 - w) * 2 ^ 56 := by ring
      _ ≤ u.hi := hdiv
  · rw [Option.map_eq_some_iff] at h
    obtain ⟨u, hu, rfl⟩ := h
    exact ⟨hlower, (mul_le_mul_of_nonneg_right (Real.exp_le_exp.2 hle) hp.le).trans (expPoint_has hu).2⟩

end Interval

end Dusk
