import Dusk.Curve.Region
import Mathlib.Data.Nat.Cast.Order.Field
import Mathlib.Tactic.Positivity

/-!
# Layers, regions and the claims the geometry floors

`ConcentratedCurveCache::geometry` stacks liquidity layers: a full-range tail, a
core band and, with a fade, a shoulder. A layer is all quote above its range,
all base below it, and a shifted constant product inside.

* `baseClaim_error`, `quoteClaim_error`: the integer claims are within one unit of
  the real ones, plus the error of the layer's floored liquidity.
* `split_error`: that liquidity error is at most one unit.

Prices here are square roots in natural units, so `lower = lower_sqrt_price / S`.
-/

namespace Dusk

/-- Where the price is relative to a layer's range. -/
inductive Side where
  | above
  | inside
  | below
  deriving DecidableEq

/-- A layer of real liquidity over a range of square-root prices. -/
structure Layer where
  L : ℚ
  lower : ℚ
  upper : ℚ

namespace Layer

/-- Base the layer holds beyond the active curve. -/
def baseClaim (k : Layer) : Side → ℚ
  | .above => 0
  | .inside => -(k.L / k.upper)
  | .below => k.L / k.lower - k.L / k.upper

/-- Quote the layer holds beyond the active curve. -/
def quoteClaim (k : Layer) : Side → ℚ
  | .above => k.L * k.upper - k.L * k.lower
  | .inside => -(k.L * k.lower)
  | .below => 0

/-- Liquidity that trades. -/
def active (k : Layer) : Side → ℚ
  | .inside => k.L
  | _ => 0

end Layer

/-- `region_states`: the five regions from the highest price down. -/
def sides : ℕ → Side × Side
  | 0 => (.above, .above)
  | 1 => (.above, .inside)
  | 2 => (.inside, .inside)
  | 3 => (.below, .inside)
  | _ => (.below, .below)

/-- Square-root price of boundary `i`. -/
def boundaryPrice (core shoulder : Layer) : ℕ → ℚ
  | 0 => shoulder.upper
  | 1 => core.upper
  | 2 => core.lower
  | _ => shoulder.lower

/-! ## Integer claims -/

theorem floor_error (a b : ℕ) (hb : 0 < b) :
    ((a / b : ℕ) : ℚ) ≤ (a : ℚ) / b ∧ (a : ℚ) / b < (a / b : ℕ) + 1 := by
  have hbq : (0 : ℚ) < b := by exact_mod_cast hb
  constructor
  · rw [le_div_iff₀ hbq]; exact_mod_cast Nat.div_mul_le_self a b
  · rw [div_lt_iff₀ hbq]
    exact_mod_cast (Nat.div_lt_iff_lt_mul hb).1 (Nat.lt_succ_self (a / b))

/-- `PreparedCurveLayer`: floored reserves at both ends of the layer's range. -/
structure IntLayer where
  L : ℕ
  lower : ℕ
  upper : ℕ

namespace IntLayer

def baseAt (k : IntLayer) (p : ℕ) : ℕ := k.L * sqrtScale / p
def quoteAt (k : IntLayer) (p : ℕ) : ℕ := k.L * p / sqrtScale

/-- The region constants of `geometry`. -/
def baseClaim (k : IntLayer) : Side → ℤ
  | .above => 0
  | .inside => -(k.baseAt k.upper : ℤ)
  | .below => k.baseAt k.lower - k.baseAt k.upper

def quoteClaim (k : IntLayer) : Side → ℤ
  | .above => k.quoteAt k.upper - k.quoteAt k.lower
  | .inside => -(k.quoteAt k.lower : ℤ)
  | .below => 0

/-- The same layer with real liquidity `L`. -/
def real (k : IntLayer) (L : ℚ) : Layer :=
  ⟨L, (k.lower : ℚ) / sqrtScale, (k.upper : ℚ) / sqrtScale⟩

variable {k : IntLayer} {L : ℚ}

theorem scale_pos : (0 : ℚ) < sqrtScale := by unfold sqrtScale; positivity

theorem baseAt_floor {p : ℕ} (hp : 0 < p) :
    (k.baseAt p : ℚ) ≤ k.L / (p / sqrtScale) ∧ (k.L : ℚ) / (p / sqrtScale) < k.baseAt p + 1 := by
  have h := floor_error (k.L * sqrtScale) p hp
  have hS := scale_pos
  have hpq : (0 : ℚ) < p := by exact_mod_cast hp
  have e : (k.L : ℚ) / (p / sqrtScale) = ((k.L * sqrtScale : ℕ) : ℚ) / p := by push_cast; field_simp
  rw [e]; exact h

theorem quoteAt_floor (p : ℕ) :
    (k.quoteAt p : ℚ) ≤ k.L * (p / sqrtScale) ∧ (k.L : ℚ) * (p / sqrtScale) < k.quoteAt p + 1 := by
  have h := floor_error (k.L * p) sqrtScale (by unfold sqrtScale; positivity)
  have e : (k.L : ℚ) * (p / sqrtScale) = ((k.L * p : ℕ) : ℚ) / sqrtScale := by push_cast; ring
  rw [e]; exact h

/-- An integer base claim is within `1 + |ΔL| / lower` of the real one. -/
theorem baseClaim_error (hl : 0 < k.lower) (hlu : k.lower < k.upper) (s : Side) :
    |(k.baseClaim s : ℚ) - (k.real L).baseClaim s| ≤ 1 + |(k.L : ℚ) - L| / (k.real L).lower := by
  have hS := scale_pos
  have hlq : (0 : ℚ) < k.lower := by exact_mod_cast hl
  have hluq : (k.lower : ℚ) < k.upper := by exact_mod_cast hlu
  have huq := hlq.trans hluq
  have hu : 0 < k.upper := hl.trans hlu
  have hreal : ∀ (M p : ℚ), M / (p / sqrtScale) = M * sqrtScale / p := by intro M p; field_simp
  have e1 := floor_error (k.L * sqrtScale) k.lower hl
  have e2 := floor_error (k.L * sqrtScale) k.upper hu
  push_cast at e1 e2
  have hd := abs_nonneg ((k.L : ℚ) - L)
  -- The liquidity error, carried to the lower and the upper price.
  have h1 : |(k.L : ℚ) - L| * sqrtScale / k.upper ≤ |(k.L : ℚ) - L| * sqrtScale / k.lower :=
    div_le_div_of_nonneg_left (by positivity) hlq hluq.le
  have h0 : 0 ≤ |(k.L : ℚ) - L| * sqrtScale / k.upper := by positivity
  have split : ∀ p : ℚ, (k.L : ℚ) * sqrtScale / p - L * sqrtScale / p = ((k.L : ℚ) - L) * sqrtScale / p := by
    intro p; ring
  have bound : ∀ p : ℚ, 0 < p → |((k.L : ℚ) - L) * sqrtScale / p| = |(k.L : ℚ) - L| * sqrtScale / p := by
    intro p hp; rw [abs_div, abs_mul, abs_of_pos hS, abs_of_pos hp]
  cases s with
  | above =>
    simp only [baseClaim, Layer.baseClaim, Int.cast_zero, sub_self, abs_zero, real]
    positivity
  | inside =>
    simp only [baseClaim, Layer.baseClaim, real, baseAt]
    rw [hreal, hreal]
    simp only [Int.cast_neg, Int.cast_natCast]
    have h2 := abs_le.1 (bound k.upper huq).le
    have h3 := split k.upper
    rw [abs_le]
    constructor <;> linarith [e2.1, e2.2, h2.1, h2.2]
  | below =>
    simp only [baseClaim, Layer.baseClaim, real, baseAt]
    rw [hreal, hreal, hreal]
    simp only [Int.cast_sub, Int.cast_natCast]
    -- Both ends move together, so the difference moves by less than the larger.
    have h2 : |((k.L : ℚ) - L) * (sqrtScale / k.lower - sqrtScale / k.upper)| ≤
        |(k.L : ℚ) - L| * (sqrtScale / k.lower) := by
      rw [abs_mul]
      apply mul_le_mul_of_nonneg_left _ hd
      have h4 : (sqrtScale : ℚ) / k.upper ≤ sqrtScale / k.lower :=
        div_le_div_of_nonneg_left hS.le hlq hluq.le
      have h5 : (0 : ℚ) ≤ sqrtScale / k.upper := by positivity
      rw [abs_of_nonneg (by linarith)]; linarith
    have h3 : ((k.L : ℚ) - L) * (sqrtScale / k.lower - sqrtScale / k.upper) =
        ((k.L : ℚ) * sqrtScale / k.lower - k.L * sqrtScale / k.upper) -
          (L * sqrtScale / k.lower - L * sqrtScale / k.upper) := by ring
    have h6 : |(k.L : ℚ) - L| * (sqrtScale / k.lower) = |(k.L : ℚ) - L| * sqrtScale / k.lower := by ring
    rw [h3, h6] at h2
    have h7 := abs_le.1 h2
    rw [abs_le]
    constructor <;> linarith [e1.1, e1.2, e2.1, e2.2, h7.1, h7.2]

/-- An integer quote claim is within `1 + |ΔL| · upper` of the real one. -/
theorem quoteClaim_error (hlu : k.lower < k.upper) (s : Side) :
    |(k.quoteClaim s : ℚ) - (k.real L).quoteClaim s| ≤ 1 + |(k.L : ℚ) - L| * (k.real L).upper := by
  have hS := scale_pos
  have hSn : 0 < sqrtScale := by unfold sqrtScale; positivity
  have hl0 : (0 : ℚ) ≤ k.lower := Nat.cast_nonneg _
  have hluq : (k.lower : ℚ) < k.upper := by exact_mod_cast hlu
  have hreal : ∀ (M p : ℚ), M * (p / sqrtScale) = M * p / sqrtScale := by intro M p; ring
  have e1 := floor_error (k.L * k.lower) sqrtScale hSn
  have e2 := floor_error (k.L * k.upper) sqrtScale hSn
  push_cast at e1 e2
  have hd := abs_nonneg ((k.L : ℚ) - L)
  cases s with
  | below =>
    simp only [quoteClaim, Layer.quoteClaim, Int.cast_zero, sub_self, abs_zero, real]
    have : (0 : ℚ) ≤ k.upper := by linarith
    positivity
  | inside =>
    simp only [quoteClaim, Layer.quoteClaim, real, quoteAt]
    rw [hreal, hreal]
    simp only [Int.cast_neg, Int.cast_natCast]
    have h1 : |((k.L : ℚ) - L) * k.lower / sqrtScale| ≤ |(k.L : ℚ) - L| * k.upper / sqrtScale := by
      rw [abs_div, abs_mul, abs_of_pos hS, abs_of_nonneg hl0]
      gcongr
    have h2 := abs_le.1 h1
    have h3 : ((k.L : ℚ) - L) * k.lower / sqrtScale =
        k.L * k.lower / sqrtScale - L * k.lower / sqrtScale := by ring
    rw [h3] at h2
    rw [abs_le]
    constructor <;> linarith [e1.1, e1.2, h2.1, h2.2]
  | above =>
    simp only [quoteClaim, Layer.quoteClaim, real, quoteAt]
    rw [hreal, hreal, hreal]
    simp only [Int.cast_sub, Int.cast_natCast]
    have h1 : |((k.L : ℚ) - L) * (k.upper - k.lower) / sqrtScale| ≤
        |(k.L : ℚ) - L| * k.upper / sqrtScale := by
      rw [abs_div, abs_mul, abs_of_pos hS, abs_of_nonneg (by linarith : (0 : ℚ) ≤ k.upper - k.lower)]
      gcongr
      linarith
    have h2 := abs_le.1 h1
    have h3 : ((k.L : ℚ) - L) * (k.upper - k.lower) / sqrtScale =
        (k.L * k.upper / sqrtScale - k.L * k.lower / sqrtScale) -
          (L * k.upper / sqrtScale - L * k.lower / sqrtScale) := by ring
    rw [h3] at h2
    rw [abs_le]
    constructor <;> linarith [e1.1, e1.2, e2.1, e2.2, h2.1, h2.2]

end IntLayer

/-- The cache floors concentrated liquidity once, then gives the core the
larger half. Neither layer is more than one unit from its exact share. -/
theorem split_error (total share : ℕ) :
    let concentrated := total * share / shareScale
    let core := (concentrated + 1) / 2
    let exact : ℚ := (total : ℚ) * share / shareScale
    |(core : ℚ) - exact / 2| ≤ 1 / 2 ∧ |((concentrated - core : ℕ) : ℚ) - exact / 2| ≤ 1 := by
  intro concentrated core exact
  have hN : 0 < shareScale := by unfold shareScale; positivity
  have h := floor_error (total * share) shareScale hN
  push_cast at h
  have h1 : (concentrated : ℚ) ≤ exact := h.1
  have h2 : exact < concentrated + 1 := h.2
  clear_value concentrated
  have h3 : (concentrated : ℚ) ≤ 2 * core := by
    have : concentrated ≤ 2 * core := by omega
    exact_mod_cast this
  have h4 : 2 * (core : ℚ) ≤ concentrated + 1 := by
    have : 2 * core ≤ concentrated + 1 := by omega
    exact_mod_cast this
  have hle : core ≤ concentrated := by omega
  constructor
  · rw [abs_le]; constructor <;> linarith
  · rw [Nat.cast_sub hle, abs_le]; constructor <;> linarith

/-! ## One band

The inner offsets and the lower tail's base inventory are the layer claims above.
The upper tail's quote inventory is instead derived by dividing products, so
that both boundaries carry the same constant product. Its error is still a
constant number of units, in terms of the price range alone. -/

/-- `⌊B Q / W⌋` from three floored factors, each short by at most `n`. -/
theorem quotient_error {b q w n : ℚ} {B Q W : ℕ} (hn : 0 ≤ n) (hb : 0 ≤ b) (hq : 0 ≤ q)
    (hB : (B : ℚ) ≤ b) (hB' : b ≤ B + n) (hQ : (Q : ℚ) ≤ q) (hQ' : q ≤ Q + n)
    (hW : (W : ℚ) ≤ w) (hW' : w ≤ W + n) (hW1 : 1 ≤ W) :
    |((B * Q / W : ℕ) : ℚ) - b * q / w| ≤ 1 + n * (n + 1) * (b * q / w ^ 2) + n * (b + q) / w := by
  have hWq : (1 : ℚ) ≤ W := by exact_mod_cast hW1
  have hW0 : (0 : ℚ) < W := by linarith
  have hw : 0 < w := by linarith
  have hB0 : (0 : ℚ) ≤ B := Nat.cast_nonneg _
  have hQ0 : (0 : ℚ) ≤ Q := Nat.cast_nonneg _
  have hf := floor_error (B * Q) W (by omega)
  push_cast at hf
  have hbq : 0 ≤ b * q := mul_nonneg hb hq
  have hterm : 0 ≤ n * (n + 1) * (b * q / w ^ 2) := by positivity
  have hterm2 : 0 ≤ n * (b + q) / w := by positivity
  -- Too large: the divisor is short by at most `n`, a factor `(n + 1) n / w`.
  have hup : (B : ℚ) * Q / W ≤ b * q / w + n * (n + 1) * (b * q / w ^ 2) := by
    have h1 : (B : ℚ) * Q ≤ b * q := mul_le_mul hB hQ hQ0 hb
    have h2 : w ≤ (n + 1) * W := by nlinarith
    rw [div_le_iff₀ hW0]
    have h3 : (b * q / w + n * (n + 1) * (b * q / w ^ 2)) * W =
        b * q * ((W * w + n * ((n + 1) * W)) / w ^ 2) := by field_simp
    rw [h3]
    have h4 : 1 ≤ (W * w + n * ((n + 1) * W)) / w ^ 2 := by
      rw [le_div_iff₀ (by positivity)]; nlinarith
    nlinarith
  -- Too small: both factors are short by at most `n`.
  have hlow : b * q / w - n * (b + q) / w ≤ (B : ℚ) * Q / W := by
    have h1 : b * q - n * (b + q) ≤ B * Q := by nlinarith
    rw [← sub_div]
    rcases le_or_gt 0 (b * q - n * (b + q)) with h | h
    · exact div_le_div₀ (by positivity) h1 hW0 hW
    · exact le_trans (div_nonpos_of_nonpos_of_nonneg h.le hw.le) (by positivity)
  rw [abs_le]
  constructor <;> linarith [hf.1, hf.2]

/-- `geometry` for one band. `t` and `c` are the tail and band liquidity. -/
structure OneBand where
  t : ℕ
  c : ℕ
  l : ℕ
  u : ℕ

namespace OneBand

open IntLayer

variable (g : OneBand)

def band : IntLayer := ⟨g.c, g.l, g.u⟩
def tail : IntLayer := ⟨g.t, g.l, g.u⟩

/-- `inner_base_amplification_offset` and `inner_quote_amplification_offset`. -/
def baseOffset : ℕ := g.band.baseAt g.u
def quoteOffset : ℕ := g.band.quoteAt g.l
/-- `lower_tail_base_inventory`. -/
def baseInventory : ℕ := g.band.baseAt g.l - g.baseOffset
def lowerBase : ℕ := g.tail.baseAt g.l + g.baseInventory
def lowerQuote : ℕ := g.tail.quoteAt g.l
def upperBase : ℕ := g.tail.baseAt g.u
/-- `upper_quote_reserve`, before its checked subtraction. -/
def upperInnerQuote : ℕ :=
  (g.lowerBase + g.baseOffset) * (g.lowerQuote + g.quoteOffset) / (g.upperBase + g.baseOffset)
def upperTailQuote : ℕ := (g.lowerBase - g.baseInventory) * g.lowerQuote / g.upperBase
/-- `upper_tail_quote_inventory`. -/
def quoteInventory : ℤ := (g.upperInnerQuote : ℤ) - g.quoteOffset - g.upperTailQuote

variable {g}

theorem baseInventory_eq (hl : 0 < g.l) (hlu : g.l < g.u) :
    (g.baseInventory : ℤ) = g.band.baseClaim .below := by
  have : g.baseOffset ≤ g.band.baseAt g.l := by
    unfold baseOffset IntLayer.baseAt
    exact Nat.div_le_div_left hlu.le hl
  unfold baseInventory IntLayer.baseClaim
  push_cast [Nat.cast_sub this]
  rfl

/-- Quote at the upper boundary, all liquidity: `(t + c) u` up to a constant that depends on the
price range only. -/
theorem upperInnerQuote_error (hl : 0 < g.l) (hlu : g.l < g.u) (hW : 1 ≤ g.upperBase) :
    let l : ℚ := (g.l : ℚ) / sqrtScale
    let u : ℚ := (g.u : ℚ) / sqrtScale
    |(g.upperInnerQuote : ℚ) - (g.t + g.c) * u| ≤ 1 + 6 * u ^ 2 + 2 * (u / l + l * u) := by
  intro l u
  have hS := IntLayer.scale_pos
  have hu : 0 < g.u := hl.trans hlu
  have hlq : (0 : ℚ) < l := div_pos (by exact_mod_cast hl) hS
  have huq : (0 : ℚ) < u := div_pos (by exact_mod_cast hu) hS
  have hsum : g.lowerBase + g.baseOffset = g.tail.baseAt g.l + g.band.baseAt g.l := by
    have : g.baseOffset ≤ g.band.baseAt g.l := by
      unfold baseOffset IntLayer.baseAt
      exact Nat.div_le_div_left hlu.le hl
    unfold lowerBase baseInventory
    rw [add_assoc, Nat.sub_add_cancel this]
  have b1 : (g.tail.baseAt g.l : ℚ) ≤ g.t / l ∧ (g.t : ℚ) / l < g.tail.baseAt g.l + 1 := baseAt_floor hl
  have b2 : (g.band.baseAt g.l : ℚ) ≤ g.c / l ∧ (g.c : ℚ) / l < g.band.baseAt g.l + 1 := baseAt_floor hl
  have q1 : (g.tail.quoteAt g.l : ℚ) ≤ g.t * l ∧ (g.t : ℚ) * l < g.tail.quoteAt g.l + 1 := quoteAt_floor _
  have q2 : (g.band.quoteAt g.l : ℚ) ≤ g.c * l ∧ (g.c : ℚ) * l < g.band.quoteAt g.l + 1 := quoteAt_floor _
  have w1 : (g.tail.baseAt g.u : ℚ) ≤ g.t / u ∧ (g.t : ℚ) / u < g.tail.baseAt g.u + 1 := baseAt_floor hu
  have w2 : (g.band.baseAt g.u : ℚ) ≤ g.c / u ∧ (g.c : ℚ) / u < g.band.baseAt g.u + 1 := baseAt_floor hu
  have hT : (0 : ℚ) < (g.t : ℚ) + g.c := by
    have h1 : (1 : ℚ) ≤ g.upperBase := by exact_mod_cast hW
    have h2 : (0 : ℚ) < g.t / u := by have := w1.1; unfold upperBase at h1; linarith
    have h3 : (0 : ℚ) < g.t := by
      by_contra hcon
      have : (g.t : ℚ) = 0 := le_antisymm (not_lt.1 hcon) (Nat.cast_nonneg _)
      rw [this, zero_div] at h2; exact lt_irrefl _ h2
    have : (0 : ℚ) ≤ g.c := Nat.cast_nonneg _
    linarith
  have h := quotient_error (n := 2) (b := (g.t + g.c) / l) (q := (g.t + g.c) * l)
    (w := (g.t + g.c) / u) (B := g.tail.baseAt g.l + g.band.baseAt g.l)
    (Q := g.tail.quoteAt g.l + g.band.quoteAt g.l) (W := g.tail.baseAt g.u + g.band.baseAt g.u)
    (by norm_num) (by positivity) (by positivity)
    (by push_cast; rw [add_div]; exact add_le_add b1.1 b2.1)
    (by push_cast; rw [add_div]; linarith [(add_lt_add b1.2 b2.2).le])
    (by push_cast; rw [add_mul]; exact add_le_add q1.1 q2.1)
    (by push_cast; rw [add_mul]; linarith [(add_lt_add q1.2 q2.2).le])
    (by push_cast; rw [add_div]; exact add_le_add w1.1 w2.1)
    (by push_cast; rw [add_div]; linarith [(add_lt_add w1.2 w2.2).le])
    (le_trans hW (Nat.le_add_right _ _))
  have e1 : ((g.t : ℚ) + g.c) / l * ((g.t + g.c) * l) / ((g.t + g.c) / u) = (g.t + g.c) * u := by
    field_simp
  have e2 : ((g.t : ℚ) + g.c) / l * ((g.t + g.c) * l) / ((g.t + g.c) / u) ^ 2 = u ^ 2 := by
    field_simp
  have e3 : (((g.t : ℚ) + g.c) / l + (g.t + g.c) * l) / ((g.t + g.c) / u) = u / l + l * u := by
    field_simp
  rw [e1, e2, mul_div_assoc, e3] at h
  unfold upperInnerQuote
  rw [hsum]
  refine le_trans h (by linarith)

/-- And the tail's part of it. -/
theorem upperTailQuote_error (hl : 0 < g.l) (hlu : g.l < g.u) (hW : 1 ≤ g.upperBase) :
    let l : ℚ := (g.l : ℚ) / sqrtScale
    let u : ℚ := (g.u : ℚ) / sqrtScale
    |(g.upperTailQuote : ℚ) - g.t * u| ≤ 1 + 2 * u ^ 2 + (u / l + l * u) := by
  intro l u
  have hS := IntLayer.scale_pos
  have hu : 0 < g.u := hl.trans hlu
  have hlq : (0 : ℚ) < l := div_pos (by exact_mod_cast hl) hS
  have huq : (0 : ℚ) < u := div_pos (by exact_mod_cast hu) hS
  have b1 : (g.tail.baseAt g.l : ℚ) ≤ g.t / l ∧ (g.t : ℚ) / l < g.tail.baseAt g.l + 1 := baseAt_floor hl
  have q1 : (g.tail.quoteAt g.l : ℚ) ≤ g.t * l ∧ (g.t : ℚ) * l < g.tail.quoteAt g.l + 1 := quoteAt_floor _
  have w1 : (g.tail.baseAt g.u : ℚ) ≤ g.t / u ∧ (g.t : ℚ) / u < g.tail.baseAt g.u + 1 := baseAt_floor hu
  have ht0 : (0 : ℚ) < g.t := by
    have h1 : (1 : ℚ) ≤ g.upperBase := by exact_mod_cast hW
    have h2 : (0 : ℚ) < g.t / u := by have := w1.1; unfold upperBase at h1; linarith
    by_contra hcon
    have : (g.t : ℚ) = 0 := le_antisymm (not_lt.1 hcon) (Nat.cast_nonneg _)
    rw [this, zero_div] at h2; exact lt_irrefl _ h2
  have h := quotient_error (n := 1) (b := g.t / l) (q := g.t * l) (w := g.t / u)
    (B := g.tail.baseAt g.l) (Q := g.tail.quoteAt g.l) (W := g.tail.baseAt g.u)
    (by norm_num) (by positivity) (by positivity) b1.1 b1.2.le q1.1 q1.2.le w1.1 w1.2.le hW
  have e1 : (g.t : ℚ) / l * (g.t * l) / (g.t / u) = g.t * u := by field_simp
  have e2 : (g.t : ℚ) / l * (g.t * l) / (g.t / u) ^ 2 = u ^ 2 := by field_simp
  have e3 : (g.t / l + g.t * l) / ((g.t : ℚ) / u) = u / l + l * u := by field_simp
  rw [e1, e2, mul_div_assoc, e3] at h
  unfold upperTailQuote lowerBase
  rw [Nat.add_sub_cancel]
  refine le_trans h (by linarith)

/-- The upper tail's quote claim is within a constant of the real band's, `c (u - l)`. -/
theorem quoteInventory_error (hl : 0 < g.l) (hlu : g.l < g.u) (hW : 1 ≤ g.upperBase) :
    let l : ℚ := (g.l : ℚ) / sqrtScale
    let u : ℚ := (g.u : ℚ) / sqrtScale
    |(g.quoteInventory : ℚ) - (g.c * u - g.c * l)| ≤ 3 + 8 * u ^ 2 + 3 * (u / l + l * u) := by
  intro l u
  have h1 : _ ≤ (g.upperInnerQuote : ℚ) - (g.t + g.c) * u ∧ _ ≤ 1 + 6 * u ^ 2 + 2 * (u / l + l * u) :=
    abs_le.1 (upperInnerQuote_error hl hlu hW)
  have h2 : _ ≤ (g.upperTailQuote : ℚ) - g.t * u ∧ _ ≤ 1 + 2 * u ^ 2 + (u / l + l * u) :=
    abs_le.1 (upperTailQuote_error hl hlu hW)
  have h3 : (g.quoteOffset : ℚ) ≤ g.c * l ∧ (g.c : ℚ) * l < g.quoteOffset + 1 := quoteAt_floor _
  unfold quoteInventory
  push_cast
  rw [abs_le]
  constructor <;> linarith [h1.1, h1.2, h2.1, h2.2, h3.1, h3.2]

end OneBand

end Dusk
