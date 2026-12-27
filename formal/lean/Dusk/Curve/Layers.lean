import Dusk.Curve.Shape
import Dusk.Curve.Geometry

/-!
# The real curve as a stack of liquidity layers

A layer holds the reserves of its liquidity between the price and its upper bound, and quote
between its lower bound and the price, with the price held inside the range. `stack` puts a
core and a shoulder on a tail of full-range liquidity. That is the curve
`ConcentratedCurveCache::geometry` rounds, and `stack_valid` says it is a valid shape: one
smooth convex curve, whichever regions a formula uses.

`layerAt_error` bounds the program's floored reserves of a layer at any price.
-/

namespace Dusk

namespace Layer

variable {k : Layer} {p q : ℚ} {s : Side}

/-- The price of the layer's range closest to `p`. -/
def clamp (k : Layer) (p : ℚ) : ℚ := max k.lower (min p k.upper)

/-- Base held at the square-root price `p`. -/
def X (k : Layer) (p : ℚ) : ℚ := k.L / k.clamp p - k.L / k.upper
/-- Quote held at the square-root price `p`. -/
def Y (k : Layer) (p : ℚ) : ℚ := k.L * k.clamp p - k.L * k.lower

/-- `p` is on the given side of the layer's range. Its ends belong to both sides. -/
def On (k : Layer) (p : ℚ) : Side → Prop
  | .above => k.upper ≤ p
  | .inside => k.lower ≤ p ∧ p ≤ k.upper
  | .below => p ≤ k.lower

structure Proper (k : Layer) : Prop where
  L_nonneg : 0 ≤ k.L
  lower_pos : 0 < k.lower
  lt : k.lower < k.upper

namespace Proper

theorem upper_pos (hk : k.Proper) : 0 < k.upper := hk.lower_pos.trans hk.lt

theorem clamp_above (hk : k.Proper) (h : k.upper ≤ p) : k.clamp p = k.upper := by
  unfold clamp; rw [min_eq_right h, max_eq_right hk.lt.le]
theorem clamp_inside (h : k.lower ≤ p) (h' : p ≤ k.upper) : k.clamp p = p := by
  unfold clamp; rw [min_eq_left h', max_eq_right h]
theorem clamp_below (hk : k.Proper) (h : p ≤ k.lower) : k.clamp p = k.lower := by
  unfold clamp; rw [min_eq_left (h.trans hk.lt.le), max_eq_left h]

theorem lower_le_clamp : k.lower ≤ k.clamp p := le_max_left _ _
theorem clamp_le_upper (hk : k.Proper) : k.clamp p ≤ k.upper := max_le hk.lt.le (min_le_right _ _)
theorem clamp_pos (hk : k.Proper) : 0 < k.clamp p := hk.lower_pos.trans_le lower_le_clamp

theorem X_eq (hk : k.Proper) (h : k.On p s) : k.X p = k.baseClaim s + k.active s / p := by
  unfold X
  cases s with
  | above => rw [hk.clamp_above h]; simp [baseClaim, active]
  | inside => rw [clamp_inside h.1 h.2]; simp only [baseClaim, active]; ring
  | below => rw [hk.clamp_below h]; simp [baseClaim, active]

theorem Y_eq (hk : k.Proper) (h : k.On p s) : k.Y p = k.quoteClaim s + k.active s * p := by
  unfold Y
  cases s with
  | above => rw [hk.clamp_above h]; simp [quoteClaim, active]
  | inside => rw [clamp_inside h.1 h.2]; simp only [quoteClaim, active]; ring
  | below => rw [hk.clamp_below h]; simp [quoteClaim, active]

theorem X_nonneg (hk : k.Proper) : 0 ≤ k.X p :=
  sub_nonneg.2 (div_le_div_of_nonneg_left hk.L_nonneg hk.clamp_pos hk.clamp_le_upper)

theorem Y_nonneg (hk : k.Proper) : 0 ≤ k.Y p :=
  sub_nonneg.2 (mul_le_mul_of_nonneg_left lower_le_clamp hk.L_nonneg)

/-- At its own price the layer is worth no more than at any other. -/
theorem support (hk : k.Proper) (hp : 0 < p) : k.Y p + p ^ 2 * k.X p ≤ k.Y q + p ^ 2 * k.X q := by
  have hL := hk.L_nonneg
  have hm := hk.clamp_pos (p := p)
  have hs := hk.clamp_pos (p := q)
  have h1 := lower_le_clamp (k := k) (p := q)
  have h2 := hk.clamp_le_upper (p := q)
  have hl := hk.lower_pos
  have key : 0 ≤ (k.clamp q - k.clamp p) * (k.clamp q * k.clamp p - p ^ 2) := by
    rcases le_total p k.lower with h | h
    · rw [hk.clamp_below h]
      refine mul_nonneg (sub_nonneg.2 h1) (sub_nonneg.2 ?_)
      nlinarith
    rcases le_total k.upper p with h' | h'
    · rw [hk.clamp_above h']
      refine mul_nonneg_of_nonpos_of_nonpos (sub_nonpos.2 h2) (sub_nonpos.2 ?_)
      nlinarith [hk.upper_pos]
    · rw [clamp_inside h h']
      have : (k.clamp q - p) * (k.clamp q * p - p ^ 2) = p * (k.clamp q - p) ^ 2 := by ring
      rw [this]; positivity
  have e : k.Y q + p ^ 2 * k.X q - (k.Y p + p ^ 2 * k.X p) =
      k.L * ((k.clamp q - k.clamp p) * (k.clamp q * k.clamp p - p ^ 2)) / (k.clamp q * k.clamp p) := by
    unfold X Y; field_simp; ring
  have : 0 ≤ k.Y q + p ^ 2 * k.X q - (k.Y p + p ^ 2 * k.X p) := by rw [e]; positivity
  linarith

/-- Full-range liquidity of the same size is worth `2 L p`. A layer is worth only the part of it that its
range takes. -/
theorem worth (hk : k.Proper) (hp : 0 < p) :
    k.Y p + p ^ 2 * k.X p ≤ 2 * (k.L * (1 - k.lower / k.upper)) * p := by
  have hL := hk.L_nonneg
  have hl := hk.lower_pos
  have hu := hk.upper_pos
  have hr : 0 ≤ 1 - k.lower / k.upper := sub_nonneg.2 ((div_le_one hu).2 hk.lt.le)
  have h0 : 0 ≤ k.L * (1 - k.lower / k.upper) * p := by positivity
  unfold X Y
  rcases le_total p k.lower with h | h
  · rw [hk.clamp_below h]
    have e : k.L * k.lower - k.L * k.lower + p ^ 2 * (k.L / k.lower - k.L / k.upper) =
        k.L * (1 - k.lower / k.upper) * p * (p / k.lower) := by field_simp; ring
    rw [e]
    have := mul_le_of_le_one_right h0 ((div_le_one hl).2 h)
    linarith
  rcases le_total k.upper p with h' | h'
  · rw [hk.clamp_above h']
    have e : k.L * k.upper - k.L * k.lower + p ^ 2 * (k.L / k.upper - k.L / k.upper) =
        k.L * (1 - k.lower / k.upper) * k.upper := by field_simp; ring
    rw [e]
    have := mul_le_mul_of_nonneg_left h' (show 0 ≤ k.L * (1 - k.lower / k.upper) by positivity)
    linarith
  · rw [clamp_inside h h']
    have e : 2 * (k.L * (1 - k.lower / k.upper)) * p - (k.L * p - k.L * k.lower + p ^ 2 * (k.L / p - k.L / k.upper)) =
        k.L * ((p - k.lower) ^ 2 + k.lower * (k.upper - k.lower)) / k.upper := by field_simp; ring
    have : 0 ≤ k.L * ((p - k.lower) ^ 2 + k.lower * (k.upper - k.lower)) / k.upper := by
      have := sub_nonneg.2 hk.lt.le
      positivity
    linarith

end Proper

end Layer

/-- A tail of full-range liquidity under two layers. Region `i` lies on the sides `sides i` of
the core and of the shoulder. -/
def stack (n : ℕ) (price : ℕ → ℚ) (sides : ℕ → Side × Side) (tail : ℚ) (core shoulder : Layer) :
    Shape where
  n := n
  price := price
  a i := core.baseClaim (sides i).1 + shoulder.baseClaim (sides i).2
  b i := core.quoteClaim (sides i).1 + shoulder.quoteClaim (sides i).2
  c i := tail + core.active (sides i).1 + shoulder.active (sides i).2
  X p := tail / p + core.X p + shoulder.X p
  Y p := tail * p + core.Y p + shoulder.Y p

theorem Layer.Proper.active_nonneg {k : Layer} (hk : k.Proper) (s : Side) : 0 ≤ k.active s := by
  cases s <;> simp [Layer.active, hk.L_nonneg]

theorem Layer.Proper.active_le {k : Layer} (hk : k.Proper) (s : Side) : k.active s ≤ k.L := by
  cases s <;> simp [Layer.active, hk.L_nonneg]

/-- The tail alone gives the margin; the layers only add to it. -/
theorem stack_strong {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail : ℚ} {core shoulder : Layer}
    (hc : core.Proper) (hs : shoulder.Proper) : (stack n price sides tail core shoulder).Strong tail := by
  intro p q hp hq
  change tail * p + core.Y p + shoulder.Y p + p ^ 2 * (tail / p + core.X p + shoulder.X p) +
      tail * (q - p) ^ 2 / q ≤
    tail * q + core.Y q + shoulder.Y q + p ^ 2 * (tail / q + core.X q + shoulder.X q)
  have h1 := hc.support (q := q) hp
  have h2 := hs.support (q := q) hp
  have e1 : tail * p + p ^ 2 * (tail / p) = 2 * tail * p := by field_simp; ring
  have e2 : tail * q + p ^ 2 * (tail / q) - 2 * tail * p = tail * (q - p) ^ 2 / q := by field_simp; ring
  linarith

theorem stack_valid {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail : ℚ}
    {core shoulder : Layer} (ht : 0 < tail) (hc : core.Proper) (hs : shoulder.Proper)
    (hpos : ∀ i, i < n → 0 < price i) (hanti : ∀ i j, i ≤ j → j < n → price j ≤ price i)
    (h0 : sides 0 = (.above, .above)) (hn : sides n = (.below, .below))
    (hon : ∀ i, i ≤ n → ∀ p, (stack n price sides tail core shoulder).In i p →
      core.On p (sides i).1 ∧ shoulder.On p (sides i).2) :
    (stack n price sides tail core shoulder).Valid where
  price_pos := hpos
  price_anti := hanti
  c_pos i _ := by
    have h1 := hc.active_nonneg (sides i).1
    have h2 := hs.active_nonneg (sides i).2
    change 0 < tail + _ + _
    linarith
  first := by change Layer.baseClaim _ (sides 0).1 + Layer.baseClaim _ (sides 0).2 = 0
              rw [h0]; simp [Layer.baseClaim]
  last := by change Layer.quoteClaim _ (sides n).1 + Layer.quoteClaim _ (sides n).2 = 0
             rw [hn]; simp [Layer.quoteClaim]
  X_eq i hi p hp := by
    obtain ⟨h1, h2⟩ := hon i hi p hp
    change tail / p + core.X p + shoulder.X p = _ + (tail + _ + _) / p
    rw [hc.X_eq h1, hs.X_eq h2]
    change _ = (core.baseClaim (sides i).1 + shoulder.baseClaim (sides i).2) + _
    ring
  Y_eq i hi p hp := by
    obtain ⟨h1, h2⟩ := hon i hi p hp
    change tail * p + core.Y p + shoulder.Y p = _ + (tail + _ + _) * p
    rw [hc.Y_eq h1, hs.Y_eq h2]
    change _ = (core.quoteClaim (sides i).1 + shoulder.quoteClaim (sides i).2) + _
    ring
  X_pos p hp := by
    change 0 < tail / p + core.X p + shoulder.X p
    have := hc.X_nonneg (p := p); have := hs.X_nonneg (p := p); have := div_pos ht hp
    linarith
  Y_pos p hp := by
    change 0 < tail * p + core.Y p + shoulder.Y p
    have := hc.Y_nonneg (p := p); have := hs.Y_nonneg (p := p); have := mul_pos ht hp
    linarith
  support p q hp hq := by
    refine le_trans ?_ (stack_strong hc hs p q hp hq)
    have : 0 ≤ tail * (q - p) ^ 2 / q := by positivity
    linarith

theorem stack_c {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail : ℚ} {core shoulder : Layer}
    (hc : core.Proper) (hs : shoulder.Proper) (i : ℕ) :
    tail ≤ (stack n price sides tail core shoulder).c i := by
  have h1 := hc.active_nonneg (sides i).1
  have h2 := hs.active_nonneg (sides i).2
  change _ ≤ tail + _ + _
  linarith

theorem stack_c_le {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail : ℚ} {core shoulder : Layer}
    (hc : core.Proper) (hs : shoulder.Proper) (hone : tail + core.L + shoulder.L = 1) (i : ℕ) :
    (stack n price sides tail core shoulder).c i ≤ 1 := by
  have h1 := hc.active_le (sides i).1
  have h2 := hs.active_le (sides i).2
  change tail + _ + _ ≤ _
  linarith

theorem stack_tail {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail p : ℚ} {core shoulder : Layer}
    (hc : core.Proper) (hs : shoulder.Proper) :
    tail / p ≤ (stack n price sides tail core shoulder).X p ∧
      tail * p ≤ (stack n price sides tail core shoulder).Y p := by
  have h1 := hc.X_nonneg (p := p)
  have h2 := hs.X_nonneg (p := p)
  have h3 := hc.Y_nonneg (p := p)
  have h4 := hs.Y_nonneg (p := p)
  constructor
  · change _ ≤ tail / p + core.X p + shoulder.X p; linarith
  · change _ ≤ tail * p + core.Y p + shoulder.Y p; linarith

/-- What the reserves of a curve of scale one can be worth at most, at a price `p²` and in units of `2 p`:
all of the full-range part `τ`, but of the layers only what their range from `l` to `u` takes. The more
concentrated the liquidity, the smaller this is. -/
def capital (l u τ : ℚ) : ℚ := τ + (1 - τ) * (1 - l / u)

theorem capital_le_one {l u τ : ℚ} (hl : 0 < l) (hlu : l ≤ u) (h1 : τ ≤ 1) : capital l u τ ≤ 1 := by
  have h2 : 0 ≤ l / u := (div_pos hl (hl.trans_le hlu)).le
  have := mul_nonneg (sub_nonneg.2 h1) h2
  unfold capital; linarith

theorem le_capital {l u τ : ℚ} (hl : 0 < l) (hlu : l ≤ u) (h1 : τ ≤ 1) : τ ≤ capital l u τ := by
  have h2 : l / u ≤ 1 := (div_le_one (hl.trans_le hlu)).2 hlu
  have := mul_nonneg (sub_nonneg.2 h1) (sub_nonneg.2 h2)
  unfold capital; linarith

theorem stack_worth {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail p l u : ℚ} {core shoulder : Layer}
    (hc : core.Proper) (hs : shoulder.Proper) (hp : 0 < p) (hone : tail + core.L + shoulder.L = 1)
    (hcl : l ≤ core.lower) (hcu : core.upper ≤ u) (hsl : l ≤ shoulder.lower)
    (hsu : shoulder.upper ≤ u) :
    (stack n price sides tail core shoulder).V p ≤ 2 * capital l u tail * p := by
  change tail * p + core.Y p + shoulder.Y p + p ^ 2 * (tail / p + core.X p + shoulder.X p) ≤ _
  -- Each layer's range is part of the whole one.
  have key : ∀ k : Layer, k.Proper → l ≤ k.lower → k.upper ≤ u →
      k.Y p + p ^ 2 * k.X p ≤ 2 * (k.L * (1 - l / u)) * p := by
    intro k hk h1 h2
    refine (hk.worth hp).trans ?_
    have h3 : l / u ≤ k.lower / k.upper := div_le_div₀ hk.lower_pos.le h1 hk.upper_pos h2
    have h4 := mul_le_mul_of_nonneg_left h3 hk.L_nonneg
    have h5 := mul_le_mul_of_nonneg_right h4 hp.le
    linarith
  have h1 := key core hc hcl hcu
  have h2 := key shoulder hs hsl hsu
  have h3 : tail * p + p ^ 2 * (tail / p) = 2 * tail * p := by field_simp; ring
  have h4 : 2 * capital l u tail * p =
      2 * tail * p + 2 * (core.L * (1 - l / u)) * p + 2 * (shoulder.L * (1 - l / u)) * p := by
    unfold capital
    linear_combination (-2 * (1 - l / u) * p) * hone
  linarith

/-! ## Regions of the two shapes the program uses -/

/-- Sides of the regions of a single band. -/
def bandSides : ℕ → Side × Side
  | 0 => (.above, .above)
  | 1 => (.inside, .inside)
  | _ => (.below, .below)

def bandPrice (k : Layer) : ℕ → ℚ
  | 0 => k.upper
  | _ => k.lower

/-- One band: the shoulder is empty and shares the core's range. -/
def bandShape (tail : ℚ) (core : Layer) : Shape :=
  stack 2 (bandPrice core) bandSides tail core ⟨0, core.lower, core.upper⟩

/-- A core within a shoulder. -/
def nestedShape (tail : ℚ) (core shoulder : Layer) : Shape :=
  stack 4 (boundaryPrice core shoulder) sides tail core shoulder

theorem bandShape_valid {tail : ℚ} {core : Layer} (ht : 0 < tail) (hc : core.Proper) :
    (bandShape tail core).Valid := by
  refine stack_valid ht hc ⟨le_rfl, hc.lower_pos, hc.lt⟩ (fun i hi => ?_) (fun i j hij hj => ?_) rfl rfl
    (fun i hi p hp => ?_)
  · interval_cases i
    · exact hc.upper_pos
    · exact hc.lower_pos
  · have hlt := hc.lt
    interval_cases j <;> interval_cases i
    · exact le_rfl
    · exact hlt.le
    · exact le_rfl
  · have hl := hp.lower
    have hu := hp.upper
    change i < 2 → bandPrice core i ≤ p at hl
    change 0 < i → p ≤ bandPrice core (i - 1) at hu
    interval_cases i
    · exact ⟨hl (by norm_num), hl (by norm_num)⟩
    · exact ⟨⟨hl (by norm_num), hu (by norm_num)⟩, hl (by norm_num), hu (by norm_num)⟩
    · exact ⟨hu (by norm_num), hu (by norm_num)⟩

theorem nestedShape_valid {tail : ℚ} {core shoulder : Layer} (ht : 0 < tail) (hc : core.Proper)
    (hs : shoulder.Proper) (hl : shoulder.lower < core.lower) (hu : core.upper < shoulder.upper) :
    (nestedShape tail core shoulder).Valid := by
  have h1 := hc.lt
  refine stack_valid ht hc hs (fun i hi => ?_) (fun i j hij hj => ?_) rfl rfl (fun i hi p hp => ?_)
  · interval_cases i
    · exact hs.upper_pos
    · exact hc.upper_pos
    · exact hc.lower_pos
    · exact hs.lower_pos
  · interval_cases j <;> interval_cases i <;> simp only [boundaryPrice] <;> linarith
  · have hl' := hp.lower
    have hu' := hp.upper
    change i < 4 → boundaryPrice core shoulder i ≤ p at hl'
    change 0 < i → p ≤ boundaryPrice core shoulder (i - 1) at hu'
    interval_cases i
    · have h2 : shoulder.upper ≤ p := hl' (by norm_num)
      exact ⟨show core.upper ≤ p by linarith, h2⟩
    · have h2 : core.upper ≤ p := hl' (by norm_num)
      have h3 : p ≤ shoulder.upper := hu' (by norm_num)
      exact ⟨h2, show shoulder.lower ≤ p by linarith, h3⟩
    · have h2 : core.lower ≤ p := hl' (by norm_num)
      have h3 : p ≤ core.upper := hu' (by norm_num)
      exact ⟨⟨h2, h3⟩, show shoulder.lower ≤ p by linarith, show p ≤ shoulder.upper by linarith⟩
    · have h2 : shoulder.lower ≤ p := hl' (by norm_num)
      have h3 : p ≤ core.lower := hu' (by norm_num)
      exact ⟨h3, h2, show p ≤ shoulder.upper by linarith⟩
    · have h3 : p ≤ shoulder.lower := hu' (by norm_num)
      exact ⟨show p ≤ core.lower by linarith, h3⟩

end Dusk
