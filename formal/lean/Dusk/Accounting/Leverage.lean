import Dusk.Accounting.Debt
import Dusk.Accounting.Margin
import Mathlib.Algebra.Order.BigOperators.Group.List

/-!
# Leverage: reserves and debt

`transitions/leverage.rs`, the reserve and debt kernel
`derive_leverage_lifecycle_plan_from_state`. Every leverage swap and liquidation passes
through it. `repay` is what a policy does to the side the swap pays out of, `receive` what it
does to the side the swap pays into, and `run` is the whole step with the program's guards.

The program's reserve invariant (`assert_virtual_reserve_invariant`) compares the live reserve
with cash plus debt. `run_kept` shows that no policy changes the difference, except that debt
written off stays in the live reserve until `apply_leverage_socialized_loss` takes it out.
`close_isSome` and `liquidate_isSome` show that a position can always be closed or liquidated
once the reserves can pay the swap.
-/

namespace Dusk

namespace Leverage

open Debt

variable {N : ℕ}

/-- One side of the market as the kernel sees it. The debt buckets are in shares. -/
structure Side where
  live : ℕ
  cash : ℕ
  index : ℕ
  isolated : ℕ
  isolatedPrincipal : ℕ
  fixed : ℕ
  fixedPrincipal : ℕ
deriving DecidableEq, Repr

/-- The debt that the side's cash backs. -/
def Side.debt (N : ℕ) (s : Side) : ℕ := ofShares N s.isolated s.index + ofShares N s.fixed s.index

/-- The live reserve less cash and debt. -/
def Side.excess (N : ℕ) (s : Side) : ℤ := s.live - s.cash - s.debt N

/-- `DebtClearance`: shares burned, cash repaid, what the position's own debt fell by, its
principal reduction and the interest paid. -/
structure Clearance where
  burned : ℕ := 0
  cash : ℕ := 0
  reduced : ℕ := 0
  principal : ℕ := 0
  interest : ℕ := 0
deriving DecidableEq, Repr

/-- `Debt::clear_isolated_debt` for a position of the given shares and principal. -/
def clear (N : ℕ) (s : Side) (shares principal most : ℕ) : Option Clearance :=
  let n := burnFor N shares s.isolated s.index most
  let before := ofShares N shares s.index
  let reduced := before - ofShares N (shares - n) s.index
  let cash := reduction N s.isolated s.index n
  let cut := principalPaid reduced before (min principal before)
  let owed := unrealized (ofShares N s.isolated s.index) s.isolatedPrincipal
  let left := unrealized (ofShares N s.isolated s.index - cash) (s.isolatedPrincipal - cut)
  if 0 < most ∧ N ≤ s.index ∧ 0 < shares ∧ shares ≤ s.isolated ∧ 0 < before ∧ 0 < n ∧
      0 < cash ∧ cash ≤ most ∧ principal ≤ s.isolatedPrincipal ∧ left ≤ owed + 1 ∧
      (n = shares → cut = principal) ∧ (n = s.isolated → cut = s.isolatedPrincipal) then
    some ⟨n, cash, reduced, cut, owed - left⟩
  else none

/-- `SwapCashPolicy`. Shares and principal are the position's before the step. -/
inductive Policy
  | spot
  | borrow (amount : ℕ)
  | decrease (shares principal : ℕ)
  | close (shares principal burn : ℕ)
  | liquidate (shares principal : ℕ)
  | settle (isolated full : Bool) (shares principal reduced repayment : ℕ)
deriving DecidableEq, Repr

/-- What a policy does to the side the swap pays out of: the side with its debt buckets
updated, the cash that leaves, the clearance, and the debt written off with its principal. -/
structure Step where
  side : Side
  debit : ℕ
  cleared : Clearance := {}
  lost : ℕ := 0
  lostPrincipal : ℕ := 0
deriving DecidableEq, Repr

/-- The side after `n` shares and `principal` leave the isolated bucket. -/
def Side.less (s : Side) (n principal : ℕ) : Side :=
  { s with isolated := s.isolated - n, isolatedPrincipal := s.isolatedPrincipal - principal }

/-- The same for the fixed bucket. -/
def Side.lessFixed (s : Side) (n principal : ℕ) : Side :=
  { s with fixed := s.fixed - n, fixedPrincipal := s.fixedPrincipal - principal }

/-- The debt part of a policy. `gross` leaves the curve, `out` of it is left after the fee, and
`most` is the largest `u64`. -/
def repay (N most : ℕ) (p : Policy) (s : Side) (out gross : ℕ) : Option Step :=
  match p with
  | .spot | .borrow _ => some { side := s, debit := gross }
  | .decrease shares principal =>
    (clear N s shares principal out).map fun c =>
      { side := s.less c.burned c.principal, debit := gross - out + (out - c.cash), cleared := c }
  | .close shares principal burn =>
    if burn = 0 then
      if shares = 0 ∧ principal = 0 then some { side := s, debit := gross } else none
    else if burn ≤ shares ∧ burn ≤ s.isolated then
      (clear N s shares principal (reduction N s.isolated s.index burn)).bind fun c =>
        if c.burned = burn ∧ c.cash ≤ out then
          some { side := s.less c.burned c.principal, debit := out - c.cash + (gross - out), cleared := c }
        else none
    else none
  | .liquidate shares principal =>
    let n := burnFor N shares s.isolated s.index most
    let full := reduction N s.isolated s.index n
    let before := ofShares N shares s.index
    let paid := min out full
    if 0 < most ∧ N ≤ s.index ∧ 0 < shares ∧ shares ≤ s.isolated ∧ 0 < before ∧ 0 < n ∧ 0 < full ∧
        full ≤ most ∧ principal ≤ full ∧ principal ≤ s.isolatedPrincipal then
      some
        { side := s.less shares principal, debit := out - full + (gross - out)
          cleared := ⟨shares, paid, before - ofShares N (shares - n) s.index, principal, paid - min paid principal⟩
          lost := full - paid, lostPrincipal := principal - min paid principal }
    else none
  | .settle isolated full shares principal reduced repayment =>
    let bucket := if isolated then s.isolated else s.fixed
    let held := if isolated then s.isolatedPrincipal else s.fixedPrincipal
    if 0 < shares ∧ repayment ≤ out ∧ shares ≤ bucket ∧ reduction N bucket s.index shares = reduced ∧
        repayment ≤ reduced ∧ (full = false → repayment = reduced) ∧ principal ≤ held ∧
        (full = true → principal - min repayment principal ≤ reduced - repayment) then
      some
        { side := if isolated then s.less shares principal else s.lessFixed shares principal
          debit := gross - repayment
          cleared := ⟨shares, repayment, reduced, principal, repayment - principal⟩
          lost := reduced - repayment, lostPrincipal := principal - min repayment principal }
    else none

/-- The side the swap pays into, with the debt shares a borrow issues. -/
def receive (N : ℕ) (p : Policy) (s : Side) (paid : ℕ) : Option (Side × ℕ) :=
  match p with
  | .borrow amount =>
    let added := toShares N amount s.index
    let grown := ofShares N (s.isolated + added) s.index - ofShares N s.isolated s.index
    if 0 < amount ∧ 0 < s.index ∧ amount ≤ s.cash then
      some ({ s with live := s.live + paid + grown - amount, cash := s.cash - amount + paid
                     isolated := s.isolated + added, isolatedPrincipal := s.isolatedPrincipal + amount }, added)
    else none
  | _ => some ({ s with live := s.live + paid, cash := s.cash + paid }, 0)

/-- `LeverageLifecyclePlan` after the step. -/
structure Outcome where
  input : Side
  output : Side
  added : ℕ
  cleared : Clearance
  lost : ℕ
  lostPrincipal : ℕ
deriving DecidableEq, Repr

/-- The kernel: a swap of `paid` for `gross` with the debt change of a policy. -/
def run (N most : ℕ) (p : Policy) (a b : Side) (paid out gross : ℕ) : Option Outcome :=
  if out ≤ gross then
    (repay N most p b out gross).bind fun t =>
      (receive N p a paid).bind fun r =>
        if gross ≤ b.live ∧ t.debit ≤ b.cash then
          some ⟨r.1, { t.side with live := b.live - gross, cash := b.cash - t.debit }, r.2, t.cleared,
            t.lost, t.lostPrincipal⟩
        else none
  else none

/-! ## Exact burns

With an index of at least one, every share is worth at least one unit, so the cash for a burn
determines the burn. -/

theorem ofShares_lt (hN : 0 < N) {s t i : ℕ} (hi : N ≤ i) (h : s < t) : ofShares N s i < ofShares N t i := by
  unfold ofShares
  rw [Nat.lt_iff_add_one_le, Nat.le_div_iff_mul_le hN, add_mul, one_mul]
  have h1 : s * i / N * N ≤ s * i := Nat.div_mul_le_self _ _
  have h2 : (s + 1) * i ≤ t * i := Nat.mul_le_mul_right _ h
  rw [add_mul, one_mul] at h2
  omega

theorem ofShares_pos (hN : 0 < N) {s i : ℕ} (hi : N ≤ i) (h : 0 < s) : 0 < ofShares N s i :=
  lt_of_le_of_lt (Nat.zero_le _) (ofShares_lt hN hi h)

theorem reduction_lt (hN : 0 < N) {aggregate i n k : ℕ} (hi : N ≤ i) (h : n < k) (hk : k ≤ aggregate) :
    reduction N aggregate i n < reduction N aggregate i k := by
  have h1 := ofShares_lt (N := N) (i := i) hN hi (show aggregate - k < aggregate - n by omega)
  have h2 : ofShares N (aggregate - n) i ≤ ofShares N aggregate i := ofShares_mono (Nat.sub_le _ _)
  unfold reduction
  omega

/-- Offering the exact cash for a burn burns exactly those shares: the kernel's check
`shares_burned == shares_to_burn` never fails. -/
theorem burnFor_reduction (hN : 0 < N) {position aggregate i n : ℕ} (hi : N ≤ i) (hp : position ≤ aggregate)
    (hn : n ≤ position) : burnFor N position aggregate i (reduction N aggregate i n) = n := by
  obtain ⟨h1, h2⟩ := burnFor_cash_le (N := N) (i := i) (m := reduction N aggregate i n) hN hp
  refine le_antisymm ?_ (burnFor_max hN hi hp hn le_rfl)
  by_contra hc
  exact absurd h2 (Nat.not_le.2 (reduction_lt hN hi (Nat.not_le.1 hc) (h1.trans hp)))

/-- An offer no smaller than the whole bucket burns the whole position. -/
theorem burnFor_full (hN : 0 < N) {position aggregate i m : ℕ} (hi : N ≤ i) (hp : position ≤ aggregate)
    (h : ofShares N aggregate i ≤ m) : burnFor N position aggregate i m = position :=
  le_antisymm (burnFor_cash_le hN hp).1 (burnFor_max hN hi hp le_rfl ((Nat.sub_le _ _).trans h))

/-! ## Reserves stay equal to cash plus debt -/

theorem reduction_add {s i n : ℕ} : reduction N s i n + ofShares N (s - n) i = ofShares N s i :=
  Nat.sub_add_cancel (ofShares_mono (Nat.sub_le _ _))

theorem clear_spec {s : Side} {shares principal most : ℕ} {c : Clearance}
    (h : clear N s shares principal most = some c) :
    c.cash ≤ most ∧ c.cash = reduction N s.isolated s.index c.burned ∧ c.burned ≤ shares ∧
      c.principal ≤ s.isolatedPrincipal := by
  unfold clear at h
  dsimp only at h
  split at h
  · rename_i g
    obtain ⟨-, -, -, hs, hb, -, -, hc, hp, -, -, -⟩ := g
    obtain rfl := Option.some.inj h
    refine ⟨hc, rfl, ?_, ?_⟩
    · dsimp only
      unfold burnFor
      dsimp only
      split <;> omega
    · dsimp only
      refine le_trans (principalPaid_le (min_le_right _ _) (Nat.sub_le _ _)).2 ?_
      exact (min_le_left _ _).trans hp
  · cases h

/-- The borrower's debt grows by at least the cash received, so the program's branch for a
smaller increase never runs. -/
theorem borrow_grows (hN : 0 < N) {s i amount : ℕ} (hi : 0 < i) :
    amount ≤ ofShares N (s + toShares N amount i) i - ofShares N s i := by
  have h1 := ofShares_add_le (N := N) (i := i) (s := s) (t := toShares N amount i) hN
  have h2 := le_ofShares_toShares (N := N) (i := i) (a := amount) hN hi
  omega

theorem receive_kept (hN : 0 < N) {p : Policy} {s t : Side} {paid added : ℕ}
    (h : receive N p s paid = some (t, added)) : t.excess N = s.excess N := by
  unfold receive at h
  split at h
  · rename_i amount
    dsimp only at h
    split at h
    · rename_i g
      obtain ⟨-, hi, hc⟩ := g
      obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
      have h1 := borrow_grows (N := N) (s := s.isolated) (amount := amount) hN hi
      have h2 : ofShares N s.isolated s.index ≤ ofShares N (s.isolated + toShares N amount s.index) s.index :=
        ofShares_mono (Nat.le_add_right _ _)
      simp only [Side.excess, Side.debt]
      omega
    · cases h
  · obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
    simp only [Side.excess, Side.debt]
    omega

/-- Every unit that leaves the curve either repays debt or leaves cash, and the debt that goes
is the debt repaid plus the debt written off. `hfit` is the program's own limit: a debt bucket
never exceeds a `u64`. -/
theorem repay_kept (hN : 0 < N) {most : ℕ} {p : Policy} {s : Side} {out gross : ℕ} {t : Step}
    (hfit : ofShares N s.isolated s.index ≤ most) (hout : out ≤ gross)
    (h : repay N most p s out gross = some t) :
    t.debit + t.cleared.cash = gross ∧ t.side.debt N + t.cleared.cash + t.lost = s.debt N := by
  unfold repay at h
  split at h
  · obtain rfl := Option.some.inj h; exact ⟨rfl, rfl⟩
  · obtain rfl := Option.some.inj h; exact ⟨rfl, rfl⟩
  · obtain ⟨c, hc, rfl⟩ := Option.map_eq_some_iff.1 h
    obtain ⟨h1, h2, -, -⟩ := clear_spec hc
    have h3 := reduction_add (N := N) (s := s.isolated) (i := s.index) (n := c.burned)
    simp only [Side.debt, Side.less]
    omega
  · rename_i shares principal burn
    split at h
    · split at h
      · obtain rfl := Option.some.inj h; exact ⟨rfl, rfl⟩
      · cases h
    · split at h
      · obtain ⟨c, hc, h⟩ := Option.bind_eq_some_iff.1 h
        split at h
        · rename_i g
          obtain rfl := Option.some.inj h
          obtain ⟨-, h2, -, -⟩ := clear_spec hc
          have h3 := reduction_add (N := N) (s := s.isolated) (i := s.index) (n := c.burned)
          simp only [Side.debt, Side.less]
          omega
        · cases h
      · cases h
  · rename_i shares principal
    dsimp only at h
    split at h
    · rename_i g
      obtain ⟨-, hi, -, hs, -, -, -, -, -, -⟩ := g
      obtain rfl := Option.some.inj h
      have h3 := reduction_add (N := N) (s := s.isolated) (i := s.index) (n := shares)
      simp only [Side.debt, Side.less, burnFor_full hN hi hs hfit]
      generalize reduction N s.isolated s.index shares = full at *
      omega
    · cases h
  · rename_i isolated full shares principal reduced repayment
    cases isolated <;> simp only [Bool.false_eq_true, ite_false, ite_true] at h <;> split at h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, -, -, -⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := reduction_add (N := N) (s := s.fixed) (i := s.index) (n := shares)
      simp only [Side.debt, Side.lessFixed]
      omega
    · cases h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, -, -, -⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := reduction_add (N := N) (s := s.isolated) (i := s.index) (n := shares)
      simp only [Side.debt, Side.less]
      omega
    · cases h

/-- No step changes the live reserve less cash and debt, on either side, except that a
write-off leaves the lost debt in the live reserve for `apply_leverage_socialized_loss`. -/
theorem run_kept (hN : 0 < N) {most : ℕ} {p : Policy} {a b : Side} {paid out gross : ℕ} {o : Outcome}
    (hfit : ofShares N b.isolated b.index ≤ most) (h : run N most p a b paid out gross = some o) :
    o.input.excess N = a.excess N ∧ o.output.excess N = b.excess N + o.lost := by
  unfold run at h
  split at h
  · rename_i hout
    obtain ⟨t, ht, h⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨⟨a', added⟩, hr, h⟩ := Option.bind_eq_some_iff.1 h
    split at h
    · rename_i g
      obtain rfl := Option.some.inj h
      obtain ⟨h1, h2⟩ := repay_kept hN hfit hout ht
      refine ⟨receive_kept hN hr, ?_⟩
      simp only [Side.excess, Side.debt] at h2 ⊢
      omega
    · cases h
  · cases h

/-! ## Positions in a bucket -/

/-- A position and the bucket it is part of. Neither the position nor the rest of the bucket
owes less than its principal. -/
structure Held (N : ℕ) (s : Side) (shares principal : ℕ) : Prop where
  index : N ≤ s.index
  shares_le : shares ≤ s.isolated
  principal_le : principal ≤ s.isolatedPrincipal
  own : principal ≤ ofShares N shares s.index
  rest : s.isolatedPrincipal - principal ≤ ofShares N (s.isolated - shares) s.index

/-- It is enough that every position owes at least its principal. -/
theorem held_of_positions (hN : 0 < N) {s : Side} {shares principal : ℕ} (hi : N ≤ s.index)
    (others : List (ℕ × ℕ)) (hs : s.isolated = shares + (others.map Prod.fst).sum)
    (hp : s.isolatedPrincipal = principal + (others.map Prod.snd).sum)
    (own : principal ≤ ofShares N shares s.index) (each : ∀ q ∈ others, q.2 ≤ ofShares N q.1 s.index) :
    Held N s shares principal := by
  refine ⟨hi, by omega, by omega, own, ?_⟩
  have h1 : (others.map Prod.snd).sum ≤ ((others.map Prod.fst).map fun x => ofShares N x s.index).sum := by
    rw [List.map_map]
    exact List.sum_le_sum each
  have h2 := sum_ofShares_le (N := N) (i := s.index) hN (others.map Prod.fst)
  rw [hs, hp, Nat.add_sub_cancel_left, Nat.add_sub_cancel_left]
  exact h1.trans h2

/-- Interest only helps. -/
theorem Held.accrue {s : Side} {shares principal : ℕ} (h : Held N s shares principal) {j : ℕ}
    (hj : s.index ≤ j) : Held N { s with index := j } shares principal :=
  ⟨h.index.trans hj, h.shares_le, h.principal_le, h.own.trans (ofShares_mono_index hj),
    h.rest.trans (ofShares_mono_index hj)⟩

/-- Any part of a position can be repaid with exactly the cash its shares cost. -/
theorem clear_isSome (hN : 0 < N) {s : Side} {shares principal n : ℕ} (h : Held N s shares principal)
    (hn : 0 < n) (hle : n ≤ shares) :
    ∃ c, clear N s shares principal (reduction N s.isolated s.index n) = some c ∧ c.burned = n ∧
      c.cash = reduction N s.isolated s.index n ∧
      c.principal = principalPaid (reduction N shares s.index n) (ofShares N shares s.index)
        (min principal (ofShares N shares s.index)) := by
  obtain ⟨hi, hs, hp, own, rest⟩ := h
  have hb := burnFor_reduction (N := N) (i := s.index) hN hi hs hle
  have hc : 0 < reduction N s.isolated s.index n :=
    lt_of_lt_of_le (ofShares_pos hN hi hn) (le_reduction hN (hle.trans hs))
  have hd : 0 < ofShares N shares s.index := ofShares_pos hN hi (hn.trans_le hle)
  have hred : reduction N shares s.index n ≤ ofShares N shares s.index := Nat.sub_le _ _
  have hcut := principalPaid_le (min_le_right principal (ofShares N shares s.index)) hred
  have near := (position_reduction_near (N := N) (i := s.index) hN hs hle).1
  have guard := (clearance_guard (principal := s.isolatedPrincipal)
    (show reduction N s.isolated s.index n ≤ ofShares N s.isolated s.index from Nat.sub_le _ _) near hcut.1).1
  have all : n = shares → principalPaid (reduction N shares s.index n) (ofShares N shares s.index)
      (min principal (ofShares N shares s.index)) = principal := by
    rintro rfl
    have : reduction N n s.index n = ofShares N n s.index := by simp [reduction, ofShares]
    rw [this, principalPaid, ite_eq_right hd.ne', ite_eq_left rfl, min_eq_left own]
  have last : n = s.isolated → principalPaid (reduction N shares s.index n) (ofShares N shares s.index)
      (min principal (ofShares N shares s.index)) = s.isolatedPrincipal := by
    intro hall
    have hns : n = shares := by omega
    have hz : ofShares N (s.isolated - shares) s.index = 0 := by
      rw [show s.isolated - shares = 0 by omega]; simp [ofShares]
    rw [all hns]
    omega
  have key : clear N s shares principal (reduction N s.isolated s.index n) =
      some ⟨n, reduction N s.isolated s.index n, reduction N shares s.index n,
        principalPaid (reduction N shares s.index n) (ofShares N shares s.index)
          (min principal (ofShares N shares s.index)),
        unrealized (ofShares N s.isolated s.index) s.isolatedPrincipal -
          unrealized (ofShares N s.isolated s.index - reduction N s.isolated s.index n)
            (s.isolatedPrincipal - principalPaid (reduction N shares s.index n) (ofShares N shares s.index)
              (min principal (ofShares N shares s.index)))⟩ := by
    unfold clear
    dsimp only
    rw [hb]
    exact ite_eq_left ⟨hc, hi, hn.trans_le hle, hs, hd, hn, hc, le_rfl, hp, guard, all, last⟩
  exact ⟨_, key, rfl, rfl, rfl⟩

/-- After any repayment the position still owes at least its principal, and so does the rest. -/
theorem Held.repaid {s : Side} {shares principal n : ℕ} (h : Held N s shares principal) (hle : n ≤ shares) :
    Held N (s.less n (principalPaid (reduction N shares s.index n) (ofShares N shares s.index) principal))
      (shares - n)
      (principal - principalPaid (reduction N shares s.index n) (ofShares N shares s.index) principal) := by
  have hred : reduction N shares s.index n ≤ ofShares N shares s.index := Nat.sub_le _ _
  have h1 := principalPaid_remaining h.own hred
  have h2 := (principalPaid_le h.own hred).2
  have h3 := reduction_add (N := N) (s := shares) (i := s.index) (n := n)
  obtain ⟨hi, hs, hp, own, rest⟩ := h
  refine ⟨hi, ?_, ?_, ?_, ?_⟩
  · simp only [Side.less]; omega
  · simp only [Side.less]; omega
  · simp only [Side.less]; omega
  · simp only [Side.less]
    rwa [show s.isolatedPrincipal - _ - (principal - _) = s.isolatedPrincipal - principal by omega,
      show s.isolated - n - (shares - n) = s.isolated - shares by omega]

/-- New debt keeps it too. -/
theorem Held.borrowed (hN : 0 < N) {s : Side} {shares principal amount : ℕ} (h : Held N s shares principal) :
    Held N { s with isolated := s.isolated + toShares N amount s.index
                    isolatedPrincipal := s.isolatedPrincipal + amount }
      (shares + toShares N amount s.index) (principal + amount) := by
  obtain ⟨hi, hs, hp, own, rest⟩ := h
  refine ⟨hi, Nat.add_le_add_right hs _, Nat.add_le_add_right hp _,
    principal_le_after_borrow hN (hN.trans_le hi) own, ?_⟩
  simpa only [Nat.add_sub_add_right] using rest

theorem run_eq {most : ℕ} {p : Policy} {a b : Side} {paid out gross : ℕ} {t : Step} {r : Side × ℕ}
    (hg : out ≤ gross) (ht : repay N most p b out gross = some t) (hr : receive N p a paid = some r)
    (hl : gross ≤ b.live) (hc : t.debit ≤ b.cash) :
    run N most p a b paid out gross =
      some ⟨r.1, { t.side with live := b.live - gross, cash := b.cash - t.debit }, r.2, t.cleared, t.lost,
        t.lostPrincipal⟩ := by
  simp only [run, ite_eq_left hg, ht, hr, Option.bind_some, ite_eq_left (And.intro hl hc)]

/-- A position can always be closed, in whole or in part, once the sale covers the debt it
retires and the reserves can pay the sale. -/
theorem close_isSome (hN : 0 < N) {most : ℕ} {a b : Side} {shares principal burn paid out gross : ℕ}
    (h : Held N b shares principal) (hb : 0 < burn) (hle : burn ≤ shares)
    (hout : reduction N b.isolated b.index burn ≤ out) (hg : out ≤ gross) (hl : gross ≤ b.live)
    (hc : gross - reduction N b.isolated b.index burn ≤ b.cash) :
    ∃ o, run N most (.close shares principal burn) a b paid out gross = some o ∧ o.lost = 0 ∧
      o.output.isolated = b.isolated - burn := by
  obtain ⟨c, h1, h2, h3, -⟩ := clear_isSome hN h hb hle
  have hs := h.shares_le
  have ht : repay N most (.close shares principal burn) b out gross =
      some { side := b.less c.burned c.principal, debit := out - c.cash + (gross - out), cleared := c } := by
    simp only [repay, ite_eq_right hb.ne', h1, Option.bind_some,
      ite_eq_left (show burn ≤ shares ∧ burn ≤ b.isolated from ⟨hle, by omega⟩),
      ite_eq_left (show c.burned = burn ∧ c.cash ≤ out from ⟨h2, by omega⟩)]
  exact ⟨_, run_eq hg ht rfl hl (show out - c.cash + (gross - out) ≤ b.cash by omega), rfl, by
    simp only [Side.less, h2]⟩

/-- A liquidation always settles once the reserves can pay the sale: the seized position leaves
whole, principal is repaid before interest, and what is missing is the write-off. -/
theorem liquidate_isSome (hN : 0 < N) {most : ℕ} {a b : Side} {shares principal paid out gross : ℕ}
    (h : Held N b shares principal) (hs : 0 < shares) (hfit : ofShares N b.isolated b.index ≤ most)
    (hg : out ≤ gross) (hl : gross ≤ b.live) (hc : gross ≤ b.cash) :
    ∃ o, run N most (.liquidate shares principal) a b paid out gross = some o ∧
      o.output.isolated = b.isolated - shares ∧
      o.cleared.cash + o.lost = reduction N b.isolated b.index shares ∧
      (o.cleared.interest = 0 ∨ o.lostPrincipal = 0) := by
  obtain ⟨hi, hle, hp, own, -⟩ := h
  have hb := burnFor_full (N := N) (i := b.index) hN hi hle hfit
  have hd := ofShares_pos (N := N) (i := b.index) hN hi hs
  have hf := le_reduction (N := N) (i := b.index) hN hle
  have hm : reduction N b.isolated b.index shares ≤ most := (Nat.sub_le _ _).trans hfit
  generalize hfull : reduction N b.isolated b.index shares = full at *
  have ht : repay N most (.liquidate shares principal) b out gross =
      some
        { side := b.less shares principal, debit := out - full + (gross - out)
          cleared := ⟨shares, min out full, ofShares N shares b.index - ofShares N (shares - shares) b.index,
            principal, min out full - min (min out full) principal⟩
          lost := full - min out full, lostPrincipal := principal - min (min out full) principal } := by
    simp only [repay, hb, hfull]
    exact ite_eq_left ⟨by omega, hi, hs, hle, hd, hs, by omega, hm, by omega, hp⟩
  exact ⟨_, run_eq hg ht rfl hl (show out - full + (gross - out) ≤ b.cash by omega), rfl,
    show min out full + (full - min out full) = full by omega,
    show min out full - min (min out full) principal = 0 ∨ principal - min (min out full) principal = 0 by omega⟩

/-! ## Closing part of a position -/

/-- `leverage_close_slice`: the collateral, debt shares and principal that closing `bps` of a
position takes. `C`, `D` and `P` are its collateral, debt shares and principal. -/
def closeSlice (N C D P i bps : ℕ) : Option (ℕ × ℕ × ℕ) :=
  let c := C * bps / 10000
  let burn := cdiv (D * c) C
  let total := ofShares N D i
  let part := total - ofShares N (D - burn) i
  if C = 0 ∨ (D = 0 ∧ P ≠ 0) ∨ bps = 0 ∨ 10000 < bps then none
  else if bps = 10000 then some (C, D, P)
  else if c = 0 then none
  else if D = 0 then some (c, 0, 0)
  else if burn < D then some (c, burn, principalPaid part total (min P total))
  else none

/-- What stays open is no more indebted per unit of collateral than before. -/
theorem closeSlice_fair {C D P i bps c burn p : ℕ} (h : closeSlice N C D P i bps = some (c, burn, p)) :
    c ≤ C ∧ burn ≤ D ∧ (D - burn) * C ≤ D * (C - c) := by
  unfold closeSlice at h
  dsimp only at h
  split at h
  · cases h
  rename_i h0
  have hC : 0 < C := by omega
  split at h
  · obtain ⟨rfl, rfl, rfl⟩ : C = c ∧ D = burn ∧ P = p := by simpa using h
    simp
  rename_i hb
  have hc : C * bps / 10000 ≤ C := Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right _ (by omega))
  split at h
  · cases h
  split at h
  · rename_i hD
    obtain ⟨rfl, rfl, rfl⟩ : C * bps / 10000 = c ∧ 0 = burn ∧ 0 = p := by simpa using h
    subst hD; simpa using hc
  split at h
  · rename_i hlt
    generalize C * bps / 10000 = c' at *
    obtain ⟨rfl, rfl, -⟩ : c' = c ∧ cdiv (D * c') C = burn ∧ _ := by simpa using h
    have h1 := Margin.le_cdiv_mul (p := D * c') (d := C) hC
    refine ⟨hc, hlt.le, ?_⟩
    rw [Nat.sub_mul, Nat.mul_sub]
    omega
  · cases h

/-- The slice takes exactly the principal that the kernel clears for its shares, so the checks
between the two never fail. -/
theorem closeSlice_clears (hN : 0 < N) {s : Side} {C D P bps c burn p : ℕ} (h : Held N s D P) (hD : 0 < D)
    (hs : closeSlice N C D P s.index bps = some (c, burn, p)) :
    ∃ k, clear N s D P (reduction N s.isolated s.index burn) = some k ∧ k.burned = burn ∧ k.principal = p ∧
      k.cash = reduction N s.isolated s.index burn := by
  have key : 0 < burn ∧ burn ≤ D ∧
      principalPaid (reduction N D s.index burn) (ofShares N D s.index) (min P (ofShares N D s.index)) = p := by
    unfold closeSlice at hs
    dsimp only at hs
    split at hs
    · cases hs
    rename_i h0
    have hC : 0 < C := by omega
    split at hs
    · obtain ⟨rfl, rfl, rfl⟩ : C = c ∧ D = burn ∧ P = p := by simpa using hs
      have hd := ofShares_pos (N := N) (i := s.index) hN h.index hD
      have hr : reduction N D s.index D = ofShares N D s.index := by simp [reduction, ofShares]
      refine ⟨hD, le_rfl, ?_⟩
      rw [hr, principalPaid, ite_eq_right hd.ne', ite_eq_left rfl, min_eq_left h.own]
    split at hs
    · cases hs
    rename_i hc
    split at hs
    · omega
    split at hs
    · rename_i hlt
      generalize C * bps / 10000 = c' at *
      obtain ⟨rfl, rfl, hp⟩ : c' = c ∧ cdiv (D * c') C = burn ∧
          principalPaid (ofShares N D s.index - ofShares N (D - cdiv (D * c') C) s.index) (ofShares N D s.index)
            (min P (ofShares N D s.index)) = p := by simpa using hs
      refine ⟨Nat.pos_of_ne_zero fun hz => ?_, hlt.le, hp⟩
      have := (cdiv_le_iff hC).1 hz.le
      have h2 : 0 < D * c' := Nat.mul_pos hD (Nat.pos_of_ne_zero hc)
      omega
    · cases hs
  obtain ⟨hb, hle, hp⟩ := key
  obtain ⟨k, h1, h2, h3, h4⟩ := clear_isSome hN h hb hle
  exact ⟨k, h1, h2, h4.trans hp, h3⟩

/-- `release_opening_basis`: the opening basis kept after a debit from `before` to `after`. -/
def heldBasis (basis before after : ℕ) : ℕ := if before = 0 then basis else basis * after / before

/-- Over any sequence of debits the basis falls at least in proportion to the collateral, so a
later close cannot bill margin that has left. -/
theorem heldBasis_chain (collateral : ℕ → ℕ) (basis : ℕ → ℕ) (n : ℕ) (hpos : ∀ k < n, 0 < collateral k)
    (hstep : ∀ k < n, basis (k + 1) = heldBasis (basis k) (collateral k) (collateral (k + 1))) :
    basis n * collateral 0 ≤ basis 0 * collateral n := by
  induction n with
  | zero => exact le_rfl
  | succ n ih =>
    have h1 := ih (fun k hk => hpos k (by omega)) (fun k hk => hstep k (by omega))
    have hc := hpos n (by omega)
    have h2 : basis (n + 1) * collateral n ≤ basis n * collateral (n + 1) := by
      rw [hstep n (by omega), heldBasis, ite_eq_right hc.ne']
      exact Nat.div_mul_le_self _ _
    refine Nat.le_of_mul_le_mul_right (c := collateral n) ?_ hc
    calc basis (n + 1) * collateral 0 * collateral n = basis (n + 1) * collateral n * collateral 0 := by ring
      _ ≤ basis n * collateral (n + 1) * collateral 0 := Nat.mul_le_mul_right _ h2
      _ = basis n * collateral 0 * collateral (n + 1) := by ring
      _ ≤ basis 0 * collateral n * collateral (n + 1) := Nat.mul_le_mul_right _ h1
      _ = basis 0 * collateral (n + 1) * collateral n := by ring

/-! ## Admission -/

/-- `leverage_debt_from_margin`. -/
def debtFromMargin (margin multiplier : ℕ) : ℕ := margin * multiplier / 10000 - margin

/-- The position never exceeds the chosen multiple of its margin, and misses it by less than
one unit. -/
theorem debtFromMargin_bounds {margin multiplier : ℕ} (h : 10000 ≤ multiplier) :
    (margin + debtFromMargin margin multiplier) * 10000 ≤ margin * multiplier ∧
      margin * multiplier < (margin + debtFromMargin margin multiplier + 1) * 10000 := by
  have h1 : margin * 10000 ≤ margin * multiplier := Nat.mul_le_mul_left _ h
  unfold debtFromMargin
  omega

/-- `require_leverage_entry_limit` for amounts at one scale. The program compares a rounded
price with the limit: rounded down when base is sold, up when base is bought. -/
def entryLimit (buysBase : Bool) (scale base quote limit : ℕ) : Prop :=
  limit = 0 ∨ 0 < base ∧ 0 < quote ∧
    if buysBase then cdiv (quote * scale) base ≤ limit else limit ≤ quote * scale / base

instance (b : Bool) (scale base quote limit : ℕ) : Decidable (entryLimit b scale base quote limit) := by
  unfold entryLimit; infer_instance

/-- An order fills exactly when its true price respects the limit. -/
theorem entryLimit_iff {buysBase : Bool} {scale base quote limit : ℕ} (hl : 0 < limit) :
    entryLimit buysBase scale base quote limit ↔ 0 < base ∧ 0 < quote ∧
      if buysBase then quote * scale ≤ limit * base else limit * base ≤ quote * scale := by
  unfold entryLimit
  constructor
  · rintro (h | ⟨hb, hq, h⟩)
    · omega
    · refine ⟨hb, hq, ?_⟩
      cases buysBase
      · simpa [Nat.le_div_iff_mul_le hb] using h
      · simpa [cdiv_le_iff hb] using h
  · rintro ⟨hb, hq, h⟩
    refine .inr ⟨hb, hq, ?_⟩
    cases buysBase
    · simpa [Nat.le_div_iff_mul_le hb] using h
    · simpa [cdiv_le_iff hb] using h

/-- `equity_bps`. -/
def equityBps (value debt : ℕ) : ℕ := if value = 0 then 0 else (value - debt) * 10000 / value

/-- Rounding never admits a position: the floored ratio meets a requirement exactly when the
equity does. -/
theorem le_equityBps {value debt r : ℕ} (hv : 0 < value) :
    r ≤ equityBps value debt ↔ r * value ≤ (value - debt) * 10000 := by
  rw [equityBps, ite_eq_right hv.ne', Nat.le_div_iff_mul_le hv]

/-- `required = ceil(value · bps / 10,000)` compared with the equity is the same condition, so
the admission checks at the three prices are one rule. -/
theorem required_iff {value debt r : ℕ} :
    cdiv (value * r) 10000 ≤ value - debt ↔ r * value ≤ (value - debt) * 10000 := by
  rw [cdiv_le_iff (by norm_num), mul_comm value r]

/-- An admitted debt leaves at least the required share of the collateral's value. -/
theorem admitted_debt {value debt r : ℕ} (hd : debt < value) (h : r ≤ equityBps value debt) :
    debt * 10000 + r * value ≤ value * 10000 := by
  have h1 := (le_equityBps (Nat.zero_lt_of_lt hd)).1 h
  have h2 : debt * 10000 ≤ value * 10000 := Nat.mul_le_mul_right _ hd.le
  rw [Nat.sub_mul] at h1
  calc debt * 10000 + r * value ≤ debt * 10000 + (value * 10000 - debt * 10000) := Nat.add_le_add_left h1 _
    _ = value * 10000 := Nat.add_sub_cancel' h2

/-- A position that is not liquidatable at one valuation stays so at every higher one. -/
theorem equityBps_mono {value value' debt : ℕ} (h : value ≤ value') : equityBps value debt ≤ equityBps value' debt := by
  rcases Nat.eq_zero_or_pos value with rfl | hv
  · simp [equityBps]
  rw [le_equityBps (hv.trans_le h)]
  have h1 := (le_equityBps (debt := debt) (r := equityBps value debt) hv).1 le_rfl
  have h2 : equityBps value debt ≤ 10000 := by
    rw [equityBps, ite_eq_right hv.ne']
    exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (Nat.sub_le _ _))
  obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le h
  generalize equityBps value debt = e at *
  have h3 : e * k ≤ 10000 * k := Nat.mul_le_mul_right _ h2
  rcases Nat.lt_or_ge debt value with hd | hd
  · rw [Nat.mul_add]; omega
  · have : e * value = 0 := by omega
    have : e = 0 := by rcases Nat.mul_eq_zero.1 this with h | h <;> omega
    subst this; simp

/-- Admissions on one side in the order they happen: each new position's debt is below what the
sale of all collateral so far adds to the sale of the collateral before it. -/
def Covered (sale : ℕ → ℕ) : ℕ → List (ℕ × ℕ) → Prop
  | _, [] => True
  | held, (collateral, debt) :: rest =>
    debt < sale (held + collateral) - sale held ∧ Covered sale (held + collateral) rest

/-- Splitting a position gains nothing: all debts together are covered by the sale of all the
collateral. -/
theorem covered_sum {sale : ℕ → ℕ} (hs : Monotone sale) :
    ∀ (l : List (ℕ × ℕ)) (held : ℕ), Covered sale held l →
      (l.map Prod.snd).sum ≤ sale (held + (l.map Prod.fst).sum) - sale held
  | [], held, _ => by simp
  | (c, d) :: rest, held, h => by
    have h1 := covered_sum hs rest (held + c) h.2
    have h2 := h.1
    have h3 : sale held ≤ sale (held + c) := hs (Nat.le_add_right _ _)
    have h4 : sale (held + c) ≤ sale (held + c + (rest.map Prod.fst).sum) := hs (Nat.le_add_right _ _)
    simp only [List.map_cons, List.sum_cons, ← Nat.add_assoc]
    omega

/-- `require_position_initial_leverage_health`: the four conditions of a new or larger position. `closeout` is the
live sale of its collateral at the admitted depth, `low` and `average` its value at the lower of the two price
averages and at the symmetric one, `owed` the debt in the units of those values. `whole` and `others` are the
emergency sales of all of the side's leverage collateral and of what other positions hold. -/
def admits (closeout debt low average owed required whole others : ℕ) : Bool :=
  decide (debt < closeout) && decide (required ≤ equityBps closeout debt) &&
    (decide (owed < low) && decide (cdiv (low * required) 10000 ≤ low - owed)) &&
    decide (required ≤ equityBps average owed) && (decide (debt = 0) || decide (debt < whole - others))

/-- **What an admitted position leaves**: the required part of the collateral's value at the live sale and at both
averages, and an emergency sale after everyone else's that still repays the debt. -/
theorem admits_spec {closeout debt low average owed required whole others : ℕ}
    (h : admits closeout debt low average owed required whole others = true) :
    debt * 10000 + required * closeout ≤ closeout * 10000 ∧ owed * 10000 + required * low ≤ low * 10000 ∧
      (0 < debt → others + debt < whole) := by
  simp only [admits, Bool.and_eq_true, Bool.or_eq_true, decide_eq_true_eq] at h
  obtain ⟨⟨⟨⟨h1, h2⟩, h3, h4⟩, -⟩, h5⟩ := h
  refine ⟨admitted_debt h1 h2, admitted_debt h3 ?_, fun h6 => ?_⟩
  · exact (le_equityBps (Nat.zero_lt_of_lt h3)).2 (required_iff.1 h4)
  · rcases h5 with h5 | h5 <;> omega

/-- The check at the symmetric average never refuses on its own: it follows from the one at the lower average. -/
theorem symmetric_follows {low average owed required : ℕ} (h : low ≤ average) (h1 : owed < low)
    (h2 : cdiv (low * required) 10000 ≤ low - owed) : required ≤ equityBps average owed :=
  ((le_equityBps (Nat.zero_lt_of_lt h1)).2 (required_iff.1 h2)).trans (equityBps_mono h)

/-- `at_admitted_depth`: a sale of `x` on the curve scaled to `admitted / current` of its depth,
read from the live quote. -/
def atDepth (sale : ℕ → ℕ) (x admitted current : ℕ) : ℕ :=
  if admitted = current then sale x else sale (cdiv (x * current) admitted) * admitted / current

/-- The scaled quote is never above the live quote of a slightly larger sale: for a quote whose
average price falls with size, less depth never raises the value. -/
theorem atDepth_le {sale : ℕ → ℕ} {x admitted current : ℕ} (ha : 0 < admitted) (h : admitted ≤ current)
    (concave : ∀ {s t : ℕ}, 0 < s → s ≤ t → sale t * s ≤ sale s * t) (hx : 0 < x) :
    atDepth sale x admitted current * x * current ≤ sale x * cdiv (x * current) admitted * admitted := by
  unfold atDepth
  split
  · rename_i he
    subst he
    have : x * admitted ≤ cdiv (x * admitted) admitted * admitted := Margin.le_cdiv_mul ha
    calc sale x * x * admitted = sale x * (x * admitted) := by ring
      _ ≤ sale x * (cdiv (x * admitted) admitted * admitted) := Nat.mul_le_mul_left _ this
      _ = _ := by ring
  · have hy : x ≤ cdiv (x * current) admitted := by
      have := Margin.le_cdiv_mul (p := x * current) ha
      refine Nat.le_of_mul_le_mul_right (c := admitted) ?_ ha
      exact (Nat.mul_le_mul_left _ h).trans this
    generalize cdiv (x * current) admitted = y at *
    have h1 : sale y * admitted / current * current ≤ sale y * admitted := Nat.div_mul_le_self _ _
    calc sale y * admitted / current * x * current = sale y * admitted / current * current * x := by ring
      _ ≤ sale y * admitted * x := Nat.mul_le_mul_right _ h1
      _ = sale y * x * admitted := by ring
      _ ≤ sale x * y * admitted := Nat.mul_le_mul_right _ (concave hx hy)

/-- `admitted_cash`: cash less principal repaid this slot, less unpriced inventory, less the
curve reserve that the admitted depth does not stand behind. -/
def admittedCash (cash repaid unpriced reserve admitted current : ℕ) : ℕ :=
  cash - repaid - unpriced - cdiv (reserve * (current - admitted)) current

/-- Liquidity added since depth was admitted counts for nothing: a deposit raises the cash and
the curve reserve by the same amount, and as long as depth grows at least in proportion to the
reserve, the admitted cash does not rise. -/
theorem admittedCash_deposit {cash repaid unpriced reserve admitted current added current' : ℕ}
    (ha : admitted ≤ current) (hc : 0 < current) (hg : (reserve + added) * current ≤ reserve * current') :
    admittedCash (cash + added) repaid unpriced (reserve + added) admitted current' ≤
      admittedCash cash repaid unpriced reserve admitted current := by
  have key : cdiv (reserve * (current - admitted)) current + added ≤
      cdiv ((reserve + added) * (current' - admitted)) current' := by
    rcases Nat.eq_zero_or_pos (reserve + added) with h0 | h0
    · obtain ⟨rfl, rfl⟩ : reserve = 0 ∧ added = 0 := by omega
      simp [cdiv]
    have hc' : 0 < current' := by
      refine Nat.pos_of_ne_zero fun hz => ?_
      rw [hz, Nat.mul_zero] at hg
      exact absurd (Nat.mul_pos h0 hc) (by omega)
    have h1 := Margin.le_cdiv_mul (p := (reserve + added) * (current' - admitted)) hc'
    generalize cdiv ((reserve + added) * (current' - admitted)) current' = u at *
    have h2 : (reserve + added) * current' ≤ u * current' + (reserve + added) * admitted := by
      rw [Nat.mul_sub] at h1; omega
    have h3 : (reserve + added) * current ≤ u * current + reserve * admitted := by
      refine Nat.le_of_mul_le_mul_right (c := current') ?_ hc'
      calc (reserve + added) * current * current' = (reserve + added) * current' * current := by ring
        _ ≤ (u * current' + (reserve + added) * admitted) * current := Nat.mul_le_mul_right _ h2
        _ = u * current * current' + (reserve + added) * current * admitted := by ring
        _ ≤ u * current * current' + reserve * current' * admitted :=
          Nat.add_le_add_left (Nat.mul_le_mul_right _ hg) _
        _ = (u * current + reserve * admitted) * current' := by ring
    have h4 : reserve * (current - admitted) + added * current ≤ u * current := by
      rw [Nat.mul_sub]
      rw [Nat.add_mul] at h3
      have := Nat.mul_le_mul_left reserve ha
      omega
    have h5 : added ≤ u := Nat.le_of_mul_le_mul_right ((Nat.le_add_left _ _).trans h4) hc
    have h6 : cdiv (reserve * (current - admitted)) current ≤ u - added := by
      rw [cdiv_le_iff hc, Nat.sub_mul]
      omega
    omega
  unfold admittedCash
  omega

/-- The unpriced inventory that `admitted_cash` takes off cash: what the principal lent by
ordinary LPs does not already hold. `offset` is in units of `unit` per atom. -/
def unpricedCash (offset unit slot principal ordinary supply : ℕ) : ℕ :=
  cdiv offset unit - max slot principal * ordinary / supply

/-- `leverage_reference_depth`, from the admitted cash of the two sides and the value of the
collateral side's cash in debt units. -/
def referenceDepth (cash debtCash value : ℕ) : ℕ := cash * min debtCash value / value

/-- The reference is the smaller side: never more than the collateral cash, and never worth more
than the debt side's cash. -/
theorem referenceDepth_le {cash debtCash value : ℕ} :
    referenceDepth cash debtCash value ≤ cash ∧ referenceDepth cash debtCash value * value ≤ cash * debtCash := by
  constructor
  · exact Nat.div_le_of_le_mul (by rw [mul_comm value]; exact Nat.mul_le_mul_left _ (min_le_right _ _))
  · exact (Nat.div_mul_le_self _ _).trans (Nat.mul_le_mul_left _ (min_le_left _ _))

end Leverage

end Dusk
