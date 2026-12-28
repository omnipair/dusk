import Dusk.Interval.Product
import Dusk.Accounting.AccrualChecks
import Dusk.Accounting.Bucket
import Dusk.Accounting.Center
import Dusk.Accounting.Compound
import Dusk.Accounting.Controller
import Dusk.Accounting.Deposit
import Dusk.Accounting.Entry
import Dusk.Accounting.EntryCheck
import Dusk.Accounting.Exit
import Dusk.Accounting.Feed
import Dusk.Accounting.Fees
import Dusk.Accounting.Flash
import Dusk.Accounting.Funding
import Dusk.Accounting.Growth
import Dusk.Accounting.Hedge
import Dusk.Accounting.Settlement
import Dusk.Accounting.Survivor
import Dusk.Accounting.HlpDebt
import Dusk.Accounting.Interest
import Dusk.Accounting.Leverage
import Dusk.Accounting.Junior
import Dusk.Accounting.Launch
import Dusk.Accounting.Lending
import Dusk.Accounting.Liquidation
import Dusk.Accounting.Margin
import Dusk.Accounting.Liquidity
import Dusk.Accounting.Observed
import Dusk.Accounting.Orders
import Dusk.Accounting.Outflow
import Dusk.Accounting.Recovery
import Dusk.Accounting.Referral
import Dusk.Accounting.Rescue
import Dusk.Accounting.RescueBook
import Dusk.Accounting.Revenue
import Dusk.Accounting.SlotFees
import Dusk.Accounting.Terminal
import Dusk.Accounting.Trade
import Dusk.Accounting.Tranche
import Dusk.Arithmetic.Price
import Dusk.Arithmetic.Risk
import Dusk.Curve.Mean
import Dusk.Curve.Native
import Dusk.Curve.Ramp
import Dusk.Curve.Reference
import Dusk.Curve.Refill
import Dusk.Curve.Valid
import Dusk.Oracle.Mark
import Dusk.Oracle.Search
import Dusk.Accounting.LossInputs
import Dusk.Wide.Sqrt

/-!
# The models against the shipped code

`programs/dusk/src/tests/formal` records what the Rust functions return on many
inputs. This script recomputes each line with the model that the proofs are about
and compares every output.

A model whose integers are unbounded may answer where the program overflows and
rejects; those lines are counted apart. Any other difference is a failure.
-/

open Dusk Dusk.Interval

namespace Differential

/-- What a model says about a line. -/
inductive Reply
  /-- The outputs. -/
  | value (out : List String)
  /-- The outputs, in a state that is outside the conditions of the theorems. -/
  | outside (out : List String)
  /-- An unbounded model that returns nothing. -/
  | reject
  /-- Machine models tell the two failures apart. -/
  | err
  | panic
  /-- No model for this line. -/
  | unknown

structure Tally where
  same : ℕ := 0
  /-- Both sides reject. -/
  rejected : ℕ := 0
  /-- The program rejects and an unbounded model answers. -/
  programOnly : ℕ := 0
  /-- Equal, but the theorems don't cover it. -/
  outside : ℕ := 0
  wrong : ℕ := 0

/-- Counts of things worth knowing that are not failures. -/
abbrev Notes := Std.TreeMap String ℕ

structure State where
  tallies : Std.TreeMap String Tally := {}
  notes : Notes := {}
  failures : Array String := #[]
  /-- Lines that only the program rejects. -/
  rejections : Array String := #[]
  /-- Keep every rejection and failure, not only the first few (`--all`). -/
  keepAll : Bool := false
  -- The curve of the last `curve` line, its center and its cached cells.
  stored : Option Oracle.Stored := none
  center : ℕ := 0
  cache : List Oracle.Cell := []
  -- The geometry of the last `rebuild` or `reference` line.
  native : Option Native.Geometry := none

def note (s : State) (name : String) (count : ℕ := 1) : State :=
  { s with notes := s.notes.insert name (s.notes.getD name 0 + count) }

def ends (i : Interval) : List String := [toString i.lo, toString i.hi]

def ofOption (v : Option (List String)) : Reply :=
  match v with
  | some out => .value out
  | none => .reject

def ofRes (v : Res (List String)) : Reply :=
  match v with
  | .ok out => .value out
  | .err => .err
  | .panic => .panic

def values (out : List ℕ) : Reply := .value (out.map toString)
def pair (out : ℕ × ℕ) : Reply := values [out.1, out.2]
def one (v : Res ℕ) : Reply := ofRes (v >>= fun out => .ok [toString out])
def two (v : Res (ℕ × ℕ)) : Reply := ofRes (v >>= fun out => .ok [toString out.1, toString out.2])
def flag (b : Bool) : ℕ := if b then 1 else 0

/-- The outputs, if every one fits `bits` and the inputs pass the program's own checks. -/
def within (bits : ℕ) (accepted : Bool) (out : List ℕ) : Reply :=
  if accepted && out.all (· < 2 ^ bits) then values out else .reject

/-! ## Arithmetic, prices and averages -/

abbrev nad : ℕ := 10 ^ 9

def arithmeticLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "widening_mul", [a, b] => one (wideningMul a b)
  | "div_rem", [n, d] => two (divRemNative n d)
  | "mul_div_rem", [v, n, d] => two (mulDivRem v n d)
  | "mul_div", [v, n, d] => one (mulDiv v n d)
  | "mul_div_ceil", [v, n, d] => one (mulDivCeil v n d)
  | "ratio_lte", [a, b, c, d] => one (ratioLte a b c d >>= fun r => .ok (flag r))
  | "isqrt", [v] => one (isqrt v)
  | "rescale", [amount, source, target, up] => within 128 true [Price.rescale amount source target (up == 1)]
  | "decay", [x] => values [Risk.decay (2 ^ 128) nad 5 x]
  | "distribute", [amount, supply, prior] =>
    let out := Growth.distribute amount supply prior
    within 128 (0 < supply) [out.1, out.2]
  | "accrue_growth", [shares, index, checkpoint, prior] =>
    if shares = 0 ∨ index ≤ checkpoint then values [0, prior]
    else pair (Growth.accrue shares (index - checkpoint) prior)
  | _, _ => .unknown

def priceLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "price_of", [a, b, up] => one (Price.scaled Price.priceScale nad a b (up == 1))
  | "amount_for", [a, b, up] => one (Price.scaled Price.priceScale nad a b (up == 1))
  | "value_at", [a, b, up] =>
    one (mulDivRem a b Price.priceScale >>= fun s => Price.round (up == 1) s.1 s.2)
  | "invert", [a, up] =>
    if a = 0 then .err
    else one (Price.scaled Price.priceScale nad Price.priceScale a (up == 1) >>= fun v => .ok (max v 1))
  | "price_sqrt", [a] => one (Price.sqrt nad Price.priceScale a)
  | _, _ => .unknown

def riskLine (name : String) (input : List ℤ) : Reply :=
  match name, input.map Int.toNat with
  | "ema_decay", [last, current, h] => values [Observed.weight last current h]
  | "ema", [previous, input, last, current, h] =>
    values [Risk.ema nad (Observed.weight last current h) previous input]
  | "price_ema", [_, _, _, _] =>
    match input with
    | [v, r, o, a] =>
      let out := Observed.track nad (v, r) o a
      .value [toString out.1, toString out.2]
    | _ => .unknown
  | "health", [value, debt] => values [Risk.health (2 ^ 128) 10000 (2 ^ 64 - 1) value debt]
  | "utilization", [borrowed, idle] =>
    within 128 (borrowed + idle < 2 ^ 128 ∧ (borrowed * 10000 < 2 ^ 128 ∨ borrowed + idle = 0))
      [borrowed * 10000 / (borrowed + idle)]
  | "interest_split", [repaid, total, principal] =>
    let paid := Debt.principalPaid repaid total principal
    within 64 (principal ≤ total ∧ repaid ≤ total ∧ (repaid = total ∨ principal * repaid < 2 ^ 128)) [paid, repaid - paid]
  | _, _ => .unknown

/-! ## Oracle reports and what risk has observed -/

def observedLine (name : String) (input : List ℤ) : Reply :=
  let scale := Price.priceScale
  match name, input with
  | "feed_ratio", [b, q, e, up] => within 128 (0 < q) [Feed.ratioPrice scale b.toNat q.toNat e (up = 1)]
  | "observe", [b, bBand, q, qBand, e, bps] =>
    let b : Feed.Report := ⟨b.toNat, bBand.toNat⟩
    let q : Feed.Report := ⟨q.toNat, qBand.toNat⟩
    if b.confidence < b.price ∧ q.confidence < q.price ∧ Feed.high scale b q e < 2 ^ 128 then
      ofOption ((Feed.observe scale b q e bps.toNat).map fun out => [toString out.1, toString out.2])
    else .reject
  | "recognized", [tail, supply, live, total] =>
    within 128 (supply = 0 ∨ 0 < live) [Observed.Ceiling.depth ⟨tail.toNat, supply.toNat⟩ live.toNat total.toNat]
  | "ceiling", [tail, supply, total, ordinary, live, loss] =>
    let c : Observed.Ceiling := ⟨tail.toNat, supply.toNat⟩
    let out := c.checkpoint (2 ^ 128) total.toNat ordinary.toNat live.toNat (loss = 1)
    if total ≤ 1000 ∨ 0 < ordinary then values [out.tail, out.supply] else .reject
  | "risk_refresh", [bA, bAr, bD, bDr, bS, qA, qAr, qD, qDr, qS, seen, average, admission, last,
      half, halfDirectional, halfDepth, base, quote, depth, slot, start] =>
    let weight := fun h : ℤ => Observed.weight last.toNat slot.toNat h.toNat
    let b := (⟨(bA, bAr), (bD, bDr), bS⟩ : Observed.Side).refresh nad (weight half) (weight halfDirectional) base
    let q := (⟨(qA, qAr), (qD, qDr), qS⟩ : Observed.Side).refresh nad (weight half) (weight halfDirectional) quote
    let d := (⟨seen.toNat, average.toNat, admission.toNat⟩ : Observed.Depths).refresh nad (weight halfDepth)
      (weight (max halfDepth (6 * 60 * 60 * 1000))) depth.toNat
    let (b, q) := Observed.capStart b q start base (max (scale * scale / start) 1)
    .value ([b.average.1, b.average.2, b.directional.1, b.directional.2, b.seen, q.average.1, q.average.2,
      q.directional.1, q.directional.2, q.seen, d.observed, d.average, d.admission, slot].map toString)
  | _, _ => .unknown

/-! ## Rates -/

def rateLine (name : String) (input : List ℤ) : Reply :=
  match name, input.map Int.toNat with
  | "growth_factor", [t, h] => values [Rate.growthFactor t h]
  | "evolve", [start, t, h, rising] =>
    if rising = 1 then
      if t / h < 128 ∧ start * 2 ^ (t / h) < 2 ^ 128 then within 128 true [Rate.rise start t h] else .reject
    else if 128 ≤ t / h then values [0] else values [Rate.fall start t h]
  | "crossing", [high, low, h] =>
    if low = 0 ∨ high < low then .reject else within 64 true [Rate.crossing Rate.scale high low h]
  | "coverage", [junior, debt, u] =>
    if 10000 < u then .reject
    else match Rate.coverage (2 ^ 128) junior debt u with
      | none => .value ["-1"]
      | some s => values [min s (2 ^ 127 - 1)]
  | "risk_rate", [lowSignal, highSignal, lowUse, highUse, h, previous, known, signal, use, t] =>
    let bands : Rate.Bands := ⟨lowSignal, highSignal, lowUse, highUse, h⟩
    let out := Rate.accrue bands previous (if known = 1 then some signal else none) use t
    within 128 (decide bands.Valid) [out.1, out.2]
  | _, _ => .unknown

/-! ## Interval arithmetic -/

/-- Both ends as the program stores them, in an `i128`. -/
def stored (i : Option Interval) : Reply :=
  match i with
  | some i => if -2 ^ 127 ≤ i.lo ∧ i.hi < 2 ^ 127 then .value (ends i) else .reject
  | none => .reject

def intervalLine (name : String) (input : List ℤ) : Reply :=
  match name, input with
  | "rounded_ratio", [a, b, d, up] =>
    match Interval.signedOne a b d (up == 1) with
    | some v => if -2 ^ 127 ≤ v ∧ v < 2 ^ 127 then .value [toString v] else .reject
    | none => .reject
  | "interval_ratio", [n, d] => stored (Interval.ratio n.toNat d.toNat)
  | "interval_add", [a, b, c, d] => stored (some (Interval.add ⟨a, b⟩ ⟨c, d⟩))
  | "interval_sub", [a, b, c, d] => stored (some (Interval.sub ⟨a, b⟩ ⟨c, d⟩))
  | "interval_mul", [a, b, c, d] => stored (Interval.checkedMul ⟨a, b⟩ ⟨c, d⟩)
  | "interval_div", [a, b, c, d] => stored (Interval.checkedDiv ⟨a, b⟩ ⟨c, d⟩)
  | "interval_scale", [a, b, n] => stored (some (Interval.scale ⟨a, b⟩ n))
  | "interval_divide", [a, b, n] => stored (Interval.divideInteger ⟨a, b⟩ n)
  | "interval_widen", [a, b, n] => stored (Interval.widen ⟨a, b⟩ n)
  | "interval_ln", [a, b] => stored (Interval.ln ⟨a, b⟩)
  | "interval_sqrt", [a, b] => stored (Interval.sqrt ⟨a, b⟩)
  | "interval_exp", [a, b] => stored (Interval.exp ⟨a, b⟩)
  | _, _ => .unknown

/-! ## The native curve -/

/-- Up to `16` base-`2 ^ 32` digits, the width of a `U512`. -/
def wideLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "mul_u512", [a, b] =>
    ofRes (mulU512 a b >>= fun p => .ok [(p.map toString).getD "none"])
  | "div_u512", [n, d] => one (divFloorU512 n d)
  | "sqrt_u512", [v] => one (sqrtFloorU512 v)
  | "wide_product", [x, y] => one (wideProduct x y)
  | "quadratic_root", [q, linear, negative, c] => within 512 true [(Quadratic.mk q linear (negative == 1) c).floorRoot]
  | "geometric_mean", [x, y] => one (geometricMean x y)
  | "cpmm_out", [x, y, dx] => one (cpmmOut x y dx)
  | "cpmm_in", [x, y, dy] => one (cpmmIn x y dy)
  | "shape", [amplification, core, fade] =>
    let p : Native.Parameters := ⟨amplification, core, fade⟩
    within 128 (decide p.Valid) [p.coreWidth, p.outerWidth, nad - p.share, p.share]
  | "ramp", [a, core, fade, a', core', fade', elapsed, duration] =>
    match Native.candidate elapsed duration ⟨a, core, fade⟩ ⟨a', core', fade'⟩ with
    | some p => values [p.amplification, p.core, p.fade]
    | none => .reject
  | _, _ => .unknown

def rebuildLine (s : State) (input : List ℕ) : State × Reply :=
  match input with
  | [amplification, core, fade, center, x, y] =>
    match Native.rebuild ⟨amplification, core, fade⟩ center x y with
    | some c =>
      let f := c.frame
      ({ s with native := some c.geometry }, .value <|
        [c.tail, c.layers, f.coreLower, f.coreUpper, f.outerLower, f.outerUpper].map toString ++
          (c.geometry.boundaries.flatMap fun b => [toString b.1, toString b.2]) ++
          c.geometry.claims.flatMap fun b => [toString b.1, toString b.2])
    | none => (s, .reject)
  | _ => (s, .unknown)

/-- `Native.Frame.Ample` with `δ = 1`. -/
def ample (f : Native.Frame) (depth s : ℕ) : Bool :=
  let (e, scale) := (f.errors, (depth : ℚ) * f.tailShare)
  decide (11 * (2 * e + 1 / 11 + 12 * e + 2) ^ 2 ≤ scale ∧ e * s < scale * (s - f.coreLower) ∧
    2 * e * (s + 1) < scale * (f.coreUpper - (s + 1)))

def referenceLine (s : State) (input : List ℕ) : State × Reply :=
  match input with
  | [amplification, core, fade, price, depth] =>
    match Native.reference ⟨amplification, core, fade⟩ price depth with
    | some c =>
      match c.startAt price with
      | some z =>
        -- Store the center, every boundary and the magnitude of each signed claim in u128.
        let largePoint := fun p : ℕ × ℕ => decide (p.1 ≥ 2 ^ 128 ∨ p.2 ≥ 2 ^ 128)
        let largeClaim := fun p : ℤ × ℤ => largePoint (p.1.natAbs, p.2.natAbs)
        if largePoint z || c.geometry.boundaries.any largePoint || c.geometry.claims.any largeClaim
        then (s, .reject) else
        let out := [c.tail, c.layers].map toString ++
          (c.geometry.boundaries.flatMap fun b => [toString b.1, toString b.2]) ++
          (c.geometry.claims.flatMap fun b => [toString b.1, toString b.2]) ++ [z.1, z.2].map toString
        let plain := c.layers = 0
        let s := { s with native := some c.geometry }
        let s := if plain ∧ amplification ≠ nad then note s "reference curves whose band is too thin" else s
        let s := if plain ∨ c.geometry.regionAt price = some c.frame.middle then s
          else note s "reference curves that don't start in the middle"
        (s, if plain ∨ ample c.frame depth (Nat.sqrt (price * sqrtScale)) then .value out else .outside out)
      | none => (s, .reject)
    | none => (s, .reject)
  | _ => (s, .unknown)

/-- The amount and the end point. -/
def quoted (base : Bool) (r : Res Directed.State) : Reply :=
  ofRes <| r >>= fun t =>
    .ok ([t.paid, if base then t.input else t.output, if base then t.output else t.input].map toString)

/-- The curve's own check of its numbers, `validate`. -/
def validLine (name : String) (input : List ℤ) : Reply :=
  let pairs (l : List ℤ) := (List.range (l.length / 2)).map fun i => (l.getD (2 * i) 0, l.getD (2 * i + 1) 0)
  let points (l : List ℤ) := (pairs l).map fun e => (e.1.toNat, e.2.toNat)
  let passes (g : Native.Geometry) := decide g.Ordered && g.checks.all fun r => match r with | .ok b => b | _ => false
  match name, input with
  | "valid", [ub, uq, lb, lq, baseOffset, quoteOffset, baseLeft, quoteLeft] =>
    let g : Native.Geometry :=
      ⟨points [ub, uq, lb, lq], [(0, quoteLeft), (-baseOffset, -quoteOffset), (baseLeft, 0)], []⟩
    values [flag (decide (0 < baseOffset ∧ 0 < quoteOffset) && passes g)]
  | "valid", numbers => values [flag (passes ⟨points (numbers.take 8), pairs (numbers.drop 8), []⟩)]
  | "signed", [value, amount] =>
    let whole (s : ℤ) : String := if s.natAbs < 2 ^ 128 then toString s else "none"
    let part (s : ℤ) : String := if s < 0 then "none" else whole s
    .value [whole (value + amount), whole (value - amount), part (amount - value), part (amount + value)]
  | "compatible", [a, b, c, d] =>
    ofRes <| Native.compatible a.toNat b.toNat c.toNat d.toNat >>= fun same => .ok [toString (flag same)]
  | _, _ => .unknown

def nativeLine (g : Native.Geometry) (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "quote_in", [x, y, amount, side] =>
    if x = 0 ∨ y = 0 ∨ amount = 0 then .reject
    else if side = 0 then quoted true (g.baseIn.loop 5 ⟨x, y, amount, 0⟩)
    else quoted false (g.quoteIn.loop 5 ⟨y, x, amount, 0⟩)
  | "quote_out", [x, y, amount, side] =>
    if x = 0 ∨ y = 0 ∨ amount = 0 then .reject
    else if side = 0 then quoted true (g.baseIn.loopOut 5 ⟨x, y, amount, 0⟩)
    else quoted false (g.quoteIn.loopOut 5 ⟨y, x, amount, 0⟩)
  | "spot", [x, y] =>
    match g.effective (g.region x) x y with
    | some (a, b) =>
      ofRes <| Price.scaled Price.priceScale nad b a false >>= fun base =>
        require (0 < base) >>= fun _ =>
        Price.scaled Price.priceScale nad a b false >>= fun quote => .ok [toString base, toString (max quote 1)]
    | none => .reject
  | "point_at", [price] =>
    match g.pointAt price with
    | some (x, y) => within 128 true [x, y]
    | none => .reject
  | _, _ => .unknown

/-! ## Fees -/

/-- `max` where the program saturates. -/
def saturated (v : Option ℕ) : Reply := .value [(v.map toString).getD "max"]

/-- `fee_share_cap_to_marginal_rate_nad`. -/
def marginalCap (bps : ℕ) : ℕ := bps * nad / (10000 - bps)

def marginalRate (center u c : ℕ) : ℕ :=
  if u = 0 ∨ c = 0 then 0 else min (Fees.marginalRate (2 ^ 48) center c u) (2 ^ 64 - 1)

/-- Where `PreparedDivergenceStatePotential` turns the potential into a line. -/
def huberThreshold (center c cap : ℕ) : ℕ :=
  let most := 2 ^ 64 - 1 - center
  if c = 0 ∨ cap = 0 then 0
  else if marginalRate center most c ≤ cap then most
  else Fees.search (fun u => marginalRate center u c ≤ cap) 0 most

def statePotential (center c cap u : ℕ) : Res (Option ℕ) :=
  let threshold := huberThreshold center c cap
  if u ≤ threshold then Fees.potential (3 * nad) u center c
  else Fees.potential (3 * nad) threshold center c >>= fun p =>
    .ok (p.map fun p => Fees.huber (fun _ => p) threshold cap nad u)

def pathFeeLine (center start stop c bps : ℕ) : Reply :=
  if stop < start then .err
  else if c = 0 ∨ bps = 0 ∨ stop - center ≤ start - center then values [0]
  else if 5000 < bps ∨ center = 0 then .err
  else
    match statePotential center c (marginalCap bps) (start - center),
      statePotential center c (marginalCap bps) (stop - center) with
    | .ok (some a), .ok (some b) => values [b - a]
    | .ok _, .ok _ => .value ["max"]
    | _, _ => .err

def feeLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "potential", [u, center, c] =>
    match Fees.potential (3 * nad) u center c with
    | .ok v => saturated v
    | .err => .err
    | .panic => .panic
  | "marginal_rate", [center, u, c] => within 64 (0 < center ∨ u = 0 ∨ c = 0) [marginalRate center u c]
  | "huber_threshold", [center, c, bps] =>
    within 64 (0 < center ∧ bps ≤ 5000) [huberThreshold center c (marginalCap bps)]
  | "path_fee", [center, start, stop, c, bps] => pathFeeLine center start stop c bps
  | "base_fee", [gross, bps] => within 64 (bps ≤ 10000) [min (cdiv (gross * bps) 10000) (gross / 2)]
  | "fee_budget", [gross, bps] => within 64 (bps ≤ 10000) [gross * bps / 10000]
  | "marginal_cap", [bps] => within 64 (bps ≤ 5000) [marginalCap bps]
  | "output_fee", [out, input, signal, volatility, bps, coefficient, volatilityBps, divergenceBps] =>
    let base := cdiv (out * bps) 10000
    let budgets := (out * volatilityBps / 10000, out * divergenceBps / 10000)
    let rest := out - min base (out / 2)
    let rate := if volatility = 0 ∨ coefficient = 0 then 0 else Fees.asymptotic (2 ^ 128) nad volatility coefficient
    let surcharge := cdiv (rest * rate) nad
    let partly := Fees.components out base surcharge 0 budgets.1 budgets.2
    let divergence := (rest - partly.2.1) * (signal * nad / input) / nad
    let fee := Fees.components out base surcharge divergence budgets.1 budgets.2
    within 64 (0 < out ∧ (signal = 0 ∨ signal < input)) [fee.1, fee.2.1, fee.2.2, fee.1 + fee.2.1 + fee.2.2]
  | "compounded", [base, surcharge, p, c] =>
    let r := Fees.compounded base surcharge p c
    within 64 (p ≤ 10000 ∧ c ≤ 10000) [r.1, r.2.1, r.2.2.1, r.2.2.2]
  | "effective_rate", [amount, total] =>
    if amount = 0 then values [0] else within 64 (amount < total) [amount * nad / total]
  | "asymptotic", [signal, c] =>
    if signal = 0 ∨ c = 0 then values [0] else values [Fees.asymptotic (2 ^ 128) nad signal c]
  | "decay_volatility", [accumulator, last, current, h] =>
    if accumulator = 0 ∨ h = 0 then values [0]
    else within 64 (last ≤ current ∧ (current - last) * 200 < 2 ^ 64)
      [accumulator * Risk.decay (2 ^ 128) nad 5 (min ((current - last) * 200 * 693147180 / h) (2 ^ 63 - 1)) / nad]
  | "volatility_after", [decayed, start, stop, shock, cap] =>
    if cap < shock then .reject
    else if start = stop then values [min decayed cap]
    else
      let high := max start stop
      let low := min start stop
      within 64 (0 < low ∧ cdiv (high * nad) low < 2 ^ 128) [Fees.volatilityAfter nad decayed high low shock cap]
  | _, _ => .unknown

/-! ## Liquidation -/

def liquidationLine (name : String) (input : List ℕ) : Reply :=
  let valid := fun m : ℕ => decide (0 < m ∧ m < 10000)
  match name, input with
  | "close_factor", [amount] => values [Liquidation.closeFactor amount 5000]
  | "liquidation_fee", [repaid, cap] => values [Liquidation.fee repaid cap]
  | "eligible", [value, debt, m] => within 1 (valid m) [flag (decide (Liquidation.eligible value debt m))]
  | "distress", [value, debt, m] => within 16 (valid m) [Liquidation.progress value debt m]
  | "debit", [repaid, fee, discount, price, debtDecimals, collateralDecimals] =>
    let scale := max 12 (max debtDecimals collateralDecimals)
    within 64 (0 < price) [Liquidation.debit Price.priceScale ((repaid + fee) * 10 ^ (scale - debtDecimals))
      discount price (10 ^ (scale - collateralDecimals))]
  | "liquidation_rates", [value, debt, m] =>
    let progress := Liquidation.progress value debt m
    within 16 (valid m && decide (Liquidation.eligible value debt m))
      [50 + 450 * progress / 10000, 100 * progress / 10000]
  | "improves", [value, debt, m, value', debt', m'] =>
    within 1 (valid m && valid m') [flag (decide (Liquidation.improves value debt value' debt'))]
  | "loss_allocation", [principal, debt, recovery] =>
    let paid := min principal recovery
    let interest := min (debt - principal) (recovery - principal)
    within 64 (principal ≤ debt) [paid, interest, principal - paid, debt - principal - interest, recovery - debt]
  | _, _ => .unknown

/-! ## Debt, hLP and interest -/

def debtLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "debt_to_shares", [amount, index] => within 128 (0 < amount ∧ 0 < index) [Debt.toShares nad amount index]
  | "shares_to_debt", [shares, index] => within 128 (shares * index < 2 ^ 128) [Debt.ofShares nad shares index]
  | "repayment", [position, aggregate, index, most] =>
    let burned := Debt.burnFor nad position aggregate index most
    let before := Debt.ofShares nad position index
    let after := Debt.ofShares nad (position - burned) index
    within 64 (0 < most ∧ nad ≤ index ∧ position ≤ aggregate ∧ 0 < before ∧ 0 < burned ∧
        aggregate * index < 2 ^ 128 ∧ burned < 2 ^ 64)
      [burned, Debt.reduction nad aggregate index burned, before - after, after]
  | "debt_reduction", [aggregate, burned, index] =>
    within 64 (0 < burned ∧ burned ≤ aggregate ∧ aggregate * index < 2 ^ 128)
      [Debt.reduction nad aggregate index burned]
  | "accrue_index", [index, remainder, a, b, c, growth, markup] =>
    let shares := [a, b, c]
    let limits := (shares.filter (· ≠ 0)).map fun s => (2 ^ 64 * nad - 1) / s
    match limits.min? with
    | some limit =>
      if limit < index then .reject
      else
        let (next, rest) := Debt.accrue (nad * 31536000000) 10000 index remainder growth markup
        if next ≤ limit then values ([next, rest] ++ shares.map fun s => Debt.ofShares nad s next)
        else .value ["none"]
    | none => .reject
  | _, _ => .unknown

/-- The geometry of a cached curve. -/
def cached (p : Native.Parameters) (center tail layers : ℕ) : Native.Geometry :=
  if p.amplification = nad then .cpmm tail else (p.frame center).geometry (tail + layers)

/-- The native curve's spot at `(x, y)`, quote per base at `Price.priceScale` (`spot_price_e18_prevalidated`). -/
def nativeSpot (g : Native.Geometry) (x y : ℕ) : Option ℕ :=
  match g.effective (g.region x) x y with
  | some (a, b) =>
    match Price.scaled Price.priceScale nad b a false with
    | .ok p => some p
    | _ => none
  | none => none

def hlpLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "headroom", [cash, shares, index] => within 64 (0 < index) [Shares.headroom nad cash shares index]
  | "hlp_exit", [shares, amount, supply, index] =>
    if supply = 0 then .reject
    else if shares = 0 then values [0]
    else
      let indexed := shares * index
      let owed := cdiv (indexed * amount) (supply * nad)
      let left := indexed / nad - owed
      within 128 (nad ≤ index ∧ shares * amount < 2 ^ 128 ∧ indexed < 2 ^ 128 ∧
          owed < 2 ^ 128 ∧ (left + 1) * nad < 2 ^ 128) [HlpDebt.exitShares nad shares index amount supply]
  | "hlp_exit_repaid", [shares, burned, index] =>
    if shares = 0 then values [0]
    else within 64 (0 < burned ∧ burned ≤ shares ∧ shares * index < 2 ^ 128) [Debt.reduction nad shares index burned]
  | "premium", [deposit, bucket, reserve] => values [Entry.premium deposit bucket reserve]
  -- With an ordinary book the residual is exchanged at the mark (`Exit.settleMark`), else sold on the curve.
  | "exit", [shares, debt, index, redeemed, supply, amount, own, borrowed, total, atom, pay, side,
      amplification, core, fade, center, x, y, tail, layers, book, _native] =>
    let c := Exit.claim nad shares debt index redeemed supply own borrowed total
    let g := cached ⟨amplification, core, fade⟩ center tail layers
    let settled := if book == 1 then (nativeSpot g x y).bind fun p => Exit.settleMark Price.priceScale p p (side == 0) atom pay c
      else Exit.settle g x y (side == 0) atom pay none none c
    match settled with
    | none => .err
    | some gross =>
      let out := gross * amount / redeemed
      values [c.burned, c.repaid, out, gross - out, own - gross, borrowed - c.repaid, total - c.burned]
  | "receipt_value", [value, receipts] => within 64 (0 < receipts) [value * nad / receipts]
  | "guided_exit", [shares, debt, index, redeemed, supply, amount, own, borrowed, total, atom, pay, side,
      amplification, core, fade, center, x, y, tail, layers, book, _native, low, high] =>
    let c := Exit.claim nad shares debt index redeemed supply own borrowed total
    let g := cached ⟨amplification, core, fade⟩ center tail layers
    let bounds := Exit.caps Price.priceScale low high (side == 0) ((c.borrowed - c.repaid) * pay)
      ((c.repaid - c.borrowed) * pay)
    let settled := if book == 1 then
        (nativeSpot g x y).bind fun p => Exit.settleMark Price.priceScale (min low p) (max high p) (side == 0) atom pay c
      else Exit.settle g x y (side == 0) atom pay (some bounds.1) (some bounds.2) c
    match settled with
    | none => .err
    | some gross =>
      let out := gross * amount / redeemed
      values [c.burned, c.repaid, out, gross - out, own - gross, borrowed - c.repaid, total - c.burned]
  -- A step of `Native.History`: the quote ends where the model says, a compounded fee exchanges the vaults' part
  -- at the spot price there, the settlement misses at most the part `η` that three atoms of each token are of it,
  -- and the next quote's curve is the same one or a fit to a point no more than that above what the pool then holds.
  | "trade", [amplification, core, fade, center, baseAtom, quoteAtom, tail, layers, side, amount, x, y,
      endX, endY, compX, compY, fitX, fitY, nextX, nextY] =>
    let p : Native.Parameters := ⟨amplification, core, fade⟩
    let g := cached p center tail layers
    match if side = 0 then g.baseIn.loop 5 ⟨x, y, amount, 0⟩ else g.quoteIn.loop 5 ⟨y, x, amount, 0⟩ with
    | .ok t =>
      let e := if side = 0 then (t.input, t.output) else (t.output, t.input)
      let holds := fun (a b : ℕ × ℕ) => decide (a.1 ≤ b.1 + 3 * (baseAtom + quoteAtom * endX / endY) ∧
        a.2 ≤ b.2 + 3 * (quoteAtom + baseAtom * endY / endX))
      let step := fun tail => Native.Compounded.check g tail endX endY compX compY
      let done := fun out => if step (nad - (p.frame center).share) then values out else .outside (out.map toString)
      if e ≠ (endX, endY) then .value ["the quote ends at", toString e.1, toString e.2]
      -- With a boundless tail any exchange at the spot price meets the conditions.
      else if !step (2 ^ 256) then .value ["not an exchange at the spot price"]
      else if fitX = 0 then
        if !holds (compX, compY) (nextX, nextY) then .value ["the settlement misses more"] else done [tail, layers]
      else if !holds (compX, compY) (fitX, fitY) then .value ["the fit misses more"]
      else if !holds (fitX, fitY) (nextX, nextY) then .value ["the fit is above the pool"]
      else match Native.rebuild p center fitX fitY with
        | some c => done [c.tail, c.layers]
        | none => .err
    | _ => .err
  -- A quote on the kept curve, or on one fitted where the trade starts.
  | "hedged_trade", [amplification, core, fade, center, tail, layers, x, y, startX, startY, side, amount] =>
    let p : Native.Parameters := ⟨amplification, core, fade⟩
    let g := if (startX, startY) = (x, y) then some (cached p center tail layers)
      else (Native.rebuild p center startX startY).map (·.geometry)
    match g with
    | none => .reject
    | some g =>
      match if side = 0 then g.baseIn.loop 5 ⟨startX, startY, amount, 0⟩
        else g.quoteIn.loop 5 ⟨startY, startX, amount, 0⟩ with
      | .ok t => values (if side = 0 then [t.paid, t.input, t.output] else [t.paid, t.output, t.input])
      | _ => .err
  -- Recompute both directions of rounding directly from the recorded books.
  | "entry_v2", [side, price, unit, other, parts, deposit, bucket, reserve, rounding, left, live, supply,
        bf, qf, a, b, s, h, debt, index, a', b', s', h', debt', index'] =>
    let (n, d) := if side = 0 then (10 ^ 18, price) else (price, 10 ^ 18)
    let nav (up : Bool) (x y total held ds ix : ℕ) :=
      let share := fun v => if up then cdiv (v * parts * held) total else v * parts * held / total
      share (x * unit) + Settlement.conv n d up (share (y * other)) -
        Settlement.conv n d (!up) (Debt.ofShares nad ds ix * other * parts)
    let old := nav true a b s h debt index
    let before := nav false a b s h debt index
    let extra := left * unit * parts
    let after := nav false a' b' s' h' debt' index' + extra
    let upper := nav true a' b' s' h' debt' index'
    let premium := Entry.premium deposit bucket reserve
    let backing := deposit - premium - rounding
    let (ownFee, otherFee) := if side = 0 then (bf, qf) else (qf, bf)
    let fees := ownFee * unit + Settlement.conv n d false (otherFee * other)
    let wait := ownFee * unit * parts + Settlement.conv n d true (otherFee * other * parts)
    let minted := EntryCheck.repeatMint supply live old (after - extra) upper wait extra (backing * unit * parts)
    if side > 1 ∨ price = 0 ∨ s = 0 ∨ s' = 0 ∨ live = 0 ∨ live > supply ∨ reserve + bucket = 0 ∨
      before = 0 ∨ minted = 0 then .err
    else values [premium, backing, before, after, fees, minted]
  | "kept_point", [x, y, base, quote] =>
    -- The first proportional candidate must fit even when the second side would bind.
    if (base < x ∨ quote < y) ∧ 0 < x ∧ 2 ^ 128 ≤ y * base / x then .reject else
    match Refill.within x y base quote with
    | some kept => match Refill.rests kept.1 kept.2 base quote with
      | some rest => values [kept.1, kept.2, rest.1, rest.2]
      | none => .reject
    | none => .reject
  | "rests", [x, y, base, quote] =>
    match Refill.rests x y base quote with
    | some rest => pair rest
    | none => .reject
  | "bound_rest", [base, quote, baseRest, quoteRest] =>
    pair (Refill.boundRest base baseRest, Refill.boundRest quote quoteRest)
  | "scale_rest", [before, supply, vaults, baseRest, quoteRest] =>
    if baseRest = 0 ∧ quoteRest = 0 then values [0, 0]
    else within 127 (vaults ≤ supply ∧ vaults < before)
      [Refill.scaleRest baseRest (before - vaults) (supply - vaults),
        Refill.scaleRest quoteRest (before - vaults) (supply - vaults)]
  | "refill", [unit, fee, protocol, compounding, rest, other] =>
    let step := Refill.step unit fee protocol compounding rest
    values [rest - step, other, flag (0 < step)]
  | _, _ => .unknown

def policyOf (code : ℕ) (p : List ℕ) : Leverage.Policy :=
  match code, p with
  | 1, amount :: _ => .borrow amount
  | 2, shares :: principal :: _ => .decrease shares principal
  | 3, shares :: principal :: burn :: _ => .close shares principal burn
  | 4, shares :: principal :: _ => .liquidate shares principal
  | 5, [isolated, full, shares, principal, reduced, repayment] =>
    .settle (isolated = 1) (full = 1) shares principal reduced repayment
  | _, _ => .spot

def leverageLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "lifecycle", code :: indexIn :: liveIn :: cashIn :: isoIn :: isoPIn :: fixIn :: fixPIn ::
      indexOut :: liveOut :: cashOut :: isoOut :: isoPOut :: fixOut :: fixPOut :: paid :: out :: gross :: rest =>
    match Leverage.run nad (2 ^ 64 - 1) (policyOf code rest) ⟨liveIn, cashIn, indexIn, isoIn, isoPIn, fixIn, fixPIn⟩
        ⟨liveOut, cashOut, indexOut, isoOut, isoPOut, fixOut, fixPOut⟩ paid out gross with
    | none => .reject
    | some o =>
      let side := fun (s : Leverage.Side) =>
        [s.live, s.cash, s.isolated, s.isolatedPrincipal, s.fixed, s.fixedPrincipal]
      let c := o.cleared
      -- Cash, principal and debt buckets are `u64`.
      let fits := o.input.cash < 2 ^ 64 ∧ o.input.isolatedPrincipal < 2 ^ 64 ∧
        Debt.ofShares nad o.input.isolated indexIn < 2 ^ 64
      within 128 fits (side o.input ++ side o.output ++
        [o.added, c.burned, c.cash, c.reduced, c.principal, c.interest, o.lost, o.lostPrincipal])
  -- Both reserves, their debts and ledgers after a trade, and what fee custody gains, given its quote, the
  -- settlement rounding it pays and what the vaults pay, owe and leave over then (`record` in `positions.rs`).
  -- Fees are always in the token paid in: a line with `onInput` 0 has no model. A close says in `n4` whether it
  -- closes the whole position. The last input only says how the recorder found the leftovers.
  | "position_trade", code :: n1 :: n2 :: n3 :: n4 :: n5 :: n6 ::
      indexIn :: liveIn :: cashIn :: isoIn :: isoPIn :: fixIn :: fixPIn :: fundIn :: credIn :: unpaidIn :: pendIn ::
      fracIn :: legIn ::
      indexOut :: liveOut :: cashOut :: isoOut :: isoPOut :: fixOut :: fixPOut :: fundOut :: credOut :: unpaidOut ::
      pendOut :: fracOut :: legOut :: markup :: bucket :: paid :: out :: gross :: onInput :: retained :: claimable ::
      roundIn :: roundOut :: rest =>
    let a : Trade.Pool :=
      ⟨⟨liveIn, cashIn, indexIn, isoIn, isoPIn, fixIn, fixPIn⟩, fundIn, credIn, unpaidIn, pendIn, fracIn, legIn⟩
    let b : Trade.Pool :=
      ⟨⟨liveOut, cashOut, indexOut, isoOut, isoPOut, fixOut, fixPOut⟩, fundOut, credOut, unpaidOut, pendOut, fracOut,
        legOut⟩
    let q : Trade.Quote := ⟨paid, out, gross, retained, claimable, roundIn, roundOut⟩
    match rest, onInput with
    | [paidIn, newIn, leftIn, paidOut, newOut, leftOut, _fresh,
       ix, iy, isup, ib, iq, iby, iqx, imask, xp, xn, yp, yn,
       bx, byy, bsup, bb, bq, dy, dx, bmark, bmask, liveBy, liveQx], 1 =>
      if !LossInputs.inventory ix iy isup ib iq iby iqx imask xp xn yp yn ||
          !LossInputs.book bx byy bsup bb bq dy dx bmark bmask liveBy liveQx then .reject else
      match Trade.run nad (2 ^ 64 - 1) markup (code = 3 ∧ n4 = 1) (policyOf code [n1, n2, n3, n4, n5, n6]) a b bucket
          q ⟨paidIn, newIn, leftIn, paidOut, newOut, leftOut⟩ with
      | none => .reject
      | some r =>
        let side := fun (p : Trade.Pool) =>
          [p.side.live, p.side.cash, p.side.isolated, p.side.isolatedPrincipal, p.side.fixed, p.side.fixedPrincipal,
            p.funding, p.credited, p.unpaid, p.pending, p.fraction, p.leg]
        let ready := fun (p : Trade.Pool) =>
          decide (p.side.excess nad = p.leg ∧ p.unpaid ≤ Trade.due nad p.side + p.funding ∧ p.fraction < 2 ^ 64)
        let covered := decide (isoPIn ≤ Debt.ofShares nad isoIn indexIn ∧ Debt.ofShares nad isoOut indexOut < 2 ^ 64)
        let done := (side r.input ++ side r.output ++ [r.locked, r.lost, r.written, r.custody]).map toString
        if ready a && ready b && covered then .value done else .outside done
    | _, _ => .unknown
  | "close_slice", [collateral, shares, principal, index, bps] =>
    match Leverage.closeSlice nad collateral shares principal index bps with
    | some (c, burn, p) => values [c, burn, p]
    | none => .reject
  | "debt_from_margin", [margin, multiplier] =>
    let debt := Leverage.debtFromMargin margin multiplier
    within 64 (0 < debt) [debt]
  | "equity_bps", [value, debt] => values [Leverage.equityBps value debt]
  | "held_basis", [basis, before, after] => values [Leverage.heldBasis basis before after]
  | "entry_limit", [buysBase, base, quote, limit] =>
    let price := if buysBase = 1 then cdiv (quote * 10 ^ 18) base else quote * 10 ^ 18 / base
    if (limit = 0 ∨ price < 2 ^ 128) ∧ Leverage.entryLimit (buysBase = 1) (10 ^ 18) base quote limit
    then values [1] else .reject
  | "at_depth", [sold, admitted, current, reserve, other] =>
    let sale := fun x => other * x / (reserve + x)
    within 64 (0 < admitted ∧ 0 < current ∧ (admitted = current ∨ cdiv (sold * current) admitted < 2 ^ 64))
      [Leverage.atDepth sale sold admitted current]
  | "reference_depth", [cash, reserve, slot, principal, offset, unit, cash', reserve', slot', principal', offset',
      unit', ordinary, supply, admitted, current, price] =>
    let admittedOf := fun cash reserve slot principal offset unit =>
      Leverage.admittedCash cash (slot - principal)
        (Leverage.unpricedCash offset unit slot principal ordinary supply) reserve admitted current
    let own := admittedOf cash reserve slot principal offset unit
    let value := own * unit * price / 10 ^ 18
    let other := admittedOf cash' reserve' slot' principal' offset' unit' * unit'
    let reference := Leverage.referenceDepth own other value
    within 64 (0 < value ∧ 0 < reference) [reference]
  | _, _ => .unknown

/-- The check of a new position, given the program's quotes: `-1` for a sale that pays nothing, `-2` for a quote that
fails. -/
def openingLine (name : String) (input : List ℤ) : Reply :=
  match name, input with
  | "admission_v2", [collateral, exposure, debt, required, rate, most, closeout, average, directional, unit, debtUnit,
      admitted, settlement, scaledWhole, wholeOut, scaledOthers, othersOut] =>
    let f : Fee := ⟨rate.toNat, most.toNat⟩
    let scaled := fun c : ℕ => cdiv (c * settlement.toNat) admitted.toNat
    let sold := fun out : ℤ => out.toNat * admitted.toNat / settlement.toNat
    let others := exposure - collateral
    -- Independent fee caps and ceil rounding on the two collateral transfers.
    let joint := f.net collateral.toNat + f.net others.toNat
    let amount := f.net collateral.toNat * unit.toNat
    let value := fun price : ℤ => amount * price.toNat / Price.priceScale
    let quoted := decide (0 ≤ wholeOut ∨ joint = 0) && decide (-1 ≤ othersOut ∨ f.net others.toNat = 0)
    if exposure < collateral ∨ scaledWhole ≠ ↑(scaled joint) ∨ scaledOthers ≠ ↑(scaled (f.net others.toNat))
    then .value ["another sale"]
    else if closeout < 0 ∨ (0 < debt ∧ !quoted) then .reject
    else if Leverage.admits closeout.toNat debt.toNat (value (min average directional)) (value average)
        (debt.toNat * debtUnit.toNat) required.toNat (sold wholeOut) (sold othersOut) then values [closeout.toNat]
    else .reject
  | "reduce_collateral", [equity, before, amount, exposure, basis] =>
    let left := before.toNat - amount.toNat
    if before < amount ∨ exposure < amount then .reject
    else values [cdiv (equity.toNat * left) before.toNat, left, (exposure - amount).toNat,
      Leverage.heldBasis basis.toNat before.toNat left]
  | _, _ => .unknown

def outflowLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "breaker_decay", [elapsed, half] => values [Outflow.decay nad 693147180 elapsed half]
  | "breaker", [last, slot, level, floor, init, stood, ceiling, operator, narrow, out] =>
    -- The four retained corpora have zero operator overrides.
    let share := Outflow.effectiveShare 1000 ceiling
    let m := Outflow.Meter.configured nad 693147180 86400000 86400000 43200000 86400000
      1000 ceiling 86400000 operator last slot stood
      ⟨level, floor, init⟩
    let lane := if narrow = 1 then 7500 else 10000
    let limit := Outflow.limit nad share operator m.floor lane
    let passes := out = 0 ∨ m.level + out * nad ≤ limit
    values [m.level, m.floor, m.init, Outflow.cap nad share operator m.floor, limit,
      min ((limit - m.level) / nad) (2 ^ 64 - 1), flag passes]
  | _, _ => .unknown

/-- A frozen base vault uses the base EMA only. A quote vault also uses the quote EMA.
The two quotients must fit, but the final lower-bound product may use arbitrary precision. -/
def rescueBand (sym own other : ℕ) : Bool :=
  let high := own * 10100 / 10000
  let product := sym * other / 10 ^ 18
  decide (0 < sym ∧ 0 < own ∧ 0 < other ∧ high < 2 ^ 128 ∧ product < 2 ^ 128 ∧
    sym ≤ high ∧ 10 ^ 18 * 10000 ≤ product * 10100)

def rescueLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "fee_credit", [r, m, r', m', x] => let f : Fees := ⟨⟨r, m⟩, ⟨r', m'⟩⟩; values [f.credit x, f.haircut]
  | "fee_gross", [r, m, _, _, n] =>
    let f : Fee := ⟨r, m⟩
    -- `calculate_inverse_fee` at a rate of 100% is the maximum fee even for nothing.
    let inverse := if n = 0 then 0 else f.inverse n
    if f.gross n < 2 ^ 64 then values [f.gross n, inverse, n + inverse] else .err
  | "recovery", [debt, claim, exempt, input, equity, num, den] =>
    let (matched, bonus, d) := Recovery.quote debt claim exempt input equity num den
    let critical := if claim = 0 then 0 < debt else claim * 9 ≤ debt * 8
    if min (Recovery.gap debt claim exempt) input * num / max den 1 < 2 ^ 64 ∨ matched = 0 then
      values [Recovery.gap debt claim exempt, matched, bonus, d, flag critical]
    else .err
  | "rescue_v2", [claim, borrowed, debt, exempt, rounding, live, frozen, atom, pay, reference, price, least, r, m, r', m',
      s, n, side, b, q, bd, qd] =>
    if side > 1 ∨ frozen > 1 ∨ reference ≠ (if side = 0 then b else q) then .value ["inconsistent EMA"] else
    if frozen = 1 ∧ (¬rescueBand b bd qd ∨ (side = 1 ∧ ¬rescueBand q qd bd)) then .reject else
    match (Recovery.Rescue.mk claim borrowed debt exempt rounding live (frozen = 1) atom pay reference price least).quote
      ⟨⟨r, m⟩, ⟨r', m'⟩⟩ ⟨⟨s, n⟩, ⟨0, 0⟩⟩ with
    | some out => values out
    | none => .err
  | "rescue_terminal", [received, atom, pay, reference, point, opposite, debt, exempt, rounding, r, m] =>
    let (credit, d) := Recovery.terminalQuote received atom pay reference point opposite debt exempt rounding
    if credit = 0 then .err else values [credit, (Fee.mk r m).gross credit, d]
  | _, _ => .unknown

def ledgerLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "split", [amount, numerator, denominator, carry] =>
    let out := Interest.split amount numerator denominator carry
    within 64 (0 < denominator ∧ numerator ≤ denominator) [out.1, out.2]
  | "protocol_shares", [unpaid, interest, removed, paid] =>
    let out := Interest.shares unpaid interest removed paid
    within 128 (paid ≤ removed) [out.1, out.2]
  | "protocol_bound", [unpaid, interest, paid] =>
    if interest = 0 then values [0] else within 64 true [min (cdiv (paid * unpaid) interest) unpaid]
  | _, _ => .unknown

/-- A side as the recorder writes it, then LP principal and what the step returned. All of
them are unsigned in the program. -/
def sideOut (s : Interest.Side) (returned : List ℤ) : Reply :=
  let fields := [s.live, s.cash, s.publicDue, s.funding, s.credited, s.unpaid, s.deficit, s.pending]
  if (fields ++ returned).all (0 ≤ ·) ∧ s.cash < 2 ^ 64 ∧ s.curve < 2 ^ 64 then
    .value ((fields ++ max 0 s.curve :: returned).map toString)
  else .reject

def stepLine (name : String) (input : List ℤ) : Reply :=
  match input with
  | live :: cash :: publicDue :: funding :: credited :: unpaid :: deficit :: pending :: rest =>
    let s : Interest.Side := ⟨live, cash, publicDue, funding, credited, unpaid, deficit, pending⟩
    let settled := fun (removed paid : ℤ) =>
      Interest.shares unpaid.toNat (publicDue + funding).toNat removed.toNat paid.toNat
    match name, rest with
    | "step_credit", [source, gross, markup, carry] =>
      let part := Interest.split gross.toNat markup.toNat (10000 + markup.toNat) carry.toNat
      -- Without interest the carried fraction is left alone.
      if source = 0 then sideOut (s.creditPublic gross part.1) [part.2]
      else sideOut (s.creditFunding gross part.1) [part.2]
    | "step_public", [cashIn, paid, debt, removed] =>
      let part := settled removed paid
      sideOut (s.settlePublic cashIn debt removed part.1 part.2).recordDeficit [part.1, debt - cashIn - part.2]
    | "step_funding", [booked, paid, written, policy] =>
      let part := settled (paid + written) paid
      let taken := if policy = 1 then min (part.1 : ℤ) (cash + booked) else part.1
      sideOut (s.settleFunding booked (paid + written) part.1 part.2 taken) [taken, written, part.2, written - part.2]
    | "step_claim", [amount] => sideOut (s.claim (min amount cash)) [min amount cash]
    | "step_net", [shares, principal, index, credit] =>
      let out := Interest.netFunding nad shares.toNat principal.toNat index.toNat credit.toNat funding.toNat
        unpaid.toNat (publicDue + funding).toNat cash.toNat
      sideOut (s.net out.1 out.2.1) [out.1, out.2.2]
    | _, _ => .unknown
  | _ => .unknown

/-- The protocol's share of an interest amount, credited in pieces that fit a `u64`. Three debts fill at most
three pieces; what the program can't hold isn't cut up. -/
def credited (gross markup fraction : ℕ) (pieces : ℕ := 3) : ℕ × ℕ :=
  let most := 2 ^ 64 - 1
  match pieces with
  | 0 => Interest.split gross markup (10000 + markup) fraction
  | pieces + 1 =>
    if gross ≤ most then Interest.split gross markup (10000 + markup) fraction
    else
      let first := Interest.split most markup (10000 + markup) fraction
      let rest := credited (gross - most) markup first.2 pieces
      (first.1 + rest.1, rest.2)

/-- `accrue_side` as a whole. Principal equals debt before the step, so afterwards the
recognized interest is the growth of each debt. -/
def accrualLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  -- New debt may fill each bucket to a quarter of what a `u64` holds.
  | "debt_domain", [index, fixed, isolated, vault] =>
    if ∀ s ∈ [fixed, isolated, vault], Debt.ofShares nad s index ≤ (2 ^ 64 - 1) / 4 then values [1] else .reject
  | "accrue_side", [lowSignal, highSignal, lowUse, highUse, h, previous, known, signal, use, slots, markup,
      index, remainder, fixed, isolated, hlp, protocol, fraction, carry] =>
    let bands : Rate.Bands := ⟨lowSignal, highSignal, lowUse, highUse, h⟩
    let rate := Rate.accrue bands previous (if known = 1 then some signal else none) use (slots * 200)
    let next := Debt.accrue (nad * 31536000000) 10000 index remainder rate.2 markup
    let growth := fun shares => Debt.ofShares nad shares next.1 - Debt.ofShares nad shares index
    let publicDue := growth fixed + growth isolated
    let step := Interest.protocolStep (2 ^ 64) ((10000 + markup) * nad) (next.1 - index) markup protocol fraction
    let first := credited (growth hlp) markup carry
    let second := credited publicDue markup first.2
    let unpaid := first.1 + second.1
    let valid := remainder < nad * 31536000000 * 10000 ∧
      [fixed, isolated, hlp].all fun shares => Debt.ofShares nad shares index < 2 ^ 64
    if slots = 0 then .unknown
    -- Without debt the indexes start over and the rate waits.
    else if fixed + isolated + hlp = 0 then
      values [nad, 0, previous / nad, previous % nad, 0, 0, 0, 0, 0, 0, carry, 0]
    else within 128 valid [next.1, next.2, rate.1 / nad, rate.1 % nad, step.1, step.2, publicDue, growth hlp,
      unpaid, publicDue + growth hlp - unpaid, second.2, publicDue]
  -- The same with every check, and with the search for the slots that fit.
  | "accrue_part", [lowSignal, highSignal, lowUse, highUse, h, previous, known, signal, use, slots, markup,
      index, remainder, fixed, isolated, hlp, protocol, fraction, carry] =>
    let terms : Accrual.Terms := ⟨⟨lowSignal, highSignal, lowUse, highUse, h⟩, markup, [fixed, isolated, hlp],
      nad, nad * 31536000000, 10000⟩
    if slots = 0 ∨ fixed + isolated + hlp = 0 then .unknown
    else match Accrual.step terms (if known = 1 then some signal else none) use
        ⟨previous, index, remainder, protocol, fraction⟩ slots with
    | .err => .err
    | .panic => .panic
    | .ok (s, covered) =>
      let growth := fun shares => Debt.ofShares nad shares s.index - Debt.ofShares nad shares index
      let publicDue := growth fixed + growth isolated
      let first := credited (growth hlp) markup carry
      let second := credited publicDue markup first.2
      let unpaid := first.1 + second.1
      values [covered, s.index, s.remainder, s.rate / nad, s.rate % nad, s.protocolIndex, s.protocolFraction,
        publicDue, growth hlp, unpaid, publicDue + growth hlp - unpaid, second.2, publicDue]
  | _, _ => .unknown

def marginLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "crowding", [exposure, reference] =>
    within 128 (0 < reference) [Margin.crowding nad exposure reference]
  | "equity_potential", [exposure, reference] =>
    within 128 (0 < reference) [Margin.potential nad exposure reference]
  | "ceil_div", [a, b] => within 128 (0 < b ∧ a + b - 1 < 2 ^ 128) [cdiv a b]
  | _, reference :: first :: second :: low :: middle :: high :: buffer :: c :: rest =>
    let t : Margin.Terms := ⟨reference, first, second, low, middle, high, buffer⟩
    match name, rest with
    | "weighted", [] => within 128 t.Valid [t.weighted c]
    | "maintenance", [] => within 16 (t.Valid ∧ 0 < c) [t.maintenance c]
    | "own_equity", [] => within 128 t.Valid [t.ownEquity nad c]
    | "initial", [equity] =>
      within 16 (t.Valid ∧ 0 < c ∧ cdiv (equity * 10000) (c * nad) < 10000) [t.initial nad equity c]
    | _, _ => .unknown
  | _, _ => .unknown

/-! ## Revenue and tranches -/

/-- Slots per day. -/
def day : ℕ := 86400000 / 200

def revenueLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "bps_share", [amount, bps, carry] =>
    let out := Revenue.bpsShare amount bps carry
    values [out.2, out.1]
  | "auction", [sold, payment, daily, last, streamed, carry, amount, current, bps] =>
    let stream := daily * (current - last) + streamed
    let sale := Revenue.sale sold payment (stream / day) amount
    let staking := Revenue.bpsShare sale.price bps carry
    if 0 < amount ∧ 0 < sold ∧ 0 < payment ∧ last ≤ current ∧ streamed < day ∧ carry < 10000 ∧
        amount < sold + stream / day ∧ sale.price < 2 ^ 64 then
      values [sale.price, staking.1, sale.price - staking.1, sale.nextSold, sale.nextPayment, stream % day, staking.2]
    else .reject
  | _, _ => .unknown

def trancheLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "absorb_loss", [total, junior, receipts, excess, value, loss] =>
    let next := (Shares.Capital.mk value total junior excess).absorb loss
    let before := if total = 0 then 0 else value * junior / total
    if junior ≤ total ∧ (junior = 0 ∨ 0 < receipts) ∧ loss ≤ value ∧ (0 < total ∨ loss ≤ excess) then
      values [next.total, next.junior, next.excess, total - next.total, before, loss - before]
    else .reject
  | "junior_enter", [total, junior, receipts, shares] =>
    let out := (Shares.Pool.mk junior receipts).enter shares
    within 64 (0 < shares ∧ shares + junior ≤ total ∧ 0 < junior ∧ 0 < out) [out, junior + shares, receipts + out]
  | "junior_exit", [junior, receipts, leaving] =>
    let out := (Shares.Pool.mk junior receipts).exit leaving
    within 64 (0 < leaving ∧ 0 < junior ∧ leaving ≤ receipts) [out, junior - out, receipts - leaving]
  | "exit_request", [backing, receipts, permanent, queued, leaving] =>
    match (Junior.Tranche.mk backing receipts permanent queued).request leaving with
    | some t => values [Junior.exitFee leaving, leaving - Junior.exitFee leaving, t.permanent, t.queued]
    | none => .reject
  | "junior_first_entry", [entering, total] =>
    match Junior.Tranche.opened entering with
    | some (out, t) => within 64 (entering ≤ total) [out, t.backing, t.receipts, t.permanent]
    | none => .reject
  | "seed_entry", [backing, receipts, permanent, queued, shares, total] =>
    let t := Junior.Tranche.mk backing receipts permanent queued
    let (padding, next) := t.seed shares
    within 64 (0 < shares ∧ backing + shares ≤ total ∧ (receipts = 0 ∨ 0 < backing) ∧
        t.receipts + padding < next.receipts)
      [next.receipts - receipts, next.backing, next.receipts, next.permanent, padding]
  | "archivable", [backing, receipts, padding, total] =>
    values [flag (Junior.archivable ⟨backing, receipts, 0, 0⟩ padding total)]
  | "junior_burn", [backing, receipts, permanent, queued, live] =>
    match (Junior.Tranche.mk backing receipts permanent queued).reconcile live with
    | some t => values [t.permanent]
    | none => .reject
  | "restriction", [counted, since, active, slot, later] =>
    let c := Junior.Clock.mk counted since
    values [c.total slot, (c.sync (active == 1) slot).total later]
  | "exit_converts", [ready, expires, clock, restricted] =>
    if Junior.converts ready expires clock restricted then
      match (Junior.Tranche.mk 9 9 0 4).convert 4 with
      | some (paid, _) => values [paid]
      | none => .reject
    else .reject
  | "credit_loss", [mark, base, quote, reserveBase, reserveQuote, side, loss, total, junior, excess] =>
    let next := Junior.creditLoss Price.priceScale ⟨base, quote⟩ mark reserveBase reserveQuote (side == 0) loss total
      junior excess
    -- Nothing to take from an empty tranche.
    if loss = 0 ∨ junior = 0 then values [total, junior, excess] else values [next.total, next.junior, next.excess]
  | "rate_inputs", [mark, base, quote, reserveBase, reserveQuote, supply, junior,
      b, isolatedBase, fundingBase, indexBase, cashBase, q, isolatedQuote, fundingQuote, indexQuote, cashQuote] =>
    let b := Junior.Owed.mk b isolatedBase fundingBase indexBase cashBase
    let q := Junior.Owed.mk q isolatedQuote fundingQuote indexQuote cashQuote
    let read := fun d : Junior.Owed =>
      let p := Deposit.Pool.mk reserveBase reserveQuote supply
      let s := Junior.signal nad Price.priceScale (2 ^ 128) ⟨base, quote⟩ mark p junior b q d
      [(s.map toString).getD "none", toString (d.utilization nad)]
    .value (read b ++ read q)
  | _, _ => .unknown

/-! ## Liquidity -/

def depositLine (name : String) (input : List ℤ) : Reply :=
  let S := Price.priceScale
  match name, input with
  | "carve_out", [offset, live, reserve, shares, supply, before, after] =>
    let n := Int.toNat
    if before = 0 then .reject
    else .value [toString (Deposit.carve offset (n live) (n reserve) (n shares) (n supply) (n before) (n after))]
  | _, _ =>
    match name, input.map Int.toNat with
    | "first_deposit", [kind, price, base, quote, b, q] =>
      let launch : Deposit.Launch := if kind = 0 then .bootstrap price else if kind = 1 then .oracle price else .free
      match launch.start S ⟨base, quote⟩ b q with
      | none => .reject
      | some r =>
        let seed := r.minted - 1000 - r.shares
        let (_, t) := (Junior.Tranche.mk 0 0 0 0).seed seed
        within 64 true [r.base, r.quote, r.shares, r.minted, t.backing, t.receipts, t.permanent]
    | "deposit", [price, unitBase, unitQuote, base, quote, supply, waitingBase, waitingQuote, b, q] =>
      if price = 0 ∧ (waitingBase ≠ 0 ∨ waitingQuote ≠ 0) then .reject else
      let p := Deposit.Pool.mk base quote supply
      match p.add (Deposit.waiting S ⟨unitBase, unitQuote⟩ price p waitingBase waitingQuote) b q with
      | none => .reject
      | some r => within 64 true [r.base, r.quote, r.shares, supply + r.minted, base + r.base, quote + r.quote]
    | "withdraw_liquidity_v2", [base, quote, supply, shares, cashBase, cashQuote, baseCredit, quoteCredit] =>
      let next := (Deposit.Pool.mk base quote supply).remove shares
      let (outBase, outQuote) := (base - next.base, quote - next.quote)
      if 0 < shares ∧ shares ≤ supply ∧ outBase ≤ cashBase ∧ outQuote ≤ cashQuote ∧
          (next.supply ≠ 0 ∨ (next.base + baseCredit = 0 ∧ next.quote + quoteCredit = 0)) then
        values [outBase, outQuote, next.supply, next.base, next.quote]
      else .reject
    | "seed_compound_v2", [price, unitBase, unitQuote, base, quote, supply, waitingBase, waitingQuote, b, q,
        backing, receipts, permanent, generation, average, initialized] =>
      if price = 0 ∧ (waitingBase ≠ 0 ∨ waitingQuote ≠ 0) then .reject else
      let p := Deposit.Pool.mk base quote supply
      match p.add (Deposit.waiting S ⟨unitBase, unitQuote⟩ price p waitingBase waitingQuote) b q with
      | none => .reject
      | some r =>
        let (padding, t) := (Junior.Tranche.mk backing receipts permanent 0).seed r.shares
        let opens := receipts = 0 ∧ 0 < generation
        let near := cdiv (max price average * nad) (min price average) ≤ nad + 100000
        within 64 ((0 < backing ∨ receipts = 0) ∧ (opens → 1000 < r.shares) ∧ receipts + padding < t.receipts ∧
            (initialized = 0 ∨ (initialized = 1 ∧ 0 < average ∧ 0 < price ∧ near)))
          [r.base, r.quote, r.shares, supply + r.minted, b - r.base, q - r.quote, t.backing, t.receipts, t.permanent]
    | "archive_residual", [spot, average, bps, base, quote, supply, cashBase, cashQuote, backing, receipts,
        restBase, restQuote] =>
      let t := Junior.Tranche.mk backing receipts 0 0
      let (p, b, q) := Junior.archive ⟨base, quote, supply⟩ t restBase restQuote
      if Junior.archivable t 0 supply ∧ Junior.close spot average bps ∧ 0 < backing ∧ base - p.base ≤ cashBase ∧
          quote - p.quote ≤ cashQuote then
        values [p.supply, p.base, b.1, b.2, p.quote, q.1, q.2]
      else .reject
    | "direct_burn", [supply, live, junior, before] =>
      let out := Deposit.forfeited supply live junior before
      values [out, out]
    | _, _ => .unknown

/-! ## Closing a vault -/

def terminalLine (name : String) (input : List ℕ) : Reply :=
  -- The held target atoms are valued, in a `u64`, only when the borrowed ones fall short.
  let fits (unitTarget unitBorrowed price heldTarget heldBorrowed shortfall : ℕ) :=
    decide (shortfall ≤ heldBorrowed ∨ Terminal.mark unitTarget unitBorrowed price heldTarget < 2 ^ 64)
  match name, input with
  | "held_interest", [unitTarget, unitBorrowed, price, heldTarget, heldBorrowed, shortfall] =>
    let use := Terminal.plan unitTarget unitBorrowed price heldTarget heldBorrowed shortfall
    within 64 (fits unitTarget unitBorrowed price heldTarget heldBorrowed shortfall)
      [use.target, use.borrowed, use.value]
  | "terminal_close", [unitTarget, unitBorrowed, price, debt, principal, target, borrowed, sale, heldTarget,
      heldBorrowed, cash, rate, live, receipts, toProtocol, protocolLost, cashTarget] =>
    let v := Terminal.Vault.mk unitTarget unitBorrowed debt principal target borrowed heldTarget heldBorrowed
    let c := Terminal.close v price sale cash rate
    let own := Terminal.credit c.back.1 live receipts (cash - c.bounty - toProtocol)
    let other := Terminal.credit c.back.2 live receipts cashTarget
    within 64 (fits unitTarget unitBorrowed price heldTarget heldBorrowed (debt - (borrowed + sale)))
      [c.use.target, c.use.borrowed, c.use.value, c.loss.interestPaid, c.loss.interestLost, c.bounty,
        c.lost - protocolLost, own.1, other.1, own.2, other.2]
  | "terminal_survivor", [oldWipe, newWipe, fitsBook, cash, reserve, closed, supply, remaining,
      unit, left, shares, leg, frozen, exempt, anchor] =>
    if supply = 0 || closed > supply || left != supply - closed || shares > left || unit = 0 ||
       [oldWipe, newWipe, fitsBook, frozen, anchor].any (· > 1) then .reject
    else values (Survivor.expected (oldWipe == 1) (newWipe == 1) (fitsBook == 1) cash reserve closed supply
      ⟨remaining, unit, left, shares, leg, frozen == 1⟩ exempt anchor)
  | "terminal_flash", [unitTarget, unitBorrowed, price, debt, principal, borrowed, credit, heldTarget, heldBorrowed,
      cash, live, receipts, toProtocol] =>
    if borrowed > debt + cash then .reject else
    let use := Terminal.plan unitTarget unitBorrowed price heldTarget heldBorrowed (debt - (borrowed + credit))
    let loss := Terminal.Loss.of principal debt (borrowed + credit + use.value)
    let own := Terminal.credit loss.surplus live receipts (cash + credit - toProtocol)
    within 64 (fits unitTarget unitBorrowed price heldTarget heldBorrowed (debt - (borrowed + credit)))
      [loss.principalPaid, loss.interestPaid, loss.principalLost, loss.interestLost, loss.surplus, own.1, own.2]
  | "wind_down_remainder", [borrowed, target, sale, remainder] =>
    if remainder = 0 then values [0, 0]
    else if borrowed + sale < remainder then .reject
    else pair (Terminal.returned borrowed target sale (borrowed + sale - remainder))
  | "surplus_credit", [amount, live, receipts, cash] =>
    if amount = 0 then values [0, 0]
    else if receipts = 0 then .reject
    else pair (Terminal.credit amount live receipts cash)
  | "recovery_settled",
      [isolated, shares, principal, index, held, owed, burned, collateral, debit, recovery, exposure,
       x, y, supply, b, q, byLeg, qx, mask, xp, xn, yp, yn] =>
    if !LossInputs.inventory x y supply b q byLeg qx mask xp xn yp yn then .reject else
    let debt := Debt.reduction nad shares index burned
    let position := Debt.ofShares nad held index
    let rest := Debt.ofShares nad (held - burned) index
    let removed := if isolated = 0 then Debt.principalFor owed held owed held burned
      else if burned = held then owed else Debt.principalPaid (position - rest) position (min owed position)
    let l := Terminal.Loss.of removed debt recovery
    values [l.principalPaid, l.interestPaid, l.principalLost, l.interestLost, held - burned, owed - removed,
      collateral - debit, shares - burned, principal - removed, if isolated = 1 then exposure - debit else exposure]
  | "write_off_exempt", [old, before, after] => values [Terminal.exempt old before after]
  | "vault_checkpoint", [shares, receipts, slot, low, seen, carry, waiting, index, rest, global, now] =>
    let v := SlotFees.Vault.mk shares receipts slot low seen carry waiting index rest
    let eligible := v.eligible now
    let w := v.checkpoint global eligible now
    -- Everything earned passes through a `u64`.
    let earned := (Growth.accrue eligible (global - seen) carry).1
    if waiting + earned < 2 ^ 64 ∧ w.index < 2 ^ 128 then
      values [eligible, w.slot, w.low, w.seen, w.carry, w.waiting, w.index, w.rest]
    else .reject
  | _, _ => .unknown

/-- The shares and the book of `apply_compounded_tranche_fee`, whose ordinary reserves are in book
coordinates. The answer is in trading coordinates, a fixed distance away. -/
def compoundLine (name : String) (input : List ℕ) : Reply :=
  match input with
  | total :: junior :: baseShares :: quoteShares :: amount :: frozen :: asset :: baseDecimals :: quoteDecimals ::
      price :: base :: quote :: baseEquity :: quoteEquity :: ordinaryBase :: ordinaryQuote :: rest =>
    let decimals := if asset = 0 then baseDecimals else quoteDecimals
    let unit := 10 ^ (max 12 (max baseDecimals quoteDecimals) - decimals)
    let shares : Compound.Shares :=
      ⟨total, junior, if frozen % 2 = 1 then 0 else baseShares, if 2 ≤ frozen then 0 else quoteShares⟩
    let book : Compound.Book := ⟨base, quote, baseEquity, quoteEquity⟩
    let credit := fun fee senior shares => Compound.credit Price.priceScale price (asset == 0) fee senior shares book
    let out := fun (k : Compound.Book) =>
      [ordinaryBase + k.base - base, ordinaryQuote + k.quote - quote, k.baseEquity, k.quoteEquity]
    match name, rest with
    | "compound_plain", [] =>
      match credit (amount * unit) (amount * unit) { shares with junior := 0 } with
      | some k => values (out k)
      | none => .reject
    | "compound", [claimable, fraction, bps, carry] =>
      let part := Revenue.bpsShare amount bps (Revenue.bpsShare claimable bps carry).2
      let seed := if junior = 0 then part.1 else 0
      let (fee, senior) := ((amount - seed) * unit, (amount - part.1) * unit)
      match credit fee senior shares with
      | some k =>
        match Compound.settle (2 ^ 64) Price.priceScale price (asset == 0) fee senior shares fraction book k with
        | some r =>
          if r.1 + shares.staticSenior < 2 ^ 64 then values (out k ++ [r.1, part.2, r.2, seed]) else .reject
        | none => .reject
      | none => .reject
    | _, _ => .unknown
  | _ => .unknown

def referralLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "referral", [revenue, share, earned, atoms, fraction] =>
    let (paid, carry) := Referral.pay (2 ^ 64) 10000 revenue share earned ⟨atoms, fraction⟩
    within 128 (share ≤ 10000) [paid, carry.atoms, carry.fraction]
  | "referral_issue", [held, issued, index, start, extra] =>
    let b := (Referral.Basis.mk start extra).issue held issued index
    within 128 (issued = 0 ∨ held = 0 ∨ start ≤ index) [b.index, b.extra]
  | "referral_realize", [burned, index, start, extra] =>
    let (earned, b) := (Referral.Basis.mk start extra).realize burned index
    within 128 (start ≤ index) [earned, b.index, b.extra]
  | _, _ => .unknown

def limitLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "limit_drain", [filled, remainder, limit, slots] =>
    let s := Bucket.decay 86400000 limit (slots * 200) ⟨filled, remainder⟩
    values [s.filled, s.remainder]
  | "limit_left", [filled, remainder, limit, slots] =>
    values [Bucket.remaining 86400000 limit (slots * 200) ⟨filled, remainder⟩]
  | "limit_borrow", [filled, remainder, limit, slots, amount] =>
    match Bucket.borrow 86400000 limit (slots * 200) amount ⟨filled, remainder⟩ with
    | some s => values [s.filled, s.remainder]
    | none => .reject
  | "limit_repay", [filled, remainder, amount] =>
    let s := Bucket.repay amount ⟨filled, remainder⟩
    values [s.filled, s.remainder]
  | _, _ => .unknown

/-! ## The oracle curve -/

/-- `i128::MAX`, which stands for no upper limit. -/
def unlimited : ℤ := 2 ^ 127 - 1

def storedOut (S : Oracle.Stored) : List String :=
  ([S.lambda, S.logReference, S.logCap, S.low, S.high, S.maxH].flatMap ends) ++
    (S.layers.flatMap fun L => [L.weight, L.lower, L.upper, L.logLower, L.logUpper].flatMap ends) ++
    S.bands.flatMap fun B =>
      [B.left, B.right, B.rLeft, B.rRight.getD (point unlimited), B.a, B.b, B.d].flatMap ends

def curveLine (s : State) (input : List ℤ) : State × Reply :=
  match input.map Int.toNat with
  | tail :: concentrated :: reference :: center :: lambda :: cap :: highs =>
    match Oracle.Stored.configure tail concentrated highs reference center lambda cap with
    | some S =>
      let s := if S.Separated then s else note s "curves whose cuts are not separated"
      ({ s with stored := some S, center := center, cache := [] }, .value (storedOut S))
    | none => ({ s with stored := none }, .reject)
  | _ => (s, .unknown)

/-- Records which conditions of the certificate theorem a successful call meets. -/
def conditions (s : State) (S : Oracle.Stored) (z w : Oracle.Reserves) (o : Oracle.Stored.Outcome) : State :=
  let range := Oracle.Stored.rangeCheck s.center z && Oracle.Stored.rangeCheck s.center w
  let cells := o.seen.all S.cellCheck
  let s := note s "certificates"
  let s := if o.seen.isEmpty then s else note s "certificates that integrated new cells"
  let s := note s "cells whose region was selected" o.seen.length
  let s := if o.dropped then note s "certificates with a dropped band" else s
  let s := if range then s else note s "certificates outside the price range"
  let s := note s "cells one unit wide" (o.seen.countP fun x => x.2 < x.1 + 2)
  let s := note s "cells with an inconclusive price branch"
    (o.seen.countP fun x => !S.settledCheck (Oracle.mid x.1 x.2))
  if !o.dropped && range && cells then note s "certificates that meet every condition" else s

def deltaLine (s : State) (S : Oracle.Stored) (z w : Oracle.Reserves) : State × Reply :=
  -- I::ratio uses signed Q56 interval endpoints. Equal points return before division.
  if z ≠ w ∧ (z.1 = 0 ∨ cdiv (w.1 * 2 ^ 56) z.1 ≥ 2 ^ 127) then ({ s with stored := none }, .reject) else
  match S.deltaBounds s.center z w s.cache with
  | some o => (conditions { s with cache := o.cache } S z w o, .value (ends o.delta))
  | none => ({ s with stored := none }, .reject)

/-- The recorder's candidates are assertions about the trace, never search inputs. -/
def solveLine (s : State) (S : Oracle.Stored) (z : Oracle.Reserves) (input : ℕ) (base : Bool) (required : ℤ)
    (quantum : ℕ) (tried : List ℕ) : State × Reply :=
  match Oracle.Search.solve S s.center z input quantum base required with
  | none => (s, .reject)
  | some d =>
    if d.tried != tried then (s, .unknown) else
    match d.accepted with
    | none => (s, .reject)
    | some r =>
      let met := Oracle.Stored.rangeCheck s.center z && S.acceptable s.center required z r.path Interval.zero []
      (if met then note s "solver walks that meet every condition" else s,
        .value [toString r.out, toString r.endpoint.1, toString r.endpoint.2, toString r.excess])

def taylorOut (r : Option (Interval × Oracle.Cell)) : Reply :=
  ofOption <| r.map fun (v, c) =>
    ends v ++ toString c.density :: (List.range (c.order + 1)).flatMap fun k => ends (c.q k)

def oracleLine (s : State) (S : Oracle.Stored) (name : String) (input : List ℤ) : State × Reply :=
  match name, input with
  | "coordinate", [x, y] => (s, ofOption ((S.coordinate s.center (x.toNat, y.toNat)).map fun t => ends t.1))
  | "price", [l, r] => (s, ofOption ((S.priceAt s.center ⟨l, r⟩).map ends))
  | "primitive", [l, r] => (s, ofOption ((S.primitive ⟨l, r⟩).map ends))
  | "taylor", [l, r, order] => (s, taylorOut (S.taylor l r order.toNat))
  | "analytic", [l, r] => (s, ofOption (some (((S.analytic l r).map ends).getD ["none"])))
  | "delta", [x0, y0, x1, y1] => deltaLine s S (x0.toNat, y0.toNat) (x1.toNat, y1.toNat)
  | "solve", x :: y :: input :: base :: required :: quantum :: tried =>
    solveLine s S (x.toNat, y.toNat) input.toNat (base = 1) required quantum.toNat (tried.map Int.toNat)
  | "mark", [x, y] => (s, match S.priceBounds s.center (x.toNat, y.toNat) with
    | some (b, _) => within 128 true [b.1, b.2, Oracle.spotOf b]
    | none => .reject)
  | "past_mark", [x, y, reference] => (s, match S.pastPrice s.center (x.toNat, y.toNat) reference.toNat with
    | some (p, _) => within 128 true [Oracle.midway p]
    | none => .reject)
  | "point_at", [x, y, price] => match S.pointAt s.center (x.toNat, y.toNat) price.toNat [] with
    | some o =>
      let met := o.sure && Oracle.Stored.rangeCheck s.center (x.toNat, y.toNat) && o.seen.all S.cellCheck
      (if met then note s "points at a price that meet every condition" else s, within 128 true [o.point.1, o.point.2])
    | none => (s, .reject)
  | _, _ => (s, .unknown)

/-! ## The comparison -/

/-- The start of a rebuild line (`rebuild_inputs` in `hlp.rs`), and the numbers after it. -/
def rebuildStart : List ℕ → Option (Settlement.Start × List ℕ)
  | ownBase :: ownQuote :: baseEquity :: quoteEquity :: supply :: baseUnit :: quoteUnit :: baseIndex :: quoteIndex ::
      price :: baseReceipts :: basePrincipal :: quoteReceipts :: quotePrincipal :: mask ::
      bs :: bds :: bp :: bl :: qs :: qds :: qp :: ql :: rest =>
    some (⟨nad, ownBase, ownQuote, baseEquity, quoteEquity, supply, baseUnit, quoteUnit, baseIndex, quoteIndex, price,
      baseReceipts, basePrincipal, quoteReceipts, quotePrincipal, mask % 2 = 1, mask / 2 % 2 = 1,
      ⟨bs, bds, bp, bl⟩, ⟨qs, qds, qp, ql⟩⟩, rest)
  | _ => none

/-- What a rebuild installs, from the pool's own tokens `own` in atoms, if the program's checks and its
integer widths allow it. -/
def rebuildOut (t : Settlement.Start) (own : ℤ × ℤ) : Reply :=
  let (b, q, r) := (t.base, t.quote, t.reserves own)
  let active (frozen : Bool) (equity index : ℕ) := frozen || equity = 0 || decide (nad ≤ index)
  let fits := [b.shares, q.shares, b.debt, q.debt, b.leftover, q.leftover].all (· < 2 ^ 64) &&
    decide (0 ≤ own.1 - b.leftover ∧ 0 ≤ own.2 - q.leftover ∧ 0 ≤ own.1 ∧ 0 ≤ own.2 ∧ r.1 < 2 ^ 64 ∧ r.2 < 2 ^ 64)
  let checks := decide (0 < t.supply) && active t.baseFrozen t.baseEquity t.quoteIndex &&
    active t.quoteFrozen t.quoteEquity t.baseIndex &&
    (decide (0 < t.ownBase ∧ 0 < t.ownQuote) || (b.shares = 0 && q.shares = 0 && t.baseEquity = 0 && t.quoteEquity = 0))
  if fits && checks then
    values [b.shares, q.shares, b.debtShares, b.debt, q.debtShares, q.debt, b.leftover, q.leftover, r.1.toNat,
      r.2.toNat]
  else .reject

/-- Recompute the begin contract, then settle against a second, possibly traded, snapshot.
Only risk observations, transfer terms and market state are supplied, never the answer
of the quote, the end equities, ordinary books, ownership or the rebuild plan. -/
def rescueSettlement : List ℕ → Reply
  | claim :: borrowed :: shares :: index :: exempt :: rounding :: live :: frozen :: atom :: pay :: reference :: spot ::
     cash :: protocol :: rate :: cap :: nextRate :: nextCap :: direction :: b :: q :: supply :: bi :: qi :: mark :: mask ::
     bs :: bd :: bp :: bl :: bh :: bpr :: qs :: qd :: qp :: ql :: qh :: qpr :: [] =>
    let least := max (protocol - cash) frozen
    let rescue := Recovery.Rescue.mk claim borrowed (Debt.ofShares nad shares index)
      exempt rounding live (frozen = 1) atom pay reference (max reference spot) least
    let fee : Fees := ⟨⟨rate, cap⟩, ⟨nextRate, nextCap⟩⟩
    if direction > 1 ∨ frozen > 1 ∨ mask > 3 ∨ atom = 0 ∨ pay = 0 then .unknown else
    match rescue.quote fee fee with
    | some [debit, received, gross, credit, discount, nav, resumed] =>
      let base := direction == 1
      let (bu, qu) := if base then (atom, pay) else (pay, atom)
      let bf := !base && mask % 2 == 1
      let qf := base && mask / 2 == 1
      let fb := if qf then ql * bu else 0
      let fq := if bf then bl * qu else 0
      let r : Hedge.Recorded := ⟨b, q, supply, if bf then 0 else bs, if qf then 0 else qs,
        if qf then 0 else Debt.ofShares nad qd bi * bu,
        if bf then 0 else Debt.ofShares nad bd qi * qu⟩
      let removed := debit * atom
      let paid := credit * pay
      let e := RescueBook.settle (r.ownBase mark - fb) (r.ownQuote mark - fq)
        (r.baseEquity mark).toNat (r.quoteEquity mark).toNat resumed removed paid base
      let (bb, qb) := (e.baseBook.toNat, e.quoteBook.toNat)
      let t : Settlement.Start := ⟨nad, bb + fb, qb + fq, e.baseEquity, e.quoteEquity,
        supply - r.baseShares - r.quoteShares, bu, qu, bi, qi, mark, bh, bpr, qh, qpr, bf, qf,
        ⟨bs, bd, bp, bl⟩, ⟨qs, qd, qp, ql⟩⟩
      let own := t.ownAfterTrade bb qb
      if e.baseBook < 0 ∨ e.quoteBook < 0 ∨ resumed = 0 ∨ r.baseEquity mark < 0 ∨
          r.quoteEquity mark < 0 ∨ r.baseShares + r.quoteShares > supply then .err else
      match rebuildOut t (own.1, own.2) with
      | .value out =>
        let checks := [debit, received, gross, credit, discount, nav, resumed, removed, paid,
          e.baseEquity, e.quoteEquity, bb, qb, t.ownBase, t.ownQuote]
        .value (checks.map toString ++ out)
      | other => other
    | _ => .err
  | _ => .unknown

/-- The hedge around a state as the recorder writes it: the pool and its debts, the covers, the point,
and the point once anchored and traded. -/
def hedgeLine (name : String) (input : List ℤ) : Reply :=
  match name, input with
  | "ownership", [base, quote, baseEquity, quoteEquity, shares] =>
    let s : Hedge.Book := ⟨base.toNat, quote.toNat, baseEquity.toNat, quoteEquity.toNat⟩
    let n := shares.toNat
    within 64 true [s.baseShares n, s.quoteShares n, s.supply n]
  | "inventory", [base, quote, supply, baseShares, quoteShares, quoteDebt, baseDebt] =>
    let r := Hedge.fromInventory base.toNat quote.toNat supply.toNat baseShares.toNat quoteShares.toNat
      quoteDebt.toNat baseDebt.toNat
    if 0 < r.base ∧ 0 < r.quote then
      .value [toString r.base, toString r.quote, toString r.baseEquity, toString r.quoteEquity]
    else .reject
  -- A trade's rebuild of both vaults (`settled`), the rebuild around the reserves the pool holds (`rebuilt`), and
  -- a rescue's (`rescue_settled`): `rebuild_inputs` in `hlp.rs`, then what each reads its own tokens from.
  | "settled", input =>
    match rebuildStart (input.map Int.toNat) with
    | some (t, [bookBase, bookQuote]) =>
      let own := t.ownAfterTrade bookBase bookQuote
      rebuildOut t (own.1, own.2)
    | _ => .unknown
  | "rebuilt", input =>
    match rebuildStart (input.map Int.toNat) with
    | some (t, [curveBase, curveQuote, oldBaseLive, oldQuoteLive]) =>
      rebuildOut t (t.ownInPlace curveBase curveQuote oldBaseLive oldQuoteLive)
    | _ => .unknown
  | "rescue_settled_v2", input =>
    if input.any (· < 0) then .unknown else rescueSettlement (input.map Int.toNat)
  -- How a trade finds the pool, from what is on record. Debts are in atoms, their principal included.
  | "start_state", [base, quote, supply, baseShares, quoteShares, baseAtom, quoteAtom, baseLeg, quoteLeg, baseOwed,
      quoteOwed, basePrincipal, quotePrincipal, mask, frozenBase, frozenQuote, restBase, restQuote, anchored, carry,
      amplification, core, fade, center, tail, layers] =>
    let frozen := (mask.toNat % 2 = 1, mask.toNat / 2 % 2 = 1)
    let r := Hedge.fromInventory base.toNat quote.toNat supply.toNat baseShares.toNat quoteShares.toNat
      (quoteLeg * quoteAtom).toNat (baseLeg * baseAtom).toNat
    let held := (r.base + frozenBase + (if frozen.1 then r.baseEquity else 0),
      r.quote + frozenQuote + (if frozen.2 then r.quoteEquity else 0))
    let point := (held.1 + restBase, held.2 + restQuote)
    let g := cached ⟨amplification.toNat, core.toNat, fade.toNat⟩ center.toNat tail.toNat layers.toNat
    let spot := match g.effective (g.region point.1.toNat) point.1.toNat point.2.toNat with
      | some (a, b) => b * 10 ^ 18 / a
      | none => 0
    let R : Hedge.Recorded := { base := base.toNat, quote := quote.toNat, supply := supply.toNat
                                baseShares := if frozen.1 then 0 else baseShares.toNat
                                quoteShares := if frozen.2 then 0 else quoteShares.toNat
                                baseDebt := if frozen.2 then 0 else (baseOwed * baseAtom).toNat
                                quoteDebt := if frozen.1 then 0 else (quoteOwed * quoteAtom).toNat }
    let e := (R.baseEquity spot, R.quoteEquity spot)
    let debt := (if frozen.2 then baseLeg * baseAtom else baseOwed * baseAtom,
      if frozen.1 then quoteLeg * quoteAtom else quoteOwed * quoteAtom)
    -- Interest due, and what of it the trade leaves in the debts.
    let due := (if frozen.2 then 0 else (baseOwed - basePrincipal).toNat,
      if frozen.1 then 0 else (quoteOwed - quotePrincipal).toNat)
    let left := if carry = 1 then (due.1 * baseAtom.toNat, due.2 * quoteAtom.toNat) else (0, 0)
    let cover := if carry = 1 then (Hedge.baseCover left.2 spot, Hedge.quoteCover left.1 spot) else (0, 0)
    let s : Hedge.State :=
      { base := point.1.toNat, quote := point.2.toNat
        baseBook := base - point.1 - e.1 - debt.1 - cover.1, quoteBook := quote - point.2 - e.2 - debt.2 - cover.2
        baseEquity := e.1.toNat, quoteEquity := e.2.toNat
        baseCover := cover.1, quoteCover := cover.2, baseCarry := left.1, quoteCarry := left.2
        baseLeg := if frozen.2 then some debt.1.toNat else none
        quoteLeg := if frozen.1 then some debt.2.toNat else none
        baseShift := frozenBase + restBase, quoteShift := frozenQuote + restQuote }
    let moved := due ≠ (0, 0) ∨ carry = 1 ∨ anchored = 1 ∨ restBase ≠ 0 ∨ restQuote ≠ 0
    let bare : Hedge.State := { s with baseShift := frozenBase, quoteShift := frozenQuote }
    let unpriced := decide (bare.pointBase ≤ 0) || decide (bare.pointQuote ≤ 0)
    if r.base ≤ 0 ∨ r.quote ≤ 0 ∨ held.1 ≤ 0 ∨ held.2 ≤ 0 ∨ point.1 ≤ 0 ∨ point.2 ≤ 0 ∨ e.1 < 0 ∨ e.2 < 0 ∨
        s.ownBase < 0 ∨ s.ownQuote < 0 then .reject
    else if moved ∧ (s.book.base = 0 ∨ s.book.quote = 0 ∨ unpriced) then .reject
    else
      let t := if moved then s.anchor frozenBase frozenQuote else s
      .value ([point.1, point.2, e.1, e.2, debt.1, debt.2, (cover.1 : ℤ), (cover.2 : ℤ), t.baseBook, t.quoteBook,
        t.baseShift - frozenBase, t.quoteShift - frozenQuote].map toString)
  | "hedge", [base, quote, baseBook, quoteBook, baseEquity, quoteEquity, baseAtom, quoteAtom, baseCarry,
      quoteCarry, mask, baseLeg, quoteLeg, frozenBase, frozenQuote, pricingBase, pricingQuote, price] =>
    let carry := (baseCarry.toNat * baseAtom.toNat, quoteCarry.toNat * quoteAtom.toNat)
    let frozen := (mask.toNat % 2 = 1, mask.toNat / 2 % 2 = 1)
    -- The covers of the carried interest, rounded up at the mark.
    let baseCover := if frozen.1 then 0 else cdiv (carry.2 * 10 ^ 18) price.toNat
    let quoteCover := if frozen.2 then 0 else cdiv (carry.1 * price.toNat) (10 ^ 18)
    let s : Hedge.State :=
      { base := base.toNat, quote := quote.toNat
        baseBook := baseBook - baseCover, quoteBook := quoteBook - quoteCover
        baseEquity := baseEquity.toNat, quoteEquity := quoteEquity.toNat
        baseCover, quoteCover, baseCarry := carry.1, quoteCarry := carry.2
        baseLeg := if frozen.2 then some baseLeg.toNat else none
        quoteLeg := if frozen.1 then some quoteLeg.toNat else none
        baseShift := frozenBase + pricingBase, quoteShift := frozenQuote + pricingQuote }
    let traded : Hedge.State := { s with base := s.base + s.base / 3, quote := s.quote - s.quote / 4 }
    -- Reconstructing each point converts its materialized reserve totals to i128.
    let refused := fun (s : Hedge.State) => s.ownBase < 0 ∨ s.ownQuote < 0 ∨ s.book.base = 0 ∨ s.book.quote = 0 ∨
      s.totalBase ≥ 2 ^ 127 ∨ s.totalQuote ≥ 2 ^ 127
    if refused s ∨ refused traded then .reject
    else
      let point := if 0 < s.pointBase ∧ 0 < s.pointQuote then (s.pointBase, s.pointQuote) else (0, 0)
      let anchored := { traded with
        baseShift := frozenBase + (s.base - ({ s with baseShift := frozenBase } : Hedge.State).pointBase)
        quoteShift := frozenQuote + (s.quote - ({ s with quoteShift := frozenQuote } : Hedge.State).pointQuote) }
      if ({ s with baseShift := frozenBase } : Hedge.State).pointBase ≤ 0 ∨
          ({ s with quoteShift := frozenQuote } : Hedge.State).pointQuote ≤ 0 then .reject
      else .value (([s.totalBase, s.totalQuote, s.baseDebt, s.quoteDebt, baseCover, quoteCover].map toString) ++
        [point.1, point.2, anchored.pointBase, anchored.pointQuote].map toString)
  | _, _ => .unknown

/-! ## Lending -/

/-- The market and the position of a `borrow` or `withdraw` line, and what comes after them. -/
def loan : List ℕ → Option (Lending.Reading × Lending.Loan × ℕ)
  | [pool, depth, price, cap, unit, atom, index, shares, recorded, value, r, m, r', m', held, collateral,
      own, ownValue, cf, crowding, amount] =>
    some (⟨⟨pool, depth⟩, price, cap, unit, atom, index, shares, (recorded, value), ⟨⟨r, m⟩, ⟨r', m'⟩⟩⟩,
      ⟨held, collateral, (own, ownValue), cf, crowding⟩, amount)
  | _ => none

def lendingLine (name : String) (input : List ℕ) : Reply :=
  let S := Price.priceScale
  match name, input with
  | "shadow", [side, symmetric, directional, tail, layers, observed, average, admission] =>
    let price := min symmetric directional
    let T := Lending.tailAt tail layers (Lending.depthOf observed average admission)
    let c := Lending.atPrice T (side == 0) price
    if price = 0 ∨ T = 0 ∨ c.coll = 0 ∨ c.debt = 0 then .reject else values [c.coll, c.debt]
  | "daily_borrow", [depth, atom, reserve, bps] => values [min (depth / atom) reserve * bps / 10000]
  | "contribution", [debt, atoms, price, cap, unit, atom] =>
    pair (Lending.contribution S cap (debt * atom) atoms price unit)
  | "side_health", [pool, depth, price, cap, unit, existing, total, atoms, value] =>
    let h := Lending.sideHealth S cap ⟨pool, depth⟩ existing total (atoms * unit) value price
    values [h.effective, h.health, h.required, h.counted]
  | "borrow", _ =>
    match loan input with
    | none => .unknown
    | some (r, q, amount) =>
      let added := Debt.toShares nad amount r.index
      match Lending.judge nad S r q added q.collateral none with
      | none => .reject
      | some j =>
        let t := j.terms
        values [added, Debt.ofShares nad (r.shares + added) r.index - Debt.ofShares nad r.shares r.index, j.debt,
          j.recorded.1, j.recorded.2, t.maxDebt / r.atom, t.maxCf, t.cf, t.effective, j.health.health, t.crowding,
          flag (Lending.borrow nad S r q amount).isSome]
  | "withdraw", _ =>
    match loan input with
    | none => .unknown
    | some (r, q, rest) =>
      if Debt.ofShares nad q.shares r.index = 0 then values [0, 0, 0, 0, 0]
      else
        match Lending.judge nad S r q 0 rest (some q.crowding) with
        | none => .reject
        | some j =>
          let cf := min j.terms.cf q.cf
          values [j.debt, j.recorded.1, j.recorded.2, cf, Lending.limitAt r rest cf]
  | "liquidatable", [price, unit, atom, index, r, m, r', m', held, collateral, cf] =>
    let s : Liquidation.Scene := ⟨price, unit, atom, index, ⟨⟨0, 0⟩, ⟨0, 0⟩⟩, ⟨⟨r, m⟩, ⟨r', m'⟩⟩, ⟨0, 0⟩⟩
    let h := s.health nad S ⟨held, collateral, fun _ => Lending.maintenance cf⟩ held collateral
    let units := s.judged.credit collateral * unit * price / S
    values [h.value, h.debt, h.margin, flag (decide (Liquidation.eligible h.value h.debt h.margin)),
      flag (0 < h.debt ∧ (cf = 0 ∨ units * cf ≤ h.debt * atom * 10000))]
  | "flash", [price, unit, atom, index, r, m, r', m', s, n, s', n', f, k, held, collateral, kind, margin, full, most] =>
    let scene : Liquidation.Scene :=
      ⟨price, unit, atom, index, ⟨⟨r, m⟩, ⟨r', m'⟩⟩, ⟨⟨s, n⟩, ⟨s', n'⟩⟩, ⟨f, k⟩⟩
    let t : Liquidation.Target := ⟨held, collateral,
      if kind = 0 then fun _ => Lending.maintenance margin else (Margin.entry margin).maintenance⟩
    let before := scene.health nad S t held collateral
    match if full = 1 then scene.fullOffer nad S t else scene.partialOffer nad S t most with
    | none => .reject
    | some o => values [before.value, before.debt, before.margin, before.discount, o.quote.payment scene.paid,
        o.quote.repayment, o.quote.fee, o.quote.owner, o.shares, o.collateral, scene.delivery.credit o.collateral,
        o.after.value, o.after.debt, o.after.margin]
  | "flash_settled", [aggregate, index, held, principal, basis, basisShares, kind, full, burned, repayment, fee, owner,
      f, k] =>
    let debt := Debt.reduction nad aggregate index burned
    let position := Debt.ofShares nad held index
    let rest := Debt.ofShares nad (held - burned) index
    let removed := if kind = 0 then Debt.principalFor basis basisShares principal held burned
      else if burned = held then principal else Debt.principalPaid (position - rest) position (min principal position)
    match (Liquidation.Quote.mk (full == 1) repayment fee owner).settle ⟨f, k⟩ debt with
    | none => .reject
    | some s => values [debt, removed, rest, s.repayment, s.fee, s.owner, s.obligation]
  | "emergency", [value, debt, margin, output, removed, principal, worth, r, m, r', m'] =>
    let f : Fees := ⟨⟨r, m⟩, ⟨r', m'⟩⟩
    match Liquidation.emergency f output (100 * Liquidation.progress value debt margin / 10000) removed with
    | none => .reject
    | some e =>
      let principal := min principal removed
      let paid := min principal e.repayment
      let interest := min (removed - principal) (e.repayment - principal)
      values [e.reward, e.rewardDebit, e.repayment, e.fee, e.owner, f.credit e.owner, paid, interest, principal - paid,
        removed - principal - interest, removed + e.rewardDebit - worth]
  | _, _ => .unknown

/-! ## The center of the curve, and launch fees -/

/-- Recorded depth behind a share, once a curve fits. -/
def depthPerShare (p : Native.Parameters) (center supply : ℕ) (point : ℕ × ℕ) : Option ℕ :=
  (Native.rebuild p center point.1 point.2).map fun c => c.scale * nad / supply

def target (t : Center.Target) : List ℕ := [t.required, t.stop, t.cap, flag t.saturated, flag t.stale]

def centerLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "recenter", [amplification, core, fade, adjust, slot, average, spot, center, decided, depth, floor,
      required, stop, cap, saturated, stale, wanted, created, needed, short, x, y, richX, richY, bucket, supply] =>
    let p : Native.Parameters := ⟨amplification, core, fade⟩
    let view : Center.View :=
      { N := nad, adjust, layered := amplification ≠ nad, slot, average, spot
        offer := fun c => ⟨depthPerShare p c supply (x, y),
          if richX = 0 then none else depthPerShare p c supply (richX, richY)⟩ }
    let state : Center.State :=
      { center, decided, budget := ⟨depth, floor⟩, target := ⟨required, stop, cap, saturated = 1, stale = 1⟩
        pending := if wanted = 0 then none else some ⟨wanted, created, needed, short = 1⟩, bucket := bucket = 1 }
    match state.advance view with
    | none => .reject
    | some s =>
      let m := s.pending.getD ⟨0, 0, 0, false⟩
      values <| [s.center, s.decided, s.budget.depth, s.budget.floor] ++ target s.target ++
        [m.center, m.created, m.required, flag m.saturated, flag s.bucket, 1, flag s.target.retains]
  | "reshape", [amplification, core, fade, center, x, y, supply, depth, floor] =>
    match depthPerShare ⟨amplification, core, fade⟩ center supply (x, y) with
    | none => .reject
    | some d =>
      let b := (Center.Budget.mk depth floor).reshaped d
      if depth = 0 then .reject else values [b.depth, b.floor]
  | "guided_reshape", [amplification, core, fade, center, x, y, whole, ordinary, tail, layers, seenTail, seenSupply,
      observed, average, admission, last, slot, half, reference, lambda, cap] =>
    let mark := do
      let s ← Oracle.Stored.configureFor ⟨amplification, core, fade⟩ reference center lambda cap
      let bounds ← s.priceBounds center (x, y)
      pure (Oracle.spotOf bounds.1)
    if mark.getD 0 = 0 then .reject else
    match Native.rebuild ⟨amplification, core, fade⟩ center x y with
    | none => .reject
    | some c =>
      let seen : Observed.Ceiling := ⟨seenTail, seenSupply⟩
      let now := (if 0 < seenSupply then seen.reshape tail c.tail else seen).checkpoint (2 ^ 128) whole ordinary
        c.tail false
      let depth := now.depth c.tail (c.tail + c.layers)
      let weight := fun h => Observed.weight last slot h
      let before : Observed.Depths := ⟨observed, average, admission⟩
      let d := (before.rescale (seen.depth tail (tail + layers)) depth).refresh nad (weight half)
        (weight (max half (6 * 60 * 60 * 1000))) depth
      if depth = 0 then .reject else values [now.tail, now.supply, d.observed, d.average, d.admission]
  | "retention_target", [depth, loss] =>
    let t := Center.Target.of depth loss
    -- The hard cap is calculated before either zero shortcut.
    within 128 (depth * 100 < 2 ^ 128 ∧ (depth = 0 ∨ loss = 0 ∨
        (loss * 12500 < 2 ^ 128 ∧ Center.part loss 12500 + Center.part depth 1 < 2 ^ 128 ∧
        t.required * 1000 < 2 ^ 128)))
      [t.required, t.stop, t.cap, flag t.saturated]
  | "depth_budget", [kind, depth, floor, next, required, stop, cap, saturated, stale] =>
    let b : Center.Budget := ⟨depth, floor⟩
    let t : Center.Target := ⟨required, stop, cap, saturated = 1, stale = 1⟩
    let b' := if kind = 0 then b.neutral next else if kind = 1 then b.moved next else b
    -- A target that is up to date keeps its cap until the controller runs.
    let t' := if kind = 2 ∨ stale = 1 then t.outdated b'.depth else t
    values ([b'.depth, b'.floor] ++ target t' ++ [flag t'.retains])
  | "launch_fee", [base, mode, start, duration, step, periods, reduction, offset, reference, increment, most, window,
      buys, gross, price, first, elapsed] =>
    let s : Launch.Schedule := ⟨base, start, duration, if mode = 1 then .linear else .halving⟩
    let l : Launch.Limits :=
      { base
        schedule := if mode = 0 then none else some (s, if step = 0 then none else some ⟨step, periods, reduction⟩)
        limiter := if reference = 0 then none else some ⟨reference, increment, most, window⟩ }
    values [l.fee (buys = 1) gross offset price first elapsed]
  | _, _ => .unknown

/-- Delegated closes, the helpers of the order program, and the health its protection orders read. -/
def orderLine (name : String) (input : List ℕ) : Reply :=
  match name, input with
  | "close_payout", [rate, most, residual, value, basis, room] =>
    let f : Fee := ⟨rate, most⟩
    let p := Orders.payout f residual value basis room
    let fits (n : ℕ) : Bool := rate == 10000 || f.gross n < 2 ^ 64
    if fits (Orders.part value 10) && fits (Orders.part basis 500) then
      values [p.protocol, f.net p.protocol, p.executor, f.net p.executor, p.owner, f.net p.owner, p.parked,
        f.net (p.owner + p.parked)]
    else .reject
  | "order_fee", [value] => values [Orders.part value 10]
  | "order_debit", [rate, most, n] => within 64 true [Orders.debit ⟨rate, most⟩ n]
  | "entry_margin", [deposit, margin, least, bounty] =>
    ofOption (((Orders.Entry.mk deposit margin least 0 0 0).forward bounty).map fun m => [toString m])
  | "entry_refund", [asked, signed] => values [max asked signed]
  | "accepts_health", [before, after, lp, paid, slack, target, cap, most, rest] =>
    values [flag (Orders.accepts before after lp paid slack target cap (min most rest))]
  | "protection", [price, unit, atom, index, r, m, r', m', held, collateral, own, kind] =>
    let debt := Debt.ofShares nad held index * atom
    let value := Fees.credit ⟨⟨r, m⟩, ⟨r', m'⟩⟩ collateral * unit * price / Price.priceScale
    let weight := if kind = 0 then own else 10000 - (Margin.entry own).maintenance collateral - 1
    values [Orders.health (2 ^ 64 - 1) value weight debt]
  | _, _ => .unknown

/-- The first group of models that knows the line. -/
def stateless (name : String) (input : List ℤ) : Reply :=
  let n := input.map Int.toNat
  let groups : List (Unit → Reply) :=
    [fun _ => arithmeticLine name n, fun _ => priceLine name n, fun _ => riskLine name input,
      fun _ => observedLine name input,
      fun _ => rateLine name input, fun _ => intervalLine name input, fun _ => wideLine name n,
      fun _ => feeLine name n, fun _ => liquidationLine name n, fun _ => debtLine name n,
      fun _ => hlpLine name n, fun _ => leverageLine name n, fun _ => openingLine name input,
      fun _ => outflowLine name n, fun _ => rescueLine name n,
      fun _ => ledgerLine name n, fun _ => revenueLine name n,
      fun _ => trancheLine name n, fun _ => depositLine name input, fun _ => stepLine name input,
      fun _ => accrualLine name n,
      fun _ => marginLine name n, fun _ => referralLine name n, fun _ => limitLine name n,
      fun _ => lendingLine name n, fun _ => centerLine name n, fun _ => terminalLine name n,
      fun _ => validLine name input,
      fun _ => orderLine name n,
      fun _ => hedgeLine name input, fun _ => compoundLine name n]
  groups.foldl (fun r group => match r with | .unknown => group () | r => r) .unknown

def reply (s : State) (name : String) (input : List ℤ) : State × Reply :=
  match name, s.stored, s.native with
  | "curve", _, _ => curveLine s input
  | "rebuild", _, _ => rebuildLine s (input.map Int.toNat)
  | "reference", _, _ => referenceLine s (input.map Int.toNat)
  | _, some S, _ => oracleLine s S name input
  | _, none, some g =>
    match nativeLine g name (input.map Int.toNat) with
    | .unknown => (s, stateless name input)
    | r => (s, r)
  | _, none, none => (s, stateless name input)

def record (s : State) (name : String) (f : Tally → Tally) : State :=
  { s with tallies := s.tallies.insert name (f (s.tallies.getD name {})) }

def failed (s : State) (name line said : String) : State :=
  let s := record s name fun t => { t with wrong := t.wrong + 1 }
  if s.keepAll || s.failures.size < 20 then { s with failures := s.failures.push s!"{line}\n    model: {said}" } else s

def compare (s : State) (line : String) : State :=
  match line.splitOn " = " with
  | [call, result] =>
    match call.splitOn " " with
    | name :: input =>
      if input.any (fun v => v.toInt?.isNone) then failed s name line "invalid integer" else
      let (s, r) := reply s name (input.filterMap String.toInt?)
      let rejected := result == "err"
      match r with
      | .value out =>
        let said := " ".intercalate out
        if said == result then record s name fun t => { t with same := t.same + 1 }
        else if rejected then
          let few := s.keepAll || (s.tallies.getD name {}).programOnly < 5
          let s := if few then { s with rejections := s.rejections.push line } else s
          record s name fun t => { t with programOnly := t.programOnly + 1 }
        else failed s name line said
      | .outside out =>
        let said := " ".intercalate out
        if said == result then record s name fun t => { t with outside := t.outside + 1 } else failed s name line said
      | .reject =>
        if rejected then record s name fun t => { t with rejected := t.rejected + 1 } else failed s name line "no value"
      | .err =>
        if result == "err" then record s name fun t => { t with rejected := t.rejected + 1 }
        else failed s name line "err"
      | .panic =>
        if result == "panic" then record s name fun t => { t with rejected := t.rejected + 1 }
        else failed s name line "panic"
      | .unknown => failed s name line "no model"
    | [] => failed s "?" line "unreadable"
  | _ => failed s "?" line "unreadable"

def report (s : State) (rejections : Bool) : IO Unit := do
  for (name, t) in s.tallies do
    let mut parts := [s!"{t.same} equal", s!"{t.rejected} rejected by both"]
    if t.programOnly > 0 then parts := parts ++ [s!"{t.programOnly} rejected by the program only"]
    if t.outside > 0 then parts := parts ++ [s!"{t.outside} equal but outside the theorems' conditions"]
    if t.wrong > 0 then parts := parts ++ [s!"{t.wrong} DIFFERENT"]
    IO.println s!"{name}: {", ".intercalate parts}"
  for (name, n) in s.notes do IO.println s!"note: {name}: {n}"
  if rejections then for r in s.rejections do IO.println s!"rejected by the program only: {r}"
  for f in s.failures do IO.println s!"FAILED {f}"

end Differential

/-- Compares the files given; the exit code is one if anything differs. `--rejections` also
prints examples of what only the program rejects. -/
def main (args : List String) : IO UInt32 := do
  let mut bad := false
  let files := args.filter fun a => a ≠ "--rejections" && a ≠ "--all"
  if files.isEmpty then return 2
  let all := args.contains "--all"
  for file in files do
    let mut s : Differential.State := { keepAll := all }
    for line in ← IO.FS.lines file do s := Differential.compare s line
    IO.println s!"== {file}"
    Differential.report s (all || args.contains "--rejections")
    bad := bad || s.tallies.isEmpty || !s.failures.isEmpty
  return if bad then 1 else 0
