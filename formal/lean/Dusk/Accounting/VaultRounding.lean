import Dusk.Accounting.Ownership
import Dusk.Accounting.Settlement

/-! Local arithmetic on successful hLP computations. Mark choice, eligibility,
the transition yielding these balances, and reachability are separate obligations. -/
namespace Dusk.VaultRounding

def carry (start out unit : ℕ) := if start % unit < out % unit then 1 else 0

/-- Cash pays floor(out/unit). The resulting reserve exceeds floor(end/unit)
by exactly the carry selected by the program. -/
theorem carry_exact {start finish out unit : ℕ} (u : 0 < unit) (e : start = finish + out) :
    start / unit = finish / unit + out / unit + carry start out unit := by
  have es := Nat.div_add_mod' start unit
  have ef := Nat.div_add_mod' finish unit
  have eo := Nat.div_add_mod' out unit
  have ls := Nat.mod_lt start u
  have lf := Nat.mod_lt finish u
  have lo := Nat.mod_lt out u
  by_contra neq
  rcases lt_or_gt_of_ne neq with h|h
  · have h' := Nat.mul_le_mul_right unit (Nat.succ_le_of_lt h)
    rw [Nat.succ_mul, Nat.add_mul, Nat.add_mul] at h'
    unfold carry at h'
    split at h' <;> simp only [Nat.one_mul,Nat.zero_mul] at h' <;> omega
  · have h' := Nat.mul_le_mul_right unit (Nat.succ_le_of_lt h)
    rw [Nat.succ_mul, Nat.add_mul, Nat.add_mul] at h'
    unfold carry at h'
    split at h' <;> simp only [Nat.one_mul,Nat.zero_mul] at h' <;> omega

/-- One side of the live or frozen flash claim. A live frozen curve shifts
the reserve by its point at the EMA minus its current point before flooring.
The precomputed point itself is an input to this result. -/
def flashClaim (shift : Bool) (reserve star current shares supply : ℕ) : Option ℕ :=
  if supply = 0 then none else
  if shift then
    if reserve + star < 2^128 ∧ current < reserve + star
    then some ((reserve + star - current) * shares / supply) else none
  else some (reserve * shares / supply)

theorem flashClaim_bounds {shift : Bool} {r star current shares supply value : ℕ}
    (h : flashClaim shift r star current shares supply = some value) :
    let basis := if shift then r + star - current else r
    value * supply ≤ basis * shares ∧ basis * shares < (value+1) * supply := by
  unfold flashClaim at h
  by_cases hz : supply = 0
  · simp [hz] at h
  have bound (a : ℕ) := Ownership.floor_bounds (a*shares) (Nat.pos_of_ne_zero hz)
  cases shift
  · simp [hz] at h
    subst value
    simpa [Nat.add_mul] using bound r
  · simp only [hz,ite_false,ite_true] at h
    split at h
    · cases h
      simpa [Nat.add_mul] using bound (r+star-current)
    · contradiction

/-- The precise target and opposite reserves and the indexed debt are
already scaled by the extra NAV precision. No subtraction on undercoverage. -/
def nav (x y held total debt n d : ℕ) : Option ℕ :=
  let assets := x*held/total + (y*held/total)*n/d
  let owed := cdiv (debt*n) d
  if 0 < total ∧ 0 < d ∧ owed ≤ assets then some (assets - owed) else none

/-- Share-backed NAV is conservative. Multiply through by both denominators
to avoid an additional rounding at the comparison boundary. -/
theorem nav_conservative {x y h t debt n d v : ℕ} (ok : nav x y h t debt n d = some v) :
    (v*d + debt*n)*t ≤ x*h*d + y*h*n := by
  unfold nav at ok
  dsimp only at ok
  split at ok
  · rename_i good
    obtain ⟨ht,hd,he⟩ := good
    cases ok
    let a := x*h/t + y*h/t*n/d
    let c := cdiv (debt*n) d
    have h1 : debt*n ≤ c*d := (Ownership.ceil_bounds _ hd).1
    have h2 : (a-c)*d + debt*n ≤ a*d := by
      have eq := Nat.sub_add_cancel (show c ≤ a from he)
      calc
        _ ≤ (a-c)*d + c*d := Nat.add_le_add_left h1 _
        _ = _ := by rw [← Nat.add_mul, eq]
    apply le_trans (Nat.mul_le_mul_right t h2)
    unfold a
    rw [Nat.add_mul, Nat.add_mul]
    apply Nat.add_le_add
    · rw [Nat.mul_right_comm]
      exact Nat.mul_le_mul_right d (Nat.div_mul_le_self _ _)
    · apply le_trans (Nat.mul_le_mul_right t (Nat.div_mul_le_self _ _))
      rw [Nat.mul_right_comm]
      exact Nat.mul_le_mul_right n (Nat.div_mul_le_self _ _)
  · contradiction

/-- Opposite exposure is compared with the settlement tolerance, not
with the ideal trade. Supply, reserve and index are in raw market units. -/
def tolerance (reserve supply index unit other n d : ℕ) :=
  let step := min (2^64-1) (cdiv reserve (max 1 supply) + cdiv index (10^9))
  (step * other * n / d) + max (other*n/d) unit + 1

def recognize (delta exposure : ℤ) (navAmount extra limit : ℕ) : ℤ :=
  let dust := min (min (2^128-1) (10000 * 10^extra)) (navAmount / 1000000)
  if delta.natAbs ≤ dust ∨ exposure.natAbs ≤ limit then 0 else delta

theorem recognized_zero (delta exposure : ℤ) (navAmount extra limit : ℕ) :
    recognize delta exposure navAmount extra limit = 0 ↔
      (delta.natAbs ≤ min (min (2^128-1) (10000 * 10^extra)) (navAmount / 1000000)
        ∨ exposure.natAbs ≤ limit) := by
  unfold recognize
  dsimp only
  split <;> omega

/-- One rounded share step and the rounded debt step buy enough tolerance
for the valued gap plus a separately floored unit, before saturation. -/
theorem recognized_step {delta exposure : ℤ} {reserve supply index unit other n d gap navAmount extra : ℕ}
    (hg : gap ≤ cdiv reserve (max 1 supply) + cdiv index (10^9)) (fits : gap < 2^64)
    (he : exposure.natAbs ≤ gap * other * n / d + max (other*n/d) unit + 1) :
    recognize delta exposure navAmount extra (tolerance reserve supply index unit other n d) = 0 := by
  apply (recognized_zero ..).2
  right
  unfold tolerance
  have h := Nat.le_min.mpr ⟨show gap ≤ 2^64-1 by omega, hg⟩
  have hi : gap*other*n/d ≤ min (2^64-1) (cdiv reserve (max 1 supply) + cdiv index (10^9))*other*n/d :=
    Nat.div_le_div_right (Nat.mul_le_mul_right n (Nat.mul_le_mul_right other h))
  dsimp only
  omega

end Dusk.VaultRounding
