import Mathlib.Algebra.Order.Field.Basic
import Mathlib.Data.Rat.Cast.Order
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Ring

/-!
# The real curve, and reserves that cover it

The curve at scale one is a pair of functions: the base `X p` and the quote `Y p` it holds at
the square-root price `p`. Its reserves are the cheapest at their own price (`Valid.support`), and
by a margin that the full-range liquidity under the layers gives (`Strong`).

Reserves back the curve at the scale `T` when they are worth it at every price, up to an error `E`
(`Backed`). That statement names no region and no trade direction, so it can be carried from one swap
to the next. `Backed.of_price` proves it from a single price, the one at which the curve holds about
the same base: the error then grows only by a part that is quadratic in it. `Backed.of_price_margin`
keeps a part of the margin for what else happens at that price.
-/

namespace Dusk

/-- The curve at scale one. Region `i` lies between the boundary prices `price (i - 1)` and
`price i`, counted from the highest price down. Within it `X p = a i + c i / p` and
`Y p = b i + c i * p`. All prices are square roots. -/
structure Shape where
  /-- Number of boundaries. -/
  n : ℕ
  price : ℕ → ℚ
  a : ℕ → ℚ
  b : ℕ → ℚ
  c : ℕ → ℚ
  X : ℚ → ℚ
  Y : ℚ → ℚ

namespace Shape

/-- Value of the curve's reserves in quote at its own price. -/
def V (K : Shape) (p : ℚ) : ℚ := K.Y p + p ^ 2 * K.X p

/-- `p` is a price of region `i`. -/
structure In (K : Shape) (i : ℕ) (p : ℚ) : Prop where
  pos : 0 < p
  lower : i < K.n → K.price i ≤ p
  upper : 0 < i → p ≤ K.price (i - 1)

structure Valid (K : Shape) : Prop where
  price_pos : ∀ i, i < K.n → 0 < K.price i
  price_anti : ∀ i j, i ≤ j → j < K.n → K.price j ≤ K.price i
  c_pos : ∀ i, i ≤ K.n → 0 < K.c i
  /-- Above every layer the curve holds no idle base, below every layer no idle quote. -/
  first : K.a 0 = 0
  last : K.b K.n = 0
  X_eq : ∀ i, i ≤ K.n → ∀ p, K.In i p → K.X p = K.a i + K.c i / p
  Y_eq : ∀ i, i ≤ K.n → ∀ p, K.In i p → K.Y p = K.b i + K.c i * p
  X_pos : ∀ p, 0 < p → 0 < K.X p
  Y_pos : ∀ p, 0 < p → 0 < K.Y p
  /-- At its own price no point of the curve is worth more than any other. -/
  support : ∀ p q, 0 < p → 0 < q → K.V p ≤ K.Y q + p ^ 2 * K.X q

variable {K : Shape}

namespace Valid

theorem V_eq (hK : K.Valid) {i : ℕ} (hi : i ≤ K.n) {p : ℚ} (hp : K.In i p) :
    K.V p = K.b i + p ^ 2 * K.a i + 2 * p * K.c i := by
  have h0 := hp.pos
  unfold V
  rw [hK.X_eq i hi p hp, hK.Y_eq i hi p hp]
  field_simp
  ring

theorem V_pos (hK : K.Valid) {p : ℚ} (hp : 0 < p) : 0 < K.V p :=
  add_pos (hK.Y_pos p hp) (mul_pos (pow_pos hp 2) (hK.X_pos p hp))

theorem in_lower (hK : K.Valid) {i : ℕ} (hi : i < K.n) : K.In i (K.price i) :=
  ⟨hK.price_pos i hi, fun _ => le_rfl, fun _ => hK.price_anti _ _ (Nat.sub_le i 1) hi⟩

theorem in_upper (hK : K.Valid) {i : ℕ} (h0 : 0 < i) (hi : i ≤ K.n) : K.In i (K.price (i - 1)) :=
  ⟨hK.price_pos _ (by omega), fun h => hK.price_anti _ _ (Nat.sub_le i 1) h, fun _ => le_rfl⟩

/-- A higher price holds less base and more quote. -/
theorem X_anti (hK : K.Valid) {p q : ℚ} (hp : 0 < p) (hpq : p ≤ q) : K.X q ≤ K.X p := by
  rcases hpq.eq_or_lt with rfl | hlt
  · exact le_rfl
  have h1 := hK.support p q hp (hp.trans hlt)
  have h2 := hK.support q p (hp.trans hlt) hp
  unfold V at h1 h2
  have h3 : 0 < q ^ 2 - p ^ 2 := by nlinarith
  by_contra hcon
  rw [not_le] at hcon
  nlinarith [mul_pos h3 (sub_pos.2 hcon)]

end Valid

/-! ## The other direction

Swapping the two tokens inverts the price and reverses the regions. A quote that takes quote
in is a quote that takes base in on this curve. -/

def mirror (K : Shape) : Shape where
  n := K.n
  price i := (K.price (K.n - 1 - i))⁻¹
  a i := K.b (K.n - i)
  b i := K.a (K.n - i)
  c i := K.c (K.n - i)
  X p := K.Y p⁻¹
  Y p := K.X p⁻¹

theorem In.of_mirror {i : ℕ} {p : ℚ} (hK : K.Valid) (hi : i ≤ K.n) (h : K.mirror.In i p) :
    K.In (K.n - i) p⁻¹ := by
  refine ⟨inv_pos.2 h.pos, fun hlt => ?_, fun hlt => ?_⟩
  · have h1 := h.upper (by omega)
    have h2 : K.n - 1 - (i - 1) = K.n - i := by omega
    change p ≤ (K.price (K.n - 1 - (i - 1)))⁻¹ at h1
    rw [h2] at h1
    exact (le_inv_comm₀ h.pos (hK.price_pos _ hlt)).1 h1
  · have h1 := h.lower (show i < K.n by omega)
    have h2 : K.n - i - 1 = K.n - 1 - i := by omega
    change (K.price (K.n - 1 - i))⁻¹ ≤ p at h1
    rw [h2]
    exact (inv_le_comm₀ (hK.price_pos _ (by omega)) h.pos).1 h1

theorem Valid.mirror (hK : K.Valid) : K.mirror.Valid where
  price_pos i hi := inv_pos.2 (hK.price_pos _ (by change i < K.n at hi; omega))
  price_anti i j hij hj := by
    change j < K.n at hj
    change (K.price (K.n - 1 - j))⁻¹ ≤ (K.price (K.n - 1 - i))⁻¹
    exact inv_anti₀ (hK.price_pos _ (by omega)) (hK.price_anti _ _ (by omega) (by omega))
  c_pos i hi := hK.c_pos _ (Nat.sub_le _ _)
  first := hK.last
  last := by change K.a (K.n - K.n) = 0; rw [Nat.sub_self]; exact hK.first
  X_eq i hi p hp := by
    have := hK.Y_eq _ (Nat.sub_le K.n i) _ (hp.of_mirror hK hi)
    change K.Y p⁻¹ = K.b (K.n - i) + K.c (K.n - i) / p
    rw [this, div_eq_mul_inv]
  Y_eq i hi p hp := by
    have := hK.X_eq _ (Nat.sub_le K.n i) _ (hp.of_mirror hK hi)
    change K.X p⁻¹ = K.a (K.n - i) + K.c (K.n - i) * p
    rw [this, div_inv_eq_mul]
  X_pos p hp := hK.Y_pos _ (inv_pos.2 hp)
  Y_pos p hp := hK.X_pos _ (inv_pos.2 hp)
  support p q hp hq := by
    have h := hK.support p⁻¹ q⁻¹ (inv_pos.2 hp) (inv_pos.2 hq)
    unfold V at h ⊢
    change K.X p⁻¹ + p ^ 2 * K.Y p⁻¹ ≤ K.X q⁻¹ + p ^ 2 * K.Y q⁻¹
    have h1 := mul_le_mul_of_nonneg_left h (sq_nonneg p)
    have e : ∀ s t : ℚ, p ^ 2 * (s + p⁻¹ ^ 2 * t) = t + p ^ 2 * s := by intro s t; field_simp; ring
    rwa [e, e] at h1

/-! ## Reserves that back the curve -/

/-- Full-range liquidity `τ` lies under the rest of the curve. The curve's reserves at a price `q` are
then dearer at another price `p` than its reserves at `p`, by at least what that liquidity loses. -/
def Strong (K : Shape) (τ : ℚ) : Prop :=
  ∀ p q, 0 < p → 0 < q → K.V p + τ * (q - p) ^ 2 / q ≤ K.Y q + p ^ 2 * K.X q

namespace Strong

variable {τ : ℚ}

/-- The other trade direction sees the same margin. -/
theorem mirror (hS : K.Strong τ) : K.mirror.Strong τ := by
  intro p q hp hq
  have h1 := mul_le_mul_of_nonneg_left (hS p⁻¹ q⁻¹ (inv_pos.2 hp) (inv_pos.2 hq)) (sq_nonneg p)
  unfold V at h1 ⊢
  change K.X p⁻¹ + p ^ 2 * K.Y p⁻¹ + τ * (q - p) ^ 2 / q ≤ K.X q⁻¹ + p ^ 2 * K.Y q⁻¹
  have e1 : p ^ 2 * (K.Y p⁻¹ + p⁻¹ ^ 2 * K.X p⁻¹ + τ * (q⁻¹ - p⁻¹) ^ 2 / q⁻¹) =
      K.X p⁻¹ + p ^ 2 * K.Y p⁻¹ + τ * (q - p) ^ 2 / q := by field_simp; ring
  have e2 : p ^ 2 * (K.Y q⁻¹ + p⁻¹ ^ 2 * K.X q⁻¹) = K.X q⁻¹ + p ^ 2 * K.Y q⁻¹ := by field_simp; ring
  rwa [e1, e2] at h1

end Strong

/-- The reserves `(x, y)` are worth the curve at the scale `T`, at every price, less at most `E` quote per
unit of the square-root price. With a negative `E` they are worth more than the curve. -/
def Backed (K : Shape) (T E x y : ℚ) : Prop := ∀ p, 0 < p → T * K.V p ≤ y + p ^ 2 * x + E * p

namespace Backed

variable {T E x y τ : ℚ}

/-- More reserves back the curve as well. -/
theorem mono {E' x' y' : ℚ} (h : K.Backed T E x y) (hE : E ≤ E') (hx : x ≤ x') (hy : y ≤ y') :
    K.Backed T E' x' y' := by
  intro p hp
  have h1 := h p hp
  have h2 := mul_le_mul_of_nonneg_left hx (sq_nonneg p)
  have h3 := mul_le_mul_of_nonneg_right hE hp.le
  linarith

/-- Reserves that hold at least the part `ρ` of others back the part `ρ` of their curve. -/
theorem part {ρ x' y' : ℚ} (h : K.Backed T E x y) (hρ : 0 ≤ ρ) (hx : ρ * x ≤ x') (hy : ρ * y ≤ y') :
    K.Backed (ρ * T) (ρ * E) x' y' := by
  intro p hp
  have h1 := mul_le_mul_of_nonneg_left (h p hp) hρ
  have h2 := mul_le_mul_of_nonneg_left hx (sq_nonneg p)
  linarith

/-- Reserves that back a curve that is large against the error are positive. -/
theorem base_pos (h : K.Backed T E x y) (hV : ∀ p, 0 < p → 2 * τ * p ≤ K.V p) (hT : 0 < T)
    (hE : E < 2 * (T * τ)) : 0 < x := by
  by_contra hx
  rw [not_lt] at hx
  have hr : 0 < 2 * (T * τ) - E := sub_pos.2 hE
  have hp : 0 < (|y| + 1) / (2 * (T * τ) - E) := by positivity
  have h1 := h _ hp
  have h2 := mul_le_mul_of_nonneg_left (hV _ hp) hT.le
  have h3 : (|y| + 1) / (2 * (T * τ) - E) * (2 * (T * τ) - E) = |y| + 1 := div_mul_cancel₀ _ hr.ne'
  generalize (|y| + 1) / (2 * (T * τ) - E) = p at *
  have h4 := mul_nonpos_of_nonneg_of_nonpos (sq_nonneg p) hx
  linarith [le_abs_self y]

/-- The statement is the same with the two tokens exchanged. -/
theorem mirror (h : K.Backed T E x y) : K.mirror.Backed T E y x := by
  intro p hp
  have h1 := mul_le_mul_of_nonneg_left (h p⁻¹ (inv_pos.2 hp)) (sq_nonneg p)
  have e1 : p ^ 2 * (T * K.V p⁻¹) = T * K.mirror.V p := by
    change p ^ 2 * (T * (K.Y p⁻¹ + p⁻¹ ^ 2 * K.X p⁻¹)) = T * (K.X p⁻¹ + p ^ 2 * K.Y p⁻¹)
    field_simp; ring
  have e2 : p ^ 2 * (y + p⁻¹ ^ 2 * x + E * p⁻¹) = x + p ^ 2 * y + E * p := by field_simp; ring
  rwa [e1, e2] at h1

theorem of_mirror (h : K.mirror.Backed T E y x) : K.Backed T E x y := by
  intro p hp
  have h1 := mul_le_mul_of_nonneg_left (h p⁻¹ (inv_pos.2 hp)) (sq_nonneg p)
  have e1 : p ^ 2 * (T * K.mirror.V p⁻¹) = T * K.V p := by
    change p ^ 2 * (T * (K.X p⁻¹⁻¹ + p⁻¹ ^ 2 * K.Y p⁻¹⁻¹)) = T * (K.Y p + p ^ 2 * K.X p)
    rw [inv_inv]; field_simp; ring
  have e2 : p ^ 2 * (x + p⁻¹ ^ 2 * y + E * p⁻¹) = y + p ^ 2 * x + E * p := by field_simp; ring
  rwa [e1, e2] at h1

theorem quote_pos (h : K.Backed T E x y) (hV : ∀ p, 0 < p → 2 * τ * p ≤ K.V p) (hT : 0 < T)
    (hE : E < 2 * (T * τ)) : 0 < y := by
  refine h.mirror.base_pos (τ := τ) (fun p hp => ?_) hT hE
  have h1 := mul_le_mul_of_nonneg_left (hV p⁻¹ (inv_pos.2 hp)) (sq_nonneg p)
  have e1 : p ^ 2 * K.V p⁻¹ = K.mirror.V p := by
    change p ^ 2 * (K.Y p⁻¹ + p⁻¹ ^ 2 * K.X p⁻¹) = K.X p⁻¹ + p ^ 2 * K.Y p⁻¹
    field_simp; ring
  have e2 : p ^ 2 * (2 * τ * p⁻¹) = 2 * τ * p := by field_simp
  rwa [e1, e2] at h1

/-- What the bound at one price can miss at another, against what the curve gains there. -/
theorem shift {A F m d p q : ℚ} (hA : 0 < A) (hp : 0 < p) (hq : 0 < q) (hd : d ^ 2 = (q - p) ^ 2)
    (hd0 : 0 ≤ d) (big : 2 * F + m ≤ A) (hm : 2 * m ≤ A) :
    d * F + m * d ^ 2 / q ≤ F ^ 2 / A * p + A * d ^ 2 / q := by
  have h1 : 0 ≤ d ^ 2 / q := by positivity
  have h2 := mul_le_mul_of_nonneg_right hm h1
  have e1 : m * d ^ 2 / q = m * (d ^ 2 / q) := by ring
  have e2 : A * d ^ 2 / q = A * (d ^ 2 / q) := by ring
  rw [e1, e2]
  rcases le_total q (2 * p) with h | h
  · have h3 := mul_le_mul_of_nonneg_left h (show 0 ≤ F ^ 2 / A by positivity)
    have e : F ^ 2 / A * q / 2 + A * (d ^ 2 / q) / 2 - d * F = (A * d - F * q) ^ 2 / (2 * A * q) := by
      field_simp; ring
    have h4 : 0 ≤ (A * d - F * q) ^ 2 / (2 * A * q) := by positivity
    linarith
  · have h3 : q / 2 ≤ d := by
      refine le_of_sq_le_sq ?_ hd0
      rw [hd]
      exact pow_le_pow_left₀ (by positivity) (by linarith) 2
    have h4 : d / 2 ≤ d ^ 2 / q := by
      rw [le_div_iff₀ hq]
      have := mul_le_mul_of_nonneg_left h3 hd0
      linarith
    have h5 := mul_le_mul_of_nonneg_left h4 (show 0 ≤ A - m by linarith)
    have h6 := mul_le_mul_of_nonneg_right (show 2 * F ≤ A - m by linarith) hd0
    have h7 : 0 ≤ F ^ 2 / A * p := by positivity
    linarith

/-- Reserves that are worth the curve at the price `q`, up to `E`, and hold about the curve's base there, are
worth it at every price, up to a part that is quadratic in the two errors. That takes the part `A` of the
margin `T τ`, and leaves the rest. -/
theorem of_price_margin {q e m A p : ℚ} (hS : K.Strong τ) (hT : 0 < T) (hA : 0 < A) (hq : 0 < q)
    (hv : T * K.V q ≤ y + q ^ 2 * x + E * q) (hE : |E| ≤ e) (hx : |T * K.X q - x| * q ≤ m)
    (big : 2 * (e + 2 * m) + m ≤ A) (hp : 0 < p) :
    T * K.V p + (T * τ - A) * (q - p) ^ 2 / q ≤ y + p ^ 2 * x + (E + (e + 2 * m) ^ 2 / A) * p := by
  have he : 0 ≤ e := (abs_nonneg E).trans hE
  have hm : 0 ≤ m := le_trans (by positivity) hx
  have h1 := mul_le_mul_of_nonneg_left (hS p q hp hq) hT.le
  unfold V at h1 hv ⊢
  set δ := T * K.X q - x with hδ
  -- The two errors at the price `p`.
  have h2 : (q - p) * (E - (p + q) * δ) ≤ |q - p| * (e + 2 * m) + m * |q - p| ^ 2 / q := by
    have h3 : (q - p) * (E - (p + q) * δ) ≤ |q - p| * (|E| + (p + q) * |δ|) := by
      refine (le_abs_self _).trans ?_
      rw [abs_mul]
      refine mul_le_mul_of_nonneg_left ((abs_sub _ _).trans ?_) (abs_nonneg _)
      rw [abs_mul, abs_of_pos (add_pos hp hq)]
    have h4 : (p + q) * |δ| ≤ 2 * m + m * |q - p| / q := by
      have h5 : |δ| ≤ m / q := (le_div_iff₀ hq).2 hx
      have h6 : p + q ≤ 2 * q + |q - p| := by have := neg_abs_le (q - p); linarith
      calc (p + q) * |δ| ≤ (2 * q + |q - p|) * (m / q) :=
            mul_le_mul h6 h5 (abs_nonneg _) (by positivity)
        _ = 2 * m + m * |q - p| / q := by field_simp
    have h5 := mul_le_mul_of_nonneg_left (show |E| + (p + q) * |δ| ≤ e + 2 * m + m * |q - p| / q by linarith)
      (abs_nonneg (q - p))
    have e1 : |q - p| * (e + 2 * m + m * |q - p| / q) = |q - p| * (e + 2 * m) + m * |q - p| ^ 2 / q := by ring
    linarith
  have h3 := shift (m := m) (d := |q - p|) (F := e + 2 * m) hA hp hq (sq_abs _) (abs_nonneg _)
    big (by linarith)
  rw [sq_abs] at h2 h3
  have e1 : T * (K.Y p + p ^ 2 * K.X p + τ * (q - p) ^ 2 / q) =
      T * (K.Y p + p ^ 2 * K.X p) + (T * τ - A) * (q - p) ^ 2 / q + A * (q - p) ^ 2 / q := by ring
  have e2 : T * (K.Y q + p ^ 2 * K.X q) = T * (K.Y q + q ^ 2 * K.X q) + (p ^ 2 - q ^ 2) * (x + δ) := by
    rw [hδ]; ring
  have e3 : (q - p) * (E - (p + q) * δ) = E * q - E * p + (p ^ 2 - q ^ 2) * δ := by ring
  linarith

/-- **One price is enough.** The same with the whole margin. -/
theorem of_price {q e m : ℚ} (hS : K.Strong τ) (hT : 0 < T) (hτ : 0 < τ) (hq : 0 < q)
    (hv : T * K.V q ≤ y + q ^ 2 * x + E * q) (hE : |E| ≤ e) (hx : |T * K.X q - x| * q ≤ m)
    (big : 2 * (e + 2 * m) + m ≤ T * τ) : K.Backed T (E + (e + 2 * m) ^ 2 / (T * τ)) x y := by
  intro p hp
  have := of_price_margin hS hT (mul_pos hT hτ) hq hv hE hx big hp
  rwa [sub_self, zero_mul, zero_div, add_zero] at this

end Backed

end Shape

end Dusk
