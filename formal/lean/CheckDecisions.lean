import Dusk.Oracle.Search
import Dusk.Accounting.LossInputs

/-! Focused rejection audit. Input rows come from the previous difference
registry plus eight successful searches that used all twelve iterations.
An inability to evaluate the model is a failure of this check. -/
open Dusk

def checkRow (line : String) : Option String := do
  let (tag, fields) ← (line.splitOn " ").head?.map fun t => (t, (line.splitOn " ").drop 1)
  let nums ← fields.mapM String.toNat?
  match tag, nums with
  | "search", accepted :: x :: y :: input :: base :: required :: quantum :: rest =>
    let tried := rest.take 12
    let tail :: layers :: reference :: center :: lambda :: cap :: highs := rest.drop 12 | none
    let s ← Oracle.Stored.configure tail layers highs reference center lambda cap
    let d ← Oracle.Search.solve s center (x, y) input quantum (base == 1) required
    guard (d.tried = tried ∧ d.tried.length = 12 ∧ d.accepted.isSome = (accepted == 1))
    -- Changing the quantum must change the trace, decision or domain.
    let other := Oracle.Search.solve s center (x, y) input (max (x+1) (y+1)) (base == 1) required
    guard other.isNone
    return if accepted == 1 then "last-round success" else "iteration exhaustion"
  | "guided", [amp,core,fade,c,x,y,reference,lambda,cap] =>
    let s ← Oracle.Stored.configureFor ⟨amp,core,fade⟩ reference c lambda cap
    let coord ← s.coordinate c (x,y)
    let price ← s.priceAt c coord.1
    guard (price.lo ≤ 0)
    return "uncertified positive mark"
  | "flash", [debt,claim,cash] =>
    guard (claim > debt + cash)
    return "surplus exceeds cash"
  | "inventory", [x,y,s,b,q,byLeg,qx,m,xp,xn,yp,yn] =>
    guard (0 < s ∧ !LossInputs.inventory x y s b q byLeg qx m xp xn yp yn)
    return if LossInputs.inventory x y s b q byLeg qx 0 0 0 0 0 then "frozen inventory" else "ordinary inventory"
  | "book", [x,y,s,b,q,dy,dx,mark,m,byLeg,qx] =>
    guard (0 < s ∧ 0 < mark ∧ m = 0 ∧ !LossInputs.book x y s b q dy dx mark m byLeg qx)
    guard (0 ≤ LossInputs.equity (x*b/s) (y*b/s) dy (10^18) mark ∧
           0 ≤ LossInputs.equity (y*q/s) (x*q/s) dx mark (10^18))
    return "negative ordinary book"
  | _, _ => none

def main (args : List String) : IO UInt32 := do
  let [file] := args | return 2
  let mut count := 0
  for row in ← IO.FS.lines file do
    let some result := checkRow row | do
      IO.eprintln s!"Unverified decision at row {count+1}"
      return 1
    IO.println s!"checked {result}"
    count := count + 1
  return if count == 58 then 0 else 1
