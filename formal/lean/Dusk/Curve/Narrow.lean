import Dusk.Curve.Native

/-!
# Narrow bands keep their width

The program stores the ends of a curve's layers as square roots of prices, rounded down. With too coarse a
coordinate two ends can round to the same number; the layer then has no width and the curve can't be built,
which stops swaps and exits. This happened once near the lowest prices, and `CONCENTRATION.md`
("Square-root price coordinate") explains the finer coordinate that fixed it.

`bounds_apart`: with this coordinate the ends stay apart for every shape the program accepts, at every price it
can store. At the lowest price, one unit of 10^-18, a core of one basis point still has 49,995 steps below the
center and 49,998 above it, and a fade of one basis point at least 2,000 steps below the core and 18,000 above.

This is about the ends alone. A pool with only dust in it can still be too small for the curve's other checks
(`Frame.Accepts`).
-/

namespace Dusk

open Native

namespace Native

/-- One basis point moves the square root of a price by more than 49,998 billionths. -/
theorem Parameters.width_ge {bps : ℕ} (h : 0 < bps) : shareScale + 49998 ≤ Parameters.width bps := by
  unfold Parameters.width
  rw [Nat.le_sqrt]
  have h1 : 100000 ≤ shareScale * bps / 10000 := by
    unfold shareScale
    omega
  calc (shareScale + 49998) * (shareScale + 49998) ≤ (shareScale + 100000) * shareScale := by
        norm_num [shareScale]
    _ ≤ _ := Nat.mul_le_mul_right _ (Nat.add_le_add_left h1 _)

/-- No accepted width moves it by a factor of 2.7777. -/
theorem Parameters.width_le {bps : ℕ} (h : bps < 2 ^ 16) : Parameters.width bps ≤ 2777700000 := by
  unfold Parameters.width
  rw [← Nat.sqrt_eq 2777700000]
  apply Nat.sqrt_le_sqrt
  have h1 : shareScale * bps / 10000 ≤ 6553500000 := by
    unfold shareScale
    omega
  calc (shareScale + shareScale * bps / 10000) * shareScale ≤ (shareScale + 6553500000) * shareScale :=
        Nat.mul_le_mul_right _ (Nat.add_le_add_left h1 _)
    _ ≤ _ := by norm_num [shareScale]

/-- Another basis point on top of any width still moves it by 18,000 billionths. -/
theorem Parameters.width_step {core fade : ℕ} (hf : 0 < fade) (h : core + fade < 2 ^ 16) :
    Parameters.width core + 18000 ≤ Parameters.width (core + fade) := by
  have h1 := Parameters.width_le (show core < 2 ^ 16 by omega)
  have h2 : Parameters.width core * Parameters.width core ≤
      (shareScale + shareScale * core / 10000) * shareScale := Nat.sqrt_le _
  have h3 : shareScale * core / 10000 + 100000 ≤ shareScale * (core + fade) / 10000 := by
    unfold shareScale
    omega
  rw [show Parameters.width (core + fade) =
    Nat.sqrt ((shareScale + shareScale * (core + fade) / 10000) * shareScale) from rfl, Nat.le_sqrt]
  calc (Parameters.width core + 18000) * (Parameters.width core + 18000)
      = Parameters.width core * Parameters.width core + (36000 * Parameters.width core + 324000000) := by ring
    _ ≤ (shareScale + shareScale * core / 10000) * shareScale + 100000 * shareScale := by
        refine Nat.add_le_add h2 ?_
        unfold shareScale
        omega
    _ = (shareScale + (shareScale * core / 10000 + 100000)) * shareScale := by ring
    _ ≤ _ := Nat.mul_le_mul_right _ (Nat.add_le_add_left h3 _)

/-- The coordinate of the lowest price is a billion. -/
theorem coordinate_ge {center : ℕ} (hc : 0 < center) : shareScale ≤ Nat.sqrt (center * sqrtScale) := by
  rw [Nat.le_sqrt]
  calc shareScale * shareScale = 1 * sqrtScale := by norm_num [shareScale, sqrtScale]
    _ ≤ _ := Nat.mul_le_mul_right _ hc

/-- Multiplying by a ratio that is `d` billionths higher adds at least `d` to a coordinate. -/
theorem scaled_up {s W V d : ℕ} (hs : shareScale ≤ s) (h : W + d ≤ V) :
    s * W / shareScale + d ≤ s * V / shareScale := by
  have hN : 0 < shareScale := by norm_num [shareScale]
  rw [Nat.le_div_iff_mul_le hN, Nat.add_mul]
  calc s * W / shareScale * shareScale + d * shareScale ≤ s * W + d * s :=
        Nat.add_le_add (Nat.div_mul_le_self _ _) (Nat.mul_le_mul_left d hs)
    _ = s * (W + d) := by ring
    _ ≤ s * V := Nat.mul_le_mul_left s h

/-- **The ends of the layers never meet.** For every shape the program accepts and every price it can store. -/
theorem Parameters.bounds_apart {p : Parameters} (hp : p.Valid) (ha : p.amplification ≠ shareScale)
    {center : ℕ} (hc : 0 < center) :
    let f := p.frame center
    let s := Nat.sqrt (center * sqrtScale)
    (f.coreLower + 49995 ≤ s ∧ s + 49998 ≤ f.coreUpper) ∧
      (0 < p.fade → f.outerLower + 2000 ≤ f.coreLower ∧ f.coreUpper + 18000 ≤ f.outerUpper) := by
  unfold Parameters.Valid at hp
  rw [ite_eq_right ha] at hp
  have hs := coordinate_ge hc
  have hN : 0 < shareScale := by norm_num [shareScale]
  have hW : shareScale + 49998 ≤ p.coreWidth := width_ge hp.2.1
  intro f s
  change shareScale ≤ s at hs
  refine ⟨⟨?_, ?_⟩, fun hf => ⟨?_, ?_⟩⟩
  · change s * shareScale / p.coreWidth + 49995 ≤ s
    have h1 : s * shareScale / p.coreWidth < s - 49994 := by
      rw [Nat.div_lt_iff_lt_mul (hN.trans_le ((Nat.le_add_right _ _).trans hW))]
      refine lt_of_lt_of_le ?_ (Nat.mul_le_mul_left (s - 49994) hW)
      unfold shareScale at hs ⊢
      omega
    have h2 : 1000000000 ≤ s := hs
    omega
  · have h1 := scaled_up hs hW
    change s + 49998 ≤ s * p.coreWidth / shareScale
    rwa [Nat.mul_div_cancel _ hN] at h1
  · have h1 : p.coreWidth + 18000 ≤ p.outerWidth := width_step hf hp.2.2.1
    have h2 : p.outerWidth ≤ 2777700000 := width_le hp.2.2.1
    have h3 : 0 < p.coreWidth := by omega
    change s * shareScale / p.outerWidth + 2000 ≤ s * shareScale / p.coreWidth
    rw [Nat.le_div_iff_mul_le h3, Nat.add_mul]
    have h4 : 360000000 ≤ s * shareScale / p.outerWidth := by
      rw [Nat.le_div_iff_mul_le (by omega)]
      calc 360000000 * p.outerWidth ≤ 360000000 * 2777700000 := Nat.mul_le_mul_left _ h2
        _ ≤ shareScale * shareScale := by norm_num [shareScale]
        _ ≤ s * shareScale := Nat.mul_le_mul_right _ hs
    have h5 := Nat.div_mul_le_self (s * shareScale) p.outerWidth
    generalize s * shareScale / p.outerWidth = a at h4 h5 ⊢
    calc a * p.coreWidth + 2000 * p.coreWidth ≤ a * p.coreWidth + a * 18000 := by
          refine Nat.add_le_add_left ?_ _
          calc 2000 * p.coreWidth ≤ 2000 * 2777700000 := Nat.mul_le_mul_left _ (by omega)
            _ ≤ 360000000 * 18000 := by norm_num
            _ ≤ _ := Nat.mul_le_mul_right _ h4
      _ = a * (p.coreWidth + 18000) := by ring
      _ ≤ a * p.outerWidth := Nat.mul_le_mul_left a h1
      _ ≤ _ := h5
  · exact scaled_up hs (width_step hf hp.2.2.1)

end Native

end Dusk
