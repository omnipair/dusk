import Dusk.Arithmetic.Price
import Dusk.Accounting.Controller
import Dusk.Accounting.Debt
import Dusk.Accounting.Fees
import Dusk.Accounting.Growth
import Dusk.Accounting.Interest
import Dusk.Accounting.Liquidation
import Dusk.Accounting.Margin
import Dusk.Curve.Geometry
import Dusk.Curve.Quote
import Mathlib.Analysis.SpecialFunctions.Sqrt

/-!
# Units and scales

Every stored integer stands for a real quantity: an amount of one token, a price, a rate per
year, a ratio. It is scaled by a power of ten (`NAD`, `PRICE_SCALE`, basis points, token
decimals) or of two (Q64). `Qty d` is an integer with that information in its type. Products
add dimensions, quotients subtract them, and sums and comparisons need equal ones, so a
formula that mixes tokens, scales or time units does not type-check.

Each formula below is written with units, and its result type states what it computes. The
`example` after it shows that forgetting the units leaves the model of the program's
function, or its expression where it has no model of its own. The `value_*` theorems give the
types their meaning: read in real units, a formula computes what its type says, up to one
unit of its result.
-/

namespace Dusk

namespace Units

/-- Exponents of a quantity. Token exponents count half powers, since the curve works with
square roots of prices and reserves. -/
@[ext] structure Dim where
  base : ℤ := 0
  quote : ℤ := 0
  share : ℤ := 0
  ms : ℤ := 0
  year : ℤ := 0
  ten : ℤ := 0
  two : ℤ := 0
deriving DecidableEq

namespace Dim

instance : Add Dim := ⟨fun a b => ⟨a.base + b.base, a.quote + b.quote, a.share + b.share, a.ms + b.ms,
  a.year + b.year, a.ten + b.ten, a.two + b.two⟩⟩
instance : Sub Dim := ⟨fun a b => ⟨a.base - b.base, a.quote - b.quote, a.share - b.share, a.ms - b.ms,
  a.year - b.year, a.ten - b.ten, a.two - b.two⟩⟩

theorem add_def (a b : Dim) : a + b = ⟨a.base + b.base, a.quote + b.quote, a.share + b.share, a.ms + b.ms,
  a.year + b.year, a.ten + b.ten, a.two + b.two⟩ := rfl
theorem sub_def (a b : Dim) : a - b = ⟨a.base - b.base, a.quote - b.quote, a.share - b.share, a.ms - b.ms,
  a.year - b.year, a.ten - b.ten, a.two - b.two⟩ := rfl

/-- `n` base or quote tokens' worth of units at decimal scale `s`. -/
abbrev baseAt (s : ℤ) : Dim := { base := 2, ten := s }
abbrev quoteAt (s : ℤ) : Dim := { quote := 2, ten := s }
/-- Quote per base at `PRICE_SCALE`, its inverse and its square root. -/
abbrev price : Dim := { base := -2, quote := 2, ten := 18 }
abbrev priceInv : Dim := { base := 2, quote := -2, ten := 18 }
abbrev sqrtPrice : Dim := { base := -1, quote := 1, ten := 18 }
/-- Curve liquidity, `√(base · quote)`. -/
abbrev liquidity (s : ℤ) : Dim := { base := 1, quote := 1, ten := s }
/-- A pure number at a decimal scale: `NAD` is 9, basis points 4. -/
abbrev ratio (k : ℤ) : Dim := { ten := k }
abbrev q64 : Dim := { two := 64 }
abbrev shares : Dim := { share := 1 }
/-- A yearly rate at a decimal scale. -/
abbrev rate (k : ℤ) : Dim := { year := -1, ten := k }
abbrev time : Dim := { ms := 1 }
/-- A yearly rate integrated over milliseconds. -/
abbrev rateTime (k : ℤ) : Dim := { ms := 1, year := -1, ten := k }

end Dim

open Dim

/-- An integer with a unit. -/
@[ext] structure Qty (d : Dim) where
  n : ℕ

namespace Qty

variable {a b : Dim}

instance : Add (Qty a) := ⟨fun x y => ⟨x.n + y.n⟩⟩
instance : Sub (Qty a) := ⟨fun x y => ⟨x.n - y.n⟩⟩
instance : Min (Qty a) := ⟨fun x y => ⟨min x.n y.n⟩⟩
instance : Max (Qty a) := ⟨fun x y => ⟨max x.n y.n⟩⟩

/-- Product, floored quotient and rounded-up quotient. -/
def mul (x : Qty a) (y : Qty b) : Qty (a + b) := ⟨x.n * y.n⟩
def div (x : Qty a) (y : Qty b) : Qty (a - b) := ⟨x.n / y.n⟩
def up (x : Qty a) (y : Qty b) : Qty (a - b) := ⟨cdiv x.n y.n⟩

/-- Restates a unit in an equal form. -/
def as (x : Qty a) (_ : a = b) : Qty b := ⟨x.n⟩

/-- Floor square root, which halves every exponent. -/
def root (x : Qty a) (_ : a = b + b) : Qty b := ⟨Nat.sqrt x.n⟩

/-- A plain counting factor. -/
def times (k : ℕ) (x : Qty a) : Qty a := ⟨k * x.n⟩

end Qty

infixl:70 " ⊗ " => Qty.mul
infixl:70 " ⊘ " => Qty.div
infixl:70 " ⊘⁺ " => Qty.up

/-- Closes an equation between dimensions with literal or symbolic exponents. -/
macro "units" : tactic =>
  `(tactic| (apply Dim.ext <;> simp only [Dim.add_def, Dim.sub_def] <;> omega))

/-! ## What the types mean -/

/-- The real number a dimension's scale multiplies by. -/
noncomputable def scaleOf (d : Dim) : ℝ := 10 ^ d.ten * 2 ^ d.two

/-- The real quantity an integer stands for, in whole tokens, years, and so on. -/
noncomputable def Qty.value {d : Dim} (x : Qty d) : ℝ := x.n / scaleOf d

section Value

variable {a b : Dim}

theorem scaleOf_pos (d : Dim) : 0 < scaleOf d := by unfold scaleOf; positivity

theorem scaleOf_add : scaleOf (a + b) = scaleOf a * scaleOf b := by
  unfold scaleOf
  rw [add_def]
  dsimp only
  rw [zpow_add₀ (by norm_num), zpow_add₀ (by norm_num)]; ring

theorem scaleOf_sub : scaleOf (a - b) = scaleOf a / scaleOf b := by
  unfold scaleOf
  rw [sub_def]
  dsimp only
  rw [zpow_sub₀ (by norm_num), zpow_sub₀ (by norm_num)]; field_simp

theorem value_mul (x : Qty a) (y : Qty b) : (x ⊗ y).value = x.value * y.value := by
  change ((x.n * y.n : ℕ) : ℝ) / _ = _
  rw [scaleOf_add]; push_cast; unfold Qty.value
  have := (scaleOf_pos a).ne'; have := (scaleOf_pos b).ne'
  field_simp

theorem value_add (x y : Qty a) : (x + y).value = x.value + y.value := by
  change ((x.n + y.n : ℕ) : ℝ) / _ = _
  push_cast; unfold Qty.value; ring

theorem value_as (x : Qty a) (h : a = b) : (x.as h).value = x.value := by subst h; rfl

/-- A floored quotient is the real quotient, low by less than one unit of its own scale. -/
theorem value_div (x : Qty a) (y : Qty b) (hy : 0 < y.n) :
    (x ⊘ y).value ≤ x.value / y.value ∧ x.value / y.value < (x ⊘ y).value + 1 / scaleOf (a - b) := by
  change ((x.n / y.n : ℕ) : ℝ) / _ ≤ _ ∧ _ < ((x.n / y.n : ℕ) : ℝ) / _ + _
  have ha := scaleOf_pos a
  have hb := scaleOf_pos b
  have hy' : (0 : ℝ) < y.n := by exact_mod_cast hy
  have e : x.value / y.value = (x.n / y.n : ℝ) / scaleOf (a - b) := by
    rw [scaleOf_sub]; unfold Qty.value; field_simp
  have hs := scaleOf_pos (a - b)
  rw [e, ← add_div]
  constructor
  · gcongr; exact Nat.cast_div_le
  · gcongr
    rw [div_lt_iff₀ hy']
    have := Nat.lt_div_mul_add (a := x.n) hy
    have h2 : (x.n : ℝ) < ((x.n / y.n * y.n + y.n : ℕ) : ℝ) := by exact_mod_cast this
    push_cast at h2 ⊢; linarith

/-- A rounded-up quotient is high by less than one unit. -/
theorem value_up (x : Qty a) (y : Qty b) (hy : 0 < y.n) :
    x.value / y.value ≤ (x ⊘⁺ y).value ∧ (x ⊘⁺ y).value < x.value / y.value + 1 / scaleOf (a - b) := by
  change _ ≤ ((cdiv x.n y.n : ℕ) : ℝ) / _ ∧ ((cdiv x.n y.n : ℕ) : ℝ) / _ < _
  have ha := scaleOf_pos a
  have hb := scaleOf_pos b
  have hy' : (0 : ℝ) < y.n := by exact_mod_cast hy
  have e : x.value / y.value = (x.n / y.n : ℝ) / scaleOf (a - b) := by
    rw [scaleOf_sub]; unfold Qty.value; field_simp
  have hs := scaleOf_pos (a - b)
  rw [e, ← add_div]
  constructor
  · gcongr
    rw [div_le_iff₀ hy']
    exact_mod_cast (cdiv_le_iff hy).1 le_rfl
  · gcongr
    rw [← sub_lt_iff_lt_add, lt_div_iff₀ hy']
    rcases Nat.eq_zero_or_pos (cdiv x.n y.n) with h0 | hp
    · rw [h0]; push_cast
      have : (0 : ℝ) ≤ x.n := Nat.cast_nonneg _
      linarith
    · have h1 : ¬ cdiv x.n y.n ≤ cdiv x.n y.n - 1 := by omega
      rw [cdiv_le_iff hy, not_le] at h1
      have h2 : (((cdiv x.n y.n - 1) * y.n : ℕ) : ℝ) < x.n := by exact_mod_cast h1
      push_cast [Nat.cast_sub hp] at h2
      linarith

end Value

/-! ## Constants -/

def nad : Qty (ratio 9) := ⟨10 ^ 9⟩
def bps : Qty (ratio 4) := ⟨10000⟩
def priceScale : Qty (ratio 18) := ⟨Price.priceScale⟩
def q64One : Qty q64 := ⟨2 ^ 64⟩
/-- `10^g`, the factor between two decimal scales. -/
def decimals (g : ℕ) : Qty (ratio g) := ⟨10 ^ g⟩
/-- `MS_PER_YEAR`. -/
def msPerYear : Qty { ms := 1, year := -1 } := ⟨365 * 86400000⟩
/-- `RATE_TO_NAD` and `LN_TWO`. -/
def rateToNad : Qty (ratio 9) := ⟨10 ^ 9⟩
def lnTwo : Qty (ratio 18) := ⟨Rate.ln2⟩

/-- Each scale constant stands for the number one. -/
theorem constants_value : nad.value = 1 ∧ bps.value = 1 ∧ priceScale.value = 1 ∧ q64One.value = 1 ∧
    ∀ g, (decimals g).value = 1 := by
  refine ⟨?_, ?_, ?_, ?_, fun g => ?_⟩
  all_goals
    unfold Qty.value scaleOf
    simp only [nad, bps, priceScale, q64One, decimals, Price.priceScale]
    norm_num

variable {s : ℤ}

/-! ## Prices and amounts -/

/-- `Price::from_reserves`. -/
def fromReserves (quote : Qty (quoteAt s)) (base : Qty (baseAt s)) : Qty price :=
  (quote ⊗ priceScale ⊘ base).as (by units)
example (quote : Qty (quoteAt s)) (base : Qty (baseAt s)) :
    (fromReserves quote base).n = Price.quotient false (quote.n * Price.priceScale) base.n := rfl

/-- `Price::value_at`. -/
def valueAt (amount : Qty (baseAt s)) (p : Qty price) : Qty (quoteAt s) :=
  (amount ⊗ p ⊘ priceScale).as (by units)
example (amount : Qty (baseAt s)) (p : Qty price) :
    (valueAt amount p).n = amount.n * p.n / Price.priceScale := rfl

/-- `Price::amount_for`. -/
def amountFor (value : Qty (quoteAt s)) (p : Qty price) : Qty (baseAt s) :=
  (value ⊗ priceScale ⊘ p).as (by units)
example (value : Qty (quoteAt s)) (p : Qty price) :
    (amountFor value p).n = Price.quotient false (value.n * Price.priceScale) p.n := rfl

/-- `Price::invert`. -/
def invert (p : Qty price) : Qty priceInv := (priceScale ⊗ priceScale ⊘ p).as (by units)
example (p : Qty price) :
    (invert p).n = Price.quotient false (Price.priceScale * Price.priceScale) p.n := rfl

/-- `Price::sqrt`: the coordinate keeps the scale `10^18`, not `10^9`. -/
def sqrtOf (p : Qty price) : Qty sqrtPrice := (p ⊗ priceScale).root (by units)
example (p : Qty price) : (sqrtOf p).n = Nat.sqrt (p.n * Price.priceScale) := rfl

/-- `normalize_amount` and `denormalize_amount_floor`, between `d` token decimals and the
market scale `d + g`. -/
def normalize {d : ℤ} (g : ℕ) (raw : Qty (baseAt d)) : Qty (baseAt (d + g)) :=
  (raw ⊗ decimals g).as (by units)
def denormalize {d : ℤ} (g : ℕ) (amount : Qty (baseAt (d + g))) : Qty (baseAt d) :=
  (amount ⊘ decimals g).as (by units)
example {d : ℤ} (g : ℕ) (raw : Qty (baseAt d)) : (denormalize g (normalize g raw)).n = raw.n * 10 ^ g / 10 ^ g := rfl

/-! ## Curve -/

section Curve

variable (x : Qty (baseAt s)) (y : Qty (quoteAt s)) (L : Qty (liquidity s))
variable (rho : Qty (ratio 9)) (lower upper : Qty sqrtPrice)

/-- Reserves claimed by liquidity at a square-root price. -/
def baseClaim (z : Qty sqrtPrice) : Qty (baseAt s) := (L ⊗ priceScale ⊘ z).as (by units)
def quoteClaim (z : Qty sqrtPrice) : Qty (quoteAt s) := (L ⊗ z ⊘ priceScale).as (by units)
example (k : IntLayer) (z : Qty sqrtPrice) (h : k.L = L.n) :
    (baseClaim L z).n = k.baseAt z.n ∧ (quoteClaim L z).n = k.quoteAt z.n := by
  unfold IntLayer.baseAt IntLayer.quoteAt; rw [h]; exact ⟨rfl, rfl⟩

/-- Curve depth, `isqrt(x · y)`. -/
def depth : Qty (liquidity s) := (x ⊗ y).root (by units)

/-- `cpmm_out`: selling base into a constant product. -/
def cpmmOut (dx : Qty (baseAt s)) : Qty (quoteAt s) := (dx ⊗ y ⊘ (x + dx)).as (by units)
example (dx : Qty (baseAt s)) {out : ℕ} (hy : y.n < 2 ^ 128) (h : Dusk.cpmmOut x.n y.n dx.n = .ok out) :
    (cpmmOut x y dx).n = out := (cpmmOut_eq_ok hy h).2.symm

/-- The unit shared by the three terms of a region's equation `q t² ± b t = c`. -/
abbrev term (s : ℤ) : Dim := { base := 1, quote := 3, ten := 2 * s + 45 }

/-- The `Inner` equation. Its square coefficient, its linear coefficient and its constant,
each multiplied by the liquidity it goes with, have one unit. -/
def innerSquare : Qty (term s) :=
  ((upper ⊗ (nad ⊗ nad) - (rho ⊗ rho ⊗ lower).as (by units)) ⊗ decimals 9 ⊗ L ⊗ L).as (by units)
def innerLinear : Qty (term s) :=
  (rho ⊗ ((x ⊗ lower ⊗ upper).as (by units) + (y ⊗ (priceScale ⊗ priceScale)).as (by units) :
    Qty (quoteAt (s + 36))) ⊗ L).as (by units)
def innerConstant : Qty (term s) := (x ⊗ y ⊗ upper ⊗ (nad ⊗ priceScale)).as (by units)

/-- The `LowerTail` equation. -/
abbrev lowerTerm (s : ℤ) : Dim := { base := 0, quote := 4, ten := 2 * s + 54 }
def lowerSquare : Qty (lowerTerm s) := ((nad - rho) ⊗ (nad - rho) ⊗ lower ⊗ upper ⊗ L ⊗ L).as (by units)
def lowerLinear : Qty (lowerTerm s) := (rho ⊗ (upper - lower) ⊗ y ⊗ (nad ⊗ priceScale) ⊗ L).as (by units)
def lowerConstant : Qty (lowerTerm s) := (x ⊗ y ⊗ (nad ⊗ nad) ⊗ lower ⊗ upper).as (by units)

/-- The `UpperTail` equation. -/
abbrev upperTerm (s : ℤ) : Dim := { base := 2, quote := 2, ten := 2 * s + 27 }
def upperSquare : Qty (upperTerm s) := ((nad - rho) ⊗ (nad - rho) ⊗ decimals 9 ⊗ L ⊗ L).as (by units)
def upperLinear : Qty (upperTerm s) := (x ⊗ rho ⊗ (upper - lower) ⊗ L).as (by units)
def upperConstant : Qty (upperTerm s) := (x ⊗ y ⊗ (nad ⊗ priceScale)).as (by units)

/-- The typed terms are the coefficients the solver receives. -/
example (e : Quadratic) (h : innerCoefficients x.n y.n rho.n lower.n upper.n = some e) :
    e.c = (innerConstant x y upper).n ∧ e.linear * L.n = (innerLinear x y L rho lower upper).n ∧
      e.q * (L.n * L.n) = (innerSquare L rho lower upper).n := by
  simp only [innerCoefficients, mulO, addO, subO, Option.bind_eq_bind, Option.pure_def,
    Option.bind_eq_some_iff, Option.ite_none_right_eq_some, Option.some.injEq] at h
  obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩,
    _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, h⟩ := h
  subst h
  refine ⟨?_, ?_, ?_⟩
  · change _ = x.n * y.n * upper.n * (10 ^ 9 * (10 ^ 9 * 10 ^ 9))
    simp only [shareScale, sqrtScale, show (10 : ℕ) ^ 18 = 10 ^ 9 * 10 ^ 9 from by norm_num]
  · change _ = rho.n * (x.n * lower.n * upper.n + y.n * (10 ^ 9 * 10 ^ 9 * (10 ^ 9 * 10 ^ 9))) * L.n
    simp only [sqrtScale, show (10 : ℕ) ^ 18 = 10 ^ 9 * 10 ^ 9 from by norm_num]
  · change _ = (upper.n * (10 ^ 9 * 10 ^ 9) - rho.n * rho.n * lower.n) * 10 ^ 9 * L.n * L.n
    simp only [shareScale, sqrtScale]
    ring_nf
example (e : Quadratic) (h : lowerTailCoefficients x.n y.n rho.n lower.n upper.n = some e) :
    e.c = (lowerConstant x y lower upper).n ∧ e.linear * L.n = (lowerLinear y L rho lower upper).n ∧
      e.q * (L.n * L.n) = (lowerSquare L rho lower upper).n := by
  simp only [lowerTailCoefficients, mulO, subO, Option.bind_eq_bind, Option.pure_def,
    Option.bind_eq_some_iff, Option.ite_none_right_eq_some, Option.some.injEq] at h
  obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩,
    _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, h⟩ := h
  subst h
  refine ⟨rfl, ?_, ?_⟩
  · change _ = rho.n * (upper.n - lower.n) * y.n * (10 ^ 9 * (10 ^ 9 * 10 ^ 9)) * L.n
    simp only [shareScale, sqrtScale, show (10 : ℕ) ^ 18 = 10 ^ 9 * 10 ^ 9 from by norm_num]
  · change _ = (10 ^ 9 - rho.n) * (10 ^ 9 - rho.n) * lower.n * upper.n * L.n * L.n
    simp only [shareScale]; ring
example (e : Quadratic) (h : upperTailCoefficients x.n y.n rho.n lower.n upper.n = some e) :
    e.c = (upperConstant x y).n ∧ e.linear * L.n = (upperLinear x L rho lower upper).n ∧
      e.q * (L.n * L.n) = (upperSquare L rho).n := by
  simp only [upperTailCoefficients, mulO, subO, Option.bind_eq_bind, Option.pure_def,
    Option.bind_eq_some_iff, Option.ite_none_right_eq_some, Option.some.injEq] at h
  obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩,
    _, ⟨-, rfl⟩, h⟩ := h
  subst h
  refine ⟨?_, rfl, ?_⟩
  · change _ = x.n * y.n * (10 ^ 9 * (10 ^ 9 * 10 ^ 9))
    simp only [shareScale, sqrtScale, show (10 : ℕ) ^ 18 = 10 ^ 9 * 10 ^ 9 from by norm_num]
  · change _ = (10 ^ 9 - rho.n) * (10 ^ 9 - rho.n) * 10 ^ 9 * L.n * L.n
    simp only [shareScale, sqrtScale, show (10 : ℕ) ^ 18 / 10 ^ 9 = 10 ^ 9 from by norm_num]; ring

end Curve

/-! ## Debt, interest and rates -/

/-- Debt shares are token units at index one. `Debt::shares_to_debt` and its inverse. -/
def debtOf (held : Qty (baseAt s)) (index : Qty (ratio 9)) : Qty (baseAt s) :=
  (held ⊗ index ⊘ nad).as (by units)
def sharesOf (amount : Qty (baseAt s)) (index : Qty (ratio 9)) : Qty (baseAt s) :=
  (amount ⊗ nad ⊘⁺ index).as (by units)
example (held : Qty (baseAt s)) (index : Qty (ratio 9)) :
    (debtOf held index).n = Debt.ofShares (10 ^ 9) held.n index.n := rfl
example (amount : Qty (baseAt s)) (index : Qty (ratio 9)) (h : 0 < index.n) :
    (sharesOf amount index).n = Debt.toShares (10 ^ 9) amount.n index.n := by
  change cdiv (amount.n * 10 ^ 9) index.n = (amount.n * 10 ^ 9 + (index.n - 1)) / index.n
  refine eq_of_forall_ge_iff fun q => ?_
  rw [cdiv_le_iff h, ← Nat.lt_succ_iff (n := q), Nat.div_lt_iff_lt_mul h, Nat.succ_mul]
  omega

/-- A held rate over elapsed time, and the area under a moving one. -/
def heldRate (r : Qty (rate 18)) (t : Qty time) : Qty (rateTime 9) := (r ⊗ t ⊘ rateToNad).as (by units)
def movingRate (change : Qty (rate 18)) (halfLife : Qty time) : Qty (rateTime 9) :=
  (change ⊗ (halfLife ⊗ rateToNad) ⊘ lnTwo).as (by units)
example (r : Qty (rate 18)) (t : Qty time) : (heldRate r t).n = Rate.flat r.n t.n := rfl
example (change : Qty (rate 18)) (halfLife : Qty time) :
    (movingRate change halfLife).n = Rate.area change.n halfLife.n := rfl

/-- Growth of the borrow index, with the protocol markup. -/
def indexGrowth (index : Qty (ratio 9)) (integrated : Qty (rateTime 9)) (markup : Qty (ratio 4)) :
    Qty (ratio 9) :=
  (index ⊗ integrated ⊗ (bps + markup) ⊘ (nad ⊗ msPerYear ⊗ bps)).as (by units)
example (index : Qty (ratio 9)) (integrated : Qty (rateTime 9)) (markup : Qty (ratio 4)) :
    (Debt.accrue (nad.n * msPerYear.n) bps.n index.n 0 integrated.n markup.n).1 =
      index.n + (indexGrowth index integrated markup).n :=
  Debt.accrue_zero (by norm_num [nad, msPerYear]) (by norm_num [bps])

/-- The protocol's own index at Q64. -/
def protocolIndex (growth : Qty (ratio 9)) (markup : Qty (ratio 4)) : Qty q64 :=
  (growth ⊗ (markup ⊗ q64One) ⊘ ((bps + markup) ⊗ nad)).as (by units)
example (growth : Qty (ratio 9)) (markup : Qty (ratio 4)) (index : ℕ) :
    (Interest.protocolStep (2 ^ 64) ((10000 + markup.n) * 10 ^ 9) growth.n markup.n index 0).1 =
      index + (protocolIndex growth markup).n := by
  have hd : 0 < (10000 + markup.n) * 10 ^ 9 := by positivity
  change index + growth.n * (markup.n * 2 ^ 64) / _ + _ / 2 ^ 64 = index + growth.n * (markup.n * 2 ^ 64) / _
  have h := Nat.mod_lt (growth.n * (markup.n * 2 ^ 64)) hd
  have h2 : growth.n * (markup.n * 2 ^ 64) % ((10000 + markup.n) * 10 ^ 9) * 2 ^ 64 /
      ((10000 + markup.n) * 10 ^ 9) < 2 ^ 64 := by
    rw [Nat.div_lt_iff_lt_mul hd, mul_comm (2 ^ 64)]
    exact Nat.mul_lt_mul_of_pos_right h (by positivity)
  rw [add_zero, Nat.div_eq_of_lt h2, add_zero]
  rfl

/-- `utilization_bps`, `health_bps` and the coverage signal of the rate controller. -/
def utilization (borrowed idle : Qty (baseAt s)) : Qty (ratio 4) :=
  (borrowed ⊗ bps ⊘ (borrowed + idle)).as (by units)
def health (value debt : Qty (quoteAt s)) : Qty (ratio 4) := (value ⊗ bps ⊘ debt).as (by units)
example (value debt : Qty (quoteAt s)) : (health value debt).n = value.n * 10000 / debt.n := rfl
example (borrowed idle : Qty (baseAt s)) :
    (utilization borrowed idle).n = borrowed.n * 10000 / (borrowed.n + idle.n) := rfl
def coverage (junior debt : Qty (quoteAt s)) (used : Qty (ratio 4)) : Qty (ratio 9) :=
  (junior ⊗ ((bps - used) ⊗ (nad ⊘ bps)) ⊘ debt).as (by units)
example (junior debt : Qty (quoteAt s)) (used : Qty (ratio 4)) (h : 0 < debt.n)
    (hs : (coverage junior debt used).n < 2 ^ 128) :
    Rate.coverage (2 ^ 128) junior.n debt.n used.n = some (coverage junior debt used).n := by
  change junior.n * ((10000 - used.n) * (10 ^ 9 / 10000)) / debt.n < _ at hs
  change _ = some (junior.n * ((10000 - used.n) * (10 ^ 9 / 10000)) / debt.n)
  rw [show (10 : ℕ) ^ 9 / 10000 = 100000 by norm_num] at *
  unfold Rate.coverage
  rw [ite_eq_right h.ne']
  dsimp only
  rw [ite_eq_left hs]

/-! ## Fees -/

/-- The divergence potential, in raw atoms of the input token. -/
def divergence (u q : Qty (baseAt s)) (c : Qty (ratio 9)) : Qty (baseAt s) :=
  (u ⊗ u ⊗ u ⊗ c.times 4 ⊘ (q ⊗ (q + u) ⊗ nad.times 3)).as (by units)
example (u q : Qty (baseAt s)) (c : Qty (ratio 9)) : (divergence u q c).n =
    u.n * u.n * u.n * (4 * c.n) / (q.n * (q.n + u.n) * (3 * 10 ^ 9)) := rfl

/-- A relative price move and the volatility rate built from it. -/
def move (high low : Qty price) : Qty (ratio 9) := (high ⊗ nad ⊘⁺ low).as (by units) - nad
example (high low : Qty price) : (move high low).n = cdiv (high.n * 10 ^ 9) low.n - 10 ^ 9 := rfl
def volatilityRate (signal coefficient : Qty (ratio 9)) : Qty (ratio 9) :=
  (nad ⊗ (signal ⊗ coefficient) ⊘ (nad ⊗ nad + signal ⊗ coefficient)).as (by units)
example (signal coefficient : Qty (ratio 9)) :
    (volatilityRate signal coefficient).n = Fees.asymptotic (2 ^ 128) (10 ^ 9) signal.n coefficient.n :=
  (Fees.asymptotic_eq (N := 10 ^ 9) (by norm_num) (by norm_num)).1.symm

/-- A share in basis points of an amount. -/
def bpsOf (amount : Qty (baseAt s)) (b : Qty (ratio 4)) : Qty (baseAt s) := (amount ⊗ b ⊘ bps).as (by units)
example (amount : Qty (baseAt s)) (b : Qty (ratio 4)) : (bpsOf amount b).n = amount.n * b.n / 10000 := rfl

/-! ## Shares -/

/-- `distribute_growth` and what a holder is then owed. -/
def growthPerShare (amount : Qty (baseAt s)) (supply : Qty shares) :
    Qty { base := 2, share := -1, ten := s, two := 64 } := (amount ⊗ q64One ⊘ supply).as (by units)
def owed (held : Qty shares) (growth : Qty { base := 2, share := -1, ten := s, two := 64 }) :
    Qty (baseAt s) := (held ⊗ growth ⊘ q64One).as (by units)
example (amount : Qty (baseAt s)) (supply : Qty shares) :
    (growthPerShare amount supply).n = (Growth.distribute amount.n supply.n 0).1 := by
  dsimp only [Growth.distribute]; rw [Nat.add_zero]; rfl
example (held : Qty shares) (growth : Qty { base := 2, share := -1, ten := s, two := 64 }) :
    (owed held growth).n = (Growth.accrue held.n growth.n 0).1 := by
  rw [Growth.accrue_zero]; rfl

/-- Shares issued for a deposit and tokens paid for shares. -/
def issue (amount reserve : Qty (baseAt s)) (supply : Qty shares) : Qty shares :=
  (amount ⊗ supply ⊘ reserve).as (by units)
def redeem (held supply : Qty shares) (reserve : Qty (baseAt s)) : Qty (baseAt s) :=
  (held ⊗ reserve ⊘ supply).as (by units)
example (amount reserve : Qty (baseAt s)) (held supply : Qty shares) :
    (issue amount reserve supply).n = amount.n * supply.n / reserve.n ∧
      (redeem held supply reserve).n = held.n * reserve.n / supply.n := ⟨rfl, rfl⟩

/-! ## Liquidation -/

/-- `flash_collateral_debit_at_price`, from a quote obligation to raw base atoms. -/
def debit {d : ℤ} (g : ℕ) (obligation : Qty (quoteAt (d + g))) (discount : Qty (ratio 4)) (p : Qty price) :
    Qty (baseAt d) :=
  (obligation ⊗ (bps ⊗ priceScale) ⊘⁺ (p ⊗ (bps - discount)) ⊘⁺ decimals g).as (by units)
example {d : ℤ} (g : ℕ) (obligation : Qty (quoteAt (d + g))) (discount : Qty (ratio 4)) (p : Qty price) :
    (debit g obligation discount p).n =
      Liquidation.debit Price.priceScale obligation.n discount.n p.n (10 ^ g) := rfl

/-! ## Margin -/

section Margin

variable (collateral reference : Qty (baseAt s)) (first second low middle high buffer : Qty (ratio 4))

/-- `weighted_maintenance`: collateral times basis points, twice. -/
def weighted : Qty (baseAt s + ratio 4 + ratio 4) :=
  min (collateral ⊗ bps) (reference ⊗ first) ⊗ low +
    min (collateral ⊗ bps - reference ⊗ first) (reference ⊗ second - reference ⊗ first) ⊗ middle +
    (collateral ⊗ bps - reference ⊗ second) ⊗ high

/-- `maintenance_bps` and `own_initial_equity_nad`. -/
def maintenance : Qty (ratio 4) :=
  (weighted collateral reference first second low middle high ⊘⁺ (collateral ⊗ bps)).as (by units)
def ownEquity : Qty (baseAt (s + 9)) :=
  ((weighted collateral reference first second low middle high + collateral ⊗ bps ⊗ buffer) ⊗ nad ⊘⁺
    (bps ⊗ bps)).as (by units)

example : (maintenance collateral reference first second low middle high).n =
    Margin.Terms.maintenance ⟨reference.n, first.n, second.n, low.n, middle.n, high.n, buffer.n⟩ collateral.n := rfl
example : (ownEquity collateral reference first second low middle high buffer).n =
    Margin.Terms.ownEquity (10 ^ 9) ⟨reference.n, first.n, second.n, low.n, middle.n, high.n, buffer.n⟩
      collateral.n := rfl

end Margin

/-! ## Mistakes the types reject -/

/-- Dividing a priced amount by `NAD` instead of `PRICE_SCALE` leaves `10^9` too many. -/
example : baseAt 12 + price - ratio 9 ≠ quoteAt 12 := by decide
/-- The square root of a price without the extra `10^18` has scale `10^9`. -/
example : ¬ ∃ d : Dim, price = d + d ∧ d = sqrtPrice := by
  rintro ⟨d, h, rfl⟩; exact absurd h (by decide)
/-- A base amount is not a quote amount, and a yearly rate times slots is not a ratio. -/
example : baseAt 12 ≠ quoteAt 12 := by decide
example : rate 9 + time ≠ ratio 9 := by decide

end Units

end Dusk
