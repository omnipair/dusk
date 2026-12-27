import Dusk.Arithmetic.Price
import Dusk.Curve.Search

/-!
# Fees the pool exchanges with its hedge vaults

A compounded fee stays in the pool and belongs to every holder. The vaults take their part of it in
their own token: `apply_compounded_srlp_fee_to_end` lets the ordinary reserves keep that part of the fee
and pay its worth in the other token, at the curve's spot price where the swap ended.

At that price nothing is lost, but the exchange moves the reserves along the tangent of the curve and
not along the curve, so the curve through them is a little smaller. The difference is quadratic in the size
of the exchange, and the pool's own part of the fee makes up for it unless the vaults own nearly the whole
pool. `Compounded` is the program's step with that condition, and `Rounded.compounded` shows that the
reserves still back the curve.
-/

namespace Dusk

/-! ## The exchange on the real curve

All amounts are in units of the geometric mean of the two tokens. The pool pays `θ` in one token and
receives `B` in the other, and `h` is half of the curve's depth. -/

/-- An exchange is covered at every price as soon as this holds. `z` is the ratio of the two square-root
prices. -/
theorem exchange_le {B h θ z : ℚ} (hB : 0 ≤ B) (hh : 0 < h) (hθ : θ * (B + h) ≤ B * h) :
    θ ≤ B * z ^ 2 + h * (1 - z) ^ 2 := by
  have h1 := sq_nonneg ((B + h) * z - h)
  refine le_of_mul_le_mul_right ?_ (show 0 < B + h by linarith)
  have e : (B * z ^ 2 + h * (1 - z) ^ 2) * (B + h) = ((B + h) * z - h) ^ 2 + B * h := by ring
  linarith

/-- A fee in base: `A` is exchanged and `R` is the pool's own. The pool's effective reserves are `X` in the
fee's token and `Y` in the other. -/
theorem sold_covers {A R H X Y e τ : ℚ} (hH : 0 < H) (hA : 0 ≤ A) (hR : 0 ≤ R) (he : 0 ≤ e) (hτ1 : τ ≤ 1)
    (hX : 19 / 20 * H ≤ X) (hX' : τ * X ≤ 21 / 20 * H) (heX : 10 * e ≤ X) (hY : Y ≤ X + e)
    (h1 : 10 * A ≤ τ * X) (h2 : 20 * A ^ 2 ≤ τ * X * R) :
    (A * Y / X - e ^ 2 / H) * (A + R + H / 2) ≤ (A + R) * (H / 2) := by
  have hX0 : 0 < X := by linarith
  have k1 : A * Y / X ≤ A + A * e / X := by
    rw [div_le_iff₀ hX0]
    have := mul_le_mul_of_nonneg_left hY hA
    have e1 : (A + A * e / X) * X = A * X + A * e := by field_simp
    linarith
  have k2 : A * e / X ≤ R / 20 + e ^ 2 / H := by
    have h3 : τ * X * R ≤ X * R := mul_le_mul_of_nonneg_right (mul_le_of_le_one_left hX0.le hτ1) hR
    have h4 : 0 ≤ e ^ 2 / H := by positivity
    have h5 : e ^ 2 / H * H = e ^ 2 := by field_simp
    have h6 := mul_le_mul_of_nonneg_left hX h4
    rw [div_le_iff₀ hX0]
    have := sq_nonneg (A - e / 2)
    have := sq_nonneg e
    linarith
  have k3 : A * e / X ≤ A / 10 := by
    rw [div_le_iff₀ hX0]
    have := mul_le_mul_of_nonneg_left heX hA
    linarith
  have k4 : 0 ≤ e ^ 2 / H := by positivity
  have k5 : 20 * A ^ 2 ≤ 21 / 20 * H * R := h2.trans (mul_le_mul_of_nonneg_right hX' hR)
  have k6 := mul_le_mul_of_nonneg_right (show A ≤ 21 / 200 * H by linarith) hR
  generalize A * Y / X = θ at *
  generalize A * e / X = d at *
  generalize e ^ 2 / H = s at *
  have k7 := mul_le_mul_of_nonneg_right (show θ - s ≤ A + R / 20 by linarith) (show 0 ≤ A + H / 2 by linarith)
  have k8 := mul_le_mul_of_nonneg_right (show θ - s ≤ 11 / 10 * A by linarith) hR
  have k9 := mul_nonneg hH.le hR
  linarith

/-- A fee in quote. The price is floored, so the pool pays up to the part `ρ` more base than it is worth. `Y` may
be more than the curve holds. -/
theorem bought_covers {A R H X Y e τ ρ θ : ℚ} (hH : 0 < H) (hA : 0 ≤ A) (hR : 0 ≤ R) (he : 0 ≤ e) (hτ1 : τ ≤ 1)
    (hY : 9 / 10 * H ≤ Y) (hX0 : 0 ≤ X) (hX' : τ * X ≤ 21 / 20 * H) (heY : 10 * e ≤ Y) (hX : X ≤ Y + e)
    (hρ : 0 ≤ ρ) (hρ1 : 2 * ρ ≤ 1) (h1 : 10 * A ≤ τ * Y) (h2 : 20 * A ^ 2 ≤ τ * Y * R) (h3 : 4 * A * ρ ≤ R)
    (hθ0 : 0 ≤ θ) (hθ : θ ≤ A * (1 + ρ) * X / Y) :
    (θ - e ^ 2 / H) * (A + R + H / 2) ≤ (A + R) * (H / 2) := by
  have hY0 : 0 < Y := by linarith
  have hs : 0 ≤ e ^ 2 / H := by positivity
  have hA1 : A * (1 + ρ) ≤ 3 / 2 * A := by
    have := mul_le_mul_of_nonneg_left hρ1 hA
    linarith
  -- What is paid, against what is received.
  have k1 : θ ≤ A + 3 / 10 * R + e ^ 2 / H := by
    refine hθ.trans ?_
    rw [div_le_iff₀ hY0]
    have h4 : A * (1 + ρ) * X ≤ A * (1 + ρ) * Y + 3 / 2 * A * e := by
      have h5 := mul_le_mul_of_nonneg_left hX (show 0 ≤ A * (1 + ρ) by positivity)
      have h6 := mul_le_mul_of_nonneg_right hA1 he
      linarith
    have h7 : τ * Y * R ≤ Y * R := mul_le_mul_of_nonneg_right (mul_le_of_le_one_left hY0.le hτ1) hR
    have h8 := mul_le_mul_of_nonneg_left hY hs
    have h9 : e ^ 2 / H * H = e ^ 2 := by field_simp
    have h10 := sq_nonneg (A - 3 / 4 * e)
    have h11 := mul_le_mul_of_nonneg_right h3 hY0.le
    have h12 := sq_nonneg e
    linarith
  have hXY : X ≤ 11 / 10 * Y := by linarith
  have k2 : θ ≤ 3 / 2 * A * X / Y :=
    hθ.trans (div_le_div_of_nonneg_right (mul_le_mul_of_nonneg_right hA1 hX0) hY0.le)
  have k3 : θ ≤ 63 / 400 * H := by
    refine k2.trans ?_
    rw [div_le_iff₀ hY0]
    have h4 := mul_le_mul_of_nonneg_right h1 hX0
    have h5 := mul_le_mul_of_nonneg_right hX' hY0.le
    linarith
  have k4 : θ ^ 2 ≤ 13 / 100 * H * R := by
    have h4 : θ ^ 2 ≤ (3 / 2 * A * X / Y) ^ 2 := pow_le_pow_left₀ hθ0 k2 2
    refine h4.trans ?_
    rw [div_pow, div_le_iff₀ (pow_pos hY0 2)]
    have h5 : 20 * A ^ 2 * X ^ 2 ≤ τ * Y * R * X ^ 2 := mul_le_mul_of_nonneg_right h2 (sq_nonneg X)
    have h6 : τ * X * (X * (Y * R)) ≤ 21 / 20 * H * (11 / 10 * Y * (Y * R)) :=
      mul_le_mul hX' (mul_le_mul_of_nonneg_right hXY (by positivity)) (by positivity) (by positivity)
    have h7 : 0 ≤ H * R * Y ^ 2 := by positivity
    linarith
  generalize e ^ 2 / H = s at *
  have hB : 0 ≤ A + R := by linarith
  have k5 := mul_nonneg hs hB
  rcases le_total (3 / 2 * θ) (A + R) with h4 | h4
  · have h5 := mul_le_mul_of_nonneg_right k3 hB
    have h6 := mul_le_mul_of_nonneg_right h4 hH.le
    have h7 := mul_nonneg hs hH.le
    have h8 := mul_nonneg hB hH.le
    linarith
  · have h5 := mul_le_mul_of_nonneg_left h4 hθ0
    have h6 := mul_le_mul_of_nonneg_right k1 hH.le
    have h7 := mul_nonneg hH.le hR
    linarith

namespace Shape

variable {K : Shape} {T E x y τ : ℚ}

namespace Backed

/-- The reserves are worth the curve at the price `q²` and hold about its base there. They gain base worth `B`
and pay `g` quote for a part of it. They still back the curve, up to what is quadratic in the errors. -/
theorem sold {q e m s B θ g : ℚ} (hS : K.Strong τ) (hT : 0 < T) (hτ : 0 < τ) (hq : 0 < q)
    (hv : T * K.V q ≤ y + q ^ 2 * x + E * q) (hE : |E| ≤ e) (hx : |T * K.X q - x| * q ≤ m) (hs : 0 ≤ s)
    (big : 2 * (e + s + 2 * m) + m ≤ T * τ / 2) (hB : 0 ≤ B) (hθ : θ * (B + T * τ / 2) ≤ B * (T * τ / 2))
    (hg : g ≤ (θ + s) * q) :
    K.Backed T (E + s + 2 * (e + s + 2 * m) ^ 2 / (T * τ)) (x + B / q) (y - g) := by
  intro p hp
  have hH : 0 < T * τ := mul_pos hT hτ
  have h4 := of_price_margin (y := y - s * q) (E := E + s) (e := e + s) (A := T * τ / 2) hS hT
    (by positivity) hq (by linarith) ((abs_add_le _ _).trans (by rw [abs_of_nonneg hs]; linarith)) hx big hp
  have h5 := mul_le_mul_of_nonneg_right (exchange_le (z := p / q) hB (half_pos hH) hθ) hq.le
  have e1 : (B * (p / q) ^ 2 + T * τ / 2 * (1 - p / q) ^ 2) * q =
      p ^ 2 * (B / q) + (T * τ - T * τ / 2) * (q - p) ^ 2 / q := by field_simp; ring
  have e2 : (e + s + 2 * m) ^ 2 / (T * τ / 2) = 2 * (e + s + 2 * m) ^ 2 / (T * τ) := by field_simp
  rw [e1] at h5
  rw [e2] at h4
  linarith

/-- The same with the tokens exchanged: the reserves gain quote worth `B` and pay `g` base. -/
theorem bought {q e m s B θ g : ℚ} (hS : K.Strong τ) (hT : 0 < T) (hτ : 0 < τ) (hq : 0 < q)
    (hv : T * K.V q ≤ y + q ^ 2 * x + E * q) (hE : |E| ≤ e) (hx : |T * K.X q - x| * q ≤ m) (hs : 0 ≤ s)
    (big : 2 * (e + s + 2 * (m + s)) + (m + s) ≤ T * τ / 2) (hB : 0 ≤ B)
    (hθ : θ * (B + T * τ / 2) ≤ B * (T * τ / 2)) (hg : g * q ≤ θ + s) :
    K.Backed T (E + s + 2 * (e + s + 2 * (m + s)) ^ 2 / (T * τ)) (x - g) (y + B * q) := by
  intro p hp
  have hH : 0 < T * τ := mul_pos hT hτ
  have e0 : q ^ 2 * (s / q) = s * q := by field_simp
  have h4 := of_price_margin (x := x - s / q) (y := y) (E := E + s) (e := e + s) (m := m + s)
    (A := T * τ / 2) hS hT (by positivity) hq (by linarith)
    ((abs_add_le _ _).trans (by rw [abs_of_nonneg hs]; linarith))
    (by
      have e1 : T * K.X q - (x - s / q) = T * K.X q - x + s / q := by ring
      have h5 : |s / q| * q = s := by rw [abs_of_nonneg (by positivity)]; field_simp
      rw [e1]
      have := mul_le_mul_of_nonneg_right (abs_add_le (T * K.X q - x) (s / q)) hq.le
      linarith) big hp
  have hpq : 0 ≤ p ^ 2 / q := by positivity
  have h5 := mul_le_mul_of_nonneg_right (exchange_le (z := q / p) hB (half_pos hH) hθ) hpq
  have h6 := mul_le_mul_of_nonneg_right hg hpq
  have e1 : (B * (q / p) ^ 2 + T * τ / 2 * (1 - q / p) ^ 2) * (p ^ 2 / q) =
      B * q + (T * τ - T * τ / 2) * (q - p) ^ 2 / q := by field_simp; ring
  have e2 : (e + s + 2 * (m + s)) ^ 2 / (T * τ / 2) = 2 * (e + s + 2 * (m + s)) ^ 2 / (T * τ) := by field_simp
  have e3 : g * q * (p ^ 2 / q) = p ^ 2 * g := by field_simp
  have e4 : s * (p ^ 2 / q) = p ^ 2 * (s / q) := by ring
  rw [e1] at h5
  rw [e2] at h4
  rw [e3] at h6
  linarith

end Backed

/-! ## The price of a region -/

variable {G H u l : ℚ} {i : ℕ}

/-- Where the reserves are on the curve, what a region trades against has its price: the effective base is
`T c / q` and the effective quote `T c q`, up to the errors. -/
theorem Off.effective {α β q e : ℚ} (hK : K.Valid) (hw : K.Within l u) (hi : i ≤ K.n)
    (ho : K.Off T G H i α β) (hG : 0 ≤ G) (hH : 0 ≤ H) (hq : K.In i q) (hE : |E| ≤ e)
    (hx : |T * K.X q - x| * q ≤ G * u) (hv : T * K.V q = y + q ^ 2 * x + E * q) :
    |(x - α) * q - T * K.c i| ≤ 2 * (G * u + H / l) ∧
      |(y - β) / q - (x - α) * q| ≤ 3 * (G * u + H / l) + e := by
  have hq0 := hq.pos
  have hwt := hw.weight hG hH hi hq
  have hm : G * u ≤ G * u + H / l := le_add_of_nonneg_right (by have := hw.l_pos; positivity)
  have ho := ho.exact hK
  have hX := hK.X_eq i hi q hq
  have hVq := hK.V_eq hi hq
  generalize G * u + H / l = M at *
  generalize (if i = 0 then 0 else G) = G' at *
  generalize (if i = K.n then 0 else H) = H' at *
  set d := (T * K.X q - x) * q with hd
  set a := (α - T * K.a i) * q with ha
  set b := (β - T * K.b i) / q with hb
  have hd1 : |d| ≤ M := by rw [hd, abs_mul, abs_of_pos hq0]; exact hx.trans hm
  have ha1 : |a| ≤ G' * q := by
    rw [ha, abs_mul, abs_of_pos hq0]; exact mul_le_mul_of_nonneg_right ho.base hq0.le
  have hb1 : |b| ≤ H' / q := by
    rw [hb, abs_div, abs_of_pos hq0]; exact div_le_div_of_nonneg_right ho.quote hq0.le
  have e1 : (x - α) * q = T * K.c i - d - a := by
    rw [hd, ha, hX]; field_simp; ring
  have e2 : (y - β) / q = T * K.c i + d - E - b := by
    rw [div_eq_iff hq0.ne']
    have e3 : (T * K.c i + d - E - b) * q = T * K.V q - q ^ 2 * x - E * q - β := by
      rw [hd, hb, hVq, hX]; field_simp; ring
    rw [e3, hv]; ring
  have hb0 := abs_nonneg b
  rw [e2, e1]
  constructor <;> refine abs_le.2 ⟨?_, ?_⟩ <;>
    linarith [le_abs_self d, le_abs_self a, le_abs_self b, le_abs_self E, neg_abs_le d, neg_abs_le a,
      neg_abs_le b, neg_abs_le E, abs_nonneg a]

end Shape

/-! ## The program's step -/

namespace Native

open Price (priceScale)

/-- `apply_compounded_srlp_fee_to_end`, from the point `(x, y)` where a quote ends. The ordinary reserves keep
`r + a` of the fee: `r` is their own part and `a` the part of the vault that holds the other token, which they
pay for at the floored spot price `P`. The conditions compare `a` with the part `τ` of the effective reserve
of the fee's token: `a` must be at most a tenth of it, and at most a twentieth of it for as much as `r` is more
than `a`. The price must have at least as many steps as that. -/
inductive Compounded (g : Geometry) (τ : ℚ) (x y : ℕ) : ℕ → ℕ → Prop
  /-- Nothing is compounded. -/
  | none : Compounded g τ x y x y
  /-- A fee in base. -/
  | base {a r X Y P : ℕ} (at_end : g.effective (g.region x) x y = some (X, Y)) (price : P = Y * priceScale / X)
      (small : 10 * (a : ℚ) ≤ τ * X) (own : 20 * (a : ℚ) ^ 2 ≤ τ * X * r) :
      Compounded g τ x y (x + (r + a)) (y - a * P / priceScale)
  /-- A fee in quote. -/
  | quote {a r X Y P : ℕ} (at_end : g.effective (g.region x) x y = some (X, Y)) (price : P = Y * priceScale / X)
      (small : 10 * (a : ℚ) ≤ τ * Y) (own : 20 * (a : ℚ) ^ 2 ≤ τ * Y * r) (fine : 2 ≤ P) (steps : 4 * a ≤ r * P) :
      Compounded g τ x y (x - a * priceScale / P) (y + (r + a))

/-- Decides whether an exchange turns `(x, y)` into `(x', y')` within the conditions, for the tail share
`tail / shareScale`. It takes the smallest part of the vault that explains what the pool pays. -/
def Compounded.check (g : Geometry) (tail x y x' y' : ℕ) : Bool :=
  decide (x' = x ∧ y' = y) ||
    match g.effective (g.region x) x y with
    | .none => false
    | some (X, Y) =>
      let P := Y * priceScale / X
      if x ≤ x' ∧ y' ≤ y then
        let a := cdiv ((y - y') * priceScale) P
        decide (a ≤ x' - x ∧ a * P / priceScale = y - y' ∧ 10 * a * shareScale ≤ tail * X ∧
          20 * a ^ 2 * shareScale ≤ tail * X * (x' - x - a))
      else if x' ≤ x ∧ y ≤ y' then
        let a := cdiv ((x - x') * P) priceScale
        decide (a ≤ y' - y ∧ a * priceScale / P = x - x' ∧ 10 * a * shareScale ≤ tail * Y ∧
          20 * a ^ 2 * shareScale ≤ tail * Y * (y' - y - a) ∧ 2 ≤ P ∧ 4 * a ≤ (y' - y - a) * P)
      else false

theorem Compounded.of_check {g : Geometry} {tail x y x' y' : ℕ} (h : check g tail x y x' y' = true) :
    Compounded g (tail / shareScale) x y x' y' := by
  have hs : (0 : ℚ) < (shareScale : ℕ) := by unfold shareScale; positivity
  have key : ∀ {n m : ℕ}, n * shareScale ≤ tail * m → (n : ℚ) ≤ tail / (shareScale : ℕ) * m := by
    intro n m h
    rw [div_mul_eq_mul_div, le_div_iff₀ hs]
    exact_mod_cast h
  unfold check at h
  rw [Bool.or_eq_true, decide_eq_true_eq] at h
  rcases h with ⟨rfl, rfl⟩ | h
  · exact .none
  split at h
  · cases h
  rename_i X Y hend
  dsimp only at h
  split at h
  · rename_i hle
    rw [decide_eq_true_eq] at h
    obtain ⟨h1, h2, h3, h4⟩ := h
    generalize cdiv ((y - y') * priceScale) (Y * priceScale / X) = a at *
    have e1 : x' = x + ((x' - x - a) + a) := by omega
    have e2 : y' = y - a * (Y * priceScale / X) / priceScale := by omega
    generalize hr : x' - x - a = r at *
    have h3 := key h3
    have h4 := key (n := 20 * a ^ 2) (m := X * r) (by rw [← mul_assoc]; exact h4)
    push_cast at h3 h4
    rw [e1, e2]
    exact .base hend rfl h3 (by rw [mul_assoc]; exact h4)
  split at h
  · rename_i hle
    rw [decide_eq_true_eq] at h
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := h
    generalize cdiv ((x - x') * (Y * priceScale / X)) priceScale = a at *
    have e1 : y' = y + ((y' - y - a) + a) := by omega
    have e2 : x' = x - a * priceScale / (Y * priceScale / X) := by omega
    generalize hr : y' - y - a = r at *
    have h3 := key h3
    have h4 := key (n := 20 * a ^ 2) (m := Y * r) (by rw [← mul_assoc]; exact h4)
    push_cast at h3 h4
    rw [e1, e2]
    exact .quote hend rfl h3 (by rw [mul_assoc]; exact h4) h5 h6
  · cases h

/-- The effective reserves are the reserves less the region's claims. -/
theorem Geometry.effective_cast {g : Geometry} {i x y X Y : ℕ} (h : g.effective i x y = some (X, Y)) :
    0 < X ∧ 0 < Y ∧ (X : ℚ) = x - (g.claim i).1 ∧ (Y : ℚ) = y - (g.claim i).2 := by
  unfold Geometry.effective at h
  dsimp only at h
  split at h
  · rename_i h1
    simp only [Option.some.injEq, Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    have h2 : (((x : ℤ) - (g.claim i).1).toNat : ℤ) = x - (g.claim i).1 := Int.toNat_of_nonneg h1.1.le
    have h3 : (((y : ℤ) - (g.claim i).2).toNat : ℤ) = y - (g.claim i).2 := Int.toNat_of_nonneg h1.2.le
    refine ⟨by omega, by omega, ?_, ?_⟩
    · exact_mod_cast congrArg (Int.cast (R := ℚ)) h2
    · exact_mod_cast congrArg (Int.cast (R := ℚ)) h3
  · cases h

variable {a X Y P : ℕ}

/-- For a fee in base the pool pays at most its worth. -/
theorem Compounded.paid_base (hX : 0 < X) (hP : P = Y * priceScale / X) :
    ((a * P / priceScale : ℕ) : ℚ) ≤ a * Y / X := by
  have hXq : (0 : ℚ) < X := by exact_mod_cast hX
  have h3 : ((a * P / priceScale : ℕ) : ℚ) ≤ ((a * P : ℕ) : ℚ) / (priceScale : ℕ) := Nat.cast_div_le
  have h4 : (P : ℚ) ≤ ((Y * priceScale : ℕ) : ℚ) / X := by rw [hP]; exact Nat.cast_div_le
  have hSc : (0 : ℚ) < (priceScale : ℕ) := by unfold priceScale; positivity
  rw [Nat.cast_mul] at h3 h4
  generalize ((priceScale : ℕ) : ℚ) = sc at *
  refine h3.trans ?_
  rw [div_le_iff₀ hSc]
  have := mul_le_mul_of_nonneg_left h4 (Nat.cast_nonneg (α := ℚ) a)
  have e1 : (a : ℚ) * (Y * sc / X) = a * Y / X * sc := by ring
  linarith

/-- For a fee in quote the floored price adds at most one of its steps. -/
theorem Compounded.paid_quote (hX : 0 < X) (hY : 0 < Y) (hP0 : 0 < P) (hP : P = Y * priceScale / X) :
    ((a * priceScale / P : ℕ) : ℚ) ≤ a * (1 + 1 / P) * X / Y := by
  have hYq : (0 : ℚ) < Y := by exact_mod_cast hY
  have hPq : (0 : ℚ) < P := by exact_mod_cast hP0
  have h3 : ((a * priceScale / P : ℕ) : ℚ) ≤ ((a * priceScale : ℕ) : ℚ) / P := Nat.cast_div_le
  have h4 : ((Y * priceScale : ℕ) : ℚ) ≤ X * (P + 1) := by
    rw [hP]
    exact_mod_cast (Nat.lt_mul_div_succ (Y * priceScale) hX).le
  rw [Nat.cast_mul] at h3 h4
  generalize ((priceScale : ℕ) : ℚ) = sc at *
  have e1 : (a : ℚ) * (1 + 1 / P) * X / Y = a * (X * (P + 1)) / (Y * P) := by field_simp
  rw [e1]
  refine h3.trans ?_
  rw [div_le_div_iff₀ hPq (mul_pos hYq hPq)]
  have := mul_le_mul_of_nonneg_left h4 (mul_nonneg (Nat.cast_nonneg (α := ℚ) a) hPq.le)
  linarith

/-- On a constant product the exchange never lowers the product. -/
theorem Compounded.product {l x y x' y' : ℕ} {τ : ℚ} (hτ : τ ≤ 1) (h : Compounded (.cpmm l) τ x y x' y') :
    x * y ≤ x' * y' := by
  have hclaim : ∀ i, (Geometry.cpmm l).claim i = (0, 0) := by
    intro i
    unfold Geometry.claim Geometry.cpmm
    rcases i with _ | i <;> rfl
  cases h with
  | none => exact le_rfl
  | @base a r X Y P hend hP hsmall hown =>
    obtain ⟨hX, hY, hXe, hYe⟩ := Geometry.effective_cast hend
    rw [hclaim] at hXe hYe
    simp only [Int.cast_zero, sub_zero, Nat.cast_inj] at hXe hYe
    subst hXe hYe
    have hXq : (0 : ℚ) < X := by exact_mod_cast hX
    have hr : (0 : ℚ) ≤ r := Nat.cast_nonneg r
    have hpaid := Compounded.paid_base (a := a) hX hP
    have h1 : (Y : ℚ) - a * Y / X ≤ ((Y - a * P / priceScale : ℕ) : ℚ) := by
      refine (sub_le_sub_left hpaid _).trans ?_
      rw [sub_le_iff_le_add]
      exact_mod_cast (le_tsub_add : Y ≤ Y - a * P / priceScale + a * P / priceScale)
    have h2 : ((X * Y : ℕ) : ℚ) ≤ (X + (r + a)) * (Y - a * Y / X) := by
      have e : ((X : ℚ) + (r + a)) * (Y - a * Y / X) = X * Y + (r * X - a * r - a ^ 2) * (Y / X) := by
        field_simp; ring
      rw [e]; push_cast
      have h3 := mul_le_mul_of_nonneg_right (hsmall.trans (mul_le_of_le_one_left hXq.le hτ)) hr
      have h4 := hown.trans (mul_le_mul_of_nonneg_right (mul_le_of_le_one_left hXq.le hτ) hr)
      have h5 : 0 ≤ (r * X - a * r - a ^ 2 : ℚ) := by linarith [mul_nonneg hXq.le hr]
      linarith [mul_nonneg h5 (show (0 : ℚ) ≤ Y / X by positivity)]
    have h3 := h2.trans (mul_le_mul_of_nonneg_left h1 (show (0 : ℚ) ≤ X + (r + a) by positivity))
    exact_mod_cast h3
  | @quote a r X Y P hend hP hsmall hown hfine hsteps =>
    obtain ⟨hX, hY, hXe, hYe⟩ := Geometry.effective_cast hend
    rw [hclaim] at hXe hYe
    simp only [Int.cast_zero, sub_zero, Nat.cast_inj] at hXe hYe
    subst hXe hYe
    have hXq : (0 : ℚ) < X := by exact_mod_cast hX
    have hYq : (0 : ℚ) < Y := by exact_mod_cast hY
    have ha : (0 : ℚ) ≤ a := Nat.cast_nonneg a
    have hr : (0 : ℚ) ≤ r := Nat.cast_nonneg r
    have hP2 : (2 : ℚ) ≤ P := by exact_mod_cast hfine
    have hP0 : (0 : ℚ) < P := by linarith
    have hpaid := Compounded.paid_quote (a := a) hX hY (by omega) hP
    have h1 : (X : ℚ) - a * (1 + 1 / P) * X / Y ≤ ((X - a * priceScale / P : ℕ) : ℚ) := by
      refine (sub_le_sub_left hpaid _).trans ?_
      rw [sub_le_iff_le_add]
      exact_mod_cast (le_tsub_add : X ≤ X - a * priceScale / P + a * priceScale / P)
    have h2 : ((X * Y : ℕ) : ℚ) ≤ (X - a * (1 + 1 / P) * X / Y) * (Y + (r + a)) := by
      have e : ((X : ℚ) - a * (1 + 1 / P) * X / Y) * (Y + (r + a)) =
          X * Y + (r * Y - a * (1 / P) * Y - (1 + 1 / P) * (a * r + a ^ 2)) * (X / Y) := by
        field_simp; ring
      rw [e]; push_cast
      have h3 := mul_le_mul_of_nonneg_right (hsmall.trans (mul_le_of_le_one_left hYq.le hτ)) hr
      have h4 := hown.trans (mul_le_mul_of_nonneg_right (mul_le_of_le_one_left hYq.le hτ) hr)
      have h5 : (a : ℚ) * (1 / P) ≤ r / 4 := by
        rw [mul_one_div, div_le_iff₀ hP0]
        have h6 : (4 : ℚ) * a ≤ r * P := by exact_mod_cast hsteps
        linarith
      have h6 : 1 / (P : ℚ) ≤ 1 / 2 := one_div_le_one_div_of_le two_pos hP2
      have h7 := mul_le_mul_of_nonneg_right h5 hYq.le
      have h8 := mul_le_mul_of_nonneg_right (add_le_add_right h6 1) (show (0 : ℚ) ≤ a * r + a ^ 2 by positivity)
      have h9 : 0 ≤ (r * Y - a * (1 / P) * Y - (1 + 1 / P) * (a * r + a ^ 2) : ℚ) := by
        linarith [mul_nonneg hYq.le hr]
      linarith [mul_nonneg h9 (show (0 : ℚ) ≤ X / Y by positivity)]
    have h3 := h2.trans (mul_le_mul_of_nonneg_right h1 (show (0 : ℚ) ≤ Y + (r + a) by positivity))
    exact_mod_cast h3

end Native

/-- **Reserves still back the curve after a fee is compounded**, up to a part of `δ`. The reserves may be worth
more than the curve. -/
theorem Rounded.compounded {K : Shape} {T G H u l τ E e B δ : ℚ} {g : Native.Geometry} {x y x' y' : ℕ}
    (h : Rounded K T G H g) (hK : K.Valid) (hS : K.Strong τ) (hw : K.Within l u) (hT : 0 < T) (hτ : 0 < τ)
    (hG : 0 ≤ G) (hH : 0 ≤ H) (htail : ∀ i, i ≤ K.n → τ ≤ K.c i) (hwhole : ∀ i, i ≤ K.n → K.c i ≤ 1)
    (hx0 : 0 < x) (hE : 0 ≤ E) (hEe : E ≤ e) (hb : K.Backed T E x y) (hδ : 0 < δ)
    (hB : e + 5 * (G * u + H / l) + δ ≤ B) (deep : 11 * B ^ 2 ≤ δ * (T * τ))
    (hc : Native.Compounded g τ x y x' y') : K.Backed T (E + 3 / 11 * δ) x' y' := by
  have hl := hw.l_pos
  have hu := hw.u_pos
  have hM : 0 ≤ G * u + H / l := by positivity
  have hm : G * u ≤ G * u + H / l := le_add_of_nonneg_right (by positivity)
  have hA : 0 < T * τ := mul_pos hT hτ
  have hlarge := large_of_deep hδ (by linarith) deep
  have hspec := g.region_spec h.ordered x
  have hi : g.region x ≤ K.n := by have := hspec.1; rwa [h.length] at this
  obtain ⟨q, hq, hx⟩ := hw.exists_price (i := g.region x) (x := (x : ℚ)) hK hT hi hG
    (fun _ => by exact_mod_cast hx0) (fun h0 => h.place_lower (by omega)) (fun hlt => h.place_upper hlt)
  have hq0 := hq.pos
  -- The quote the curve holds with this base, or the pool's if that is less.
  obtain ⟨ye, E0, hye, hE0, hE1, hv⟩ : ∃ ye E0 : ℚ, ye ≤ y ∧ 0 ≤ E0 ∧ E0 ≤ E ∧
      T * K.V q = ye + q ^ 2 * x + E0 * q := by
    rcases le_total (T * K.V q - q ^ 2 * x) y with h1 | h1
    · exact ⟨_, 0, h1, le_rfl, hE, by ring⟩
    · refine ⟨y, (T * K.V q - q ^ 2 * x - y) / q, le_rfl, div_nonneg (by linarith) hq0.le, ?_, by field_simp; ring⟩
      rw [div_le_iff₀ hq0]; linarith [hb q hq0]
  have hEa : |E0| ≤ e := by rw [abs_of_nonneg hE0]; exact hE1.trans hEe
  obtain ⟨hX, hY⟩ := (h.off _ hi).effective hK hw hi hG hH hq hEa hx hv
  have hx := hx.trans hm
  have hτc := htail _ hi
  have hc1 := hwhole _ hi
  have hτ1 := hτc.trans hc1
  have hB0 : 0 < B := by linarith
  generalize G * u + H / l = M at *
  obtain ⟨hX1, hX2⟩ := abs_le.1 hX
  obtain ⟨hY1, hY2⟩ := abs_le.1 hY
  have hTc := mul_le_mul_of_nonneg_left hτc hT.le
  have hTc' : τ * (T * K.c (g.region x)) ≤ T * τ := by
    have := mul_le_mul_of_nonneg_left hc1 hA.le
    linarith
  have hτM := mul_le_mul_of_nonneg_right hτ1 hM
  -- What is quadratic in the errors.
  have hs : (3 * M + e) ^ 2 / (T * τ) ≤ δ / 11 := by
    rw [div_le_iff₀ hA]
    have : (3 * M + e) ^ 2 ≤ B ^ 2 := pow_le_pow_left₀ (by linarith) (by linarith) 2
    linarith
  have hs0 : 0 ≤ (3 * M + e) ^ 2 / (T * τ) := by positivity
  have hquad : ∀ z : ℚ, 0 ≤ z → z ≤ B → 2 * z ^ 2 / (T * τ) ≤ 2 / 11 * δ := by
    intro z hz hzB
    rw [div_le_iff₀ hA]
    have := pow_le_pow_left₀ hz hzB 2
    linarith
  cases hc with
  | none => exact hb.mono (by linarith) le_rfl le_rfl
  | @base a r X Y P hend hP hsmall hown =>
    obtain ⟨hX0, hY0, hXe, hYe⟩ := Native.Geometry.effective_cast hend
    have hXq : (0 : ℚ) < X := by exact_mod_cast hX0
    have ha : (0 : ℚ) ≤ a := Nat.cast_nonneg a
    have hr : (0 : ℚ) ≤ r := Nat.cast_nonneg r
    rw [← hXe] at hX1 hX2 hY1 hY2
    have hτX := mul_le_mul_of_nonneg_left hX2 hτ.le
    have haX : (a : ℚ) ≤ X := by
      have := mul_le_mul_of_nonneg_right hτ1 hXq.le
      linarith
    -- What the pool pays, on the curve.
    have hcover := sold_covers (A := a * q) (R := r * q) (H := T * τ) (X := X * q)
      (Y := (ye - (g.claim (g.region x)).2) / q) (e := 3 * M + e) (τ := τ) hA (by positivity) (by positivity)
      (by linarith) hτ1 (by linarith) (by linarith) (by linarith) (by linarith)
      (by have := mul_le_mul_of_nonneg_right hsmall hq0.le; linarith)
      (by have := mul_le_mul_of_nonneg_right hown (sq_nonneg q); linarith)
    have h1 := Shape.Backed.sold (s := (3 * M + e) ^ 2 / (T * τ)) (B := a * q + r * q)
      (g := a * (ye - (g.claim (g.region x)).2) / X) hS hT hτ hq0 hv.le hEa hx hs0 (by linarith)
      (by positivity) hcover (le_of_eq (by field_simp; ring))
    refine h1.mono ?_ (le_of_eq ?_) ?_
    · have := hquad (e + (3 * M + e) ^ 2 / (T * τ) + 2 * M) (by linarith) (by linarith)
      linarith
    · push_cast; field_simp; ring
    · -- The floors and what the pool has more only help.
      have h2 := Native.Compounded.paid_base (a := a) hX0 hP
      have h3 : (y : ℚ) - ((a * P / Price.priceScale : ℕ) : ℚ) ≤ ((y - a * P / Price.priceScale : ℕ) : ℚ) := by
        rw [sub_le_iff_le_add]
        exact_mod_cast (le_tsub_add : y ≤ y - a * P / Price.priceScale + a * P / Price.priceScale)
      have h4 : (a : ℚ) * Y / X - a * (ye - (g.claim (g.region x)).2) / X ≤ y - ye := by
        rw [← sub_div, div_le_iff₀ hXq, hYe]
        have := mul_le_mul_of_nonneg_right haX (sub_nonneg.2 hye)
        linarith
      linarith
  | @quote a r X Y P hend hP hsmall hown hfine hsteps =>
    obtain ⟨hX0, hY0, hXe, hYe⟩ := Native.Geometry.effective_cast hend
    have hXq : (0 : ℚ) < X := by exact_mod_cast hX0
    have hYq : (0 : ℚ) < Y := by exact_mod_cast hY0
    have ha : (0 : ℚ) ≤ a := Nat.cast_nonneg a
    have hr : (0 : ℚ) ≤ r := Nat.cast_nonneg r
    have hP2 : (2 : ℚ) ≤ P := by exact_mod_cast hfine
    have hP0 : (0 : ℚ) < P := by linarith
    rw [← hXe] at hX1 hX2 hY1 hY2
    have hτX := mul_le_mul_of_nonneg_left hX2 hτ.le
    have hYe' : (ye - (g.claim (g.region x)).2) / q ≤ Y / q :=
      div_le_div_of_nonneg_right (by rw [hYe]; linarith) hq0.le
    -- The floored price overstates the base by one step at most.
    have hpaid : ((a * Price.priceScale / P : ℕ) : ℚ) * q ≤ a / q * (1 + 1 / P) * (X * q) / (Y / q) := by
      have e1 : (a : ℚ) / q * (1 + 1 / P) * (X * q) / (Y / q) = a * (1 + 1 / P) * X / Y * q := by field_simp
      rw [e1]
      exact mul_le_mul_of_nonneg_right (Native.Compounded.paid_quote hX0 hY0 (by omega) hP) hq0.le
    have hcover := bought_covers (A := a / q) (R := r / q) (H := T * τ) (X := X * q) (Y := Y / q)
      (e := 3 * M + e) (τ := τ) (ρ := 1 / P) hA (by positivity) (by positivity) (by linarith) hτ1 (by linarith)
      (by positivity) (by linarith) (by linarith) (by linarith) (by positivity)
      (by rw [mul_one_div, div_le_one hP0]; exact hP2)
      (by
        have := div_le_div_of_nonneg_right hsmall hq0.le
        have e1 : 10 * ((a : ℚ) / q) = 10 * a / q := by ring
        have e2 : τ * ((Y : ℚ) / q) = τ * Y / q := by ring
        rw [e1, e2]; exact this)
      (by
        have := div_le_div_of_nonneg_right hown (sq_nonneg q)
        have e1 : 20 * ((a : ℚ) / q) ^ 2 = 20 * a ^ 2 / q ^ 2 := by ring
        have e2 : τ * ((Y : ℚ) / q) * (r / q) = τ * Y * r / q ^ 2 := by field_simp
        rw [e1, e2]; exact this)
      (by
        have h4 : (4 : ℚ) * a ≤ r * P := by exact_mod_cast hsteps
        have e1 : 4 * ((a : ℚ) / q) * (1 / P) = 4 * a / P / q := by ring
        rw [e1]
        exact div_le_div_of_nonneg_right ((div_le_iff₀ hP0).2 h4) hq0.le)
      (by positivity) hpaid
    have h1 := Shape.Backed.bought (s := (3 * M + e) ^ 2 / (T * τ)) (B := a / q + r / q)
      (g := ((a * Price.priceScale / P : ℕ) : ℚ)) hS hT hτ hq0 hv.le hEa hx hs0 (by linarith)
      (by positivity) hcover (by linarith)
    refine h1.mono ?_ ?_ ?_
    · have := hquad (e + (3 * M + e) ^ 2 / (T * τ) + 2 * (M + (3 * M + e) ^ 2 / (T * τ))) (by linarith)
        (by linarith)
      linarith
    · rw [sub_le_iff_le_add]
      exact_mod_cast (le_tsub_add : x ≤ x - a * Price.priceScale / P + a * Price.priceScale / P)
    · have e1 : (a / q + r / q) * q = (a + r : ℚ) := by field_simp
      rw [e1]; push_cast; linarith

end Dusk
