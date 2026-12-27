import Dusk.Accounting.Rate

/-!
# The borrow-rate controller

`accrue_risk_rate` as a whole. Risk moves the rate up or down by a fixed number of
half-lives per unit of time, between a floor and a numeric ceiling, and the interest of an
interval is the area under that path.
-/

namespace Dusk

namespace Rate

/-- `coverage_signal_nad`; `none` without debt. `W` is `2 ^ 128`. -/
def coverage (W junior debt utilization : ℕ) : Option ℕ :=
  if debt = 0 then none
  else
    let signal := junior * ((10000 - utilization) * 100000) / debt
    some (if signal < W then signal else W - 1)

/-- `RiskRateConfig`. -/
structure Bands where
  lowerSignal : ℕ
  upperSignal : ℕ
  lowerUtilization : ℕ
  upperUtilization : ℕ
  halfLife : ℕ

/-- `RiskRateConfig::validate`: ordered bands and a half-life from half a day to 30 days. -/
def Bands.Valid (c : Bands) : Prop :=
  0 < c.lowerSignal ∧ c.lowerSignal < c.upperSignal ∧ c.lowerUtilization < c.upperUtilization ∧
    c.upperUtilization < 10000 ∧ 43200000 ≤ c.halfLife ∧ c.halfLife ≤ 2592000000

instance {c : Bands} : Decidable c.Valid := by unfold Bands.Valid; infer_instance

inductive Move where
  | up
  | hold
  | down
  deriving DecidableEq

def Bands.move (c : Bands) (signal : Option ℕ) (utilization : ℕ) : Move :=
  match signal with
  | none => .hold
  | some s =>
    if s < c.lowerSignal ∨ c.upperUtilization < utilization then .up
    else if c.upperSignal < s ∧ utilization < c.lowerUtilization then .down
    else .hold

/-- The smallest rate and the largest, at scale `10 ^ 18`. -/
def floorRate : ℕ := 10 ^ 16
def ceilingRate : ℕ := (2 ^ 64 - 1) * 10 ^ 9

/-- Area under a constant rate. -/
def flat (rate t : ℕ) : ℕ := rate * t / 10 ^ 9

/-- Rises until `cross`, where it meets `bound`, then stays there. -/
def riseUntil (start bound t h cross : ℕ) : ℕ × ℕ :=
  let s := min t cross
  let stop := rise start s h
  if cross ≤ t then (bound, area (stop - start) h + flat bound (t - s)) else (stop, area (stop - start) h)

/-- Falls until `cross`, where it meets `bound`, then stays there. -/
def fallUntil (start bound t h cross : ℕ) : ℕ × ℕ :=
  let s := min t cross
  let stop := fall start s h
  if cross ≤ t then (bound, area (start - stop) h + flat bound (t - s)) else (stop, area (start - stop) h)

/-- `accrue_risk_rate`: the rate after `t` milliseconds and the area under it. -/
def accrue (c : Bands) (previous : ℕ) (signal : Option ℕ) (utilization t : ℕ) : ℕ × ℕ :=
  if t = 0 then (previous, 0)
  else
    let start := min (max previous floorRate) ceilingRate
    match c.move signal utilization with
    | .hold => (start, flat start t)
    | .up =>
      if t / c.halfLife < 128 ∧ rise start t c.halfLife ≤ ceilingRate then
        (rise start t c.halfLife, area (rise start t c.halfLife - start) c.halfLife)
      else riseUntil start ceilingRate t c.halfLife (crossing scale ceilingRate start c.halfLife)
    | .down => fallUntil start floorRate t c.halfLife (crossing scale start floorRate c.halfLife)

end Rate

end Dusk
