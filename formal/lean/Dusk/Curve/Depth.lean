import Dusk.Curve.Narrow
import Dusk.Curve.Reference

/-!
# A thinner curve never pays more

An emergency settlement prices the market's curve at an average depth that never exceeds the live depth
(`Risk::settlement_depth_nad`). `programs/dusk/README.md` ("Emergency settlement depth") concludes that settlement
never pays more than the live pool would. That holds between curves of one shape around one price:

* `Shape.Valid.deeper_pays_quote`, `Shape.Valid.deeper_pays_base`: without rounding, selling the same amount
  from the same price pays at least as much on the deeper curve.
* `reference_deeper`: with the program's rounding, give the missing liquidity at the reference price to the
  reserves a settlement leaves, and the deeper curve is still backed. So that curve could have paid as much, up to
  the rounding of `Reference.lean`.

It does not compare two different prices. When the live price has fallen below the average, a settlement at the
average can pay more than the live pool, by design.
-/

namespace Dusk

open Native

namespace Shape

variable {K : Shape}

/-- Adding liquidity at any price of the curve keeps a trade's result backed on the deeper curve. -/
theorem Backed.deeper {T T' E x y p : ℚ} (h : K.Backed T E x y) (hK : K.Valid) (hp : 0 < p) (hT : T ≤ T') :
    K.Backed T' E (x + (T' - T) * K.X p) (y + (T' - T) * K.Y p) := by
  intro q hq
  have h1 := h q hq
  have h2 := mul_le_mul_of_nonneg_left (hK.support q p hq hp) (sub_nonneg.2 hT)
  linarith

/-- **Selling base from the price `p` pays no less on the deeper curve.** `q` and `q'` are the prices at which the
thin and the deep curve hold the base sold on top of what they held at `p`. -/
theorem Valid.deeper_pays_quote (hK : K.Valid) {T T' d p q q' : ℚ} (hp : 0 < p) (hq : 0 < q) (hq' : 0 < q')
    (h0 : 0 ≤ T) (hT : T ≤ T') (hx : T * K.X q = T * K.X p + d) (hx' : T' * K.X q' = T' * K.X p + d) :
    T * (K.Y p - K.Y q) ≤ T' * (K.Y p - K.Y q') := by
  have h1 := mul_le_mul_of_nonneg_left (hK.support q' p hq' hp) (sub_nonneg.2 hT)
  have h2 := mul_le_mul_of_nonneg_left (hK.support q' q hq' hq) h0
  unfold V at h1 h2
  have h3 : q' ^ 2 * (T' * K.X q') = q' ^ 2 * (T' * K.X p + d) := by rw [hx']
  have h4 : q' ^ 2 * (T * K.X q) = q' ^ 2 * (T * K.X p + d) := by rw [hx]
  linarith

/-- **And so does selling quote.** -/
theorem Valid.deeper_pays_base (hK : K.Valid) {T T' d p q q' : ℚ} (hp : 0 < p) (hq : 0 < q) (hq' : 0 < q')
    (h0 : 0 ≤ T) (hT : T ≤ T') (hy : T * K.Y q = T * K.Y p + d) (hy' : T' * K.Y q' = T' * K.Y p + d) :
    T * (K.X p - K.X q) ≤ T' * (K.X p - K.X q') := by
  have h1 := mul_le_mul_of_nonneg_left (hK.support q' p hq' hp) (sub_nonneg.2 hT)
  have h2 := mul_le_mul_of_nonneg_left (hK.support q' q hq' hq) h0
  unfold V at h1 h2
  have h3 : 0 < q' ^ 2 := pow_pos hq' 2
  refine le_of_mul_le_mul_left ?_ h3
  linarith

end Shape

namespace Native

/-- The parts of a reference curve that has layers. -/
theorem reference_layers {p : Parameters} {price depth : ℕ} {c : Curve} (h : reference p price depth = some c)
    (hne : c.layers ≠ 0) :
    p.Valid ∧ p.amplification ≠ shareScale ∧ c.frame = p.frame price ∧
      c.geometry = (p.frame price).geometry depth ∧ (p.frame price).Accepts depth := by
  unfold reference at h
  dsimp only at h
  split at h
  · cases h
  rename_i hv
  push Not at hv
  split at h
  · cases h; exact absurd rfl hne
  split at h
  swap
  · cases h
  rename_i hT
  cases h
  refine ⟨hv.1, fun ha => hT.layers_ne ?_, rfl, rfl, hT⟩
  have e : (p.frame price).share = 0 := by
    change p.share = 0; unfold Parameters.share; exact ite_eq_left ha
  unfold Frame.layers
  rw [e, Nat.mul_zero, Nat.zero_div]

/-- **An emergency settlement pays no more than a deeper curve at the same price could.** Its curve has the scale
`depth`. Add what a curve of the scale `T'` holds more at that price to the reserves the settlement leaves: they
still back the deeper curve, up to an error that doesn't depend on the sale. -/
theorem reference_deeper {p : Parameters} {price depth x y x' y' : ℕ} {c : Curve} {δ T' : ℚ}
    (h : reference p price depth = some c) (hne : c.layers ≠ 0) (hz : c.startAt price = some (x, y))
    (hq : Quoted c.geometry x y x' y') (hd : c.frame.Ample δ depth (Nat.sqrt (price * sqrtScale)))
    (hT : (depth : ℚ) ≤ T') :
    c.frame.curve.Backed T' (2 * c.frame.errors + δ / 11 + c.frame.swapLoss δ)
      (x' + (T' - depth) * c.frame.curve.X (root price)) (y' + (T' - depth) * c.frame.curve.Y (root price)) := by
  obtain ⟨hv, ha, e1, e2, hA⟩ := reference_layers h hne
  unfold Curve.startAt at hz
  rw [Option.filter_eq_some_iff] at hz
  rw [e2] at hz hq
  rw [e1] at hd ⊢
  have hs := hv.share_lt ha
  obtain ⟨h0, h1, h2⟩ := Geometry.pointAt_eq (Frame.regionAt_middle hs hA rfl hd) hz.1
  rw [Frame.middle_active hs] at h1 h2
  obtain ⟨k1, k2⟩ := Parameters.frame_core hv ha price
  have h3 := Frame.sale_backed hs hA h0 k1 k2 h1 h2 hd.deep hq
  obtain ⟨a, b, hf⟩ := Frame.rounds_curve hs hA
  exact h3.deeper hf.valid (div_pos (by exact_mod_cast h0) IntLayer.scale_pos) hT

end Native

end Dusk
