import Dusk.Accounting.Settlement

namespace Dusk.Settlement

/-- The complementary floor is the ceiling of the fraction attributable to
    forfeited receipts. When there are no receipts yet, keep the full amount
    for the pending first deposit. -/
def retained (gross live principal : ℕ) : ℕ :=
  if principal = 0 then 0 else cdiv (gross * (principal-live)) principal

theorem complementary_floor (gross live principal : ℕ) (hp : 0 < principal)
    (hl : live ≤ principal) :
    gross * live / principal + retained gross live principal = gross := by
  unfold retained
  rw [ite_eq_right (Nat.ne_of_gt hp)]
  have low := Nat.div_mul_le_self (gross * live) principal
  have high := Nat.lt_div_mul_add (a := gross * live) hp
  let k := gross * live / principal
  have hk : k ≤ gross := (Nat.le_of_mul_le_mul_right
    (low.trans (Nat.mul_le_mul_left gross hl)) hp)
  have e : gross * (principal-live) + gross*live = gross*principal := by
    rw [← Nat.mul_add, Nat.sub_add_cancel hl]
  have kn := Nat.mul_le_mul_right principal hk
  have upper : cdiv (gross * (principal-live)) principal ≤ gross - k := by
    rw [cdiv_le_iff hp, Nat.sub_mul]
    unfold k at *
    omega
  have lower := (cdiv_le_iff (p := gross*(principal-live)) hp).mp le_rfl
  let j := cdiv (gross*(principal-live)) principal
  have bottom : gross < k+j+1 := by
    apply Nat.lt_of_mul_lt_mul_right (show _ * principal < _ * principal from ?_)
    rw [Nat.add_mul, Nat.add_mul, Nat.one_mul]
    unfold k j
    omega
  change k+j = gross
  change j ≤ gross-k at upper
  omega

theorem leftover_split {unit live principal rest equity : ℕ} (hl : live ≤ principal) :
    leftover unit live principal rest equity +
      retained (min rest equity / unit) live principal = min rest equity / unit := by
  unfold leftover
  dsimp only
  generalize min rest equity / unit = gross
  split
  next h => exact complementary_floor _ _ _ (by omega) hl
  next h =>
    by_cases hp : principal = 0
    · simp [retained,hp]
    by_cases hg : gross = 0
    · simp [hg,retained,cdiv]
    have eq : principal = live := by omega
    simp [retained,eq,cdiv]

/-- The old one-atom-plus-one-unit bound applies to pure rounding AFTER
    accounting for the receipt burn. It does not cap the retained ownership. -/
theorem outside_with_forfeiture {x : Input} {unit live principal : ℕ}
    (hS : 0 < x.supply) (hu : 0 < unit) (hl : live ≤ principal) :
    let credit := leftover unit live principal x.settle.rest x.equity
    let keep := retained (x.settle.rest / unit) live principal
    ∃ e < x.supply * (unit + 1), x.supply * x.worth x.settle.debt =
      x.settle.shares * x.outside + x.supply * ((credit+keep) * unit) + e := by
  have split := leftover_split (unit := unit) (rest := x.settle.rest) (equity := x.equity) hl
  rw [min_eq_left x.settle_rest_le] at split
  have h := outside_lt (x := x) (receipts := live) hS hu
  simp only [leftover, ne_eq, not_true_eq_false, and_false, ite_false, min_eq_left x.settle_rest_le] at h
  dsimp only
  rw [split]
  exact h

theorem retained_half (n : ℕ) : retained (2*n) 1 2 = n := by
  simp [retained, cdiv]

/-- If the rest cannot fund the debt reduction, equality at half stays
    invested. Above half the vault instead receives its equity as leftover. -/
theorem unfunded_cases {x : Input} (he : x.equity ≠ 0)
    (hs : x.short) (hd : x.c1.2 < x.c0.2) (hr : x.rest0 < x.drop) :
    x.settle = if x.equity / 2 < x.rest0 then ⟨0,0,0,x.equity⟩
      else ⟨x.sh,x.c0.1,x.c0.2,x.rest0⟩ := by
  have no : x.left = none := by unfold Input.left; rw [ite_eq_right (not_le.mpr hr)]
  by_cases half : x.equity / 2 < x.rest0 <;>
    simp [Input.settle,he,Input.place,hs,hd,Input.takes,no,half]

/-- The non-live remainder contains two terms: the exact forfeited
fraction and the live holders' unpayable fraction. No recipient is assumed. -/
theorem retained_components (gross live principal : ℕ)
    (hp : 0 < principal) (hl : live ≤ principal) :
    retained gross live principal * principal =
      gross * (principal-live) + (gross * live) % principal := by
  have h := congrArg (fun x => x * principal) (complementary_floor gross live principal hp hl)
  rw [Nat.add_mul] at h
  have parts := Nat.mod_add_div (gross * live) principal
  rw [Nat.mul_comm principal] at parts
  have le := Nat.mul_le_mul_left gross hl
  rw [Nat.mul_sub]
  omega

/-- If the share ratio stays fixed, two separately rounded live allocations
    underpay the floor of the combined entitlement by at most one unit. -/
theorem split_credit (a b live principal : ℕ) (hp : 0 < principal) :
    let x := a * live / principal + b * live / principal
    x ≤ (a+b) * live / principal ∧ (a+b) * live / principal ≤ x+1 := by
  dsimp only
  have ha := Nat.div_mul_le_self (a*live) principal
  have hb := Nat.div_mul_le_self (b*live) principal
  have ha' := Nat.lt_div_mul_add (a := a*live) hp
  have hb' := Nat.lt_div_mul_add (a := b*live) hp
  constructor
  · rw [Nat.le_div_iff_mul_le hp, Nat.add_mul, Nat.add_mul]
    exact Nat.add_le_add ha hb
  · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hp]
    simp only [Nat.add_mul, Nat.succ_mul]
    omega

/-- A shortfall measured after a rebuild includes the change between the two
    ownership bases. An allowance at the first basis does not bind that change. -/
theorem shortfall_change (debt initial final allowance : ℕ) :
    debt - final > allowance ↔
      (debt : ℤ) - initial + ((initial : ℤ) - final) > allowance := by omega

/-- Cash-backed protocol revenue is distinct from the live credit.
The split removes each whole unit once. The protocol part is not a
second holder payment or a second debit when pending revenue is booked. -/
theorem funded_allocation (gross live principal cash pending credited : ℕ)
    (hp : 0 < principal) (hl : live ≤ principal)
    (backed : retained gross live principal ≤ cash) :
    let h := gross * live / principal
    let f := retained gross live principal
    cash - f + (pending + f) = cash + pending ∧
      credited + h + (pending + f) = credited + pending + gross := by
  have split := complementary_floor gross live principal hp hl
  dsimp only
  omega

end Dusk.Settlement
