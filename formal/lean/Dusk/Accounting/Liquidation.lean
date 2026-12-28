import Dusk.Accounting.Debt

/-!
# Liquidation

`state/borrow_position.rs` and `transitions/flash_liquidation.rs`.
-/

namespace Dusk

namespace Liquidation

/-! ## Close factor, eligibility and rates -/

/-- `liquidation_close_factor_cap`. -/
def closeFactor (amount factor : ℕ) : ℕ :=
  min (amount / 10000 * factor + amount % 10000 * factor / 10000) (amount - 1)

/-- The split product is the exact floor, and a partial always leaves a share behind. -/
theorem closeFactor_eq {amount factor : ℕ} :
    closeFactor amount factor = min (amount * factor / 10000) (amount - 1) ∧
      (0 < amount → closeFactor amount factor < amount) := by
  have h : amount / 10000 * factor + amount % 10000 * factor / 10000 = amount * factor / 10000 := by
    have h1 := Nat.div_add_mod amount 10000
    calc amount / 10000 * factor + amount % 10000 * factor / 10000
        = (10000 * (amount / 10000 * factor) + amount % 10000 * factor) / 10000 := by
          rw [Nat.mul_add_div (by norm_num)]
      _ = (10000 * (amount / 10000) + amount % 10000) * factor / 10000 := by ring_nf
      _ = _ := by rw [h1]
  unfold closeFactor
  rw [h]
  exact ⟨rfl, fun h0 => by omega⟩

/-- `eligible`, for a maintenance rate `m` out of 10,000. -/
def eligible (value debt m : ℕ) : Prop :=
  0 < debt ∧ (value ≤ debt ∨ (value - debt) * 10000 ≤ value * m)

instance {value debt m : ℕ} : Decidable (eligible value debt m) := by unfold eligible; infer_instance

/-- `distress_progress_bps`. -/
def progress (value debt m : ℕ) : ℕ :=
  if debt = 0 then 0
  else if value ≤ debt then 10000
  else (value * m - (value - debt) * 10000) * 10000 / (value * m)

/-- Progress stays in `[0, 10000]`, so the `as u16` cast drops nothing, and its divisor is
never zero. -/
theorem progress_le {value debt m : ℕ} (hm : 0 < m) :
    progress value debt m ≤ 10000 ∧ (0 < debt → debt < value → 0 < value * m) := by
  constructor
  · unfold progress
    split
    · norm_num
    split
    · exact le_rfl
    · exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (Nat.sub_le _ _))
  · intro _ h
    exact Nat.mul_pos (by omega) hm

/-- More debt against the same collateral never lowers the discount. -/
theorem progress_mono {value debt debt' m : ℕ} (h : debt ≤ debt') :
    progress value debt m ≤ progress value debt' m := by
  unfold progress
  rcases Nat.eq_zero_or_pos debt with h0 | h0
  · rw [ite_eq_left h0]; exact Nat.zero_le _
  rw [ite_eq_right h0.ne', ite_eq_right (by omega : debt' ≠ 0)]
  by_cases h1 : value ≤ debt'
  · rw [ite_eq_left h1]
    split
    · exact le_rfl
    · exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (Nat.sub_le _ _))
  · rw [ite_eq_right h1, ite_eq_right (by omega)]
    apply Nat.div_le_div_right
    apply Nat.mul_le_mul_right
    omega

/-- The buyer discount is between 0.5% and 5%, the caller reward at most 1%. -/
theorem rates_bounds {value debt m : ℕ} (hm : 0 < m) :
    50 ≤ 50 + 450 * progress value debt m / 10000 ∧ 50 + 450 * progress value debt m / 10000 ≤ 500 ∧
      100 * progress value debt m / 10000 ≤ 100 := by
  have := (progress_le (value := value) (debt := debt) hm).1
  omega

/-! ## Collateral released for a fill -/

theorem cdiv_cdiv {a b c : ℕ} (hb : 0 < b) (hc : 0 < c) : cdiv (cdiv a b) c = cdiv a (b * c) := by
  have hbc : 0 < b * c := Nat.mul_pos hb hc
  apply le_antisymm
  · rw [cdiv_le_iff hc, cdiv_le_iff hb]
    calc a ≤ cdiv a (b * c) * (b * c) := (cdiv_le_iff hbc).1 le_rfl
      _ = cdiv a (b * c) * c * b := by ring
  · rw [cdiv_le_iff hbc]
    calc a ≤ cdiv a b * b := (cdiv_le_iff hb).1 le_rfl
      _ ≤ cdiv (cdiv a b) c * c * b := Nat.mul_le_mul_right _ ((cdiv_le_iff hc).1 le_rfl)
      _ = _ := by ring

/-- `flash_collateral_debit_at_price` before the transfer-fee gross-up, in raw collateral
atoms. `obligation` is at the market amount scale and `g` is that scale per raw atom. -/
def debit (S obligation discount price g : ℕ) : ℕ :=
  cdiv (cdiv (obligation * (10000 * S)) (price * (10000 - discount))) g

/-- The overflow path of the code, with the price and the discount divided out in turn. -/
theorem debit_overflow_path {S obligation discount price g : ℕ} (hd : discount < 10000) (hp : 0 < price) :
    cdiv (cdiv (cdiv (obligation * (10000 * S)) price * 1) (10000 - discount)) g =
      debit S obligation discount price g := by
  unfold debit
  rw [Nat.mul_one, cdiv_cdiv hp (by omega)]

/-- **The debit is the least whole number of collateral atoms worth the discounted
obligation**, whatever path computed it. -/
theorem debit_minimal {S obligation discount price g n : ℕ} (hd : discount < 10000)
    (hp : 0 < price) (hg : 0 < g) :
    debit S obligation discount price g ≤ n ↔
      obligation * 10000 * S ≤ n * g * price * (10000 - discount) := by
  unfold debit
  rw [cdiv_cdiv (Nat.mul_pos hp (by omega)) hg, cdiv_le_iff (by positivity [show 0 < 10000 - discount by omega])]
  constructor <;> intro h
  · calc obligation * 10000 * S = obligation * (10000 * S) := by ring
      _ ≤ _ := h
      _ = _ := by ring
  · calc obligation * (10000 * S) = obligation * 10000 * S := by ring
      _ ≤ _ := h
      _ = _ := by ring

/-- One fill releases less than one collateral atom beyond the fractional quote. -/
theorem debit_excess {S obligation discount price g : ℕ} (hd : discount < 10000)
    (hp : 0 < price) (hg : 0 < g) (h0 : 0 < debit S obligation discount price g) :
    (debit S obligation discount price g - 1) * g * price * (10000 - discount) <
      obligation * 10000 * S := by
  by_contra hc
  push Not at hc
  have := (debit_minimal (n := debit S obligation discount price g - 1) hd hp hg).2 hc
  omega

/-! ## Health improvement -/

/-- `improves`: debt per unit of collateral value must fall. Without collateral on either
side only a full repayment counts. -/
def improves (value debt value' debt' : ℕ) : Prop :=
  debt' = 0 ∨ (0 < value ∧ 0 < value' ∧ debt' * value < debt * value')

instance {value debt value' debt' : ℕ} : Decidable (improves value debt value' debt') := by
  unfold improves; infer_instance

/-- **Whether a fill improves health does not depend on its size.** Before rounding, a fill
that repays `r` and releases collateral worth `r · k` (here `k = (1 + fee) / (1 - discount)`)
improves health exactly when the collateral covers the debt `k` times. -/
theorem improves_iff {value debt r k : ℚ} (hr : 0 < r) :
    (debt - r) * value < debt * (value - r * k) ↔ debt * k < value := by
  constructor
  · intro h
    have h1 : 0 < r * (value - debt * k) := by nlinarith
    have h2 := (mul_pos_iff_of_pos_left hr).1 h1
    linarith
  · intro h
    have : 0 < r * (value - debt * k) := mul_pos hr (by linarith)
    nlinarith

/-! ## Fees and losses -/

/-- `liquidation_fee`: three percent, rounded up. -/
def fee (repaid cap : ℕ) : ℕ := min (cdiv (repaid * 300) 10000) cap

/-- Splitting a fill never lowers the fee, and every positive fill pays one. -/
theorem fee_split {a b : ℕ} :
    cdiv ((a + b) * 300) 10000 ≤ cdiv (a * 300) 10000 + cdiv (b * 300) 10000 ∧
      (0 < a → 0 < cdiv (a * 300) 10000) := by
  constructor
  · rw [cdiv_le_iff (by norm_num), add_mul, add_mul]
    exact Nat.add_le_add ((cdiv_le_iff (by norm_num)).1 le_rfl) ((cdiv_le_iff (by norm_num)).1 le_rfl)
  · intro h
    by_contra hc
    have := (cdiv_le_iff (p := a * 300) (d := 10000) (q := 0) (by norm_num)).1 (by omega)
    omega

/-- A full close divides the purchase price into repayment, fee and owner surplus. -/
theorem fullClose_conserved {purchase debt : ℕ} :
    let repayment := min purchase debt
    let surplus := purchase - repayment
    let charge := fee repayment surplus
    charge ≤ surplus ∧ repayment + charge + (surplus - charge) = purchase ∧
      (0 < surplus - charge → repayment = debt) := by
  intro repayment surplus charge
  have h1 : charge ≤ surplus := min_le_right _ _
  refine ⟨h1, by omega, fun h => by omega⟩

/-- `LiquidationLossAllocation::quote` accounts for every atom of debt and of recovery. -/
theorem loss_conserved {principal debt recovery : ℕ} (h : principal ≤ debt) :
    let principalRepaid := min principal recovery
    let interest := debt - principal
    let interestPaid := min interest (recovery - principal)
    let writtenOff := principal - principalRepaid
    let canceled := interest - interestPaid
    let surplus := recovery - debt
    principalRepaid + interestPaid + writtenOff + canceled = debt ∧
      principalRepaid + interestPaid + surplus = recovery ∧
        (0 < writtenOff → interestPaid = 0 ∧ surplus = 0) := by
  intro principalRepaid interest interestPaid writtenOff canceled surplus
  omega

/-- `bounded_repayment`: the shares bought with a cash bound never cost more than the bound,
and the position's debt falls by no more than the cash. -/
theorem repayment_le {N index limit shares : ℕ} (hN : 0 < N) :
    let burned := min (limit * N / index) shares
    let cash := cdiv (burned * index) N
    cash ≤ limit ∧ shares * index / N - (shares - burned) * index / N ≤ cash := by
  intro burned cash
  have h1 : burned * index ≤ limit * N :=
    (Nat.mul_le_mul_right _ (min_le_left _ _)).trans (Nat.div_mul_le_self _ _)
  refine ⟨(cdiv_le_iff hN).2 h1, ?_⟩
  have hb : burned ≤ shares := min_le_right _ _
  obtain ⟨rest, hrest⟩ := Nat.exists_eq_add_of_le hb
  have hsub : shares - burned = rest := by omega
  rw [hsub, Nat.sub_le_iff_le_add, ← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hN, Nat.succ_eq_add_one]
  have h2 : burned * index ≤ cash * N := (cdiv_le_iff hN).1 le_rfl
  have h3 := Nat.lt_div_mul_add (a := rest * index) hN
  calc shares * index = burned * index + rest * index := by rw [hrest]; ring
    _ < cash * N + (rest * index / N * N + N) := Nat.add_lt_add_of_le_of_lt h2 h3
    _ = _ := by ring

end Liquidation

end Dusk
