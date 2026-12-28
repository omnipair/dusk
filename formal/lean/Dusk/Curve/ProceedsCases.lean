import Dusk.Curve.Proceeds
import Dusk.Accounting.Fees

/-! Arithmetic witnesses for the three gross regressions. The recorded coordinates,
fee inputs, settlement charges and recovery inputs are observations. These finite
examples do not prove that an instruction produced authorized inputs. -/

namespace Dusk.Integrity.Cases

/-- Seed 1, case 68. The clip is exactly the floor ray intersection. At the same
net input the output falls eight atoms. One more net input atom raises output by
27 atoms at the new point, leaving a 19 atom increase at unchanged gross input. -/
theorem flash :
    Refill.within 994206532043010000 3729007585963000000 993365623760080000 3729007585963000000 =
      some (993365623760080000, 3725853559847619945) ∧
    atoms 3729007585963000000 994206532043010000 ((37290075 - 2293333) * 1000000) 10000 = 933054228 ∧
    atoms 3725853559847619945 993365623760080000 ((37290075 - 2293333) * 1000000) 10000 = 933054220 ∧
    atoms 3725853559847619945 993365623760080000 ((37290075 - 2293332) * 1000000) 10000 = 933054247 := by
  decide

/-- A second calculation using the exact rational potential, scaled to
millionths before division. Difference of floors misses the exact difference
by strictly less than one scaled unit. -/
private def scaled (y q : ℕ) : ℕ := 40 * (y - q)^3 * 10^6 / (3 * q * y)

private def charge (y q : ℕ) : ℕ := scaled (y + 35061723) q - scaled y q

private def machine (y q : ℕ) : ℕ :=
  Fees.potentialValue (2^64) (3 * 10^9) (4 * 10^10) (y - q) q

/-- Both endpoints are on the uncapped branch. The continuous charge
increases by more than both rounding errors combined, while subtraction
of the two integer potentials charges one atom less. -/
theorem flash_fee :
    Fees.marginalRate (2^48) 3703700000000 (10^10) (3729007585963 + 35061723 - 3703700000000) < 250000000 ∧
    Fees.marginalRate (2^48) 3700567379255 (10^10) (3725853559847 + 35061723 - 3700567379255) < 250000000 ∧
    machine 3729007585963 3703700000000 = 15648107 ∧
    machine (3729007585963 + 35061723) 3703700000000 = 15713088 ∧
    machine 3725853559847 3700567379255 = 15634872 ∧
    machine (3725853559847 + 35061723) 3700567379255 = 15699852 ∧
    (15713088 : ℕ) - 15648107 = 64981 ∧ (15699852 : ℕ) - 15634872 = 64980 ∧
    charge 3729007585963 3703700000000 + 2 < charge 3725853559847 3700567379255 ∧
    (37290075 : ℕ) - 3730 - 2224622 = 35061723 := by
  decide

/-- Cross-multiplying the exact amounts by their common denominator:
a nondecreasing exact charge can lose at most one whole atom if each
endpoint was rounded down. Each error is strictly smaller than one unit. -/
theorem charge_floor_bound {a b u v d : ℕ} (_hd : 0 < d) (h : u ≤ v)
    (ha : a * d < u + d) (hb : v < b * d + d) : a ≤ b + 1 := by
  by_contra! bad
  have e := Nat.mul_le_mul_right d (show b + 2 ≤ a by omega)
  rw [Nat.add_mul, Nat.two_mul] at e
  omega

/-- Seed 2, case 40. Direct burn changes the fee reserve's share of a two-atom
settlement charge. The two guided outputs are observed, not calculated here. -/
theorem direct_burn :
    2 - (23 : ℕ) * 139116231 / 1631955187 = 1 ∧
    2 - (23 : ℕ) * 139116231 / 1599316104 = 0 ∧
    (15652 : ℕ) - 47 - 1 = 15604 ∧ (15652 : ℕ) - 47 = 15605 ∧
    (15601409011 : ℕ) - 15600409238 = 999772 + 1 := by
  decide

/-- Seed 4, case 75. The reduction in the observed opposite claim changes
bonus eligibility. No assumption that this withdrawal is a pure loss clip. -/
theorem withdrawal :
    Recovery.bonus 192828238710 192828238710 4 4711071 144930216264 419806184343 471154377986 = 0 ∧
    Recovery.bonus 192828238710 192243571311 4 4711071 144930216264 209824502855 235488987100 = 10098 ∧
    atoms 471154377985040 419806184343411555 (4711071 * 1000) 1000000 = 4197598 ∧
    atoms 235488987099184 209824502855712561 (4711071 * 1000) 1000000 = 4197556 ∧
    4197556 + (10098 : ℕ) = 4207654 := by
  decide

end Dusk.Integrity.Cases
