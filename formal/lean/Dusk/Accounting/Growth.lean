import Dusk.Arithmetic.MulDiv
import Mathlib.Tactic.Ring
import Mathlib.Tactic.Linarith
import Mathlib.Algebra.BigOperators.Group.List.Basic

/-!
# Fee growth

`distribute_growth_q64` funds a growth index and `accrue_fee_liability_with_remainder_wide`
pays holders from it. Together they conserve every unit: whatever the order and
number of claims, holders receive no more than was funded.
-/

namespace Dusk

namespace Growth

/-- `distribute_growth_q64`. -/
def distribute (amount supply remainder : ℕ) : ℕ × ℕ :=
  let scaled := amount * 2 ^ 64 + remainder
  (scaled / supply, scaled % supply)

theorem distribute_exact {amount supply remainder : ℕ} :
    let r := distribute amount supply remainder
    r.1 * supply + r.2 = amount * 2 ^ 64 + remainder := by
  intro r
  simp only [r, distribute]
  rw [mul_comm]; exact Nat.div_add_mod _ _

theorem distribute_remainder_lt {amount supply remainder : ℕ} (hs : 0 < supply) :
    (distribute amount supply remainder).2 < supply := Nat.mod_lt _ hs

/-- The numerator fits `u128` for every pair of `u64` inputs. -/
theorem distribute_fits {amount remainder : ℕ} (ha : amount < 2 ^ 64) (hr : remainder < 2 ^ 64) :
    amount * 2 ^ 64 + remainder < 2 ^ 128 := by
  calc amount * 2 ^ 64 + remainder < amount * 2 ^ 64 + 2 ^ 64 := by omega
    _ = (amount + 1) * 2 ^ 64 := by ring
    _ ≤ 2 ^ 64 * 2 ^ 64 := Nat.mul_le_mul_right _ ha
    _ = 2 ^ 128 := by norm_num

/-- `accrue_fee_liability_with_remainder_wide` for a positive index move `delta`. -/
def accrue (shares delta remainder : ℕ) : ℕ × ℕ :=
  let fractional := shares * (delta % 2 ^ 64) + remainder
  (shares * (delta / 2 ^ 64) + fractional / 2 ^ 64, fractional % 2 ^ 64)

/-- The payout and the carried remainder are exactly `shares · delta`. -/
theorem accrue_exact {shares delta remainder : ℕ} :
    let r := accrue shares delta remainder
    r.1 * 2 ^ 64 + r.2 = shares * delta + remainder := by
  intro r
  simp only [r, accrue]
  have h1 := Nat.div_add_mod delta (2 ^ 64)
  have h2 := Nat.div_add_mod (shares * (delta % 2 ^ 64) + remainder) (2 ^ 64)
  generalize 2 ^ 64 = Q at *
  calc _ = shares * (delta / Q) * Q + (Q * ((shares * (delta % Q) + remainder) / Q) +
        (shares * (delta % Q) + remainder) % Q) := by ring
    _ = shares * (Q * (delta / Q) + delta % Q) + remainder := by rw [h2]; ring
    _ = _ := by rw [h1]

theorem accrue_remainder_lt {shares delta remainder : ℕ} :
    (accrue shares delta remainder).2 < 2 ^ 64 := Nat.mod_lt _ (by positivity)

/-- Without a carried remainder the payout is the plain floor. -/
theorem accrue_zero {shares delta : ℕ} : (accrue shares delta 0).1 = shares * delta / 2 ^ 64 := by
  have h : (accrue shares delta 0).1 * 2 ^ 64 + (accrue shares delta 0).2 = shares * delta := accrue_exact
  have hr : (accrue shares delta 0).2 < 2 ^ 64 := accrue_remainder_lt
  generalize accrue shares delta 0 = r at *
  omega

/-- No step of the two-limb product can overflow `u128`. -/
theorem accrue_fits {shares delta remainder : ℕ} (hs : shares < 2 ^ 64) (hr : remainder < 2 ^ 64) :
    shares * (delta % 2 ^ 64) + remainder < 2 ^ 128 := by
  have h1 : delta % 2 ^ 64 ≤ 2 ^ 64 - 1 := Nat.le_sub_one_of_lt (Nat.mod_lt _ (by positivity))
  have h2 : shares ≤ 2 ^ 64 - 1 := Nat.le_sub_one_of_lt hs
  calc shares * (delta % 2 ^ 64) + remainder
      ≤ (2 ^ 64 - 1) * (2 ^ 64 - 1) + (2 ^ 64 - 1) :=
        Nat.add_le_add (Nat.mul_le_mul h2 h1) (Nat.le_sub_one_of_lt hr)
    _ < 2 ^ 128 := by norm_num

/-- Claiming in two steps pays exactly what one claim would. -/
theorem accrue_split {shares d₁ d₂ remainder : ℕ} :
    let first := accrue shares d₁ remainder
    let second := accrue shares d₂ first.2
    let whole := accrue shares (d₁ + d₂) remainder
    first.1 + second.1 = whole.1 ∧ second.2 = whole.2 := by
  intro first second whole
  have h1 : first.1 * 2 ^ 64 + first.2 = shares * d₁ + remainder := accrue_exact
  have h2 : second.1 * 2 ^ 64 + second.2 = shares * d₂ + first.2 := accrue_exact
  have h3 : whole.1 * 2 ^ 64 + whole.2 = shares * (d₁ + d₂) + remainder := accrue_exact
  have l2 : second.2 < 2 ^ 64 := accrue_remainder_lt
  have l3 : whole.2 < 2 ^ 64 := accrue_remainder_lt
  generalize 2 ^ 64 = Q at *
  have hQ : 0 < Q := lt_of_le_of_lt (Nat.zero_le _) l2
  have h4 : (first.1 + second.1) * Q + second.2 = whole.1 * Q + whole.2 := by
    rw [h3, Nat.mul_add, add_mul]; omega
  constructor
  · have := congrArg (· / Q) h4
    simpa [Nat.add_div_of_dvd_right, Nat.mul_div_cancel _ hQ, Nat.div_eq_of_lt, l2, l3] using this
  · have := congrArg (· % Q) h4
    simpa [Nat.mod_eq_of_lt, l2, l3] using this

/-- A holder of the growth index: balance and carried remainder. -/
structure Holder where
  shares : ℕ
  remainder : ℕ

/-- Everything paid to all holders for one index move, plus everything they still
carry, is exactly the index move times the shares they hold. -/
theorem holders_exact (holders : List Holder) (delta : ℕ) :
    (holders.map fun h => (accrue h.shares delta h.remainder).1).sum * 2 ^ 64 +
        (holders.map fun h => (accrue h.shares delta h.remainder).2).sum =
      (holders.map Holder.shares).sum * delta + (holders.map Holder.remainder).sum := by
  induction holders with
  | nil => simp
  | cons h rest ih =>
    have e : (accrue h.shares delta h.remainder).1 * 2 ^ 64 + (accrue h.shares delta h.remainder).2 =
        h.shares * delta + h.remainder := accrue_exact
    simp only [List.map_cons, List.sum_cons, add_mul]
    generalize 2 ^ 64 = Q at *
    omega

/-- **Fee solvency.** Holders whose balances sum to at most the supply receive, for
one funding, no more than the funded amount plus the remainders carried into it. -/
theorem funded {amount supply remainder : ℕ} (holders : List Holder)
    (hs : (holders.map Holder.shares).sum ≤ supply) :
    let r := distribute amount supply remainder
    (holders.map fun h => (accrue h.shares r.1 h.remainder).1).sum * 2 ^ 64 + r.2 +
        (holders.map fun h => (accrue h.shares r.1 h.remainder).2).sum ≤
      amount * 2 ^ 64 + remainder + (holders.map Holder.remainder).sum := by
  intro r
  have h1 : r.1 * supply + r.2 = amount * 2 ^ 64 + remainder := distribute_exact
  have h2 := holders_exact holders r.1
  have h3 : (holders.map Holder.shares).sum * r.1 ≤ r.1 * supply := by
    rw [mul_comm r.1]; exact Nat.mul_le_mul_right _ hs
  generalize 2 ^ 64 = Q at *
  omega

end Growth

end Dusk
