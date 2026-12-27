import Dusk.Accounting.Liquidation
import Dusk.Arithmetic.Price
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Positivity

/-!
# Closing a vault for good

`prepare_terminal_hlp_waterfall`, `HlpTerminalWaterfallPlan::consume`, `settle_terminal_hlp_flash`,
`plan_held_hlp_interest` and `credit_hlp_terminal_surplus`, and the part of a vault's gap that a
write-off keeps out of the recovery bonus (`settle_flash_recovery`).

* `plan_le`, `plan_near`: the interest a frozen vault held for its creditors is used up to what is
  missing and never beyond it; when there is enough of it, less than one target atom's value and one
  borrowed atom stay unpaid.
* `returned_covers`, `returned_near`: when a close returns something to the holders, the pool keeps
  what it is owed, at the sale's average price, and less than one target atom more.
* `Close.conserved`, `Close.conserved_near`: debt, bounty and what the holders get are paid by the
  recovery, and by a loss that is booked in full. `flash_conserved`: the same when a buyer pays.
* `credit_split`: what forfeited receipts would have received stays with the pool or the protocol.
* `exempt_seen`: a write-off never widens the gap that the recovery bonus pays for.
-/

namespace Dusk.Terminal

/-! ## Interest held for the creditors -/

/-- `hlp_ema_collateral_value_in_borrowed`, without the borrowed claim: `x` target atoms of `u` units
at the price `p`, in borrowed atoms of `b` units. -/
def mark (u b p x : ℕ) : ℕ := x * u * p / Price.priceScale / b

theorem mark_eq {u b p x : ℕ} : mark u b p x = x * (u * p) / (Price.priceScale * b) := by
  unfold mark; rw [Nat.div_div_eq_div_mul, mul_assoc]

/-- `HeldInterestUse`. -/
structure Use where
  target : ℕ
  borrowed : ℕ
  value : ℕ
  deriving DecidableEq

/-- `plan_held_hlp_interest`. -/
def plan (u b p heldTarget heldBorrowed shortfall : ℕ) : Use :=
  let borrowed := min heldBorrowed shortfall
  let rest := shortfall - borrowed
  if rest = 0 ∨ heldTarget = 0 then ⟨0, borrowed, borrowed⟩
  else if mark u b p heldTarget ≤ rest then ⟨heldTarget, borrowed, borrowed + mark u b p heldTarget⟩
  else
    let used := heldTarget * rest / mark u b p heldTarget
    ⟨used, borrowed, borrowed + mark u b p used⟩

/-- The part of a holding that is worth no more than `R`, where all of it is worth `F > R`. -/
theorem part_worth {H R c m : ℕ} (hm : 0 < m) (hR : R < H * c / m) :
    H * R / (H * c / m) ≤ H ∧ H * R / (H * c / m) * c / m ≤ R ∧
      R * m < (H * R / (H * c / m) * c / m + 1) * m + c := by
  have h1 := Nat.div_mul_le_self (H * c) m
  have h2 := Nat.lt_div_mul_add (a := H * c) hm
  generalize H * c / m = F at *
  have hF : 0 < F := by omega
  have h3 := Nat.div_mul_le_self (H * R) F
  have h4 := Nat.lt_div_mul_add (a := H * R) hF
  refine ⟨Nat.div_le_of_le_mul (by rw [mul_comm F]; exact Nat.mul_le_mul_left _ hR.le), ?_, ?_⟩
  · generalize H * R / F = n at *
    refine Nat.lt_succ_iff.1 ((Nat.div_lt_iff_lt_mul hm).2 ?_)
    rw [Nat.succ_eq_add_one]
    refine Nat.lt_of_mul_lt_mul_right (a := F) ?_
    rcases Nat.eq_zero_or_pos R with rfl | hR0
    · have h5 : n * F ≤ 0 := by simpa using h3
      have h6 : n = 0 := by
        rcases Nat.mul_eq_zero.1 (Nat.le_zero.1 h5) with h | h
        · exact h
        · omega
      rw [h6]; simp only [zero_mul, zero_add, one_mul]; exact Nat.mul_pos hm hF
    calc n * c * F = n * F * c := by ring
      _ ≤ H * R * c := Nat.mul_le_mul_right _ h3
      _ = R * (H * c) := by ring
      _ < R * (F * m + m) := Nat.mul_lt_mul_of_pos_left h2 hR0
      _ = (R * F + R) * m := by ring
      _ ≤ (R * F + F) * m := Nat.mul_le_mul_right _ (by omega)
      _ = _ := by ring
  · have h5 := Nat.lt_div_mul_add (a := H * R / F * c) hm
    generalize H * R / F = n at *
    generalize n * c / m = v at *
    have h6 : R * m < (n + 1) * c := by
      refine Nat.lt_of_mul_lt_mul_right (a := F) ?_
      have h7 : H * R < (n + 1) * F := by rw [add_mul, one_mul]; exact h4
      have hc : 0 < c := by
        rcases Nat.eq_zero_or_pos c with rfl | hc
        · have : F * m ≤ 0 := by simpa using h1
          have := Nat.mul_pos hF hm
          omega
        · exact hc
      calc R * m * F = R * (F * m) := by ring
        _ ≤ R * (H * c) := Nat.mul_le_mul_left _ h1
        _ = H * R * c := by ring
        _ < (n + 1) * F * c := Nat.mul_lt_mul_of_pos_right h7 hc
        _ = _ := by ring
    rw [add_mul, one_mul] at h6 ⊢
    omega

variable {u b p heldTarget heldBorrowed shortfall : ℕ}

theorem part_mark {H R : ℕ} (hb : 0 < b) (hR : R < mark u b p H) :
    H * R / mark u b p H ≤ H ∧ mark u b p (H * R / mark u b p H) ≤ R ∧
      R * (Price.priceScale * b) < (mark u b p (H * R / mark u b p H) + 1) * (Price.priceScale * b) + u * p := by
  have hm : 0 < Price.priceScale * b := Nat.mul_pos (by unfold Price.priceScale; positivity) hb
  rw [mark_eq] at hR
  have h := part_worth hm hR
  simp only [mark_eq]
  exact h

/-- **Held interest never covers more than is missing**, and never more than is held. -/
theorem plan_le (hb : 0 < b) :
    (plan u b p heldTarget heldBorrowed shortfall).value ≤ shortfall ∧
      (plan u b p heldTarget heldBorrowed shortfall).target ≤ heldTarget ∧
        (plan u b p heldTarget heldBorrowed shortfall).borrowed ≤ heldBorrowed := by
  have h0 : min heldBorrowed shortfall ≤ shortfall := min_le_right _ _
  have h1 : min heldBorrowed shortfall ≤ heldBorrowed := min_le_left _ _
  unfold plan
  dsimp only
  split
  · exact ⟨h0, Nat.zero_le _, h1⟩
  split
  · refine ⟨?_, le_rfl, h1⟩
    dsimp only
    omega
  · rename_i h2 h3
    obtain ⟨h4, h5, -⟩ := part_mark hb (Nat.lt_of_not_le h3)
    refine ⟨?_, h4, h1⟩
    dsimp only
    omega

/-- Its value is that of the interest it uses. -/
theorem plan_value : (plan u b p heldTarget heldBorrowed shortfall).value =
    (plan u b p heldTarget heldBorrowed shortfall).borrowed +
      mark u b p (plan u b p heldTarget heldBorrowed shortfall).target := by
  have h0 : mark u b p 0 = 0 := by unfold mark; simp
  unfold plan
  dsimp only
  split
  · dsimp only; rw [h0, add_zero]
  split <;> rfl

/-- What stays missing: either all held interest was used, or less than one target atom's value and
one borrowed atom. -/
theorem plan_near (hb : 0 < b) :
    ((plan u b p heldTarget heldBorrowed shortfall).target = heldTarget ∧
        (plan u b p heldTarget heldBorrowed shortfall).borrowed = heldBorrowed) ∨
      (shortfall - (plan u b p heldTarget heldBorrowed shortfall).value) * (Price.priceScale * b) <
        Price.priceScale * b + u * p := by
  have hm : 0 < Price.priceScale * b := Nat.mul_pos (by unfold Price.priceScale; positivity) hb
  unfold plan
  dsimp only
  split
  · rename_i h
    dsimp only
    rcases Nat.lt_or_ge heldBorrowed shortfall with h1 | h1
    · rw [min_eq_left h1.le] at h ⊢
      left
      exact ⟨by omega, rfl⟩
    · right
      rw [min_eq_right h1, Nat.sub_self, zero_mul]
      omega
  split
  · rename_i h h1
    rw [not_or] at h
    left
    refine ⟨rfl, ?_⟩
    dsimp only
    omega
  · rename_i h h1
    right
    dsimp only
    obtain ⟨-, h2, h3⟩ := part_mark hb (Nat.lt_of_not_le h1)
    generalize mark u b p (heldTarget * (shortfall - min heldBorrowed shortfall) / mark u b p heldTarget) = v at *
    generalize u * p = c at *
    generalize Price.priceScale * b = m at *
    rw [← Nat.sub_sub, Nat.sub_mul]
    rw [add_mul, one_mul] at h3
    omega

/-! ## The loss -/

/-- `LiquidationLossAllocation`. -/
structure Loss where
  principalPaid : ℕ
  interestPaid : ℕ
  principalLost : ℕ
  interestLost : ℕ
  surplus : ℕ
  deriving DecidableEq

/-- `LiquidationLossAllocation::quote`, with the principal capped at the debt as every close does. -/
def Loss.of (principal debt recovery : ℕ) : Loss :=
  let owed := min principal debt
  let interest := debt - owed
  let paid := min interest (recovery - owed)
  ⟨min owed recovery, paid, owed - min owed recovery, interest - paid, recovery - debt⟩

/-- Every atom of the debt and of the recovery is accounted for, and nothing is left over while
anything is lost. -/
theorem Loss.conserved {principal debt recovery : ℕ} :
    let l := Loss.of principal debt recovery
    debt + l.surplus = recovery + l.principalLost + l.interestLost ∧
      l.principalPaid + l.interestPaid + l.principalLost + l.interestLost = debt ∧
        (0 < l.surplus → l.principalLost = 0 ∧ l.interestLost = 0) := by
  intro l
  simp only [l, Loss.of]
  omega

/-- Held interest never makes a surplus. -/
theorem surplus_unheld (hb : 0 < b) {principal debt paid : ℕ}
    (h : 0 < (Loss.of principal debt (paid + (plan u b p heldTarget heldBorrowed (debt - paid)).value)).surplus) :
    (plan u b p heldTarget heldBorrowed (debt - paid)) = ⟨0, 0, 0⟩ ∧ debt < paid := by
  have h1 := (plan_le (u := u) (p := p) (heldTarget := heldTarget) (heldBorrowed := heldBorrowed)
    (shortfall := debt - paid) hb).1
  have h2 : debt < paid + (plan u b p heldTarget heldBorrowed (debt - paid)).value := by
    simp only [Loss.of] at h; omega
  have h3 : debt - paid = 0 := by omega
  refine ⟨?_, by omega⟩
  rw [h3]; unfold plan; simp

/-! ## What goes back in kind -/

/-- The amounts `return_wind_down_remainder` returns, borrowed asset first: the pool keeps `kept`, in the
borrowed asset first and then in target atoms at the sale's average price. -/
def returned (borrowed target sale kept : ℕ) : ℕ × ℕ :=
  if kept ≤ borrowed then (borrowed - kept, target)
  else (0, target - cdiv ((kept - borrowed) * target) sale)

variable {borrowed target sale kept : ℕ}

theorem returned_used (hk : kept ≤ borrowed + sale) (h : borrowed < kept) :
    0 < sale ∧ cdiv ((kept - borrowed) * target) sale ≤ target := by
  have hs : 0 < sale := by omega
  refine ⟨hs, (cdiv_le_iff hs).2 ?_⟩
  rw [mul_comm]
  exact Nat.mul_le_mul_left _ (by omega)

/-- **What the pool keeps is worth what it is owed**, at the price of the sale, and the division is never
by zero. -/
theorem returned_covers (hk : kept ≤ borrowed + sale) :
    (returned borrowed target sale kept).1 ≤ borrowed ∧ (returned borrowed target sale kept).2 ≤ target ∧
      kept * target ≤ (borrowed - (returned borrowed target sale kept).1) * target +
        (target - (returned borrowed target sale kept).2) * sale := by
  unfold returned
  split
  · rename_i h
    dsimp only
    refine ⟨Nat.sub_le _ _, le_rfl, ?_⟩
    rw [Nat.sub_sub_self h]
    omega
  · rename_i h
    have h := Nat.lt_of_not_le h
    obtain ⟨hs, h1⟩ := returned_used (target := target) hk h
    dsimp only
    refine ⟨Nat.zero_le _, Nat.sub_le _ _, ?_⟩
    rw [Nat.sub_sub_self h1, Nat.sub_zero]
    have h2 := (cdiv_le_iff (p := (kept - borrowed) * target) hs).1 le_rfl
    calc kept * target = borrowed * target + (kept - borrowed) * target := by
          rw [← add_mul, Nat.add_sub_cancel' h.le]
      _ ≤ _ := Nat.add_le_add_left h2 _

theorem cdiv_mul_lt {n d : ℕ} (hd : 0 < d) : cdiv n d * d < n + d := by
  rcases Nat.eq_zero_or_pos (cdiv n d) with h | h
  · rw [h, zero_mul]; omega
  · have h1 : ¬cdiv n d ≤ cdiv n d - 1 := by omega
    rw [cdiv_le_iff hd, Nat.sub_mul, one_mul] at h1
    omega

/-- And worth less than one target atom more. -/
theorem returned_near (hk : kept ≤ borrowed + sale) (ht : 0 < target) :
    (borrowed - (returned borrowed target sale kept).1) * target +
      (target - (returned borrowed target sale kept).2) * sale < kept * target + sale + target := by
  unfold returned
  split
  · rename_i h
    dsimp only
    rw [Nat.sub_sub_self h, Nat.sub_self, zero_mul]
    omega
  · rename_i h
    have h := Nat.lt_of_not_le h
    obtain ⟨hs, h1⟩ := returned_used (target := target) hk h
    dsimp only
    rw [Nat.sub_sub_self h1, Nat.sub_zero]
    have h2 := cdiv_mul_lt (n := (kept - borrowed) * target) hs
    calc borrowed * target + cdiv ((kept - borrowed) * target) sale * sale
        < borrowed * target + ((kept - borrowed) * target + sale) := Nat.add_lt_add_left h2 _
      _ = kept * target + sale := by rw [← add_assoc, ← add_mul, Nat.add_sub_cancel' h.le]
      _ ≤ _ := Nat.le_add_right _ _

/-! ## The whole close -/

/-- A vault at its close: the units of an atom of either token, its debt and the principal in it, its
claims on the pool, and the interest held for its creditors. -/
structure Vault where
  unitTarget : ℕ
  unitBorrowed : ℕ
  debt : ℕ
  principal : ℕ
  target : ℕ
  borrowed : ℕ
  heldTarget : ℕ
  heldBorrowed : ℕ

/-- What a close does. -/
structure Close where
  use : Use
  loss : Loss
  /-- Paid to the caller. -/
  bounty : ℕ
  /-- The part of it that comes out of the holders' remainder. -/
  ofHolders : ℕ
  /-- Returned to the holders: borrowed asset, target asset. -/
  back : ℕ × ℕ
  deriving DecidableEq

/-- `prepare_terminal_hlp_waterfall` and `consume`: `price` is the average the claim is valued at, `sale` what
the target claim fetches, `cash` the pool's cash of the borrowed asset, `rate` the caller's share of the
interest that was paid. -/
def close (v : Vault) (price sale cash rate : ℕ) : Close :=
  let recovery := v.borrowed + sale
  let use := plan v.unitTarget v.unitBorrowed price v.heldTarget v.heldBorrowed (v.debt - recovery)
  let loss := Loss.of v.principal v.debt (recovery + use.value)
  let bounty := min (loss.interestPaid * rate / 10000) cash
  let ofHolders := min bounty loss.surplus
  let remainder := loss.surplus - ofHolders
  ⟨use, loss, bounty, ofHolders,
    if remainder = 0 then (0, 0) else returned v.borrowed v.target sale (recovery - remainder)⟩

/-- The pool's loss, before the protocol's part of canceled interest is taken off. -/
def Close.lost (c : Close) : ℕ := c.loss.principalLost + c.loss.interestLost + (c.bounty - c.ofHolders)

variable {v : Vault} {price cash rate : ℕ}

theorem close_loss (hb : 0 < v.unitBorrowed) :
    let c := close v price sale cash rate
    v.debt + c.loss.surplus = v.borrowed + sale + c.use.value + c.loss.principalLost + c.loss.interestLost ∧
      c.ofHolders ≤ c.loss.surplus ∧ c.ofHolders ≤ c.bounty ∧
        (0 < c.loss.surplus → c.use.value = 0 ∧ c.loss.principalLost = 0 ∧ c.loss.interestLost = 0) := by
  intro c
  have h1 := Loss.conserved (principal := v.principal) (debt := v.debt)
    (recovery := v.borrowed + sale +
      (plan v.unitTarget v.unitBorrowed price v.heldTarget v.heldBorrowed (v.debt - (v.borrowed + sale))).value)
  dsimp only at h1
  refine ⟨h1.1, min_le_right _ _, min_le_left _ _, fun h => ⟨?_, h1.2.2 h⟩⟩
  have h2 := surplus_unheld hb h
  change (plan v.unitTarget v.unitBorrowed price v.heldTarget v.heldBorrowed (v.debt - (v.borrowed + sale))).value = 0
  rw [h2.1]

/-- What the holders get back, in borrowed atoms at the price of the sale. -/
noncomputable def Close.worth (c : Close) (target sale : ℕ) : ℚ := c.back.1 + c.back.2 * (sale : ℚ) / target

theorem close_back (hb : 0 < v.unitBorrowed) (ht : 0 < v.target) :
    let c := close v price sale cash rate
    c.back.1 ≤ v.borrowed ∧ c.back.2 ≤ v.target ∧
      c.worth v.target sale ≤ (c.loss.surplus : ℚ) - c.ofHolders ∧
        (c.loss.surplus : ℚ) - c.ofHolders < c.worth v.target sale + (sale : ℚ) / v.target + 1 := by
  intro c
  obtain ⟨h1, h2, -, h4⟩ := close_loss (sale := sale) (price := price) (cash := cash) (rate := rate) hb
  have hT : (0 : ℚ) < v.target := by exact_mod_cast ht
  have e : c.back = if c.loss.surplus - c.ofHolders = 0 then (0, 0)
      else returned v.borrowed v.target sale (v.borrowed + sale - (c.loss.surplus - c.ofHolders)) := rfl
  have hsub : ((c.loss.surplus - c.ofHolders : ℕ) : ℚ) = (c.loss.surplus : ℚ) - c.ofHolders := Nat.cast_sub h2
  rw [← hsub]
  unfold Close.worth
  by_cases h0 : c.loss.surplus - c.ofHolders = 0
  · rw [ite_eq_left h0] at e
    rw [e, h0]
    refine ⟨Nat.zero_le _, Nat.zero_le _, by simp, ?_⟩
    dsimp only
    push_cast
    have : (0 : ℚ) ≤ (sale : ℚ) / v.target := by positivity
    linarith [show (0 : ℚ) * sale / v.target = 0 by ring]
  · rw [ite_eq_right h0] at e
    obtain ⟨h5, h6, h7⟩ := h4 (show 0 < c.loss.surplus by omega)
    change v.debt + c.loss.surplus = v.borrowed + sale + c.use.value + c.loss.principalLost + c.loss.interestLost at h1
    change c.use.value = 0 at h5
    change c.loss.principalLost = 0 at h6
    change c.loss.interestLost = 0 at h7
    have hk : v.borrowed + sale - (c.loss.surplus - c.ofHolders) ≤ v.borrowed + sale := Nat.sub_le _ _
    have hr : c.loss.surplus - c.ofHolders ≤ v.borrowed + sale := by omega
    have a := returned_covers (target := v.target) hk
    have b := returned_near hk ht
    rw [← e] at a b
    obtain ⟨a1, a2, a3⟩ := a
    refine ⟨a1, a2, ?_, ?_⟩
    · rw [← sub_nonneg]
      have key : (((v.borrowed + sale - (c.loss.surplus - c.ofHolders) : ℕ) : ℚ)) * v.target ≤
          ((v.borrowed : ℚ) - c.back.1) * v.target + ((v.target : ℚ) - c.back.2) * sale := by
        rw [← Nat.cast_sub a1, ← Nat.cast_sub a2]; exact_mod_cast a3
      rw [Nat.cast_sub hr] at key
      push_cast at key
      have : ((c.loss.surplus - c.ofHolders : ℕ) : ℚ) - (c.back.1 + c.back.2 * (sale : ℚ) / v.target) =
          (((v.borrowed : ℚ) - c.back.1) * v.target + ((v.target : ℚ) - c.back.2) * sale -
            ((v.borrowed : ℚ) + sale - (c.loss.surplus - c.ofHolders : ℕ)) * v.target) / v.target := by
        field_simp; ring
      rw [this]
      exact div_nonneg (by linarith) hT.le
    · have key : ((v.borrowed : ℚ) - c.back.1) * v.target + ((v.target : ℚ) - c.back.2) * sale <
          (((v.borrowed + sale - (c.loss.surplus - c.ofHolders) : ℕ) : ℚ)) * v.target + sale + v.target := by
        rw [← Nat.cast_sub a1, ← Nat.cast_sub a2]; exact_mod_cast b
      rw [Nat.cast_sub hr] at key
      push_cast at key
      rw [← sub_pos]
      have : c.back.1 + c.back.2 * (sale : ℚ) / v.target + (sale : ℚ) / v.target + 1 -
          ((c.loss.surplus - c.ofHolders : ℕ) : ℚ) =
          (((v.borrowed : ℚ) + sale - (c.loss.surplus - c.ofHolders : ℕ)) * v.target + sale + v.target -
            (((v.borrowed : ℚ) - c.back.1) * v.target + ((v.target : ℚ) - c.back.2) * sale)) / v.target := by
        field_simp; ring
      rw [this]
      exact div_pos (by linarith) hT

/-- **A close makes nothing out of nothing.** The debt, the caller's bounty and what the holders get back are
worth no more than the vault's claims, the held interest used and the loss that is booked. -/
theorem Close.conserved (hb : 0 < v.unitBorrowed) (ht : 0 < v.target) :
    let c := close v price sale cash rate
    (v.debt : ℚ) + c.bounty + c.worth v.target sale ≤ v.borrowed + sale + c.use.value + c.lost := by
  intro c
  obtain ⟨h1, h2, h3, -⟩ := close_loss (sale := sale) (price := price) (cash := cash) (rate := rate) hb
  obtain ⟨-, -, h5, -⟩ := close_back (sale := sale) (price := price) (cash := cash) (rate := rate) hb ht
  have h1' : (v.debt : ℚ) + c.loss.surplus =
      v.borrowed + sale + c.use.value + c.loss.principalLost + c.loss.interestLost := by
    exact_mod_cast h1
  unfold Close.lost
  rw [Nat.cast_add, Nat.cast_add, Nat.cast_sub h3]
  change c.worth v.target sale ≤ (c.loss.surplus : ℚ) - c.ofHolders at h5
  linarith

/-- And no less than that, up to the price of one target atom and one borrowed atom: the loss booked is not
larger than the loss. -/
theorem Close.conserved_near (hb : 0 < v.unitBorrowed) (ht : 0 < v.target) :
    let c := close v price sale cash rate
    (v.borrowed : ℚ) + sale + c.use.value + c.lost <
      v.debt + c.bounty + c.worth v.target sale + (sale : ℚ) / v.target + 1 := by
  intro c
  obtain ⟨h1, h2, h3, -⟩ := close_loss (sale := sale) (price := price) (cash := cash) (rate := rate) hb
  obtain ⟨-, -, -, h5⟩ := close_back (sale := sale) (price := price) (cash := cash) (rate := rate) hb ht
  have h1' : (v.debt : ℚ) + c.loss.surplus =
      v.borrowed + sale + c.use.value + c.loss.principalLost + c.loss.interestLost := by
    exact_mod_cast h1
  unfold Close.lost
  rw [Nat.cast_add, Nat.cast_add, Nat.cast_sub h3]
  change (c.loss.surplus : ℚ) - c.ofHolders < c.worth v.target sale + (sale : ℚ) / v.target + 1 at h5
  linarith

/-- `settle_terminal_hlp_flash`: a buyer pays `credit` for the target claim, and the whole surplus is returned
in the borrowed asset. Exact. -/
theorem flash_conserved {credit : ℕ} :
    let use := plan v.unitTarget v.unitBorrowed price v.heldTarget v.heldBorrowed (v.debt - (v.borrowed + credit))
    let loss := Loss.of v.principal v.debt (v.borrowed + credit + use.value)
    v.debt + loss.surplus = v.borrowed + credit + use.value + loss.principalLost + loss.interestLost :=
  Loss.conserved.1

/-! ## The holders' part -/

/-- `credit_hlp_terminal_surplus`: what is published to the live receipts, and what goes to the protocol as far
as the pool has the cash. -/
def credit (amount live principal cash : ℕ) : ℕ × ℕ :=
  (amount * live / principal, min (amount - amount * live / principal) cash)

/-- Holders get their part of the principal receipts, rounded down; nothing is paid twice. -/
theorem credit_split {amount live principal cash : ℕ} (h : live ≤ principal) :
    (credit amount live principal cash).1 * principal ≤ amount * live ∧
      (credit amount live principal cash).1 + (credit amount live principal cash).2 ≤ amount ∧
        (credit amount live principal cash).2 ≤ cash ∧
          (live = principal → 0 < principal → credit amount live principal cash = (amount, 0)) := by
  have h1 : amount * live / principal ≤ amount :=
    Nat.div_le_of_le_mul (by rw [mul_comm principal]; exact Nat.mul_le_mul_left _ h)
  refine ⟨Nat.div_mul_le_self _ _, ?_, min_le_right _ _, fun e hp => ?_⟩
  · unfold credit; dsimp only; omega
  · unfold credit; rw [e, Nat.mul_div_cancel _ hp, Nat.sub_self, Nat.zero_min]

/-! ## The gap a write-off opens -/

/-- `write_off_recovery_exempt` after a write-off that moves the vault's gap from `before` to `after`. -/
def exempt (old before after : ℕ) : ℕ := min (min old before + (after - before)) after

/-- **The part of the gap the recovery bonus pays for never grows through a write-off.** -/
theorem exempt_seen {old before after : ℕ} :
    after - exempt old before after ≤ before - old ∧ exempt old before after ≤ after ∧
      (before ≤ after → after - exempt old before after = before - old) := by
  unfold exempt; omega

/-- Nor through any number of them. -/
theorem exempt_run (gaps : ℕ → ℕ) (old : ℕ) (e : ℕ → ℕ) (h0 : e 0 = old)
    (h : ∀ n, e (n + 1) = exempt (e n) (gaps n) (gaps (n + 1))) (n : ℕ) : gaps n - e n ≤ gaps 0 - old := by
  induction n with
  | zero => rw [h0]
  | succ n ih => rw [h]; exact exempt_seen.1.trans ih

end Dusk.Terminal
