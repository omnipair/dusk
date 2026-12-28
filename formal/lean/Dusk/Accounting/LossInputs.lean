import Dusk.Accounting.SettlementDomain

/-! Signed model of the ordinary reserve and marked book at the loss boundary.
The recorder supplies the quantities at the first live loss checkpoint and at
the integrated rebuild, before either guard. An absent stage has all zeros. -/
namespace Dusk.LossInputs

def equity (own claim debt n d : ℕ) : ℤ :=
  (own : ℤ) + Int.tdiv (((claim : ℤ) - debt) * n) d

def positive (x y : ℤ) : Bool := decide (0 < x ∧ 0 < y)

def inventory (x y s b q byLeg qx mask xp xn yp yn : ℕ) : Bool :=
  if s = 0 then [x,y,b,q,byLeg,qx,mask,xp,xn,yp,yn].all (· == 0) else
  let e := equity (x*b/s) (y*b/s) byLeg x y
  let f := equity (y*q/s) (x*q/s) qx y x
  let u := (x : ℤ) - e - qx
  let v := (y : ℤ) - f - byLeg
  positive u v && (mask == 0 || positive
    (u + xp - xn + (if mask % 2 = 1 then e else 0))
    (v + yp - yn + (if mask / 2 = 1 then f else 0)))

def book (x y s b q dy dx mark mask byLeg qx : ℕ) : Bool :=
  if s = 0 then [x,y,b,q,dy,dx,mark,mask,byLeg,qx].all (· == 0) else
  let frozenB := mask % 2 == 1
  let frozenQ := mask / 2 == 1
  let e := if frozenB then 0 else equity (x*b/s) (y*b/s) dy (10^18) mark
  let f := if frozenQ then 0 else equity (y*q/s) (x*q/s) dx mark (10^18)
  -- Active equity is checked before the book. Frozen debt is the live leg.
  decide (0 < mark ∧ 0 ≤ e ∧ 0 ≤ f ∧
    e + (if frozenQ then qx else dx : ℕ) ≤ (x : ℤ) ∧
    f + (if frozenB then byLeg else dy : ℕ) ≤ (y : ℤ))

theorem ordinary_iff (x y e f dx dy : ℤ) :
    positive (x - e - dx) (y - f - dy) = true ↔ e + dx < x ∧ f + dy < y := by
  simp [positive]
  omega

theorem book_iff (x y e f dx dy : ℤ) :
    (0 ≤ x - e - dx ∧ 0 ≤ y - f - dy) ↔ e + dx ≤ x ∧ f + dy ≤ y := by omega

theorem exhausted_inventory (x y e f dx dy : ℤ) (h : x ≤ e + dx ∨ y ≤ f + dy) :
    positive (x - e - dx) (y - f - dy) = false := by
  simp [positive]
  omega

end Dusk.LossInputs
