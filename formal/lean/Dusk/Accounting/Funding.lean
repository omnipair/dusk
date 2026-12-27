import Dusk.Accounting.Margin
import Dusk.Accounting.Settlement
import Dusk.Arithmetic.Price

/-!
# How a trade starts when the vaults owe interest

`integrated_hlp_curve_state_with_mark_nad` (`transitions/amm/mod.rs`) and `with_funding_carry_cover`
(`liquidity/hlp/integrated.rs`). A vault's debt grows with interest while the pool's reserves don't. At the
next trade the program takes the whole debt off the vault's equity at the price the curve quotes (`mark`),
and what is then left of the pool belongs to ordinary LPs: they part with the interest in the borrowed token
and get the vault's own token for it.

* `Recorded.start_worth`: at that price ordinary LPs start the trade with their pro-rata part of the pool, to
  within one curve unit of each token, however much the vaults owe.
* `carried_worth`: a trade that can't afford to pay the interest leaves it in the debt and sets some of the
  vault's own token aside for it. That costs ordinary LPs less than one curve unit of each token.
* `Recorded.start_kept`: both together, against the ordinary shares' part of the reserves.

The settlement at the end of the trade is `Settlement.lean`, and `Hedge.State.anchored` says what happens in
between. A curve unit is `10^-12` tokens or finer.
-/

namespace Dusk

namespace Hedge

open Price (priceScale)

/-- What the pool has on record when a trade starts, in curve units. The base vault owns `baseShares` of
`supply` and owes `quoteDebt`, the quote vault owns `quoteShares` and owes `baseDebt`, interest included. A
frozen vault counts as an ordinary holder, so it has neither shares nor a debt here. -/
structure Recorded where
  base : ℕ
  quote : ℕ
  supply : ℕ
  baseShares : ℕ
  quoteShares : ℕ
  baseDebt : ℕ
  quoteDebt : ℕ

namespace Recorded

variable (r : Recorded) (mark : ℕ)

/-- A vault's equity: its part of its own token, and what its part of the other one is worth beyond the debt. -/
def baseEquity : ℤ := (r.base * r.baseShares / r.supply : ℕ) +
  Book.net (r.quote * r.baseShares / r.supply) r.quoteDebt priceScale mark
def quoteEquity : ℤ := (r.quote * r.quoteShares / r.supply : ℕ) +
  Book.net (r.base * r.quoteShares / r.supply) r.baseDebt mark priceScale

/-- `book_ordinary`: the pool without the equities and the debts. -/
def ownBase : ℤ := r.base - r.baseEquity mark - r.baseDebt
def ownQuote : ℤ := r.quote - r.quoteEquity mark - r.quoteDebt

/-- What the vaults' shares leave of the pool. -/
def restBase : ℕ := r.base - r.base * r.baseShares / r.supply - r.base * r.quoteShares / r.supply
def restQuote : ℕ := r.quote - r.quote * r.baseShares / r.supply - r.quote * r.quoteShares / r.supply

variable {r mark}

theorem parts_le {x h k s : ℕ} (hs : h + k ≤ s) : x * h / s + x * k / s ≤ x := by
  rcases Nat.eq_zero_or_pos s with h0 | h0
  · subst h0; rw [Nat.div_zero, Nat.div_zero]; exact Nat.zero_le _
  · refine Nat.le_of_mul_le_mul_right (c := s) ?_ h0
    have h1 := Nat.div_mul_le_self (x * h) s
    have h2 := Nat.div_mul_le_self (x * k) s
    have h3 := Nat.mul_le_mul_left x hs
    calc (x * h / s + x * k / s) * s = x * h / s * s + x * k / s * s := Nat.add_mul _ _ _
      _ ≤ x * h + x * k := Nat.add_le_add h1 h2
      _ = x * (h + k) := (Nat.mul_add _ _ _).symm
      _ ≤ x * s := h3

/-- The shares outside the vaults get at least their part. -/
theorem rest_ge {x h k s : ℕ} (h0 : 0 < s) (hs : h + k ≤ s) :
    ((s - h - k : ℕ) : ℚ) * x / s ≤ (x - x * h / s - x * k / s : ℕ) := by
  have hs' : (0 : ℚ) < s := by exact_mod_cast h0
  have h1 := Nat.div_mul_le_self (x * h) s
  have h2 := Nat.div_mul_le_self (x * k) s
  have h3 := parts_le (x := x) hs
  have e : x - x * h / s - x * k / s + (x * h / s + x * k / s) = x := by omega
  rw [div_le_iff₀ hs']
  have h4 : (s - h - k) * x ≤ (x - x * h / s - x * k / s) * s := by
    obtain ⟨n, rfl⟩ := Nat.exists_eq_add_of_le hs
    have e2 : h + k + n - h - k = n := by omega
    rw [e2]
    generalize x * h / (h + k + n) = a at *
    generalize x * k / (h + k + n) = b at *
    generalize x - a - b = z at *
    subst e
    nlinarith
  exact_mod_cast h4

theorem cast_rest {x a b : ℕ} (h : a + b ≤ x) : ((x - a - b : ℕ) : ℚ) = x - a - b := by
  rw [Nat.cast_sub (by omega), Nat.cast_sub (by omega)]

/-- **A trade starts at the curve's price**: what ordinary LPs hold is worth their pro-rata part of the pool
at `mark`, to within one curve unit of each token, whatever the vaults owe. -/
theorem start_worth (hs : r.baseShares + r.quoteShares ≤ r.supply) (hm : 0 < mark) :
    let P : ℚ := mark / priceScale
    |P * r.ownBase mark + r.ownQuote mark - (P * r.restBase + r.restQuote)| < P + 1 := by
  intro P
  have hS : (0 : ℚ) < priceScale := by norm_num [priceScale]
  have hm' : (0 : ℚ) < mark := by exact_mod_cast hm
  have hP : 0 < P := div_pos hm' hS
  obtain ⟨a1, a2⟩ := net_near (c := r.quote * r.baseShares / r.supply) (d := r.quoteDebt) (u := priceScale) hm
  obtain ⟨b1, b2⟩ := net_near (c := r.base * r.quoteShares / r.supply) (d := r.baseDebt) (u := mark)
    (v := priceScale) (by norm_num [priceScale])
  have h1 := parts_le (x := r.base) hs
  have h2 := parts_le (x := r.quote) hs
  have e1 : (r.restBase : ℚ) = r.base - (r.base * r.baseShares / r.supply : ℕ) -
      (r.base * r.quoteShares / r.supply : ℕ) := by
    exact cast_rest h1
  have e2 : (r.restQuote : ℚ) = r.quote - (r.quote * r.baseShares / r.supply : ℕ) -
      (r.quote * r.quoteShares / r.supply : ℕ) := by
    exact cast_rest h2
  have e3 : (r.ownBase mark : ℚ) = r.base - ((r.base * r.baseShares / r.supply : ℕ) +
      (Book.net (r.quote * r.baseShares / r.supply) r.quoteDebt priceScale mark : ℤ)) - r.baseDebt := by
    unfold ownBase baseEquity
    rw [Int.cast_sub, Int.cast_sub, Int.cast_add]
    rfl
  have e4 : (r.ownQuote mark : ℚ) = r.quote - ((r.quote * r.quoteShares / r.supply : ℕ) +
      (Book.net (r.base * r.quoteShares / r.supply) r.baseDebt mark priceScale : ℤ)) - r.quoteDebt := by
    unfold ownQuote quoteEquity
    rw [Int.cast_sub, Int.cast_sub, Int.cast_add]
    rfl
  rw [e1, e2, e3, e4]
  generalize ((Book.net (r.quote * r.baseShares / r.supply) r.quoteDebt priceScale mark : ℤ) : ℚ) = m1 at *
  generalize ((Book.net (r.base * r.quoteShares / r.supply) r.baseDebt mark priceScale : ℤ) : ℚ) = m2 at *
  generalize ((r.base * r.baseShares / r.supply : ℕ) : ℚ) = c1 at *
  generalize ((r.base * r.quoteShares / r.supply : ℕ) : ℚ) = c2 at *
  generalize ((r.quote * r.baseShares / r.supply : ℕ) : ℚ) = c3 at *
  generalize ((r.quote * r.quoteShares / r.supply : ℕ) : ℚ) = c4 at *
  change (c2 - r.baseDebt) * P - 1 < m2 at b1
  change m2 < (c2 - r.baseDebt) * P + 1 at b2
  have e5 (x : ℚ) : P * (x * (priceScale / mark)) = x := by simp only [P]; field_simp
  have a3 := mul_lt_mul_of_pos_left a1 hP
  have a4 := mul_lt_mul_of_pos_left a2 hP
  rw [mul_sub, e5] at a3
  rw [mul_add, e5] at a4
  rw [abs_lt]
  constructor <;> linarith

end Recorded

/-- `with_funding_carry_cover`: what is set aside for carried interest, in the vault's own token. `quoteCarry`
is what the base vault still owes, `baseCarry` what the quote vault does. -/
def baseCover (quoteCarry mark : ℕ) : ℕ := cdiv (quoteCarry * priceScale) mark
def quoteCover (baseCarry mark : ℕ) : ℕ := cdiv (baseCarry * mark) priceScale

/-- **Carrying interest is an exchange at the curve's price.** Ordinary LPs give up the covers and count the
interest among their reserves (`ownership_basis`), at a loss of less than one curve unit of each token. -/
theorem carried_worth {baseCarry quoteCarry mark : ℕ} (hm : 0 < mark) :
    let P : ℚ := mark / priceScale
    let gain : ℚ := P * ((baseCarry : ℚ) - baseCover quoteCarry mark) + (quoteCarry - quoteCover baseCarry mark)
    gain ≤ 0 ∧ -(P + 1) < gain := by
  intro P gain
  have hS : (0 : ℚ) < priceScale := by norm_num [priceScale]
  have hm' : (0 : ℚ) < mark := by exact_mod_cast hm
  have hP : 0 < P := div_pos hm' hS
  have near : ∀ {x d : ℕ}, 0 < d → (x : ℚ) / d ≤ (cdiv x d : ℕ) ∧ ((cdiv x d : ℕ) : ℚ) < x / d + 1 := by
    intro x d hd
    have hd' : (0 : ℚ) < d := by exact_mod_cast hd
    constructor
    · rw [div_le_iff₀ hd']; exact_mod_cast (cdiv_le_iff hd).1 le_rfl
    · have h1 : cdiv x d * d < x + d := by
        unfold cdiv
        have h2 := Nat.div_add_mod x d
        have h3 := Nat.mod_lt x hd
        split
        · rename_i h4; rw [h4] at h2; nlinarith
        · rename_i h4
          have : 0 < x % d := Nat.pos_of_ne_zero h4
          nlinarith
      rw [← sub_lt_iff_lt_add, lt_div_iff₀ hd', sub_mul, one_mul, sub_lt_iff_lt_add]
      exact_mod_cast h1
  obtain ⟨a1, a2⟩ := near (x := quoteCarry * priceScale) hm
  obtain ⟨b1, b2⟩ := near (x := baseCarry * mark) (d := priceScale) (by norm_num [priceScale])
  change _ ≤ ((baseCover quoteCarry mark : ℕ) : ℚ) at a1
  change ((baseCover quoteCarry mark : ℕ) : ℚ) < _ at a2
  change _ ≤ ((quoteCover baseCarry mark : ℕ) : ℚ) at b1
  change ((quoteCover baseCarry mark : ℕ) : ℚ) < _ at b2
  have e1 : ((baseCarry * mark : ℕ) : ℚ) / priceScale = P * baseCarry := by
    rw [Nat.cast_mul]; simp only [P]; ring
  have e2 : P * (((quoteCarry * priceScale : ℕ) : ℚ) / mark) = quoteCarry := by
    rw [Nat.cast_mul]; simp only [P]; field_simp
  rw [e1] at b1 b2
  have a3 := mul_le_mul_of_nonneg_left a1 hP.le
  have a4 := mul_lt_mul_of_pos_left a2 hP
  rw [e2] at a3
  rw [mul_add, e2] at a4
  have e3 : gain = P * baseCarry - quoteCover baseCarry mark + (quoteCarry - P * baseCover quoteCarry mark) := by
    simp only [gain]; ring
  rw [e3]
  constructor <;> linarith

/-- **Ordinary LPs start every trade with what their shares are worth** at the curve's price, less than two
curve units of each token short, whether the vaults' interest is paid or carried. -/
theorem Recorded.start_kept {r : Recorded} {mark baseCarry quoteCarry : ℕ} (h0 : 0 < r.supply)
    (hs : r.baseShares + r.quoteShares ≤ r.supply) (hm : 0 < mark) :
    let P : ℚ := mark / priceScale
    let n : ℚ := (r.supply - r.baseShares - r.quoteShares : ℕ)
    P * (n * r.base / r.supply) + n * r.quote / r.supply - 2 * (P + 1) <
      P * (r.ownBase mark - baseCover quoteCarry mark + baseCarry) +
        (r.ownQuote mark - quoteCover baseCarry mark + quoteCarry) := by
  intro P n
  have hP : 0 < P := div_pos (by exact_mod_cast hm) (by norm_num [priceScale])
  have h1 := (abs_lt.1 (Recorded.start_worth hs hm)).1
  have h2 := (carried_worth (baseCarry := baseCarry) (quoteCarry := quoteCarry) hm).2
  have h3 : n * r.base / r.supply ≤ r.restBase := Recorded.rest_ge h0 hs
  have h4 : n * r.quote / r.supply ≤ r.restQuote := Recorded.rest_ge h0 hs
  have h5 := mul_le_mul_of_nonneg_left h3 hP.le
  change -(P + 1) < P * (r.ownBase mark : ℚ) + r.ownQuote mark - (P * r.restBase + r.restQuote) at h1
  change -(P + 1) < P * ((baseCarry : ℚ) - baseCover quoteCarry mark) + (quoteCarry - quoteCover baseCarry mark) at h2
  have e : P * ((r.ownBase mark : ℚ) - baseCover quoteCarry mark + baseCarry) +
      (r.ownQuote mark - quoteCover baseCarry mark + quoteCarry) = P * (r.ownBase mark : ℚ) + r.ownQuote mark +
      (P * ((baseCarry : ℚ) - baseCover quoteCarry mark) + (quoteCarry - quoteCover baseCarry mark)) := by ring
  rw [e]
  linarith

end Hedge

end Dusk
