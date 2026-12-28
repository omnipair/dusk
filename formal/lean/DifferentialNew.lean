import Dusk.Arithmetic.LimbWide
import Dusk.Accounting.FeeOrder
import Dusk.Accounting.Clamps
import Dusk.Curve.Divergence

/-!
# The new models against the shipped code

Recomputes recorded calls with the models of `Dusk.Arithmetic.Limb`,
`Dusk.Arithmetic.LimbWide` and `Dusk.Orders.FeeOrder` and compares every output. The
recordings come from `programs/dusk/src/tests/formal/limb.rs` (the private steps of the
division) and from the existing recorders (`arithmetic.txt`, for the calls these models
cover). A line with no model here is counted as skipped, not as a failure.

`lake env lean --run DifferentialNew.lean <files>`; the exit code is one if anything differs.
-/

open Dusk

namespace DifferentialNew

inductive Reply
  | value (out : List String)
  | err
  | panic
  | unknown

def ofRes (v : Res (List String)) : Reply :=
  match v with
  | .ok out => .value out
  | .err => .err
  | .panic => .panic

def two (v : Res (ℕ × ℕ)) : Reply := ofRes (v >>= fun o => .ok [toString o.1, toString o.2])
def one (v : Res ℕ) : Reply := ofRes (v >>= fun o => .ok [toString o])
def opt (v : Res (Option ℕ)) : Reply :=
  ofRes (v >>= fun o => .ok [match o with | some x => toString x | none => "none"])
def flag (b : Bool) : ℕ := if b then 1 else 0

def limbLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "div_rem_u64", [n, d] => two (Limb.divRemU64 n d)
  | "div_rem_digit", [rest, next, d] => two (Limb.divRemDigit rest next d)
  | "div_rem_wide", [h, l, d] => two (Limb.divRemWide h l d)
  | "full_product", [a, b] => two (Limb.fullProduct a b)
  | "widening_mul", [a, b] => one (wideningMul a b)
  | "div_rem", [n, d] => two (Limb.divRemNative n d)
  | "mul_div_rem", [v, n, d] => two (Limb.mulDivRem v n d)
  | "mul_div", [v, n, d] => one (Limb.mulDivRem v n d >>= fun s => .ok s.1)
  | "mul_div_ceil", [v, n, d] =>
    one (Limb.mulDivRem v n d >>= fun s => cadd 128 s.1 (if s.2 = 0 then 0 else 1))
  | "ratio_lte", [a, b, c, d] => one (Limb.ratioLte a b c d >>= fun r => .ok (flag r))
  | "checked_product", [a, b] => opt (Limb.checkedProduct a b)
  | "checked_mul_div", [a, b, d] => opt (Limb.checkedMulDiv a b d)
  | "rescale", [amount, s, t, up] => one (Limb.rescaleAmount amount s t (up == 1))
  | "distribute", [a, s, p] => two (Limb.distributeGrowth a s p)
  | _, _ => .unknown

structure Tally where
  same : ℕ := 0
  wrong : ℕ := 0
  skipped : ℕ := 0

structure State where
  tallies : Std.TreeMap String Tally := {}
  failures : Array String := #[]

def record (s : State) (name : String) (f : Tally → Tally) : State :=
  { s with tallies := s.tallies.insert name (f (s.tallies.getD name {})) }

def failed (s : State) (name line said : String) : State :=
  let s := record s name fun t => { t with wrong := t.wrong + 1 }
  if s.failures.size < 20 then { s with failures := s.failures.push s!"{line}\n    model: {said}" }
  else s

def compare (lines : String → List ℕ → Reply) (s : State) (line : String) : State :=
  match line.splitOn " = " with
  | [call, result] =>
    match call.splitOn " " with
    | name :: input =>
      if input.any (fun v => v.toNat?.isNone) then failed s name line "invalid natural" else
      let said : Option String := match lines name (input.filterMap String.toNat?) with
        | .value out => some (" ".intercalate out)
        | .err => some "err"
        | .panic => some "panic"
        | .unknown => none
      match said with
      | none => record s name fun t => { t with skipped := t.skipped + 1 }
      | some said =>
        if said == result then record s name fun t => { t with same := t.same + 1 }
        else failed s name line said
    | [] => failed s "?" line "unreadable"
  | _ => failed s "?" line "unreadable"

def report (s : State) : IO Unit := do
  for (name, t) in s.tallies do
    let mut parts := [s!"{t.same} equal"]
    if t.skipped > 0 then parts := parts ++ [s!"{t.skipped} skipped (no model here)"]
    if t.wrong > 0 then parts := parts ++ [s!"{t.wrong} DIFFERENT"]
    IO.println s!"{name}: {", ".intercalate parts}"
  for f in s.failures do IO.println s!"FAILED {f}"

def swapReply (v : Res (Option (Bool × ℕ))) : Reply :=
  ofRes (v >>= fun o => .ok (match o with
    | none => ["none"]
    | some (sellBase, amount) => [toString (flag sellBase), toString amount]))

def feeLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "mul_div_floor", [a, b, d] => opt (FeeOrder.mulDivFloor a b d)
  | "quote_value", [b, p, bd, qd] => one (FeeOrder.quoteValue b p bd qd)
  | "base_value", [q, p, bd, qd] => one (FeeOrder.baseValue q p bd qd)
  | "less_bps", [a, bps] => one (FeeOrder.lessBps a bps)
  | "rebalancing_swap", [b, q, rb, rq, p, bd, qd] => swapReply (FeeOrder.rebalancingSwap b q rb rq p bd qd)
  | "proportional_srlp", [b, q, rb, rq, s] => one (FeeOrder.proportionalSrlp b q rb rq s)
  -- `decay_nad(7, 7 + elapsed / 200, half)`, recorded by `outflow.rs`.
  | "breaker_decay", [elapsed, half] => one (Clamps.decayNad 7 (7 + elapsed / 200) half)
  | "capped_outward", [center, c, cap] => one (Divergence.cappedOutward center c cap)
  | "divergence_rate", [center, o, c] => one (Divergence.rate center o c)
  | _, _ => .unknown

def lines (name : String) (input : List ℕ) : Reply :=
  match limbLine name input with
  | .unknown => feeLine name input
  | r => r

end DifferentialNew

def main (args : List String) : IO UInt32 := do
  let mut bad := false
  if args.isEmpty then return 2
  for file in args do
    let mut s : DifferentialNew.State := {}
    for line in ← IO.FS.lines file do s := DifferentialNew.compare DifferentialNew.lines s line
    IO.println s!"== {file}"
    DifferentialNew.report s
    bad := bad || s.tallies.isEmpty || !s.failures.isEmpty || s.tallies.toList.any (fun t => t.2.skipped > 0)
  return if bad then 1 else 0
