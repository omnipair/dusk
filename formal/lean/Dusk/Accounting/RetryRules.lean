import Dusk.Accounting.SettlementDomain
import Dusk.Accounting.LossInputs
import Dusk.Accounting.Debt

/-! Approved retry rules at fixed inputs. These conditions characterize one
guard each. A passing guard alone does not imply the transaction completes. -/

namespace Dusk.Retry

theorem cash_retry (principal debt claim payment cash held extra : ℕ)
    (h : held ≤ debt - (claim + payment)) :
    (Terminal.Loss.of principal debt (claim + payment + held)).surplus ≤ cash + extra + payment ↔
      claim - debt - cash ≤ extra := by
  have step := SettlementDomain.surplus_guard principal debt claim payment (cash + extra) held h
  dsimp only at step
  rw [step]
  omega

/-- Each live coordinate must retain at least one normalized unit.
    An exactly balanced book is insufficient for this check. -/
theorem inventory_retry (x y e f dx dy bx by' : ℤ) :
    LossInputs.positive (x + bx - e - dx) (y + by' - f - dy) = true ↔
      e + dx + 1 - x ≤ bx ∧ f + dy + 1 - y ≤ by' := by
  rw [LossInputs.ordinary_iff]
  omega

theorem inventory_implies_book (x y e f dx dy : ℤ)
    (ok : LossInputs.positive (x - e - dx) (y - f - dy) = true) :
    0 ≤ x - e - dx ∧ 0 ≤ y - f - dy := by
  rw [LossInputs.ordinary_iff] at ok
  omega

/-- Empty receipts short-circuit. With receipts but zero held shares,
    both reserve claims vanish. The fallback values indexed debt DOWN.
    Assumes valid units, rates, precision, and successful machine conversions. -/
def emptyNav (receipts x y total debtShares index unit n d precision : ℕ) : Option ℕ :=
  if receipts = 0 then some (0 * precision)
  else
    let collateral := x * 0 / total + (y * 0 / total) * n / d
    let debt := Debt.ofShares (10^9) debtShares index * unit * n / d
    if debt ≤ collateral then some ((collateral - debt) * precision) else none

theorem empty_exact (receipts x y total shares index unit n d precision : ℕ)
    (hd : 0 < d) :
    emptyNav receipts x y total shares index unit n d precision =
      if receipts = 0 ∨ shares * index / 10^9 * unit * n < d then some 0 else none := by
  by_cases h : receipts = 0
  · simp [emptyNav, h]
  · simp [emptyNav, h, Debt.ofShares, Nat.div_eq_zero_iff, hd.ne']

theorem empty_cannot_credit (receipts x y total shares index unit n d precision v : ℕ)
    (hd : 0 < d) (ok : emptyNav receipts x y total shares index unit n d precision = some v) :
    v = 0 := by
  rw [empty_exact _ _ _ _ _ _ _ _ _ _ hd] at ok
  split at ok <;> simp_all

end Dusk.Retry
