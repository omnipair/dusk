import Mathlib.Algebra.Order.Field.Basic
import Mathlib.Algebra.Order.Ring.Rat
import Mathlib.Data.Rat.Cast.Order
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.LinearCombination
import Mathlib.Tactic.Ring

/-!
# The hedge of the hLP vaults

Two vaults hold LP shares next to the ordinary LPs. The base vault's value is counted in base, so
it owes the quote half of its position, and the quote vault owes the base half of its own.
`transitions/liquidity/hlp/integrated.rs` rebuilds those debts after every trade from the ordinary
reserves and the vaults' equities, rounding down, and prices the pool at the point that is left for
ordinary LPs.

* `Book.ratio`, `Book.price_kept`: the pool with both hedges has the price of the ordinary reserves.
* `Book.point_eq`: the pricing point computed from the whole pool is the ordinary reserves exactly.
  No rounding is left in it, whatever the sizes. This is why the backing theorem of the curve
  (`Dusk.Native.History`), which is about pricing points, also speaks about the reserves.
* `Book.ordinary_kept`, `Book.vault_kept`: turning equities into whole shares never costs ordinary
  LPs more than one curve unit, and costs a vault less than one share.
* `inventory_conserved`: `HlpCurveBasis::from_inventory` divides the reserves without a remainder.

Everything is in curve units of `10^-12` tokens or finer. The rounding of the debts to whole atoms
happens when the plan is applied and isn't part of this file.
-/

namespace Dusk

namespace Hedge

/-- `ownership_basis` and `backing_equities`: what ordinary LPs hold, and the vaults' equities, the
base vault's in base and the quote vault's in quote. -/
structure Book where
  base : ℕ
  quote : ℕ
  baseEquity : ℕ
  quoteEquity : ℕ

namespace Book

variable (s : Book)

/-- Base owed by the quote vault, and quote owed by the base vault. -/
def baseDebt : ℕ := s.quoteEquity * s.base / s.quote
def quoteDebt : ℕ := s.baseEquity * s.quote / s.base

/-- `materialized_hlp_endpoint`. -/
def totalBase : ℕ := s.base + s.baseEquity + s.baseDebt
def totalQuote : ℕ := s.quote + s.quoteEquity + s.quoteDebt

/-- The other token's half of each vault's claim, at the pool's own price. -/
def baseOpposite : ℕ := s.baseEquity * s.totalQuote / s.totalBase
def quoteOpposite : ℕ := s.quoteEquity * s.totalBase / s.totalQuote

/-- `value` in `reconstructed_curve_point`: what a claim is worth beyond a debt. -/
def net (claim debt numerator denominator : ℕ) : ℤ :=
  if claim < debt then -((debt - claim) * numerator / denominator : ℕ)
  else ((claim - debt) * numerator / denominator : ℕ)

/-- `reconstructed_curve_point`: the pool less both vaults' equities and debts. -/
def pointBase : ℤ :=
  s.totalBase - (s.baseEquity + net s.baseOpposite s.quoteDebt s.totalBase s.totalQuote) - s.baseDebt
def pointQuote : ℤ :=
  s.totalQuote - (s.quoteEquity + net s.quoteOpposite s.baseDebt s.totalQuote s.totalBase) - s.quoteDebt

/-- The same pool with the tokens exchanged. -/
def swap : Book := ⟨s.quote, s.base, s.quoteEquity, s.baseEquity⟩

variable {s} (hb : 0 < s.base) (hq : 0 < s.quote)
include hb hq

/-! ## The price -/

omit hq in
theorem totalBase_pos : 0 < s.totalBase := by unfold totalBase; omega
omit hb in
theorem totalQuote_pos : 0 < s.totalQuote := by unfold totalQuote; omega

omit hb hq in
/-- The whole pool is on the price of the ordinary reserves, up to the two roundings. -/
theorem ratio : (s.totalBase : ℤ) * s.quote - s.totalQuote * s.base =
    (s.baseEquity * s.quote % s.base : ℕ) - (s.quoteEquity * s.base % s.quote : ℕ) := by
  have h1 : (s.base : ℤ) * s.quoteDebt + (s.baseEquity * s.quote % s.base : ℕ) = s.baseEquity * s.quote := by
    exact_mod_cast Nat.div_add_mod (s.baseEquity * s.quote) s.base
  have h2 : (s.quote : ℤ) * s.baseDebt + (s.quoteEquity * s.base % s.quote : ℕ) = s.quoteEquity * s.base := by
    exact_mod_cast Nat.div_add_mod (s.quoteEquity * s.base) s.quote
  have h3 : (s.totalBase : ℤ) = s.base + s.baseEquity + s.baseDebt := by unfold totalBase; push_cast; ring
  have h4 : (s.totalQuote : ℤ) = s.quote + s.quoteEquity + s.quoteDebt := by unfold totalQuote; push_cast; ring
  rw [h3, h4]
  linear_combination h2 - h1

/-- As prices: the two differ by less than one unit in the larger of the ordinary reserves. -/
theorem price_kept : |(s.totalBase : ℚ) / s.totalQuote - s.base / s.quote| <
    max (s.base : ℚ) s.quote / (s.totalQuote * s.quote) := by
  have h := s.ratio
  have h1 : (s.baseEquity * s.quote % s.base : ℕ) < s.base := Nat.mod_lt _ hb
  have h2 : (s.quoteEquity * s.base % s.quote : ℕ) < s.quote := Nat.mod_lt _ hq
  have hT := s.totalQuote_pos hq
  generalize s.baseEquity * s.quote % s.base = r1 at *
  generalize s.quoteEquity * s.base % s.quote = r2 at *
  generalize s.totalBase = B at *
  generalize s.totalQuote = Q at *
  have hQ : (0 : ℚ) < Q := by exact_mod_cast hT
  have hq' : (0 : ℚ) < s.quote := by exact_mod_cast hq
  have e : (B : ℚ) / Q - s.base / s.quote = (r1 - r2) / (Q * s.quote) := by
    rw [div_sub_div _ _ hQ.ne' hq'.ne']
    congr 1
    have := congrArg (Int.cast (R := ℚ)) h
    push_cast at this
    linarith
  rw [e, abs_div, abs_of_pos (mul_pos hQ hq')]
  refine div_lt_div_of_pos_right ?_ (mul_pos hQ hq')
  have h3 : (r1 : ℚ) < s.base := by exact_mod_cast h1
  have h4 : (r2 : ℚ) < s.quote := by exact_mod_cast h2
  have h5 : (0 : ℚ) ≤ r1 := Nat.cast_nonneg _
  have h6 : (0 : ℚ) ≤ r2 := Nat.cast_nonneg _
  have h7 := le_max_left (s.base : ℚ) s.quote
  have h8 := le_max_right (s.base : ℚ) s.quote
  rw [abs_lt]
  constructor <;> linarith

/-! ## The pricing point -/

omit hb hq in
theorem quoteDebt_mul_le : s.quoteDebt * s.base ≤ s.baseEquity * s.quote := Nat.div_mul_le_self _ _
omit hb hq in
theorem baseDebt_mul_le : s.baseDebt * s.quote ≤ s.quoteEquity * s.base := Nat.div_mul_le_self _ _

/-- The base vault's quote claim always covers its debt. -/
theorem claim_ge : s.quoteDebt ≤ s.baseOpposite := by
  unfold baseOpposite
  rw [Nat.le_div_iff_mul_le (s.totalBase_pos hb)]
  have h1 := s.quoteDebt_mul_le
  have h2 := s.baseDebt_mul_le
  -- The two debts are at most the two equities, multiplied together.
  have h3 : s.quoteDebt * s.baseDebt ≤ s.baseEquity * s.quoteEquity := by
    refine Nat.le_of_mul_le_mul_right ?_ (Nat.mul_pos hb hq)
    calc s.quoteDebt * s.baseDebt * (s.base * s.quote) = s.quoteDebt * s.base * (s.baseDebt * s.quote) := by ring
      _ ≤ s.baseEquity * s.quote * (s.quoteEquity * s.base) := Nat.mul_le_mul h1 h2
      _ = _ := by ring
  unfold totalBase totalQuote
  nlinarith

/-- And what it covers it by is worth less than one unit of base. -/
theorem claim_lt : (s.baseOpposite - s.quoteDebt) * s.totalBase < s.totalQuote := by
  have hge := s.claim_ge hb hq
  obtain ⟨n, hn⟩ := Nat.exists_eq_add_of_le hge
  rw [hn, Nat.add_sub_cancel_left]
  rcases Nat.eq_zero_or_pos n with h0 | h0
  · rw [h0, Nat.zero_mul]; exact s.totalQuote_pos hq
  have hle : s.baseOpposite * s.totalBase ≤ s.baseEquity * s.totalQuote := Nat.div_mul_le_self _ _
  rw [hn] at hle
  have e1 : s.base * s.quoteDebt + s.baseEquity * s.quote % s.base = s.baseEquity * s.quote := Nat.div_add_mod _ _
  have e2 : s.quote * s.baseDebt + s.quoteEquity * s.base % s.quote = s.quoteEquity * s.base := Nat.div_add_mod _ _
  have h1 : s.baseEquity * s.quote % s.base < s.base := Nat.mod_lt _ hb
  have h2 : s.quoteEquity * s.base % s.quote < s.quote := Nat.mod_lt _ hq
  have eB : s.totalBase = s.base + s.baseEquity + s.baseDebt := rfl
  have eQ : s.totalQuote = s.quote + s.quoteEquity + s.quoteDebt := rfl
  generalize s.baseEquity * s.quote % s.base = r at *
  generalize s.quoteEquity * s.base % s.quote = t at *
  generalize s.baseDebt = db at *
  generalize s.quoteDebt = dq at *
  generalize s.totalBase = B at *
  generalize s.totalQuote = Q at *
  generalize s.baseEquity = eb at *
  generalize s.quoteEquity = eq at *
  generalize s.base = b at *
  generalize s.quote = q at *
  clear hn hge
  -- Multiplied by `b`, the excess is exactly the two remainders.
  have key : b * (n * B) ≤ b * r + db * r + eb * t := by
    have e3 : b * (eb * Q) = b * (dq * B) + (b * r + db * r + eb * t) := by
      zify at e1 e2 ⊢
      rw [eB, eQ]
      push_cast
      linear_combination (-(b : ℤ) - db) * e1 - (eb : ℤ) * e2
    have h3 := Nat.mul_le_mul_left b hle
    rw [Nat.add_mul, Nat.mul_add] at h3
    omega
  have h3 : b * B ≤ b * (n * B) := Nat.mul_le_mul_left _ (Nat.le_mul_of_pos_left _ h0)
  -- At least one whole unit of excess needs `b < q`.
  have hbq : b < q := by
    by_contra hcon
    push Not at hcon
    have h4 : db * r ≤ db * b := Nat.mul_le_mul_left _ h1.le
    have h5 : eb * t ≤ eb * b := Nat.mul_le_mul_left _ (h2.le.trans hcon)
    have h6 : b * r < b * b := Nat.mul_lt_mul_of_pos_left h1 hb
    have h7 : b * B = b * b + b * eb + b * db := by rw [eB]; ring
    nlinarith
  refine Nat.lt_of_mul_lt_mul_left (a := b) (key.trans_lt ?_)
  have h4 : db * r ≤ eq * b := by
    calc db * r ≤ db * q := Nat.mul_le_mul_left _ (h1.le.trans hbq.le)
      _ ≤ eq * b := by rw [Nat.mul_comm db]; omega
  have h5 : eb * t ≤ b * dq + r := by
    calc eb * t ≤ eb * q := Nat.mul_le_mul_left _ h2.le
      _ = b * dq + r := e1.symm
  have h6 : b * r + r < b * q := by
    calc b * r + r = (b + 1) * r := by ring
      _ ≤ q * r := Nat.mul_le_mul_right _ hbq
      _ < q * b := Nat.mul_lt_mul_of_pos_left h1 hq
      _ = b * q := Nat.mul_comm _ _
  have h7 : b * Q = b * q + eq * b + b * dq := by rw [eQ]; ring
  omega

theorem net_eq : net s.baseOpposite s.quoteDebt s.totalBase s.totalQuote = 0 := by
  unfold net
  rw [ite_eq_right (not_lt.2 (s.claim_ge hb hq)), Nat.div_eq_of_lt (s.claim_lt hb hq)]
  rfl

/-- **The pricing point is what ordinary LPs hold**, to the last unit. -/
theorem point_eq : s.pointBase = s.base ∧ s.pointQuote = s.quote := by
  constructor
  · unfold pointBase
    rw [s.net_eq hb hq]
    unfold totalBase; push_cast; ring
  · unfold pointQuote
    have h : net s.quoteOpposite s.baseDebt s.totalQuote s.totalBase = 0 := by
      have e : s.swap.totalBase = s.totalQuote := rfl
      have e' : s.swap.totalQuote = s.totalBase := rfl
      have := s.swap.net_eq hq hb
      rwa [e, e'] at this
    rw [h]
    unfold totalQuote; push_cast; ring

/-! ## Shares

`reconstruct_hlp_ownership`: ordinary shares never change; each vault gets the whole shares its
equity is worth. -/

omit hb hq in
/-- Shares of the base vault, of the quote vault, and of everyone. -/
def baseShares (s : Book) (ordinary : ℕ) : ℕ := ordinary * s.baseEquity / s.base
omit hb hq in
def quoteShares (s : Book) (ordinary : ℕ) : ℕ := ordinary * s.quoteEquity / s.quote
omit hb hq in
def supply (s : Book) (ordinary : ℕ) : ℕ := ordinary + s.baseShares ordinary + s.quoteShares ordinary

theorem supply_mul_le (n : ℕ) : s.supply n * s.base ≤ n * (s.totalBase + 1) ∧
    s.supply n * s.quote ≤ n * (s.totalQuote + 1) := by
  have h1 : s.baseShares n * s.base ≤ n * s.baseEquity := Nat.div_mul_le_self _ _
  have h2 : s.quoteShares n * s.quote ≤ n * s.quoteEquity := Nat.div_mul_le_self _ _
  have h3 : s.quoteEquity * s.base < (s.baseDebt + 1) * s.quote := by
    unfold baseDebt; rw [Nat.add_mul, Nat.one_mul]; exact Nat.lt_div_mul_add hq
  have h4 : s.baseEquity * s.quote < (s.quoteDebt + 1) * s.base := by
    unfold quoteDebt; rw [Nat.add_mul, Nat.one_mul]; exact Nat.lt_div_mul_add hb
  have h5 : s.quoteShares n * s.base ≤ n * (s.baseDebt + 1) := by
    refine Nat.le_of_mul_le_mul_right ?_ hq
    calc s.quoteShares n * s.base * s.quote = s.quoteShares n * s.quote * s.base := by ring
      _ ≤ n * s.quoteEquity * s.base := Nat.mul_le_mul_right _ h2
      _ = n * (s.quoteEquity * s.base) := by ring
      _ ≤ n * ((s.baseDebt + 1) * s.quote) := Nat.mul_le_mul_left _ h3.le
      _ = _ := by ring
  have h6 : s.baseShares n * s.quote ≤ n * (s.quoteDebt + 1) := by
    refine Nat.le_of_mul_le_mul_right ?_ hb
    calc s.baseShares n * s.quote * s.base = s.baseShares n * s.base * s.quote := by ring
      _ ≤ n * s.baseEquity * s.quote := Nat.mul_le_mul_right _ h1
      _ = n * (s.baseEquity * s.quote) := by ring
      _ ≤ n * ((s.quoteDebt + 1) * s.base) := Nat.mul_le_mul_left _ h4.le
      _ = _ := by ring
  unfold supply totalBase totalQuote
  constructor <;> nlinarith

/-- Ordinary LPs' part of the whole pool is their reserves, less at most one unit of each token. -/
theorem ordinary_kept {n : ℕ} (hn : 0 < n) : s.base - 1 ≤ s.totalBase * n / s.supply n ∧
    s.quote - 1 ≤ s.totalQuote * n / s.supply n := by
  obtain ⟨h1, h2⟩ := s.supply_mul_le hb hq n
  have hle : n ≤ s.supply n := by unfold supply; omega
  have hS : 0 < s.supply n := hn.trans_le hle
  generalize s.supply n = S at *
  rw [Nat.le_div_iff_mul_le hS, Nat.le_div_iff_mul_le hS, Nat.sub_mul, Nat.sub_mul, Nat.one_mul]
  constructor
  · rw [Nat.mul_comm S] at h1; rw [Nat.mul_comm s.totalBase]; rw [Nat.mul_add] at h1; omega
  · rw [Nat.mul_comm S] at h2; rw [Nat.mul_comm s.totalQuote]; rw [Nat.mul_add] at h2; omega

/-- One share more would cover the base vault's equity in base and its debt in quote. -/
theorem vault_kept {n : ℕ} (hn : 0 < n) :
    s.baseEquity * s.supply n < (s.baseShares n + 1) * (s.totalBase + 1) ∧
      s.quoteDebt * s.supply n < (s.baseShares n + 1) * (s.totalQuote + 1) := by
  obtain ⟨h1, h2⟩ := s.supply_mul_le hb hq n
  have h3 : n * s.baseEquity < (s.baseShares n + 1) * s.base := by
    unfold baseShares; rw [Nat.add_mul, Nat.one_mul]; exact Nat.lt_div_mul_add hb
  have h4 := s.quoteDebt_mul_le
  generalize s.supply n = S at *
  generalize s.baseShares n + 1 = m at *
  constructor
  · -- `e·S·b ≤ e·n·(B + 1) < m·b·(B + 1)`
    refine Nat.lt_of_mul_lt_mul_right (a := s.base) ?_
    calc s.baseEquity * S * s.base = s.baseEquity * (S * s.base) := by ring
      _ ≤ s.baseEquity * (n * (s.totalBase + 1)) := Nat.mul_le_mul_left _ h1
      _ = n * s.baseEquity * (s.totalBase + 1) := by ring
      _ < m * s.base * (s.totalBase + 1) := Nat.mul_lt_mul_of_pos_right h3 (Nat.succ_pos _)
      _ = _ := by ring
  · refine Nat.lt_of_mul_lt_mul_right (a := s.base * n) ?_
    calc s.quoteDebt * S * (s.base * n) = s.quoteDebt * s.base * S * n := by ring
      _ ≤ s.baseEquity * s.quote * S * n := Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ h4)
      _ = s.baseEquity * n * (S * s.quote) := by ring
      _ ≤ s.baseEquity * n * (n * (s.totalQuote + 1)) := Nat.mul_le_mul_left _ h2
      _ = n * s.baseEquity * (n * (s.totalQuote + 1)) := by ring
      _ < m * s.base * (n * (s.totalQuote + 1)) :=
          Nat.mul_lt_mul_of_pos_right h3 (Nat.mul_pos hn (Nat.succ_pos _))
      _ = _ := by ring

end Book

/-! ## Carried funding and frozen vaults -/

/-- The fields of `IntegratedCurveState` the rebuild reads, in curve units. Offsets are signed. A frozen
vault takes no part in the hedge; its debt keeps the reserve leg it funded: `baseLeg` for the
quote vault and `quoteLeg` for the base vault. -/
structure State where
  /-- `ordinary_base` and `ordinary_quote`: the coordinates trades move. -/
  base : ℕ
  quote : ℕ
  /-- `ordinary_*_book_offset`. -/
  baseBook : ℤ
  quoteBook : ℤ
  baseEquity : ℕ
  quoteEquity : ℕ
  /-- `funding_carry_cover`. -/
  baseCover : ℕ
  quoteCover : ℕ
  /-- Interest the vaults still owe: base for the quote vault, quote for the base vault. -/
  baseCarry : ℕ
  quoteCarry : ℕ
  baseLeg : Option ℕ
  quoteLeg : Option ℕ
  /-- The frozen offset and the pricing offset. -/
  baseShift : ℤ
  quoteShift : ℤ

namespace State

variable (s : State)

/-- `book_ordinary`. -/
def ownBase : ℤ := s.base + s.baseBook
def ownQuote : ℤ := s.quote + s.quoteBook

/-- `ownership_basis`, with `backing_equities`. -/
def book : Book :=
  let carry (n : ℕ) : ℕ := if 0 < s.baseCover ∨ 0 < s.quoteCover then n else 0
  ⟨s.ownBase.toNat + s.baseLeg.getD 0 + carry s.baseCarry,
    s.ownQuote.toNat + s.quoteLeg.getD 0 + carry s.quoteCarry,
    s.baseEquity + s.baseCover, s.quoteEquity + s.quoteCover⟩

/-- `reconstruct_hlp_endpoint`: the debts, then the whole pool. -/
def baseDebt : ℕ := s.baseLeg.getD (s.book.baseDebt + s.baseCarry)
def quoteDebt : ℕ := s.quoteLeg.getD (s.book.quoteDebt + s.quoteCarry)
def totalBase : ℕ := s.ownBase.toNat + s.book.baseEquity + s.baseDebt
def totalQuote : ℕ := s.ownQuote.toNat + s.book.quoteEquity + s.quoteDebt

/-- `reconstructed_curve_point`. -/
def pointBase : ℤ :=
  s.totalBase -
      (if s.quoteLeg.isSome then 0
      else s.book.baseEquity + Book.net (s.book.baseEquity * s.totalQuote / s.totalBase)
        (s.quoteDebt - s.quoteCarry) s.totalBase s.totalQuote) -
    (s.baseDebt - s.baseCarry : ℕ) + s.baseShift
def pointQuote : ℤ :=
  s.totalQuote -
      (if s.baseLeg.isSome then 0
      else s.book.quoteEquity + Book.net (s.book.quoteEquity * s.totalBase / s.totalQuote)
        (s.baseDebt - s.baseCarry) s.totalQuote s.totalBase) -
    (s.quoteDebt - s.quoteCarry : ℕ) + s.quoteShift

/-- What the program checks (the first three) and sets up before a trade: carried interest has a
cover, and a frozen vault has neither equity nor carried interest. -/
structure Ready : Prop where
  base : 0 ≤ s.ownBase
  quote : 0 ≤ s.ownQuote
  pos : 0 < s.book.base ∧ 0 < s.book.quote
  covered : 0 < s.baseCover ∨ 0 < s.quoteCover ∨ (s.baseCarry = 0 ∧ s.quoteCarry = 0)
  baseLeg : s.baseLeg.isSome → s.quoteEquity = 0 ∧ s.quoteCover = 0 ∧ s.baseCarry = 0
  quoteLeg : s.quoteLeg.isSome → s.baseEquity = 0 ∧ s.baseCover = 0 ∧ s.quoteCarry = 0

variable {s}

theorem Ready.carry (h : s.Ready) :
    s.book.base = s.ownBase.toNat + s.baseLeg.getD 0 + s.baseCarry ∧
      s.book.quote = s.ownQuote.toNat + s.quoteLeg.getD 0 + s.quoteCarry := by
  unfold book
  dsimp only
  by_cases hc : 0 < s.baseCover ∨ 0 < s.quoteCover
  · rw [ite_eq_left hc, ite_eq_left hc]; exact ⟨rfl, rfl⟩
  · rw [ite_eq_right hc, ite_eq_right hc]
    rcases h.covered with h1 | h1 | h1
    · exact absurd (.inl h1) hc
    · exact absurd (.inr h1) hc
    · rw [h1.1, h1.2]; exact ⟨rfl, rfl⟩

/-- The pool this state rebuilds is the hedge of its ownership basis. -/
theorem Ready.total (h : s.Ready) :
    s.totalBase = s.book.totalBase ∧ s.totalQuote = s.book.totalQuote := by
  obtain ⟨h1, h2⟩ := h.carry
  unfold totalBase totalQuote Book.totalBase Book.totalQuote
  constructor
  · rw [h1]
    unfold baseDebt
    cases hl : s.baseLeg with
    | none => simp only [Option.getD_none]; omega
    | some leg =>
      obtain ⟨e1, e2, e3⟩ := h.baseLeg (by rw [hl]; rfl)
      have : s.book.baseDebt = 0 := by
        have e : s.book.quoteEquity = 0 := by unfold book; dsimp only; omega
        unfold Book.baseDebt; rw [e, Nat.zero_mul, Nat.zero_div]
      simp only [Option.getD_some]; omega
  · rw [h2]
    unfold quoteDebt
    cases hl : s.quoteLeg with
    | none => simp only [Option.getD_none]; omega
    | some leg =>
      obtain ⟨e1, e2, e3⟩ := h.quoteLeg (by rw [hl]; rfl)
      have : s.book.quoteDebt = 0 := by
        have e : s.book.baseEquity = 0 := by unfold book; dsimp only; omega
        unfold Book.quoteDebt; rw [e, Nat.zero_mul, Nat.zero_div]
      simp only [Option.getD_some]; omega

/-- **The pricing point moves one for one with the traded reserves.** Carried interest, covers, frozen
vaults and offsets only add constants to it. -/
theorem Ready.point_eq (h : s.Ready) :
    s.pointBase = s.base + (s.baseBook + s.baseCarry + s.baseShift) ∧
      s.pointQuote = s.quote + (s.quoteBook + s.quoteCarry + s.quoteShift) := by
  obtain ⟨h1, h2⟩ := h.carry
  obtain ⟨h3, h4⟩ := h.total
  obtain ⟨hb, hq⟩ := h.pos
  have hbase : (s.ownBase.toNat : ℤ) = s.base + s.baseBook := Int.toNat_of_nonneg h.base
  have hquote : (s.ownQuote.toNat : ℤ) = s.quote + s.quoteBook := Int.toNat_of_nonneg h.quote
  have n1 := s.book.net_eq hb hq
  have n2 := s.book.swap.net_eq hq hb
  constructor
  · -- Without the base vault's part.
    have hdebt : s.quoteLeg = none → s.quoteDebt - s.quoteCarry = s.book.quoteDebt := by
      intro hl; unfold quoteDebt; rw [hl]; simp
    have hrest : (s.totalBase : ℤ) - (if s.quoteLeg.isSome then 0 else (s.book.baseEquity : ℤ)) -
        (s.baseDebt - s.baseCarry : ℕ) = s.base + (s.baseBook + s.baseCarry) := by
      have he : (if s.quoteLeg.isSome then 0 else (s.book.baseEquity : ℤ)) = s.book.baseEquity := by
        split
        · rename_i hl
          obtain ⟨e1, e2, -⟩ := h.quoteLeg hl
          have : s.book.baseEquity = 0 := by unfold book; dsimp only; omega
          rw [this]; rfl
        · rfl
      have hle : s.baseCarry ≤ s.baseDebt := by
        unfold baseDebt
        cases hl : s.baseLeg with
        | none => simp only [Option.getD_none]; omega
        | some leg =>
          obtain ⟨-, -, e3⟩ := h.baseLeg (by rw [hl]; rfl)
          rw [e3]; exact Nat.zero_le _
      rw [he, Nat.cast_sub hle]
      unfold totalBase
      push_cast
      rw [hbase]; ring
    unfold pointBase
    cases hl : s.quoteLeg with
    | none =>
      rw [hl] at hrest
      simp only [Option.isSome_none, Bool.false_eq_true, ite_false] at hrest ⊢
      rw [hdebt hl, h3, h4]
      unfold Book.baseOpposite at n1
      rw [n1, ← h3]; linarith
    | some leg =>
      rw [hl] at hrest
      simp only [Option.isSome_some, ite_true] at hrest ⊢
      linarith
  · have hdebt : s.baseLeg = none → s.baseDebt - s.baseCarry = s.book.baseDebt := by
      intro hl; unfold baseDebt; rw [hl]; simp
    have hrest : (s.totalQuote : ℤ) - (if s.baseLeg.isSome then 0 else (s.book.quoteEquity : ℤ)) -
        (s.quoteDebt - s.quoteCarry : ℕ) = s.quote + (s.quoteBook + s.quoteCarry) := by
      have he : (if s.baseLeg.isSome then 0 else (s.book.quoteEquity : ℤ)) = s.book.quoteEquity := by
        split
        · rename_i hl
          obtain ⟨e1, e2, -⟩ := h.baseLeg hl
          have : s.book.quoteEquity = 0 := by unfold book; dsimp only; omega
          rw [this]; rfl
        · rfl
      have hle : s.quoteCarry ≤ s.quoteDebt := by
        unfold quoteDebt
        cases hl : s.quoteLeg with
        | none => simp only [Option.getD_none]; omega
        | some leg =>
          obtain ⟨-, -, e3⟩ := h.quoteLeg (by rw [hl]; rfl)
          rw [e3]; exact Nat.zero_le _
      rw [he, Nat.cast_sub hle]
      unfold totalQuote
      push_cast
      rw [hquote]; ring
    unfold pointQuote
    cases hl : s.baseLeg with
    | none =>
      rw [hl] at hrest
      simp only [Option.isSome_none, Bool.false_eq_true, ite_false] at hrest ⊢
      rw [hdebt hl, h3, h4]
      have e1 : s.book.swap.totalBase = s.book.totalQuote := rfl
      have e2 : s.book.swap.totalQuote = s.book.totalBase := rfl
      have e3 : s.book.swap.quoteDebt = s.book.baseDebt := rfl
      unfold Book.baseOpposite at n2
      rw [e1, e2, e3] at n2
      have e4 : s.book.swap.baseEquity = s.book.quoteEquity := rfl
      rw [e4] at n2
      rw [n2, ← h4]; linarith
    | some leg =>
      rw [hl] at hrest
      simp only [Option.isSome_some, ite_true] at hrest ⊢
      linarith

/-- `anchor_pricing_point`: the pricing offset is chosen so that the point is the traded reserves. The
frozen part of the shift stays. -/
def anchor (s : State) (frozenBase frozenQuote : ℤ) : State :=
  let bare : State := { s with baseShift := frozenBase, quoteShift := frozenQuote }
  { s with
    baseShift := frozenBase + (s.base - bare.pointBase)
    quoteShift := frozenQuote + (s.quote - bare.pointQuote) }

/-- A trade that takes the reserves to `(x, y)`. -/
def trade (s : State) (x y : ℕ) : State := { s with base := x, quote := y }

/-- **Once anchored, every trade is priced at exactly the reserves it leaves.** The bounded search in
`quote_integrated_exact_in` therefore looks for the point the curve's own quote already ends at. -/
theorem anchored (fb fq : ℤ) (h : s.Ready) {x y : ℕ} (h' : (s.trade x y).Ready) :
    ((s.anchor fb fq).trade x y).pointBase = x ∧ ((s.anchor fb fq).trade x y).pointQuote = y := by
  have hbare : Ready { s with baseShift := fb, quoteShift := fq } :=
    ⟨h.base, h.quote, h.pos, h.covered, h.baseLeg, h.quoteLeg⟩
  obtain ⟨e1, e2⟩ := hbare.point_eq
  have ht : ((s.anchor fb fq).trade x y).Ready :=
    ⟨h'.base, h'.quote, h'.pos, h'.covered, h'.baseLeg, h'.quoteLeg⟩
  obtain ⟨e3, e4⟩ := ht.point_eq
  constructor
  · rw [e3]
    change (x : ℤ) + (s.baseBook + s.baseCarry +
      (fb + (s.base - pointBase { s with baseShift := fb, quoteShift := fq }))) = x
    rw [e1]; ring
  · rw [e4]
    change (y : ℤ) + (s.quoteBook + s.quoteCarry +
      (fq + (s.quote - pointQuote { s with baseShift := fb, quoteShift := fq }))) = y
    rw [e2]; ring

end State

/-! ## Reading the pool back

`HlpCurveBasis::from_inventory` starts from the recorded shares and debts instead. -/

/-- The parts of the pool: what is left for ordinary LPs, and the vaults' equities, which can be
negative. -/
structure Parts where
  base : ℤ
  quote : ℤ
  baseEquity : ℤ
  quoteEquity : ℤ

/-- `B` and `Q` are the reserves, `sb` and `sq` the vaults' shares out of `S`, `dq` and `db` the quote
the base vault's debt funds and the base the quote vault's debt funds. -/
def fromInventory (B Q S sb sq dq db : ℕ) : Parts :=
  let equity (own other debt numerator denominator : ℕ) : ℤ := own + Book.net other debt numerator denominator
  let eb := equity (B * sb / S) (Q * sb / S) dq B Q
  let eq := equity (Q * sq / S) (B * sq / S) db Q B
  ⟨B - eb - db, Q - eq - dq, eb, eq⟩

/-- Nothing is lost between ordinary LPs, both vaults and both debts. -/
theorem inventory_conserved (B Q S sb sq dq db : ℕ) :
    let r := fromInventory B Q S sb sq dq db
    r.base + r.baseEquity + db = B ∧ r.quote + r.quoteEquity + dq = Q := by
  simp only [fromInventory]
  constructor <;> ring

/-- A vault without debt and shares takes no part. -/
theorem fromInventory_zero {B Q S : ℕ} : fromInventory B Q S 0 0 0 0 = ⟨B, Q, 0, 0⟩ := by
  simp [fromInventory, Book.net]

/-- With a vault's claim on the other token equal to its debt, only its own token is left to it. -/
theorem fromInventory_hedged {B Q S sb sq : ℕ} :
    fromInventory B Q S sb sq (Q * sb / S) (B * sq / S) =
      ⟨B - (B * sb / S : ℕ) - (B * sq / S : ℕ), Q - (Q * sq / S : ℕ) - (Q * sb / S : ℕ),
        (B * sb / S : ℕ), (Q * sq / S : ℕ)⟩ := by
  simp [fromInventory, Book.net]

end Hedge

end Dusk
