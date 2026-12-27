import Dusk.Accounting.Liquidation
import Dusk.Accounting.TransferFee
import Dusk.Arithmetic.Price
import Mathlib.Algebra.Order.Field.Basic
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Positivity
import Mathlib.Tactic.Ring

/-!
# Borrowing against collateral

`transitions/lending/mod.rs`. Debt is underwritten on a shadow curve: a constant product at the
pessimistic price with the tail's share of the pessimistic depth. Amounts are in curve units, at
the market's scale; `unit` and `atom` are the units in one atom of the collateral and of the debt.

* `Shadow.buy_le_iff`: buying and selling on the shadow curve are inverse to each other.
* `atPrice_base`, `atPrice_quote`: it never pays more for collateral than the pessimistic price.
* `terms_le_value`: the credit limit is at most 80.75% of what the collateral sells for alone.
* `terms_cover`: after everyone else's effective debt has been bought back on the shadow curve,
  the position's collateral still sells for its largest debt with 5% to spare.
* `issued_safe`: debt within the limit isn't liquidatable at the same reading of the prices.
* `borrow_safe`, `withdraw_safe`: so neither a loan nor a withdrawal leaves a position that is
  liquidatable at the reading it was judged at.
* `counted_worth`: a side never counts collateral worth more than the cap on today's debt.
* `counted_le_rewritten`: records written at older prices don't flatter a side by more than one atom
  of collateral per position, as long as all were written on one side of today's price.
* `sideHealth_covers`: at a market health of 100% or more the counted collateral, sold at once on
  the shadow curve, pays all the debt.
* `discount_ge`: market health hides at most a third of the others' debt at the default cap.
* `Book.covered`: however many positions are opened at one reading, all their collateral sold at
  once on the shadow curve pays all their debt.
-/

namespace Dusk

namespace Lending

/-! ## The shadow curve -/

/-- `pessimistic_borrow_cpmm`: the reserves of the collateral and of the debt token. -/
structure Shadow where
  coll : ℕ
  debt : ℕ
deriving DecidableEq, Repr

namespace Shadow

variable {c : Shadow} {a b d : ℕ}

/-- `quote_exact_in`: what `a` units of collateral sell for. -/
def sell (c : Shadow) (a : ℕ) : ℕ := a * c.debt / (c.coll + a)

/-- `quote_exact_out`: the collateral that buys `d < c.debt` units of the debt token. -/
def buy (c : Shadow) (d : ℕ) : ℕ := cdiv (d * c.coll) (c.debt - d)

/-- **Buying and selling are inverse to each other**, rounding included. -/
theorem buy_le_iff (hx : 0 < c.coll) (h : d < c.debt) : c.buy d ≤ a ↔ d ≤ c.sell a := by
  unfold buy sell
  rw [cdiv_le_iff (by omega), Nat.le_div_iff_mul_le (by omega)]
  obtain ⟨r, hr⟩ := Nat.exists_eq_add_of_le h.le
  rw [hr, Nat.add_sub_cancel_left, Nat.mul_add, Nat.mul_add, Nat.mul_comm a d]
  omega

theorem sell_mul_le : c.sell a * (c.coll + a) ≤ a * c.debt := Nat.div_mul_le_self _ _

theorem sell_le : c.sell a ≤ c.debt := by
  unfold sell
  exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (Nat.le_add_left _ _))

theorem sell_mono (h : a ≤ b) : c.sell a ≤ c.sell b := by
  rcases Nat.eq_zero_or_pos (c.coll + b) with h0 | h0
  · have : a = b := by omega
    rw [this]
  unfold sell
  rw [Nat.le_div_iff_mul_le h0]
  obtain ⟨r, rfl⟩ := Nat.exists_eq_add_of_le h
  have h1 : a * c.debt / (c.coll + a) * (c.coll + a) ≤ a * c.debt := Nat.div_mul_le_self _ _
  have h2 : a * c.debt / (c.coll + a) * r ≤ c.debt * r := Nat.mul_le_mul_right _ sell_le
  calc a * c.debt / (c.coll + a) * (c.coll + (a + r))
      = a * c.debt / (c.coll + a) * (c.coll + a) + a * c.debt / (c.coll + a) * r := by ring
    _ ≤ a * c.debt + c.debt * r := Nat.add_le_add h1 h2
    _ = _ := by ring

/-- Its price for collateral is at most `p` in units of `1/S`, with a relative error `ε`, once one
unit of collateral is added for the rounding of the reserves. -/
def Priced (c : Shadow) (S p ε : ℚ) : Prop := c.debt * S ≤ (c.coll + 1) * (p * (1 + ε))

/-- **A sale pays at most the linear value at that price**: the added unit costs nothing. -/
theorem Priced.sell_le {S p ε : ℚ} (h : c.Priced S p ε) (hS : 0 ≤ S) (hp : 0 ≤ p * (1 + ε)) (ha : 0 < a) :
    c.sell a * S ≤ a * (p * (1 + ε)) := by
  unfold Priced at h
  have h1 : (c.sell a : ℚ) * (c.coll + a) ≤ a * c.debt := by exact_mod_cast sell_mul_le (c := c) (a := a)
  have ha' : (1 : ℚ) ≤ a := by exact_mod_cast ha
  have hx : (0 : ℚ) ≤ c.coll := Nat.cast_nonneg _
  generalize p * (1 + ε) = q at *
  have h2 : (c.sell a : ℚ) * S * (c.coll + a) ≤ a * q * (c.coll + a) :=
    calc (c.sell a : ℚ) * S * (c.coll + a) = c.sell a * (c.coll + a) * S := by ring
      _ ≤ a * c.debt * S := mul_le_mul_of_nonneg_right h1 hS
      _ = a * (c.debt * S) := by ring
      _ ≤ a * ((c.coll + 1) * q) := mul_le_mul_of_nonneg_left h (by linarith)
      _ ≤ a * ((c.coll + a) * q) :=
          mul_le_mul_of_nonneg_left (mul_le_mul_of_nonneg_right (by linarith) hp) (by linarith)
      _ = _ := by ring
  exact le_of_mul_le_mul_right h2 (by linarith)

end Shadow

open Price (priceScale)

/-- `pessimistic_depth_nad`: the lowest of the observed depth, its average and the admission depth.
Zero means unset. -/
def depthOf (observed average admission : ℕ) : ℕ :=
  let d := if average = 0 then observed else if observed = 0 then average else min observed average
  if admission ≠ 0 ∧ admission < d then admission else d

/-- The tail that underwrites debt: its share of the pessimistic depth, zero while unset. -/
def tailAt (tail layers depth : ℕ) : ℕ :=
  tail * (if depth = 0 then tail + layers else min depth (tail + layers)) / (tail + layers)

/-- **The shadow curve is never deeper than the live tail**, nor than the tail's share of the
pessimistic depth. -/
theorem tailAt_le {tail layers depth : ℕ} :
    tailAt tail layers depth ≤ tail ∧ (depth ≠ 0 → tailAt tail layers depth * (tail + layers) ≤ tail * depth) := by
  unfold tailAt
  constructor
  · rw [Nat.mul_comm]
    apply Nat.div_le_of_le_mul
    refine Nat.mul_le_mul_right _ ?_
    split
    · exact le_rfl
    · exact min_le_right _ _
  · intro h
    rw [ite_eq_right h]
    exact (Nat.div_mul_le_self _ _).trans (Nat.mul_le_mul_left _ (min_le_left _ _))

/-- `pessimistic_borrow_cpmm`: the constant product of scale `T` at the collateral's price. A quote
token's price is inverted, rounded up. -/
def atPrice (T : ℕ) (collIsBase : Bool) (price : ℕ) : Shadow :=
  let s := Nat.sqrt ((if collIsBase then price else cdiv (priceScale * priceScale) price) * priceScale)
  if collIsBase then ⟨T * priceScale / s, T * s / priceScale⟩ else ⟨T * s / priceScale, T * priceScale / s⟩

/-- **With base collateral the shadow curve never pays more than the price.** -/
theorem atPrice_base {T price : ℕ} (hp : 0 < price) : (atPrice T true price).Priced priceScale price 0 := by
  have hS : 0 < priceScale := by unfold priceScale; norm_num
  unfold atPrice Shadow.Priced
  simp only [ite_true]
  generalize priceScale = S at *
  have hs : 0 < Nat.sqrt (price * S) := Nat.sqrt_pos.2 (Nat.mul_pos hp hS)
  have h1 : Nat.sqrt (price * S) * Nat.sqrt (price * S) ≤ price * S := Nat.sqrt_le _
  generalize Nat.sqrt (price * S) = s at *
  have h2 : T * s / S * S ≤ T * s := Nat.div_mul_le_self _ _
  have h3 : T * S < (T * S / s + 1) * s := (Nat.div_lt_iff_lt_mul hs).1 (Nat.lt_succ_self _)
  generalize T * s / S = y at *
  generalize T * S / s = x at *
  have h4 : y * S * S ≤ (x + 1) * price * S :=
    calc y * S * S ≤ T * s * S := Nat.mul_le_mul_right _ h2
      _ = T * S * s := by ring
      _ ≤ (x + 1) * s * s := Nat.mul_le_mul_right _ h3.le
      _ = (x + 1) * (s * s) := by ring
      _ ≤ (x + 1) * (price * S) := Nat.mul_le_mul_left _ h1
      _ = _ := by ring
  have h5 := Nat.le_of_mul_le_mul_right h4 hS
  rw [add_zero, mul_one]
  exact_mod_cast h5

/-- With quote collateral the inverted price and its root are integers, which costs a relative
error of `3 / s` for the root `s`: at most `3·10⁻¹²` for prices up to a trillion. -/
theorem atPrice_quote {T price s : ℕ} (hp : 0 < price)
    (hs : s = Nat.sqrt (cdiv (priceScale * priceScale) price * priceScale)) (h0 : 0 < s) :
    (atPrice T false price).Priced priceScale price (3 / s) := by
  have hS : 0 < priceScale := by unfold priceScale; norm_num
  unfold atPrice Shadow.Priced
  simp only [Bool.false_eq_true, ite_false]
  rw [← hs]
  generalize priceScale = S at *
  have hb : S * S ≤ cdiv (S * S) price * price := (cdiv_le_iff hp).1 le_rfl
  have h1 : cdiv (S * S) price * S < (s + 1) * (s + 1) := by rw [hs]; exact Nat.lt_succ_sqrt _
  have h2 : T * s < (T * s / S + 1) * S := (Nat.div_lt_iff_lt_mul hS).1 (Nat.lt_succ_self _)
  have h3 : T * S / s * s ≤ T * S := Nat.div_mul_le_self _ _
  generalize T * S / s = y at *
  generalize T * s / S = x at *
  generalize cdiv (S * S) price = b at *
  have h4 : y * S * (s * s) ≤ (x + 1) * (price * ((s + 1) * (s + 1))) := by
    apply Nat.le_of_mul_le_mul_right (c := S) _ hS
    calc y * S * (s * s) * S = y * s * s * (S * S) := by ring
      _ ≤ T * S * s * (S * S) := Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ h3)
      _ = T * s * S * (S * S) := by ring
      _ ≤ (x + 1) * S * S * (S * S) := Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ h2.le)
      _ ≤ (x + 1) * S * S * (b * price) := Nat.mul_le_mul_left _ hb
      _ = (x + 1) * S * price * (b * S) := by ring
      _ ≤ (x + 1) * S * price * ((s + 1) * (s + 1)) := Nat.mul_le_mul_left _ h1.le
      _ = _ := by ring
  have h5 : (y : ℚ) * S * (s * s) ≤ (x + 1) * (price * ((s + 1) * (s + 1))) := by exact_mod_cast h4
  have hs' : (1 : ℚ) ≤ s := by exact_mod_cast h0
  have h6 : ((s : ℚ) + 1) * (s + 1) ≤ (1 + 3 / s) * (s * s) := by
    have : (1 + 3 / (s : ℚ)) * (s * s) = s * s + 3 * s := by field_simp
    rw [this]; nlinarith
  have hss : (0 : ℚ) < s * s := by positivity
  apply le_of_mul_le_mul_right _ hss
  calc (y : ℚ) * S * (s * s) ≤ (x + 1) * (price * ((s + 1) * (s + 1))) := h5
    _ ≤ (x + 1) * (price * ((1 + 3 / s) * (s * s))) := by
        apply mul_le_mul_of_nonneg_left _ (by positivity)
        exact mul_le_mul_of_nonneg_left h6 (Nat.cast_nonneg _)
    _ = _ := by ring

/-! ## The credit limit -/

/-- `DynamicBorrowTerms`, with the largest debt in units. -/
structure Terms where
  maxDebt : ℕ
  maxCf : ℕ
  cf : ℕ
  effective : ℕ
  crowding : ℕ
deriving DecidableEq, Repr

/-- `liquidation_crowding_nad`. -/
def crowding (N effective reserve : ℕ) : ℕ :=
  if effective = 0 then 0 else if reserve = 0 then 2 ^ 64 - 1 else min (effective * N / reserve) (2 ^ 64 - 1)

/-- `max_cf_bps_from_liquidation_cf`. -/
def maxCf (cf : ℕ) : ℕ := cf * 9500 / 10000

/-- The others' debt a position is judged against. A withdrawal counts no more than `most`, the
crowding its loan was issued at. -/
def ahead (N effective reserve : ℕ) : Option ℕ → ℕ
  | some most => min effective (most * reserve / N)
  | none => effective

theorem ahead_le {N effective reserve : ℕ} {most : Option ℕ} : ahead N effective reserve most ≤ effective := by
  cases most
  · exact le_rfl
  · exact min_le_left _ _

/-- `dynamic_borrow_terms` for `a` units of collateral next to the others' effective debt. -/
def terms (N : ℕ) (c : Shadow) (a effective : ℕ) (most : Option ℕ) : Option Terms :=
  if c.coll = 0 ∨ c.debt = 0 ∨ a = 0 ∨ c.sell a = 0 then none
  else
    let e := ahead N effective c.debt most
    let crowd := crowding N effective c.debt
    if c.debt ≤ e ∨ 2 ^ 128 ≤ c.coll + c.buy e then some ⟨0, 0, 0, e, crowd⟩
    else
      let cf := min ((c.sell (c.buy e + a) - e) * 10000 / c.sell a) 8500
      some ⟨c.sell a * maxCf cf / 10000, maxCf cf, cf, e, crowd⟩

variable {N a effective : ℕ} {c : Shadow} {most : Option ℕ} {t : Terms}

/-- What a credit limit is made of. -/
theorem terms_spec (h : terms N c a effective most = some t) :
    0 < c.coll ∧ 0 < a ∧ t.cf ≤ 8500 ∧ t.maxCf = maxCf t.cf ∧ t.maxDebt = c.sell a * t.maxCf / 10000 ∧
      t.effective ≤ effective ∧ (most = none → t.effective = effective) ∧
        (0 < t.cf → t.effective < c.debt ∧
          t.cf * c.sell a ≤ (c.sell (c.buy t.effective + a) - t.effective) * 10000) := by
  unfold terms at h
  split at h
  · cases h
  rename_i h0
  push Not at h0
  obtain ⟨h1, h2, h3, h4⟩ := h0
  dsimp only at h
  have he : ahead N effective c.debt most ≤ effective := ahead_le
  have hn : most = none → ahead N effective c.debt most = effective := by
    intro h; subst h; rfl
  generalize ahead N effective c.debt most = e at *
  split at h
  · have := Option.some.inj h
    subst this
    refine ⟨by omega, by omega, by simp, by simp [maxCf], by simp, he, hn, fun hc => absurd hc (by simp)⟩
  · rename_i h5
    push Not at h5
    have := Option.some.inj h
    subst this
    refine ⟨by omega, by omega, min_le_right _ _, rfl, rfl, he, hn, fun _ => ⟨h5.1, ?_⟩⟩
    exact (Nat.mul_le_mul_right _ (min_le_left _ _)).trans (Nat.div_mul_le_self _ _)

theorem maxCf_mul_le (cf : ℕ) : maxCf cf * 10000 ≤ cf * 9500 := Nat.div_mul_le_self _ _

/-- **The limit is at most 80.75% of what the collateral sells for on its own.** -/
theorem terms_le_value (h : terms N c a effective most = some t) : t.maxDebt * 10000 ≤ 8075 * c.sell a := by
  obtain ⟨-, -, h1, h2, h3, -⟩ := terms_spec h
  have h4 := maxCf_mul_le t.cf
  rw [← h2] at h4
  have h5 : t.maxCf ≤ 8075 := by omega
  rw [h3]
  calc c.sell a * t.maxCf / 10000 * 10000 ≤ c.sell a * t.maxCf := Nat.div_mul_le_self _ _
    _ ≤ c.sell a * 8075 := Nat.mul_le_mul_left _ h5
    _ = _ := Nat.mul_comm _ _

/-- **Everyone else comes first.** Once their effective debt has been bought on the shadow curve,
this collateral still sells for the largest debt, with one part in twenty to spare. -/
theorem terms_cover (h : terms N c a effective most = some t) (h0 : 0 < t.maxDebt) :
    t.effective < c.debt ∧
      19 * t.effective + 20 * t.maxDebt ≤ 19 * c.sell (c.buy t.effective + a) := by
  obtain ⟨-, -, -, h2, h3, -, -, h4⟩ := terms_spec h
  have hcf : 0 < t.cf := by
    rcases Nat.eq_zero_or_pos t.cf with h | h
    · rw [h3, h2, h] at h0; simp [maxCf] at h0
    · exact h
  obtain ⟨h5, h6⟩ := h4 hcf
  refine ⟨h5, ?_⟩
  have h7 : t.maxDebt * 10000 ≤ c.sell a * t.maxCf := by rw [h3]; exact Nat.div_mul_le_self _ _
  have h8 := maxCf_mul_le t.cf
  rw [← h2] at h8
  generalize c.sell (c.buy t.effective + a) = total at *
  have h9 : t.maxDebt * 10000 * 10000 ≤ (total - t.effective) * 10000 * 9500 :=
    calc t.maxDebt * 10000 * 10000 ≤ c.sell a * t.maxCf * 10000 := Nat.mul_le_mul_right _ h7
      _ = c.sell a * (t.maxCf * 10000) := by ring
      _ ≤ c.sell a * (t.cf * 9500) := Nat.mul_le_mul_left _ h8
      _ = t.cf * c.sell a * 9500 := by ring
      _ ≤ _ := Nat.mul_le_mul_right _ h6
  omega

/-! ## Safe at the reading it was issued -/

/-- `LiquidationPositionRef::maintenance` of a borrow position. -/
def maintenance (cf : ℕ) : ℕ := max 1 (min (10000 - cf) 9999)

/-- **Debt within the limit isn't liquidatable at the same prices**, for collateral worth at least
24 atoms of the debt token. `cf` is the collateral factor the position keeps, at issue or after a
withdrawal, and `price` the price that liquidations use, never below the pessimistic one. -/
theorem issued_safe {S price : ℕ} {p ε : ℚ} {cf debt atom : ℕ} (hS : 0 < S) (hc : c.Priced S p ε) (ha : 0 < a)
    (hp : 0 ≤ p) (hprice : p ≤ price) (hε : 0 ≤ ε) (hε' : ε ≤ 1 / 100) (hcf : cf ≤ 8500) (hatom : 0 < atom)
    (hdebt : debt * atom ≤ c.sell a * maxCf cf / 10000) (hbig : 24 ≤ a * price / S / atom) :
    ¬ Liquidation.eligible (a * price / S / atom) debt (maintenance cf) := by
  have hS' : (0 : ℚ) < S := by exact_mod_cast hS
  have h1 : (c.sell a : ℚ) * S ≤ a * (p * (1 + ε)) := hc.sell_le hS'.le (by positivity) ha
  have h2 : a * price < (a * price / S / atom + 1) * atom * S := by
    have h3 := (Nat.div_lt_iff_lt_mul hS).1 (Nat.lt_succ_self (a * price / S))
    have h4 := (Nat.div_lt_iff_lt_mul hatom).1 (Nat.lt_succ_self (a * price / S / atom))
    calc a * price < (a * price / S + 1) * S := h3
      _ ≤ _ := Nat.mul_le_mul_right _ h4
  generalize a * price / S / atom = v at *
  have h5 : debt * atom * 10000 ≤ c.sell a * maxCf cf :=
    (Nat.mul_le_mul_right _ hdebt).trans (Nat.div_mul_le_self _ _)
  have h6 := maxCf_mul_le cf
  -- All of it over the rationals.
  have q1 : (debt : ℚ) * atom * 10000 ≤ c.sell a * maxCf cf := by exact_mod_cast h5
  have q2 : (maxCf cf : ℚ) * 10000 ≤ cf * 9500 := by exact_mod_cast h6
  have q3 : (a : ℚ) * price < (v + 1) * atom * S := by exact_mod_cast h2
  have q4 : (c.sell a : ℚ) * S < (v + 1) * atom * S * (1 + ε) :=
    calc (c.sell a : ℚ) * S ≤ a * (p * (1 + ε)) := h1
      _ = a * p * (1 + ε) := by ring
      _ ≤ a * price * (1 + ε) := by
          apply mul_le_mul_of_nonneg_right _ (by linarith)
          exact mul_le_mul_of_nonneg_left hprice (Nat.cast_nonneg _)
      _ < _ := mul_lt_mul_of_pos_right q3 (by linarith)
  have q5 : (c.sell a : ℚ) < (v + 1) * atom * (1 + ε) := by
    apply lt_of_mul_lt_mul_right _ hS'.le
    calc (c.sell a : ℚ) * S < (v + 1) * atom * S * (1 + ε) := q4
      _ = _ := by ring
  have hv : (24 : ℚ) ≤ v := by exact_mod_cast hbig
  have hatom' : (0 : ℚ) < atom := by exact_mod_cast hatom
  have q6 : ((v : ℚ) + 1) * (1 + ε) * 9500 ≤ v * 10000 := by
    have : ((v : ℚ) + 1) * (1 + ε) ≤ (v + 1) * (1 + 1 / 100) := mul_le_mul_of_nonneg_left (by linarith) (by linarith)
    linarith
  -- The debt is below the liquidation line.
  have line : 0 < debt → debt * 10000 < v * cf := by
    intro hd
    have hm : 0 < maxCf cf := by
      rcases Nat.eq_zero_or_pos (maxCf cf) with h | h
      · rw [h, Nat.mul_zero] at h5
        have := Nat.mul_pos (Nat.mul_pos hd hatom) (by norm_num : 0 < 10000)
        omega
      · exact h
    have hm' : (0 : ℚ) < maxCf cf := by exact_mod_cast hm
    have r1 : (debt : ℚ) * atom * 10000 * 10000 < v * cf * atom * 10000 :=
      calc (debt : ℚ) * atom * 10000 * 10000 ≤ c.sell a * maxCf cf * 10000 :=
            mul_le_mul_of_nonneg_right q1 (by norm_num)
        _ < (v + 1) * atom * (1 + ε) * maxCf cf * 10000 :=
            mul_lt_mul_of_pos_right (mul_lt_mul_of_pos_right q5 hm') (by norm_num)
        _ = (v + 1) * (1 + ε) * atom * (maxCf cf * 10000) := by ring
        _ ≤ (v + 1) * (1 + ε) * atom * (cf * 9500) := by
            apply mul_le_mul_of_nonneg_left q2
            have : (0 : ℚ) ≤ v := Nat.cast_nonneg _
            positivity
        _ = (v + 1) * (1 + ε) * 9500 * (atom * cf) := by ring
        _ ≤ v * 10000 * (atom * cf) := mul_le_mul_of_nonneg_right q6 (by positivity)
        _ = _ := by ring
    have r2 : (debt : ℚ) * 10000 < v * cf := by
      apply lt_of_mul_lt_mul_right _ (by positivity : (0 : ℚ) ≤ atom * 10000)
      calc (debt : ℚ) * 10000 * (atom * 10000) = debt * atom * 10000 * 10000 := by ring
        _ < _ := r1
        _ = _ := by ring
    exact_mod_cast r2
  rintro ⟨hd, hcase⟩
  have hl := line hd
  have hcf0 : 0 < cf := by
    rcases Nat.eq_zero_or_pos cf with h | h
    · rw [h, Nat.mul_zero] at hl; omega
    · exact h
  rw [show maintenance cf = 10000 - cf by unfold maintenance; omega] at hcase
  have hcap : v * cf ≤ v * 8500 := Nat.mul_le_mul_left _ hcf
  rcases hcase with h | h
  · omega
  · obtain ⟨m, hm⟩ := Nat.exists_eq_add_of_le (show cf ≤ 10000 by omega)
    have e : v * 10000 = v * cf + v * m := by rw [hm, Nat.mul_add]
    rw [show 10000 - cf = m by omega, Nat.sub_mul] at h
    omega

/-- The same for the terms of a new loan. -/
theorem terms_safe {S price : ℕ} {p ε : ℚ} {debt atom : ℕ} (h : terms N c a effective most = some t) (hS : 0 < S)
    (hc : c.Priced S p ε) (hp : 0 ≤ p) (hprice : p ≤ price) (hε : 0 ≤ ε) (hε' : ε ≤ 1 / 100) (hatom : 0 < atom)
    (hdebt : debt ≤ t.maxDebt / atom) (hbig : 24 ≤ a * price / S / atom) :
    ¬ Liquidation.eligible (a * price / S / atom) debt (maintenance t.cf) := by
  obtain ⟨-, ha, h1, h2, h3, -⟩ := terms_spec h
  refine issued_safe hS hc ha hp hprice hε hε' h1 hatom ?_ hbig
  rw [← h2, ← h3]
  exact (Nat.le_div_iff_mul_le hatom).1 hdebt

/-- **A withdrawal is judged at no more crowding than the loan was issued at**: the recorded number
gives back at most the same part of today's debt reserve. -/
theorem reissue_le {effective₀ reserve₀ reserve : ℕ} (hN : 0 < N) (h : 0 < reserve₀) :
    crowding N effective₀ reserve₀ * reserve / N * reserve₀ ≤ effective₀ * reserve := by
  have h1 : crowding N effective₀ reserve₀ * reserve₀ ≤ effective₀ * N := by
    unfold crowding
    split
    · simp
    · rw [ite_eq_right h.ne']
      exact (Nat.mul_le_mul_right _ (min_le_left _ _)).trans (Nat.div_mul_le_self _ _)
  generalize crowding N effective₀ reserve₀ = k at *
  apply Nat.le_of_mul_le_mul_right (c := N) _ hN
  calc k * reserve / N * reserve₀ * N = k * reserve / N * N * reserve₀ := by ring
    _ ≤ k * reserve * reserve₀ := Nat.mul_le_mul_right _ (Nat.div_mul_le_self _ _)
    _ = k * reserve₀ * reserve := by ring
    _ ≤ effective₀ * N * reserve := Nat.mul_le_mul_right _ h1
    _ = _ := by ring

/-! ## Market health -/

/-- `debt_capped_global_health_contribution`: the collateral atoms a position adds to market
health, and their value in units. -/
def contribution (S capBps debt atoms price unit : ℕ) : ℕ × ℕ :=
  if debt = 0 ∨ atoms = 0 ∨ price = 0 then (0, 0)
  else
    let cap := debt * capBps / 10000
    let counted := min atoms (cap * S / price / unit)
    (counted, min (counted * unit * price / S) cap)

/-- The value never exceeds the cap, so the program's last `min` only stands in for a product too
wide for 128 bits. -/
theorem contribution_value {S capBps debt atoms price unit : ℕ}
    (h : ¬ (debt = 0 ∨ atoms = 0 ∨ price = 0)) :
    let k := contribution S capBps debt atoms price unit
    k.1 ≤ atoms ∧ k.2 = k.1 * unit * price / S ∧ k.2 ≤ debt * capBps / 10000 := by
  unfold contribution
  rw [ite_eq_right h]
  dsimp only
  generalize debt * capBps / 10000 = cap
  have h1 : min atoms (cap * S / price / unit) * unit * price / S ≤ cap := by
    apply Nat.div_le_of_le_mul
    calc min atoms (cap * S / price / unit) * unit * price
        ≤ cap * S / price / unit * unit * price :=
          Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ (min_le_right _ _))
      _ ≤ cap * S / price * price := Nat.mul_le_mul_right _ (Nat.div_mul_le_self _ _)
      _ ≤ cap * S := Nat.div_mul_le_self _ _
      _ = _ := Nat.mul_comm _ _
  exact ⟨min_le_left _ _, min_eq_left h1, min_le_right _ _⟩

/-- A record written at a lower price is worth today at most what writing it again would count, and
an atom. -/
theorem record_rise {S capBps debt debt' atoms price price' unit : ℕ} (hu : 0 < unit) (hp : 0 < price)
    (h : price ≤ price') (hd : debt ≤ debt') (h0 : 0 < debt) (ha : 0 < atoms) :
    (contribution S capBps debt atoms price unit).2 * S ≤
      ((contribution S capBps debt' atoms price' unit).1 + 1) * unit * price' := by
  have hp' : 0 < price' := lt_of_lt_of_le hp h
  obtain ⟨a1, a2, a3⟩ := contribution_value (S := S) (capBps := capBps) (debt := debt) (atoms := atoms)
    (price := price) (unit := unit) (by omega)
  generalize contribution S capBps debt atoms price unit = k at *
  have hcap : debt * capBps / 10000 ≤ debt' * capBps / 10000 := Nat.div_le_div_right (Nat.mul_le_mul_right _ hd)
  unfold contribution
  rw [ite_eq_right (by omega)]
  dsimp only
  generalize debt * capBps / 10000 = cap at *
  generalize debt' * capBps / 10000 = cap' at *
  rcases Nat.le_total atoms (cap' * S / price' / unit) with hm | hm
  · rw [min_eq_left hm]
    calc k.2 * S ≤ k.1 * unit * price := by rw [a2]; exact Nat.div_mul_le_self _ _
      _ ≤ (atoms + 1) * unit * price' :=
          Nat.mul_le_mul (Nat.mul_le_mul_right _ (a1.trans (Nat.le_succ _))) h
  · rw [min_eq_right hm]
    have h1 : cap' * S < (cap' * S / price' + 1) * price' := (Nat.div_lt_iff_lt_mul hp').1 (Nat.lt_succ_self _)
    have h2 : cap' * S / price' < (cap' * S / price' / unit + 1) * unit :=
      (Nat.div_lt_iff_lt_mul hu).1 (Nat.lt_succ_self _)
    calc k.2 * S ≤ cap' * S := Nat.mul_le_mul_right _ (a3.trans hcap)
      _ ≤ (cap' * S / price' + 1) * price' := h1.le
      _ ≤ _ := Nat.mul_le_mul_right _ h2

/-- A record written at a higher price counts no more collateral than writing it again would. -/
theorem record_fall {S capBps debt debt' atoms price price' unit : ℕ} (hp' : 0 < price') (h : price' ≤ price)
    (hd : debt ≤ debt') (h0 : 0 < debt) (ha : 0 < atoms) :
    (contribution S capBps debt atoms price unit).1 ≤ (contribution S capBps debt' atoms price' unit).1 := by
  unfold contribution
  rw [ite_eq_right (by omega), ite_eq_right (by omega)]
  dsimp only
  refine min_le_min_left _ (Nat.div_le_div_right ?_)
  exact (Nat.div_le_div_left h hp').trans
    (Nat.div_le_div_right (Nat.mul_le_mul_right _ (Nat.div_le_div_right (Nat.mul_le_mul_right _ hd))))

/-- `GlobalSideHealth`. -/
structure Health where
  effective : ℕ
  health : ℕ
  required : ℕ
  counted : ℕ
deriving DecidableEq, Repr

/-- The collateral that counts for a debt of `total`: `coll` units recorded at `value`, at no more
than their recorded value and no more than `capBps` of the debt, at today's price. -/
def counted (S capBps total coll value price : ℕ) : ℕ :=
  if price = 0 then 0 else min coll (min value (total * capBps / 10000) * S / price)

/-- `global_side_health_with_virtual_reserves`. `coll` is the aggregate contribution in units,
`value` its recorded value and `price` the symmetric EMA of the collateral. -/
def sideHealth (S capBps : ℕ) (c : Shadow) (existing total coll value price : ℕ) : Health :=
  let k := counted S capBps total coll value price
  if total = 0 then ⟨0, 2 ^ 64 - 1, 0, 0⟩
  else if c.debt ≤ total ∨ 2 ^ 128 ≤ c.coll + c.buy total then ⟨existing, 0, 2 ^ 128 - 1, 0⟩
  else if k = 0 then ⟨existing, 0, c.buy total, 0⟩
  else ⟨if k ≤ c.buy total then existing else cdiv (existing * c.buy total) k,
    min (k * 10000 / c.buy total) (2 ^ 64 - 1), c.buy total, k⟩

variable {S capBps existing total coll value price : ℕ}

theorem counted_le : counted S capBps total coll value price ≤ coll := by
  unfold counted
  split
  · exact Nat.zero_le _
  · exact min_le_left _ _

/-- What counts is worth at most the cap. -/
theorem counted_worth : counted S capBps total coll value price * price * 10000 ≤ total * capBps * S := by
  unfold counted
  split
  · simp
  · calc min coll (min value (total * capBps / 10000) * S / price) * price * 10000
        ≤ min value (total * capBps / 10000) * S / price * price * 10000 :=
          Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ (min_le_right _ _))
      _ ≤ min value (total * capBps / 10000) * S * 10000 := Nat.mul_le_mul_right _ (Nat.div_mul_le_self _ _)
      _ ≤ total * capBps / 10000 * S * 10000 :=
          Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ (min_le_right _ _))
      _ = total * capBps / 10000 * 10000 * S := by ring
      _ ≤ _ := Nat.mul_le_mul_right _ (Nat.div_mul_le_self _ _)

/-- What one position last wrote: its collateral, its debt then and now, and the price then. -/
structure Record where
  atoms : ℕ
  debt : ℕ
  now : ℕ
  price : ℕ

/-- **Counting old records never flatters a side** as long as all were written on one side of today's
price: what counts is at most what writing every position again would count, and one atom each. -/
theorem counted_le_rewritten {unit : ℕ} {l : List Record} (hu : 0 < unit) (hp : 0 < price)
    (hl : ∀ r ∈ l, 0 < r.atoms ∧ 0 < r.debt ∧ r.debt ≤ r.now ∧ 0 < r.price)
    (h : (∀ r ∈ l, r.price ≤ price) ∨ ∀ r ∈ l, price ≤ r.price) :
    counted S capBps total ((l.map fun r => (contribution S capBps r.debt r.atoms r.price unit).1).sum * unit)
        (l.map fun r => (contribution S capBps r.debt r.atoms r.price unit).2).sum price ≤
      ((l.map fun r => (contribution S capBps r.now r.atoms price unit).1).sum + l.length) * unit := by
  unfold counted
  rw [ite_eq_right hp.ne']
  rcases h with h | h
  · refine (min_le_right _ _).trans ?_
    refine (Nat.div_le_div_right (Nat.mul_le_mul_right _ (min_le_left _ _))).trans ?_
    apply Nat.div_le_of_le_mul
    rw [Nat.mul_comm price]
    induction l with
    | nil => simp
    | cons r l ih =>
      obtain ⟨b1, b2, b3, b4⟩ := hl r List.mem_cons_self
      have h1 := record_rise (S := S) (capBps := capBps) (atoms := r.atoms) (unit := unit) hu b4
        (h r List.mem_cons_self) b3 b2 b1
      have h2 := ih (fun r hr => hl r (List.mem_cons_of_mem _ hr)) (fun r hr => h r (List.mem_cons_of_mem _ hr))
      simp only [List.map_cons, List.sum_cons, List.length_cons]
      calc _ = (contribution S capBps r.debt r.atoms r.price unit).2 * S +
            (l.map fun r => (contribution S capBps r.debt r.atoms r.price unit).2).sum * S := by ring
        _ ≤ _ := Nat.add_le_add h1 h2
        _ = _ := by ring
  · refine (min_le_left _ _).trans (Nat.mul_le_mul_right _ ?_)
    refine le_trans ?_ (Nat.le_add_right _ _)
    apply List.sum_le_sum
    intro r hr
    obtain ⟨b1, b2, b3, b4⟩ := hl r hr
    exact record_fall hp (h r hr) b3 b2 b1

theorem sideHealth_le : (sideHealth S capBps c existing total coll value price).effective ≤ existing := by
  unfold sideHealth
  generalize counted S capBps total coll value price = k
  dsimp only
  split
  · exact Nat.zero_le _
  split
  · exact le_rfl
  split
  · exact le_rfl
  rename_i h
  dsimp only
  split
  · exact le_rfl
  · rw [cdiv_le_iff (by omega)]
    exact Nat.mul_le_mul_left _ (by omega)

/-- Either the others count in full, or the counted collateral pays all the debt. -/
theorem sideHealth_cases (hx : 0 < c.coll) (ht : 0 < total) :
    (sideHealth S capBps c existing total coll value price).effective = existing ∨
      total ≤ c.sell (counted S capBps total coll value price) := by
  unfold sideHealth
  generalize counted S capBps total coll value price = k
  dsimp only
  rw [ite_eq_right ht.ne']
  split
  · exact .inl rfl
  rename_i h0
  push Not at h0
  split
  · exact .inl rfl
  dsimp only
  split
  · exact .inl rfl
  · exact .inr ((Shadow.buy_le_iff hx h0.1).1 (by omega))

/-- **At a health of 100% or more, the counted collateral pays all the debt** when it is sold at
once on the shadow curve. -/
theorem sideHealth_covers (hx : 0 < c.coll) (ht : 0 < total)
    (h : 10000 ≤ (sideHealth S capBps c existing total coll value price).health) :
    total ≤ c.sell (counted S capBps total coll value price) := by
  unfold sideHealth at h
  generalize counted S capBps total coll value price = k at *
  dsimp only at h
  rw [ite_eq_right ht.ne'] at h
  split at h
  · exact absurd h (by norm_num)
  rename_i h0
  push Not at h0
  split at h
  · exact absurd h (by norm_num)
  refine (Shadow.buy_le_iff hx h0.1).1 ?_
  have h2 : 10000 ≤ k * 10000 / c.buy total := h.trans (min_le_left _ _)
  rcases Nat.eq_zero_or_pos (c.buy total) with h3 | h3
  · rw [h3]; exact Nat.zero_le _
  · have := (Nat.le_div_iff_mul_le h3).1 h2
    omega

/-- **Market health hides a bounded part of the others' debt**: at most `1 − 10,000/cap` of it, a
third at the default cap of 15,000. Needs a total debt worth at least a unit of collateral, plus
the rounding `ε` of the shadow curve's price. -/
theorem discount_ge {p ε : ℚ} (hx : 0 < c.coll) (hc : c.Priced S p ε) (hε : 0 ≤ ε) (hprice : p ≤ price)
    (hprice0 : 0 < price) (hcap : 10000 ≤ capBps) (ht : 0 < total)
    (hbig : (price : ℚ) * (1 + ε * (1 + c.coll)) ≤ S * total) :
    existing * 10000 ≤ (sideHealth S capBps c existing total coll value price).effective * capBps := by
  have full : existing * 10000 ≤ existing * capBps := Nat.mul_le_mul_left _ hcap
  have h3 := counted_worth (S := S) (capBps := capBps) (total := total) (coll := coll) (value := value) (price := price)
  unfold sideHealth
  generalize counted S capBps total coll value price = k at *
  dsimp only
  rw [ite_eq_right ht.ne']
  split
  · exact full
  rename_i h0
  push Not at h0
  split
  · exact full
  rename_i h1
  dsimp only
  split
  · exact full
  -- What is needed is worth at least the debt.
  have h4 : total * c.coll ≤ c.buy total * (c.debt - total) := (cdiv_le_iff (by omega)).1 le_rfl
  have h5 : S * total ≤ c.buy total * price := by
    obtain ⟨r, hr⟩ := Nat.exists_eq_add_of_le h0.1.le
    rw [hr, Nat.add_sub_cancel_left] at h4
    have q1 : (total : ℚ) * c.coll ≤ c.buy total * r := by exact_mod_cast h4
    have q2 : ((total : ℚ) + r) * S ≤ (c.coll + 1) * (p * (1 + ε)) := by
      have := hc; unfold Shadow.Priced at this; rw [hr] at this; push_cast at this; exact this
    have q3 : ((c.coll : ℚ) + 1) * (p * (1 + ε)) ≤ (c.coll + 1) * (price * (1 + ε)) := by
      apply mul_le_mul_of_nonneg_left _ (by positivity)
      exact mul_le_mul_of_nonneg_right hprice (by linarith)
    have q4 : (r : ℚ) * S ≤ c.coll * price := by nlinarith
    have hx' : (0 : ℚ) < c.coll := by exact_mod_cast hx
    have q5 : (S : ℚ) * total * c.coll ≤ c.buy total * price * c.coll :=
      calc (S : ℚ) * total * c.coll = total * c.coll * S := by ring
        _ ≤ c.buy total * r * S := mul_le_mul_of_nonneg_right q1 (Nat.cast_nonneg _)
        _ = c.buy total * (r * S) := by ring
        _ ≤ c.buy total * (c.coll * price) := mul_le_mul_of_nonneg_left q4 (Nat.cast_nonneg _)
        _ = _ := by ring
    exact_mod_cast le_of_mul_le_mul_right q5 hx'
  have h6 : k * 10000 ≤ c.buy total * capBps := by
    apply Nat.le_of_mul_le_mul_right (c := price) _ hprice0
    calc k * 10000 * price = k * price * 10000 := by ring
      _ ≤ total * capBps * S := h3
      _ = S * total * capBps := by ring
      _ ≤ c.buy total * price * capBps := Nat.mul_le_mul_right _ h5
      _ = _ := by ring
  have hk : 0 < k := by omega
  have h7 : existing * c.buy total ≤ cdiv (existing * c.buy total) k * k := (cdiv_le_iff hk).1 le_rfl
  apply Nat.le_of_mul_le_mul_right (c := k) _ hk
  calc existing * 10000 * k = existing * (k * 10000) := by ring
    _ ≤ existing * (c.buy total * capBps) := Nat.mul_le_mul_left _ h6
    _ = existing * c.buy total * capBps := by ring
    _ ≤ cdiv (existing * c.buy total) k * k * capBps := Nat.mul_le_mul_right _ h7
    _ = _ := by ring

/-! ## Loans -/

/-- `fee_discounted_contribution`. -/
def discounted (k : ℕ × ℕ) (haircut : ℕ) : ℕ × ℕ :=
  (k.1 * (10000 - haircut) / 10000, k.2 * (10000 - haircut) / 10000)

/-- What a loan is judged by: the shadow curve, the collateral's symmetric EMA, the units in one atom
of each token, and all public debt on the side with its recorded collateral. -/
structure Reading where
  curve : Shadow
  price : ℕ
  capBps : ℕ
  unit : ℕ
  atom : ℕ
  index : ℕ
  shares : ℕ
  recorded : ℕ × ℕ
  fees : Fees

/-- One side of a `BorrowPosition`. -/
structure Loan where
  shares : ℕ
  collateral : ℕ
  recorded : ℕ × ℕ
  cf : ℕ
  crowding : ℕ
deriving DecidableEq, Repr

structure Judged where
  debt : ℕ
  recorded : ℕ × ℕ
  health : Health
  terms : Terms
deriving DecidableEq, Repr

/-- `position_borrow_projection` and `position_withdrawal_projection`: the loan with `added` shares
of debt and `collateral` atoms. -/
def judge (N S : ℕ) (r : Reading) (q : Loan) (added collateral : ℕ) (most : Option ℕ) : Option Judged :=
  let debt := Debt.ofShares N (q.shares + added) r.index
  let mine := contribution S r.capBps (debt * r.atom) collateral r.price r.unit
  let all := discounted (r.recorded.1 - q.recorded.1 + mine.1, r.recorded.2 - q.recorded.2 + mine.2) r.fees.haircut
  let health := sideHealth S r.capBps r.curve (Debt.ofShares N (r.shares - q.shares) r.index * r.atom)
    (Debt.ofShares N (r.shares + added) r.index * r.atom) (all.1 * r.unit) all.2 r.price
  if r.shares < q.shares ∨ r.recorded.1 < q.recorded.1 ∨ r.recorded.2 < q.recorded.2 then none
  else
    (terms N r.curve (r.fees.credit collateral * r.unit) health.effective most).map fun t => ⟨debt, mine, health, t⟩

/-- `borrow`, the health part. -/
def borrow (N S : ℕ) (r : Reading) (q : Loan) (amount : ℕ) : Option Loan :=
  let added := Debt.toShares N amount r.index
  (judge N S r q added q.collateral none).bind fun j =>
    if j.terms.maxDebt / r.atom < j.debt then none
    else some ⟨q.shares + added, q.collateral, j.recorded, j.terms.cf, j.terms.crowding⟩

/-- What `position_withdrawal_projection` allows the remaining collateral to owe, in atoms. -/
def limitAt (r : Reading) (collateral cf : ℕ) : ℕ :=
  r.curve.sell (r.fees.credit collateral * r.unit) * maxCf cf / 10000 / r.atom

/-- `withdraw_collateral` from a position that owes. -/
def withdraw (N S : ℕ) (r : Reading) (q : Loan) (amount : ℕ) : Option Loan :=
  if q.collateral < amount then none
  else
    (judge N S r q 0 (q.collateral - amount) (some q.crowding)).bind fun j =>
      let cf := min j.terms.cf q.cf
      if limitAt r (q.collateral - amount) cf < j.debt then none
      else some ⟨q.shares, q.collateral - amount, j.recorded, cf, q.crowding⟩

/-- `liquidation_value`, in atoms of the debt. -/
def Reading.worth (S : ℕ) (r : Reading) (collateral : ℕ) : ℕ :=
  r.fees.credit collateral * r.unit * r.price / S / r.atom

/-- Whether anyone may liquidate the loan at this reading. -/
def Loan.Liquidatable (N S : ℕ) (r : Reading) (q : Loan) : Prop :=
  Liquidation.eligible (r.worth S q.collateral) (Debt.ofShares N q.shares r.index) (maintenance q.cf)

/-- The conditions on a reading: the shadow curve doesn't pay more than the price that liquidations
use, up to its rounding. -/
def Reading.Fair (S : ℕ) (r : Reading) : Prop :=
  0 < S ∧ 0 < r.atom ∧ ∃ p ε : ℚ, r.curve.Priced S p ε ∧ 0 ≤ p ∧ p ≤ r.price ∧ 0 ≤ ε ∧ ε ≤ 1 / 100

theorem judge_spec {r : Reading} {q : Loan} {added collateral : ℕ} {j : Judged}
    (h : judge N S r q added collateral most = some j) :
    j.debt = Debt.ofShares N (q.shares + added) r.index ∧
      ∃ e, terms N r.curve (r.fees.credit collateral * r.unit) e most = some j.terms := by
  unfold judge at h
  dsimp only at h
  split at h
  · cases h
  · obtain ⟨t, h1, h2⟩ := Option.map_eq_some_iff.1 h
    subst h2
    exact ⟨rfl, _, h1⟩

/-- **A new loan can't be liquidated at the reading it was issued at.** -/
theorem borrow_safe {r : Reading} {q q' : Loan} {amount : ℕ} (hr : r.Fair S) (h : borrow N S r q amount = some q')
    (hbig : 24 ≤ r.worth S q'.collateral) : ¬ q'.Liquidatable N S r := by
  obtain ⟨hS, hatom, p, ε, hc, hp, hprice, hε, hε'⟩ := hr
  unfold borrow at h
  dsimp only at h
  obtain ⟨j, h1, h2⟩ := Option.bind_eq_some_iff.1 h
  obtain ⟨h3, e, h4⟩ := judge_spec h1
  split at h2
  · cases h2
  · rename_i h5
    have := Option.some.inj h2
    subst this
    refine terms_safe h4 hS hc hp hprice hε hε' hatom ?_ hbig
    rw [← h3]
    omega

/-- **A withdrawal can't leave a loan that is liquidatable at the same reading**, and never raises
its collateral factor. -/
theorem withdraw_safe {r : Reading} {q q' : Loan} {amount : ℕ} (hr : r.Fair S) (h : withdraw N S r q amount = some q')
    (hbig : 24 ≤ r.worth S q'.collateral) : ¬ q'.Liquidatable N S r ∧ q'.cf ≤ q.cf := by
  obtain ⟨hS, hatom, p, ε, hc, hp, hprice, hε, hε'⟩ := hr
  unfold withdraw at h
  split at h
  · cases h
  obtain ⟨j, h1, h2⟩ := Option.bind_eq_some_iff.1 h
  obtain ⟨h3, e, h4⟩ := judge_spec h1
  obtain ⟨-, ha, hcf, -⟩ := terms_spec h4
  dsimp only at h2
  split at h2
  · cases h2
  · rename_i h5
    have := Option.some.inj h2
    subst this
    refine ⟨issued_safe hS hc ha hp hprice hε hε' ((min_le_left _ _).trans hcf) hatom ?_ hbig, min_le_right _ _⟩
    rw [Nat.add_zero] at h3
    rw [← h3]
    exact (Nat.le_div_iff_mul_le hatom).1 (Nat.le_of_not_lt h5)

/-! ## All positions together -/

/-- Positions opened one after another at one reading of prices and depth: `E` is their total debt
and `A` all their collateral. An opening passes the program's check with its health step and its
credit limit; share rounding can add an atom to the total. Debt can be repaid and collateral added
in between. -/
inductive Book (N S capBps price atom : ℕ) (c : Shadow) : ℕ → ℕ → Prop
  | empty : Book N S capBps price atom c 0 0
  | opened {E A a D E' coll value : ℕ} {t : Terms} (before : Book N S capBps price atom c E A)
      (recorded : coll ≤ A + a) (total : E' ≤ E + D + atom) (size : 19 * atom ≤ D) (pos : 0 < D)
      (issued : terms N c a (sideHealth S capBps c E E' coll value price).effective none = some t)
      (within : D ≤ t.maxDebt) : Book N S capBps price atom c E' (A + a)
  | eased {E A E' A' : ℕ} (before : Book N S capBps price atom c E A) (repaid : E' ≤ E) (added : A ≤ A') :
      Book N S capBps price atom c E' A'

/-- **All their collateral, sold at once on the shadow curve, pays all their debt**, however many
positions it is spread over. -/
theorem Book.covered {N S capBps price atom E A : ℕ} {c : Shadow} (h : Book N S capBps price atom c E A) :
    E ≤ c.sell A := by
  induction h with
  | empty => exact Nat.zero_le _
  | @opened E A a D E' coll value t before recorded total size pos issued within ih =>
    rcases Nat.eq_zero_or_pos E' with h0 | h0
    · rw [h0]; exact Nat.zero_le _
    have hx : 0 < c.coll := (terms_spec issued).1
    have hsame := (terms_spec issued).2.2.2.2.2.2.1 rfl
    obtain ⟨h1, h2⟩ := terms_cover issued (by omega)
    rcases sideHealth_cases (S := S) (capBps := capBps) (existing := E) (coll := coll) (value := value)
      (price := price) hx h0 with h3 | h3
    · rw [hsame, h3] at h1 h2
      have h5 : c.sell (c.buy E + a) ≤ c.sell (A + a) :=
        Shadow.sell_mono (Nat.add_le_add_right ((Shadow.buy_le_iff hx h1).2 ih) _)
      omega
    · exact h3.trans (Shadow.sell_mono (counted_le.trans recorded))
  | eased before repaid added ih => exact repaid.trans (ih.trans (Shadow.sell_mono added))

end Lending

end Dusk
