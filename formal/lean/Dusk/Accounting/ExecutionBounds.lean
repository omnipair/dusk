import Dusk.Accounting.ShareMove
import Dusk.Accounting.RetryRules
import Dusk.Accounting.VaultRounding
import Dusk.Accounting.TradeRounding
import Dusk.Accounting.Exit

/-! Composition across the two observed books. Both prices are inputs.
Token quantities are in atoms unless named as normalized balances. -/
namespace Dusk.ExecutionBounds
open ShareMove

/-- A preview is allowed to use the earlier book. Isolate the exact
change in the floor payout before applying the rate-rounding allowance.
The owner count may change and either book may be the fallback reserve
(use normalized reserve and full supply for that book). -/
theorem changed_preview (x y s t u n : ℕ) (hs : 0 < s) (hu : 0 < u) :
    let shown : ℕ := Ownership.rate (some (x,s)) 0 0 u * n / 10^9
    let drift := (payout y t u n : ℤ) - payout x s u n
    drift ≤ (payout y t u n : ℤ) - shown ∧
    (payout y t u n : ℤ) - shown ≤ drift + cdiv n (10^9) := by
  have h := preview_payout x s u n hs hu
  dsimp only at h ⊢
  omega

/-- Bound a payout change using just the two book coordinates and
owner counts. No assumption that the price per share stayed fixed.
Reverse the arguments to bound a decrease. -/
theorem book_change (x y s t u n : ℕ) (hs : 0 < s) (ht : 0 < t) (hu : 0 < u) :
    payout y t u n ≤ payout x s u n + cdiv ((y*s-x*t)*n) (s*t*u) := by
  unfold payout
  rw [Nat.div_div_eq_div_mul, Nat.div_div_eq_div_mul]
  have pos := Nat.mul_pos (Nat.mul_pos hs ht) hu
  let k := cdiv ((y*s-x*t)*n) (s*t*u)
  have budget : (y*s-x*t)*n ≤ k*(s*t*u) := (Ownership.ceil_bounds _ pos).1
  have cross : y*s*n ≤ x*t*n + (y*s-x*t)*n := by
    rw [← Nat.add_mul]
    exact Nat.mul_le_mul_right n (by omega)
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul (Nat.mul_pos ht hu)]
  apply Nat.lt_of_mul_lt_mul_right (show _ * s < _ * s from ?_)
  calc
    y*n*s = y*s*n := by ring
    _ ≤ x*t*n + k*(s*t*u) := cross.trans (Nat.add_le_add_left budget _)
    _ = x*n*t + k*(s*t*u) := by ring
    _ < (x*n/(s*u)*(s*u)+s*u)*t + k*(s*t*u) :=
      Nat.add_lt_add_right (Nat.mul_lt_mul_of_pos_right
        (Ownership.floor_bounds (x*n) (Nat.mul_pos hs hu)).2 ht) _
    _ = (x*n/(s*u)+k).succ * (t*u)*s := by rw [Nat.succ_eq_add_one]; ring

/-- Both directions between the truncated quote from the earlier
book and the later executable payout. Only the upper bound needs an
additional rate-truncation allowance. -/
theorem quote_after_prefix (x y s t u n : ℕ) (hs : 0 < s) (ht : 0 < t) (hu : 0 < u) :
    let shown := Ownership.rate (some (x,s)) 0 0 u * n / 10^9
    shown ≤ payout y t u n + cdiv ((x*t-y*s)*n) (t*s*u) ∧
    payout y t u n ≤ shown + cdiv n (10^9) + cdiv ((y*s-x*t)*n) (s*t*u) := by
  have r := preview_payout x s u n hs hu
  exact ⟨r.1.trans (book_change y x t s u n ht hs hu),
    (book_change x y s t u n hs ht hu).trans (Nat.add_le_add_right r.2 _)⟩

theorem fallback_rate (reserve supply unit : ℕ) (hs : 0 < supply) (hu : 0 < unit) :
    Ownership.rate none reserve supply unit =
      Ownership.rate (some (reserve*unit,supply)) 0 0 unit := by
  rw [Ownership.reserve_rate reserve unit hs]
  change _ = reserve*unit*10^9 / (supply*unit)
  rw [mul_right_comm reserve unit, Nat.mul_div_mul_right _ _ hu]

/-- Precisely when a wallet minimum can still be met after the book
changes and a token transfer withholds some of the gross payout. -/
theorem withdrawal_iff (balance supply unit shares fee requested credited : ℕ)
    (hs : 0 < supply) (hu : 0 < unit)
    (transfer : credited + fee = payout balance supply unit shares) :
    requested ≤ credited ↔ (requested + fee) * (supply * unit) ≤ balance * shares := by
  rw [← Nat.le_div_iff_mul_le (Nat.mul_pos hs hu), ← Nat.div_div_eq_div_mul]
  unfold payout at transfer
  omega

/-- A successful two-asset deposit issues exactly the greatest affordable
number under actual net credits, including two different transfer fees. -/
theorem deposit_iff (x y s u v grossX grossY feeX feeY creditedX creditedY n : ℕ)
    (hx : 0 < x) (hy : 0 < y) (hs : 0 < s) (hu : 0 < u) (hv : 0 < v)
    (tx : creditedX + feeX = grossX) (ty : creditedY + feeY = grossY) :
    n ≤ min (creditedX*u*s/x) (creditedY*v*s/y) ↔
      buy x s u n + feeX ≤ grossX ∧ buy y s v n + feeY ≤ grossY := by
  rw [mint_iff x y s u v creditedX creditedY n hx hy hs hu hv]
  omega

/-- Internal supply includes the permanent seed and two non-wallet balances. -/
theorem senior_supply (live junior lost minted burned : ℕ) (hb : burned ≤ live + minted) :
    (live + 1000 + junior + lost) + minted - burned =
      (live + minted - burned) + 1000 + junior + lost := by omega

/-- The stored mark has priority. With no stored mark and no funding due,
the result is independent of the fallback. -/
def chosenBook (x y f g : ℕ) (stored : Option ℕ) (fallback : ℕ) :=
  Ownership.adjust x y f g (stored.getD fallback) (10^18)

theorem book_at_mark {x y f g fallback u v : ℕ} {stored : Option ℕ}
    (hp : 0 < stored.getD fallback) (ok : chosenBook x y f g stored fallback = some (u,v)) :
    let p := stored.getD fallback
    u*p + v*10^18 ≤ x*p + y*10^18 ∧
      x*p + y*10^18 < u*p + v*10^18 + p + 10^18 :=
  Ownership.adjust_value hp (by decide : 0 < (10:ℕ)^18) ok

theorem no_funding (x y p q : ℕ) :
    chosenBook x y 0 0 none p = chosenBook x y 0 0 none q := by
  simp [chosenBook, Ownership.adjust, cdiv]

/-- Target-side symmetric EMA on guided markets, translated inventory on native
markets. Guarded positive denominator and successful carry are required. -/
def basis (guided : Bool) (ema x y starX starY spotX spotY : ℕ) : ℕ × ℕ :=
  if guided then (10^18, ema) else (starX+x-spotX, starY+y-spotY)

theorem daily_measure (guided : Bool) (ema x y starX starY spotX spotY a u v : ℕ)
    (hu : 0 < v) (hx : spotX < starX+x) :
    let b := basis guided ema x y starX starY spotX spotY
    let f := Ownership.funding a u v b.1 b.2
    f * (b.1*v) ≤ a*u*b.2 ∧ a*u*b.2 < (f+1)*(b.1*v) := by
  intro b
  have ht : 0 < b.1 := by cases guided <;> simp [b, basis]; omega
  exact Ownership.funding_bounds a u b.2 ht hu

/-- The ordinary cash debit is uniquely determined by both fractional
checks. A recovery bonus is outside the ordinary carry. -/
theorem cash_carry (start finish out unit gross bonus : ℕ) (hu : 0 < unit)
    (hb : bonus ≤ gross) (hp : finish ≤ start) (he : start - finish = out)
    (hl : (gross-bonus)*unit ≤ out) (hr : out - (gross-bonus)*unit < unit) :
    gross = out / unit + bonus ∧
    start / unit + bonus = finish / unit + gross +
      (if start % unit < out - (gross-bonus)*unit then 1 else 0) := by
  have floor : out/unit = gross-bonus := by
    apply le_antisymm
    · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hu, Nat.succ_mul]
      omega
    · exact (Nat.le_div_iff_mul_le hu).mpr hl
  have rem : out - (gross-bonus)*unit = out % unit := by
    rw [← floor, Nat.mod_eq_sub_div_mul, Nat.mul_comm]
  have h := VaultRounding.carry_exact (start := start) (finish := finish) (out := out)
    hu (by omega)
  unfold VaultRounding.carry at h
  rw [rem]
  omega

/-- Both ordinary coordinates have to be positive before the frozen
offsets are applied. This characterizes the second test with either
or both vaults frozen, without treating the added equity as new cash. -/
theorem frozen_inventory (x y s b q quoteLeg baseLeg mask xp xn yp yn : ℕ)
    (hs : 0 < s) :
    let e := LossInputs.equity (x*b/s) (y*b/s) quoteLeg x y
    let f := LossInputs.equity (y*q/s) (x*q/s) baseLeg y x
    LossInputs.inventory x y s b q quoteLeg baseLeg mask xp xn yp yn = true ↔
      e + baseLeg < x ∧ f + quoteLeg < y ∧
      (mask = 0 ∨
        (e + baseLeg + xn < (x:ℤ) + xp + (if mask % 2 = 1 then e else 0) ∧
         f + quoteLeg + yn < (y:ℤ) + yp + (if mask / 2 = 1 then f else 0))) := by
  simp only [LossInputs.inventory, hs.ne', ite_false, LossInputs.positive,
    Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq, beq_iff_eq]
  omega

/-- The same frozen/reference rule applies to both reserve coordinates.
The reference point may come from either curve. -/
def flashPair (frozen wiped initialized : Bool) (x y sx sy px py h s : ℕ) : Option (ℕ × ℕ) := do
  let shift := frozen && !wiped && initialized
  let a ← VaultRounding.flashClaim shift x sx px h s
  let b ← VaultRounding.flashClaim shift y sy py h s
  return (a,b)

theorem flash_pair_bounds {frozen wiped initialized : Bool} {x y sx sy px py h s a b : ℕ}
    (ok : flashPair frozen wiped initialized x y sx sy px py h s = some (a,b)) :
    let shift := frozen && !wiped && initialized
    let X := if shift then x+sx-px else x
    let Y := if shift then y+sy-py else y
    (a*s ≤ X*h ∧ X*h < (a+1)*s) ∧ (b*s ≤ Y*h ∧ Y*h < (b+1)*s) := by
  simp only [flashPair, Option.bind_eq_bind, Option.bind_eq_some_iff, Option.pure_def,
    Option.some.injEq, Prod.mk.injEq] at ok
  obtain ⟨u, hu, v, hv, rfl, rfl⟩ := ok
  exact ⟨VaultRounding.flashClaim_bounds hu, VaultRounding.flashClaim_bounds hv⟩

end Dusk.ExecutionBounds
