import Dusk.Curve.Example
import Dusk.Curve.Recenter

/-!
# The curve that prices an emergency settlement

An insolvent position or vault has to be sold at once, and a trader could move the pool's price just before.
So the program doesn't sell at the pool's price. `Market::ema_liquidation_curve` takes an average price and an
average depth, builds the market's curve around that price at that scale
(`prepare_concentrated_cache_and_geometry_at_depth`), and quotes the sale from the point this curve holds at the
price. Its comment says that collateral "never executes above its health mark".

* `reference_kept`: at the reference price, what a sale leaves on this curve is worth what was there before, up
  to rounding. Without liquidity layers nothing is lost at all.
* `reference_sells_base`, `reference_sells_quote`: so a sale pays at most its input at the mark, plus that
  rounding. Fees only lower it.
* `Frame.regionAt_middle`: the start lies in the region around the center, once the depth is large against the
  rounding.

The rounding is `Frame.saleLoss`, which doesn't depend on the size of the sale. The theorems need a depth that is
large against it (`Frame.Ample`). `Example.sale_le` puts numbers on both for the README's shape.
-/

namespace Dusk

open Native

/-! ## Where a curve is at a price -/

/-- The rounding of two claims, at a price between the ends of the layers. -/
theorem claims_weigh {G H l u r : ℚ} (hG : 0 ≤ G) (hH : 0 ≤ H) (hl : 0 < l) (h1 : l ≤ r) (h2 : r ≤ u) :
    r ^ 2 * G + H ≤ (G * u + H / l) * r := by
  have h0 := hl.trans_le h1
  have a := mul_le_mul_of_nonneg_left (mul_le_mul_of_nonneg_right h2 h0.le) hG
  have b : H ≤ H / l * r := by
    rw [div_mul_eq_mul_div, le_div_iff₀ hl]; exact mul_le_mul_of_nonneg_left h1 hH
  linarith

namespace Rounded

variable {K : Shape} {T i j s x y X Y price : ℕ} {G H l u : ℚ} {g : Geometry} {b : ℕ × ℕ}

/-- What region `i` holds at the square-root price `q = s / 10^18`, with the floors of `point_at_price_e18`. It
is worth the real curve there, up to the rounding of the claims and of the two quotients. -/
theorem start (h : Rounded K T G H g) (hK : K.Valid) (hw : K.Within l u) (hG : 1 ≤ G) (hH : 1 ≤ H)
    (h0 : 0 < i) (hi : i < K.n) (hc : K.c i = 1) (hs : 0 < s) (hq : K.In i (s / sqrtScale))
    (hx : (x : ℤ) = (T * sqrtScale / s : ℕ) + (g.claim i).1)
    (hy : (y : ℤ) = (T * s / sqrtScale : ℕ) + (g.claim i).2) :
    T * K.V (s / sqrtScale) ≤ y + (s / sqrtScale) ^ 2 * x + 2 * (G * u + H / l) * (s / sqrtScale) ∧
      y + (s / sqrtScale) ^ 2 * x ≤ T * K.V (s / sqrtScale) + (G * u + H / l) * (s / sqrtScale) ∧
      |T * K.X (s / sqrtScale) - x| * (s / sqrtScale) ≤ 2 * (G * u + H / l) := by
  have ho := h.off i hi.le
  have hX := hK.X_eq i hi.le _ hq
  have hV := hK.V_eq hi.le hq
  have hl := (hw.lower i hi).trans (hq.lower hi)
  have hu := (hq.upper h0).trans (hw.upper (i - 1) (by omega))
  obtain ⟨m, hm⟩ : ∃ n, n = T * sqrtScale / s := ⟨_, rfl⟩
  obtain ⟨n, hn⟩ : ∃ n, n = T * s / sqrtScale := ⟨_, rfl⟩
  have hb : (m : ℚ) ≤ T / (s / sqrtScale) ∧ (T : ℚ) / (s / sqrtScale) < m + 1 :=
    hm ▸ (⟨T, 0, 0⟩ : IntLayer).baseAt_floor hs
  have hr : (n : ℚ) ≤ T * (s / sqrtScale) ∧ (T : ℚ) * (s / sqrtScale) < n + 1 :=
    hn ▸ (⟨T, 0, 0⟩ : IntLayer).quoteAt_floor s
  rw [← hm] at hx
  rw [← hn] at hy
  have hxq : (x : ℚ) = m + (g.claim i).1 := by exact_mod_cast congrArg (Int.cast (R := ℚ)) hx
  have hyq : (y : ℚ) = n + (g.claim i).2 := by exact_mod_cast congrArg (Int.cast (R := ℚ)) hy
  have hq0 := hq.pos
  generalize (s : ℚ) / sqrtScale = q at *
  obtain ⟨a1, a2⟩ := abs_le.1 ho.base
  obtain ⟨b1, b2⟩ := abs_le.1 ho.quote
  rw [hc] at hX hV
  rw [hX, hV, hxq, hyq]
  generalize ((g.claim i).1 : ℚ) = α at *
  generalize ((g.claim i).2 : ℚ) = β at *
  have w := claims_weigh (by linarith : 0 ≤ G) (by linarith : 0 ≤ H) hw.l_pos hl hu
  have hq2 := sq_nonneg q
  have e1 : q ^ 2 * (T / q) = T * q := by field_simp
  have m1 := mul_le_mul_of_nonneg_left hb.1 hq2
  have m2 := mul_le_mul_of_nonneg_left hb.2.le hq2
  have m3 := mul_le_mul_of_nonneg_left a1 hq2
  have m4 := mul_le_mul_of_nonneg_left a2 hq2
  have m5 := mul_le_mul_of_nonneg_left hG hq2
  rw [e1] at m1 m2
  refine ⟨by linarith, by linarith, ?_⟩
  have h1 : |T * (K.a i + 1 / q) - (m + α)| ≤ 2 * G := by
    have e2 : (T : ℚ) * (K.a i + 1 / q) = T * K.a i + T / q := by ring
    rw [e2]
    exact abs_le.2 ⟨by linarith, by linarith⟩
  have h2 := mul_le_mul h1 hu hq0.le (by linarith)
  have h3 : 0 ≤ H / l := div_nonneg (by linarith) hw.l_pos.le
  linarith

/-- A boundary whose price is far enough above `price` is seen above it. -/
theorem price_above (h : Rounded K T G H g) (hK : K.Valid) (hw : K.Within l u) (hG : 0 ≤ G) (hH : 0 ≤ H)
    (hj : j < K.n) (hi : i = j ∨ i = j + 1) (hb : g.boundaries[j]? = some b)
    (he : g.effective i b.1 b.2 = some (X, Y)) (hp : price * sqrtScale < (s + 1) * (s + 1))
    (hl : l ≤ (s + 1) / sqrtScale) (hP : (s + 1) / sqrtScale ≤ K.price j)
    (deep : 2 * (G * u + H / l) * ((s + 1) / sqrtScale) < T * K.c i * (K.price j - (s + 1) / sqrtScale)) :
    price * X < Y * sqrtScale := by
  have hS := IntLayer.scale_pos
  have hin : K.In i (K.price j) := by
    rcases hi with rfl | rfl
    · exact hK.in_lower hj
    · exact hK.in_upper (Nat.succ_pos _) hj
  have hile : i ≤ K.n := by omega
  have ho := h.off i hile
  obtain ⟨hX0, -, hX, hY⟩ := Geometry.effective_cast he
  have x1 := (abs_le.1 (h.base j b hb)).2
  have y1 := (abs_le.1 (h.quote j b hb)).1
  have a1 := (abs_le.1 ho.base).1
  have b1 := (abs_le.1 ho.quote).2
  rw [hK.X_eq i hile _ hin] at x1
  rw [hK.Y_eq i hile _ hin] at y1
  have hPu := hw.upper j hj
  have hp' : (price : ℚ) * sqrtScale < (s + 1) * (s + 1) := by exact_mod_cast hp
  have hX0' : (0 : ℚ) < X := by exact_mod_cast hX0
  have hr0 : (0 : ℚ) < (s + 1) / sqrtScale := div_pos (by positivity) hS
  have hc : 0 < T * K.c i := by
    by_contra hcon
    have := mul_nonpos_of_nonpos_of_nonneg (not_lt.1 hcon) (sub_nonneg.2 hP)
    have h3 : 0 ≤ 2 * (G * u + H / l) * (((s : ℚ) + 1) / sqrtScale) := by
      have := hw.l_pos; have := hw.u_pos; positivity
    linarith
  have hprice : (price : ℚ) < ((s + 1) / sqrtScale) ^ 2 * sqrtScale := by
    have e : ((s + 1 : ℚ) / sqrtScale) ^ 2 * sqrtScale = (s + 1) * (s + 1) / sqrtScale := by field_simp
    rw [e, lt_div_iff₀ hS]; exact hp'
  have key : ((s + 1 : ℚ) / sqrtScale) ^ 2 * X ≤ Y := by
    generalize ((s : ℚ) + 1) / sqrtScale = r at *
    generalize K.price j = P at *
    have hP0 : 0 < P := hr0.trans_le hP
    have w := claims_weigh hG hH hw.l_pos hl (hP.trans hPu)
    have k1 : r ^ 2 * (T * K.c i / P) ≤ T * K.c i * r := by
      have : r ^ 2 / P ≤ r := by
        rw [div_le_iff₀ hP0, sq]; exact mul_le_mul_of_nonneg_left hP hr0.le
      have := mul_le_mul_of_nonneg_left this hc.le
      calc r ^ 2 * (T * K.c i / P) = T * K.c i * (r ^ 2 / P) := by ring
        _ ≤ _ := this
    have k2 := mul_le_mul_of_nonneg_left
      (show (X : ℚ) ≤ T * K.c i / P + 2 * G by rw [hX]; linarith [mul_div_assoc (T : ℚ) (K.c i) P]) (sq_nonneg r)
    rw [hY]
    linarith
  have h1 : (price : ℚ) * X < Y * sqrtScale := by
    calc (price : ℚ) * X < ((s + 1) / sqrtScale) ^ 2 * sqrtScale * X := mul_lt_mul_of_pos_right hprice hX0'
      _ = ((s + 1) / sqrtScale) ^ 2 * X * sqrtScale := by ring
      _ ≤ _ := mul_le_mul_of_nonneg_right key hS.le
  exact_mod_cast h1

/-- A boundary whose price is far enough below `price` is seen below it. -/
theorem price_below (h : Rounded K T G H g) (hK : K.Valid) (hw : K.Within l u) (hG : 0 ≤ G) (hH : 0 ≤ H)
    (hj : j < K.n) (hi : i = j ∨ i = j + 1) (hb : g.boundaries[j]? = some b)
    (he : g.effective i b.1 b.2 = some (X, Y)) (hp : s * s ≤ price * sqrtScale)
    (hu : (s : ℚ) / sqrtScale ≤ u) (hP : K.price j ≤ s / sqrtScale)
    (deep : (G * u + H / l) * (s / sqrtScale) < T * K.c i * (s / sqrtScale - K.price j)) :
    Y * sqrtScale < price * X := by
  have hS := IntLayer.scale_pos
  have hin : K.In i (K.price j) := by
    rcases hi with rfl | rfl
    · exact hK.in_lower hj
    · exact hK.in_upper (Nat.succ_pos _) hj
  have hile : i ≤ K.n := by omega
  have ho := h.off i hile
  obtain ⟨hX0, -, hX, hY⟩ := Geometry.effective_cast he
  have x1 := (abs_le.1 (h.base j b hb)).1
  have y1 := (abs_le.1 (h.quote j b hb)).2
  have a1 := (abs_le.1 ho.base).2
  have b1 := (abs_le.1 ho.quote).1
  rw [hK.X_eq i hile _ hin] at x1
  rw [hK.Y_eq i hile _ hin] at y1
  have hPl := hw.lower j hj
  have hP0 := hK.price_pos j hj
  have hp' : (s : ℚ) * s ≤ price * sqrtScale := by exact_mod_cast hp
  have hX0' : (0 : ℚ) < X := by exact_mod_cast hX0
  have hr0 : (0 : ℚ) < s / sqrtScale := hP0.trans_le hP
  have hc : 0 < T * K.c i := by
    by_contra hcon
    have := mul_nonpos_of_nonpos_of_nonneg (not_lt.1 hcon) (sub_nonneg.2 hP)
    have h3 : 0 ≤ (G * u + H / l) * ((s : ℚ) / sqrtScale) := by
      have := hw.l_pos; have := hw.u_pos; positivity
    linarith
  have hprice : (s / sqrtScale : ℚ) ^ 2 * sqrtScale ≤ price := by
    have e : (s / sqrtScale : ℚ) ^ 2 * sqrtScale = s * s / sqrtScale := by field_simp
    rw [e, div_le_iff₀ hS]; exact hp'
  have key : (Y : ℚ) < (s / sqrtScale) ^ 2 * X := by
    generalize (s : ℚ) / sqrtScale = r at *
    generalize K.price j = P at *
    have w := claims_weigh hG hH hw.l_pos (hPl.trans hP) hu
    have k1 : T * K.c i * (2 * r - P) ≤ r ^ 2 * (T * K.c i / P) := by
      have : 2 * r - P ≤ r ^ 2 / P := by
        rw [le_div_iff₀ hP0]; linarith [sq_nonneg (r - P)]
      have := mul_le_mul_of_nonneg_left this hc.le
      calc _ ≤ T * K.c i * (r ^ 2 / P) := this
        _ = _ := by ring
    have k2 := mul_le_mul_of_nonneg_left
      (show T * K.c i / P - 2 * G ≤ (X : ℚ) by rw [hX]; linarith [mul_div_assoc (T : ℚ) (K.c i) P]) (sq_nonneg r)
    rw [hY]
    linarith
  have h1 : (Y : ℚ) * sqrtScale < price * X := by
    calc (Y : ℚ) * sqrtScale < (s / sqrtScale) ^ 2 * X * sqrtScale := mul_lt_mul_of_pos_right key hS
      _ = (s / sqrtScale) ^ 2 * sqrtScale * X := by ring
      _ ≤ _ := mul_le_mul_of_nonneg_right hprice hX0'.le
  exact_mod_cast h1

end Rounded

namespace Native

namespace Geometry

variable {g : Geometry} {price : ℕ}

theorem regionAt_band {up lo e₀ e₁ : ℕ × ℕ} (hb : g.boundaries = [up, lo])
    (h0 : g.effective 1 up.1 up.2 = some e₀) (h1 : g.effective 1 lo.1 lo.2 = some e₁)
    (above : price * e₀.1 < e₀.2 * sqrtScale) (below : e₁.2 * sqrtScale < price * e₁.1) :
    g.regionAt price = some 1 := by
  unfold regionAt
  rw [hb]
  dsimp only
  rw [h0, h1]
  change some (if price * e₁.1 ≤ e₁.2 * sqrtScale then 2 else if e₀.2 * sqrtScale ≤ price * e₀.1 then 0 else 1) = _
  rw [ite_eq_right (not_le.2 below), ite_eq_right (not_le.2 above)]

theorem regionAt_nested {b₀ b₁ b₂ b₃ e₀ e₁ e₂ : ℕ × ℕ} (hb : g.boundaries = [b₀, b₁, b₂, b₃])
    (h0 : g.effective 0 b₀.1 b₀.2 = some e₀) (h1 : g.effective 1 b₁.1 b₁.2 = some e₁)
    (h2 : g.effective 2 b₂.1 b₂.2 = some e₂) (above₀ : price * e₀.1 < e₀.2 * sqrtScale)
    (above₁ : price * e₁.1 < e₁.2 * sqrtScale) (below : e₂.2 * sqrtScale < price * e₂.1) :
    g.regionAt price = some 2 := by
  unfold regionAt
  rw [hb]
  dsimp only
  unfold regionAt.go
  rw [h0, Option.bind_some, ite_eq_right (not_le.2 above₀)]
  unfold regionAt.go
  rw [h1, Option.bind_some, ite_eq_right (not_le.2 above₁)]
  unfold regionAt.go
  rw [h2, Option.bind_some, ite_eq_left below.le]

theorem pointAt_eq {i x y : ℕ} (hr : g.regionAt price = some i) (h : g.pointAt price = some (x, y)) :
    0 < Nat.sqrt (price * sqrtScale) ∧
      (x : ℤ) = (g.active.getD i 0 * sqrtScale / Nat.sqrt (price * sqrtScale) : ℕ) + (g.claim i).1 ∧
      (y : ℤ) = (g.active.getD i 0 * Nat.sqrt (price * sqrtScale) / sqrtScale : ℕ) + (g.claim i).2 := by
  unfold pointAt at h
  rw [hr, Option.bind_some] at h
  dsimp only at h
  split at h
  · rename_i h1
    simp only [Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    exact ⟨h1.1, Int.toNat_of_nonneg h1.2.1, Int.toNat_of_nonneg h1.2.2⟩
  · cases h

end Geometry

/-! ## The region around the center -/

namespace Frame

variable {f : Frame} {T s price x y x' y' : ℕ} {δ : ℚ}

/-- The band, or the core within its shoulder. -/
def middle (f : Frame) : ℕ := if f.nested then 2 else 1

theorem middle_pos : 0 < f.middle := by unfold middle; split <;> norm_num

theorem middle_lt : f.middle < f.curve.n := by
  unfold middle curve
  cases f.nested
  · change 1 < 2; norm_num
  · change 2 < 4; norm_num

/-- All liquidity trades there. -/
theorem middle_c : f.curve.c f.middle = 1 := by
  unfold middle curve
  cases f.nested
  · change 1 - f.sigma + f.sigma + 0 = 1; ring
  · change 1 - f.sigma + f.sigma / 2 + f.sigma / 2 = 1; ring

theorem middle_active (hs : f.share < shareScale) : (f.geometry T).active.getD f.middle 0 = T := by
  have h := layers_le (f := f) (t := T) hs
  unfold middle geometry
  cases f.nested
  · change T - f.layers T + f.layers T = T; omega
  · change T - f.layers T + (f.layers T - (f.layers T + 1) / 2) + (f.layers T + 1) / 2 = T; omega

theorem middle_in (h1 : f.coreLower ≤ s) (h2 : s ≤ f.coreUpper) (h0 : 0 < s) :
    f.curve.In f.middle (s / sqrtScale) := by
  have hS := IntLayer.scale_pos
  have a : (f.coreLower : ℚ) / sqrtScale ≤ s / sqrtScale :=
    div_le_div_of_nonneg_right (by exact_mod_cast h1) hS.le
  have b : (s : ℚ) / sqrtScale ≤ f.coreUpper / sqrtScale :=
    div_le_div_of_nonneg_right (by exact_mod_cast h2) hS.le
  have c : (0 : ℚ) < s / sqrtScale := div_pos (by exact_mod_cast h0) hS
  unfold middle curve
  cases f.nested
  · exact ⟨c, fun _ => a, fun _ => b⟩
  · exact ⟨c, fun _ => a, fun _ => b⟩

end Frame

/-- The center lies between the ends of the band around it. -/
theorem Parameters.frame_core {p : Parameters} (hp : p.Valid) (ha : p.amplification ≠ shareScale) (price : ℕ) :
    (p.frame price).coreLower ≤ Nat.sqrt (price * sqrtScale) ∧
      Nat.sqrt (price * sqrtScale) ≤ (p.frame price).coreUpper := by
  unfold Valid at hp
  rw [ite_eq_right ha] at hp
  have hw : shareScale < p.coreWidth := width_gt hp.2.1
  have hN : 0 < shareScale := by unfold shareScale; norm_num
  unfold frame
  dsimp only
  generalize Nat.sqrt (price * sqrtScale) = s
  constructor
  · exact Nat.div_le_of_le_mul (by rw [Nat.mul_comm p.coreWidth]; exact Nat.mul_le_mul_left s hw.le)
  · exact (Nat.le_div_iff_mul_le hN).2 (Nat.mul_le_mul_left s hw.le)

namespace Frame

variable {f : Frame} {T s price x y x' y' : ℕ} {δ : ℚ}

/-- What rounding can add to a sale, in quote per unit of the square-root price. -/
def saleLoss (f : Frame) (δ : ℚ) : ℚ := 13 * f.errors + 12 / 11 * δ

/-- The depth `T` is large against the rounding of a curve around the square-root price `s`. The first condition
keeps terms of the second order below `δ`, the other two keep the start inside the region around the center. -/
structure Ample (f : Frame) (δ : ℚ) (T s : ℕ) : Prop where
  deep : f.Deep δ T (2 * f.errors + δ / 11)
  below : f.errors * s < T * f.tailShare * (s - f.coreLower)
  above : 2 * f.errors * (s + 1) < T * f.tailShare * (f.coreUpper - (s + 1))

/-- **The start lies in the region around the center.** -/
theorem regionAt_middle (hs : f.share < shareScale) (hT : f.Accepts T) (hr : s = Nat.sqrt (price * sqrtScale))
    (h : f.Ample δ T s) : (f.geometry T).regionAt price = some f.middle := by
  have hS := IntLayer.scale_pos
  have hR := rounds_curve hs hT
  have hE := hR.two_le
  have hτ := hR.tail_pos
  obtain ⟨a, b, hf⟩ := hR
  have hg := hf.rounded T hT
  have hG : 0 ≤ f.baseError := by linarith [hf.errors.2.1]
  have hH : 0 ≤ f.quoteError := by linarith [hf.errors.2.2]
  have hT0 : (0 : ℚ) < T := h.deep.2.1
  have hTτ := (mul_pos hT0 hτ).le
  have hs0 : (0 : ℚ) ≤ s := Nat.cast_nonneg s
  have low : (f.coreLower : ℚ) < s := by
    by_contra hcon
    have h1 := mul_nonpos_of_nonneg_of_nonpos hTτ (sub_nonpos.2 (not_lt.1 hcon))
    have h2 : 0 ≤ f.errors * s := mul_nonneg (by linarith) hs0
    linarith [h.below]
  have high : (s + 1 : ℚ) < f.coreUpper := by
    by_contra hcon
    have h1 := mul_nonpos_of_nonneg_of_nonpos hTτ (sub_nonpos.2 (not_lt.1 hcon))
    have h2 : 0 ≤ 2 * f.errors * (s + 1) := mul_nonneg (by linarith) (by linarith)
    linarith [h.above]
  have hp1 : s * s ≤ price * sqrtScale := by rw [hr]; exact Nat.sqrt_le _
  have hp2 : price * sqrtScale < (s + 1) * (s + 1) := by rw [hr]; exact Nat.lt_succ_sqrt _
  have low' : (f.coreLower : ℚ) / sqrtScale ≤ s / sqrtScale := div_le_div_of_nonneg_right low.le hS.le
  have high' : (s + 1 : ℚ) / sqrtScale ≤ f.coreUpper / sqrtScale := div_le_div_of_nonneg_right high.le hS.le
  have step : (s : ℚ) / sqrtScale ≤ (s + 1) / sqrtScale := div_le_div_of_nonneg_right (by linarith) hS.le
  have below : ∀ {c}, f.tailShare ≤ c →
      f.errors * (s / sqrtScale) < T * c * (s / sqrtScale - f.coreLower / sqrtScale) := by
    intro c hc
    have h1 := div_lt_div_of_pos_right h.below hS
    have h2 := mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_left hc hT0.le) (sub_nonneg.2 low')
    have e1 : f.errors * s / sqrtScale = f.errors * (s / sqrtScale) := by ring
    have e2 : T * f.tailShare * (s - f.coreLower) / sqrtScale =
        T * f.tailShare * (s / sqrtScale - f.coreLower / sqrtScale) := by ring
    rw [e1, e2] at h1
    linarith
  have above : ∀ {c P}, f.tailShare ≤ c → (f.coreUpper : ℚ) / sqrtScale ≤ P →
      2 * f.errors * ((s + 1) / sqrtScale) < T * c * (P - (s + 1) / sqrtScale) := by
    intro c P hc hP
    have h1 := div_lt_div_of_pos_right h.above hS
    have h2 := mul_le_mul (mul_le_mul_of_nonneg_left hc hT0.le) (sub_le_sub_right hP ((s + 1) / sqrtScale))
      (sub_nonneg.2 high') (mul_nonneg hT0.le (hτ.le.trans hc))
    have e1 : 2 * f.errors * (s + 1) / sqrtScale = 2 * f.errors * ((s + 1) / sqrtScale) := by ring
    have e2 : T * f.tailShare * (f.coreUpper - (s + 1)) / sqrtScale =
        T * f.tailShare * (f.coreUpper / sqrtScale - (s + 1) / sqrtScale) := by ring
    rw [e1, e2] at h1
    linarith
  have hord := hT.1.2
  cases hn : f.nested
  · -- One band: both boundaries are judged by the region between them.
    obtain ⟨up, lo, hb⟩ : ∃ up lo, (f.geometry T).boundaries = [up, lo] := by
      unfold geometry; rw [hn]; exact ⟨_, _, rfl⟩
    have hc : f.curve = f.bandCurve := by unfold curve; rw [hn]; rfl
    have hm : f.middle = 1 := by unfold middle; rw [hn]; rfl
    have n2 : f.curve.n = 2 := by rw [hc]; rfl
    have p0 : f.curve.price 0 = f.coreUpper / sqrtScale := by rw [hc]; rfl
    have p1 : f.curve.price 1 = f.coreLower / sqrtScale := by rw [hc]; rfl
    have hl := hf.within.lower 1 (by omega)
    have hu := hf.within.upper 0 (by omega)
    have hc1 := hf.tail_le 1 (by omega)
    rw [p1] at hl
    rw [p0] at hu
    rw [hb] at hord
    obtain ⟨e₀, he₀⟩ := Option.ne_none_iff_exists'.1 (hord (up, 0) (by simp [List.zipIdx])).2
    obtain ⟨e₁, he₁⟩ := Option.ne_none_iff_exists'.1 (hord (lo, 1) (by simp [List.zipIdx])).1
    rw [hm]
    refine Geometry.regionAt_band hb he₀ he₁ ?_ ?_
    · refine hg.price_above (j := 0) (i := 1) hf.valid hf.within hG hH (by omega) (.inr rfl) (by rw [hb]; rfl) he₀
        hp2 (hl.trans (low'.trans step)) (by rw [p0]; exact high') ?_
      rw [p0]; exact above hc1 le_rfl
    · refine hg.price_below (j := 1) (i := 1) hf.valid hf.within hG hH (by omega) (.inl rfl) (by rw [hb]; rfl) he₁
        hp1 (step.trans (high'.trans hu)) (by rw [p1]; exact low') ?_
      rw [p1]; exact below hc1
  · -- A core within its shoulder: each boundary is judged by the region above it.
    obtain ⟨b₀, b₁, b₂, b₃, hb⟩ : ∃ b₀ b₁ b₂ b₃, (f.geometry T).boundaries = [b₀, b₁, b₂, b₃] := by
      unfold geometry; rw [hn]; exact ⟨_, _, _, _, rfl⟩
    have hc : f.curve = f.shoulderCurve := by unfold curve; rw [hn]; rfl
    have hm : f.middle = 2 := by unfold middle; rw [hn]; rfl
    have n4 : f.curve.n = 4 := by rw [hc]; rfl
    have p1 : f.curve.price 1 = f.coreUpper / sqrtScale := by rw [hc]; rfl
    have p2 : f.curve.price 2 = f.coreLower / sqrtScale := by rw [hc]; rfl
    have p01 := hf.valid.price_anti 0 1 (by omega) (by omega)
    have hl := hf.within.lower 2 (by omega)
    have hu := hf.within.upper 1 (by omega)
    rw [p2] at hl
    rw [p1] at hu p01
    rw [hb] at hord
    obtain ⟨e₀, he₀⟩ := Option.ne_none_iff_exists'.1 (hord (b₀, 0) (by simp [List.zipIdx])).1
    obtain ⟨e₁, he₁⟩ := Option.ne_none_iff_exists'.1 (hord (b₁, 1) (by simp [List.zipIdx])).1
    obtain ⟨e₂, he₂⟩ := Option.ne_none_iff_exists'.1 (hord (b₂, 2) (by simp [List.zipIdx])).1
    rw [hm]
    refine Geometry.regionAt_nested hb he₀ he₁ he₂ ?_ ?_ ?_
    · refine hg.price_above (j := 0) (i := 0) hf.valid hf.within hG hH (by omega) (.inl rfl) (by rw [hb]; rfl) he₀
        hp2 (hl.trans (low'.trans step)) (high'.trans p01) ?_
      exact above (hf.tail_le 0 (by omega)) p01
    · refine hg.price_above (j := 1) (i := 1) hf.valid hf.within hG hH (by omega) (.inl rfl) (by rw [hb]; rfl) he₁
        hp2 (hl.trans (low'.trans step)) (by rw [p1]; exact high') ?_
      rw [p1]; exact above (hf.tail_le 1 (by omega)) le_rfl
    · refine hg.price_below (j := 2) (i := 2) hf.valid hf.within hG hH (by omega) (.inl rfl) (by rw [hb]; rfl) he₂
        hp1 (step.trans (high'.trans hu)) (by rw [p2]; exact low') ?_
      rw [p2]; exact below (hf.tail_le 2 (by omega))

/-- The start backs the curve, and is worth no more than the curve at its own price, up to rounding. -/
theorem start_backed (hs : f.share < shareScale) (hT : f.Accepts T) (h0 : 0 < s) (h1 : f.coreLower ≤ s)
    (h2 : s ≤ f.coreUpper) (hx : (x : ℤ) = (T * sqrtScale / s : ℕ) + ((f.geometry T).claim f.middle).1)
    (hy : (y : ℤ) = (T * s / sqrtScale : ℕ) + ((f.geometry T).claim f.middle).2)
    (hd : f.Deep δ T (2 * f.errors + δ / 11)) :
    f.curve.Backed T (2 * f.errors + δ / 11) x y ∧ (y : ℚ) + (s / sqrtScale) ^ 2 * x ≤
      T * f.curve.V (s / sqrtScale) + f.errors * (s / sqrtScale) := by
  have hR := rounds_curve hs hT
  have hE := hR.two_le
  have hlarge := hR.deep_large hd
  have hq0 : (0 : ℚ) < s / sqrtScale := div_pos (by exact_mod_cast h0) IntLayer.scale_pos
  have hδ := hd.1
  obtain ⟨a, b, hf⟩ := hR
  obtain ⟨k1, k2, k3⟩ := (hf.rounded T hT).start hf.valid hf.within hf.errors.2.1 hf.errors.2.2 middle_pos
    middle_lt middle_c h0 (middle_in h1 h2 h0) hx hy
  refine ⟨?_, k2⟩
  have h3 := Shape.Backed.of_price (e := 2 * f.errors) (m := 2 * f.errors) hf.strong hd.2.1 hf.tail_pos hq0 k1
    (abs_of_nonneg (by linarith : (0 : ℚ) ≤ 2 * f.errors)).le k3 (by linarith)
  refine h3.mono ?_ le_rfl le_rfl
  have hA := mul_pos hd.2.1 hf.tail_pos
  have h4 : (2 * f.errors + 2 * (2 * f.errors)) ^ 2 ≤
      (2 * f.errors + δ / 11 + 12 * f.errors + 2 * δ) ^ 2 :=
    pow_le_pow_left₀ (by linarith) (by linarith) 2
  have h5 := hd.2.2.2
  have h6 : (2 * f.errors + 2 * (2 * f.errors)) ^ 2 / (T * f.tailShare) ≤ δ / 11 := by
    rw [div_le_iff₀ hA]; linarith
  exact add_le_add_right h6 _

/-- What a sale from the start leaves still backs the curve. -/
theorem sale_backed (hs : f.share < shareScale) (hT : f.Accepts T) (h0 : 0 < s) (h1 : f.coreLower ≤ s)
    (h2 : s ≤ f.coreUpper) (hx : (x : ℤ) = (T * sqrtScale / s : ℕ) + ((f.geometry T).claim f.middle).1)
    (hy : (y : ℤ) = (T * s / sqrtScale : ℕ) + ((f.geometry T).claim f.middle).2)
    (hd : f.Deep δ T (2 * f.errors + δ / 11)) (hq : Quoted (f.geometry T) x y x' y') :
    f.curve.Backed T (2 * f.errors + δ / 11 + f.swapLoss δ) x' y' := by
  have hR := rounds_curve hs hT
  have hE := hR.two_le
  have hδ := hd.1
  exact hR.swap hT hq hd (abs_of_nonneg (by linarith : (0 : ℚ) ≤ 2 * f.errors + δ / 11)).le
    (start_backed hs hT h0 h1 h2 hx hy hd).1

/-- **A sale from the start can't beat the price.** At that price the reserves it leaves are worth what they were
before, less `saleLoss`. -/
theorem sale_kept (hs : f.share < shareScale) (hT : f.Accepts T) (h0 : 0 < s) (h1 : f.coreLower ≤ s)
    (h2 : s ≤ f.coreUpper) (hx : (x : ℤ) = (T * sqrtScale / s : ℕ) + ((f.geometry T).claim f.middle).1)
    (hy : (y : ℤ) = (T * s / sqrtScale : ℕ) + ((f.geometry T).claim f.middle).2)
    (hd : f.Deep δ T (2 * f.errors + δ / 11)) (hq : Quoted (f.geometry T) x y x' y') :
    (y : ℚ) + (s / sqrtScale) ^ 2 * x ≤
      y' + (s / sqrtScale) ^ 2 * x' + f.saleLoss δ * (s / sqrtScale) := by
  have hq0 : (0 : ℚ) < s / sqrtScale := div_pos (by exact_mod_cast h0) IntLayer.scale_pos
  have h3 := sale_backed hs hT h0 h1 h2 hx hy hd hq _ hq0
  have h4 := (start_backed hs hT h0 h1 h2 hx hy hd).2
  unfold swapLoss at h3
  unfold saleLoss
  linarith

end Frame

/-- Without layers the start is the real point rounded down, and a sale from it never loses anything at the
price: the smallest trade is a whole unit, which outweighs the rounding. -/
theorem plain_kept {T s x y x' y' : ℕ} (h0 : 0 < s) (hx : x = T * sqrtScale / s) (hy : y = T * s / sqrtScale)
    (hx0 : 0 < x) (hy0 : 0 < y) (h : x * y ≤ x' * y') :
    (y : ℚ) + (s / sqrtScale) ^ 2 * x ≤ y' + (s / sqrtScale) ^ 2 * x' := by
  have hb : (x : ℚ) ≤ T / (s / sqrtScale) ∧ (T : ℚ) / (s / sqrtScale) < x + 1 :=
    hx ▸ (⟨T, 0, 0⟩ : IntLayer).baseAt_floor h0
  have hr : (y : ℚ) ≤ T * (s / sqrtScale) ∧ (T : ℚ) * (s / sqrtScale) < y + 1 :=
    hy ▸ (⟨T, 0, 0⟩ : IntLayer).quoteAt_floor s
  have hq0 : (0 : ℚ) < s / sqrtScale := div_pos (by exact_mod_cast h0) IntLayer.scale_pos
  generalize (s : ℚ) / sqrtScale = q at *
  have hq2 : 0 < q ^ 2 := pow_pos hq0 2
  have e : q ^ 2 * (T / q) = T * q := by field_simp
  have m1 := mul_le_mul_of_nonneg_left hb.1 hq2.le
  have m2 := mul_le_mul_of_nonneg_left hb.2.le hq2.le
  rw [e] at m1 m2
  -- One more unit of a token outweighs all the start holds of the other.
  have k1 : (y : ℚ) ≤ q ^ 2 * (x + 1) := by linarith
  have k2 : q ^ 2 * x ≤ y + 1 := by linarith
  have hprod : (x : ℚ) * y ≤ x' * y' := by exact_mod_cast h
  have hxq : (0 : ℚ) < x := by exact_mod_cast hx0
  have hyq : (0 : ℚ) < y := by exact_mod_cast hy0
  rcases Nat.lt_trichotomy x x' with hlt | heq | hgt
  · have hx1 : (x : ℚ) + 1 ≤ x' := by exact_mod_cast hlt
    have h1 : (x' : ℚ) * (y - y') ≤ x' * (q ^ 2 * (x' - x)) := by
      have h2 := mul_le_mul_of_nonneg_left (k1.trans (mul_le_mul_of_nonneg_left hx1 hq2.le))
        (show (0 : ℚ) ≤ x' - x by linarith)
      linarith
    have := le_of_mul_le_mul_left h1 (by linarith)
    linarith
  · subst heq
    have := le_of_mul_le_mul_left hprod hxq
    linarith
  · have hy1 : (y : ℚ) + 1 ≤ y' := by
      have : y < y' := by
        by_contra hcon
        have h1 := Nat.mul_le_mul_left x' (not_lt.1 hcon)
        have h2 := Nat.mul_lt_mul_of_pos_right hgt hy0
        omega
      exact_mod_cast this
    have hx1 : (x' : ℚ) + 1 ≤ x := by exact_mod_cast hgt
    have h1 : (y' : ℚ) * (q ^ 2 * (x - x')) ≤ y' * (y' - y) := by
      -- `(x - x') y' ≤ x (y' - y)`, and `q² x ≤ y'`.
      have h2 : ((x : ℚ) - x') * y' ≤ x * (y' - y) := by linarith
      have h3 := mul_le_mul_of_nonneg_left h2 hq2.le
      have h4 := mul_le_mul_of_nonneg_right (k2.trans hy1) (show (0 : ℚ) ≤ y' - y by linarith)
      linarith
    have := le_of_mul_le_mul_left h1 (by linarith)
    linarith

/-! ## The program's reference curve -/

/-- `prepare_concentrated_cache_and_geometry_at_depth`: the curve of the scale `depth` around `price`. When a
single band is too thin for one unit of liquidity, a plain constant product is left. -/
def reference (p : Parameters) (price depth : ℕ) : Option Curve :=
  let f := p.frame price
  if ¬ p.Valid ∨ price = 0 ∨ depth = 0 then none
  else if p.fade = 0 ∧ f.layers depth = 0 then some ⟨f, depth, 0, .cpmm depth⟩
  else if f.Accepts depth then some ⟨f, depth - f.layers depth, f.layers depth, f.geometry depth⟩ else none

/-- `center_point_with_geometry`: where a sale starts. -/
def Curve.startAt (c : Curve) (price : ℕ) : Option (ℕ × ℕ) :=
  (c.geometry.pointAt price).filter fun z => decide (0 < z.1 ∧ 0 < z.2)

/-- What rounding can add to a sale, in quote per unit of the square-root price. -/
def Curve.saleLoss (c : Curve) (δ : ℚ) : ℚ := if c.layers = 0 then 0 else c.frame.saleLoss δ

section

variable {p : Parameters} {price depth x y x' y' amount : ℕ} {c : Curve} {δ : ℚ} {t : Directed.State}

/-- The layers of an accepted curve hold liquidity. -/
theorem Frame.Accepts.layers_ne {f : Frame} {T : ℕ} (h : f.Accepts T) : f.layers T ≠ 0 := by
  intro h0
  have h2 := h.2
  split at h2
  · omega
  · have h3 := h2.2.1
    change 0 < f.layers T * sqrtScale / f.coreUpper at h3
    rw [h0, Nat.zero_mul, Nat.zero_div] at h3
    exact absurd h3 (lt_irrefl _)

/-- **A sale can't beat the reference price.** At that price the reserves it leaves are worth at least what they
were before, less the rounding. -/
theorem reference_kept (h : reference p price depth = some c) (hz : c.startAt price = some (x, y))
    (hq : Quoted c.geometry x y x' y')
    (hd : c.layers ≠ 0 → c.frame.Ample δ depth (Nat.sqrt (price * sqrtScale))) :
    0 < root price ∧
      (y : ℚ) + root price ^ 2 * x ≤ y' + root price ^ 2 * x' + c.saleLoss δ * root price := by
  unfold Curve.startAt at hz
  rw [Option.filter_eq_some_iff] at hz
  obtain ⟨hz, hpos⟩ := hz
  have hpos := of_decide_eq_true hpos
  unfold reference at h
  dsimp only at h
  split at h
  · cases h
  rename_i hv
  push Not at hv
  unfold Curve.saleLoss
  split at h
  · cases h
    dsimp only at hz hq ⊢
    rw [ite_eq_left rfl, zero_mul, add_zero]
    have hr : (Geometry.cpmm depth).regionAt price = some 0 := rfl
    obtain ⟨h0, h1, h2⟩ := Geometry.pointAt_eq hr hz
    have e1 : (Geometry.cpmm depth).active.getD 0 0 = depth := rfl
    have e2 : (Geometry.cpmm depth).claim 0 = (0, 0) := rfl
    rw [e1, e2] at h1 h2
    rw [add_zero] at h1 h2
    exact ⟨div_pos (by exact_mod_cast h0) IntLayer.scale_pos,
      plain_kept h0 (by exact_mod_cast h1) (by exact_mod_cast h2) hpos.1 hpos.2 hq.product⟩
  · rename_i hthin
    split at h
    swap
    · cases h
    rename_i hT
    have hne := hT.layers_ne
    -- A constant product has no layers, so this is a curve with them.
    have ha : p.amplification ≠ shareScale := by
      intro ha
      refine hne ?_
      have e : (p.frame price).share = 0 := by
        change p.share = 0; unfold Parameters.share; exact ite_eq_left ha
      unfold Frame.layers
      rw [e, Nat.mul_zero, Nat.zero_div]
    cases h
    dsimp only at hz hq hd ⊢
    have hs := hv.1.share_lt ha
    have hA := hd hne
    obtain ⟨h0, h1, h2⟩ := Geometry.pointAt_eq (Frame.regionAt_middle hs hT rfl hA) hz
    rw [Frame.middle_active hs] at h1 h2
    obtain ⟨k1, k2⟩ := Parameters.frame_core hv.1 ha price
    rw [ite_eq_right hne]
    exact ⟨div_pos (by exact_mod_cast h0) IntLayer.scale_pos,
      Frame.sale_kept hs hT h0 k1 k2 h1 h2 hA.deep hq⟩

theorem root_sq_le : root price ^ 2 ≤ (price : ℚ) / sqrtScale := by
  have hS := IntLayer.scale_pos
  have h : ((Nat.sqrt (price * sqrtScale) : ℕ) : ℚ) * Nat.sqrt (price * sqrtScale) ≤ price * sqrtScale := by
    exact_mod_cast Nat.sqrt_le (price * sqrtScale)
  unfold root
  have e : ((Nat.sqrt (price * sqrtScale) : ℚ) / sqrtScale) ^ 2 =
      Nat.sqrt (price * sqrtScale) * Nat.sqrt (price * sqrtScale) / sqrtScale / sqrtScale := by ring
  rw [e]
  exact div_le_div_of_nonneg_right ((div_le_iff₀ hS).2 h) hS.le

/-- **Base collateral sells for at most the mark**, plus the rounding of the curve. -/
theorem reference_sells_base (h : reference p price depth = some c) (hz : c.startAt price = some (x, y))
    (hd : c.layers ≠ 0 → c.frame.Ample δ depth (Nat.sqrt (price * sqrtScale)))
    (hq : c.geometry.baseIn.loop 5 ⟨x, y, amount, 0⟩ = .ok t) :
    (t.paid : ℚ) ≤ amount * (price / sqrtScale) + c.saleLoss δ * root price := by
  obtain ⟨-, h1, h2⟩ := Directed.loop_walk _ _ _ hq
  dsimp only at h1 h2
  obtain ⟨-, h3⟩ := reference_kept h hz ⟨amount, t, .inl ⟨.inl hq, le_rfl, le_rfl⟩⟩ hd
  have e1 : (t.input : ℚ) = x + amount := by exact_mod_cast h1
  have e2 : (t.output : ℚ) + t.paid = y := by exact_mod_cast h2
  have h4 := mul_le_mul_of_nonneg_left (root_sq_le (price := price)) (Nat.cast_nonneg (α := ℚ) amount)
  rw [e1] at h3
  linarith

/-- **Quote collateral sells for at most its mark**, plus the rounding of the curve and of its price. `mark` is
what one quote token is worth in base. The curve is built around the reciprocal, rounded up. -/
theorem reference_sells_quote {mark : ℕ} (hm : 0 < mark) (hprice : price = cdiv (sqrtScale * sqrtScale) mark)
    (h : reference p price depth = some c) (hz : c.startAt price = some (x, y))
    (hd : c.layers ≠ 0 → c.frame.Ample δ depth (Nat.sqrt (price * sqrtScale)))
    (hq : c.geometry.quoteIn.loop 5 ⟨y, x, amount, 0⟩ = .ok t) :
    (t.paid : ℚ) ≤ amount * (mark / sqrtScale) * (1 + 1 / Nat.sqrt (price * sqrtScale)) ^ 2 +
      c.saleLoss δ / root price := by
  have hS := IntLayer.scale_pos
  obtain ⟨-, h1, h2⟩ := Directed.loop_walk _ _ _ hq
  dsimp only at h1 h2
  obtain ⟨hr, h3⟩ := reference_kept h hz ⟨amount, t, .inr ⟨.inl hq, le_rfl, le_rfl⟩⟩ hd
  have e1 : (t.input : ℚ) = y + amount := by exact_mod_cast h1
  have e2 : (t.output : ℚ) + t.paid = x := by exact_mod_cast h2
  have h4 : root price ^ 2 * t.paid ≤ amount + c.saleLoss δ * root price := by
    rw [e1, ← e2] at h3; linarith
  have hr2 : 0 < root price ^ 2 := pow_pos hr 2
  have h5 : (t.paid : ℚ) ≤ amount / root price ^ 2 + c.saleLoss δ / root price := by
    have e : amount / root price ^ 2 + c.saleLoss δ / root price =
        (amount + c.saleLoss δ * root price) / root price ^ 2 := by field_simp
    rw [e, le_div_iff₀ hr2]; linarith
  -- The reciprocal of the squared root against the mark.
  have h6 : 1 / root price ^ 2 ≤ mark / sqrtScale * (1 + 1 / Nat.sqrt (price * sqrtScale)) ^ 2 := by
    have k1 : sqrtScale * sqrtScale ≤ price * mark := hprice ▸ (cdiv_le_iff hm).1 le_rfl
    have k2 : price * sqrtScale < (Nat.sqrt (price * sqrtScale) + 1) * (Nat.sqrt (price * sqrtScale) + 1) :=
      Nat.lt_succ_sqrt _
    unfold root at hr ⊢
    generalize Nat.sqrt (price * sqrtScale) = s at *
    have k3 : sqrtScale * sqrtScale * sqrtScale ≤ mark * ((s + 1) * (s + 1)) := by
      calc sqrtScale * sqrtScale * sqrtScale ≤ price * mark * sqrtScale := Nat.mul_le_mul_right _ k1
        _ = mark * (price * sqrtScale) := by ring
        _ ≤ _ := Nat.mul_le_mul_left _ k2.le
    have k4 : (sqrtScale : ℚ) * sqrtScale * sqrtScale ≤ mark * ((s + 1) * (s + 1)) := by exact_mod_cast k3
    have hs : (0 : ℚ) < s := by
      by_contra hcon
      have := div_nonpos_of_nonpos_of_nonneg (not_lt.1 hcon) hS.le
      linarith
    have e : (mark : ℚ) / sqrtScale * (1 + 1 / s) ^ 2 - 1 / (s / sqrtScale) ^ 2 =
        (mark * ((s + 1) * (s + 1)) - sqrtScale * sqrtScale * sqrtScale) / (sqrtScale * (s * s)) := by
      field_simp
    have : 0 ≤ (mark * ((s + 1 : ℚ) * (s + 1)) - sqrtScale * sqrtScale * sqrtScale) / (sqrtScale * (s * s)) :=
      div_nonneg (sub_nonneg.2 k4) (by positivity)
    linarith
  have h7 := mul_le_mul_of_nonneg_left h6 (Nat.cast_nonneg (α := ℚ) amount)
  have e : (amount : ℚ) / root price ^ 2 = amount * (1 / root price ^ 2) := by ring
  rw [e] at h5
  linarith

theorem reference_frame (h : reference p price depth = some c) : c.frame = p.frame price := by
  unfold reference at h
  dsimp only at h
  split at h
  · cases h
  split at h
  · cases h; rfl
  split at h
  · cases h; rfl
  · cases h

end

namespace Example

/-- At a price of one with the README's shape, an emergency sale pays at most 150 units more than the mark,
however large it is. The smallest amount of a token with six decimals is `10^6` units. -/
theorem sale_le {depth x y amount : ℕ} {c : Curve} {t : Directed.State} (hd : 1300000 ≤ depth)
    (h : reference shape center depth = some c) (hz : c.startAt center = some (x, y))
    (hq : c.geometry.baseIn.loop 5 ⟨x, y, amount, 0⟩ = .ok t) : t.paid ≤ amount + 150 := by
  have hs : Nat.sqrt (center * sqrtScale) = 10 ^ 18 := by decide +kernel
  have hE : (shape.frame center).errors ≤ 114 / 10 := by
    rw [frame_eq]
    norm_num [Frame.errors, Frame.baseError, Frame.quoteError, Frame.lower, Frame.upper, sqrtScale]
  have hE0 : 0 ≤ (shape.frame center).errors := by
    rw [frame_eq]
    norm_num [Frame.errors, Frame.baseError, Frame.quoteError, Frame.lower, Frame.upper, sqrtScale]
  have hτ : (shape.frame center).tailShare = 238940768 / 1000000000 := by
    rw [frame_eq]; norm_num [Frame.tailShare, Frame.sigma, shareScale]
  have hl : ((shape.frame center).coreLower : ℚ) = 995037190320968370 := by rw [frame_eq]; norm_num
  have hu : ((shape.frame center).coreUpper : ℚ) = 1004987562000000000 := by rw [frame_eq]; norm_num
  have hd' : (1300000 : ℚ) ≤ depth := by exact_mod_cast hd
  have hA : (shape.frame center).Ample 1 depth (10 ^ 18) := by
    refine ⟨⟨one_pos, by linarith, by linarith, ?_⟩, ?_, ?_⟩
    · rw [hτ]
      have h1 := pow_le_pow_left₀ (show 0 ≤ 2 * (shape.frame center).errors + 1 / 11 +
        12 * (shape.frame center).errors + 2 * 1 by linarith) (show _ ≤ (162 : ℚ) by linarith) 2
      linarith
    · rw [hτ, hl]; push_cast; linarith
    · rw [hτ, hu]; push_cast; linarith
  have h1 := reference_sells_base (δ := 1) h hz (fun _ => by rw [reference_frame h, hs]; exact hA) hq
  have h2 : c.saleLoss 1 ≤ 150 := by
    unfold Curve.saleLoss
    split
    · norm_num
    · rw [reference_frame h]; unfold Frame.saleLoss; linarith
  have h3 : root center = 1 := by
    unfold root; rw [hs]; norm_num [sqrtScale]
  have h4 : ((center : ℕ) : ℚ) / sqrtScale = 1 := by norm_num [center, sqrtScale]
  rw [h3, h4] at h1
  have h5 : (t.paid : ℚ) ≤ (amount + 150 : ℕ) := by push_cast; linarith
  exact_mod_cast h5

/-- The hypotheses can be met. -/
example : ∃ c x y t, reference shape center (4 * 10 ^ 18) = some c ∧ c.startAt center = some (x, y) ∧
    c.geometry.baseIn.loop 5 ⟨x, y, 10 ^ 15, 0⟩ = .ok t :=
  ⟨(reference shape center (4 * 10 ^ 18)).getD ⟨shape.frame center, 0, 0, .cpmm 0⟩, 999999999327937471,
    999999999327937471, ⟨1000999999327937471, 999000249265453093, 0, 999750062484378⟩, by decide +kernel,
    by decide +kernel, by decide +kernel⟩

end Example

end Native

end Dusk
