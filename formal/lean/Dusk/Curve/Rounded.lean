import Dusk.Curve.Walk
import Dusk.Curve.Native

/-!
# Quotes on the program's geometry

`Rounded` says how close the program's integer geometry is to a real curve. The geometry is seen by a
swap that pays in base, and by one that pays in quote on the curve with the tokens exchanged
(`Rounded.baseIn`, `Rounded.quoteIn`). `Rounded.backed` is the bound on one quote for both: reserves
that back the curve before it back it afterwards, up to `10 (G u + H / l)` and a second-order part.
-/

namespace Dusk

open Dusk.Directed Native

variable {K : Shape} {T G H l u τ : ℚ} {g : Geometry}

/-- The program's geometry is the real curve `K` at the scale `T`, within `G` base and `H`
quote units. -/
structure Rounded (K : Shape) (T G H : ℚ) (g : Geometry) : Prop where
  length : g.boundaries.length = K.n
  ordered : g.boundaries.Pairwise fun a b => a.1 < b.1 ∧ b.2 < a.2
  base : ∀ i (b : ℕ × ℕ), g.boundaries[i]? = some b → |(b.1 : ℚ) - T * K.X (K.price i)| ≤ G
  quote : ∀ i (b : ℕ × ℕ), g.boundaries[i]? = some b → |(b.2 : ℚ) - T * K.Y (K.price i)| ≤ H
  off : ∀ i, i ≤ K.n → K.Off T G H i (g.claim i).1 (g.claim i).2

theorem Shape.Off.mirror {g h α β : ℚ} {i : ℕ} (ho : K.Off T g h i α β) (hi : i ≤ K.n) :
    K.mirror.Off T h g (K.n - i) β α := by
  have e : K.n - (K.n - i) = i := by omega
  refine ⟨?_, ?_, fun h0 => ho.last (by omega), fun hn => ho.first ?_⟩
  · change |β - T * K.b (K.n - (K.n - i))| ≤ h; rw [e]; exact ho.quote
  · change |α - T * K.a (K.n - (K.n - i))| ≤ g; rw [e]; exact ho.base
  · change K.n - i = K.n at hn; omega

namespace Rounded

theorem exists_boundary (h : Rounded K T G H g) {i : ℕ} (hi : i < K.n) :
    ∃ b, g.boundaries[i]? = some b := ⟨_, List.getElem?_eq_getElem (h.length ▸ hi)⟩

theorem baseIn (h : Rounded K T G H g) : Near K T G H g.baseIn where
  length := by unfold Geometry.baseIn; rw [List.length_map, h.length]
  sorted := by
    unfold Geometry.baseIn; rw [List.pairwise_map]
    exact h.ordered.imp fun h => h.1
  bound i b hb := by
    unfold Geometry.baseIn at hb
    rw [List.getElem?_map, Option.map_eq_some_iff] at hb
    obtain ⟨p, hp, rfl⟩ := hb
    exact h.base i p hp
  off := h.off

theorem quoteIn (h : Rounded K T G H g) : Near K.mirror T H G g.quoteIn where
  length := by unfold Geometry.quoteIn; rw [List.length_reverse, List.length_map, h.length]; rfl
  sorted := by
    unfold Geometry.quoteIn; rw [List.pairwise_reverse, List.pairwise_map]
    exact h.ordered.imp fun h => h.2
  bound i b hb := by
    unfold Geometry.quoteIn at hb
    have hlen : i < g.boundaries.length := by
      have := (List.getElem?_eq_some_iff.1 hb).1
      rwa [List.length_reverse, List.length_map] at this
    rw [List.getElem?_reverse (by rwa [List.length_map]), List.getElem?_map, Option.map_eq_some_iff,
      List.length_map] at hb
    obtain ⟨p, hp, rfl⟩ := hb
    have := h.quote _ p hp
    rw [h.length] at this
    change |(p.2 : ℚ) - T * K.Y ((K.price (K.n - 1 - i))⁻¹)⁻¹| ≤ H
    rwa [inv_inv]
  off i hi := by
    have h1 := (h.off (K.n - i) (Nat.sub_le _ _)).mirror (Nat.sub_le _ _)
    have e : K.n - (K.n - i) = i := by change i ≤ K.n at hi; omega
    rw [e] at h1
    unfold Geometry.quoteIn
    rw [h.length]
    exact h1

/-- **One quote, in either direction.** The reserves need not be the ones the geometry was built from:
they only have to back its curve. -/
theorem backed (h : Rounded K T G H g) (hK : K.Valid) (hS : K.Strong τ) (hw : K.Within l u) (hT : 0 < T)
    (hτ : 0 < τ) (hG : 0 ≤ G) (hH : 0 ≤ H) (hn : K.n ≤ 4) (htail : ∀ i, i ≤ K.n → τ ≤ K.c i)
    {x y x' y' : ℕ} (hx : 0 < x) (hy : 0 < y) {E e B δ : ℚ} (hE : |E| ≤ e) (hb : K.Backed T E x y) (hδ : 0 < δ)
    (hB : e + 12 * (G * u + H / l) + 2 * δ ≤ B) (deep : 11 * B ^ 2 ≤ δ * (T * τ))
    (hwalk : (∃ j, g.baseIn.Walk x y x' y' j) ∨ ∃ j, g.quoteIn.Walk y x y' x' j) :
    K.Backed T (E + (10 * (G * u + H / l) + δ)) x' y' := by
  rcases hwalk with ⟨j, hwalk⟩ | ⟨j, hwalk⟩
  · exact h.baseIn.backed hK hS hw hT hτ hG hH hn htail hx hE hb hδ hB deep hwalk
  · have e : H * l⁻¹ + G / u⁻¹ = G * u + H / l := by rw [div_inv_eq_mul, ← div_eq_mul_inv]; ring
    have h1 := h.quoteIn.backed (B := B) hK.mirror hS.mirror hw.mirror hT hτ hH hG hn
      (fun i _ => htail _ (Nat.sub_le _ _)) hy hE hb.mirror hδ (by rwa [e]) deep hwalk
    rw [e] at h1
    exact h1.of_mirror

end Rounded

end Dusk
