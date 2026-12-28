import Dusk.Accounting.Settlement
import Dusk.Accounting.Ownership

/-! S-3. Measure the settlement plan at its end price. Whole atoms
assigned to forfeited receipts count as distribution, never as dust.
The fitted post-installation curve is a separate valuation point. -/
namespace Dusk.SwapCost
open Settlement

/-- The gross residue before splitting it between live and forfeited receipts.
This sharpens the earlier bound by keeping both remainders together. -/
theorem gross_dust {x : Input} {u : ℕ} (hs : 0 < x.supply) (hu : 0 < u) :
    ∃ r < x.supply * u, x.supply * x.worth x.settle.debt =
      x.settle.shares * x.outside + x.supply * (x.settle.rest / u * u) + r := by
  obtain ⟨q,hq,h⟩ := x.settle_accounts hs
  have hmod := Nat.mod_lt x.settle.rest hu
  refine ⟨x.supply * (x.settle.rest % u) + q, ?_, ?_⟩
  · have bound := Nat.mul_le_mul_left x.supply (Nat.succ_le_of_lt hmod)
    rw [Nat.mul_succ] at bound
    omega
  · have eq := Nat.mod_add_div x.settle.rest u
    rw [Nat.mul_comm u] at eq
    rw [h]
    linear_combination x.supply * -eq

/-- The exact gap in target units scaled by S*d. At the same rational
closing price the debt was rounded down and outside inventory rounded up.
S is the outside supply, H the shares issued to this vault. -/
theorem marked_loss {x : Input} {u : ℕ}
    (hs : 0 < x.supply) (hu : 0 < u) (hd : 0 < x.d) :
    let S := x.supply
    let H := x.settle.shares
    let D := x.settle.debt * x.unit
    let G := x.settle.rest / u
    ∃ loss < (S*(u+1)+H)*x.d,
      S*(x.equity*x.d+D*x.n) =
        H*(x.own*x.d+x.other*x.n) + S*(G*u)*x.d + loss := by
  intro S H D G
  obtain ⟨r,hr,eq⟩ := gross_dust (x := x) hs hu
  let a := D*x.n % x.d
  let b := cdiv (x.other*x.n) x.d * x.d - x.other*x.n
  have ha : a < x.d := Nat.mod_lt _ hd
  have ad : a + D*x.n/x.d*x.d = D*x.n := by
    rw [Nat.mul_comm (D*x.n/x.d)]
    exact Nat.mod_add_div _ _
  have ceil := Ownership.ceil_bounds (x.other*x.n) hd
  have hb : b < x.d := by unfold b; omega
  have bd : x.other*x.n + b = cdiv (x.other*x.n) x.d * x.d := by unfold b; omega
  refine ⟨r*x.d + S*a + H*b, ?_, ?_⟩
  · have h1 := Nat.mul_lt_mul_of_pos_right hr hd
    have h2 := Nat.mul_le_mul_left S ha.le
    have h3 := Nat.mul_le_mul_left H hb.le
    rw [show (S*(u+1)+H)*x.d = S*u*x.d + S*x.d + H*x.d by ring]
    change r*x.d < S*u*x.d at h1
    omega
  · change S * (D*x.n / x.d + x.equity) =
      H * (x.own + cdiv (x.other*x.n) x.d) + S * (G*u) + r at eq
    linear_combination x.d * eq - S * ad - H * bd

/-- Even when the end conversion exceeds both up-front references, the
uncovered amount in whole input atoms has a computable bound. The
conversion and scale are positive, and z is the observed payment plus
independently recorded fee credit. -/
theorem shortfall_bound {loss cap n den : ℕ} (z : ℕ) (h : loss < cap) (hd : 0 < den) :
    cdiv (loss*n) den - z ≤ cdiv (cap*n) den - z ∧
    (cdiv (loss*n) den - z = 0 ↔ loss*n ≤ z*den) := by
  constructor
  · apply Nat.sub_le_sub_right
    rw [cdiv_le_iff hd]
    exact (Nat.mul_le_mul_right n h.le).trans (Ownership.ceil_bounds _ hd).1
  · rw [Nat.sub_eq_zero_iff_le, cdiv_le_iff hd]

/-- Value a credit including both fee carries. Starting balances which were
published during this same swap cancel after moving to the holder index.
Only growth since the pre-trade fee index counts toward this trade. -/
theorem current_credit (waiting nextWaiting allocated carry nextCarry shares
    oldIndex startIndex endIndex direct scale : ℕ)
    (prior : oldIndex ≤ startIndex) (fresh : startIndex ≤ endIndex)
    (ledger : nextWaiting*scale + allocated + nextCarry =
      waiting*scale + carry + direct*scale + shares*(endIndex-oldIndex)) :
    nextWaiting*scale + allocated + nextCarry -
      (waiting*scale + carry + shares*(startIndex-oldIndex)) =
      direct*scale + shares*(endIndex-startIndex) := by
  have eq : endIndex-oldIndex = startIndex-oldIndex + (endIndex-startIndex) := by omega
  rw [ledger, eq, Nat.mul_add]
  omega

/-- Exact whole input atoms needed after the fractional fee credit.
The input cost is loss*n/den and the fee balance is z/scale.
The equivalence tests any proposed integer bound k without rounding
either side first. -/
theorem gap_at_most (loss n z k : ℕ) {den scale : ℕ}
    (hd : 0 < den) (hs : 0 < scale) :
    cdiv (loss*n*scale - z*den) (den*scale) ≤ k ↔
      loss*n*scale ≤ (z+k*scale)*den := by
  rw [cdiv_le_iff (Nat.mul_pos hd hs), Nat.add_mul, Nat.mul_assoc k scale den,
      Nat.mul_comm scale den]
  omega

/-- Apply an upper limit derived from the settlement share count
without assuming anything about movement between the two prices. -/
theorem gap_upper (loss cap n z den scale : ℕ)
    (h : loss < cap) (hd : 0 < den) (hs : 0 < scale) :
    cdiv (loss*n*scale - z*den) (den*scale) ≤
      cdiv (cap*n*scale - z*den) (den*scale) := by
  rw [cdiv_le_iff (Nat.mul_pos hd hs)]
  exact (Nat.sub_le_sub_right (Nat.mul_le_mul_right scale
    (Nat.mul_le_mul_right n h.le)) _).trans (Ownership.ceil_bounds _ (Nat.mul_pos hd hs)).1

end Dusk.SwapCost
