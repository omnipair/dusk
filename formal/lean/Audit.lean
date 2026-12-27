import Dusk

/-!
Checks what every theorem of the project rests on. `lake env lean Audit.lean` fails if one
uses `sorry`, a new axiom or native evaluation, and prints the number of theorems otherwise.
-/

open Lean Elab Command

elab "#audit" : command => do
  let standard := [``propext, ``Classical.choice, ``Quot.sound]
  let mut count := 0
  for (name, info) in (← getEnv).constants.map₁.toList do
    if (`Dusk).isPrefixOf name && !name.isInternalDetail && info matches .thmInfo _ then
      count := count + 1
      let extra := (← liftCoreM (collectAxioms name)).filter (!standard.contains ·)
      unless extra.isEmpty do logError m!"{name} uses {extra.toList}"
  logInfo m!"{count} theorems checked"

#audit
