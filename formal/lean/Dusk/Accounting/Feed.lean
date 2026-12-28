import Dusk.Accounting.Liquidation
import Mathlib.Basic.Real.Basic
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Positivity

/-!
# Oracle reports

`OraclePolicy::read` turns one report, or two reports in the same currency, into a price in units of
`1e-18` and a confidence (`oracle.rs`).

* `ratioPrice_eq`: `ratio_price` rounds once, although it divides twice for a negative exponent.
* `observe_order`: the low estimate, the price and the high estimate are in order.
* `observe_covers`: whatever the true prices are inside the reports' own confidence bands, their ratio is
  within the returned confidence of the returned price, and so within the policy's limit.
-/

namespace Dusk

namespace Feed

/-! ## One ratio -/

/-- A division rounded as asked. -/
def divide (up : Bool) (n d : ℕ) : ℕ := if up then cdiv n d else n / d

/-- `ratio_price`: `base / quote · 10^e` at the price scale `P`. -/
def ratioPrice (P base quote : ℕ) (e : ℤ) (up : Bool) : ℕ :=
  if 0 ≤ e then divide up (base * P * 10 ^ e.toNat) quote
  else divide up (divide up (base * P) quote) (10 ^ (-e).toNat)

/-- One rounding of the exact quotient, whatever the exponent. -/
theorem ratioPrice_eq {P base quote : ℕ} (hq : 0 < quote) (e : ℤ) (up : Bool) :
    ratioPrice P base quote e up = divide up (base * P * 10 ^ e.toNat) (quote * 10 ^ (-e).toNat) := by
  have hp : 0 < 10 ^ (-e).toNat := by positivity
  unfold ratioPrice
  split
  · rename_i h
    rw [Int.toNat_of_nonpos (by omega : -e ≤ 0), pow_zero, mul_one]
  · rename_i h
    rw [Int.toNat_of_nonpos (by omega : e ≤ 0), pow_zero, mul_one]
    cases up
    · exact Nat.div_div_eq_div_mul _ _ _
    · exact Liquidation.cdiv_cdiv hq hp

/-- The exact ratio at the price scale. -/
noncomputable def value (P : ℕ) (base quote : ℝ) (e : ℤ) : ℝ := base / quote * 10 ^ e * P

theorem value_eq {P base quote : ℕ} (e : ℤ) :
    value P base quote e = ((base * P * 10 ^ e.toNat : ℕ) : ℝ) / (quote * 10 ^ (-e).toNat : ℕ) := by
  have h : (10 : ℝ) ^ e = 10 ^ e.toNat / 10 ^ (-e).toNat := by
    rcases le_total 0 e with h | h
    · rw [Int.toNat_of_nonpos (by omega : -e ≤ 0), pow_zero, div_one, ← zpow_natCast, Int.toNat_of_nonneg h]
    · rw [Int.toNat_of_nonpos h, pow_zero, one_div, ← zpow_natCast, Int.toNat_of_nonneg (by omega : 0 ≤ -e),
        zpow_neg, inv_inv]
  unfold value
  rw [h]
  push_cast
  ring

/-- Rounded down, the ratio is the integer part. -/
theorem ratioPrice_down {P base quote : ℕ} (hq : 0 < quote) (e : ℤ) :
    (ratioPrice P base quote e false : ℝ) ≤ value P base quote e ∧
      value P base quote e < ratioPrice P base quote e false + 1 := by
  have hd : 0 < quote * 10 ^ (-e).toNat := by positivity
  rw [ratioPrice_eq hq, value_eq]
  unfold divide
  generalize base * P * 10 ^ e.toNat = n
  generalize quote * 10 ^ (-e).toNat = d at *
  refine ⟨Nat.cast_div_le, ?_⟩
  rw [div_lt_iff₀ (by exact_mod_cast hd)]
  have := Nat.lt_div_mul_add (a := n) hd
  have h : (n : ℝ) < (n / d : ℕ) * d + d := by exact_mod_cast this
  simp only [Bool.false_eq_true, ite_false]
  linarith

/-- Rounded up, it is the next integer. -/
theorem ratioPrice_up {P base quote : ℕ} (hq : 0 < quote) (e : ℤ) :
    value P base quote e ≤ ratioPrice P base quote e true := by
  have hd : 0 < quote * 10 ^ (-e).toNat := by positivity
  rw [ratioPrice_eq hq, value_eq]
  unfold divide
  generalize base * P * 10 ^ e.toNat = n
  generalize quote * 10 ^ (-e).toNat = d at *
  rw [div_le_iff₀ (by exact_mod_cast hd)]
  simp only [ite_true]
  exact_mod_cast (cdiv_le_iff hd).1 le_rfl

theorem value_mono {P : ℕ} {x x' y y' : ℝ} (e : ℤ) (hx0 : 0 ≤ x) (hy' : 0 < y') (hx : x ≤ x') (hy : y' ≤ y) :
    value P x y e ≤ value P x' y' e := by
  unfold value
  have h1 : x / y ≤ x' / y' := div_le_div₀ (hx0.trans hx) hx hy' hy
  have h2 : (0 : ℝ) ≤ 10 ^ e := by positivity
  exact mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_right h1 h2) (Nat.cast_nonneg _)

/-! ## An observation -/

/-- A report: its price and its confidence, both in the report's own units. -/
structure Report where
  price : ℕ
  confidence : ℕ

/-- The report that stands in for the second feed when the first is a direct price. -/
def Report.unit : Report := ⟨1, 0⟩

/-- `read_source` accepts a report only if its band stays above zero. -/
def Report.Valid (r : Report) : Prop := r.confidence < r.price

/-- The true price is inside the report's band. -/
def Report.Covers (r : Report) (x : ℝ) : Prop := |x - r.price| ≤ r.confidence

variable (P : ℕ) (b q : Report) (e : ℤ)

/-- The estimates that `read` computes: the lowest and the highest ratio of the two bands. -/
def low : ℕ := ratioPrice P (b.price - b.confidence) (q.price + q.confidence) e false
def high : ℕ := ratioPrice P (b.price + b.confidence) (q.price - q.confidence) e true
def price : ℕ := ratioPrice P b.price q.price e false
def confidence : ℕ := max (price P b q e - low P b q e) (high P b q e - price P b q e)

/-- `read`: the price and its confidence, if the policy's limit of `bps` basis points allows it. -/
def observe (bps : ℕ) : Option (ℕ × ℕ) :=
  let p := price P b q e
  let k := confidence P b q e
  if 0 < p ∧ k < p ∧ k ≤ p * bps / 10000 then some (p, k) else none

variable {P b q e}

/-- Every ratio of prices inside the bands lies between the two estimates. -/
theorem estimates_cover (hb : b.Valid) (hq : q.Valid) {x y : ℝ} (hx : b.Covers x) (hy : q.Covers y) :
    (low P b q e : ℝ) ≤ value P x y e ∧ value P x y e ≤ high P b q e := by
  unfold Report.Valid at hb hq
  obtain ⟨x1, x2⟩ := abs_le.1 hx
  obtain ⟨y1, y2⟩ := abs_le.1 hy
  have e1 : ((b.price - b.confidence : ℕ) : ℝ) = b.price - b.confidence := Nat.cast_sub hb.le
  have e2 : ((q.price - q.confidence : ℕ) : ℝ) = q.price - q.confidence := Nat.cast_sub hq.le
  have hb' : (b.confidence : ℝ) < b.price := by exact_mod_cast hb
  have hq' : (q.confidence : ℝ) < q.price := by exact_mod_cast hq
  constructor
  · refine (ratioPrice_down (by omega) e).1.trans (value_mono e (Nat.cast_nonneg _) (by linarith) ?_ ?_)
    · rw [e1]; linarith
    · push_cast; linarith
  · refine (value_mono e (by linarith) ?_ ?_ ?_).trans (ratioPrice_up (by omega) e)
    · rw [e2]; linarith
    · push_cast; linarith
    · rw [e2]; linarith

/-- The price lies between them, so both differences are exact. -/
theorem observe_order (hb : b.Valid) (hq : q.Valid) :
    low P b q e ≤ price P b q e ∧ price P b q e ≤ high P b q e := by
  have hq0 : 0 < q.price := lt_of_le_of_lt (Nat.zero_le _) hq
  obtain ⟨h1, h2⟩ := estimates_cover (P := P) (e := e) hb hq (x := b.price) (y := q.price)
    (by unfold Report.Covers; simp) (by unfold Report.Covers; simp)
  obtain ⟨h3, h4⟩ := ratioPrice_down (P := P) (base := b.price) hq0 e
  constructor
  · have : (low P b q e : ℝ) < price P b q e + 1 := h1.trans_lt h4
    have : low P b q e < price P b q e + 1 := by exact_mod_cast this
    omega
  · exact_mod_cast h3.trans h2

/-- **What an accepted observation promises.** If the true prices are inside the reports' bands, their
ratio is within the stored confidence of the stored price, and that is at most `bps` of the price. -/
theorem observe_covers (hb : b.Valid) (hq : q.Valid) {bps p k : ℕ} (h : observe P b q e bps = some (p, k))
    {x y : ℝ} (hx : b.Covers x) (hy : q.Covers y) :
    |value P x y e - p| ≤ k ∧ k * 10000 ≤ p * bps := by
  unfold observe at h
  dsimp only at h
  split at h
  swap
  · cases h
  rename_i h1
  simp only [Option.some.injEq, Prod.mk.injEq] at h
  obtain ⟨rfl, rfl⟩ := h
  obtain ⟨o1, o2⟩ := observe_order (P := P) (e := e) hb hq
  obtain ⟨c1, c2⟩ := estimates_cover (P := P) (e := e) hb hq hx hy
  have k1 : price P b q e ≤ low P b q e + confidence P b q e := by
    have := le_max_left (price P b q e - low P b q e) (high P b q e - price P b q e)
    unfold confidence; omega
  have k2 : high P b q e ≤ price P b q e + confidence P b q e := by
    have := le_max_right (price P b q e - low P b q e) (high P b q e - price P b q e)
    unfold confidence; omega
  have k1 : (price P b q e : ℝ) ≤ low P b q e + confidence P b q e := by exact_mod_cast k1
  have k2 : (high P b q e : ℝ) ≤ price P b q e + confidence P b q e := by exact_mod_cast k2
  refine ⟨abs_le.2 ⟨by linarith, by linarith⟩, ?_⟩
  exact (Nat.mul_le_mul_right _ h1.2.2).trans (Nat.div_mul_le_self _ _)

end Feed

end Dusk
