import Dusk.Curve.Band
import Dusk.Curve.Exchange
import Dusk.Curve.Nested
import Dusk.Curve.Worth

/-!
# Swaps cannot drain the native curve

The program fits a curve to the pool's reserves, quotes swaps on it, and fits again at some of the
points the swaps leave. A pool without hedge vaults or compounded fees keeps its curve over any number of
swaps. Every step rounds. The theorems bound what all that rounding can cost liquidity providers, for swaps
of any size in either direction:

* `Series.value_kept`: on a kept curve, at the pool's own price, a swap costs at most `swapLoss`. The curve
  may have been fitted long ago.
* `History.scale_kept`: over any mix of kept and fitted curves the scale falls by at most `loss`. The scale
  is the invariant of this curve (`D` in other designs): reserves at any price are proportional to it.
* `History.value_kept`: at the price the pool started from, its reserves are worth what they were, less
  that much.
* `History.quote_kept`, `History.base_kept`: a trader who gives back all of one token cannot keep more
  than that of the other.
* `History.product_kept`: without layers the product of the reserves never falls at all.
* `scale_part`: a pool that holds at least the part `ρ` of both reserves holds that part of the scale, less
  one fit. So a withdrawal cannot take scale from the others.

The losses are explicit numbers that don't depend on the size of the trades. They grow with the scale
only through the solver's claims (`claims`), which a core with a shoulder rounds at a scale of `10^18`.
Whatever is quadratic in the errors is bounded by `δ`, which the reader may choose: a small one asks for
a larger pool (`Deep`).

What a swap leaves is modelled as the program settles it: at least what the quote leaves in both tokens
(`Quoted`). Fees outside the pool and the rounding of outputs to whole atoms don't take from that. A fee that
is compounded in a pool with hedge vaults does: the ordinary reserves pay the vaults for their part of it
(`Compounded`). And the settlement with the vaults may leave the ordinary reserves a few atoms short, or fit
a curve a few atoms above them; `η` is the part of the reserves that a swap may lose this way. The theorems
hold while the center and the shape stay the same.
-/

namespace Dusk

namespace Native

/-! ## The constants of a frame -/

namespace Frame

variable (f : Frame)

/-- Lower and upper end of the layers, as square-root prices. -/
def lower : ℚ := if f.nested then f.outerLower / sqrtScale else f.coreLower / sqrtScale
def upper : ℚ := if f.nested then f.outerUpper / sqrtScale else f.coreUpper / sqrtScale

/-- Rounding of the geometry, in units of the two tokens. -/
def baseError : ℚ := if f.nested then 3 + 5 / 2 * (1 / f.lower) else 2 + 1 / f.lower
def quoteError : ℚ :=
  if f.nested then 3 + 5 / 2 * f.upper
  else 3 + f.upper + 8 * f.upper ^ 2 + 3 * (f.upper / f.lower + f.lower * f.upper)

/-- Relative error of the solver's claims. -/
def claimError : ℚ := if f.nested then 2 / shapeScale else 0

/-- The part of the scale that is liquid at every price. -/
def tailShare : ℚ := 1 - f.sigma

/-- What reserves at the scale one are worth at most, in units of `2 √price`. -/
def capital : ℚ := Dusk.capital f.lower f.upper f.tailShare

/-- Rounding of the geometry, in units of the geometric mean of the two tokens. -/
def errors : ℚ := f.baseError * f.upper + f.quoteError / f.lower

/-- Rounding of the solver's claims at the scale `t`, in the same units. -/
def claims (t : ℚ) : ℚ := claimLoss f.claimError f.lower f.upper t

/-- Value that one quote can cost, in quote units per unit of the square-root price. -/
def swapLoss (δ : ℚ) : ℚ := 10 * f.errors + δ

/-- The same with a settlement that may leave the part `η` of the reserves missing, and may fit a curve that
much above them, on curves up to the scale `S`. -/
def settledLoss (δ η S : ℚ) : ℚ := f.swapLoss δ + 4 * f.capital * (η * S)

/-- What the pool may miss of a curve that was fitted after a swap: nothing at the start. -/
def carried (η S : ℚ) (fits : ℕ) : ℚ := if fits = 0 then 0 else 2 * f.capital * (η * S)

/-- Scale that a new fit can lose, on curves up to the scale `S`. -/
def fitLoss (δ S : ℚ) : ℚ := 1 + (7 / 2 * (f.errors + f.claims S) + δ / 2) / f.tailShare

/-- Scale that `fits` fits and `swaps` swaps can lose. -/
def loss (δ η S : ℚ) (fits swaps : ℕ) : ℚ :=
  fits * f.fitLoss δ S + swaps * (f.settledLoss δ η S / (2 * f.tailShare))

/-- Curves from the scale `F` up are large against reserves that are off by `e`, so that terms quadratic in
the errors stay below `δ`. -/
def Deep (δ F e : ℚ) : Prop :=
  0 < δ ∧ 0 < F ∧ 0 ≤ e ∧ 11 * (e + 12 * f.errors + 2 * δ) ^ 2 ≤ δ * (F * f.tailShare)

/-- `K` is the real curve of scale one that the frame's program rounds. -/
def Rounds (f : Frame) (K : Shape) : Prop :=
  ∃ a b, f.Fits K a b f.claimError f.baseError f.quoteError f.lower f.upper f.tailShare

variable {f}

/-- Both shapes with layers round a real curve, once the program accepts them at any scale. -/
theorem rounds {t : ℕ} (hs : f.share < shareScale) (h0 : f.Accepts t) : ∃ K, f.Rounds K := by
  unfold Rounds
  cases hn : f.nested
  · have h := fits_band hn hs h0
    simp only [claimError, baseError, quoteError, lower, upper, tailShare, hn, Bool.false_eq_true,
      ite_false]
    exact ⟨_, _, _, h⟩
  · have h := fits_nested hn hs h0
    simp only [claimError, baseError, quoteError, lower, upper, tailShare, hn, ite_true]
    exact ⟨_, _, _, h⟩

end Frame

/-! ## A swap -/

/-- The program quotes a swap on the geometry `g` from the reserves `(x, y)`, with the input or
the output fixed, in either direction, and the pool ends with at least what the quote leaves. -/
def Quoted (g : Geometry) (x y x' y' : ℕ) : Prop :=
  ∃ (amount : ℕ) (t : Directed.State),
    ((g.baseIn.loop 5 ⟨x, y, amount, 0⟩ = .ok t ∨ g.baseIn.loopOut 5 ⟨x, y, amount, 0⟩ = .ok t) ∧
        t.input ≤ x' ∧ t.output ≤ y') ∨
      ((g.quoteIn.loop 5 ⟨y, x, amount, 0⟩ = .ok t ∨ g.quoteIn.loopOut 5 ⟨y, x, amount, 0⟩ = .ok t) ∧
        t.input ≤ y' ∧ t.output ≤ x')

/-- More reserves than the quote leaves are fine. -/
theorem Quoted.mono {g : Geometry} {x y x' y' x'' y'' : ℕ} (h : Quoted g x y x' y') (hx : x' ≤ x'')
    (hy : y' ≤ y'') : Quoted g x y x'' y'' := by
  obtain ⟨amount, t, ⟨h, h1, h2⟩ | ⟨h, h1, h2⟩⟩ := h
  · exact ⟨amount, t, .inl ⟨h, h1.trans hx, h2.trans hy⟩⟩
  · exact ⟨amount, t, .inr ⟨h, h1.trans hy, h2.trans hx⟩⟩

theorem Quoted.walk {g : Geometry} {x y x' y' : ℕ} (h : Quoted g x y x' y') :
    ∃ xm ym, xm ≤ x' ∧ ym ≤ y' ∧
      ((∃ j, g.baseIn.Walk x y xm ym j) ∨ ∃ j, g.quoteIn.Walk y x ym xm j) := by
  obtain ⟨amount, t, ⟨h | h, h1, h2⟩ | ⟨h | h, h1, h2⟩⟩ := h
  · exact ⟨_, _, h1, h2, .inl (Directed.loop_walk _ _ _ h).1⟩
  · exact ⟨_, _, h1, h2, .inl (Directed.loopOut_walk _ _ _ h).1⟩
  · exact ⟨_, _, h2, h1, .inr (Directed.loop_walk _ _ _ h).1⟩
  · exact ⟨_, _, h2, h1, .inr (Directed.loopOut_walk _ _ _ h).1⟩

/-! ## One frame and its real curve -/

namespace Frame.Rounds

variable {f : Frame} {K : Shape} {x y x' y' T : ℕ} {E e δ F t s p : ℚ}

theorem two_le (h : f.Rounds K) : 2 ≤ f.errors := by
  obtain ⟨a, b, hf⟩ := h
  exact two_le_errors hf.within.l_pos hf.within.l_le hf.errors.2.1 hf.errors.2.2

theorem tail_pos (h : f.Rounds K) : 0 < f.tailShare := by
  obtain ⟨a, b, hf⟩ := h
  exact hf.tail_pos

theorem tail_le_one (h : f.Rounds K) : f.tailShare ≤ 1 := by
  obtain ⟨a, b, hf⟩ := h
  exact hf.tail_le_one

theorem capital_pos (h : f.Rounds K) : 0 < f.capital := by
  obtain ⟨a, b, hf⟩ := h
  exact hf.tail_pos.trans_le (le_capital hf.within.l_pos hf.within.l_le hf.tail_le_one)

theorem tail_le_capital (h : f.Rounds K) : f.tailShare ≤ f.capital := by
  obtain ⟨a, b, hf⟩ := h
  exact le_capital hf.within.l_pos hf.within.l_le hf.tail_le_one

theorem capital_le_one (h : f.Rounds K) : f.capital ≤ 1 := by
  obtain ⟨a, b, hf⟩ := h
  exact Dusk.capital_le_one hf.within.l_pos hf.within.l_le hf.tail_le_one

theorem claims_nonneg (h : f.Rounds K) (ht : 0 ≤ t) : 0 ≤ f.claims t := by
  obtain ⟨a, b, hf⟩ := h
  exact claimLoss_nonneg hf.errors.1 hf.within.l_pos hf.within.l_le ht

theorem claims_mono (h : f.Rounds K) (hst : s ≤ t) : f.claims s ≤ f.claims t := by
  obtain ⟨a, b, hf⟩ := h
  exact claimLoss_mono hf.errors.1 hf.within.l_pos hf.within.l_le hst

theorem le_worth (h : f.Rounds K) (hp : 0 < p) : 2 * f.tailShare * p ≤ K.V p := by
  obtain ⟨a, b, hf⟩ := h
  exact hf.le_worth hp

theorem worth_le (h : f.Rounds K) (hp : 0 < p) : K.V p ≤ 2 * f.capital * p := by
  obtain ⟨a, b, hf⟩ := h
  exact hf.worth p hp

theorem swapLoss_pos (h : f.Rounds K) (hδ : 0 < δ) : 0 < f.swapLoss δ := by
  have := h.two_le
  unfold swapLoss; linarith

theorem swapLoss_le {η S : ℚ} (h : f.Rounds K) (hη : 0 ≤ η * S) : f.swapLoss δ ≤ f.settledLoss δ η S := by
  have := mul_nonneg h.capital_pos.le hη
  unfold settledLoss; linarith

theorem carried_nonneg {η S : ℚ} (h : f.Rounds K) (hη : 0 ≤ η * S) (fits : ℕ) : 0 ≤ f.carried η S fits := by
  have := mul_nonneg h.capital_pos.le hη
  unfold carried; split <;> linarith

theorem carried_le {η S : ℚ} (h : f.Rounds K) (hη : 0 ≤ η * S) (fits : ℕ) :
    f.carried η S fits ≤ 2 * f.capital * (η * S) := by
  have := mul_nonneg h.capital_pos.le hη
  unfold carried; split <;> linarith

/-- Reserves that miss at most the part `η` of others still back their curve, up to that part's worth. -/
theorem short {η S x y x' y' : ℚ} (h : f.Rounds K) (hT : (T : ℚ) ≤ S) (hη : 0 ≤ η) (hη1 : η ≤ 1) (hE : 0 ≤ E)
    (hb : K.Backed T E x y) (hx : (1 - η) * x ≤ x') (hy : (1 - η) * y ≤ y') :
    K.Backed T (E + 2 * f.capital * (η * S)) x' y' := by
  intro q hq
  have h1 := hb.part (sub_nonneg.2 hη1) hx hy q hq
  have h2 := mul_le_mul_of_nonneg_right (mul_le_of_le_one_left hE (show 1 - η ≤ 1 by linarith)) hq.le
  have h3 := mul_le_mul_of_nonneg_left (h.worth_le hq) (mul_nonneg hη (Nat.cast_nonneg T))
  have h4 := mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_left hT hη)
    (mul_pos (mul_pos two_pos h.capital_pos) hq).le
  linarith

/-- The loss of a fit covers the errors it consists of. -/
theorem le_fitLoss (h : f.Rounds K) (hδ : 0 < δ) (ht : 0 ≤ t) :
    1 + (7 / 2 * f.errors + 3 * f.claims t + δ / 4) / f.tailShare ≤ f.fitLoss δ t := by
  have h1 := h.claims_nonneg ht
  have := div_le_div_of_nonneg_right
    (show 7 / 2 * f.errors + 3 * f.claims t + δ / 4 ≤ 7 / 2 * (f.errors + f.claims t) + δ / 2 by linarith)
    h.tail_pos.le
  unfold fitLoss; linarith

theorem fitLoss_ge (h : f.Rounds K) (hδ : 0 < δ) (ht : 0 ≤ t) :
    1 + 7 / 2 * (f.errors + f.claims t) + δ / 2 ≤ f.fitLoss δ t := by
  have h1 := h.claims_nonneg ht
  have h2 := h.two_le
  have := (le_div_iff₀ h.tail_pos).2
    (mul_le_of_le_one_right (show 0 ≤ 7 / 2 * (f.errors + f.claims t) + δ / 2 by linarith) h.tail_le_one)
  unfold fitLoss; linarith

theorem deep_mono (h : f.Rounds K) {F' e' : ℚ} (hd : f.Deep δ F e) (hF : F ≤ F') (he : e' ≤ e) (he' : 0 ≤ e') :
    f.Deep δ F' e' := by
  obtain ⟨h1, h2, -, h3⟩ := hd
  have h4 := h.two_le
  refine ⟨h1, h2.trans_le hF, he', ?_⟩
  have h5 : (e' + 12 * f.errors + 2 * δ) ^ 2 ≤ (e + 12 * f.errors + 2 * δ) ^ 2 :=
    pow_le_pow_left₀ (by linarith) (by linarith) 2
  have h6 := mul_le_mul_of_nonneg_left (mul_le_mul_of_nonneg_right hF h.tail_pos.le) h1.le
  linarith

theorem deep_large (h : f.Rounds K) (hd : f.Deep δ F e) : 11 * (e + 12 * f.errors + 2 * δ) ≤ F * f.tailShare :=
  large_of_deep hd.1 (by have := h.two_le; linarith [hd.1, hd.2.2.1]) hd.2.2.2

/-- The reserves a curve was fitted to back it. -/
theorem backed (h : f.Rounds K) (hs : f.solve x y = some T) (hx : 0 < x) (hy : 0 < y)
    (hd : f.Deep δ T (f.claims T)) : K.Backed T (f.claims T + δ / 11) x y := by
  have h2 := h.two_le
  obtain ⟨a, b, hf⟩ := h
  obtain ⟨-, r, k, tk, -, hk, hfound⟩ := Frame.solve_found hf.order hs
  exact hfound.backed hf hx hy hk hd.1 (B := f.claims T + 12 * f.errors + 2 * δ)
    (by change f.claims T + 2 * f.errors + δ ≤ _; linarith [hd.1]) hd.2.2.2

/-- At some price they are worth no more than it, and it holds their base. -/
theorem worth (h : f.Rounds K) (hs : f.solve x y = some T) (hx : 0 < x) (hy : 0 < y)
    (hd : f.Deep δ T (f.claims T)) :
    ∃ p, 0 < p ∧ (y : ℚ) + p ^ 2 * x ≤
        (T + (1 + (7 / 2 * f.errors + 3 * f.claims T + δ / 4) / f.tailShare)) * K.V p ∧
      |T * K.X p - x| * p ≤ f.errors + 2 * f.fitLoss δ T := by
  have h2 := h.two_le
  have h3 := h.le_fitLoss hd.1 (Nat.cast_nonneg T)
  obtain ⟨a, b, hf⟩ := h
  obtain ⟨-, r, k, tk, hr, hk, hfound⟩ := Frame.solve_found hf.order hs
  obtain ⟨p, hp, h4, h5⟩ := hfound.worth hf hx hy hr hk hd.1 (B := f.claims T + 12 * f.errors + 2 * δ)
    (by change f.claims T + 3 * f.errors + δ ≤ _; linarith [hd.1]) hd.2.2.2
  change _ ≤ (T + 1 + (7 / 2 * f.errors + 3 * f.claims T + δ / 4) / f.tailShare) * K.V p at h4
  change _ ≤ f.baseError * f.upper +
    2 * (1 + (7 / 2 * f.errors + 3 * f.claims T + δ / 4) / f.tailShare) at h5
  have h6 : f.baseError * f.upper ≤ f.errors := by
    have h7 : 0 ≤ f.quoteError / f.lower := div_nonneg (by linarith [hf.errors.2.2]) hf.within.l_pos.le
    unfold errors; linarith
  exact ⟨p, hp, by rwa [← add_assoc], by linarith⟩

/-- A curve that the same reserves back is at most this much larger. -/
theorem scale_le (h : f.Rounds K) (hs : f.solve x y = some T) (hx : 0 < x) (hy : 0 < y)
    (hd : f.Deep δ T (f.claims T)) (hE : 0 ≤ E) (hb : K.Backed t E x y) :
    t ≤ T + 1 + (7 / 2 * f.errors + 3 * f.claims T + δ / 4 + E / 2) / f.tailShare := by
  have h2 := h.two_le
  obtain ⟨a, b, hf⟩ := h
  obtain ⟨-, r, k, tk, hr, hk, hfound⟩ := Frame.solve_found hf.order hs
  exact hfound.scale_le hf hx hy hr hk hd.1 (B := f.claims T + 12 * f.errors + 2 * δ)
    (by change f.claims T + 3 * f.errors + δ ≤ _; linarith [hd.1]) hd.2.2.2 hE hb

/-- One swap from any reserves that back the curve. -/
theorem swap (h : f.Rounds K) (hT : f.Accepts T) (hq : Quoted (f.geometry T) x y x' y') (hd : f.Deep δ T e)
    (hE : |E| ≤ e) (hb : K.Backed T E x y) : K.Backed T (E + f.swapLoss δ) x' y' := by
  have h1 := h.deep_large hd
  have h2 := h.two_le
  have h3 : ∀ p, 0 < p → 2 * f.tailShare * p ≤ K.V p := fun p hp => h.le_worth hp
  have h4 : E < 2 * (T * f.tailShare) := by linarith [le_abs_self E, hd.1, hd.2.2.1]
  have hx : 0 < x := by exact_mod_cast hb.base_pos h3 hd.2.1 h4
  have hy : 0 < y := by exact_mod_cast hb.quote_pos h3 hd.2.1 h4
  obtain ⟨xm, ym, hxm, hym, hwalk⟩ := hq.walk
  obtain ⟨a, b, hf⟩ := h
  have h5 := (hf.rounded T hT).backed (B := e + 12 * f.errors + 2 * δ) hf.valid hf.strong hf.within hd.2.1
    hf.tail_pos (by linarith [hf.errors.2.1]) (by linarith [hf.errors.2.2]) hf.regions hf.tail_le hx hy hE hb
    hd.1 le_rfl hd.2.2.2 hwalk
  exact h5.mono le_rfl (by exact_mod_cast hxm) (by exact_mod_cast hym)

/-- A compounded fee, exchanged with the vaults where a quote ended. -/
theorem compounded (h : f.Rounds K) (hT : f.Accepts T) (hc : Compounded (f.geometry T) f.tailShare x y x' y')
    (hd : f.Deep δ T e) (hE0 : 0 ≤ E) (hE : E ≤ e + δ / 11) (hb : K.Backed T E x y) :
    K.Backed T (E + 3 / 11 * δ) x' y' := by
  have h1 := h.deep_large hd
  have h2 := h.two_le
  have h3 : ∀ p, 0 < p → 2 * f.tailShare * p ≤ K.V p := fun p hp => h.le_worth hp
  have h4 : E < 2 * (T * f.tailShare) := by linarith [hd.1, hd.2.2.1]
  have hx : 0 < x := by exact_mod_cast hb.base_pos h3 hd.2.1 h4
  obtain ⟨a, b, hf⟩ := h
  exact (hf.rounded T hT).compounded (B := e + 12 * f.errors + 2 * δ) hf.valid hf.strong hf.within hd.2.1
    hf.tail_pos (by linarith [hf.errors.2.1]) (by linarith [hf.errors.2.2]) hf.tail_le hf.whole hx hE0 hE hb
    hd.1 (by change e + δ / 11 + 5 * f.errors + δ ≤ _; linarith [hd.1]) hd.2.2.2 hc

end Frame.Rounds

/-! ## Curves the program builds -/

/-- The scale of a curve: `tail_liquidity + concentrated_liquidity`. -/
def Curve.scale (c : Curve) : ℕ := c.tail + c.layers

theorem rebuild_pos {p : Parameters} {center x y : ℕ} {c : Curve} (h : rebuild p center x y = some c) :
    p.Valid ∧ 0 < x ∧ 0 < y := by
  unfold rebuild at h
  split at h
  · cases h
  · rename_i hn
    push Not at hn
    exact ⟨hn.1, Nat.pos_of_ne_zero hn.2.1, Nat.pos_of_ne_zero hn.2.2⟩

theorem Parameters.Valid.share_lt {p : Parameters} (hp : p.Valid) (ha : p.amplification ≠ shareScale) :
    p.share < shareScale := by
  unfold Parameters.Valid at hp
  rw [ite_eq_right ha] at hp
  have h1 := hp.2.2.2.1
  have : 0 < shareScale / 10000 := by unfold shareScale; norm_num
  omega

/-- With layers, a rebuilt curve is the solver's result. -/
theorem rebuild_layers {p : Parameters} {center x y : ℕ} {c : Curve} (ha : p.amplification ≠ shareScale)
    (h : rebuild p center x y = some c) :
    (p.frame center).solve x y = some c.scale ∧ c.geometry = (p.frame center).geometry c.scale := by
  have hs := (rebuild_pos h).1.share_lt ha
  unfold rebuild at h
  split at h
  · cases h
  dsimp only at h
  obtain ⟨t, ht, h⟩ := Option.map_eq_some_iff.1 h
  subst h
  have hle : (p.frame center).layers t ≤ t := Frame.layers_le hs
  have e : Curve.scale ⟨p.frame center, t - (p.frame center).layers t, (p.frame center).layers t,
      (p.frame center).geometry t⟩ = t := Nat.sub_add_cancel hle
  rw [e]
  exact ⟨ht, rfl⟩

/-- Without layers it is one constant product, and the scale is its root. -/
theorem rebuild_plain {p : Parameters} {center x y : ℕ} {c : Curve} (ha : p.amplification = shareScale)
    (h : rebuild p center x y = some c) : c.scale = Nat.sqrt (x * y) ∧ ∃ l, c.geometry = .cpmm l := by
  unfold rebuild at h
  split at h
  · cases h
  cases h
  exact ⟨rfl, _, rfl⟩

section

variable {p : Parameters} {center x y : ℕ} {c : Curve}

/-- A market whose program built a curve rounds a real one. -/
theorem rebuild_rounds (ha : p.amplification ≠ shareScale) (h : rebuild p center x y = some c) :
    ∃ K, (p.frame center).Rounds K := by
  obtain ⟨hs, -⟩ := rebuild_layers ha h
  refine Frame.rounds (t := shapeScale) ((rebuild_pos h).1.share_lt ha) ?_
  unfold Frame.solve at hs
  split at hs
  · assumption
  · cases hs

theorem rebuild_accepts {K : Shape} (hK : (p.frame center).Rounds K) (ha : p.amplification ≠ shareScale)
    (h : rebuild p center x y = some c) : (p.frame center).Accepts c.scale := by
  obtain ⟨a, b, hf⟩ := hK
  obtain ⟨-, r, k, tk, -, -, hfound⟩ := Frame.solve_found hf.order (rebuild_layers ha h).1
  exact hfound.accepts

end

/-! ## Without layers -/

/-- The product of the reserves never falls. -/
theorem Quoted.product {l x y x' y' : ℕ} (h : Quoted (.cpmm l) x y x' y') : x * y ≤ x' * y' := by
  obtain ⟨xm, ym, h1, h2, h⟩ := h.walk
  refine le_trans ?_ (Nat.mul_le_mul h1 h2)
  have key : ∀ {g : Directed}, g.bounds = [] → (∀ i, g.offsets i = (0, 0)) →
      ∀ {a b a' b' j : ℕ}, g.Walk a b a' b' j → a * b ≤ a' * b' := by
    intro g hb ho a b a' b' j hw
    cases hw with
    | last hm =>
      have := hm.product
      rw [ho] at this
      simp only [sub_zero] at this
      exact_mod_cast this
    | cross hm hbound _ => rw [hb] at hbound; cases hbound
  have hclaim : ∀ i, (Geometry.cpmm l).claim i = (0, 0) := by
    intro i
    unfold Geometry.claim Geometry.cpmm
    rcases i with _ | i <;> rfl
  rcases h with ⟨j, h⟩ | ⟨j, h⟩
  · exact key (g := (Geometry.cpmm l).baseIn) rfl hclaim h
  · have := key (g := (Geometry.cpmm l).quoteIn) rfl
      (fun i => by change ((Geometry.cpmm l).claim _).swap = _; rw [hclaim]; rfl) h
    rwa [Nat.mul_comm, Nat.mul_comm xm]

/-! ## A kept curve -/

/-- `n` swaps in a row on one curve. -/
def Series (g : Geometry) (n : ℕ) (x y : ℕ → ℕ) : Prop :=
  ∀ i, i < n → Quoted g (x i) (y i) (x (i + 1)) (y (i + 1))

section

variable {p : Parameters} {center n : ℕ} {x y : ℕ → ℕ} {c now : Curve} {δ F e : ℚ}

/-- **Swaps on a kept curve.** At the price `q²` the pool starts from, its reserves are worth what they
were, less at most `swapLoss` per swap. The program fitted the curve `c` some time ago, at the reserves
`(xf, yf)`. A fit to the present reserves would give `now`, and `e` is how far the two scales are apart.
The second bound ties that price to the pool: it is `y / x` up to the shape of the curve. -/
theorem Series.value_kept {xf yf : ℕ} (hc : rebuild p center xf yf = some c)
    (hnow : rebuild p center (x 0) (y 0) = some now) (ha : p.amplification ≠ shareScale)
    (h : Series c.geometry n x y) (he : |(now.scale : ℚ) - c.scale| ≤ e) (hF : F ≤ c.scale)
    (hF' : F ≤ now.scale)
    (hdeep : (p.frame center).Deep δ F
      (6 * (e + (p.frame center).fitLoss δ now.scale) + n * (p.frame center).swapLoss δ)) :
    ∃ q : ℚ, 0 < q ∧ (y 0 : ℚ) + q ^ 2 * x 0 ≤
        y n + q ^ 2 * x n + (n * (p.frame center).swapLoss δ + δ / 11) * q ∧
      (y 0 : ℚ) + q ^ 2 * x 0 ≤
        2 * (p.frame center).capital * (now.scale + (p.frame center).fitLoss δ now.scale) * q := by
  obtain ⟨K, hK⟩ := rebuild_rounds ha hc
  have hacc := rebuild_accepts hK ha hc
  obtain ⟨-, hg⟩ := rebuild_layers ha hc
  obtain ⟨hs, -⟩ := rebuild_layers ha hnow
  obtain ⟨-, hx, hy⟩ := rebuild_pos hnow
  rw [hg] at h
  generalize p.frame center = f at *
  generalize c.scale = T at *
  generalize now.scale = T' at *
  have hδ := hdeep.1
  have hT : (0 : ℚ) < T := hdeep.2.1.trans_le hF
  have he0 : 0 ≤ e := (abs_nonneg _).trans he
  have h2 := hK.two_le
  have hcl := hK.claims_nonneg (Nat.cast_nonneg T')
  have hfit := hK.fitLoss_ge hδ (Nat.cast_nonneg T')
  have hle := hK.le_fitLoss hδ (Nat.cast_nonneg T')
  have hsw := hK.swapLoss_pos hδ
  have hτ := hK.tail_pos
  have hn0 : 0 ≤ (n : ℚ) * f.swapLoss δ := by positivity
  have hd := hK.deep_mono hdeep hF' (e' := f.claims T') (by linarith) hcl
  obtain ⟨q, hq, hworth, hbase⟩ := hK.worth hs hx hy hd
  have hback := hK.backed hs hx hy hd q hq
  obtain ⟨h3, h4⟩ := abs_le.1 he
  have hV0 := hK.le_worth hq
  have hV1 : K.V q ≤ 2 * q :=
    (hK.worth_le hq).trans (by linarith [mul_le_mul_of_nonneg_right hK.capital_le_one hq.le])
  have hVpos : 0 < K.V q := lt_of_lt_of_le (by positivity) hV0
  have hworth := hworth.trans (mul_le_mul_of_nonneg_right (add_le_add_right hle _) hVpos.le)
  have hprice := hworth.trans (mul_le_mul_of_nonneg_left (hK.worth_le hq)
    (show 0 ≤ (T' : ℚ) + f.fitLoss δ T' by have := Nat.cast_nonneg (α := ℚ) T'; linarith))
  -- What the reserves miss of the kept curve at their own price, or have more.
  obtain ⟨E, hE⟩ : ∃ E, (T : ℚ) * K.V q = y 0 + q ^ 2 * x 0 + E * q :=
    ⟨(T * K.V q - (y 0 + q ^ 2 * x 0)) / q, by field_simp; ring⟩
  generalize f.fitLoss δ T' = W at *
  have hW : 0 ≤ e + W := by linarith
  have h5 := mul_le_mul_of_nonneg_left hV1 hW
  have h6 := mul_le_mul_of_nonneg_left hV1 he0
  have hE1 : E ≤ 2 * (e + W) := by
    refine le_of_mul_le_mul_right ?_ hq
    have h7 := mul_le_mul_of_nonneg_right (show (T : ℚ) ≤ T' + e by linarith) hVpos.le
    have h8 := mul_le_mul_of_nonneg_right (show f.claims T' + δ / 11 ≤ 2 * W by linarith) hq.le
    linarith
  have hE2 : -(2 * (e + W)) ≤ E := by
    refine le_of_mul_le_mul_right ?_ hq
    have h7 := mul_le_mul_of_nonneg_right (show (T' : ℚ) + W ≤ T + (e + W) by linarith) hVpos.le
    linarith
  have hX : |T * K.X q - x 0| * q ≤ f.errors + 2 * (e + W) := by
    have hYq : 0 ≤ K.Y q := by
      obtain ⟨a, b, hf⟩ := hK
      exact (hf.valid.Y_pos q hq).le
    have hXq : 0 ≤ K.X q := by
      obtain ⟨a, b, hf⟩ := hK
      exact (hf.valid.X_pos q hq).le
    have h7 : K.X q * q ≤ 2 := by
      refine le_of_mul_le_mul_right ?_ hq
      unfold Shape.V at hV1
      linarith
    have e1 : T * K.X q - x 0 = (T' * K.X q - x 0) - (T' - T) * K.X q := by ring
    have h8 : |(T' : ℚ) - T| * (K.X q * q) ≤ e * 2 :=
      mul_le_mul he h7 (mul_nonneg hXq hq.le) he0
    rw [e1]
    refine (mul_le_mul_of_nonneg_right (abs_sub _ _) hq.le).trans ?_
    rw [abs_mul, abs_of_nonneg hXq]
    linarith
  have hlarge := hK.deep_large (hK.deep_mono hdeep hF le_rfl hdeep.2.2.1)
  have hB : 0 ≤ 6 * (e + W) + n * f.swapLoss δ + 12 * f.errors + 2 * δ := by linarith
  have hstart : K.Backed T (E + δ / 11) (x 0) (y 0) := by
    have hstrong : K.Strong f.tailShare := by
      obtain ⟨a, b, hf⟩ := hK
      exact hf.strong
    refine (Shape.Backed.of_price hstrong hT hτ hq hE.le (e := 2 * (e + W)) (m := f.errors + 2 * (e + W))
      (abs_le.2 ⟨hE2, hE1⟩) hX (by linarith)).mono ?_ le_rfl le_rfl
    have h7 : (2 * (e + W) + 2 * (f.errors + 2 * (e + W))) ^ 2 / (T * f.tailShare) ≤ δ / 11 := by
      rw [div_le_iff₀ (mul_pos hT hτ)]
      have h8 : (2 * (e + W) + 2 * (f.errors + 2 * (e + W))) ^ 2 ≤
          (6 * (e + W) + n * f.swapLoss δ + 12 * f.errors + 2 * δ) ^ 2 :=
        pow_le_pow_left₀ (by linarith) (by linarith) 2
      have h9 := mul_le_mul_of_nonneg_left (mul_le_mul_of_nonneg_right hF hτ.le) hδ.le
      linarith [hdeep.2.2.2]
    linarith
  -- Every swap adds its own loss.
  have key : ∀ i, i ≤ n → K.Backed T (E + δ / 11 + i * f.swapLoss δ) (x i) (y i) := by
    intro i
    induction i with
    | zero => intro _; simpa using hstart
    | succ i ih =>
      intro hi
      have h7 : ((i : ℚ) + 1) * f.swapLoss δ ≤ n * f.swapLoss δ :=
        mul_le_mul_of_nonneg_right (by exact_mod_cast hi) hsw.le
      have h8 : 0 ≤ (i : ℚ) * f.swapLoss δ := by positivity
      have h9 : δ ≤ f.swapLoss δ := by unfold Frame.swapLoss; linarith
      have h10 := hK.swap hacc (h i hi) (hK.deep_mono hdeep hF le_rfl hdeep.2.2.1)
        (abs_le.2 ⟨by linarith, by linarith⟩) (ih (by omega))
      push_cast
      exact h10.mono (by linarith) le_rfl le_rfl
  refine ⟨q, hq, ?_, by linarith⟩
  have := key n le_rfl q hq
  linarith

/-- One swap, at the price the pool had before it. -/
theorem Quoted.value_kept {xf yf x y x' y' : ℕ} (hc : rebuild p center xf yf = some c)
    (hnow : rebuild p center x y = some now) (ha : p.amplification ≠ shareScale)
    (h : Quoted c.geometry x y x' y') (he : |(now.scale : ℚ) - c.scale| ≤ e) (hF : F ≤ c.scale)
    (hF' : F ≤ now.scale)
    (hdeep : (p.frame center).Deep δ F
      (6 * (e + (p.frame center).fitLoss δ now.scale) + (p.frame center).swapLoss δ)) :
    ∃ q : ℚ, 0 < q ∧ (y : ℚ) + q ^ 2 * x ≤ y' + q ^ 2 * x' + ((p.frame center).swapLoss δ + δ / 11) * q ∧
      (y : ℚ) + q ^ 2 * x ≤
        2 * (p.frame center).capital * (now.scale + (p.frame center).fitLoss δ now.scale) * q := by
  obtain ⟨q, hq, h1, h2⟩ := Series.value_kept (n := 1) (x := fun i => if i = 0 then x else x')
    (y := fun i => if i = 0 then y else y') hc (by simpa using hnow) ha
    (fun i hi => by obtain rfl : i = 0 := by omega
                    simpa using h) he hF hF' (by simpa using hdeep)
  exact ⟨q, hq, by simpa using h1, by simpa using h2⟩

/-- A pool that holds at least the part `ρ` of another's reserves holds that part of its scale, less one fit. -/
theorem scale_part {x y x' y' : ℕ} {c' : Curve} {ρ S : ℚ} (h : rebuild p center x y = some c)
    (h' : rebuild p center x' y' = some c') (ha : p.amplification ≠ shareScale) (hρ : 0 ≤ ρ)
    (hx : ρ * x ≤ x') (hy : ρ * y ≤ y') (hF : F ≤ c.scale) (hF' : F ≤ c'.scale) (hS : (c.scale : ℚ) ≤ S)
    (hS' : (c'.scale : ℚ) ≤ S) (hρS : ρ * c.scale ≤ S)
    (hdeep : (p.frame center).Deep δ F ((p.frame center).claims S)) :
    ρ * c.scale ≤ c'.scale + (p.frame center).fitLoss ((1 + ρ) * δ) S := by
  obtain ⟨K, hK⟩ := rebuild_rounds ha h
  obtain ⟨hs, -⟩ := rebuild_layers ha h
  obtain ⟨hs', -⟩ := rebuild_layers ha h'
  obtain ⟨-, hx0, hy0⟩ := rebuild_pos h
  obtain ⟨-, hx0', hy0'⟩ := rebuild_pos h'
  generalize p.frame center = f at *
  generalize c.scale = T at *
  generalize c'.scale = T' at *
  have hδ := hdeep.1
  have hT : (0 : ℚ) ≤ T := Nat.cast_nonneg T
  have hc := hK.claims_nonneg hT
  have hc' := hK.claims_nonneg (Nat.cast_nonneg T')
  have h1 := hK.claims_mono hS'
  have h2 := hK.claims_mono hρS
  have e : f.claims (ρ * T) = ρ * f.claims T := by unfold Frame.claims claimLoss; ring
  have h3 := hK.scale_le hs' hx0' hy0' (hK.deep_mono hdeep hF' h1 hc') (by positivity)
    ((hK.backed hs hx0 hy0 (hK.deep_mono hdeep hF (hK.claims_mono hS) hc)).part hρ hx hy)
  have h4 : 0 ≤ ρ * δ := by positivity
  have h5 := div_le_div_of_nonneg_right (show 7 / 2 * f.errors + 3 * f.claims T' + δ / 4 +
      ρ * (f.claims T + δ / 11) / 2 ≤ 7 / 2 * (f.errors + f.claims S) + (1 + ρ) * δ / 2 by linarith)
    hK.tail_pos.le
  unfold Frame.fitLoss
  linarith

end

/-! ## Kept and fitted curves -/

/-- A pool between swaps: its reserves and the curve the next swap is quoted on, with the number of
swaps that curve has quoted and the fits since the start. -/
structure State where
  base : ℕ
  quote : ℕ
  curve : Curve
  age : ℕ
  fits : ℕ

/-- A swap on the pool's curve, which the program keeps. The pool holds at least the part `1 - η` of what the
quote leaves. -/
def State.Kept (η : ℚ) (a b : State) : Prop :=
  (∃ x y : ℕ, Quoted a.curve.geometry a.base a.quote x y ∧ (1 - η) * x ≤ b.base ∧ (1 - η) * y ≤ b.quote) ∧
    b.curve = a.curve ∧ b.age = a.age + 1 ∧ b.fits = a.fits

/-- A swap on the pool's curve, after which the program fits a new one. The quote ends at `(x, y)`, and a
compounded fee makes `(xc, yc)` of it. The fit is at a point that holds at least the part `1 - η` of that, and
the pool holds at least the part `1 - η` of the point. -/
def State.Fitted (p : Parameters) (center : ℕ) (η : ℚ) (a b : State) : Prop :=
  (∃ x y xc yc x' y' : ℕ, Quoted a.curve.geometry a.base a.quote x y ∧
    Compounded a.curve.geometry (p.frame center).tailShare x y xc yc ∧ (1 - η) * xc ≤ x' ∧ (1 - η) * yc ≤ y' ∧
    rebuild p center x' y' = some b.curve ∧ (1 - η) * x' ≤ b.base ∧ (1 - η) * y' ≤ b.quote) ∧
    b.age = 0 ∧ b.fits = a.fits + 1

/-- A pool around `n` swaps, from a fit on. -/
structure History (p : Parameters) (center : ℕ) (η : ℚ) (n : ℕ) (s : ℕ → State) : Prop where
  start : rebuild p center (s 0).base (s 0).quote = some (s 0).curve
  fresh : (s 0).age = 0 ∧ (s 0).fits = 0
  step : ∀ i, i < n → (s i).Kept η (s (i + 1)) ∨ (s i).Fitted p center η (s (i + 1))

theorem History.prefix {p : Parameters} {center n m : ℕ} {η : ℚ} {s : ℕ → State}
    (h : History p center η n s) (hm : m ≤ n) : History p center η m s :=
  ⟨h.start, h.fresh, fun i hi => h.step i (hi.trans_le hm)⟩

/-- Limits a history stays in: scales between `F` and `S`, and at most `N` swaps on one curve. The smallest
scale is large against what `N` swaps can leave missing. -/
structure History.Within (p : Parameters) (center n : ℕ) (s : ℕ → State) (N : ℕ) (δ η F S : ℚ) : Prop where
  low : ∀ i, i ≤ n → F ≤ (s i).curve.scale
  high : ∀ i, i ≤ n → ((s i).curve.scale : ℚ) ≤ S
  age : ∀ i, i < n → (s i).age < N
  deep : (p.frame center).Deep δ F ((p.frame center).claims S + N * (p.frame center).settledLoss δ η S)

theorem History.Within.prefix {p : Parameters} {center n m N : ℕ} {s : ℕ → State} {δ η F S : ℚ}
    (h : History.Within p center n s N δ η F S) (hm : m ≤ n) : History.Within p center m s N δ η F S :=
  ⟨fun i hi => h.low i (hi.trans hm), fun i hi => h.high i (hi.trans hm), fun i hi => h.age i (hi.trans_le hm),
    h.deep⟩

section

variable {p : Parameters} {center n N : ℕ} {η δ F S : ℚ} {s : ℕ → State}

/-- The curve in use came out of a fit. -/
theorem History.built (h : History p center η n s) : ∃ x y, rebuild p center x y = some (s n).curve := by
  induction n with
  | zero => exact ⟨_, _, h.start⟩
  | succ n ih =>
    obtain ⟨x, y, h1⟩ := ih (h.prefix (Nat.le_succ n))
    rcases h.step n (Nat.lt_succ_self n) with ⟨-, h2, -⟩ | ⟨⟨-, -, -, -, x', y', -, -, -, -, h2, -⟩, -⟩
    · exact ⟨x, y, by rw [h2]; exact h1⟩
    · exact ⟨x', y', h2⟩

/-- One step's errors over the tail's share. -/
theorem History.fit_step {τ A B C z σ t : ℚ} (hτ : 0 < τ) (h : A + t * τ + z / 2 ≤ B + C / 2 + σ / 2) :
    A / τ + t + z / (2 * τ) ≤ B / τ + C / (2 * τ) + σ / (2 * τ) := by
  have h1 := div_le_div_of_nonneg_right h hτ.le
  have e1 : (A + t * τ + z / 2) / τ = A / τ + t + z / (2 * τ) := by field_simp
  have e2 : (B + C / 2 + σ / 2) / τ = B / τ + C / (2 * τ) + σ / (2 * τ) := by field_simp
  rwa [e1, e2] at h1

/-- What holds after every swap: the reserves back the curve in use, up to the swaps on it, and its scale is
the first one's less what fits and swaps lose. -/
theorem History.invariant {K : Shape} (hK : (p.frame center).Rounds K) (h : History p center η n s)
    (hb : History.Within p center n s N δ η F S) (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) (hη1 : η ≤ 1) :
    K.Backed (s n).curve.scale ((p.frame center).claims S + δ / 11 +
        ((p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S))
        (s n).base (s n).quote ∧
      ((s 0).curve.scale : ℚ) + ((p.frame center).carried η S (s n).fits +
          (s n).age * (p.frame center).settledLoss δ η S) / (2 * (p.frame center).tailShare) ≤
        (s n).curve.scale + (p.frame center).loss δ η S (s n).fits n := by
  have hδ := hb.deep.1
  have h2 := hK.two_le
  have hτ := hK.tail_pos
  have hS : 0 ≤ S := (Nat.cast_nonneg _).trans (hb.high 0 (Nat.zero_le n))
  have hηS : 0 ≤ η * S := mul_nonneg hη hS
  have hw := hK.swapLoss_pos hδ
  have hc := hK.claims_nonneg hS
  have h0 := sub_nonneg.2 hη1
  have hz : 0 ≤ 2 * (p.frame center).capital * (η * S) := by have := hK.capital_pos; positivity
  have hσ : (p.frame center).settledLoss δ η S =
      (p.frame center).swapLoss δ + 2 * (2 * (p.frame center).capital * (η * S)) := by
    unfold Frame.settledLoss; ring
  have hσ0 : 0 < (p.frame center).settledLoss δ η S := by linarith
  have hδw : δ ≤ (p.frame center).swapLoss δ := by unfold Frame.swapLoss; linarith
  induction n with
  | zero =>
    obtain ⟨hs, -⟩ := rebuild_layers ha h.start
    obtain ⟨-, hx, hy⟩ := rebuild_pos h.start
    have h3 := hK.claims_mono (hb.high 0 le_rfl)
    have h4 := hK.claims_nonneg (Nat.cast_nonneg (s 0).curve.scale)
    have h6 : 0 ≤ (N : ℚ) * (p.frame center).settledLoss δ η S := by positivity
    refine ⟨(hK.backed hs hx hy (hK.deep_mono hb.deep (hb.low 0 le_rfl) (by linarith) h4)).mono ?_ le_rfl le_rfl,
      ?_⟩
    · rw [h.fresh.1, h.fresh.2]; unfold Frame.carried; push_cast; linarith
    · rw [h.fresh.1, h.fresh.2]; unfold Frame.loss Frame.carried; simp
  | succ n ih =>
    obtain ⟨h3, h4⟩ := ih (h.prefix (Nat.le_succ n)) (hb.prefix (Nat.le_succ n))
    obtain ⟨xf, yf, hbuilt⟩ := (h.prefix (Nat.le_succ n)).built
    have hacc := rebuild_accepts hK ha hbuilt
    obtain ⟨-, hg⟩ := rebuild_layers ha hbuilt
    have hlow := hb.low n (Nat.le_succ n)
    have hhigh := hb.high n (Nat.le_succ n)
    have hage : ((s n).age : ℚ) + 1 ≤ N := by exact_mod_cast hb.age n (Nat.lt_succ_self n)
    have h6 := mul_le_mul_of_nonneg_right hage hσ0.le
    have h7 : 0 ≤ ((s n).age : ℚ) * (p.frame center).settledLoss δ η S := by positivity
    have h8 := hK.carried_nonneg hηS (s n).fits
    have h9 := hK.carried_le hηS (s n).fits
    have hdeep := hK.deep_mono hb.deep hlow le_rfl hb.deep.2.2.1
    -- The quote, whatever the program does with its curve.
    have hquote : ∀ {x y : ℕ}, Quoted (s n).curve.geometry (s n).base (s n).quote x y →
        K.Backed (s n).curve.scale ((p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
          (s n).age * (p.frame center).settledLoss δ η S) + (p.frame center).swapLoss δ) x y := by
      intro x y hq
      rw [hg] at hq
      exact hK.swap hacc hq hdeep (abs_le.2 ⟨by linarith, by linarith⟩) h3
    have hloss : ∀ k : ℕ, (p.frame center).loss δ η S k (n + 1) = (p.frame center).loss δ η S k n +
        (p.frame center).settledLoss δ η S / (2 * (p.frame center).tailShare) := by
      intro k; unfold Frame.loss; push_cast; ring
    rcases h.step n (Nat.lt_succ_self n) with ⟨⟨x, y, hq, hx, hy⟩, hcurve, hage', hfits⟩ |
      ⟨⟨x, y, xc, yc, x', y', hq, hcomp, hx, hy, hfit, hx', hy'⟩, hage', hfits⟩
    · rw [hcurve, hage', hfits, hloss]
      push_cast
      refine ⟨(hK.short hhigh hη hη1 (by linarith) (hquote hq) hx hy).mono (by linarith) le_rfl le_rfl, ?_⟩
      rw [add_one_mul, ← add_assoc ((p.frame center).carried η S (s n).fits), add_div]
      linarith
    · obtain ⟨hs, -⟩ := rebuild_layers ha hfit
      obtain ⟨-, hx0, hy0⟩ := rebuild_pos hfit
      have hlow' := hb.low (n + 1) le_rfl
      have hhigh' := hb.high (n + 1) le_rfl
      have h10 := hK.claims_mono hhigh'
      have h11 := hK.claims_nonneg (Nat.cast_nonneg (s (n + 1)).curve.scale)
      have h12 : 0 ≤ (N : ℚ) * (p.frame center).settledLoss δ η S := by positivity
      have hd := hK.deep_mono hb.deep hlow' (e' := (p.frame center).claims (s (n + 1)).curve.scale)
        (by linarith) h11
      rw [hg] at hcomp
      have h13 := hK.compounded hacc hcomp hdeep (by linarith) (by linarith) (hquote hq)
      have hcar : (p.frame center).carried η S ((s n).fits + 1) = 2 * (p.frame center).capital * (η * S) := rfl
      rw [hage', hfits, hcar, hloss]
      constructor
      · push_cast
        exact (hK.short hhigh' hη hη1 (by linarith) (hK.backed hs hx0 hy0 hd) hx' hy').mono (by linarith) le_rfl
          le_rfl
      · have hE : 0 ≤ (p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
            (s n).age * (p.frame center).settledLoss δ η S) + (p.frame center).swapLoss δ + 3 / 11 * δ := by linarith
        have h14 := hK.scale_le hs hx0 hy0 hd (mul_nonneg h0 hE) (h13.part h0 hx hy)
        have h15 := mul_le_of_le_one_left hE (show 1 - η ≤ 1 by linarith)
        have h16 := mul_le_mul_of_nonneg_left hhigh hη
        have h17 := mul_le_mul_of_nonneg_left hK.tail_le_capital hηS
        have h18 : (7 / 2 * (p.frame center).errors + 3 * (p.frame center).claims (s (n + 1)).curve.scale + δ / 4 +
              (1 - η) * ((p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
                (s n).age * (p.frame center).settledLoss δ η S) + (p.frame center).swapLoss δ + 3 / 11 * δ) / 2) /
              (p.frame center).tailShare + η * S +
              2 * (p.frame center).capital * (η * S) / (2 * (p.frame center).tailShare) ≤
            (7 / 2 * ((p.frame center).errors + (p.frame center).claims S) + δ / 2) / (p.frame center).tailShare +
              ((p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S) /
                (2 * (p.frame center).tailShare) +
              (p.frame center).settledLoss δ η S / (2 * (p.frame center).tailShare) := by
          exact History.fit_step hτ (by linarith)
        have hloss' : (p.frame center).loss δ η S ((s n).fits + 1) n =
            (p.frame center).loss δ η S (s n).fits n + (p.frame center).fitLoss δ S := by
          unfold Frame.loss; push_cast; ring
        have hfit' : (p.frame center).fitLoss δ S = 1 + (7 / 2 * ((p.frame center).errors +
            (p.frame center).claims S) + δ / 2) / (p.frame center).tailShare := rfl
        rw [hloss', hfit']
        push_cast
        rw [zero_mul, add_zero]
        linarith

theorem History.span_nonneg (_ : History p center η n s) (hb : History.Within p center n s N δ η F S)
    (hη : 0 ≤ η) : 0 ≤ η * S :=
  mul_nonneg hη ((Nat.cast_nonneg _).trans (hb.high 0 (Nat.zero_le n)))

/-- The invariant of the curve falls by at most `loss`. -/
theorem History.scale_kept (h : History p center η n s) (hb : History.Within p center n s N δ η F S)
    (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) (hη1 : η ≤ 1) :
    ((s 0).curve.scale : ℚ) ≤ (s n).curve.scale + (p.frame center).loss δ η S (s n).fits n := by
  obtain ⟨K, hK⟩ := rebuild_rounds ha h.start
  have h1 := (h.invariant hK hb ha hη hη1).2
  have h2 := (hK.swapLoss_pos hb.deep.1).trans_le (hK.swapLoss_le (h.span_nonneg hb hη))
  have h3 := hK.tail_pos
  have h4 := hK.carried_nonneg (h.span_nonneg hb hη) (s n).fits
  have : 0 ≤ ((p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S) /
      (2 * (p.frame center).tailShare) := by positivity
  linarith

/-- The bounds are losses, never gains. -/
theorem History.loss_nonneg (h : History p center η n s) (hb : History.Within p center n s N δ η F S)
    (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) :
    0 < (p.frame center).capital ∧ 0 < (p.frame center).fitLoss δ S ∧
      ∀ fits swaps, 0 ≤ (p.frame center).loss δ η S fits swaps := by
  obtain ⟨K, hK⟩ := rebuild_rounds ha h.start
  have hS : 0 ≤ S := (Nat.cast_nonneg _).trans (hb.high 0 (Nat.zero_le n))
  have h1 := hK.fitLoss_ge hb.deep.1 hS
  have h2 := hK.claims_nonneg hS
  have h3 := hK.two_le
  have h4 := (hK.swapLoss_pos hb.deep.1).trans_le (hK.swapLoss_le (h.span_nonneg hb hη))
  have h5 := hK.tail_pos
  have h6 : 0 < (p.frame center).fitLoss δ S := by linarith [hb.deep.1]
  refine ⟨hK.capital_pos, h6, fun fits swaps => ?_⟩
  unfold Frame.loss
  positivity

/-- At the price `q²` the pool started from, its reserves keep their value up to the loss of the fits and
swaps, with one more fit for the start. The second bound ties that price to the pool: it is `y / x` up to
the shape of the curve. -/
theorem History.value_kept (h : History p center η n s) (hb : History.Within p center n s N δ η F S)
    (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) (hη1 : η ≤ 1) :
    ∃ q : ℚ, 0 < q ∧
      ((s 0).quote : ℚ) + q ^ 2 * (s 0).base ≤ (s n).quote + q ^ 2 * (s n).base +
        2 * (p.frame center).capital * (p.frame center).loss δ η S ((s n).fits + 1) n * q ∧
      ((s 0).quote : ℚ) + q ^ 2 * (s 0).base ≤
        2 * (p.frame center).capital * ((s 0).curve.scale + (p.frame center).fitLoss δ S) * q := by
  obtain ⟨K, hK⟩ := rebuild_rounds ha h.start
  obtain ⟨h1, h2⟩ := h.invariant hK hb ha hη hη1
  have hL := (h.loss_nonneg hb ha hη).2.2 ((s n).fits + 1) n
  obtain ⟨hs, -⟩ := rebuild_layers ha h.start
  obtain ⟨-, hx, hy⟩ := rebuild_pos h.start
  have hδ := hb.deep.1
  have hτ := hK.tail_pos
  have hsw := (hK.swapLoss_pos hδ).trans_le (hK.swapLoss_le (h.span_nonneg hb hη))
  have hlow := hb.low 0 (Nat.zero_le n)
  have hhigh := hb.high 0 (Nat.zero_le n)
  have hT0 : (0 : ℚ) ≤ (s 0).curve.scale := Nat.cast_nonneg _
  have hS : 0 ≤ S := hT0.trans hhigh
  have h3 := hK.claims_mono hhigh
  have h4 := hK.claims_nonneg hT0
  have h5 : 0 ≤ (N : ℚ) * (p.frame center).settledLoss δ η S := by positivity
  obtain ⟨q, hq, h6, -⟩ := hK.worth hs hx hy (hK.deep_mono hb.deep hlow (by linarith) h4)
  have h7 := h1 q hq
  have hV0 := hK.le_worth hq
  have hV1 := hK.worth_le hq
  have hV : 0 < K.V q := lt_of_lt_of_le (by positivity) hV0
  have hfit0 := hK.fitLoss_ge hδ hS
  have hle := hK.le_fitLoss hδ hS
  have h8 := hK.claims_nonneg hS
  have h9 := hK.two_le
  have hcar := hK.carried_nonneg (h.span_nonneg hb hη) (s n).fits
  have hloss : (p.frame center).loss δ η S ((s n).fits + 1) n =
      (p.frame center).loss δ η S (s n).fits n + (p.frame center).fitLoss δ S := by
    unfold Frame.loss; push_cast; ring
  -- The start's own rounding and the last curve's shortfall make one more fit.
  have h10 : (7 / 2 * (p.frame center).errors + 3 * (p.frame center).claims (s 0).curve.scale + δ / 4) /
        (p.frame center).tailShare +
      ((p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
        (s n).age * (p.frame center).settledLoss δ η S)) / (2 * (p.frame center).tailShare) ≤
      (p.frame center).fitLoss δ S - 1 + ((p.frame center).carried η S (s n).fits +
        (s n).age * (p.frame center).settledLoss δ η S) / (2 * (p.frame center).tailShare) := by
    have h11 := div_le_div_of_nonneg_right (show 7 / 2 * (p.frame center).errors +
        3 * (p.frame center).claims (s 0).curve.scale + δ / 4 + ((p.frame center).claims S + δ / 11) / 2 ≤
        7 / 2 * ((p.frame center).errors + (p.frame center).claims S) + δ / 2 by linarith) hτ.le
    have e1 : ((p.frame center).claims S + δ / 11) / (2 * (p.frame center).tailShare) =
        ((p.frame center).claims S + δ / 11) / 2 / (p.frame center).tailShare := by rw [div_div]
    rw [add_div] at h11
    rw [add_div ((p.frame center).claims S + δ / 11), e1]
    unfold Frame.fitLoss
    linarith
  have h5' : 0 ≤ (p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S := by
    positivity
  have h11 : ((p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
      (s n).age * (p.frame center).settledLoss δ η S)) * q ≤
      ((p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
        (s n).age * (p.frame center).settledLoss δ η S)) / (2 * (p.frame center).tailShare) * K.V q := by
    rw [div_mul_eq_mul_div, le_div_iff₀ (by positivity)]
    have := mul_le_mul_of_nonneg_left hV0
      (show 0 ≤ (p.frame center).claims S + δ / 11 + ((p.frame center).carried η S (s n).fits +
        (s n).age * (p.frame center).settledLoss δ η S) by positivity)
    linarith
  have h12 : (7 / 2 * (p.frame center).errors + 3 * (p.frame center).claims (s 0).curve.scale + δ / 4) /
      (p.frame center).tailShare ≤ (p.frame center).fitLoss δ S - 1 := by
    have := div_le_div_of_nonneg_right (show 7 / 2 * (p.frame center).errors +
      3 * (p.frame center).claims (s 0).curve.scale + δ / 4 ≤
        7 / 2 * (p.frame center).errors + 3 * (p.frame center).claims S + δ / 4 by linarith) hτ.le
    linarith
  rw [hloss] at hL ⊢
  generalize (7 / 2 * (p.frame center).errors + 3 * (p.frame center).claims (s 0).curve.scale + δ / 4) /
    (p.frame center).tailShare = W at *
  generalize (p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S = A at *
  generalize (p.frame center).claims S + δ / 11 + A = E at *
  generalize E / (2 * (p.frame center).tailShare) = E' at *
  generalize A / (2 * (p.frame center).tailShare) = A' at *
  generalize (p.frame center).loss δ η S (s n).fits n = L at *
  generalize (p.frame center).fitLoss δ S = D at *
  have h13 := mul_le_mul_of_nonneg_left hV1 hL
  have h14 := mul_le_mul_of_nonneg_right (show ((s 0).curve.scale : ℚ) + (1 + W) + E' ≤
    (s n).curve.scale + (L + D) by linarith) hV.le
  refine ⟨q, hq, by linarith, ?_⟩
  have h15 := mul_le_mul_of_nonneg_right (show ((s 0).curve.scale : ℚ) + (1 + W) ≤
    (s 0).curve.scale + D by linarith) hV.le
  have h16 := mul_le_mul_of_nonneg_left hV1 (show 0 ≤ ((s 0).curve.scale : ℚ) + D by linarith)
  linarith

/-- Whoever leaves the pool with no more base than before has not taken more quote than this. -/
theorem History.quote_kept (h : History p center η n s) (hb : History.Within p center n s N δ η F S)
    (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) (hη1 : η ≤ 1) (hx : (s n).base ≤ (s 0).base) :
    (((s 0).quote : ℚ) - (s n).quote) * (s 0).base ≤
      4 * (p.frame center).capital ^ 2 * (p.frame center).loss δ η S ((s n).fits + 1) n *
        ((s 0).curve.scale + (p.frame center).fitLoss δ S) := by
  obtain ⟨hω, hD, hL⟩ := h.loss_nonneg hb ha hη
  obtain ⟨q, hq, h1, h2⟩ := h.value_kept hb ha hη hη1
  have hL := hL ((s n).fits + 1) n
  have hxq : ((s n).base : ℚ) ≤ (s 0).base := by exact_mod_cast hx
  have hy0 : (0 : ℚ) ≤ (s 0).quote := Nat.cast_nonneg _
  have hx0 : (0 : ℚ) ≤ (s 0).base := Nat.cast_nonneg _
  generalize (p.frame center).loss δ η S ((s n).fits + 1) n = L at *
  generalize (p.frame center).fitLoss δ S = D at *
  generalize (p.frame center).capital = ω at *
  have h3 := mul_le_mul_of_nonneg_left hxq (sq_nonneg q)
  have h4 : q * (s 0).base ≤ 2 * ω * ((s 0).curve.scale + D) := by
    refine le_of_mul_le_mul_right ?_ hq
    linarith
  have h5 : ((s 0).quote : ℚ) - (s n).quote ≤ 2 * ω * L * q := by linarith
  calc (((s 0).quote : ℚ) - (s n).quote) * (s 0).base ≤ 2 * ω * L * q * (s 0).base :=
        mul_le_mul_of_nonneg_right h5 hx0
    _ = 2 * ω * L * (q * (s 0).base) := by ring
    _ ≤ 2 * ω * L * (2 * ω * ((s 0).curve.scale + D)) := mul_le_mul_of_nonneg_left h4 (by positivity)
    _ = _ := by ring

/-- And with the two tokens exchanged. -/
theorem History.base_kept (h : History p center η n s) (hb : History.Within p center n s N δ η F S)
    (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) (hη1 : η ≤ 1) (hy : (s n).quote ≤ (s 0).quote) :
    (((s 0).base : ℚ) - (s n).base) * (s 0).quote ≤
      4 * (p.frame center).capital ^ 2 * (p.frame center).loss δ η S ((s n).fits + 1) n *
        ((s 0).curve.scale + (p.frame center).fitLoss δ S) := by
  obtain ⟨hω, hD, hL⟩ := h.loss_nonneg hb ha hη
  obtain ⟨q, hq, h1, h2⟩ := h.value_kept hb ha hη hη1
  have hL := hL ((s n).fits + 1) n
  have hyq : ((s n).quote : ℚ) ≤ (s 0).quote := by exact_mod_cast hy
  have hy0 : (0 : ℚ) ≤ (s 0).quote := Nat.cast_nonneg _
  have hx0 : (0 : ℚ) ≤ (s 0).base := Nat.cast_nonneg _
  have hT0 : (0 : ℚ) ≤ (s 0).curve.scale := Nat.cast_nonneg _
  generalize (p.frame center).loss δ η S ((s n).fits + 1) n = L at *
  generalize (p.frame center).fitLoss δ S = D at *
  generalize (p.frame center).capital = ω at *
  have h4 : ((s 0).quote : ℚ) ≤ 2 * ω * ((s 0).curve.scale + D) * q := by
    have : 0 ≤ q ^ 2 * (s 0).base := by positivity
    linarith
  have h5 : q * (((s 0).base : ℚ) - (s n).base) ≤ 2 * ω * L := by
    refine le_of_mul_le_mul_right ?_ hq
    linarith
  rcases le_total ((s 0).base : ℚ) (s n).base with h6 | h6
  · have h7 := mul_nonpos_of_nonpos_of_nonneg (sub_nonpos.2 h6) hy0
    have : 0 ≤ 4 * ω ^ 2 * L * ((s 0).curve.scale + D) := by positivity
    linarith
  · calc (((s 0).base : ℚ) - (s n).base) * (s 0).quote ≤
          ((s 0).base - (s n).base) * (2 * ω * ((s 0).curve.scale + D) * q) :=
          mul_le_mul_of_nonneg_left h4 (sub_nonneg.2 h6)
      _ = q * ((s 0).base - (s n).base) * (2 * ω * ((s 0).curve.scale + D)) := by ring
      _ ≤ 2 * ω * L * (2 * ω * ((s 0).curve.scale + D)) := mul_le_mul_of_nonneg_right h5 (by positivity)
      _ = _ := by ring

theorem Parameters.tailShare_le (p : Parameters) (center : ℕ) : (p.frame center).tailShare ≤ 1 := by
  have : 0 ≤ (p.frame center).sigma := Frame.sigma_nonneg
  unfold Frame.tailShare; linarith

/-- Without layers only the settlement's part can take from the product of the reserves. -/
theorem History.product_kept (h : History p center η n s) (ha : p.amplification = shareScale) (hη : 0 ≤ η)
    (hη1 : η ≤ 1) :
    (1 - η) ^ (4 * n) * ((s 0).base * (s 0).quote : ℚ) ≤ (s n).base * (s n).quote := by
  have h0 : 0 ≤ 1 - η := sub_nonneg.2 hη1
  have h1 : 1 - η ≤ 1 := by linarith
  -- What a settlement leaves of a product, and of a product it has left before.
  have hpart : ∀ {x y x' y' : ℕ}, (1 - η) * x ≤ (x' : ℚ) → (1 - η) * y ≤ (y' : ℚ) →
      (1 - η) ^ 2 * (x * y : ℚ) ≤ x' * y' := by
    intro x y x' y' hx hy
    calc (1 - η) ^ 2 * (x * y : ℚ) = (1 - η) * x * ((1 - η) * y) := by ring
      _ ≤ _ := mul_le_mul hx hy (by positivity) (Nat.cast_nonneg _)
  induction n with
  | zero => simp
  | succ n ih =>
    have h2 := ih (h.prefix (Nat.le_succ n))
    obtain ⟨xf, yf, hbuilt⟩ := (h.prefix (Nat.le_succ n)).built
    obtain ⟨-, l, hl⟩ := rebuild_plain ha hbuilt
    have h3 := mul_le_mul_of_nonneg_left h2 (pow_nonneg h0 4)
    have e : (1 - η) ^ (4 * (n + 1)) * ((s 0).base * (s 0).quote : ℚ) =
        (1 - η) ^ 4 * ((1 - η) ^ (4 * n) * ((s 0).base * (s 0).quote)) := by ring
    rw [e]
    refine h3.trans ?_
    rcases h.step n (Nat.lt_succ_self n) with ⟨⟨x, y, hq, hx, hy⟩, -⟩ |
      ⟨⟨x, y, xc, yc, x', y', hq, hcomp, hx, hy, -, hx', hy'⟩, -⟩
    · rw [hl] at hq
      have h4 : ((s n).base * (s n).quote : ℚ) ≤ x * y := by exact_mod_cast hq.product
      have h5 := mul_le_mul_of_nonneg_left h4 (pow_nonneg h0 4)
      have h6 : (1 - η) ^ 4 * (x * y : ℚ) ≤ (1 - η) ^ 2 * (x * y) :=
        mul_le_mul_of_nonneg_right (pow_le_pow_of_le_one h0 h1 (by norm_num)) (by positivity)
      exact h5.trans (h6.trans (hpart hx hy))
    · rw [hl] at hq hcomp
      have h4 : ((s n).base * (s n).quote : ℚ) ≤ xc * yc := by
        exact_mod_cast hq.product.trans (hcomp.product (p.tailShare_le center))
      have h5 := mul_le_mul_of_nonneg_left (h4) (pow_nonneg h0 4)
      have h6 := mul_le_mul_of_nonneg_left (hpart hx hy) (pow_nonneg h0 2)
      have h7 := hpart hx' hy'
      have e1 : (1 - η) ^ 4 * (xc * yc : ℚ) = (1 - η) ^ 2 * ((1 - η) ^ 2 * (xc * yc)) := by ring
      rw [e1] at h5
      exact h5.trans (h6.trans h7)

end

end Native

end Dusk
