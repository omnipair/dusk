import Dusk.Oracle.Mark
import Dusk.Oracle.Separation

/-! Discrete guided output search. Compute the seed and all refinements from
the incoming curve, input, direction and quantum. The caller may compare the
candidate trace afterwards. No proposed output feeds this computation. -/
namespace Dusk.Oracle.Search
open Dusk.Interval

private def scale56 : ℕ := 2 ^ 56

def nativeBand (target x y : Interval) (base : Bool) (reserve : ℕ) :
    List Band → List (Interval × Interval) → Option ℕ
  | b :: bs, (_, left) :: (c, right) :: more => do
    let diff := if base then target.sub b.b else target.sub b.d
    if diff.lo ≤ 0 then nativeBand target x y base reserve bs ((c, right) :: more)
    else
      let u ← if base then b.a.div diff else diff.div b.a
      if u.hi < left.lo ∨ (more ≠ [] ∧ right.hi < u.lo) then
        nativeBand target x y base reserve bs ((c, right) :: more)
      else
        let f ← if base then do ((← b.a.mul u).add b.d).div y
          else do ((← b.a.div u).add b.b).div x
        return reserve * (unit.sub f).lo.toNat / scale56
  | _, _ => none

def native (S : Stored) (z : Reserves) (t : Interval) (amount : ℕ) (base : Bool) : Option ℕ := do
  let (rin, rout) := if base then z else (z.2, z.1)
  if S.layers.isEmpty then return amount * rout / (rin + amount)
  let u ← t.exp
  let (a, b, d) ← S.coefficients (Stored.center t)
  let x := (← a.div u).add b
  let y := (← a.mul u).add d
  let target ← (if base then x else y).mul (unit.add (← ratio amount rin))
  nativeBand target x y base rout S.bands S.cuts

def initial (S : Stored) (c : ℕ) (z : Reserves) (amount quantum : ℕ) (base : Bool)
    (high : ℕ) : Option ℕ := do
  let t := (← S.coordinate c z).1
  let price ← S.priceAt c t
  let n ← (← (t.scale 2).exp).mul (← ratio c priceScale)
  let f ← price.div n
  let factor ← if base then some f else unit.div f
  let seed ← native S z t (max (amount * factor.lo.toNat / scale56) 1) base
  let rate ← if base then some price else unit.div price
  let linear := amount * rate.lo.toNat / scale56
  let slope := (← S.exponent (Stored.center t)).1
  let flattening := unit.sub (← slope.divideInteger 2)
  let extra := (linear - seed) * flattening.lo.toNat / scale56
  return max 1 (min ((seed + extra) / quantum) (high - high / 10))

def elasticity (S : Stored) (t : Interval) : Option Interval := do
  let (a, b, d) ← S.coefficients (Stored.center t)
  let u ← t.exp
  let x := (← a.div u).add b
  let au ← a.mul u
  let y := au.add d
  let derivative := (← au.div y).add (← a.div (← u.mul x))
  (← S.exponent (Stored.center t)).1.div derivative

def step (curvature : Interval) (scale quantum : ℕ) (value : ℤ) : Option ℕ := do
  let denom := unit.add (← (← (point value).mul curvature).divideInteger 2)
  let adjusted ← if 0 < denom.lo then do pure (absMax (← (point value).div denom))
    else some |value|
  return max 1 (cdiv (adjusted.toNat * scale) (scale56 * quantum))

structure Accepted where
  out : ℕ
  endpoint : Reserves
  excess : ℤ
  path : List Reserves

structure Decision where
  tried : List ℕ
  accepted : Option Accepted

def refine (S : Stored) (c : ℕ) (z : Reserves) (amount quantum : ℕ) (base : Bool) (required : ℤ)
    (inventory : ℕ) (fuel low high guess : ℕ) (anchor : Reserves) (total : Interval)
    (cache : List Cell) (path : List Reserves) (last : Option Accepted) : Option Decision := do
  match fuel with
  | 0 => return ⟨[], none⟩
  | fuel + 1 =>
    let out := guess * quantum
    let w := if base then (z.1 + amount, z.2 - out) else (z.1 - out, z.2 + amount)
    let t := (← S.coordinate c w).1
    let o ← S.deltaBounds c anchor w cache
    let delta := total.add o.delta
    let p ← S.priceAt c t
    let rem := if base then w.2 else w.1
    let shift := if base then w.1 * p.hi.toNat / scale56 else w.2 * scale56 / p.lo.toNat
    let scale := rem + shift
    let e := delta.sub (point required)
    let radius := cdiv ((delta.hi - delta.lo).toNat * scale) (scale56 * quantum) + 2
    let limit := max radius (cdiv inventory (10 ^ 10 * quantum))
    let curvature := unit.add (← (← elasticity S t).mul (← ratio shift rem))
    let inc ← step curvature scale quantum (Stored.center e)
    let path := path ++ [w]
    let good := decide (0 ≤ e.lo)
    let lo := if good then guess else low
    let hi := if good then high else guess - 1
    let best := if good then some (Accepted.mk out w e.lo path) else last
    if (good && inc ≤ limit) || (hi - lo ≤ limit && best.isSome) then return ⟨[out], best⟩
    if hi ≤ lo then return ⟨[out], none⟩
    let proposed ← if good then some (guess + inc)
      else do pure (guess - ((← step curvature scale quantum e.lo) + radius))
    let next := if lo < proposed ∧ proposed < hi then proposed else lo + (hi - lo + 1) / 2
    let r ← refine S c z amount quantum base required inventory fuel lo hi next w delta o.cache path best
    return ⟨out :: r.tried, r.accepted⟩

def solve (S : Stored) (c : ℕ) (z : Reserves) (amount quantum : ℕ) (base : Bool) (required : ℤ) :
    Option Decision := do
  let inventory := if base then z.2 else z.1
  let high := (inventory - 1) / quantum
  guard (amount > 0 ∧ quantum > 0 ∧ high > 0 ∧ 0 ≤ required)
  let first ← initial S c z amount quantum base high
  refine S c z amount quantum base required inventory 12 0 high first z zero [] [] none

/-- Exhaustion discards even a previously certified point. The last round
can still succeed if its independent convergence condition holds. -/
theorem exhausted (S : Stored) (c : ℕ) (z : Reserves) (amount quantum : ℕ) (base : Bool) (required : ℤ)
    (inventory low high guess : ℕ) (anchor : Reserves) (total : Interval)
    (cache : List Cell) (path : List Reserves) (last : Option Accepted) :
    refine S c z amount quantum base required inventory 0 low high guess anchor total cache path last =
      some ⟨[], none⟩ := by
  rw [refine]
  rfl

theorem midpoint_inside (lo hi : ℕ) (h : lo < hi) :
    lo < lo + (hi - lo + 1) / 2 ∧ lo + (hi - lo + 1) / 2 ≤ hi := by omega

end Dusk.Oracle.Search
