import Dusk.Arithmetic.MulDiv
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Ring

/-!
# Token-2022 transfer fees

A mint can take `rate` basis points of every transfer, rounded up and capped at `most` atoms.
`TransferFee` in `spl-token-2022` and the wrappers `LeverageCollateralFee` and
`transfer_inverse_fee`.

* `le_net_iff`: the gross amount computed for a wanted credit is the smallest one that delivers it.
* `net_gross`: it delivers exactly that credit, so `effective_gross_for_credit` can't fail its own check.
* `gross_for_credit`: adding the inverse fee gives the same amount.
* `net_ge`: the rate alone, without the cap, never overstates what arrives.
* `net_add`: cutting a transfer into pieces never delivers more.
-/

namespace Dusk

/-- `TransferFee`: basis points and the maximum fee in atoms. -/
structure Fee where
  rate : ℕ
  most : ℕ
deriving DecidableEq, Repr

namespace Fee

/-- `calculate_fee`. -/
def take (f : Fee) (x : ℕ) : ℕ := if f.rate = 0 ∨ x = 0 then 0 else min (cdiv (x * f.rate) 10000) f.most

/-- `calculate_post_fee_amount`. -/
def net (f : Fee) (x : ℕ) : ℕ := x - f.take x

/-- `calculate_pre_fee_amount`. -/
def gross (f : Fee) (n : ℕ) : ℕ :=
  if f.rate = 0 then n
  else if n = 0 then 0
  else if f.rate = 10000 then f.most + n
  else if f.most ≤ cdiv (n * 10000) (10000 - f.rate) - n then n + f.most
  else cdiv (n * 10000) (10000 - f.rate)

/-- `transfer_inverse_fee`. -/
def inverse (f : Fee) (n : ℕ) : ℕ := if f.rate = 10000 then f.most else f.take (f.gross n)

variable {f : Fee} {x y n : ℕ}

theorem take_eq (f : Fee) (x : ℕ) : f.take x = min (cdiv (x * f.rate) 10000) f.most := by
  unfold take
  split
  · rename_i h
    rcases h with h | h <;> simp [h, cdiv]
  · rfl

/-- What arrives is the larger of the two readings of the fee. -/
theorem net_eq (hr : f.rate ≤ 10000) : f.net x = max (x * (10000 - f.rate) / 10000) (x - f.most) := by
  obtain ⟨w, hw⟩ := Nat.exists_eq_add_of_le hr
  have e : x * 10000 = x * f.rate + x * w := by rw [hw, Nat.mul_add]
  unfold net
  rw [take_eq, show 10000 - f.rate = w by omega]
  unfold cdiv
  generalize x * f.rate = p at *
  generalize x * w = q at *
  split <;> omega

theorem net_le : f.net x ≤ x := Nat.sub_le _ _

/-- **The gross amount is the smallest that delivers the wanted credit.** -/
theorem le_net_iff (hr : f.rate ≤ 10000) : n ≤ f.net x ↔ f.gross n ≤ x := by
  rw [net_eq hr]
  unfold gross
  split
  · rename_i h; rw [h]; omega
  · split
    · rename_i h; subst h; simp
    · split
      · rename_i h1 h2 h3; rw [h3]; omega
      · rename_i h1 h2 h3
        have hw : 0 < 10000 - f.rate := by omega
        have key : cdiv (n * 10000) (10000 - f.rate) ≤ x ↔ n ≤ x * (10000 - f.rate) / 10000 := by
          rw [cdiv_le_iff hw, Nat.le_div_iff_mul_le (by norm_num)]
        have big : n ≤ cdiv (n * 10000) (10000 - f.rate) := by
          by_contra hc
          have h4 := (cdiv_le_iff (p := n * 10000) (q := n - 1) hw).1 (by omega)
          have h5 : (n - 1) * (10000 - f.rate) ≤ (n - 1) * 10000 := Nat.mul_le_mul_left _ (Nat.sub_le _ _)
          omega
        generalize cdiv (n * 10000) (10000 - f.rate) = raw at *
        generalize x * (10000 - f.rate) / 10000 = z at *
        split <;> omega

theorem net_mono (hr : f.rate ≤ 10000) (h : x ≤ y) : f.net x ≤ f.net y :=
  (le_net_iff hr).2 (((le_net_iff hr).1 le_rfl).trans h)

theorem gross_mono (hr : f.rate ≤ 10000) {m : ℕ} (h : n ≤ m) : f.gross n ≤ f.gross m :=
  (le_net_iff hr).1 (h.trans ((le_net_iff hr).2 le_rfl))

/-- One more atom sent delivers at most one more. -/
theorem net_succ_le (hr : f.rate ≤ 10000) : f.net (x + 1) ≤ f.net x + 1 := by
  rw [net_eq hr, net_eq hr, Nat.add_mul, Nat.one_mul]
  generalize x * (10000 - f.rate) = p
  omega

/-- **It delivers exactly the wanted credit.** -/
theorem net_gross (hr : f.rate ≤ 10000) : f.net (f.gross n) = n := by
  refine Nat.le_antisymm ?_ ((le_net_iff hr).2 le_rfl)
  rcases Nat.eq_zero_or_pos (f.gross n) with h | h
  · rw [h]; exact (net_le).trans (Nat.zero_le _)
  · by_contra hc
    have h1 : n < f.net (f.gross n - 1) + 1 + 0 := by
      have := net_succ_le (x := f.gross n - 1) hr
      rw [Nat.sub_add_cancel h] at this
      omega
    have h2 := (le_net_iff (n := n) (x := f.gross n - 1) hr).1 (by omega)
    omega

theorem le_gross (hr : f.rate ≤ 10000) : n ≤ f.gross n := by
  conv_lhs => rw [← net_gross (n := n) hr]
  exact net_le

theorem gross_eq (hr : f.rate ≤ 10000) : n + f.take (f.gross n) = f.gross n := by
  have h := net_gross (n := n) hr
  have h1 := le_gross (n := n) hr
  unfold net at h
  rcases Nat.eq_zero_or_pos n with h0 | h0
  · subst h0
    have : f.gross 0 = 0 := by unfold gross; split <;> simp
    rw [this]; simp [take]
  · omega

/-- `gross_for_credit`: "smallest wallet debit that credits `credit`". -/
theorem gross_for_credit (hr : f.rate ≤ 10000) (hn : 0 < n) : n + f.inverse n = f.gross n := by
  unfold inverse
  split
  · rename_i h
    unfold gross
    rw [h, ite_eq_right (by norm_num), ite_eq_right (by omega), ite_eq_left rfl, Nat.add_comm]
  · exact gross_eq hr

/-- **The rate alone is a conservative reading**, as `haircut_bps` uses it. -/
theorem net_ge (hr : f.rate ≤ 10000) {haircut : ℕ} (h : f.rate ≤ haircut) :
    x * (10000 - haircut) / 10000 ≤ f.net x := by
  rw [net_eq hr]
  refine le_trans (Nat.div_le_div_right (Nat.mul_le_mul_left _ ?_)) (le_max_left _ _)
  omega

/-- **Cutting a transfer into pieces never delivers more.** -/
theorem net_add (hr : f.rate ≤ 10000) : f.net x + f.net y ≤ f.net (x + y) := by
  rw [net_eq hr, net_eq hr, net_eq hr, Nat.add_mul]
  have h1 : x * (10000 - f.rate) ≤ x * 10000 := Nat.mul_le_mul_left _ (Nat.sub_le _ _)
  have h2 : y * (10000 - f.rate) ≤ y * 10000 := Nat.mul_le_mul_left _ (Nat.sub_le _ _)
  generalize x * (10000 - f.rate) = p at *
  generalize y * (10000 - f.rate) = q at *
  omega

end Fee

/-- `LeverageCollateralFee`: the fee now and one already announced. -/
structure Fees where
  effective : Fee
  pending : Fee
deriving DecidableEq, Repr

namespace Fees

/-- `unwind_credit`. A missing fee is the one that takes nothing. -/
def credit (f : Fees) (x : ℕ) : ℕ := min (f.effective.net x) (f.pending.net x)

/-- `haircut_bps`. -/
def haircut (f : Fees) : ℕ := max f.effective.rate f.pending.rate

variable {f : Fees} {x y : ℕ}

theorem credit_mono (h1 : f.effective.rate ≤ 10000) (h2 : f.pending.rate ≤ 10000) (h : x ≤ y) :
    f.credit x ≤ f.credit y := min_le_min (Fee.net_mono h1 h) (Fee.net_mono h2 h)

/-- Market-wide health may discount gross amounts by one rate and add them up. -/
theorem credit_ge (h1 : f.effective.rate ≤ 10000) (h2 : f.pending.rate ≤ 10000) :
    x * (10000 - f.haircut) / 10000 ≤ f.credit x :=
  le_min (Fee.net_ge h1 (le_max_left _ _)) (Fee.net_ge h2 (le_max_right _ _))

theorem credit_add (h1 : f.effective.rate ≤ 10000) (h2 : f.pending.rate ≤ 10000) :
    f.credit x + f.credit y ≤ f.credit (x + y) := by
  have a := Fee.net_add (x := x) (y := y) h1
  have b := Fee.net_add (x := x) (y := y) h2
  unfold credit
  omega

end Fees

end Dusk
