import Dusk.Arithmetic.MulDiv
import Mathlib.Tactic.Ring
import Mathlib.Tactic.Linarith

/-!
# Debt shares

`transitions/lending/debt.rs` and `accrual.rs`. Debt is one aggregate bucket of
indexed shares; positions own part of it. `NAD` is written `N`, so that the
proofs hold for every scale.

Every checked operation in this file either returns the exact value or rejects
the transition, so the models are over `ℕ`.
-/

namespace Dusk

namespace Debt

variable {N i s t a m : ℕ}

/-- `Debt::debt_to_shares`. -/
def toShares (N amount i : ℕ) : ℕ := (amount * N + (i - 1)) / i

/-- `Debt::shares_to_debt`. -/
def ofShares (N shares i : ℕ) : ℕ := shares * i / N

/-- A borrower always owes at least what was received. -/
theorem le_ofShares_toShares (hN : 0 < N) (hi : 0 < i) : a ≤ ofShares N (toShares N a i) i := by
  unfold ofShares toShares
  rw [Nat.le_div_iff_mul_le hN]
  have := Nat.lt_div_mul_add (a := a * N + (i - 1)) hi
  omega

/-- One share less would owe less than was received, so no share is charged in excess. -/
theorem ofShares_pred_lt (hN : 0 < N) (hi : 0 < i) (ha : 0 < a) :
    ofShares N (toShares N a i - 1) i < a := by
  unfold ofShares toShares
  rw [Nat.div_lt_iff_lt_mul hN]
  have h1 : (a * N + (i - 1)) / i * i ≤ a * N + (i - 1) := Nat.div_mul_le_self _ _
  have h2 : 0 < a * N := by positivity
  rw [Nat.sub_mul, one_mul]
  omega

theorem ofShares_mono (h : s ≤ t) : ofShares N s i ≤ ofShares N t i :=
  Nat.div_le_div_right (Nat.mul_le_mul_right _ h)

theorem ofShares_mono_index {j : ℕ} (h : i ≤ j) : ofShares N s i ≤ ofShares N s j :=
  Nat.div_le_div_right (Nat.mul_le_mul_left _ h)

/-- Splitting shares never creates debt … -/
theorem ofShares_add_le (hN : 0 < N) :
    ofShares N s i + ofShares N t i ≤ ofShares N (s + t) i := by
  unfold ofShares
  rw [Nat.le_div_iff_mul_le hN, add_mul, add_mul]
  exact Nat.add_le_add (Nat.div_mul_le_self _ _) (Nat.div_mul_le_self _ _)

/-- … and loses at most one unit. -/
theorem ofShares_le_add (hN : 0 < N) :
    ofShares N (s + t) i ≤ ofShares N s i + ofShares N t i + 1 := by
  unfold ofShares
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hN, add_mul]
  have h1 := Nat.lt_div_mul_add (a := s * i) hN
  have h2 := Nat.lt_div_mul_add (a := t * i) hN
  calc s * i + t * i < s * i / N * N + N + (t * i / N * N + N) := by omega
    _ = (s * i / N + t * i / N + 1).succ * N := by rw [Nat.succ_eq_add_one]; ring

/-- The debts of all positions never exceed the aggregate debt. -/
theorem sum_ofShares_le (hN : 0 < N) (shares : List ℕ) :
    (shares.map fun s => ofShares N s i).sum ≤ ofShares N shares.sum i := by
  induction shares with
  | nil => simp
  | cons s rest ih =>
    simp only [List.map_cons, List.sum_cons]
    exact (Nat.add_le_add_left ih _).trans (ofShares_add_le hN)

/-! ## Repayment -/

/-- Aggregate debt removed by burning `n` of `aggregate` shares. -/
def reduction (N aggregate i n : ℕ) : ℕ := ofShares N aggregate i - ofShares N (aggregate - n) i

/-- The share selection of `Debt::repayment_for_max`. -/
def burnFor (N position aggregate i m : ℕ) : ℕ :=
  let n := min (m * N / i) position
  if n < position ∧ reduction N aggregate i (n + 1) ≤ m then n + 1 else n

theorem reduction_mono {aggregate n k : ℕ} (h : n ≤ k) :
    reduction N aggregate i n ≤ reduction N aggregate i k :=
  Nat.sub_le_sub_left (ofShares_mono (Nat.sub_le_sub_left h _)) _

theorem le_reduction (hN : 0 < N) {aggregate n : ℕ} (h : n ≤ aggregate) :
    ofShares N n i ≤ reduction N aggregate i n := by
  have := ofShares_add_le (N := N) (i := i) (s := aggregate - n) (t := n) hN
  rw [Nat.sub_add_cancel h] at this
  unfold reduction; omega

theorem reduction_le (hN : 0 < N) {aggregate n : ℕ} (h : n ≤ aggregate) :
    reduction N aggregate i n ≤ ofShares N n i + 1 := by
  have := ofShares_le_add (N := N) (i := i) (s := aggregate - n) (t := n) hN
  rw [Nat.sub_add_cancel h] at this
  unfold reduction; omega

/-- Burning `n` shares worth at most `m` whole units never removes more than `m`. -/
theorem reduction_le_of_mul_le (hN : 0 < N) {aggregate n : ℕ} (hn : n ≤ aggregate)
    (h : n * i ≤ m * N) : reduction N aggregate i n ≤ m := by
  unfold reduction ofShares
  rw [Nat.sub_le_iff_le_add, ← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hN]
  have h1 := Nat.lt_div_mul_add (a := (aggregate - n) * i) hN
  have h2 : aggregate * i = (aggregate - n) * i + n * i := by
    rw [← add_mul, Nat.sub_add_cancel hn]
  calc aggregate * i < (aggregate - n) * i / N * N + N + m * N := by omega
    _ = (m + (aggregate - n) * i / N).succ * N := by rw [Nat.succ_eq_add_one]; ring

/-- The chosen burn never charges more than the caller's maximum. -/
theorem burnFor_cash_le (hN : 0 < N) {position aggregate : ℕ} (hp : position ≤ aggregate) :
    burnFor N position aggregate i m ≤ position ∧
      reduction N aggregate i (burnFor N position aggregate i m) ≤ m := by
  unfold burnFor
  dsimp only
  split
  · rename_i h; exact ⟨h.1, h.2⟩
  · refine ⟨min_le_right _ _, reduction_le_of_mul_le hN ((min_le_right _ _).trans hp) ?_⟩
    exact (Nat.mul_le_mul_right _ (min_le_left _ _)).trans (Nat.div_mul_le_self _ _)

/-- No larger burn fits the maximum: with the index at least one, the adjacent
candidate is the only other one that has to be tried. -/
theorem burnFor_max (hN : 0 < N) (hi : N ≤ i) {position aggregate n : ℕ} (hp : position ≤ aggregate)
    (hn : n ≤ position) (h : reduction N aggregate i n ≤ m) :
    n ≤ burnFor N position aggregate i m := by
  have hi0 : 0 < i := lt_of_lt_of_le hN hi
  -- Two shares past the floor candidate always cost more than `m`.
  have hbound : n ≤ m * N / i + 1 := by
    by_contra hc
    push Not at hc
    have h1 : m * N < (m * N / i + 1) * i := (Nat.div_lt_iff_lt_mul hi0).1 (Nat.lt_succ_self _)
    have h2 : (m * N / i + 2) * i ≤ n * i := Nat.mul_le_mul_right _ hc
    have h3 : (m * N / i + 2) * i = (m * N / i + 1) * i + i := by ring
    have h4 : m + 1 ≤ ofShares N n i := by
      unfold ofShares
      rw [Nat.le_div_iff_mul_le hN]
      have : (m + 1) * N = m * N + N := by ring
      omega
    have := le_reduction (N := N) (i := i) hN (hn.trans hp)
    omega
  unfold burnFor
  dsimp only
  split
  · rename_i hc
    rcases Nat.le_total (m * N / i) position with hle | hle
    · rw [min_eq_left hle]; exact hbound
    · rw [min_eq_right hle]; omega
  · rename_i hc
    by_contra hgt
    push Not at hgt
    apply hc
    refine ⟨lt_of_lt_of_le hgt hn, (reduction_mono hgt).trans h⟩

/-- Any sequence of repayments removes exactly the aggregate debt difference:
splitting a repayment changes nothing. -/
theorem reduction_split {aggregate n k : ℕ} :
    reduction N aggregate i n + reduction N (aggregate - n) i k =
      reduction N aggregate i (n + k) := by
  have h1 : ofShares N (aggregate - n) i ≤ ofShares N aggregate i := ofShares_mono (Nat.sub_le _ _)
  have h2 : ofShares N (aggregate - n - k) i ≤ ofShares N (aggregate - n) i :=
    ofShares_mono (Nat.sub_le _ _)
  unfold reduction
  rw [← Nat.sub_sub] at *
  omega

/-- The debt taken off a position and the cash paid differ by at most one unit. -/
theorem position_reduction_near (hN : 0 < N) {position aggregate n : ℕ} (hp : position ≤ aggregate)
    (hn : n ≤ position) :
    reduction N position i n ≤ reduction N aggregate i n + 1 ∧
      reduction N aggregate i n ≤ reduction N position i n + 1 := by
  have a1 := le_reduction (N := N) (i := i) hN hn
  have a2 := reduction_le (N := N) (i := i) hN hn
  have b1 := le_reduction (N := N) (i := i) hN (hn.trans hp)
  have b2 := reduction_le (N := N) (i := i) hN (hn.trans hp)
  omega

/-! ## Principal and interest -/

/-- `realized_interest_split`: the principal part of a repayment. -/
def principalPaid (repaid debt principal : ℕ) : ℕ :=
  if repaid = 0 then 0 else if repaid = debt then principal else principal * repaid / debt

theorem principalPaid_le {repaid debt principal : ℕ} (hp : principal ≤ debt) (hr : repaid ≤ debt) :
    principalPaid repaid debt principal ≤ repaid ∧ principalPaid repaid debt principal ≤ principal := by
  unfold principalPaid
  split
  · exact ⟨Nat.zero_le _, Nat.zero_le _⟩
  split
  · rename_i h; subst h; exact ⟨hp, le_rfl⟩
  · have hd : 0 < debt := by omega
    constructor
    · apply Nat.div_le_of_le_mul; exact Nat.mul_le_mul_right _ hp
    · apply Nat.div_le_of_le_mul; rw [mul_comm]; exact Nat.mul_le_mul_right _ hr

/-- A repayment keeps `principal ≤ debt`, and closing the debt closes the principal. -/
theorem principalPaid_remaining {repaid debt principal : ℕ} (hp : principal ≤ debt)
    (hr : repaid ≤ debt) :
    principal - principalPaid repaid debt principal ≤ debt - repaid := by
  unfold principalPaid
  split
  · rename_i h; subst h; simpa using hp
  split
  · omega
  · have hd : 0 < debt := by omega
    rw [Nat.sub_le_iff_le_add, ← Nat.lt_succ_iff]
    -- `principal (debt - repaid) ≤ debt (debt - repaid)`.
    have h1 := Nat.lt_div_mul_add (a := principal * repaid) hd
    have h2 : principal * (debt - repaid) ≤ debt * (debt - repaid) := Nat.mul_le_mul_right _ hp
    have h3 : principal * debt = principal * (debt - repaid) + principal * repaid := by
      rw [← Nat.mul_add, Nat.sub_add_cancel hr]
    refine Nat.lt_of_mul_lt_mul_right (a := debt) ?_
    calc principal * debt < debt * (debt - repaid) + (principal * repaid / debt * debt + debt) := by omega
      _ = (debt - repaid + principal * repaid / debt).succ * debt := by rw [Nat.succ_eq_add_one]; ring

/-- Interest is rounded up: the interest paid is the exact share, rounded up. -/
theorem interest_rounds_up {repaid debt principal : ℕ} (hp : principal ≤ debt) (hr : repaid ≤ debt) :
    (debt - principal) * repaid ≤ (repaid - principalPaid repaid debt principal) * debt := by
  have hle := (principalPaid_le hp hr).1
  rw [Nat.sub_mul, Nat.sub_mul, mul_comm repaid debt]
  apply Nat.sub_le_sub_left
  unfold principalPaid
  split
  · simp
  split
  · rename_i h; subst h; exact le_rfl
  · exact Nat.div_mul_le_self _ _

/-- New borrowing keeps `principal ≤ debt` for a position. -/
theorem principal_le_after_borrow (hN : 0 < N) (hi : 0 < i) {principal : ℕ}
    (h : principal ≤ ofShares N s i) :
    principal + a ≤ ofShares N (s + toShares N a i) i :=
  (Nat.add_le_add h (le_ofShares_toShares hN hi)).trans (ofShares_add_le hN)

/-! ### Principal of a borrow position

A borrow position remembers its principal `P₀` and its shares `S₀` right after its last loan. -/

/-- `principal_for_share_burn`: the principal that leaves with `n` of `shares`. -/
def principalFor (P₀ S₀ principal shares n : ℕ) : ℕ :=
  if n = shares then principal else principal - P₀ * (shares - n) / S₀

/-- **What stays depends only on the shares that stay**, however many repayments and partial
liquidations it took. -/
theorem principalFor_rest {P₀ S₀ shares n : ℕ} (hn : n ≤ shares) :
    P₀ * shares / S₀ - principalFor P₀ S₀ (P₀ * shares / S₀) shares n = P₀ * (shares - n) / S₀ := by
  unfold principalFor
  split
  · rename_i h; subst h; simp
  · have h : P₀ * (shares - n) / S₀ ≤ P₀ * shares / S₀ :=
      Nat.div_le_div_right (Nat.mul_le_mul_left _ (Nat.sub_le _ _))
    exact Nat.sub_sub_self h

/-- Principal stays within the debt while the index grows. -/
theorem principal_le_debt {P₀ S₀ shares i₀ : ℕ} (hN : 0 < N) (hS : 0 < S₀) (h : P₀ ≤ ofShares N S₀ i₀) (hi : i₀ ≤ i) :
    P₀ * shares / S₀ ≤ ofShares N shares i := by
  unfold ofShares at *
  have h1 : P₀ * N ≤ S₀ * i := ((Nat.le_div_iff_mul_le hN).1 h).trans (Nat.mul_le_mul_left _ hi)
  rw [Nat.le_div_iff_mul_le hN]
  apply Nat.le_of_mul_le_mul_right (c := S₀) _ hS
  calc P₀ * shares / S₀ * N * S₀ = P₀ * shares / S₀ * S₀ * N := by ring
    _ ≤ P₀ * shares * N := Nat.mul_le_mul_right _ (Nat.div_mul_le_self _ _)
    _ = P₀ * N * shares := by ring
    _ ≤ S₀ * i * shares := Nat.mul_le_mul_right _ h1
    _ = _ := by ring

/-- **The program's checks on the removed principal can't fail**: it is at most one atom more than
the cash that leaves the aggregate, and a full burn removes no more than that cash. -/
theorem principalFor_le {P₀ S₀ shares n i₀ aggregate : ℕ} (hN : 0 < N) (hS : 0 < S₀) (h : P₀ ≤ ofShares N S₀ i₀)
    (hi : i₀ ≤ i) (hn : n ≤ shares) (ha : shares ≤ aggregate) :
    principalFor P₀ S₀ (P₀ * shares / S₀) shares n ≤ reduction N aggregate i n + 1 ∧
      (n = shares → principalFor P₀ S₀ (P₀ * shares / S₀) shares n ≤ reduction N aggregate i n) := by
  have hr : ofShares N n i ≤ reduction N aggregate i n := le_reduction hN (hn.trans ha)
  have hd : P₀ * n / S₀ ≤ ofShares N n i := principal_le_debt hN hS h hi
  have full : n = shares → principalFor P₀ S₀ (P₀ * shares / S₀) shares n ≤ reduction N aggregate i n := by
    intro e
    unfold principalFor
    rw [ite_eq_left e, ← e]
    exact hd.trans hr
  refine ⟨?_, full⟩
  rcases eq_or_ne n shares with e | e
  · exact (full e).trans (Nat.le_succ _)
  · unfold principalFor
    rw [ite_eq_right e]
    have h1 : P₀ * shares / S₀ ≤ P₀ * (shares - n) / S₀ + P₀ * n / S₀ + 1 := by
      have e2 : P₀ * shares = P₀ * (shares - n) + P₀ * n := by rw [← Nat.mul_add, Nat.sub_add_cancel hn]
      rw [e2, Nat.add_div hS]
      split
      · exact le_rfl
      · exact Nat.le_succ _
    rw [Nat.sub_le_iff_le_add]
    calc P₀ * shares / S₀ ≤ P₀ * (shares - n) / S₀ + P₀ * n / S₀ + 1 := h1
      _ ≤ P₀ * (shares - n) / S₀ + reduction N aggregate i n + 1 :=
          Nat.add_le_add_right (Nat.add_le_add_left (hd.trans hr) _) _
      _ = _ := by ring

/-- Unrealized interest of the aggregate bucket. -/
def unrealized (debt principal : ℕ) : ℕ := debt - min principal debt

/-- The guard `aggregate_interest_after ≤ aggregate_interest_before + 1` of
`isolated_clearance_for_max` can never reject a repayment. Here `cash` leaves the
aggregate debt, `reduced` leaves the position and `paid` leaves principal. -/
theorem clearance_guard {debt principal cash reduced paid : ℕ} (hc : cash ≤ debt)
    (hr : reduced ≤ cash + 1) (hp : paid ≤ reduced) :
    unrealized (debt - cash) (principal - paid) ≤ unrealized debt principal + 1 ∧
      unrealized debt principal - unrealized (debt - cash) (principal - paid) ≤ cash := by
  unfold unrealized
  omega

/-! ## The borrow index -/

/-- `unbounded_accrual_index`, with `D = NAD · MS_PER_YEAR` and `B = BPS_DENOMINATOR`. -/
def accrue (D B index remainder apr markup : ℕ) : ℕ × ℕ :=
  let whole := index * apr / D
  let part := index * apr % D
  let fraction := whole * markup % B * D + part * (B + markup) + remainder
  (index + whole + whole * markup / B + fraction / (D * B), fraction % (D * B))

/-- No interest is dropped: index growth and carried remainder are exactly
`index · apr · (1 + markup)` over the denominator. -/
theorem accrue_exact {D B index remainder apr markup : ℕ} :
    let next := accrue D B index remainder apr markup
    next.1 * (D * B) + next.2 = index * (D * B) + index * apr * (B + markup) + remainder := by
  intro next
  simp only [next, accrue]
  have h1 := Nat.div_add_mod (index * apr) D
  have h2 := Nat.div_add_mod (index * apr / D * markup) B
  set whole := index * apr / D with hw
  set part := index * apr % D with hpart
  set mw := whole * markup / B with hmw
  set mf := whole * markup % B with hmf
  have h3 := Nat.div_add_mod (mf * D + part * (B + markup) + remainder) (D * B)
  calc _ = (index + whole + mw) * (D * B) +
        (D * B * ((mf * D + part * (B + markup) + remainder) / (D * B)) +
          (mf * D + part * (B + markup) + remainder) % (D * B)) := by ring
    _ = (index + whole + mw) * (D * B) + (mf * D + part * (B + markup) + remainder) := by rw [h3]
    _ = index * (D * B) + (D * whole + part) * B + (B * mw + mf) * D + part * markup + remainder := by
        ring
    _ = index * (D * B) + (D * whole + part) * B + whole * markup * D + part * markup + remainder := by
        rw [h2]
    _ = index * (D * B) + (D * whole + part) * (B + markup) + remainder := by ring
    _ = _ := by rw [h1]

theorem accrue_remainder_lt {D B index remainder apr markup : ℕ} (hD : 0 < D) (hB : 0 < B) :
    (accrue D B index remainder apr markup).2 < D * B :=
  Nat.mod_lt _ (Nat.mul_pos hD hB)

/-- Without a carried remainder the index grows by the plain floor. -/
theorem accrue_zero {D B index apr markup : ℕ} (hD : 0 < D) (hB : 0 < B) :
    (accrue D B index 0 apr markup).1 = index + index * apr * (B + markup) / (D * B) := by
  have h : (accrue D B index 0 apr markup).1 * (D * B) + (accrue D B index 0 apr markup).2 =
      index * (D * B) + index * apr * (B + markup) := accrue_exact
  have hr : (accrue D B index 0 apr markup).2 < D * B := accrue_remainder_lt hD hB
  have hP : 0 < D * B := Nat.mul_pos hD hB
  generalize accrue D B index 0 apr markup = r at *
  generalize D * B = P at *
  rw [← Nat.mul_add_div hP, mul_comm P, ← h, Nat.add_comm, Nat.add_mul_div_right _ _ hP,
    Nat.div_eq_of_lt hr, zero_add]

theorem le_accrue {D B index remainder apr markup : ℕ} :
    index ≤ (accrue D B index remainder apr markup).1 :=
  (Nat.le_add_right _ _).trans ((Nat.le_add_right _ _).trans (Nat.le_add_right _ _))

/-- The atom-domain ceiling of `bounded_accrual_index` is exact: an index is within
it if and only if the bucket's debt still fits. -/
theorem index_ceiling_iff {M shares index : ℕ} (hN : 0 < N) (hs : 0 < shares) :
    index ≤ ((M + 1) * N - 1) / shares ↔ ofShares N shares index ≤ M := by
  unfold ofShares
  rw [Nat.le_div_iff_mul_le hs, ← Nat.lt_succ_iff (n := M), Nat.div_lt_iff_lt_mul hN,
    Nat.succ_eq_add_one, mul_comm index]
  have : 0 < (M + 1) * N := by positivity
  omega

end Debt

end Dusk
