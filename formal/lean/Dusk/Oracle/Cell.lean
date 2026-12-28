import Dusk.Oracle.Taylor

/-!
# The program's certified cells

`taylor_quotient_integral`, `taylor_cell` and `TaylorCell::integral` of `op_gamm.rs`, as
interval programs, and the proof that what they return contains the integral of

`h = A (u - p/u) / (Y + p X)`, with `u = e^t`, `X = A/u + B`, `Y = A u + D`, `p = e^(σ t + κ)`,

the rate at which the oracle-guided invariant departs from the native one.
-/

namespace Dusk

namespace Oracle

open Finset Nat Dusk.Interval

variable {i j k : Interval} {x y : ℝ}

/-! ## Sums and magnitudes -/

/-- `abs_max`. -/
def absMax (i : Interval) : ℤ := max |i.lo| |i.hi|

theorem absMax_bound (h : i.Has x) : |x| * 2 ^ 56 ≤ absMax i := by
  unfold absMax; push_cast
  rw [show |x| * 2 ^ 56 = |x * 2 ^ 56| by rw [abs_mul, abs_of_pos (by positivity : (0 : ℝ) < 2 ^ 56)]]
  exact abs_le_max_abs_abs h.1 h.2

theorem absMax_nonneg (i : Interval) : 0 ≤ absMax i := (abs_nonneg _).trans (le_max_left _ _)

/-- Adds `f 0, …, f (n - 1)` to `acc`, in that order. -/
def sumM (f : ℕ → Option Interval) : ℕ → Interval → Option Interval
  | 0, acc => some acc
  | n + 1, acc => do
    let s ← sumM f n acc
    let v ← f n
    return s.add v

theorem sumM_has {f : ℕ → Option Interval} {g : ℕ → ℝ} {acc : Interval} {a : ℝ} (ha : acc.Has a) :
    ∀ {n : ℕ} {s : Interval}, (∀ k < n, ∀ v, f k = some v → v.Has (g k)) → sumM f n acc = some s →
      s.Has (a + ∑ k ∈ range n, g k)
  | 0, s, _, h => by
    simp only [sumM, Option.some.injEq] at h
    subst h; simpa using ha
  | n + 1, s, hf, h => by
    simp only [sumM, Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def,
      Option.some.injEq] at h
    obtain ⟨s', hs', v, hv, rfl⟩ := h
    rw [sum_range_succ, ← add_assoc]
    exact add_has (sumM_has ha (fun k hk => hf k (by omega)) hs') (hf n (by omega) v hv)

/-- The same for sums of upper bounds. -/
theorem sumM_ge {f : ℕ → Option Interval} {g : ℕ → ℝ} {acc : Interval} {a : ℝ} (ha : acc.Has a) :
    ∀ {n : ℕ} {s : Interval}, (∀ k < n, ∀ v, f k = some v → ∃ y, v.Has y ∧ g k ≤ y) →
      sumM f n acc = some s → ∃ y, s.Has y ∧ a + ∑ k ∈ range n, g k ≤ y
  | 0, s, _, h => by
    simp only [sumM, Option.some.injEq] at h
    subst h; exact ⟨a, ha, by simp⟩
  | n + 1, s, hf, h => by
    simp only [sumM, Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def,
      Option.some.injEq] at h
    obtain ⟨s', hs', v, hv, rfl⟩ := h
    obtain ⟨y, hy, hy'⟩ := sumM_ge ha (fun k hk => hf k (by omega)) hs'
    obtain ⟨z, hz, hz'⟩ := hf n (by omega) v hv
    exact ⟨y + z, add_has hy hz, by rw [sum_range_succ]; linarith⟩

/-! ## The quotient -/

/-- One coefficient of the quotient: subtract the products of the earlier ones, then divide. -/
def quotientStep (n z q : ℕ → Interval) (k : ℕ) : Option Interval := do
  let r ← sumM (fun i => ((z (i + 1)).mul (q (k - (i + 1)))).map neg) k (n k)
  r.div (z 0)

/-- The first `m` coefficients of the quotient. -/
def quotients (n z : ℕ → Interval) : ℕ → Option (ℕ → Interval)
  | 0 => some fun _ => zero
  | m + 1 => do
    let q ← quotients n z m
    let v ← quotientStep n z q m
    return Function.update q m v

theorem quotients_has {n z : ℕ → Interval} {N Z : ℕ → ℝ} (hZ : Z 0 ≠ 0) :
    ∀ {m : ℕ} {q : ℕ → Interval}, (∀ k < m, (n k).Has (N k)) → (∀ k < m, (z k).Has (Z k)) →
      quotients n z m = some q → ∀ k < m, (q k).Has (quotient N Z k)
  | 0, _, _, _, _ => by intro k hk; omega
  | m + 1, q, hn, hz, h => by
    simp only [quotients, Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def,
      Option.some.injEq] at h
    obtain ⟨q', hq', v, hv, rfl⟩ := h
    have ih := quotients_has hZ (fun k hk => hn k (by omega)) (fun k hk => hz k (by omega)) hq'
    intro k hk
    rcases Nat.lt_succ_iff_lt_or_eq.1 hk with hk | rfl
    · rw [Function.update_of_ne (by omega)]; exact ih k hk
    · rw [Function.update_self]
      simp only [quotientStep, Option.bind_eq_bind, Option.bind_eq_some_iff] at hv
      obtain ⟨r, hr, hv⟩ := hv
      rw [quotient_step hZ k]
      refine div_has (sumM_has (hn k hk) (fun i hi w hw => ?_) hr) (hz 0 (by omega)) hv
      rw [Option.map_eq_some_iff] at hw
      obtain ⟨u, hu, rfl⟩ := hw
      exact neg_has (mul_has (hz (i + 1) (by omega)) (ih _ (by omega)) hu)

/-- The product terms of degree `order + 1 + m`. -/
def overflowSum (q z : ℕ → Interval) (order m : ℕ) : Option Interval :=
  sumM (fun j => (q (m + 1 + j)).mul (z (order - j))) (order - m) zero

theorem overflowSum_has {q z : ℕ → Interval} {Q Z : ℕ → ℝ} {order m : ℕ} (hm : m < order)
    (hq : ∀ k ≤ order, (q k).Has (Q k)) (hz : ∀ k ≤ order, (z k).Has (Z k))
    (h : overflowSum q z order m = some i) : i.Has (overflow order Q Z (order + 1 + m)) := by
  have := sumM_has (g := fun j => Q (m + 1 + j) * Z (order - j)) zero_has
    (fun j hj v hv => mul_has (hq _ (by omega)) (hz _ (by omega)) hv) h
  rw [zero_add] at this
  convert this using 1
  unfold overflow
  rw [show order + 1 + m - order = m + 1 by omega,
    show Icc (m + 1) order = Ico (m + 1) (order + 1) by ext; simp,
    sum_Ico_eq_sum_range]
  rw [show order + 1 - (m + 1) = order - m by omega]
  refine sum_congr rfl fun j hj => ?_
  have := mem_range.1 hj
  rw [show order + 1 + m - (m + 1 + j) = order - j by omega]

/-- What `taylor_quotient_integral` returns: the integral, the coefficients and the error per
unit of width. -/
structure Quotient where
  integral : Interval
  q : ℕ → Interval
  density : ℤ

/-- `taylor_quotient_integral`. -/
def quotientIntegral (n z : ℕ → Interval) (ntail ztail half : Interval) (order : ℕ) :
    Option Quotient := do
  let zmin := (z 0).lo - (ztail.hi + ∑ k ∈ range order, absMax (z (k + 1)))
  if 0 < zmin then
    let q ← quotients n z (order + 1)
    let estimate ← sumM (fun k => if k % 2 = 0 then (q k).divideInteger ((k : ℤ) + 1) else some zero)
      (order + 1) zero
    let qnorm := ∑ k ∈ range (order + 1), absMax (q k)
    let first ← (point qnorm).mul ztail
    let residual ← sumM (fun m => (overflowSum q z order m).map fun c => point (absMax c)) order
      (first.add ntail)
    let width := half.scale 2
    let density ← residual.div (point zmin)
    let error ← (point density.hi).mul width
    let body ← estimate.mul width
    let integral ← body.widen error.hi
    return ⟨integral, q, density.hi⟩
  else none

/-- **The quotient routine.** Whenever it returns, `Z` is positive on the cell, `N / Z` is within
the returned density of the returned polynomial, and the returned interval contains every
number that close to the polynomial's integral. -/
theorem quotientIntegral_has {n z : ℕ → Interval} {ntail ztail half : Interval} {order : ℕ}
    {r : Quotient} {N Z : ℕ → ℝ} {fN fZ : ℝ → ℝ} {εN εZ τN τZ w : ℝ}
    (hn : ∀ k ≤ order, (n k).Has (N k)) (hz : ∀ k ≤ order, (z k).Has (Z k))
    (hτN : ntail.Has τN) (hτZ : ztail.Has τZ) (hεN : εN ≤ τN) (hεZ : εZ ≤ τZ) (hw : half.Has w)
    (hfN : ∀ v, |v| ≤ 1 → |fN v - ∑ k ∈ range (order + 1), N k * v ^ k| ≤ εN)
    (hfZ : ∀ v, |v| ≤ 1 → |fZ v - ∑ k ∈ range (order + 1), Z k * v ^ k| ≤ εZ)
    (h : quotientIntegral n z ntail ztail half order = some r) :
    (∀ k ≤ order, (r.q k).Has (quotient N Z k)) ∧
      (∀ v, |v| ≤ 1 → 0 < fZ v ∧
        |fN v / fZ v - ∑ k ∈ range (order + 1), quotient N Z k * v ^ k| ≤ r.density / 2 ^ 56) ∧
      ∀ J, |J - w * (primitive order (quotient N Z) 1 - primitive order (quotient N Z) (-1))| ≤
        r.density / 2 ^ 56 * (2 * w) → r.integral.Has J := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  simp only [quotientIntegral, Option.bind_eq_bind, Option.pure_def, Option.ite_none_right_eq_some,
    Option.bind_eq_some_iff, Option.some.injEq] at h
  obtain ⟨hzmin, q, hq, estimate, he, first, hf, residual, hr, density, hd, error, herr, body, hb,
    integral, hi, rfl⟩ := h
  obtain ⟨m, hm⟩ : ∃ m : ℤ, (z 0).lo - (ztail.hi + ∑ k ∈ range order, absMax (z (k + 1))) = m := ⟨_, rfl⟩
  rw [hm] at hzmin hd
  have hε0 : 0 ≤ εZ := (abs_nonneg _).trans (hfZ 0 (by simp))
  -- The denominator keeps `m` units.
  have hmin : (m : ℝ) / 2 ^ 56 ≤ Z 0 - (εZ + ∑ k ∈ range order, |Z (k + 1)|) := by
    rw [div_le_iff₀ hp, ← hm]
    push_cast
    have h1 := (hz 0 (by omega)).1
    have h2 := hτZ.2
    have h3 : (∑ k ∈ range order, |Z (k + 1)|) * 2 ^ 56 ≤ ∑ k ∈ range order, (absMax (z (k + 1)) : ℝ) := by
      rw [sum_mul]
      exact sum_le_sum fun k hk => absMax_bound (hz _ (by have := mem_range.1 hk; omega))
    have h4 : εZ * 2 ^ 56 ≤ τZ * 2 ^ 56 := by gcongr
    nlinarith
  have hmpos : (0 : ℝ) < m / 2 ^ 56 := by
    have : (0 : ℝ) < m := by exact_mod_cast hzmin
    positivity
  have hZ0 : Z 0 ≠ 0 := by
    have : 0 ≤ ∑ k ∈ range order, |Z (k + 1)| := sum_nonneg fun _ _ => abs_nonneg _
    intro h0; rw [h0] at hmin; linarith
  have hqh : ∀ k ≤ order, (q k).Has (quotient N Z k) := fun k hk =>
    quotients_has hZ0 (fun k hk => hn k (by omega)) (fun k hk => hz k (by omega)) hq k (by omega)
  -- The numerator of the error.
  set qn : ℝ := (∑ k ∈ range (order + 1), absMax (q k) : ℤ) / 2 ^ 56 with hqn
  have hqn1 : ∑ k ∈ range (order + 1), |quotient N Z k| ≤ qn := by
    rw [hqn, le_div_iff₀ hp, sum_mul]; push_cast
    exact sum_le_sum fun k hk => absMax_bound (hqh k (by have := mem_range.1 hk; omega))
  obtain ⟨ρ, hρ, hρ'⟩ := sumM_ge (g := fun m => |overflow order (quotient N Z) Z (order + 1 + m)|)
    (add_has (mul_has (point_has _) hτZ hf) hτN) (fun m hm v hv => by
      rw [Option.map_eq_some_iff] at hv
      obtain ⟨c, hc, rfl⟩ := hv
      exact ⟨_, point_has _, by
        rw [le_div_iff₀ hp]; exact absMax_bound (overflowSum_has hm hqh hz hc)⟩) hr
  have hρ2 : (∑ k ∈ range (order + 1), |quotient N Z k|) * εZ + εN +
      ∑ k ∈ range order, |overflow order (quotient N Z) Z (order + 1 + k)| ≤ ρ := by
    refine le_trans ?_ hρ'
    have h0 : 0 ≤ ∑ k ∈ range (order + 1), |quotient N Z k| := sum_nonneg fun _ _ => abs_nonneg _
    have := mul_le_mul hqn1 hεZ hε0 (h0.trans hqn1)
    simp only [← hqn]
    linarith
  -- The error per unit of width.
  have hd' : ρ / ((m : ℝ) / 2 ^ 56) ≤ density.hi / 2 ^ 56 := by
    rw [le_div_iff₀ hp]; exact (div_has hρ (point_has m) hd).2
  have hpoint : ∀ v, |v| ≤ 1 → 0 < fZ v ∧
      |fN v / fZ v - ∑ k ∈ range (order + 1), quotient N Z k * v ^ k| ≤ density.hi / 2 ^ 56 := by
    intro v hv
    have := quotient_error order (fun k _ => quotient_spec hZ0 k) hv (hfN v hv) (hfZ v hv) hmpos hmin hρ2
    exact ⟨this.1, this.2.trans hd'⟩
  refine ⟨hqh, hpoint, fun J hJ => ?_⟩
  -- The integral of the polynomial, widened by the error over the cell.
  have hwidth := scale_has hw 2
  have hest := sumM_has (g := fun k => if k % 2 = 0 then quotient N Z k / (k + 1) else 0) zero_has
    (fun k hk v hv => by
      by_cases h2 : k % 2 = 0
      · simp only [h2, ite_true] at hv ⊢
        have := (divideInteger_has (hqh k (by omega)) hv).2
        push_cast at this; exact this
      · simp only [h2, ite_false, Option.some.injEq] at hv ⊢
        subst hv; exact zero_has) he
  have hbody := mul_has hest hwidth hb
  have herr' := (mul_has (point_has density.hi) hwidth herr).2
  refine widen_has hbody hi ?_
  rw [zero_add]
  push_cast
  have e : (∑ k ∈ range (order + 1), if k % 2 = 0 then quotient N Z k / (k + 1) else 0) * (w * 2) =
      w * (primitive order (quotient N Z) 1 - primitive order (quotient N Z) (-1)) := by
    rw [primitive_whole]; ring
  rw [e]
  refine le_trans ?_ herr'
  push_cast
  rw [mul_comm w 2]
  gcongr

/-! ## The cell -/

/-- `tail`: a bound on an exponential series after its last computed term. -/
def tail (order : ℕ) (term s : Interval) : Option Interval := do
  let s := point (absMax s)
  let part ← s.divideInteger ((order : ℤ) + 2)
  let den := unit.sub part
  if 0 < den.lo then
    let a ← (point (absMax term)).mul s
    let b ← a.divideInteger ((order : ℤ) + 1)
    b.div den
  else none

theorem tail_has {order : ℕ} {term s : Interval} (hx : term.Has x) (hs : s.Has y)
    (h : tail order term s = some i) :
    0 < 1 - |y| / (order + 2) ∧ ∃ τ, i.Has τ ∧ |x| * tailFactor order |y| ≤ τ := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  simp only [tail, Option.bind_eq_bind, Option.bind_eq_some_iff, Option.ite_none_right_eq_some] at h
  obtain ⟨part, hpart, hden, a, ha, b, hb, h⟩ := h
  set S : ℝ := (absMax s : ℝ) / 2 ^ 56 with hS
  set M : ℝ := (absMax term : ℝ) / 2 ^ 56 with hM
  have h1 := (divideInteger_has (point_has (absMax s)) hpart).2
  have h2 := sub_has unit_has h1
  have h3 := (divideInteger_has (mul_has (point_has (absMax term)) (point_has (absMax s)) ha) hb).2
  have h4 := div_has h3 h2 h
  rw [← hS, ← hM] at *
  push_cast at h2 h4
  have hyS : |y| ≤ S := by rw [hS, le_div_iff₀ hp]; exact absMax_bound hs
  have hxM : |x| ≤ M := by rw [hM, le_div_iff₀ hp]; exact absMax_bound hx
  have hdpos : 0 < 1 - S / (order + 2) := by
    have h5 := h2.1
    have h6 : (0 : ℝ) < (unit.sub part).lo := by exact_mod_cast hden
    by_contra hneg
    rw [not_lt] at hneg
    nlinarith
  have hm := tailFactor_mono (n := order) (abs_nonneg y) hyS hdpos
  refine ⟨?_, _, h4, ?_⟩
  · have : |y| / (order + 2) ≤ S / (order + 2) := by gcongr
    linarith
  · calc |x| * tailFactor order |y| ≤ M * tailFactor order S :=
          mul_le_mul hxM hm.2 hm.1 ((abs_nonneg _).trans hxM)
      _ = _ := by unfold tailFactor; ring

/-- The terms `x s^k / k!`, each from the one before. -/
def series (x s : Interval) : ℕ → Option Interval
  | 0 => some x
  | k + 1 => do
    let t ← series x s k
    let m ← t.mul s
    m.divideInteger ((k : ℤ) + 1)

theorem series_has {a s : Interval} (ha : a.Has x) (hs : s.Has y) :
    ∀ {k : ℕ} {i : Interval}, series a s k = some i → i.Has (x * y ^ k / k !)
  | 0, i, h => by
    simp only [series, Option.some.injEq] at h
    subst h; simpa using ha
  | k + 1, i, h => by
    simp only [series, Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨t, ht, m, hm, h⟩ := h
    have := (divideInteger_has (mul_has (series_has ha hs ht) hs hm) h).2
    convert this using 1
    rw [Nat.factorial_succ, pow_succ]; push_cast; field_simp

/-- Evaluates `f 0, …, f (n - 1)` into an array. -/
def collect (f : ℕ → Option Interval) : ℕ → Option (ℕ → Interval)
  | 0 => some fun _ => zero
  | n + 1 => do
    let q ← collect f n
    let v ← f n
    return Function.update q n v

theorem collect_eq {f : ℕ → Option Interval} : ∀ {n : ℕ} {q : ℕ → Interval}, collect f n = some q →
    ∀ k < n, f k = some (q k)
  | 0, _, _ => by intro k hk; omega
  | n + 1, q, h => by
    simp only [collect, Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def,
      Option.some.injEq] at h
    obtain ⟨q', hq', v, hv, rfl⟩ := h
    intro k hk
    rcases Nat.lt_succ_iff_lt_or_eq.1 hk with hk | rfl
    · rw [Function.update_of_ne (by omega)]; exact collect_eq hq' k hk
    · rw [Function.update_self]; exact hv

/-- A certified cell. -/
structure Cell where
  left : ℤ
  right : ℤ
  q : ℕ → Interval
  order : ℕ
  density : ℤ

/-- `taylor_cell` on a region with price exponent `slope · t + offset`. -/
def taylorCell (a b d slope offset : Interval) (left right : ℤ) (order : ℕ) :
    Option (Interval × Cell) := do
  let center ← ((point left).add (point right)).divideInteger 2
  let half ← (point (right - left)).divideInteger 2
  let alpha := slope.sub unit
  let ec ← center.exp
  let au ← a.mul ec
  let ca ← center.mul alpha
  let ea ← (ca.add offset).exp
  let av ← a.mul ea
  let cs ← center.mul slope
  let es ← (cs.add offset).exp
  let bp ← b.mul es
  let sv ← alpha.mul half
  let sp ← slope.mul half
  let numerator := fun k => do
    let x ← series au half k
    let y ← series av sv k
    return x.sub y
  let denominator := fun k => do
    let x ← series au half k
    let y ← series av sv k
    let z ← series bp sp k
    return if k = 0 then ((x.add y).add z).add d else (x.add y).add z
  let n ← collect numerator (order + 1)
  let z ← collect denominator (order + 1)
  let auN ← series au half order
  let avN ← series av sv order
  let bpN ← series bp sp order
  let tu ← tail order auN half
  let tv ← tail order avN sv
  let tp ← tail order bpN sp
  let r ← quotientIntegral n z (tu.add tv) ((tu.add tv).add tp) half order
  return (r.integral, ⟨left, right, r.q, order, r.density⟩)

/-- One band of the native curve with one branch of the price rule: `X = A/u + B`,
`Y = A u + D`, `p = e^(σ t + κ)`. -/
structure Region where
  A : ℝ
  B : ℝ
  D : ℝ
  σ : ℝ
  κ : ℝ

namespace Region

variable (R : Region)

noncomputable def num (t : ℝ) : ℝ := R.A * Real.exp t - R.A * Real.exp ((R.σ - 1) * t + R.κ)
noncomputable def den (t : ℝ) : ℝ :=
  R.A * Real.exp t + R.A * Real.exp ((R.σ - 1) * t + R.κ) + R.B * Real.exp (R.σ * t + R.κ) + R.D
/-- `d(G - G_native)/dt`. -/
noncomputable def rate (t : ℝ) : ℝ := R.num t / R.den t

/-- The formula of the program's comment: `A (u - p/u) / (Y + p X)`. -/
theorem rate_eq (t : ℝ) : R.rate t =
    R.A * (Real.exp t - Real.exp (R.σ * t + R.κ) / Real.exp t) /
      ((R.A * Real.exp t + R.D) + Real.exp (R.σ * t + R.κ) * (R.A / Real.exp t + R.B)) := by
  have h : Real.exp ((R.σ - 1) * t + R.κ) = Real.exp (R.σ * t + R.κ) / Real.exp t := by
    rw [← Real.exp_sub]; congr 1; ring
  unfold rate num den
  rw [h]
  congr 1 <;> ring

theorem num_continuous : Continuous R.num := by unfold num; fun_prop
theorem den_continuous : Continuous R.den := by unfold den; fun_prop

theorem rate_continuousOn {s : Set ℝ} (h : ∀ t ∈ s, 0 < R.den t) : ContinuousOn R.rate s :=
  R.num_continuous.continuousOn.div R.den_continuous.continuousOn fun t ht => (h t ht).ne'

end Region

/-- Opens one step of a successful `Option` computation. -/
macro "peel " h:ident " with " x:ident hx:ident : tactic =>
  `(tactic| obtain ⟨$x, $hx, $h⟩ := Option.bind_eq_some_iff.1 $h)

/-- What a stored cell promises about a region. -/
def Cell.Valid (c : Cell) (R : Region) : Prop :=
  c.left < c.right ∧ ∃ Q : ℕ → ℝ, (∀ k ≤ c.order, (c.q k).Has (Q k)) ∧
    ∀ t ∈ Set.Icc ((c.left : ℝ) / 2 ^ 56) ((c.right : ℝ) / 2 ^ 56), 0 < R.den t ∧
      |R.rate t - ∑ k ∈ range (c.order + 1),
        Q k * ((t - (c.left / 2 ^ 56 + c.right / 2 ^ 56) / 2) / ((c.right - c.left) / 2 ^ 56 / 2)) ^ k| ≤
        c.density / 2 ^ 56

/-- **A Taylor cell is certified.** If the inputs contain the region's parameters and the routine
returns, the denominator is positive on the cell, and the returned interval contains the
integral of the rate over it. -/
theorem taylorCell_has {R : Region} {a b d slope offset : Interval} {left right : ℤ} {order : ℕ}
    {c : Cell} (hA : a.Has R.A) (hB : b.Has R.B) (hD : d.Has R.D) (hσ : slope.Has R.σ)
    (hκ : offset.Has R.κ) (hlr : left < right)
    (h : taylorCell a b d slope offset left right order = some (i, c)) :
    c.left = left ∧ c.right = right ∧ c.Valid R ∧
      i.Has (∫ t in ((left : ℝ) / 2 ^ 56)..((right : ℝ) / 2 ^ 56), R.rate t) := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  unfold taylorCell at h
  peel h with center hcen
  peel h with half hhalf
  peel h with ec hec
  peel h with au hau
  peel h with ca hca
  peel h with ea hea
  peel h with av hav
  peel h with cs hcs
  peel h with es hes
  peel h with bp hbp
  peel h with sv hsv
  peel h with sp hsp
  peel h with n hn
  peel h with z hz
  peel h with auN hauN
  peel h with avN havN
  peel h with bpN hbpN
  peel h with tu htu
  peel h with tv htv
  peel h with tp htp
  peel h with r hr
  obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj h)
  -- The real centre, half width, coefficients and scales.
  obtain ⟨cc, hcc⟩ : ∃ cc : ℝ, ((left : ℝ) / 2 ^ 56 + right / 2 ^ 56) / 2 = cc := ⟨_, rfl⟩
  obtain ⟨w, hw⟩ : ∃ w : ℝ, ((right : ℝ) - left) / 2 ^ 56 / 2 = w := ⟨_, rfl⟩
  have hlr' : (left : ℝ) < right := by exact_mod_cast hlr
  have hwpos : 0 < w := by
    rw [← hw]
    have : (0 : ℝ) < right - left := by linarith
    positivity
  have h1 : center.Has cc := by
    have := (divideInteger_has (add_has (point_has left) (point_has right)) hcen).2
    rw [← hcc]; exact_mod_cast this
  have h2 : half.Has w := by
    have := (divideInteger_has (point_has (right - left)) hhalf).2
    rw [← hw]; push_cast at this ⊢; exact this
  have hα := sub_has hσ unit_has
  have e1 := mul_has hA (exp_has h1 hec) hau
  have e2 := mul_has hA (exp_has (add_has (mul_has h1 hα hca) hκ) hea) hav
  have e3 := mul_has hB (exp_has (add_has (mul_has h1 hσ hcs) hκ) hes) hbp
  have s2 := mul_has hα h2 hsv
  have s3 := mul_has hσ h2 hsp
  set α1 := R.A * Real.exp cc with hα1
  set α2 := R.A * Real.exp (cc * (R.σ - 1) + R.κ) with hα2
  set α3 := R.B * Real.exp (cc * R.σ + R.κ) with hα3
  obtain ⟨σ2, hσ2⟩ : ∃ σ2, (R.σ - 1) * w = σ2 := ⟨_, rfl⟩
  obtain ⟨σ3, hσ3⟩ : ∃ σ3, R.σ * w = σ3 := ⟨_, rfl⟩
  rw [hσ2] at s2
  rw [hσ3] at s3
  -- Tails.
  obtain ⟨d1, τ1, t1, b1⟩ := tail_has (series_has e1 h2 hauN) h2 htu
  obtain ⟨d2, τ2, t2, b2⟩ := tail_has (series_has e2 s2 havN) s2 htv
  obtain ⟨d3, τ3, t3, b3⟩ := tail_has (series_has e3 s3 hbpN) s3 htp
  have hnum : ∀ v, R.num (cc + w * v) = α1 * Real.exp (w * v) - α2 * Real.exp (σ2 * v) := by
    intro v
    unfold Region.num
    rw [hα1, hα2, mul_assoc, mul_assoc, ← Real.exp_add, ← Real.exp_add, ← hσ2]
    congr 3; ring_nf
  have hden : ∀ v, R.den (cc + w * v) =
      α1 * Real.exp (w * v) + α2 * Real.exp (σ2 * v) + α3 * Real.exp (σ3 * v) + R.D := by
    intro v
    unfold Region.den
    rw [hα1, hα2, hα3, mul_assoc, mul_assoc, mul_assoc, ← Real.exp_add, ← Real.exp_add, ← Real.exp_add,
      ← hσ2, ← hσ3]
    congr 3 <;> ring_nf
  have key := quotientIntegral_has (r := r) (order := order)
    (N := fun k => α1 * w ^ k / (k ! : ℝ) - α2 * σ2 ^ k / (k ! : ℝ))
    (Z := fun k => α1 * w ^ k / (k ! : ℝ) + α2 * σ2 ^ k / (k ! : ℝ) + α3 * σ3 ^ k / (k ! : ℝ) +
      if k = 0 then R.D else 0)
    (fN := fun v => R.num (cc + w * v)) (fZ := fun v => R.den (cc + w * v))
    (εN := τ1 + τ2) (εZ := τ1 + τ2 + τ3)
    (fun k hk => by
      have hk' := collect_eq hn k (by omega)
      peel hk' with x hx
      peel hk' with y hy
      rw [← Option.some.inj hk']; exact sub_has (series_has e1 h2 hx) (series_has e2 s2 hy))
    (fun k hk => by
      have hk' := collect_eq hz k (by omega)
      peel hk' with x hx
      peel hk' with y hy
      peel hk' with u hu
      rw [← Option.some.inj hk']
      have hs := add_has (add_has (series_has e1 h2 hx) (series_has e2 s2 hy)) (series_has e3 s3 hu)
      by_cases hk0 : k = 0
      · simp only [hk0, ite_true] at hs ⊢; exact add_has hs hD
      · simp only [hk0, ite_false, add_zero]; exact hs)
    (add_has t1 t2) (add_has (add_has t1 t2) t3) le_rfl le_rfl h2
    (fun v hv => by
      have k1 := (term_tail order (α := α1) hv d1).trans b1
      have k2 := (term_tail order (α := α2) hv d2).trans b2
      rw [hnum]
      have e : α1 * Real.exp (w * v) - α2 * Real.exp (σ2 * v) -
          ∑ k ∈ range (order + 1), (α1 * w ^ k / (k ! : ℝ) - α2 * σ2 ^ k / (k ! : ℝ)) * v ^ k =
          (α1 * Real.exp (w * v) - ∑ k ∈ range (order + 1), α1 * w ^ k / (k ! : ℝ) * v ^ k) -
          (α2 * Real.exp (σ2 * v) - ∑ k ∈ range (order + 1), α2 * σ2 ^ k / (k ! : ℝ) * v ^ k) := by
        simp only [sub_mul, sum_sub_distrib]; ring
      rw [e]
      exact (abs_sub _ _).trans (add_le_add k1 k2))
    (fun v hv => by
      have k1 := (term_tail order (α := α1) hv d1).trans b1
      have k2 := (term_tail order (α := α2) hv d2).trans b2
      have k3 := (term_tail order (α := α3) hv d3).trans b3
      rw [hden]
      have hd0 : ∑ k ∈ range (order + 1), (if k = 0 then R.D else 0) * v ^ k = R.D := by
        rw [sum_eq_single 0 (fun k _ hk => by simp [hk]) (fun h => by simp at h)]; simp
      have e : α1 * Real.exp (w * v) + α2 * Real.exp (σ2 * v) + α3 * Real.exp (σ3 * v) + R.D -
          ∑ k ∈ range (order + 1), (α1 * w ^ k / (k ! : ℝ) + α2 * σ2 ^ k / (k ! : ℝ) + α3 * σ3 ^ k / (k ! : ℝ) +
            if k = 0 then R.D else 0) * v ^ k =
          (α1 * Real.exp (w * v) - ∑ k ∈ range (order + 1), α1 * w ^ k / (k ! : ℝ) * v ^ k) +
          (α2 * Real.exp (σ2 * v) - ∑ k ∈ range (order + 1), α2 * σ2 ^ k / (k ! : ℝ) * v ^ k) +
          (α3 * Real.exp (σ3 * v) - ∑ k ∈ range (order + 1), α3 * σ3 ^ k / (k ! : ℝ) * v ^ k) := by
        simp only [add_mul, sum_add_distrib, hd0]; ring
      rw [e]
      exact (abs_add_le _ _).trans (add_le_add ((abs_add_le _ _).trans (add_le_add k1 k2)) k3)) hr
  obtain ⟨hq, hpt, hJ⟩ := key
  set Q := quotient (fun k => α1 * w ^ k / (k ! : ℝ) - α2 * σ2 ^ k / (k ! : ℝ))
    (fun k => α1 * w ^ k / (k ! : ℝ) + α2 * σ2 ^ k / (k ! : ℝ) + α3 * σ3 ^ k / (k ! : ℝ) +
      if k = 0 then R.D else 0)
  have hl : (left : ℝ) / 2 ^ 56 = cc - w := by rw [← hcc, ← hw]; ring
  have hr' : (right : ℝ) / 2 ^ 56 = cc + w := by rw [← hcc, ← hw]; ring
  have hcell : ∀ t ∈ Set.Icc ((left : ℝ) / 2 ^ 56) ((right : ℝ) / 2 ^ 56), 0 < R.den t ∧
      |R.rate t - ∑ k ∈ range (order + 1), Q k * ((t - cc) / w) ^ k| ≤ r.density / 2 ^ 56 := by
    intro t ht
    rw [hl, hr'] at ht
    have hv : |(t - cc) / w| ≤ 1 := by
      rw [abs_div, abs_of_pos hwpos, div_le_one hwpos, abs_le]
      constructor <;> linarith [ht.1, ht.2]
    have e : cc + w * ((t - cc) / w) = t := by rw [mul_div_cancel₀ _ hwpos.ne']; ring
    have := hpt _ hv
    rwa [e] at this
  refine ⟨rfl, rfl, ⟨hlr, Q, hq, ?_⟩, hJ _ ?_⟩
  · simp only [hcc, hw]; exact hcell
  · have hab : (left : ℝ) / 2 ^ 56 ≤ right / 2 ^ 56 := by rw [hl, hr']; linarith
    have hint := cell_integral order Q hwpos hab (R.rate_continuousOn fun t ht => (hcell t ht).1)
      (fun t ht => (hcell t ht).2)
    have e1 : ((right : ℝ) / 2 ^ 56 - cc) / w = 1 := by rw [hr', add_sub_cancel_left, div_self hwpos.ne']
    have e2 : ((left : ℝ) / 2 ^ 56 - cc) / w = -1 := by
      rw [hl, show cc - w - cc = -w by ring, neg_div, div_self hwpos.ne']
    have e3 : (right : ℝ) / 2 ^ 56 - left / 2 ^ 56 = 2 * w := by rw [hl, hr']; ring
    rw [e1, e2, e3] at hint
    exact hint

/-- `TaylorCell::integral`: a stored cell answers for any part of itself. -/
def Cell.integral (c : Cell) (left right : ℤ) : Option Interval :=
  if c.left ≤ left ∧ right ≤ c.right ∧ left ≤ right then do
    let half ← (point (c.right - c.left)).divideInteger 2
    let center ← ((point c.left).add (point c.right)).divideInteger 2
    let v0 ← ((point left).sub center).div half
    let v1 ← ((point right).sub center).div half
    let total ← sumM (fun k => do
      let p1 ← power v1 k
      let p0 ← power v0 k
      let m ← (c.q k).mul (p1.sub p0)
      m.divideInteger ((k : ℤ) + 1)) (c.order + 1) zero
    let error ← (point c.density).mul (point (right - left))
    let body ← total.mul half
    body.widen error.hi
  else none
where
  /-- The running powers `v^(k+1)`. -/
  power (v : Interval) : ℕ → Option Interval
    | 0 => some v
    | k + 1 => do
      let p ← power v k
      p.mul v

theorem power_has {v : Interval} (hv : v.Has x) : ∀ {k : ℕ} {i : Interval},
    Cell.integral.power v k = some i → i.Has (x ^ (k + 1))
  | 0, i, h => by
    simp only [Cell.integral.power, Option.some.injEq] at h
    subst h; simpa using hv
  | k + 1, i, h => by
    rw [Cell.integral.power] at h
    peel h with p hp
    rw [pow_succ]
    exact mul_has (power_has hv hp) hv h

/-- **Part of a stored cell.** The interval it returns contains the integral over that part. -/
theorem Cell.integral_has {c : Cell} {R : Region} {left right : ℤ} (hc : c.Valid R)
    (h : c.integral left right = some i) :
    i.Has (∫ t in ((left : ℝ) / 2 ^ 56)..((right : ℝ) / 2 ^ 56), R.rate t) := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  obtain ⟨hlr, Q, hq, hpt⟩ := hc
  unfold Cell.integral at h
  split at h
  swap
  · cases h
  rename_i hr
  peel h with half hhalf
  peel h with center hcen
  peel h with v0 hv0
  peel h with v1 hv1
  peel h with total htotal
  peel h with error herr
  peel h with body hbody
  obtain ⟨cc, hcc⟩ : ∃ cc : ℝ, ((c.left : ℝ) / 2 ^ 56 + c.right / 2 ^ 56) / 2 = cc := ⟨_, rfl⟩
  obtain ⟨w, hw⟩ : ∃ w : ℝ, ((c.right : ℝ) - c.left) / 2 ^ 56 / 2 = w := ⟨_, rfl⟩
  have hlr' : (c.left : ℝ) < c.right := by exact_mod_cast hlr
  have hwpos : 0 < w := by
    rw [← hw]
    have : (0 : ℝ) < c.right - c.left := by linarith
    positivity
  rw [hcc, hw] at hpt
  have h1 : center.Has cc := by
    have := (divideInteger_has (add_has (point_has c.left) (point_has c.right)) hcen).2
    rw [← hcc]; exact_mod_cast this
  have h2 : half.Has w := by
    have := (divideInteger_has (point_has (c.right - c.left)) hhalf).2
    rw [← hw]; push_cast at this ⊢; exact this
  have b0 := div_has (sub_has (point_has left) h1) h2 hv0
  have b1 := div_has (sub_has (point_has right) h1) h2 hv1
  set x0 := ((left : ℝ) / 2 ^ 56 - cc) / w
  set x1 := ((right : ℝ) / 2 ^ 56 - cc) / w
  have hsum := sumM_has (g := fun k => Q k * (x1 ^ (k + 1) - x0 ^ (k + 1)) / (k + 1)) zero_has
    (fun k hk v hv => by
      peel hv with p1 hp1
      peel hv with p0 hp0
      peel hv with m hm
      have := (divideInteger_has (mul_has (hq k (by omega))
        (sub_has (power_has b1 hp1) (power_has b0 hp0)) hm) hv).2
      push_cast at this; exact this) htotal
  have e : 0 + ∑ k ∈ range (c.order + 1), Q k * (x1 ^ (k + 1) - x0 ^ (k + 1)) / (k + 1) =
      primitive c.order Q x1 - primitive c.order Q x0 := by
    unfold primitive
    rw [zero_add, ← sum_sub_distrib]
    exact sum_congr rfl fun k _ => by ring
  rw [e] at hsum
  have hbody' := mul_has hsum h2 hbody
  have h0 : (left : ℝ) ≤ right := by exact_mod_cast hr.2.2
  have hab : (left : ℝ) / 2 ^ 56 ≤ right / 2 ^ 56 := by gcongr
  have hsub : ∀ t ∈ Set.Icc ((left : ℝ) / 2 ^ 56) ((right : ℝ) / 2 ^ 56),
      t ∈ Set.Icc ((c.left : ℝ) / 2 ^ 56) ((c.right : ℝ) / 2 ^ 56) := by
    intro t ht
    have h3 : (c.left : ℝ) ≤ left := by exact_mod_cast hr.1
    have h4 : (right : ℝ) ≤ c.right := by exact_mod_cast hr.2.1
    have h5 : (c.left : ℝ) / 2 ^ 56 ≤ left / 2 ^ 56 := by gcongr
    have h6 : (right : ℝ) / 2 ^ 56 ≤ c.right / 2 ^ 56 := by gcongr
    exact ⟨h5.trans ht.1, ht.2.trans h6⟩
  have hint := cell_integral c.order Q hwpos hab
    (R.rate_continuousOn fun t ht => (hpt t (hsub t ht)).1) (fun t ht => (hpt t (hsub t ht)).2)
  have herr' := (mul_has (point_has c.density) (point_has (right - left)) herr).2
  refine widen_has hbody' h ?_
  refine le_trans ?_ herr'
  gcongr
  rw [mul_comm (primitive c.order Q x1 - primitive c.order Q x0) w]
  refine hint.trans (le_of_eq ?_)
  push_cast; ring

end Oracle

end Dusk
