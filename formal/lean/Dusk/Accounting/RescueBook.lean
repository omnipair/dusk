import Dusk.Accounting.Funding

/-! Partial rescue, at the second (settlement) observation boundary.
The quote is binding across intervening trades. All book deltas are signed.
A frozen opposite vault contributes its funded leg to ownership, not its indexed debt. -/

namespace Dusk.RescueBook

structure End where
  baseEquity : ℕ
  quoteEquity : ℕ
  baseBook : ℤ
  quoteBook : ℤ

/-- Remove collateral from the target, replace that vault's equity by the contracted
amount, credit the other reserve. The pre-state books exclude frozen funding. -/
def settle (b q : ℤ) (eb eq resumed removed paid : ℕ) (base : Bool) : End :=
  if base then ⟨resumed, eq, b + eb - resumed - removed, q + paid⟩
  else ⟨eb, resumed, b + paid, q + eq - resumed - removed⟩

theorem accounts (b q : ℤ) (eb eq resumed removed paid : ℕ) (base : Bool) :
    let t := settle b q eb eq resumed removed paid base
    t.baseBook + t.baseEquity + (if base then removed else 0 : ℕ) =
      b + eb + (if base then 0 else paid : ℕ) ∧
    t.quoteBook + t.quoteEquity + (if base then 0 else removed : ℕ) =
      q + eq + (if base then paid else 0 : ℕ) := by
  cases base <;> simp only [settle, Bool.false_eq_true, ↓reduceIte] <;> omega

/-- The conservation law, together with the agreed equity, fixes both books uniquely.
In particular an ownership offset cannot silently become vault equity. -/
theorem unique (b q : ℤ) (eb eq resumed removed paid : ℕ) (base : Bool) (x y : ℤ)
    (h : x + (if base then resumed else eb : ℕ) + (if base then removed else 0 : ℕ) =
      b + eb + (if base then 0 else paid : ℕ))
    (k : y + (if base then eq else resumed : ℕ) + (if base then 0 else removed : ℕ) =
      q + eq + (if base then paid else 0 : ℕ)) :
    let t := settle b q eb eq resumed removed paid base
    x = t.baseBook ∧ y = t.quoteBook := by
  cases base <;> simp only [settle, Bool.false_eq_true, ↓reduceIte] at * <;> omega

end Dusk.RescueBook
