import Dusk.Oracle.Cell
import Dusk.Interval.Log

/-!
# Closed forms

Where the price is `k u` or `k u²`, or the native curve has no layers, `op_gamm.rs` integrates
the rate by an elementary primitive instead of a Taylor model. Each primitive is differentiated
here, and the interval program that evaluates it is shown to contain the integral.
-/

namespace Dusk

namespace Oracle

open Dusk.Interval

variable {i a b d offset : Interval} {left right : ℤ} {R : Region}

theorem integral_of_primitive {F : ℝ → ℝ} {s t : ℝ} (hst : s ≤ t)
    (hpos : ∀ v ∈ Set.Icc s t, 0 < R.den v) (hF : ∀ v ∈ Set.Icc s t, HasDerivAt F (R.rate v) v) :
    ∫ v in s..t, R.rate v = F t - F s := by
  refine intervalIntegral.integral_eq_sub_of_hasDerivAt (fun v hv => ?_) ?_
  · rw [Set.uIcc_of_le hst] at hv; exact hF v hv
  · apply ContinuousOn.intervalIntegrable
    rw [Set.uIcc_of_le hst]; exact R.rate_continuousOn hpos

/-! ## Price `k u` -/

/-- The branch for slope one. -/
def linearForm (a b d k u0 u1 : Interval) (width : Interval) : Option Interval := do
  let kb ← k.mul b
  let l := a.add kb
  let ka ← k.mul a
  let h := d.add ka
  if (l.lo ≤ 0 ∧ 0 ≤ l.hi) ∨ (h.lo ≤ 0 ∧ 0 ≤ h.hi) then none
  else
    let lu0 ← l.mul u0
    let z0 := lu0.add h
    let lu1 ← l.mul u1
    let z1 := lu1.add h
    let ratio ← z1.div z0
    let logarithm ← ratio.ln
    let kh ← k.div h
    let inv ← unit.div l
    let m ← (inv.add kh).mul logarithm
    let n ← kh.mul width
    a.mul (m.sub n)

theorem ne_zero_of_apart {l : Interval} {x : ℝ} (hx : l.Has x) (h : ¬(l.lo ≤ 0 ∧ 0 ≤ l.hi)) : x ≠ 0 := by
  rintro rfl
  have h1 := hx.1; have h2 := hx.2
  rw [zero_mul] at h1 h2
  exact h ⟨by exact_mod_cast h1, by exact_mod_cast h2⟩

theorem linearForm_has {k u0 u1 width : Interval} (hA : a.Has R.A) (hB : b.Has R.B) (hD : d.Has R.D)
    (hk : k.Has (Real.exp R.κ)) (hσ : R.σ = 1) (hlr : left ≤ right)
    (h0 : u0.Has (Real.exp (left / 2 ^ 56))) (h1 : u1.Has (Real.exp (right / 2 ^ 56)))
    (hwidth : width.Has ((right - left) / 2 ^ 56))
    (hpos : ∀ v ∈ Set.Icc ((left : ℝ) / 2 ^ 56) ((right : ℝ) / 2 ^ 56), 0 < R.den v)
    (h : linearForm a b d k u0 u1 width = some i) :
    i.Has (∫ t in ((left : ℝ) / 2 ^ 56)..((right : ℝ) / 2 ^ 56), R.rate t) := by
  unfold linearForm at h
  peel h with kb hkb
  peel h with ka hka
  dsimp only at h
  split at h
  · cases h
  rename_i hne
  rw [not_or] at hne
  peel h with lu0 hlu0
  peel h with lu1 hlu1
  peel h with ratio hratio
  peel h with logarithm hlog
  peel h with kh hkh
  peel h with inv hinv
  peel h with m hm
  peel h with n hn
  obtain ⟨K, hK⟩ : ∃ K, Real.exp R.κ = K := ⟨_, rfl⟩
  rw [hK] at hk
  have hKpos : 0 < K := hK ▸ Real.exp_pos _
  have e1 := add_has hA (mul_has hk hB hkb)
  have e2 := add_has hD (mul_has hk hA hka)
  obtain ⟨L, hL⟩ : ∃ L, R.A + K * R.B = L := ⟨_, rfl⟩
  obtain ⟨H, hH⟩ : ∃ H, R.D + K * R.A = H := ⟨_, rfl⟩
  rw [hL] at e1
  rw [hH] at e2
  have hL0 := ne_zero_of_apart e1 hne.1
  have hH0 := ne_zero_of_apart e2 hne.2
  -- The denominator and numerator in `u`.
  have hden : ∀ t, R.den t = L * Real.exp t + H := by
    intro t
    unfold Region.den
    rw [hσ, sub_self, zero_mul, zero_add, one_mul, Real.exp_add, hK, ← hL, ← hH]; ring
  have hnum : ∀ t, R.num t = R.A * (Real.exp t - K) := by
    intro t
    unfold Region.num
    rw [hσ, sub_self, zero_mul, zero_add, hK]; ring
  have z0 := add_has (mul_has e1 h0 hlu0) e2
  have z1 := add_has (mul_has e1 h1 hlu1) e2
  have hle : (left : ℝ) / 2 ^ 56 ≤ right / 2 ^ 56 := by
    have : (left : ℝ) ≤ right := by exact_mod_cast hlr
    gcongr
  have p0 := hpos _ (Set.left_mem_Icc.2 hle)
  have p1 := hpos _ (Set.right_mem_Icc.2 hle)
  rw [hden] at p0 p1
  have hlogv := (ln_has (div_has z1 z0 hratio) hlog).2
  rw [Real.log_div p1.ne' p0.ne'] at hlogv
  have hkhv := div_has hk e2 hkh
  have hres := mul_has hA (sub_has (mul_has (add_has (div_has unit_has e1 hinv) hkhv) hlogv hm)
    (mul_has hkhv hwidth hn)) h
  convert hres using 1
  rw [integral_of_primitive (F := fun t => R.A * ((1 / L + K / H) * Real.log (L * Real.exp t + H) - K / H * t))
    hle hpos (fun t ht => ?_)]
  · ring
  · have hp := hpos t ht
    rw [hden] at hp
    have hd1 : HasDerivAt (fun t => L * Real.exp t + H) (L * Real.exp t) t :=
      ((Real.hasDerivAt_exp t).const_mul L).add_const H
    have hd := (((hd1.log hp.ne').const_mul (1 / L + K / H)).sub ((hasDerivAt_id t).const_mul (K / H))).const_mul R.A
    refine hd.congr_deriv ?_
    unfold Region.rate
    rw [hnum, hden]
    field_simp
    ring

/-! ## Price `k u²` -/

/-- `abs` of the program: an interval that contains zero is rejected. -/
def absApart (v : Interval) : Option Interval :=
  if 0 < v.lo then some v else if v.hi < 0 then some v.neg else none

theorem absApart_has {v : Interval} {x : ℝ} (hx : v.Has x) (h : absApart v = some i) :
    x ≠ 0 ∧ i.Has |x| := by
  have hp : (0 : ℝ) < 2 ^ 56 := by positivity
  unfold absApart at h
  split at h
  · rename_i h0; cases h
    have h1 : (0 : ℝ) < i.lo := by exact_mod_cast h0
    have : 0 < x := by
      by_contra hn
      have := hx.1
      nlinarith
    exact ⟨this.ne', by rwa [abs_of_pos this]⟩
  split at h
  · rename_i h0; cases h
    have h1 : (v.hi : ℝ) < 0 := by exact_mod_cast h0
    have : x < 0 := by
      by_contra hn
      have := hx.2
      nlinarith
    exact ⟨this.ne, by rw [abs_of_neg this]; exact neg_has hx⟩
  · cases h

/-- `log_ratio`. -/
def logRatio (qa qb root u : Interval) : Option Interval := do
  let m ← qa.mul u
  let w := (m.scale 2).add qb
  let n ← absApart (w.sub root)
  let e ← absApart (w.add root)
  let q ← n.div e
  q.ln

theorem logRatio_has {qa qb root u : Interval} {QA QB r x : ℝ} (ha : qa.Has QA) (hb : qb.Has QB)
    (hr : root.Has r) (hu : u.Has x) (h : logRatio qa qb root u = some i) :
    2 * QA * x + QB - r ≠ 0 ∧ 2 * QA * x + QB + r ≠ 0 ∧
      i.Has (Real.log (2 * QA * x + QB - r) - Real.log (2 * QA * x + QB + r)) := by
  unfold logRatio at h
  peel h with m hm
  peel h with n hn
  peel h with e he
  peel h with q hq
  have hw := add_has (scale_has (mul_has ha hu hm) 2) hb
  push_cast at hw
  rw [show QA * x * 2 + QB = 2 * QA * x + QB by ring] at hw
  obtain ⟨n0, hn'⟩ := absApart_has (sub_has hw hr) hn
  obtain ⟨e0, he'⟩ := absApart_has (add_has hw hr) he
  refine ⟨n0, e0, ?_⟩
  have := (ln_has (div_has hn' he' hq) h).2
  rwa [Real.log_div (abs_ne_zero.2 n0) (abs_ne_zero.2 e0), Real.log_abs, Real.log_abs] at this

/-- The primitive of `u / (qa u² + qb u + qc)` between the ends. -/
def squareDelta (qa qb qc u0 u1 : Interval) (width : Interval) : Option Interval :=
  if qa = zero then do
    let m1 ← qb.mul u1
    let m0 ← qb.mul u0
    let q ← (m1.add qc).div (m0.add qc)
    let g ← q.ln
    g.div qb
  else if qc = zero then do
    let m1 ← qa.mul u1
    let m0 ← qa.mul u0
    let q ← (m1.add qb).div (m0.add qb)
    let g ← q.ln
    (width.sub g).div qb
  else do
    let s ← qb.mul qb
    let p ← qa.mul qc
    let root ← (s.sub (p.scale 4)).sqrt
    if root.lo ≤ 0 then none
    else do
      let g1 ← logRatio qa qb root u1
      let g0 ← logRatio qa qb root u0
      (g1.sub g0).div root

/-- The branch for slope two. -/
def squareForm (a b d k u0 u1 : Interval) (width : Interval) : Option Interval := do
  let qa ← k.mul b
  let qb ← a.mul (unit.add k)
  let scale ← a.mul (unit.sub k)
  let delta ← squareDelta qa qb d u0 u1 width
  scale.mul delta

theorem squareForm_has {k u0 u1 width : Interval} (hA : a.Has R.A) (hB : b.Has R.B) (hD : d.Has R.D)
    (hk : k.Has (Real.exp R.κ)) (hσ : R.σ = 2) (hlr : left ≤ right)
    (h0 : u0.Has (Real.exp (left / 2 ^ 56))) (h1 : u1.Has (Real.exp (right / 2 ^ 56)))
    (hwidth : width.Has ((right - left) / 2 ^ 56))
    (hpos : ∀ v ∈ Set.Icc ((left : ℝ) / 2 ^ 56) ((right : ℝ) / 2 ^ 56), 0 < R.den v)
    (h : squareForm a b d k u0 u1 width = some i) :
    i.Has (∫ t in ((left : ℝ) / 2 ^ 56)..((right : ℝ) / 2 ^ 56), R.rate t) := by
  have hp56 : (0 : ℝ) < 2 ^ 56 := by positivity
  unfold squareForm at h
  peel h with qa hqa
  peel h with qb hqb
  peel h with scale hscale
  peel h with delta hdelta
  obtain ⟨K, hK⟩ : ∃ K, Real.exp R.κ = K := ⟨_, rfl⟩
  rw [hK] at hk
  have ea := mul_has hk hB hqa
  have eb := mul_has hA (add_has unit_has hk) hqb
  have es := mul_has hA (sub_has unit_has hk) hscale
  obtain ⟨QA, hQA⟩ : ∃ QA, K * R.B = QA := ⟨_, rfl⟩
  obtain ⟨QB, hQB⟩ : ∃ QB, R.A * (1 + K) = QB := ⟨_, rfl⟩
  rw [hQA] at ea
  rw [hQB] at eb
  have hexp2 : ∀ t : ℝ, Real.exp (2 * t) = Real.exp t * Real.exp t := by
    intro t; rw [← Real.exp_add]; congr 1; ring
  have hden : ∀ t, R.den t = QA * Real.exp t * Real.exp t + QB * Real.exp t + R.D := by
    intro t
    unfold Region.den
    rw [hσ, show ((2 : ℝ) - 1) * t + R.κ = t + R.κ by ring, Real.exp_add, Real.exp_add, hexp2, hK,
      ← hQA, ← hQB]
    ring
  have hrate : ∀ t, R.rate t = R.A * (1 - K) * (Real.exp t / R.den t) := by
    intro t
    unfold Region.rate Region.num
    rw [hσ, show ((2 : ℝ) - 1) * t + R.κ = t + R.κ by ring, Real.exp_add, hK]
    ring
  have hle : (left : ℝ) / 2 ^ 56 ≤ right / 2 ^ 56 := by
    have : (left : ℝ) ≤ right := by exact_mod_cast hlr
    gcongr
  set s0 := (left : ℝ) / 2 ^ 56
  set s1 := (right : ℝ) / 2 ^ 56
  have hwidth' : width.Has (s1 - s0) := by
    rw [show s1 - s0 = ((right : ℝ) - left) / 2 ^ 56 by simp only [s0, s1]; ring]; exact hwidth
  -- It is enough to integrate `u / den`.
  suffices hs : ∃ F : ℝ → ℝ, (∀ t ∈ Set.Icc s0 s1, HasDerivAt F (Real.exp t / R.den t) t) ∧
      delta.Has (F s1 - F s0) by
    obtain ⟨F, hF, hd⟩ := hs
    have := mul_has es hd h
    convert this using 1
    rw [integral_of_primitive (F := fun t => R.A * (1 - K) * F t) hle hpos (fun t ht => ?_)]
    · ring
    · rw [hrate]; exact (hF t ht).const_mul _
  have p0 := hpos _ (Set.left_mem_Icc.2 hle)
  have p1 := hpos _ (Set.right_mem_Icc.2 hle)
  unfold squareDelta at hdelta
  split at hdelta
  · -- No square term.
    rename_i hz
    have hQA0 : QA = 0 := has_zero (hz ▸ ea)
    peel hdelta with m1 hm1
    peel hdelta with m0 hm0
    peel hdelta with q hq
    peel hdelta with g hg
    have hQB0 := div_ne_zero eb hdelta
    have hden' : ∀ t, R.den t = QB * Real.exp t + R.D := by intro t; rw [hden, hQA0]; ring
    rw [hden'] at p0 p1
    have hl := (ln_has (div_has (add_has (mul_has eb h1 hm1) hD) (add_has (mul_has eb h0 hm0) hD) hq) hg).2
    rw [Real.log_div p1.ne' p0.ne'] at hl
    refine ⟨fun t => Real.log (QB * Real.exp t + R.D) / QB, fun t ht => ?_, ?_⟩
    · have hp := hpos t ht
      rw [hden'] at hp ⊢
      have hd1 : HasDerivAt (fun t => QB * Real.exp t + R.D) (QB * Real.exp t) t :=
        ((Real.hasDerivAt_exp t).const_mul QB).add_const _
      exact ((hd1.log hp.ne').div_const QB).congr_deriv (by field_simp)
    · have := div_has hl eb hdelta
      dsimp only
      rwa [← sub_div]
  split at hdelta
  · -- No constant term.
    rename_i hz
    have hD0 : R.D = 0 := has_zero (hz ▸ hD)
    peel hdelta with m1 hm1
    peel hdelta with m0 hm0
    peel hdelta with q hq
    peel hdelta with g hg
    have hQB0 := div_ne_zero eb hdelta
    have hden' : ∀ t, R.den t = Real.exp t * (QA * Real.exp t + QB) := by intro t; rw [hden, hD0]; ring
    have hpos' : ∀ t ∈ Set.Icc s0 s1, 0 < QA * Real.exp t + QB := by
      intro t ht
      have := hpos t ht
      rw [hden'] at this
      exact (mul_pos_iff_of_pos_left (Real.exp_pos t)).1 this
    have q0 := hpos' _ (Set.left_mem_Icc.2 hle)
    have q1 := hpos' _ (Set.right_mem_Icc.2 hle)
    have hl := (ln_has (div_has (add_has (mul_has ea h1 hm1) eb) (add_has (mul_has ea h0 hm0) eb) hq) hg).2
    rw [Real.log_div q1.ne' q0.ne'] at hl
    refine ⟨fun t => (t - Real.log (QA * Real.exp t + QB)) / QB, fun t ht => ?_, ?_⟩
    · have hp := hpos' t ht
      have he := Real.exp_pos t
      rw [hden']
      have hd1 : HasDerivAt (fun t => QA * Real.exp t + QB) (QA * Real.exp t) t :=
        ((Real.hasDerivAt_exp t).const_mul QA).add_const _
      refine (((hasDerivAt_id t).sub (hd1.log hp.ne')).div_const QB).congr_deriv ?_
      field_simp
      ring
    · have := div_has (sub_has hwidth' hl) eb hdelta
      dsimp only
      convert this using 1
      ring
  · -- Two real roots.
    peel hdelta with s hs
    peel hdelta with p hp
    peel hdelta with root hroot
    split at hdelta
    · cases hdelta
    rename_i hr0
    rw [not_le] at hr0
    peel hdelta with g1 hg1
    peel hdelta with g0 hg0
    have hdisc := sub_has (mul_has eb eb hs) (scale_has (mul_has ea hD hp) 4)
    push_cast at hdisc
    obtain ⟨Δ, hΔ⟩ : ∃ Δ, QB * QB - QA * R.D * 4 = Δ := ⟨_, rfl⟩
    rw [hΔ] at hdisc
    have hr := sqrt_has hdisc hroot
    have hrpos : 0 < √Δ := by
      by_contra hn
      have h2 := hr.1
      have h3 : (0 : ℝ) < root.lo := by exact_mod_cast hr0
      nlinarith
    have hΔpos : 0 < Δ := Real.sqrt_pos.1 hrpos
    have hsq : √Δ * √Δ = Δ := Real.mul_self_sqrt hΔpos.le
    obtain ⟨n1, d1, l1⟩ := logRatio_has ea eb hr h1 hg1
    obtain ⟨-, -, l0⟩ := logRatio_has ea eb hr h0 hg0
    have hfac : ∀ t, (2 * QA * Real.exp t + QB - √Δ) * (2 * QA * Real.exp t + QB + √Δ) =
        4 * QA * R.den t := by
      intro t
      rw [hden, show (2 * QA * Real.exp t + QB - √Δ) * (2 * QA * Real.exp t + QB + √Δ) =
        (2 * QA * Real.exp t + QB) ^ 2 - √Δ * √Δ by ring, hsq, ← hΔ]
      ring
    have hQA0 : QA ≠ 0 := by
      intro h0
      have := hfac s1
      rw [h0] at this n1 d1
      rcases mul_eq_zero.1 (this.trans (by ring)) with h2 | h2
      · exact n1 h2
      · exact d1 h2
    refine ⟨fun t => (Real.log (2 * QA * Real.exp t + QB - √Δ) -
      Real.log (2 * QA * Real.exp t + QB + √Δ)) / √Δ, fun t ht => ?_, ?_⟩
    · have hp := hpos t ht
      have hne : (2 * QA * Real.exp t + QB - √Δ) * (2 * QA * Real.exp t + QB + √Δ) ≠ 0 := by
        rw [hfac]; exact mul_ne_zero (mul_ne_zero (by norm_num) hQA0) hp.ne'
      have a1 := left_ne_zero_of_mul hne
      have a2 := right_ne_zero_of_mul hne
      have hd0 : HasDerivAt (fun t => 2 * QA * Real.exp t + QB) (2 * QA * Real.exp t) t :=
        ((Real.hasDerivAt_exp t).const_mul (2 * QA)).add_const _
      refine ((((hd0.sub_const (√Δ)).log a1).sub ((hd0.add_const (√Δ)).log a2)).div_const (√Δ)).congr_deriv ?_
      rw [div_sub_div _ _ a1 a2, hfac, div_div, div_eq_div_iff
        (mul_ne_zero (mul_ne_zero (mul_ne_zero (by norm_num) hQA0) hp.ne') hrpos.ne') hp.ne']
      ring
    · have := div_has (sub_has l1 l0) hr hdelta
      dsimp only
      convert this using 1
      ring

/-! ## No concentrated layers -/

/-- The clipped branch of `cpmm_integral`: a constant rate. -/
def cpmmClipped (cap width : Interval) : Option Interval := do
  let e ← cap.exp
  let q ← (width.scale 2).div (unit.add e)
  return q.sub width

/-- The other branch. -/
def cpmmOpen (lam reference left right width : Interval) : Option Interval := do
  let primitive := fun (t : Interval) => do
    let m ← (t.scale 2).mul lam
    let e ← m.exp
    let l ← (e.add reference).ln
    l.div lam
  let p1 ← primitive right
  let p0 ← primitive left
  return (p1.sub p0).sub width

/-- The full-range region alone. -/
theorem cpmm_rate {R : Region} (hA : R.A = 1) (hB : R.B = 0) (hD : R.D = 0) (t : ℝ) :
    0 < R.den t ∧ R.rate t = 2 / (1 + Real.exp ((R.σ - 2) * t + R.κ)) - 1 := by
  have he := Real.exp_pos t
  have hz := Real.exp_pos ((R.σ - 2) * t + R.κ)
  have e : Real.exp ((R.σ - 1) * t + R.κ) = Real.exp t * Real.exp ((R.σ - 2) * t + R.κ) := by
    rw [← Real.exp_add]; congr 1; ring
  unfold Region.rate Region.num Region.den
  rw [hA, hB, hD, e]
  constructor
  · positivity
  · field_simp; ring

theorem cpmmClipped_has {cap width : Interval} (hA : R.A = 1) (hB : R.B = 0) (hD : R.D = 0)
    (hσ : R.σ = 2) (hκ : cap.Has R.κ) (hlr : left ≤ right)
    (hwidth : width.Has ((right - left) / 2 ^ 56)) (h : cpmmClipped cap width = some i) :
    i.Has (∫ t in ((left : ℝ) / 2 ^ 56)..((right : ℝ) / 2 ^ 56), R.rate t) := by
  unfold cpmmClipped at h
  peel h with e he
  peel h with q hq
  cases h
  have hle : (left : ℝ) / 2 ^ 56 ≤ right / 2 ^ 56 := by
    have : (left : ℝ) ≤ right := by exact_mod_cast hlr
    gcongr
  have := sub_has (div_has (scale_has hwidth 2) (add_has unit_has (exp_has hκ he)) hq) hwidth
  convert this using 1
  rw [integral_of_primitive (F := fun t => (2 / (1 + Real.exp R.κ) - 1) * t) hle
    (fun t _ => (cpmm_rate hA hB hD t).1) (fun t _ => ?_)]
  · push_cast; ring
  · rw [(cpmm_rate hA hB hD t).2, hσ, sub_self, zero_mul, zero_add]
    simpa using (hasDerivAt_id t).const_mul (2 / (1 + Real.exp R.κ) - 1)

theorem cpmmOpen_has {lam reference width : Interval} {l : ℝ} (hA : R.A = 1) (hB : R.B = 0)
    (hD : R.D = 0) (hσ : R.σ = 2 * (1 - l)) (hl : lam.Has l) (hκ : reference.Has (Real.exp R.κ))
    (hlr : left ≤ right) (hwidth : width.Has ((right - left) / 2 ^ 56))
    (h : cpmmOpen lam reference (point left) (point right) width = some i) :
    i.Has (∫ t in ((left : ℝ) / 2 ^ 56)..((right : ℝ) / 2 ^ 56), R.rate t) := by
  unfold cpmmOpen at h
  peel h with p1 hp1
  peel h with p0 hp0
  cases h
  have hprim : ∀ {v : ℤ} {p : Interval}, (do
      let m ← ((point v).scale 2).mul lam
      let e ← m.exp
      let l ← (e.add reference).ln
      l.div lam) = some p →
      l ≠ 0 ∧ p.Has (Real.log (Real.exp (2 * l * (v / 2 ^ 56)) + Real.exp R.κ) / l) := by
    intro v p hp
    peel hp with m hm
    peel hp with e he
    peel hp with g hg
    have h1 := mul_has (scale_has (point_has v) 2) hl hm
    have h2 := (ln_has (add_has (exp_has h1 he) hκ) hg).2
    refine ⟨div_ne_zero hl hp, ?_⟩
    have := div_has h2 hl hp
    convert this using 4
    push_cast; ring_nf
  obtain ⟨hl0, h1⟩ := hprim hp1
  obtain ⟨-, h0⟩ := hprim hp0
  have hle : (left : ℝ) / 2 ^ 56 ≤ right / 2 ^ 56 := by
    have : (left : ℝ) ≤ right := by exact_mod_cast hlr
    gcongr
  have := sub_has (sub_has h1 h0) hwidth
  convert this using 1
  rw [integral_of_primitive (F := fun t => Real.log (Real.exp (2 * l * t) + Real.exp R.κ) / l - t) hle
    (fun t _ => (cpmm_rate hA hB hD t).1) (fun t _ => ?_)]
  · ring
  · rw [(cpmm_rate hA hB hD t).2, hσ]
    have hpos : 0 < Real.exp (2 * l * t) + Real.exp R.κ := by positivity
    have hd1 : HasDerivAt (fun t => Real.exp (2 * l * t) + Real.exp R.κ)
        (Real.exp (2 * l * t) * (2 * l)) t := by
      have := ((hasDerivAt_id t).const_mul (2 * l)).exp
      simpa using this.add_const (Real.exp R.κ)
    refine (((hd1.log hpos.ne').div_const l).sub (hasDerivAt_id t)).congr_deriv ?_
    have e : Real.exp ((2 * (1 - l) - 2) * t + R.κ) = Real.exp R.κ / Real.exp (2 * l * t) := by
      rw [← Real.exp_sub]; congr 1; ring
    rw [e]
    have := Real.exp_pos (2 * l * t)
    field_simp

end Oracle

end Dusk
