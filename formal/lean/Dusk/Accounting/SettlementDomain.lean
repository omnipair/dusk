import Dusk.Accounting.Terminal
import Dusk.Curve.Refill

/-! Settlement guard boundaries. Natural numbers denote token atoms for cash,
normalized units for curve coordinates. Arithmetic is exact. The separate
machine-range checks and the origin of each input remain program obligations. -/

namespace Dusk.SettlementDomain

open Terminal

/-- TF1. The applied portion of held interest cannot make surplus.
In particular the buyer's payment cancels from the early cash comparison. -/
theorem surplus_guard (principal debt claim payment cash held : ℕ)
    (h : held ≤ debt - (claim + payment)) :
    let loss := Loss.of principal debt (claim + payment + held)
    loss.surplus ≤ cash + payment ↔ claim ≤ debt + cash := by
  simp only [Loss.of]
  omega

theorem planned_guard (principal debt claim payment cash u b price own other : ℕ)
    (hb : 0 < b) :
    let used := plan u b price own other (debt - (claim + payment))
    let loss := Loss.of principal debt (claim + payment + used.value)
    loss.surplus ≤ cash + payment ↔ claim ≤ debt + cash := by
  apply surplus_guard
  exact (plan_le hb).1

/-- A live curve requires insolvency at the collateral EMA. The borrowed
claim alone cannot exceed the debt then, so the extra cash guard is redundant. -/
theorem live_terminal (principal debt claim targetValue payment cash held : ℕ)
    (eligible : claim + targetValue ≤ debt)
    (h : held ≤ debt - (claim + payment)) :
    (Loss.of principal debt (claim + payment + held)).surplus ≤ cash + payment := by
  apply (surplus_guard _ _ _ _ _ _ h).mpr
  omega

/-- With positive collateral already released, the early check cannot fail
when either side still has zero LP principal. This is a point-in-time premise,
not an assertion about all markets with a recorded deficit. -/
theorem one_zero_side (target borrowed shares supply principal debt payment cash held : ℕ)
    (wiped : target = 0 ∨ borrowed = 0)
    (begun : 0 < target * shares / supply)
    (h : held ≤ debt - (borrowed * shares / supply + payment)) :
    (Loss.of principal debt (borrowed * shares / supply + payment + held)).surplus ≤ cash + payment := by
  apply (surplus_guard _ _ _ _ _ _ h).mpr
  rcases wiped with t | b
  · simp [t] at begun
  · simp [b]

/-- The reserve is backing minus claims, floored at zero. Recording the
uncovered portion in absorb_funded_credit_loss leaves no principal on that
side. Adding the same amount to claims and deficit instead leaves the old
principal unchanged, as in the terminal fixture generator. -/
theorem recorded_and_synthetic (backing claims bump : ℕ) :
    (0 < claims - backing → backing + (claims - backing) - claims = 0) ∧
    (backing + bump) - (claims + bump) = backing - claims := by
  omega

/-- Starting from a fresh deficit on either side and using precisely those
balances for the released shares, a positive collateral release rules out
a surplus cash refusal. This says nothing about later balance changes. -/
theorem newly_recorded_terminal (x y cx cy shares supply principal debt payment cash held : ℕ)
    (fresh : 0 < cx - x ∨ 0 < cy - y)
    (begun : 0 < (x + (cx - x) - cx) * shares / supply)
    (h : held ≤ debt - ((y + (cy - y) - cy) * shares / supply + payment)) :
    (Loss.of principal debt
      ((y + (cy - y) - cy) * shares / supply + payment + held)).surplus ≤ cash + payment := by
  refine one_zero_side _ _ _ _ _ _ _ _ _ ?_ begun h
  omega

/-- Holder credit stays on the ledger. Forfeiture, after any protocol
interest payment, is the only surplus cash debit. -/
theorem cash_and_credit (surplus live supply cash payment paid : ℕ)
    (hl : live ≤ supply) (hp : paid ≤ cash + payment) :
    let c := Terminal.credit surplus live supply (cash + payment - paid)
    paid + c.2 ≤ cash + payment ∧
      c.1 + c.2 + (surplus - c.1 - c.2) = surplus ∧
      (live = supply → 0 < supply → c.1 = surplus ∧ c.2 = 0) := by
  intro c
  obtain ⟨_,sum,limit,full⟩ := credit_split (amount := surplus) (cash := cash + payment - paid) hl
  change c.1 + c.2 ≤ surplus at sum
  change c.2 ≤ cash + payment - paid at limit
  exact ⟨by omega, by omega, fun e s => by simp [c, full e s]⟩

/-- A nonpositive ordinary coordinate cannot back a positive price point.
The same obstruction applies to a frozen-adjusted coordinate. -/
theorem no_live_point {inventory : ℤ} (bad : inventory ≤ 0) :
    ¬ ∃ coordinate : ℕ, 0 < coordinate ∧ (coordinate : ℤ) ≤ inventory := by
  rintro ⟨coordinate, pos, fit⟩
  omega

/-- Changing the priced coordinate alone cannot correct a negative book.
The unpriced offset changes with it and cancels exactly. -/
theorem book_infeasible (reserve equity debt : ℕ)
    (short : reserve < equity + debt) (priced : ℕ) :
    (priced : ℤ) + ((reserve : ℤ) - priced - equity - debt) < 0 := by
  omega

/-- A remainder belongs to its own snapshot. The old pricing coordinate can
still be backed in the new inventory even when applying the old offset fails. -/
theorem stale_offset (old next priced : ℕ)
    (live : 0 < priced) (fits : priced ≤ next) (stale : next + priced < old) :
    (next : ℤ) + ((priced : ℤ) - old) < 0 ∧
    (priced : ℤ) - next ≤ 0 ∧
    (next : ℤ) + ((priced : ℤ) - next) = priced ∧ 0 < priced := by
  omega

/-- The pre-loss mark and the mark after restoring a fully backed point
agree for any fixed curve function, even when an intermediate read with the
old remainder fails. The center, shape and observation must stay fixed. -/
theorem snapshot_mark (mark : ℕ → ℕ → ℕ) (x y oldY X Y : ℕ)
    (live : 0 < y) (fitX : x ≤ X) (fitY : y ≤ Y) (stale : Y + y < oldY) :
    (Y : ℤ) + ((y : ℤ) - oldY) < 0 ∧
    (Refill.within x y X Y).map (fun p => mark p.1 p.2) = some (mark x y) ∧
    Refill.rests x y X Y = some (X - x, Y - y) := by
  refine ⟨(stale_offset oldY Y y live fitY stale).1, ?_⟩
  simp [Refill.within, Refill.rests, fitX, fitY]

/-- Freezing a hedge subtracts its signed contributions from the stored
offsets and adds them back exactly once in adjusted inventory. This does
not assert that a freeze is always eligible or that every rebuild succeeds. -/
theorem freeze_preserves (base quote baseOffset quoteOffset own opposite : ℤ) :
    (base + ((baseOffset - own) + own), quote + ((quoteOffset - opposite) + opposite)) =
    (base + baseOffset, quote + quoteOffset) := by
  simp

/-- The recorded inventory pair in the failing emergency settlement.
The old point remains fully backed. Applying its old quote remainder to
the new inventory would instead produce a negative coordinate. -/
theorem recorded_shift :
    (50269949790685907634086 : ℤ) - 52639517011422364204678 < 0 ∧
    Refill.within 3360000000000 1253711525765737990901
      14700000000000 50269949790685907634086 =
      some (3360000000000, 1253711525765737990901) := by
  decide

end Dusk.SettlementDomain
