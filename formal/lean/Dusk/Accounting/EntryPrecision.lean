import Dusk.Accounting.VaultRounding

namespace Dusk.VaultRounding

/-- In parts of a normalized target unit, the deviation from the rational value
    at the supplied mark is strictly less than 3+n/d. One floor is in the
    opposite token. This is an error bound for a single value, not the change
    in equity between two different inventories. The indexed debt is fixed. -/
theorem nav_precision {x y h t debt n d v : ℕ} (ok : nav x y h t debt n d = some v) :
    (v*d + debt*n)*t ≤ x*h*d + y*h*n ∧
    x*h*d + y*h*n < (v*d + debt*n + (3*d+n))*t := by
  refine ⟨nav_conservative ok, ?_⟩
  unfold nav at ok
  dsimp only at ok
  split at ok
  next good =>
    obtain ⟨ht,hd,he⟩ := good
    cases ok
    have hx := Nat.mul_lt_mul_of_pos_right (Ownership.floor_bounds (x*h) ht).2 hd
    have hy := Nat.mul_le_mul_right n (Ownership.floor_bounds (y*h) ht).2.le
    have hc := Nat.mul_lt_mul_of_pos_right (Ownership.floor_bounds (y*h/t*n) hd).2 ht
    have ho := Nat.mul_lt_mul_of_pos_right (Ownership.ceil_bounds (debt*n) hd).2 ht
    have ha := congrArg (fun z : ℕ => z*d*t) (Nat.sub_add_cancel he)
    linarith only [hx,hy,hc,ho,ha]
  next => contradiction

/-- Sufficient conversion/precision condition for sub-atom valuation error. -/
theorem nav_subatom {x y h t debt n d v unit parts : ℕ}
    (ok : nav x y h t debt n d = some v) (fits : 3*d+n ≤ unit*parts*d) :
    x*h*d + y*h*n < ((v + unit*parts)*d + debt*n)*t := by
  apply lt_of_lt_of_le (nav_precision ok).2
  apply Nat.mul_le_mul_right
  rw [Nat.add_mul v]
  omega

end Dusk.VaultRounding
