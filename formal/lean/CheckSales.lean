import Dusk.Review.SaleCertificate

/-!
Run after the normal differential comparison. Pass one curve.txt per seed.
Every successful reference construction must match all model output fields
and meet the hypotheses of SaleReview.reference_value at δ = 1. Refusal comparisons
remain with Differential.lean. This never changes the original domain flag.
-/
open Dusk Dusk.Native

def main (files : List String) : IO Unit := do
  if files.isEmpty then throw (IO.userError "expected curve recordings")
  let mut total := 0
  let mut failed := 0
  for (file, seed) in files.zipIdx 1 do
    let mut count := 0
    let mut refused := 0
    for (line, n) in (← IO.FS.lines file).zipIdx 1 do
      if !line.startsWith "reference " then continue
      let bad := IO.userError s!"reference mismatch at file {seed}, line {n}"
      let [call, res] := line.splitOn " = " | throw bad
      let some [a,b,f,p,d] := ((call.splitOn " ").drop 1).mapM String.toNat? | throw bad
      if res == "err" then
        refused := refused + 1
        continue
      let some c := Native.reference ⟨a,b,f⟩ p d | throw bad
      let some (x,y) := c.startAt p | throw bad
      let out := [c.tail, c.layers].map toString ++
        (c.geometry.boundaries.flatMap fun pt => [toString pt.1, toString pt.2]) ++
        (c.geometry.claims.flatMap fun pt => [toString pt.1, toString pt.2]) ++
        [x, y].map toString
      unless res == String.intercalate " " out do throw bad
      let ok := SaleReview.covers c p x y
      let method := if c.layers == 0 then "plain" else "layered"
      IO.println s!"START,{seed},{n},{method},{ok}"
      count := count + 1
      unless ok do failed := failed + 1
    if count == 0 then throw (IO.userError s!"no successful references in file {seed}")
    IO.println s!"FILE,{seed},{count},{refused}"
    total := total + count
  if failed != 0 then throw (IO.userError s!"{failed} inconclusive sale certificates")
  IO.println s!"CERTIFIED,{total}"
