import Dusk.Arithmetic.Limb
import Dusk.Arithmetic.Risk
import Dusk.Accounting.Revenue

/-! Bridge the two signed rounding paths, checked ceiling and fee allocation
to the arithmetic used by interval, risk and hLP settlement models. -/
namespace Dusk.Rounding

theorem add_div_eq (a : ℕ) {b : ℕ} (hb : 0 < b) :
    (a + (b - 1)) / b = cdiv a b := by
  have iff (q : ℕ) : (a + (b - 1)) / b ≤ q ↔ cdiv a b ≤ q := by
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hb, cdiv_le_iff hb, Nat.succ_mul]
    omega
  exact le_antisymm ((iff _).mpr le_rfl) ((iff _).mp le_rfl)

/-- Overflow of the checked addition is a refusal even if the quotient fits. -/
def checkedCeil (a b : ℕ) : Option ℕ :=
  if b = 0 ∨ 2^128 ≤ a + (b - 1) then none else
    match Limb.divRemNative (a + (b - 1)) b with
    | .ok (q, _) => some q
    | _ => none

theorem checkedCeil_eq (a : ℕ) {b : ℕ} (hb : b < 2^128) :
    checkedCeil a b = if b = 0 ∨ 2^128 ≤ a + (b - 1) then none else some (cdiv a b) := by
  unfold checkedCeil
  split
  · rfl
  · have hd : 0 < b := by omega
    rw [Limb.divRemNative_eq (by omega) hd hb]
    simp only [add_div_eq a hd]

/-- The unsigned magnitude of i64::MIN is representable as u64. Both
unsigned quotients are widened to i128 before applying the sign. -/
def signedPair (v : ℤ) (d : ℕ) : ℤ × ℤ :=
  let near : ℤ := v.natAbs / d
  let far : ℤ := cdiv v.natAbs d
  if v < 0 then (-far, -near) else (near, far)

private theorem pair_unique {v d q r : ℤ} (hd : 0 < d)
    (h : v = q * d + r) (lo : 0 ≤ r) (hi : r < d) :
    v / d = q ∧ v % d = r := by
  have he := Int.mul_ediv_add_emod v d
  have hl := Int.emod_nonneg v hd.ne'
  have hh := Int.emod_lt_of_pos v hd
  rw [mul_comm d] at he
  have e : v / d = q := by
    by_contra ne
    rcases lt_or_gt_of_ne ne with hlt|hgt
    · have t := mul_le_mul_of_nonneg_right (show v / d + 1 ≤ q by omega) hd.le
      rw [add_mul, one_mul] at t
      omega
    · have t := mul_le_mul_of_nonneg_right (show q + 1 ≤ v / d by omega) hd.le
      rw [add_mul, one_mul] at t
      omega
  rw [e] at he
  exact ⟨e, by omega⟩

theorem signedPair_eq (v : ℤ) {d : ℕ} (hd : 0 < d) :
    signedPair v d = (v / d, v / d + if v % d = 0 then 0 else 1) := by
  have pos : (0 : ℤ) < d := by omega
  have e : (v.natAbs : ℤ) = ((v.natAbs / d : ℕ) : ℤ) * d + (v.natAbs % d : ℕ) := by
    exact_mod_cast (Nat.div_add_mod' v.natAbs d).symm
  have lt := Nat.mod_lt v.natAbs hd
  unfold signedPair cdiv
  dsimp only
  by_cases hv : v < 0
  · rw [ite_eq_left hv]
    by_cases hr : v.natAbs % d = 0
    · have h := pair_unique (v := v) (q := -((v.natAbs / d : ℕ) : ℤ)) (r := 0)
        pos (by rw [neg_mul]; omega) le_rfl pos
      rw [h.1, h.2, ite_eq_left hr]
      simp
    · have h := pair_unique (v := v) (q := -((v.natAbs / d : ℕ) : ℤ) - 1)
        (r := (d : ℤ) - (v.natAbs % d : ℕ)) pos
        (by rw [sub_mul, neg_mul, one_mul]; omega) (by omega) (by omega)
      rw [h.1, h.2, ite_eq_right hr, ite_eq_right (by omega)]
      simp only [Prod.mk.injEq]
      omega
  · have h := pair_unique (v := v) (q := ((v.natAbs / d : ℕ) : ℤ)) (r := (v.natAbs % d : ℕ))
      pos (by omega) (by omega) (by omega)
    rw [ite_eq_right hv, h.1, h.2]
    split <;> split <;> simp only [Prod.mk.injEq] <;> omega

theorem retained_eq (w : ℤ) {n : ℤ} (hn : 0 < n) :
    Risk.retained n w = w.sign * ((|w| + n / 2) / n) := by
  unfold Risk.retained
  rcases lt_trichotomy w 0 with h|h|h
  · rw [Int.sign_eq_neg_one_of_neg h, abs_of_neg h, neg_one_mul, neg_one_mul,
        show w + -(n / 2) = -(-w + n / 2) by omega, Int.neg_tdiv,
        Int.tdiv_eq_ediv_of_nonneg (by omega)]
  · simp [h]
  · rw [Int.sign_eq_one_of_pos h, abs_of_pos h, one_mul, one_mul,
        Int.tdiv_eq_ediv_of_nonneg (by omega)]

/-- Lower bound used before paying the two vaults from senior swap fees.
An uninitialized tranche retains the entire fee. -/
def sureSenior (initialized : Bool) (fee junior : ℕ) :=
  if initialized then fee * (10000 - junior) / 10000 else fee

theorem sureSenior_le (init : Bool) {minimum actual junior carry : ℕ}
    (h : minimum ≤ actual) (hj : junior ≤ 10000) (hc : carry < 10000) :
    sureSenior init minimum junior ≤
      if init then actual - (Revenue.bpsShare actual junior carry).1 else actual := by
  cases init
  · exact h
  · have h₁ := Nat.mul_le_mul_right (10000 - junior) h
    rw [Nat.mul_sub actual] at h₁
    have h₂ := Nat.mul_le_mul_left actual hj
    simp only [sureSenior, Revenue.bpsShare, ite_true]
    omega

/-- Single vault's user charge. The other vault uses the same formula with
its own eligible shares. Input fee is the LP amount after protocol allocation. -/
def charge (owed shares supply senior : ℕ) :=
  owed - senior * shares / max 1 supply

theorem charge_covered {owed shares supply senior paid : ℕ} (h : senior ≤ paid) :
    owed ≤ charge owed shares supply senior + paid * shares / max 1 supply ∧
    charge owed shares supply senior ≤ owed := by
  have hm : senior * shares / max 1 supply ≤ paid * shares / max 1 supply :=
    Nat.div_le_div_right (Nat.mul_le_mul_right shares h)
  unfold charge
  refine ⟨?_, Nat.sub_le _ _⟩
  generalize senior * shares / max 1 supply = a at *
  generalize paid * shares / max 1 supply = b at *
  omega

end Dusk.Rounding
