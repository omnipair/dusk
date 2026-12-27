import Dusk.Curve.Placement
import Dusk.Curve.Quote

/-!
# A quote against the real curve

A quote walks through the regions of the integer curve and rounds in the pool's favour in each
of them. The integer claims and boundaries are themselves rounded, so a region's product is
not exactly the real curve's, and each crossing may start the next region with a little less
than its full product.

`Near.backed` bounds the total. If the reserves back the real curve up to `E` before the quote, they
back it up to `E + 10 (G u + H / l) + δ` afterwards, whatever the amount and however many regions the
quote crosses. The reserves need not be the ones the curve was built from, so the bound holds for
every swap of a series on one curve. `δ` is a second-order part, quadratic in the errors and small on a
large curve.
-/

namespace Dusk

open Dusk.Directed

variable {K : Shape} {T G H l u τ : ℚ} {g : Directed}

/-- `g` is the real curve `K` at the scale `T`, seen by a swap that pays in `K`'s base token:
its boundaries and claims are within `G` of the input and `H` of the output token. -/
structure Near (K : Shape) (T G H : ℚ) (g : Directed) : Prop where
  length : g.bounds.length = K.n
  sorted : g.bounds.Pairwise (· < ·)
  bound : ∀ i (b : ℕ), g.bounds[i]? = some b → |(b : ℚ) - T * K.X (K.price i)| ≤ G
  off : ∀ i, i ≤ K.n → K.Off T G H i (g.offsets i).1 (g.offsets i).2

theorem Directed.Move.base_pos' {i x y x' y' : ℕ} (h : g.Move i x y x' y') :
    0 < (x' : ℚ) - (g.offsets i).1 := by
  have h1 := h.base_pos
  have h2 := h.input_le
  have : (0 : ℤ) < (x' : ℤ) - (g.offsets i).1 := by omega
  exact_mod_cast this

/-- What `11 B² ≤ δ A` says about sizes, when `B` is at least `δ`. -/
theorem large_of_deep {A B δ : ℚ} (hδ : 0 < δ) (hB : δ ≤ B) (h : 11 * B ^ 2 ≤ δ * A) : 11 * B ≤ A := by
  refine le_of_mul_le_mul_left ?_ hδ
  have := mul_le_mul_of_nonneg_left hB (show 0 ≤ B by linarith)
  linarith

/-- One region of a quote, from a price of the region that holds about the base before it to any price of
the region after it. -/
theorem Near.step (h : Near K T G H g) (hK : K.Valid) (hw : K.Within l u) (hG : 0 ≤ G) (hH : 0 ≤ H)
    {i x y x' y' : ℕ} (hi : i ≤ K.n) (hm : g.Move i x y x' y') {q q' E e B δ : ℚ}
    (hq : K.In i q) (hE : |E| ≤ e) (hx : |T * K.X q - x| * q ≤ G * u) (hv : T * K.V q ≤ y + q ^ 2 * x + E * q)
    (hδ : 0 < δ) (hB : e + 2 * (G * u + H / l) + δ ≤ B) (deep : 11 * B ^ 2 ≤ δ * (T * K.c i))
    (hq' : K.In i q') :
    T * K.V q' ≤ y' + q' ^ 2 * x' + (E + (2 * (G * u + H / l) + 2 / 11 * δ)) * q' := by
  have hM : 0 ≤ G * u + H / l := by have := hw.l_pos; have := hw.u_pos; positivity
  have he : 0 ≤ e := (abs_nonneg E).trans hE
  have hlarge := large_of_deep hδ (by linarith) deep
  have h1 := (h.off i hi).held hK hw hi hG hH hq hE hx hv (by linarith)
  have h2 : ((x : ℚ) - (g.offsets i).1) * (y - (g.offsets i).2) ≤
      (x' - (g.offsets i).1) * (y' - (g.offsets i).2) := by exact_mod_cast hm.product
  have h3 := (h.off i hi).value (x := x') (y := y') (F := E + (G * u + H / l) + δ / 11) hK hw hi hG hH hq'
  generalize G * u + H / l = M at *
  generalize T * K.c i = A at *
  obtain ⟨hE1, hE2⟩ := abs_le.1 hE
  have hA : 0 < A := by linarith
  -- The product is short of `A²` by little more than `(E + M) A`, and the rest is second order.
  have h4 : 2 * M * (e + 2 * M) ≤ δ / 11 * A := by
    have : 2 * M * (e + 2 * M) ≤ B * B := mul_le_mul (by linarith) (by linarith) (by positivity) (by linarith)
    linarith
  have h5 : (E + M + δ / 11) ^ 2 / A ≤ δ / 11 := by
    rw [div_le_iff₀ hA]
    have : (E + M + δ / 11) ^ 2 ≤ B ^ 2 := sq_le_sq' (by linarith) (by linarith)
    linarith
  refine (h3 hA (by linarith) (by linarith) hm.base_pos' (by linarith)).trans ?_
  have := mul_le_mul_of_nonneg_right h5 hq'.pos.le
  linarith

/-- The walk ends at a price that holds about the base left, and the reserves are worth the curve there. -/
theorem Near.walk (h : Near K T G H g) (hK : K.Valid) (hw : K.Within l u) (hT : 0 < T) (hG : 0 ≤ G)
    (hH : 0 ≤ H) {Z z B δ : ℚ} (hδ : 0 < δ) (hB : z + 2 * (G * u + H / l) + δ ≤ B)
    (deep : ∀ i, i ≤ K.n → 11 * B ^ 2 ≤ δ * (T * K.c i)) {x y x' y' j : ℕ} (hwalk : g.Walk x y x' y' j) :
    ∀ q E, K.In (g.region x) q → |T * K.X q - x| * q ≤ G * u → T * K.V q ≤ y + q ^ 2 * x + E * q →
      E + ((K.n + 1 - g.region x : ℕ) : ℚ) * (2 * (G * u + H / l) + 2 / 11 * δ) ≤ Z →
      |E| + ((K.n + 1 - g.region x : ℕ) : ℚ) * (2 * (G * u + H / l) + 2 / 11 * δ) ≤ z →
      ∃ q', 0 < q' ∧ |T * K.X q' - x'| * q' ≤ G * u ∧ T * K.V q' ≤ y' + q' ^ 2 * x' + Z * q' := by
  have hM : 0 ≤ G * u + H / l := by have := hw.l_pos; have := hw.u_pos; positivity
  have hbounds : ∀ i, i < K.n → ∃ b, g.bounds[i]? = some b := fun i hi =>
    ⟨_, List.getElem?_eq_getElem (h.length ▸ hi)⟩
  induction hwalk with
  | @last x y x' y' hm =>
    intro q E hq hx hv hZ hz
    have hr : g.region x ≤ K.n := h.length ▸ region_le x
    obtain ⟨k, hk⟩ : ∃ k, K.n + 1 - g.region x = k + 1 := ⟨K.n - g.region x, by omega⟩
    rw [hk] at hZ hz
    push_cast at hZ hz
    have h1 : 0 ≤ (k : ℚ) * (2 * (G * u + H / l) + 2 / 11 * δ) := by positivity
    obtain ⟨q', hq', he⟩ := hw.exists_price (i := g.region x) (x := x') hK hT hr hG
      (fun h0 => by
        have h2 := hm.base_pos'
        rw [(h.off _ hr).first h0] at h2
        linarith)
      (fun h0 => by
        obtain ⟨c, hc⟩ := hbounds (g.region x - 1) (by omega)
        have h2 : (c : ℚ) ≤ x' := by exact_mod_cast (bound_le (by omega) hc).trans hm.input_le
        linarith [(abs_le.1 (h.bound _ _ hc)).1])
      (fun hlt => by
        obtain ⟨c, hc⟩ := hbounds _ hlt
        have h2 : (x' : ℚ) ≤ c := by exact_mod_cast hm.inside c hc
        linarith [(abs_le.1 (h.bound _ _ hc)).2])
    refine ⟨q', hq'.pos, he,
      (h.step hK hw hG hH hr hm hq le_rfl hx hv hδ (by linarith) (deep _ hr) hq').trans ?_⟩
    have := mul_le_mul_of_nonneg_right
      (show E + (2 * (G * u + H / l) + 2 / 11 * δ) ≤ Z by linarith) hq'.pos.le
    linarith
  | @cross x y xm ym x' y' j hm hb _ ih =>
    intro q E hq hx hv hZ hz
    have hlt : g.region x < K.n := by rw [← h.length]; exact (List.getElem?_eq_some_iff.1 hb).1
    have hreg := region_bound h.sorted hb
    obtain ⟨k, hk⟩ : ∃ k, K.n + 1 - g.region x = k + 1 := ⟨K.n - g.region x, by omega⟩
    rw [hk] at hZ hz
    push_cast at hZ hz
    have h1 : 0 ≤ (k : ℚ) * (2 * (G * u + H / l) + 2 / 11 * δ) := by positivity
    have h2 : |E + (2 * (G * u + H / l) + 2 / 11 * δ)| ≤ |E| + (2 * (G * u + H / l) + 2 / 11 * δ) :=
      (abs_add_le _ _).trans (by rw [abs_of_nonneg (show 0 ≤ 2 * (G * u + H / l) + 2 / 11 * δ by positivity)])
    have h3 : K.n + 1 - (g.region x + 1) = k := by omega
    refine ih (K.price (g.region x)) (E + (2 * (G * u + H / l) + 2 / 11 * δ)) ?_ ?_
      (h.step hK hw hG hH hlt.le hm hq le_rfl hx hv hδ (by linarith) (deep _ hlt.le) (hK.in_lower hlt)) ?_ ?_
    · rw [hreg]; exact hK.in_upper (Nat.succ_pos _) hlt
    · rw [abs_sub_comm]
      exact mul_le_mul (h.bound _ _ hb) (hw.upper _ hlt) (hK.price_pos _ hlt).le hG
    · rw [hreg, h3]; linarith
    · rw [hreg, h3]; linarith

/-- **One quote.** Reserves that back the curve up to `E` do so up to `10 (G u + H / l)` more after it, and
a second-order part `δ`. `E` may be negative: reserves that are worth more than the curve stay so. -/
theorem Near.backed (h : Near K T G H g) (hK : K.Valid) (hS : K.Strong τ) (hw : K.Within l u) (hT : 0 < T)
    (hτ : 0 < τ) (hG : 0 ≤ G) (hH : 0 ≤ H) (hn : K.n ≤ 4) (htail : ∀ i, i ≤ K.n → τ ≤ K.c i)
    {x y x' y' j : ℕ} (hx0 : 0 < x) {E e B δ : ℚ} (hE : |E| ≤ e) (hb : K.Backed T E x y) (hδ : 0 < δ)
    (hB : e + 12 * (G * u + H / l) + 2 * δ ≤ B) (deep : 11 * B ^ 2 ≤ δ * (T * τ))
    (hwalk : g.Walk x y x' y' j) : K.Backed T (E + (10 * (G * u + H / l) + δ)) x' y' := by
  have hA : 0 < T * τ := mul_pos hT hτ
  have hr : g.region x ≤ K.n := h.length ▸ region_le x
  have hm : G * u ≤ G * u + H / l := le_add_of_nonneg_right (by have := hw.l_pos; positivity)
  have hM : 0 ≤ G * u + H / l := by have := hw.l_pos; have := hw.u_pos; positivity
  have he : 0 ≤ e := (abs_nonneg E).trans hE
  have hlarge := large_of_deep hδ (by linarith) deep
  have hbounds : ∀ i, i < K.n → ∃ b, g.bounds[i]? = some b := fun i hi =>
    ⟨_, List.getElem?_eq_getElem (h.length ▸ hi)⟩
  obtain ⟨q, hq, hx⟩ := hw.exists_price (i := g.region x) (x := x) hK hT hr hG (fun _ => by exact_mod_cast hx0)
    (fun h0 => by
      obtain ⟨c, hc⟩ := hbounds (g.region x - 1) (by omega)
      have h2 : (c : ℚ) ≤ x := by exact_mod_cast bound_le (by omega) hc
      linarith [(abs_le.1 (h.bound _ _ hc)).1])
    (fun hlt => by
      obtain ⟨c, hc⟩ := hbounds _ hlt
      have h2 : (x : ℚ) ≤ c := by exact_mod_cast (lt_bound hc).le
      linarith [(abs_le.1 (h.bound _ _ hc)).2])
  have h3 : ((K.n + 1 - g.region x : ℕ) : ℚ) ≤ 5 := by exact_mod_cast (show K.n + 1 - g.region x ≤ 5 by omega)
  have h4 := mul_le_mul_of_nonneg_right h3 (show 0 ≤ 2 * (G * u + H / l) + 2 / 11 * δ by positivity)
  obtain ⟨q', hq', hx', hv'⟩ := h.walk hK hw hT hG hH hδ (Z := E + 10 * (G * u + H / l) + 10 / 11 * δ)
    (z := e + 10 * (G * u + H / l) + 10 / 11 * δ) (B := B)
    (by linarith) (fun i hi => deep.trans (mul_le_mul_of_nonneg_left
      (mul_le_mul_of_nonneg_left (htail i hi) hT.le) hδ.le)) hwalk q E hq hx (hb q hq.pos) (by linarith)
    (by linarith)
  generalize G * u + H / l = M at *
  obtain ⟨hE1, hE2⟩ := abs_le.1 hE
  refine (Shape.Backed.of_price hS hT hτ hq' hv' (e := e + 10 * M + 10 / 11 * δ) (m := M)
    (abs_le.2 ⟨by linarith, by linarith⟩) (hx'.trans hm) (by linarith)).mono ?_ le_rfl le_rfl
  have h5 : (e + 10 * M + 10 / 11 * δ + 2 * M) ^ 2 / (T * τ) ≤ δ / 11 := by
    rw [div_le_iff₀ hA]
    have : (e + 10 * M + 10 / 11 * δ + 2 * M) ^ 2 ≤ B ^ 2 := pow_le_pow_left₀ (by positivity) (by linarith) 2
    linarith
  linarith

end Dusk
