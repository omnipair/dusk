import Dusk.Curve.Reference

/-!
A finite test for the reserve value left by **any** successful quote from
one fixed start. This uses only the integer walk. It needs no deep-liquidity
or center-region assumption. A failed test is inconclusive.

In local (offset-adjusted) coordinates, the product cannot decrease.
At a boundary the input reserve is known, so the product gives a new
integer lower bound for the output reserve. For a final move use either
the tangent at entry or the weighted arithmetic-geometric mean inequality.
-/
namespace Dusk.SaleReview
open Native

/-- The required weighted value in local coordinates is `w`. -/
def arc (a b w X Y : ℚ) : Bool :=
  decide ((b * Y ≤ a * X ∧ w ≤ a * X + b * Y) ∨
    w ≤ 0 ∨ w ^ 2 ≤ 4 * a * b * (X * Y))

def leg (g : Directed) (a b target : ℚ) (x y : ℕ) : Bool :=
  let o := g.offsets (g.region x)
  arc a b (target - a * o.1 - b * o.2) ((x : ℚ) - o.1) ((y : ℚ) - o.2)

/-- Lower bound on the output balance at a crossed boundary. -/
def floorAt (g : Directed) (x y z : ℕ) : ℕ :=
  let o := g.offsets (g.region x)
  ⌈(o.2 : ℚ) + ((x : ℚ) - o.1) * ((y : ℚ) - o.2) / ((z : ℚ) - o.1)⌉₊

def check (g : Directed) (a b target : ℚ) : ℕ → ℕ → ℕ → Bool
  | 0, _, _ => false
  | n+1, x, y => leg g a b target x y &&
      match g.bounds[g.region x]? with
      | none => true
      | some z => check g a b target n z (floorAt g x y z)

def certifies (c : Curve) (p x y : ℕ) : Bool :=
  let q := root p
  let target := (y : ℚ) + q ^ 2 * x - c.saleLoss 1 * q
  decide (0 < q) &&
    check c.geometry.baseIn (q ^ 2) 1 target 5 x y &&
    check c.geometry.quoteIn 1 (q ^ 2) target 5 y x

theorem arc_sound {a b w X Y U V : ℚ} (ha : 0 ≤ a) (hb : 0 ≤ b)
    (hu : 0 < U) (hv : 0 ≤ V) (hx : X ≤ U) (hk : X * Y ≤ U * V)
    (h : arc a b w X Y = true) : w ≤ a * U + b * V := by
  simp only [arc, decide_eq_true_eq] at h
  rcases h with ⟨hm, hw⟩ | hw | hw
  · apply hw.trans
    apply le_of_mul_le_mul_left _ hu
    have hd := mul_nonneg (sub_nonneg.mpr (hm.trans (mul_le_mul_of_nonneg_left hx ha)))
      (sub_nonneg.mpr hx)
    linarith only [hd, mul_le_mul_of_nonneg_left hk hb]
  · exact hw.trans (add_nonneg (mul_nonneg ha hu.le) (mul_nonneg hb hv))
  · have hs := mul_le_mul_of_nonneg_left hk (show 0 ≤ 4 * a * b by positivity)
    have hv' : 0 ≤ a * U + b * V := by positivity
    by_contra! hh
    have hsq := pow_lt_pow_left₀ hh hv' (show (2 : ℕ) ≠ 0 by decide)
    linarith only [hsq, hw, hs, sq_nonneg (a * U - b * V)]

variable {g : Directed} {x y z t l : ℕ} {a b target : ℚ}

/-- A lower bound at entry suffices even when the actual output reserve is higher. -/
theorem local_product (m : g.Move (g.region x) x y z t) (hl : l ≤ y) :
    ((x : ℚ) - (g.offsets (g.region x)).1) * (l - (g.offsets (g.region x)).2 : ℚ) ≤
    (z - (g.offsets (g.region x)).1 : ℚ) * (t - (g.offsets (g.region x)).2 : ℚ) := by
  have h := m.product
  have h' := mul_le_mul_of_nonneg_left
    (sub_le_sub (show (l : ℤ) ≤ y by exact_mod_cast hl) (le_refl (g.offsets (g.region x)).2)) m.base_pos.le
  exact_mod_cast h'.trans h

theorem crosses (m : g.Move (g.region x) x y z t) (hl : l ≤ y) :
    floorAt g x l z ≤ t := by
  simp only [floorAt, Nat.ceil_le]
  rw [← le_sub_iff_add_le', div_le_iff₀ m.base_pos']
  rw [mul_comm ((t : ℚ) - _)]
  exact local_product m hl

theorem ends (m : g.Move (g.region x) x y z t) (hl : l ≤ y)
    (ha : 0 ≤ a) (hb : 0 ≤ b) (ok : leg g a b target x l = true) :
    target ≤ a * z + b * t := by
  have hu := m.base_pos'
  have hv : (0 : ℚ) ≤ t - (g.offsets (g.region x)).2 := by exact_mod_cast m.quote_nonneg
  have hx : (x : ℚ) - (g.offsets (g.region x)).1 ≤ z - (g.offsets (g.region x)).1 :=
    sub_le_sub (by exact_mod_cast m.input_le) le_rfl
  unfold leg at ok
  have hh := arc_sound ha hb hu hv hx (local_product m hl) ok
  linarith only [hh]

theorem walk_value {n j : ℕ} (ha : 0 ≤ a) (hb : 0 ≤ b)
    (w : g.Walk x y z t j) (hl : l ≤ y)
    (ok : check g a b target n x l = true) : target ≤ a * z + b * t := by
  induction w generalizing l n with
  | last m =>
    cases n with
    | zero => simp [check] at ok
    | succ n =>
      rw [check, Bool.and_eq_true] at ok
      exact ends m hl ha hb ok.1
  | cross m hbnd _ ih =>
    cases n with
    | zero => simp [check] at ok
    | succ n =>
      rw [check, Bool.and_eq_true, hbnd] at ok
      exact ih (crosses m hl) ok.2

/-- For a certified starting state, the same value bound as
`Native.reference_kept` at δ = 1 holds for every successful exact-input
or exact-output quote in either direction, including extra reserves. -/
theorem sale_kept {c : Curve} {p : ℕ} (ok : certifies c p x y = true)
    (hq : Quoted c.geometry x y z t) :
    0 < root p ∧ (y : ℚ) + root p ^ 2 * x ≤ t + root p ^ 2 * z + c.saleLoss 1 * root p := by
  simp only [certifies, Bool.and_eq_true, decide_eq_true_eq] at ok
  obtain ⟨⟨hpos, hbase⟩, hquote⟩ := ok
  refine ⟨hpos, ?_⟩
  obtain ⟨u, v, hu, hv, (⟨j, w⟩ | ⟨j, w⟩)⟩ := hq.walk
  · have hw := walk_value (sq_nonneg (root p)) zero_le_one w le_rfl hbase
    have hz := mul_le_mul_of_nonneg_left (show (u : ℚ) ≤ z by exact_mod_cast hu) (sq_nonneg (root p))
    linarith only [hw, hz, show (v : ℚ) ≤ t by exact_mod_cast hv]
  · have hw := walk_value zero_le_one (sq_nonneg (root p)) w le_rfl hquote
    have hz := mul_le_mul_of_nonneg_left (show (u : ℚ) ≤ z by exact_mod_cast hu) (sq_nonneg (root p))
    linarith only [hw, hz, show (v : ℚ) ≤ t by exact_mod_cast hv]

/-- For an actual reference construction the existing constant-product
theorem handles zero layers, including its zero rounding allowance. -/
def covers (c : Curve) (p x y : ℕ) : Bool :=
  decide (c.layers = 0) || certifies c p x y

theorem reference_value {shape : Parameters} {p depth : ℕ} {c : Curve}
    (hc : reference shape p depth = some c) (hz : c.startAt p = some (x, y))
    (ok : covers c p x y = true) (hq : Quoted c.geometry x y z t) :
    0 < root p ∧ (y : ℚ) + root p ^ 2 * x ≤ t + root p ^ 2 * z + c.saleLoss 1 * root p := by
  simp only [covers, Bool.or_eq_true, decide_eq_true_eq] at ok
  rcases ok with h | h
  · exact reference_kept (δ := 1) hc hz hq (fun hn => (hn h).elim)
  · exact sale_kept h hq

end Dusk.SaleReview
