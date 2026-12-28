import Dusk.Curve.Native
import Dusk.Oracle.Check

/-!
# The stored cuts stay apart

`Separated` holds for every shape a market can have, so the headline theorem needs no
condition on the stored curve. Each stored logarithm is at most 215 units of `2^-56` wide,
and the bounds of two bands are more than `10^9` units apart.
-/

namespace Dusk

namespace Interval

variable {k : Interval}

theorem roundedRatio_nat {a b d : ℕ} {up : Bool} {q : ℤ} (h : roundedRatio a b d up = some q) :
    0 < d ∧ q = ((if up then cdiv (a * b) d else a * b / d : ℕ) : ℤ) := by
  unfold roundedRatio at h
  simp only [Option.map_eq_some_iff] at h
  obtain ⟨m, hm, hq⟩ := h
  have hs : ∀ n : ℕ, decide ((n : ℤ) < 0) = false := fun n => decide_eq_false (by omega)
  rw [hs, hs, hs] at hm hq
  simp only [Int.natAbs_natCast, Bool.xor_false, Bool.false_eq_true, ite_false] at hm hq
  obtain ⟨hd, hm⟩ := unsignedRatio_eq hm
  exact ⟨hd, by rw [← hq, hm]⟩

/-- Division of nonnegative intervals. -/
theorem div_nat {a b c d : ℕ} (hc : 0 < c) (h : div ⟨a, b⟩ ⟨c, d⟩ = some k) :
    k = ⟨(a * 2 ^ 56 / d : ℕ), (cdiv (b * 2 ^ 56) c : ℕ)⟩ := by
  unfold div at h
  have e1 : (0 < (c : ℤ) ∨ (d : ℤ) < 0) := Or.inl (by exact_mod_cast hc)
  have e2 : ¬ (d : ℤ) < 0 := by omega
  dsimp only at h
  rw [ite_eq_left e1, ite_eq_right e2] at h
  unfold divPositive at h
  dsimp only at h
  rw [ite_eq_left (Int.natCast_nonneg a)] at h
  have eo : one = ((2 ^ 56 : ℕ) : ℤ) := by unfold one; norm_num
  rw [eo] at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at h
  obtain ⟨lo, hlo, hi, hhi, rfl⟩ := h
  rw [(roundedRatio_nat hlo).2, (roundedRatio_nat hhi).2]
  simp

/-- The normalized argument is `n` or lies between `n` and `n + 1`, with `n` in `[1, 2)`. -/
theorem normalize_nat {v p : ℕ} (hp : p < 4) (h1 : 2 ^ (54 + p) ≤ v) (h2 : v < 2 ^ (55 + p))
    (h : normalize v ((p : ℤ) - 2) = some k) :
    ∃ n e : ℕ, k = ⟨n, (n + e : ℕ)⟩ ∧ e ≤ 1 ∧ 2 ^ 56 ≤ n ∧ n < 2 ^ 57 := by
  unfold normalize at h
  interval_cases p
  · rw [ite_eq_right (by norm_num)] at h
    cases h
    exact ⟨v * 4, 0, by simp [point, scale], by norm_num, by omega, by omega⟩
  · rw [ite_eq_right (by norm_num)] at h
    cases h
    exact ⟨v * 2, 0, by simp [point, scale], by norm_num, by omega, by omega⟩
  · rw [ite_eq_left (by norm_num)] at h
    simp only [divideInteger, point] at h
    norm_num at h
    exact ⟨v, 0, by rw [← h]; simp, by norm_num, by omega, by omega⟩
  · rw [ite_eq_left (by norm_num)] at h
    simp only [divideInteger, point] at h
    norm_num at h
    refine ⟨v / 2, v % 2, ?_, by omega, by omega, by omega⟩
    rw [← h]
    congr 1
    split <;> omega

/-- `(m - 1) / (m + 1)` is known within 3 units. -/
theorem ratio_width {Q n e : ℕ} (hQ : 0 < Q) (hn : Q ≤ n) (he : e ≤ 1) :
    cdiv ((n + e - Q) * Q) (n + Q) ≤ (n - Q) * Q / (n + e + Q) + 3 := by
  obtain ⟨u, rfl⟩ := Nat.exists_eq_add_of_le hn
  rw [cdiv_le_iff (by omega), show Q + u + e - Q = u + e by omega, Nat.add_sub_cancel_left]
  have h1 := Nat.lt_div_mul_add (a := u * Q) (b := Q + u + e + Q) (by omega)
  have h2 : u * Q / (Q + u + e + Q) ≤ Q := by
    refine Nat.div_le_of_le_mul ?_
    nlinarith
  generalize u * Q / (Q + u + e + Q) = L at *
  have h3 : L * e ≤ Q := (Nat.mul_le_mul h2 he).trans (by omega)
  have h4 : e * Q ≤ Q := by nlinarith
  nlinarith

theorem scale_ln2_width {p : ℕ} (hp : p < 4) :
    (ln2.scale ((p : ℤ) - 2)).hi - (ln2.scale ((p : ℤ) - 2)).lo ≤ 2 := by
  interval_cases p <;> norm_num [scale, ln2, ln2Lo]

theorem sub_unit {a b : ℕ} (ha : 2 ^ 56 ≤ a) (hb : 2 ^ 56 ≤ b) :
    sub ⟨a, b⟩ unit = ⟨((a - 2 ^ 56 : ℕ) : ℤ), ((b - 2 ^ 56 : ℕ) : ℤ)⟩ := by
  rw [Nat.cast_sub ha, Nat.cast_sub hb]
  simp only [sub, neg, add, unit, one, Nat.cast_pow, Nat.cast_ofNat, sub_eq_add_neg]

theorem add_unit {a b : ℕ} : add ⟨a, b⟩ unit = ⟨((a + 2 ^ 56 : ℕ) : ℤ), ((b + 2 ^ 56 : ℕ) : ℤ)⟩ := by
  rw [Nat.cast_add, Nat.cast_add]
  simp only [add, unit, one, Nat.cast_pow, Nat.cast_ofNat]

/-- `ln_point` answers within 203 units, for arguments from 1/4 to 4. -/
theorem lnPoint_width {v : ℕ} (h1 : 2 ^ 54 ≤ v) (h2 : v < 2 ^ 58) (h : lnPoint v = some k) :
    k.hi - k.lo ≤ 203 := by
  unfold lnPoint at h
  rw [ite_eq_left (by omega)] at h
  dsimp only at h
  rw [Int.toNat_natCast] at h
  have s1 : 54 < Nat.size v := Nat.lt_size.2 h1
  have s2 : Nat.size v ≤ 58 := Nat.size_le.2 h2
  obtain ⟨p, hp⟩ := Nat.exists_eq_add_of_le (show 55 ≤ Nat.size v from s1)
  have hp4 : p < 4 := by omega
  have b1 : 2 ^ (54 + p) ≤ v := Nat.lt_size.1 (by omega)
  have b2 : v < 2 ^ (55 + p) := Nat.size_le.1 (by omega)
  rw [show (Nat.size v : ℤ) - 1 - 56 = (p : ℤ) - 2 by omega] at h
  rw [Option.bind_eq_some_iff] at h
  obtain ⟨m, hm, h⟩ := h
  obtain ⟨n, e, rfl, he, hn, -⟩ := normalize_nat hp4 b1 b2 hm
  have hs := scale_ln2_width hp4
  generalize ln2.scale ((p : ℤ) - 2) = shift at *
  split at h
  · cases h; omega
  · rw [Option.bind_eq_some_iff] at h
    obtain ⟨z, hz, h⟩ := h
    rw [Option.map_eq_some_iff] at h
    obtain ⟨t, ht, rfl⟩ := h
    rw [sub_unit hn (by omega), add_unit] at hz
    have hz := div_nat (by omega) hz
    have hw := ratio_width (Q := 2 ^ 56) (by positivity) hn he
    unfold lnSeries at ht
    split at ht
    · cases ht
      rw [hz]
      simp only [add]
      omega
    · cases ht

/-- `ln` answers within 215 units for a narrow interval. -/
theorem ln_width {a b : ℕ} (h1 : 2 ^ 54 ≤ a) (h2 : a < 2 ^ 58) (hab : a ≤ b) (hb : b ≤ a + 3)
    (h : ln ⟨a, b⟩ = some k) : k.hi - k.lo ≤ 215 := by
  unfold ln at h
  rw [Option.bind_eq_some_iff] at h
  obtain ⟨lower, hl, h⟩ := h
  have hw := lnPoint_width h1 h2 hl
  split at h
  · cases h; omega
  · rw [Option.map_eq_some_iff] at h
    obtain ⟨g, hg, rfl⟩ := h
    dsimp only at *
    have e : (b : ℤ) - a = ((b - a : ℕ) : ℤ) := by omega
    unfold point at hg
    rw [e] at hg
    have := div_nat (by omega) hg
    have h3 : cdiv ((b - a) * 2 ^ 56) a ≤ 12 := by rw [cdiv_le_iff (by omega)]; omega
    rw [this]; dsimp only; omega

end Interval

namespace Oracle

open Dusk.Interval

namespace Stored

/-- What the program stores for one bound: its logarithm within 215 units. -/
theorem storedLayer_width {weight : Interval} {high : ℕ} (h1 : nad ≤ high) (h2 : high ≤ 3 * nad) {I : LayerI}
    (h : storedLayer weight high = some I) :
    I.logLower.hi - I.logLower.lo ≤ 215 ∧ I.logUpper.hi - I.logUpper.lo ≤ 215 := by
  unfold storedLayer at h
  peel h with upper hu
  peel h with lower hl
  peel h with logLower hll
  peel h with logUpper hlu
  cases h
  dsimp only
  have hn : 0 < nad := by unfold nad; positivity
  have hu := (Interval.narrowed_some.mp hu).1
  unfold Interval.unsignedEndpoints at hu
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at hu
  obtain ⟨c, hc, d, hd, rfl⟩ := hu
  have hc := (unsignedRatio_eq hc).2
  have hd := (unsignedRatio_eq hd).2
  simp only [Bool.false_eq_true, ite_false, ite_true] at hc hd
  -- The stored bound is `c` or lies between `c` and `d ≤ c + 1`, with `c` in `[1, 3]`.
  have c1 : 2 ^ 56 ≤ c := by
    rw [hc, Nat.le_div_iff_mul_le hn, mul_comm]; exact Nat.mul_le_mul_right _ h1
  have c2 : c ≤ 3 * 2 ^ 56 := by
    rw [hc]; refine Nat.div_le_of_le_mul ?_
    calc high * 2 ^ 56 ≤ 3 * nad * 2 ^ 56 := Nat.mul_le_mul_right _ h2
      _ = _ := by ring
  have d1 : c ≤ d := by rw [hc, hd]; unfold cdiv; exact Nat.le_add_right _ _
  have d2 : d ≤ c + 1 := by rw [hc, hd]; unfold cdiv; split <;> omega
  refine ⟨?_, ln_width (by omega) (by omega) d1 (by omega) hlu⟩
  have eu : unit = ⟨((2 ^ 56 : ℕ) : ℤ), ((2 ^ 56 : ℕ) : ℤ)⟩ := by
    simp only [unit, one, Nat.cast_pow, Nat.cast_ofNat]
  rw [eu] at hl
  have hl := div_nat (by omega) hl
  rw [hl] at hll
  generalize hQ : (2 : ℕ) ^ 56 = Q at *
  have q0 : 0 < Q := by omega
  have e1 : Q / 4 ≤ Q * Q / d := by
    rw [Nat.le_div_iff_mul_le (by omega)]
    calc Q / 4 * d ≤ Q / 4 * (4 * Q) := Nat.mul_le_mul_left _ (by omega)
      _ = 4 * (Q / 4) * Q := by ring
      _ ≤ Q * Q := Nat.mul_le_mul_right _ (Nat.mul_div_le Q 4)
  have e2 : Q * Q / d ≤ Q := Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (by omega))
  have e3 : Q * Q / d ≤ cdiv (Q * Q) c := by
    refine Nat.div_le_of_le_mul ?_
    calc Q * Q ≤ cdiv (Q * Q) c * c := (cdiv_le_iff (by omega)).1 le_rfl
      _ ≤ cdiv (Q * Q) c * d := Nat.mul_le_mul_left _ d1
      _ = _ := by ring
  have e4 : cdiv (Q * Q) c ≤ Q * Q / d + 3 := by
    rw [cdiv_le_iff (by omega)]
    have := Nat.lt_div_mul_add (a := Q * Q) (b := d) (by omega)
    generalize Q * Q / d = L at *
    nlinarith
  subst hQ
  exact ln_width (by omega) (by omega) e3 e4 hll

/-- Stored values of numbers `10^-7` apart cannot touch. -/
theorem apart {i j : Interval} {x y : ℝ} (hi : i.Has x) (hj : j.Has y) (wi : i.hi - i.lo ≤ 215)
    (wj : j.hi - j.lo ≤ 215) (h : x + 1 / 10 ^ 7 ≤ y) : i.hi + 2 ≤ j.lo := by
  have h1 : (i.hi : ℝ) ≤ i.lo + 215 := by exact_mod_cast (by omega : i.hi ≤ i.lo + 215)
  have h2 : (j.hi : ℝ) ≤ j.lo + 215 := by exact_mod_cast (by omega : j.hi ≤ j.lo + 215)
  have h3 := hi.1
  have h4 := hj.2
  have h5 : x * 2 ^ 56 + 1 / 10 ^ 7 * 2 ^ 56 ≤ y * 2 ^ 56 := by rw [← add_mul]; gcongr
  have h6 : (432 : ℝ) ≤ 1 / 10 ^ 7 * 2 ^ 56 := by norm_num
  have : (i.hi : ℝ) + 2 ≤ j.lo := by linarith
  exact_mod_cast this

theorem inside {i : Interval} {x : ℝ} (hi : i.Has x) (wi : i.hi - i.lo ≤ 215) (h1 : -2 ≤ x) (h2 : x ≤ 2) :
    -(32 * one) ≤ i.lo ∧ i.hi ≤ 32 * one := by
  have w1 : (i.hi : ℝ) ≤ i.lo + 215 := by exact_mod_cast (by omega : i.hi ≤ i.lo + 215)
  have h3 := hi.1
  have h4 := hi.2
  have h5 : (-2 : ℝ) * 2 ^ 56 ≤ x * 2 ^ 56 := by gcongr
  have h6 : x * 2 ^ 56 ≤ (2 : ℝ) * 2 ^ 56 := by gcongr
  constructor
  · have : (-(32 * 2 ^ 56) : ℝ) ≤ i.lo := by norm_num at *; linarith
    unfold one; exact_mod_cast this
  · have : (i.hi : ℝ) ≤ 32 * 2 ^ 56 := by norm_num at *; linarith
    unfold one; exact_mod_cast this

/-- Two bounds at least `10^4` apart, on the scale `NAD`, and at most three. -/
def Spaced : List ℕ → Prop
  | [] => True
  | [h] => nad + 10 ^ 4 ≤ h ∧ h ≤ 3 * nad
  | [h, k] => nad + 10 ^ 4 ≤ h ∧ h + 10 ^ 4 ≤ k ∧ k ≤ 3 * nad
  | _ => False

/-- Distances of the logarithms of spaced bounds. -/
theorem log_gap {a b : ℕ} (ha : nad ≤ a) (hab : a + 10 ^ 4 ≤ b) (hb : b ≤ 3 * nad) :
    Real.log (a / nad) + 1 / 10 ^ 7 ≤ Real.log (b / nad) := by
  have hn : (0 : ℝ) < (nad : ℕ) := by unfold nad; positivity
  have ha' : ((nad : ℕ) : ℝ) ≤ a := by exact_mod_cast ha
  have hab' : (a : ℝ) + 10 ^ 4 ≤ b := by exact_mod_cast hab
  have hb' : (b : ℝ) ≤ 3 * (nad : ℕ) := by exact_mod_cast hb
  have a0 : (0 : ℝ) < a := by linarith
  have b0 : (0 : ℝ) < b := by linarith
  have h := log_sub_le (div_pos a0 hn) (div_pos b0 hn)
  have e : ((a : ℝ) / (nad : ℕ) - b / (nad : ℕ)) / (b / (nad : ℕ)) = -((b - a) / b) := by field_simp; ring
  rw [e] at h
  have h2 : 1 / 10 ^ 7 ≤ ((b : ℝ) - a) / b := by
    rw [le_div_iff₀ b0]
    unfold nad at hb'
    push_cast at hb'
    linarith
  linarith

theorem log_le_two {b : ℕ} (h0 : nad ≤ b) (hb : b ≤ 3 * nad) :
    0 ≤ Real.log (b / nad) ∧ Real.log (b / nad) ≤ 2 := by
  have hn : (0 : ℝ) < (nad : ℕ) := by unfold nad; positivity
  have h0' : ((nad : ℕ) : ℝ) ≤ b := by exact_mod_cast h0
  have hb' : (b : ℝ) ≤ 3 * (nad : ℕ) := by exact_mod_cast hb
  have h1 : (1 : ℝ) ≤ b / (nad : ℕ) := by rw [le_div_iff₀ hn]; linarith
  refine ⟨Real.log_nonneg h1, ?_⟩
  have h2 := Real.log_le_sub_one_of_pos (show (0 : ℝ) < b / (nad : ℕ) by linarith)
  have h3 : (b : ℝ) / (nad : ℕ) ≤ 3 := by rw [div_le_iff₀ hn]; exact hb'
  linarith

/-- What a stored layer says about the logarithm of its bound. -/
theorem storedLayer_logs {weight : Interval} {high : ℕ} {I : LayerI}
    (h : storedLayer weight high = some I) :
    I.logLower.Has (-Real.log (high / nad)) ∧ I.logUpper.Has (Real.log (high / nad)) := by
  unfold storedLayer at h
  peel h with upper hu
  peel h with lower hl
  peel h with logLower hll
  peel h with logUpper hlu
  cases h
  have e1 := ratio_has hu
  have e2 := div_has unit_has e1 hl
  refine ⟨?_, (ln_has e1 hlu).2⟩
  have := (ln_has e2 hll).2
  rwa [one_div, Real.log_inv] at this

theorem spaced_separated {weight : Interval} : ∀ {highs : List ℕ}, Spaced highs → ∀ {Is : List LayerI},
    storedLayers weight highs = some Is → (nestedCuts Is).Pairwise (fun p q => p.1.hi + 2 ≤ q.1.lo) ∧
      (∀ p ∈ nestedCuts Is, p.1.lo ≤ p.1.hi) ∧
      ∀ p ∈ nestedCuts Is, -(32 * one) ≤ p.1.lo ∧ p.1.hi ≤ 32 * one := by
  have m32 : (whole (-32)).Has (-32 : ℝ) := by exact_mod_cast whole_has (-32)
  have p32 : (whole 32).Has (32 : ℝ) := by exact_mod_cast whole_has 32
  have wm : (whole (-32)).hi - (whole (-32)).lo ≤ 215 := by simp [whole, point]
  have wp : (whole 32).hi - (whole 32).lo ≤ 215 := by simp [whole, point]
  have im : -(32 * one) ≤ (whole (-32)).lo ∧ (whole (-32)).hi ≤ 32 * one := by
    simp only [whole, point, one]; norm_num
  have ip : -(32 * one) ≤ (whole 32).lo ∧ (whole 32).hi ≤ 32 * one := by
    simp only [whole, point, one]; norm_num
  intro highs hs Is h
  match highs, hs with
  | [], _ =>
    simp only [storedLayers, Option.some.injEq] at h
    subst h; simp [nestedCuts]
  | [a], hs =>
    obtain ⟨h1, h2⟩ := hs
    unfold storedLayers at h
    peel h with I hI
    peel h with tail ht
    simp only [storedLayers, Option.some.injEq] at ht
    subst ht; cases h
    have n1 : nad ≤ a := (Nat.le_add_right _ _).trans h1
    obtain ⟨w1, w2⟩ := storedLayer_width n1 h2 hI
    obtain ⟨g1, g2⟩ := storedLayer_logs hI
    have l1 := log_gap (a := nad) le_rfl h1 h2
    have hn : ((nad : ℕ) : ℝ) ≠ 0 := by unfold nad; positivity
    rw [div_self hn, Real.log_one, zero_add] at l1
    have l2 := (log_le_two n1 h2).2
    generalize Real.log (a / nad) = x at *
    have p1 := apart m32 g1 wm w1 (by norm_num at *; linarith)
    have p2 := apart g1 g2 w1 w2 (by norm_num at *; linarith)
    have p3 := apart g2 p32 w2 wp (by norm_num at *; linarith)
    have o1 := m32.ordered
    have o2 := g1.ordered
    have o3 := g2.ordered
    have o4 := p32.ordered
    have i1 := inside g1 w1 (by linarith) (by norm_num at *; linarith)
    have i2 := inside g2 w2 (by norm_num at *; linarith) l2
    refine ⟨?_, ?_, ?_⟩
    · simp [nestedCuts]; omega
    · simp [nestedCuts]; omega
    · simp [nestedCuts]; omega
  | [a, b], hs =>
    obtain ⟨h1, h2, h3⟩ := hs
    unfold storedLayers at h
    peel h with I hI
    peel h with tail ht
    unfold storedLayers at ht
    peel ht with J hJ
    peel ht with tail' ht'
    simp only [storedLayers, Option.some.injEq] at ht'
    subst ht'; cases ht; cases h
    have n1 : nad ≤ a := (Nat.le_add_right _ _).trans h1
    have n2 : nad ≤ b := n1.trans ((Nat.le_add_right _ _).trans h2)
    have n3 : a ≤ 3 * nad := by omega
    obtain ⟨w1, w2⟩ := storedLayer_width n1 n3 hI
    obtain ⟨w3, w4⟩ := storedLayer_width n2 h3 hJ
    obtain ⟨g1, g2⟩ := storedLayer_logs hI
    obtain ⟨g3, g4⟩ := storedLayer_logs hJ
    have l1 := log_gap (a := nad) le_rfl h1 n3
    have hn : ((nad : ℕ) : ℝ) ≠ 0 := by unfold nad; positivity
    rw [div_self hn, Real.log_one, zero_add] at l1
    have l2 := log_gap n1 h2 h3
    have l3 := (log_le_two n2 h3).2
    generalize Real.log (a / nad) = x at *
    generalize Real.log (b / nad) = y at *
    have p1 := apart m32 g3 wm w3 (by norm_num at *; linarith)
    have p2 := apart g3 g1 w3 w1 (by norm_num at *; linarith)
    have p3 := apart g1 g2 w1 w2 (by norm_num at *; linarith)
    have p4 := apart g2 g4 w2 w4 (by norm_num at *; linarith)
    have p5 := apart g4 p32 w4 wp (by norm_num at *; linarith)
    have o1 := m32.ordered
    have o2 := g1.ordered
    have o3 := g2.ordered
    have o4 := g3.ordered
    have o5 := g4.ordered
    have o6 := p32.ordered
    have i1 := inside g1 w1 (by norm_num at *; linarith) (by norm_num at *; linarith)
    have i2 := inside g2 w2 (by norm_num at *; linarith) (by norm_num at *; linarith)
    have i3 := inside g3 w3 (by linarith) (by norm_num at *; linarith)
    have i4 := inside g4 w4 (by norm_num at *; linarith) l3
    refine ⟨?_, ?_, ?_⟩
    · simp [nestedCuts]; omega
    · simp [nestedCuts]; omega
    · simp [nestedCuts]; omega

/-! ## The shapes a market can have -/

/-- `sqrt_ratio_nad` of a band `width` basis points wide on each side. -/
def highOf (width : ℕ) : ℕ := Nat.sqrt ((nad + nad * width / 10000) * nad)

/-- It is the width the native curve uses too. -/
example (w : ℕ) : highOf w = Native.Parameters.width w := rfl

/-- The layers of a market: `core` and `fade` are its two widths, both zero on a plain curve. -/
def shapeOf (core fade : ℕ) : List ℕ :=
  if core = 0 then [] else if fade = 0 then [highOf core] else [highOf core, highOf (core + fade)]

theorem highOf_gap {v w : ℕ} (h : v < w) (hw : w ≤ 65535) : highOf v + 10 ^ 4 ≤ highOf w := by
  have e : ∀ u, nad + nad * u / 10000 = nad + 100000 * u := fun u => by unfold nad; omega
  unfold highOf
  rw [e, e, Nat.le_sqrt]
  have h1 := Nat.sqrt_le ((nad + 100000 * v) * nad)
  have h2 : Nat.sqrt ((nad + 100000 * v) * nad) ≤ 3 * nad := by
    refine Nat.sqrt_le_sqrt (?_ : _ ≤ 3 * nad * (3 * nad)) |>.trans (Nat.sqrt_eq _).le
    unfold nad; omega
  generalize Nat.sqrt ((nad + 100000 * v) * nad) = r at *
  have h3 : (nad + 100000 * v) * nad + 100000 * nad ≤ (nad + 100000 * w) * nad := by
    rw [← Nat.add_mul]; exact Nat.mul_le_mul_right _ (by omega)
  refine le_trans ?_ h3
  have h4 : (r + 10 ^ 4) * (r + 10 ^ 4) = r * r + 20000 * r + 100000000 := by ring
  rw [h4]
  have h5 : 20000 * r + 100000000 ≤ 100000 * nad := by unfold nad at *; omega
  omega

theorem highOf_zero : highOf 0 = nad := by unfold highOf; simp [Nat.sqrt_eq]

theorem highOf_le {w : ℕ} (hw : w ≤ 65535) : highOf w ≤ 3 * nad := by
  unfold highOf
  refine Nat.sqrt_le_sqrt (?_ : _ ≤ 3 * nad * (3 * nad)) |>.trans (Nat.sqrt_eq _).le
  unfold nad; omega

theorem shapeOf_spaced {core fade : ℕ} (h : core + fade ≤ 65535) : Spaced (shapeOf core fade) := by
  unfold shapeOf
  split
  · trivial
  rename_i h0
  have h1 := highOf_gap (v := 0) (w := core) (by omega) (by omega)
  rw [highOf_zero] at h1
  split
  · exact ⟨h1, highOf_le (by omega)⟩
  · exact ⟨h1, highOf_gap (by omega) h, highOf_le h⟩

theorem shapeOf_above {core fade : ℕ} (h : core + fade ≤ 65535) :
    (∀ x ∈ shapeOf core fade, nad < x) ∧ (shapeOf core fade).length ≤ 2 := by
  have hs := shapeOf_spaced h
  unfold shapeOf at *
  split
  · simp
  rename_i h0
  rw [ite_eq_right h0] at hs
  split
  · rename_i h1
    rw [ite_eq_left h1] at hs
    obtain ⟨a1, -⟩ := hs
    refine ⟨fun x hx => ?_, by simp⟩
    rw [List.mem_singleton.1 hx]
    exact lt_of_lt_of_le (Nat.lt_add_of_pos_right (by norm_num)) a1
  · rename_i h1
    rw [ite_eq_right h1] at hs
    obtain ⟨a1, a2, -⟩ := hs
    have a3 : nad < highOf core := lt_of_lt_of_le (Nat.lt_add_of_pos_right (by norm_num)) a1
    refine ⟨fun x hx => ?_, by simp⟩
    rcases List.mem_cons.1 hx with rfl | hx
    · exact a3
    · rw [List.mem_singleton.1 hx]; exact a3.trans_le ((Nat.le_add_right _ _).trans a2)

/-- **Every admitted shape is separated.** -/
theorem configure_separated {tail concentrated core fade reference center lambdaBps cap : ℕ}
    (hw : core + fade ≤ 65535) {S : Stored}
    (h : configure tail concentrated (shapeOf core fade) reference center lambdaBps cap = some S) :
    S.Separated := by
  unfold configure at h
  peel h with lambda hlam
  peel h with rr hrr
  peel h with logReference hlr
  peel h with cc hcc
  peel h with logCap hlc
  peel h with share hshare
  peel h with weight hweight
  peel h with layers hlayers
  peel h with reach hreach
  peel h with low hlow
  peel h with high hhigh
  peel h with bands hbands
  cases h
  obtain ⟨h1, h2, h3⟩ := spaced_separated (shapeOf_spaced hw) hlayers
  exact ⟨h1, h2, h3⟩

/-- `reconfigure` for a market's own curve parameters. -/
def configureFor (p : Native.Parameters) (reference center lambdaBps cap : ℕ) : Option Stored :=
  configure (nad - p.share) p.share (shapeOf p.core p.fade) reference center lambdaBps cap

/-- **End to end, from the market's parameters.** Set up the guided curve of any valid market
and run any swaps, each with any candidates: if every check passes, no side of the pool
shrinks unless the other grew. -/
theorem market_no_free_output {p : Native.Parameters} (hp : p.Valid) {reference center lambdaBps cap : ℕ}
    (h1 : 0 < lambdaBps) (h2 : lambdaBps < 10000) (h3 : nad < cap) (hc : 0 < center) {S : Stored}
    (h : configureFor p reference center lambdaBps cap = some S) {z w : Reserves} (hz1 : 0 < z.1) (hz2 : 0 < z.2)
    {swaps : List Swap} (hrun : S.settle center z swaps = some w) :
    (w.1 ≤ z.1 → z.2 ≤ w.2) ∧ (w.2 ≤ z.2 → z.1 ≤ w.1) := by
  have hw : p.core + p.fade ≤ 65535 := by
    unfold Native.Parameters.Valid at hp
    split at hp
    · omega
    · obtain ⟨-, -, h4, -⟩ := hp
      norm_num at h4; omega
  exact no_free_output (shapeOf_above hw).1 (shapeOf_above hw).2 h1 h2 h3 hc h (configure_separated hw h) hz1 hz2 hrun

end Stored

end Oracle

end Dusk
