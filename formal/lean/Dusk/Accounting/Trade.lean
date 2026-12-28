import Dusk.Accounting.Interest
import Dusk.Accounting.Leverage

/-!
# A leveraged trade as a whole

`apply_with_depth_refill` (`transitions/amm/swap.rs`) puts a leveraged trade together: the reserve and debt
kernel (`Leverage.run`), the interest it pays or leaves unpaid (`Interest.shares`), a write-off
(`apply_leverage_socialized_loss`), the fees that stay in the pool, the settlement rounding the trade pays, and the
vaults' rebuilds (`ConcentratedHlpTransition::consume`).

`own` is what ordinary LPs and the vaults hold of a token: the curve's reserve less what a vault's debt funds.

What the README ("Settlement rounding", "Exact settlement") and the doc comments of `rounding.rs` and
`harvest.rs` say, which the model follows:

* A trade rebuilds each active vault. Whoever makes a vault rebuild pays it, for each rebuild, one atom of its target
  valued in the token paid in, less what the vault is sure to earn from the trade's own fee
  (`SettlementRounding`). A swap, a decrease and a partial close pay for one rebuild, an open or an increase that
  borrows for two, a full close and a liquidation for none (`rebuilds`). The payment comes off the input before
  the quote, so the quote is priced on what is left, and it is booked as a swap fee of that vault, outside the
  curve: fee custody of the token paid in gains it, and it moves neither the price nor a hedge.
* A rebuild leaves a vault its equity in whole srLP shares and a whole debt. The part of a share it cannot hold, its
  leftover, is credited to that vault's holders as interest of its target token (`hold_hlp_leftover`): `credited`
  gains it, no cash moves, and so the curve, and what LPs hold, gives it up.

The theorems:

* `run_spec`: a trade moves what LPs hold by the amounts paid in and out, the surcharge kept, the interest the
  vaults pay, the debt written off, less the protocol's own part of that, and the vaults' leftovers. Repaid debt
  and interest never touch it, nor does the settlement rounding. Afterwards the reserve is still cash, debt and the
  vault's part, and the protocol isn't owed more than the interest outstanding. The program checks both after every
  trade, so these checks can't refuse one. Fee custody gains the claimable fee and the settlement rounding.
* `run_rounding`, `run_leftover`, `run_accounts`: every atom of the settlement rounding is booked once, in fee
  custody, and every leftover atom once, in `credited` of its token; neither changes anything else, nor whether the
  trade goes through. `run_free`: a trade that pays for no rebuild pays no rounding.
* `run_plain`: opening, reducing or closing a position leaves the pool what a plain swap would, but for at most one
  unit that is booked as interest.
* `settled_isSome`: the interest ledger can't refuse a repayment, a close or a liquidation because of rounding.

Retired with the mechanisms they described: the compounded fee and the junior seed taken out of it
(`Quote.compounded`, `Quote.seed`, the `seed` of `Pool.rebuild`), and fees in the token paid out (`Quote.onInput`).
Fees are always in the token paid in now.
-/

namespace Dusk

namespace Trade

open Debt

variable {N : ℕ}

/-- `public_unpaid_interest`: what the public owes above its principal. -/
def due (N : ℕ) (s : Leverage.Side) : ℕ :=
  unrealized (ofShares N s.isolated s.index) s.isolatedPrincipal +
    unrealized (ofShares N s.fixed s.index) s.fixedPrincipal

/-- One token of the pool: the kernel's view of it, its interest ledger, and `leg`, the reserve that the debt of
the vault borrowing this token funds. `fraction` is the part of a unit the protocol hasn't been credited yet, in
units of `2⁻⁶⁴`. No trade starts with a recorded deficit. -/
structure Pool where
  side : Leverage.Side
  funding : ℕ
  credited : ℕ
  unpaid : ℕ
  pending : ℕ
  fraction : ℕ
  leg : ℕ
deriving DecidableEq, Repr

namespace Pool

/-- The same token as `Interest.Side`. -/
def ledger (N : ℕ) (p : Pool) : Interest.Side where
  live := p.side.live
  cash := p.side.cash
  publicDue := due N p.side
  funding := p.funding
  credited := p.credited
  unpaid := p.unpaid
  deficit := 0
  pending := p.pending

/-- What ordinary LPs and the vaults hold. -/
def own (N : ℕ) (p : Pool) : ℤ := (p.ledger N).curve - p.leg

/-- What the program checks after every trade (`assert_virtual_reserve_invariant`, `assert_interest_ledger`). -/
structure Sound (N : ℕ) (p : Pool) : Prop where
  reserve : p.side.excess N = p.leg
  owed : p.unpaid ≤ due N p.side + p.funding

/-- `credit_interest`: `gross` of new public interest, which the reserve already counts. -/
def credit (markup gross : ℕ) (p : Pool) : Pool :=
  let s := Interest.split gross markup (10000 + markup) p.fraction
  { p with credited := p.credited + (gross - s.1), unpaid := p.unpaid + s.1, fraction := s.2 }

/-- `settle_public_interest`, once the kernel has changed the debt: `before` was due until then, and `paid` of it
came in. Returns the protocol's part of the interest nobody paid. -/
def settle (N markup before paid : ℕ) (p : Pool) : Option (Pool × ℕ) :=
  let now := due N p.side
  if before < now then
    if paid = 0 then some (p.credit markup (now - before), 0) else none
  else
    let s := Interest.shares p.unpaid (before + p.funding) (before - now) paid
    if paid ≤ before - now ∧ s.1 ≤ p.side.live ∧ s.1 ≤ p.side.cash then
      some ({ p with side := { p.side with live := p.side.live - s.1, cash := p.side.cash - s.1 }
                     unpaid := p.unpaid - s.1 - s.2, pending := p.pending + s.1 }, s.2)
    else none

/-- `apply_leverage_socialized_loss`: debt that nobody pays leaves the reserve. A loss of more than LPs have in
this token stops the trade. -/
def lose (lost : ℕ) (p : Pool) : Option Pool :=
  if lost = 0 then some p
  else if lost ≤ p.side.live ∧ p.credited + p.unpaid ≤ p.side.live - lost + p.funding then
    some { p with side := { p.side with live := p.side.live - lost } }
  else none

/-- Tokens that stay in the pool. -/
def add (n : ℕ) (p : Pool) : Pool :=
  { p with side := { p.side with live := p.side.live + n, cash := p.side.cash + n } }

/-- How much of a surcharge `credit_protected_recenter_reserve` locks up. `bucket` is what is locked already. -/
def locked (surcharge bucket : ℕ) (p : Pool) : ℕ := min surcharge (p.side.live - bucket)

/-- `consume`: the vault borrowing this token pays `paid` of its interest and its new debt funds `leg`; the vault whose
target this token is leaves `left` over, which its holders are credited as interest (`hold_hlp_leftover`): the
curve gives it up, not cash. The protocol's part of the interest leaves as far as there is cash. The rest of it,
which is returned, stays with LPs. -/
def rebuild (N paid leg left : ℕ) (p : Pool) : Option (Pool × ℕ) :=
  let share := (Interest.shares p.unpaid (due N p.side + p.funding) paid paid).1
  let taken := min share p.side.cash
  if paid ≤ p.funding ∧ taken + p.leg ≤ p.side.live then
    some ({ p with side := { p.side with live := p.side.live - taken - p.leg + leg, cash := p.side.cash - taken }
                   funding := p.funding - paid, credited := p.credited + left, unpaid := p.unpaid - share,
                   pending := p.pending + taken, leg := leg },
      share - taken)
  else none

/-! ### What each step does to the LPs' part -/

theorem own_eq (p : Pool) : p.own N = p.side.live + p.funding - p.credited - p.unpaid - p.leg := by
  simp only [own, ledger, Interest.Side.curve]; ring

theorem excess_eq (s : Leverage.Side) : s.excess N = s.live - s.cash - s.debt N := rfl

theorem credit_spec {markup gross : ℕ} {p : Pool} (hf : p.fraction < 2 ^ 64) :
    (p.credit markup gross).own N = p.own N - gross ∧ (p.credit markup gross).unpaid ≤ p.unpaid + gross ∧
      (p.credit markup gross).side = p.side ∧ (p.credit markup gross).funding = p.funding ∧
        (p.credit markup gross).leg = p.leg := by
  have h : (Interest.split gross markup (10000 + markup) p.fraction).1 ≤ gross :=
    Interest.split_le (by omega) (by omega) hf
  unfold credit
  dsimp only
  generalize Interest.split gross markup (10000 + markup) p.fraction = s at *
  refine ⟨?_, ?_, rfl, rfl, rfl⟩
  · simp only [own_eq]
    omega
  · omega

/-- Paying or writing off interest changes what LPs hold by what the change of the debt hasn't: nothing once the
debt itself is counted. -/
theorem settle_spec {markup before paid written : ℕ} {p t : Pool} (hf : p.fraction < 2 ^ 64)
    (hu : p.unpaid ≤ before + p.funding) (h : p.settle N markup before paid = some (t, written)) :
    t.own N = p.own N + before - due N p.side - (before - due N p.side : ℕ) + written ∧
      t.side.excess N = p.side.excess N ∧ t.unpaid ≤ due N t.side + t.funding ∧ due N t.side = due N p.side ∧
        t.leg = p.leg ∧ t.funding = p.funding ∧ written ≤ before - due N p.side - paid := by
  unfold settle at h
  dsimp only at h
  split at h
  · rename_i h1
    split at h
    · obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
      obtain ⟨h2, h3, h4, h5, h6⟩ :=
        credit_spec (N := N) (markup := markup) (gross := due N p.side - before) hf
      generalize p.credit markup (due N p.side - before) = t at *
      rw [h4, h5]
      refine ⟨?_, rfl, ?_, rfl, h6, rfl, Nat.zero_le _⟩ <;> omega
    · cases h
  · rename_i h1
    push Not at h1
    split at h
    · rename_i g
      obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
      have h2 := Interest.shares_spec hu (removed := before - due N p.side) (by omega) g.1
      dsimp only at h2
      generalize Interest.shares p.unpaid (before + p.funding) (before - due N p.side) paid = s at *
      obtain ⟨g1, g2, g3⟩ := g
      obtain ⟨a1, a2, a3, a4⟩ := h2
      refine ⟨?_, ?_, ?_, rfl, rfl, rfl, a2⟩
      · simp only [own_eq]; omega
      · simp only [Leverage.Side.excess, Leverage.Side.debt]; omega
      · change p.unpaid - s.1 - s.2 ≤ due N p.side + p.funding
        omega
    · cases h

theorem lose_spec {lost : ℕ} {p t : Pool} (h : p.lose lost = some t) :
    t.own N = p.own N - lost ∧ t.side.excess N = p.side.excess N - lost ∧ due N t.side = due N p.side ∧
      t.leg = p.leg ∧ t.funding = p.funding ∧ t.unpaid = p.unpaid ∧ t.fraction = p.fraction ∧
        t.side.cash = p.side.cash := by
  unfold lose at h
  split at h
  · rename_i h0
    obtain rfl := Option.some.inj h
    subst h0
    exact ⟨by simp, by simp, rfl, rfl, rfl, rfl, rfl, rfl⟩
  · split at h
    · rename_i g
      obtain rfl := Option.some.inj h
      refine ⟨?_, ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
      · simp only [own_eq]; omega
      · simp only [Leverage.Side.excess, Leverage.Side.debt]; omega
    · cases h

theorem add_spec {n : ℕ} {p : Pool} :
    (p.add n).own N = p.own N + n ∧ (p.add n).side.excess N = p.side.excess N := by
  constructor
  · simp only [own_eq, add]; push_cast; ring
  · simp only [add, Leverage.Side.excess, Leverage.Side.debt]; push_cast; ring

/-- The vault pays its interest out of what it and the LPs hold, the leftover leaves what they hold for `credited`,
and nothing else moves with them. -/
theorem rebuild_spec {paid leg left short : ℕ} {p t : Pool} (hu : p.unpaid ≤ due N p.side + p.funding)
    (h : p.rebuild N paid leg left = some (t, short)) :
    t.own N = p.own N - paid + short - left ∧ t.side.excess N - t.leg = p.side.excess N - p.leg ∧
      t.unpaid ≤ due N t.side + t.funding ∧ t.leg = leg ∧ short ≤ paid ∧ due N t.side = due N p.side ∧
        t.credited = p.credited + left := by
  unfold rebuild at h
  dsimp only at h
  split at h
  · rename_i g
    obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
    obtain ⟨g2, g3⟩ := g
    have h2 := Interest.shares_spec hu (removed := paid) (paid := paid) (by omega) le_rfl
    dsimp only at h2
    generalize Interest.shares p.unpaid (due N p.side + p.funding) paid paid = s at *
    obtain ⟨a1, a2, a3, a4⟩ := h2
    refine ⟨?_, ?_, ?_, rfl, by omega, rfl, rfl⟩
    · simp only [own_eq]; omega
    · simp only [Leverage.Side.excess, Leverage.Side.debt]; omega
    · change p.unpaid - s.1 ≤ due N p.side + (p.funding - paid)
      omega
  · cases h

/-- The leftover changes nothing but `credited`, and never refuses a rebuild. -/
theorem rebuild_left {paid leg left : ℕ} {p : Pool} :
    p.rebuild N paid leg left =
      (p.rebuild N paid leg 0).map fun t => ({ t.1 with credited := t.1.credited + left }, t.2) := by
  unfold rebuild
  dsimp only
  split <;> simp

end Pool

/-! ## The whole trade -/

/-- What the quote fixed. `paid` reaches the curve, `gross` leaves it and `out` is left of that after the fee. Every
fee is in the token paid in: `retained` is a surcharge kept back for the next recenter, and `claimable` the fee that
leaves the pool for fee custody. `roundIn` and `roundOut` are the settlement rounding the trade pays, in the token
paid in, to the vault whose target is the token paid in and to the one whose target is the token paid out. It was
taken off the input before the quote, so `paid` doesn't count it. -/
structure Quote where
  paid : ℕ
  out : ℕ
  gross : ℕ
  retained : ℕ
  claimable : ℕ
  roundIn : ℕ
  roundOut : ℕ

/-- The settlement rounding of both vaults. -/
def Quote.rounding (q : Quote) : ℕ := q.roundIn + q.roundOut

/-- What the hedges' new plan pays, installs and leaves over, for the token paid in and for the token paid out:
the interest the vault borrowing the token pays, the reserve its new debt funds, and what the vault whose target the
token is leaves over for its holders. -/
structure Hedges where
  paidIn : ℕ
  legIn : ℕ
  leftIn : ℕ
  paidOut : ℕ
  legOut : ℕ
  leftOut : ℕ

/-- The pools after a trade, and where the rest went: the surcharge locked up, the debt written off and the
protocol's own part of it, what cash couldn't pay the protocol of the vaults' interest, and what fee custody of the
token paid in gained. -/
structure Result where
  input : Pool
  output : Pool
  locked : ℕ
  lost : ℕ
  written : ℕ
  shortIn : ℕ
  shortOut : ℕ
  custody : ℕ
deriving DecidableEq, Repr

/-- How many vault rebuilds a trade pays settlement rounding for (README, "Settlement rounding"): a swap, a decrease
and a partial close one, an open or an increase that borrows two (the second for the full close that follows), a
full close and a liquidation none. `full` says whether a close closes the whole position. -/
def rebuilds (full : Bool) : Leverage.Policy → ℕ
  | .spot | .decrease _ _ => 1
  | .borrow _ => 2
  | .close _ _ _ => if full then 0 else 1
  | .liquidate _ _ | .settle .. => 0

/-- The interest a policy settles: a borrow can round new interest up, the others pay or cancel some. -/
def settled (N markup : ℕ) (policy : Leverage.Policy) (a b : Pool) (o : Leverage.Outcome) :
    Option (Pool × Pool × ℕ) :=
  let a' : Pool := { a with side := o.input }
  let b' : Pool := { b with side := o.output }
  match policy with
  | .spot => some (a', b', 0)
  | .borrow _ => (a'.settle N markup (due N a.side) 0).map fun t => (t.1, b', 0)
  | _ => (b'.settle N markup (due N b.side) o.cleared.interest).map fun t => (a', t.1, t.2)

/-- The surcharge that stays in the pool, on the side paid in, and what of it is locked up. -/
def collect (q : Quote) (bucket : ℕ) (p : Pool) : Pool × ℕ :=
  (p.add (q.retained - p.locked q.retained bucket), p.locked q.retained bucket)

/-- `apply_with_depth_refill`. `bucket` is the surcharge the token paid in has locked up already. A trade that pays
for no rebuild can't be charged settlement rounding. The rounding goes to fee custody with the claimable fee and
touches neither pool. -/
def run (N most markup : ℕ) (full : Bool) (policy : Leverage.Policy) (a b : Pool) (bucket : ℕ) (q : Quote)
    (h : Hedges) : Option Result :=
  if rebuilds full policy = 0 ∧ q.rounding ≠ 0 then none
  else
    (Leverage.run N most policy a.side b.side q.paid q.out q.gross).bind fun o =>
      (settled N markup policy a b o).bind fun s =>
        (s.2.1.lose o.lost).bind fun b' =>
          let kept := collect q bucket s.1
          (kept.1.rebuild N h.paidIn h.legIn h.leftIn).bind fun t =>
            (b'.rebuild N h.paidOut h.legOut h.leftOut).map fun u =>
              ⟨t.1, u.1, kept.2, o.lost, s.2.2, t.2, u.2, q.claimable + q.rounding⟩

/-- What the surcharge adds to what LPs and the vaults hold. -/
def Quote.kept (q : Quote) (locked : ℕ) : ℤ := (q.retained : ℤ) - locked

/-! ### The kernel's part -/

theorem receive_due (hN : 0 < N) {policy : Leverage.Policy} {s t : Leverage.Side} {paid added : ℕ}
    (hs : s.isolatedPrincipal ≤ ofShares N s.isolated s.index)
    (h : Leverage.receive N policy s paid = some (t, added)) :
    (t.live : ℤ) - due N t = s.live - due N s + paid ∧ due N s ≤ due N t ∧
      ((∀ amount, policy ≠ .borrow amount) → due N t = due N s) := by
  unfold Leverage.receive at h
  split at h
  · rename_i amount
    dsimp only at h
    split at h
    · rename_i g
      obtain ⟨-, hi, hc⟩ := g
      obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
      have h1 := Leverage.borrow_grows (N := N) (s := s.isolated) (amount := amount) hN hi
      have h2 : ofShares N s.isolated s.index ≤ ofShares N (s.isolated + toShares N amount s.index) s.index :=
        ofShares_mono (Nat.le_add_right _ _)
      refine ⟨?_, ?_, fun h => absurd rfl (h amount)⟩ <;> simp only [due, unrealized] <;> omega
    · cases h
  · obtain ⟨rfl, rfl⟩ := Prod.mk.injEq .. ▸ Option.some.inj h
    refine ⟨?_, le_rfl, fun _ => rfl⟩
    simp only [due]
    omega

theorem clear_due {s : Leverage.Side} {shares principal most : ℕ} {c : Leverage.Clearance}
    (h : Leverage.clear N s shares principal most = some c) :
    due N s - due N (s.less c.burned c.principal) = c.interest ∧
      due N (s.less c.burned c.principal) ≤ due N s + 1 := by
  unfold Leverage.clear at h
  dsimp only at h
  split at h
  · rename_i g
    obtain ⟨-, -, -, -, -, -, -, -, -, g, -, -⟩ := g
    obtain rfl := Option.some.inj h
    have h1 := Leverage.reduction_add (N := N) (s := s.isolated) (i := s.index)
      (n := burnFor N shares s.isolated s.index most)
    simp only [due, Leverage.Side.less]
    rw [← h1, Nat.add_sub_cancel_left] at g ⊢
    omega
  · cases h

/-- Every unit of interest that leaves the books was paid, or is part of what is written off. -/
theorem repay_due (hN : 0 < N) {most : ℕ} {policy : Leverage.Policy} {s : Leverage.Side} {out gross : ℕ}
    {t : Leverage.Step} (hfit : ofShares N s.isolated s.index ≤ most)
    (h : Leverage.repay N most policy s out gross = some t) :
    due N s - due N t.side ≤ t.cleared.interest + t.lost := by
  unfold Leverage.repay at h
  split at h
  · obtain rfl := Option.some.inj h; simp
  · obtain rfl := Option.some.inj h; simp
  · obtain ⟨c, hc, rfl⟩ := Option.map_eq_some_iff.1 h
    exact (clear_due hc).1.le
  · rename_i shares principal burn
    split at h
    · split at h
      · obtain rfl := Option.some.inj h; simp
      · cases h
    · split at h
      · obtain ⟨c, hc, h⟩ := Option.bind_eq_some_iff.1 h
        split at h
        · obtain rfl := Option.some.inj h
          exact (clear_due hc).1.le
        · cases h
      · cases h
  · rename_i shares principal
    dsimp only at h
    split at h
    · rename_i g
      obtain ⟨-, hi, -, hs, -, -, -, -, g1, g2⟩ := g
      obtain rfl := Option.some.inj h
      have h1 := Leverage.reduction_add (N := N) (s := s.isolated) (i := s.index) (n := shares)
      rw [Leverage.burnFor_full hN hi hs hfit] at g1 ⊢
      simp only [due, unrealized, Leverage.Side.less]
      generalize reduction N s.isolated s.index shares = full at *
      generalize ofShares N s.isolated s.index = debt at *
      generalize ofShares N (s.isolated - shares) s.index = left at *
      omega
    · cases h
  · rename_i isolated full shares principal reduced repayment
    cases isolated <;> simp only [Bool.false_eq_true, ite_false, ite_true] at h <;> split at h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, h5, h6, h7⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := Leverage.reduction_add (N := N) (s := s.fixed) (i := s.index) (n := shares)
      simp only [due, unrealized, Leverage.Side.lessFixed]
      omega
    · cases h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, h5, h6, h7⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := Leverage.reduction_add (N := N) (s := s.isolated) (i := s.index) (n := shares)
      simp only [due, unrealized, Leverage.Side.less]
      omega
    · cases h

/-- Only a liquidation leaves debt unpaid. -/
theorem repay_whole {most : ℕ} {policy : Leverage.Policy} {s : Leverage.Side} {out gross : ℕ} {t : Leverage.Step}
    (h : Leverage.repay N most policy s out gross = some t)
    (hl : ∀ shares principal, policy ≠ .liquidate shares principal)
    (hs : ∀ isolated full shares principal reduced repayment,
      policy ≠ .settle isolated full shares principal reduced repayment) : t.lost = 0 := by
  unfold Leverage.repay at h
  split at h
  · obtain rfl := Option.some.inj h; rfl
  · obtain rfl := Option.some.inj h; rfl
  · obtain ⟨c, hc, rfl⟩ := Option.map_eq_some_iff.1 h; rfl
  · split at h
    · split at h
      · obtain rfl := Option.some.inj h; rfl
      · cases h
    · split at h
      · obtain ⟨c, hc, h⟩ := Option.bind_eq_some_iff.1 h
        split at h
        · obtain rfl := Option.some.inj h; rfl
        · cases h
      · cases h
  · exact absurd rfl (hl _ _)
  · exact absurd rfl (hs _ _ _ _ _ _)

/-- Rounding turns at most one unit of LP principal into interest. A liquidation's own numbers must allow for that,
and `liquidation_debt_allocation` checks that they do. No instruction uses `Liquidate`. -/
theorem repay_rounded {most : ℕ} {policy : Leverage.Policy} {s : Leverage.Side} {out gross : ℕ}
    {t : Leverage.Step} (h : Leverage.repay N most policy s out gross = some t)
    (hl : ∀ shares principal, policy ≠ .liquidate shares principal)
    (hp : ∀ isolated full shares principal reduced repayment,
      policy = .settle isolated full shares principal reduced repayment → principal ≤ reduced + 1) :
    due N t.side ≤ due N s + 1 := by
  unfold Leverage.repay at h
  split at h
  · obtain rfl := Option.some.inj h; simp
  · obtain rfl := Option.some.inj h; simp
  · obtain ⟨c, hc, rfl⟩ := Option.map_eq_some_iff.1 h
    exact (clear_due hc).2
  · rename_i shares principal burn
    split at h
    · split at h
      · obtain rfl := Option.some.inj h; simp
      · cases h
    · split at h
      · obtain ⟨c, hc, h⟩ := Option.bind_eq_some_iff.1 h
        split at h
        · obtain rfl := Option.some.inj h
          exact (clear_due hc).2
        · cases h
      · cases h
  · exact absurd rfl (hl _ _)
  · rename_i isolated full shares principal reduced repayment
    have h0 := hp _ _ _ _ _ _ rfl
    cases isolated <;> simp only [Bool.false_eq_true, ite_false, ite_true] at h <;> split at h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, h5, h6, h7⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := Leverage.reduction_add (N := N) (s := s.fixed) (i := s.index) (n := shares)
      simp only [due, unrealized, Leverage.Side.lessFixed]
      omega
    · cases h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, h5, h6, h7⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := Leverage.reduction_add (N := N) (s := s.isolated) (i := s.index) (n := shares)
      simp only [due, unrealized, Leverage.Side.less]
      omega
    · cases h

/-! ### The whole trade -/

theorem collect_spec {q : Quote} {bucket : ℕ} {p : Pool} :
    (collect q bucket p).1.own N = p.own N + ((q.retained : ℤ) - (collect q bucket p).2) ∧
      (collect q bucket p).1.side.excess N = p.side.excess N ∧ (collect q bucket p).1.leg = p.leg ∧
        (collect q bucket p).1.unpaid = p.unpaid ∧ (collect q bucket p).1.funding = p.funding ∧
          due N (collect q bucket p).1.side = due N p.side ∧ (collect q bucket p).2 ≤ q.retained := by
  have h : p.locked q.retained bucket ≤ q.retained := Nat.min_le_left _ _
  obtain ⟨h3, h4⟩ := p.add_spec (N := N) (n := q.retained - p.locked q.retained bucket)
  unfold collect
  dsimp only
  refine ⟨?_, h4, rfl, rfl, rfl, rfl, h⟩
  rw [h3]
  omega

theorem run_due (hN : 0 < N) {most : ℕ} {policy : Leverage.Policy} {a b : Leverage.Side} {paid out gross : ℕ}
    {o : Leverage.Outcome} (hcover : a.isolatedPrincipal ≤ ofShares N a.isolated a.index)
    (hfit : ofShares N b.isolated b.index ≤ most) (h : Leverage.run N most policy a b paid out gross = some o) :
    (o.input.live : ℤ) - due N o.input = a.live - due N a + paid ∧ due N a ≤ due N o.input ∧
      ((∀ amount, policy ≠ .borrow amount) → due N o.input = due N a) ∧ (o.output.live : ℤ) = b.live - gross ∧
        due N b - due N o.output ≤ o.cleared.interest + o.lost ∧
          ((policy = .spot ∨ ∃ amount, policy = .borrow amount) → due N o.output = due N b) := by
  unfold Leverage.run at h
  split at h
  · obtain ⟨t, ht, h⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨⟨a', added⟩, hr, h⟩ := Option.bind_eq_some_iff.1 h
    split at h
    · rename_i g
      obtain rfl := Option.some.inj h
      obtain ⟨h1, h2, h3⟩ := receive_due hN hcover hr
      refine ⟨h1, h2, h3, ?_, repay_due hN hfit ht, ?_⟩
      · dsimp only; omega
      · rintro (rfl | ⟨amount, rfl⟩) <;> · obtain rfl := Option.some.inj ht; rfl
    · cases h
  · cases h

/-- What the interest step leaves of the kernel's result, side by side. -/
theorem settled_spec (hN : 0 < N) {most markup paid out gross : ℕ} {policy : Leverage.Policy} {a b : Pool}
    {o : Leverage.Outcome} {s : Pool × Pool × ℕ}
    (hcover : a.side.isolatedPrincipal ≤ ofShares N a.side.isolated a.side.index)
    (hfit : ofShares N b.side.isolated b.side.index ≤ most) (hfa : a.fraction < 2 ^ 64) (hfb : b.fraction < 2 ^ 64)
    (ha : a.Sound N) (hb : b.Sound N) (ho : Leverage.run N most policy a.side b.side paid out gross = some o)
    (h : settled N markup policy a b o = some s) :
    (s.1.own N = a.own N + paid ∧ s.1.side.excess N = a.leg ∧ s.1.leg = a.leg ∧
      s.1.unpaid ≤ due N s.1.side + s.1.funding) ∧
    (s.2.1.own N = b.own N - gross + s.2.2 - (due N s.2.1.side - due N b.side : ℕ) ∧
      s.2.1.side.excess N = b.leg + o.lost ∧ s.2.1.leg = b.leg ∧
        s.2.1.unpaid ≤ due N s.2.1.side + s.2.1.funding ∧ s.2.2 ≤ o.lost) := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := run_due hN hcover hfit ho
  obtain ⟨k1, k2⟩ := Leverage.run_kept hN hfit ho
  obtain ⟨a1, a2⟩ := ha
  obtain ⟨b1, b2⟩ := hb
  -- The side the trade pays into, and the one it pays out of, before any interest is settled.
  have plainIn (hp : due N o.input = due N a.side) :
      ({ a with side := o.input } : Pool).own N = a.own N + paid ∧ o.input.excess N = a.leg ∧
        a.unpaid ≤ due N o.input + a.funding := by
    refine ⟨?_, k1.trans a1, by omega⟩
    simp only [Pool.own_eq]; omega
  have plainOut (hp : due N o.output = due N b.side) :
      ({ b with side := o.output } : Pool).own N = b.own N - gross + (0 : ℕ) - (due N o.output - due N b.side : ℕ) ∧
        o.output.excess N = b.leg + o.lost ∧ b.unpaid ≤ due N o.output + b.funding := by
    refine ⟨?_, by rw [k2, b1], by omega⟩
    simp only [Pool.own_eq]; omega
  have paidOff {t : Pool × ℕ}
      (ht : ({ b with side := o.output } : Pool).settle N markup (due N b.side) o.cleared.interest = some t) :
      t.1.own N = b.own N - gross + t.2 - (due N t.1.side - due N b.side : ℕ) ∧
        t.1.side.excess N = b.leg + o.lost ∧ t.1.leg = b.leg ∧ t.1.unpaid ≤ due N t.1.side + t.1.funding ∧
          t.2 ≤ o.lost := by
    obtain ⟨c1, c2, c3, c4, c5, c6, c7⟩ := Pool.settle_spec (p := { b with side := o.output }) hfb b2 ht
    dsimp only at c1 c2 c4 c5 c6 c7
    refine ⟨?_, by rw [c2, k2, b1], c5, c3, by omega⟩
    rw [c1, c4]
    simp only [Pool.own_eq]
    omega
  unfold settled at h
  dsimp only at h
  split at h
  · obtain rfl := Option.some.inj h
    obtain ⟨c1, c2, c3⟩ := plainIn (h3 (by simp))
    obtain ⟨d1, d2, d3⟩ := plainOut (h6 (Or.inl rfl))
    exact ⟨⟨c1, c2, rfl, c3⟩, d1, d2, rfl, d3, Nat.zero_le _⟩
  · rename_i amount
    obtain ⟨t, ht, rfl⟩ := Option.map_eq_some_iff.1 h
    obtain ⟨d1, d2, d3⟩ := plainOut (h6 (Or.inr ⟨_, rfl⟩))
    obtain ⟨c1, c2, c3, c4, c5, c6, c7⟩ := Pool.settle_spec (p := { a with side := o.input }) hfa a2 ht
    dsimp only at c1 c2 c4 c5 c6 c7
    refine ⟨⟨?_, by rw [c2, k1, a1], c5, c3⟩, d1, d2, rfl, d3, Nat.zero_le _⟩
    rw [c1]
    simp only [Pool.own_eq]
    omega
  · obtain ⟨t, ht, rfl⟩ := Option.map_eq_some_iff.1 h
    obtain ⟨c1, c2, c3⟩ := plainIn (h3 (by assumption))
    exact ⟨⟨c1, c2, rfl, c3⟩, paidOff ht⟩

/-- What a side needs before the trade: the program's own invariants, and a carry below one unit. -/
structure Ready (N : ℕ) (p : Pool) : Prop where
  sound : p.Sound N
  fraction : p.fraction < 2 ^ 64

variable {most markup bucket : ℕ} {full : Bool} {policy : Leverage.Policy} {a b : Pool} {q : Quote} {k : Hedges}
  {r : Result}

/-- `run`, step by step. -/
theorem run_steps (h : run N most markup full policy a b bucket q k = some r) :
    ¬(rebuilds full policy = 0 ∧ q.rounding ≠ 0) ∧ ∃ o s b' t u,
      Leverage.run N most policy a.side b.side q.paid q.out q.gross = some o ∧
        settled N markup policy a b o = some s ∧ s.2.1.lose o.lost = some b' ∧
          (collect q bucket s.1).1.rebuild N k.paidIn k.legIn k.leftIn = some t ∧
            b'.rebuild N k.paidOut k.legOut k.leftOut = some u ∧
              r = ⟨t.1, u.1, (collect q bucket s.1).2, o.lost, s.2.2, t.2, u.2, q.claimable + q.rounding⟩ := by
  unfold run at h
  split at h
  · cases h
  · rename_i hg
    obtain ⟨o, ho, h⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨s, hs, h⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨b', hb, h⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨t, ht, h⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨u, hu, rfl⟩ := Option.map_eq_some_iff.1 h
    exact ⟨hg, o, s, b', t, u, ho, hs, hb, ht, hu, rfl⟩

theorem run_spec (hN : 0 < N) (hcover : a.side.isolatedPrincipal ≤ ofShares N a.side.isolated a.side.index)
    (hfit : ofShares N b.side.isolated b.side.index ≤ most) (ha : Ready N a) (hb : Ready N b)
    (h : run N most markup full policy a b bucket q k = some r) :
    (r.input.own N = a.own N + q.paid + q.kept r.locked - k.paidIn + r.shortIn - k.leftIn ∧
      r.output.own N = b.own N - q.gross - (r.lost - r.written) - (due N r.output.side - due N b.side : ℕ) -
        k.paidOut + r.shortOut - k.leftOut) ∧
    (r.written ≤ r.lost ∧ r.shortIn ≤ k.paidIn ∧ r.shortOut ≤ k.paidOut ∧ r.locked ≤ q.retained) ∧
    (r.input.Sound N ∧ r.output.Sound N) ∧ r.custody = q.claimable + q.rounding := by
  obtain ⟨-, o, ⟨a', b', written⟩, c, ⟨t, short⟩, ⟨u, short'⟩, ho, hs, hc, ht, hu, rfl⟩ := run_steps h
  obtain ⟨⟨a1, a2, a3, a4⟩, b1, b2, b3, b4, b5⟩ :=
    settled_spec hN hcover hfit ha.fraction hb.fraction ha.sound hb.sound ho hs
  dsimp only at a1 a2 a3 a4 b1 b2 b3 b4 b5 hc ht hu ⊢
  obtain ⟨c1, c2, c3, c4, c5, c6, -, -⟩ := Pool.lose_spec (N := N) hc
  obtain ⟨d1, d2, d3, d4, d5, d6, d7⟩ := collect_spec (N := N) (q := q) (bucket := bucket) (p := a')
  obtain ⟨t1, t2, t3, t4, t5, t6, -⟩ := Pool.rebuild_spec (by rw [d4, d5, d6]; exact a4) ht
  obtain ⟨u1, u2, u3, u4, u5, u6, -⟩ := Pool.rebuild_spec (by rw [c3, c5, c6]; exact b4) hu
  simp only [Quote.kept]
  refine ⟨⟨?_, ?_⟩, ⟨b5, t5, u5, d7⟩, ⟨⟨?_, t3⟩, ⟨?_, u3⟩⟩, trivial⟩ <;> omega

/-- Where the losses and the public's interest of a trade come from: the kernel alone. -/
theorem run_kernel (hN : 0 < N) (hcover : a.side.isolatedPrincipal ≤ ofShares N a.side.isolated a.side.index)
    (hfit : ofShares N b.side.isolated b.side.index ≤ most) (ha : Ready N a) (hb : Ready N b)
    (h : run N most markup full policy a b bucket q k = some r) :
    ∃ t, Leverage.repay N most policy b.side q.out q.gross = some t ∧ r.lost = t.lost ∧
      due N r.output.side = due N t.side := by
  obtain ⟨-, o, ⟨a', b', written⟩, c, ⟨t, short⟩, ⟨u, short'⟩, ho, hs, hc, ht, hu, rfl⟩ := run_steps h
  have e1 : due N u.side = due N b'.side := by
    obtain ⟨-, -, c3, c4, c5, c6, -, -⟩ := Pool.lose_spec (N := N) hc
    obtain ⟨⟨-, -, -, -⟩, -, -, -, b4, -⟩ :=
      settled_spec hN hcover hfit ha.fraction hb.fraction ha.sound hb.sound ho hs
    dsimp only at b4 c3 c5 c6 hu
    exact (Pool.rebuild_spec (by rw [c3, c5, c6]; exact b4) hu).2.2.2.2.2.1.trans c3
  have e2 : due N b'.side = due N o.output := by
    unfold settled at hs
    dsimp only at hs
    split at hs
    · exact congrArg (fun s : Pool × Pool × ℕ => due N s.2.1.side) (Option.some.inj hs).symm
    · obtain ⟨t, ht, e⟩ := Option.map_eq_some_iff.1 hs
      exact congrArg (fun s : Pool × Pool × ℕ => due N s.2.1.side) e.symm
    · obtain ⟨t, ht, e⟩ := Option.map_eq_some_iff.1 hs
      exact (congrArg (fun s : Pool × Pool × ℕ => due N s.2.1.side) e.symm).trans
        (Pool.settle_spec (p := { b with side := o.output }) hb.fraction hb.sound.owed ht).2.2.2.1
  unfold Leverage.run at ho
  split at ho
  · obtain ⟨t, ht, ho⟩ := Option.bind_eq_some_iff.1 ho
    obtain ⟨⟨x, added⟩, -, ho⟩ := Option.bind_eq_some_iff.1 ho
    split at ho
    · obtain rfl := Option.some.inj ho
      exact ⟨t, ht, rfl, e1.trans e2⟩
    · cases ho
  · cases ho

/-- **Every trade books at most one unit of the token paid out as interest**, so that much is all `run_spec` leaves
open. A liquidation takes off principal of at most its debt and one unit, which `liquidation_debt_allocation`
checks. -/
theorem run_rounded (hN : 0 < N) (hcover : a.side.isolatedPrincipal ≤ ofShares N a.side.isolated a.side.index)
    (hfit : ofShares N b.side.isolated b.side.index ≤ most) (ha : Ready N a) (hb : Ready N b)
    (hl : ∀ shares principal, policy ≠ .liquidate shares principal)
    (hp : ∀ isolated full shares principal reduced repayment,
      policy = .settle isolated full shares principal reduced repayment → principal ≤ reduced + 1)
    (h : run N most markup full policy a b bucket q k = some r) : due N r.output.side ≤ due N b.side + 1 := by
  obtain ⟨t, ht, -, e⟩ := run_kernel hN hcover hfit ha hb h
  rw [e]
  exact repay_rounded ht hl hp

/-- **Opening, reducing or closing a position leaves the pool what a plain swap would**, but for the vaults' own
interest and leftovers. At most one unit of the token paid out is booked as interest instead. -/
theorem run_plain (hN : 0 < N) (hcover : a.side.isolatedPrincipal ≤ ofShares N a.side.isolated a.side.index)
    (hfit : ofShares N b.side.isolated b.side.index ≤ most) (ha : Ready N a) (hb : Ready N b)
    (hl : ∀ shares principal, policy ≠ .liquidate shares principal)
    (hs : ∀ isolated full shares principal reduced repayment,
      policy ≠ .settle isolated full shares principal reduced repayment)
    (h : run N most markup full policy a b bucket q k = some r) :
    r.input.own N = a.own N + q.paid + q.kept r.locked - k.paidIn + r.shortIn - k.leftIn ∧
      ∃ unit : ℕ, unit ≤ 1 ∧
        r.output.own N = b.own N - q.gross - unit - k.paidOut + r.shortOut - k.leftOut := by
  obtain ⟨⟨h1, h2⟩, ⟨h3, -, -, -⟩, -, -⟩ := run_spec hN hcover hfit ha hb h
  obtain ⟨t, ht, e, -⟩ := run_kernel hN hcover hfit ha hb h
  have h4 := repay_whole ht hl hs
  have h5 := run_rounded hN hcover hfit ha hb hl (fun i f s p r y e => absurd e (hs i f s p r y)) h
  refine ⟨h1, _, Nat.sub_le_iff_le_add'.2 h5, ?_⟩
  rw [h2]
  omega

/-! ### Settlement rounding and leftovers

Each atom of the settlement rounding is booked once, in fee custody, and each leftover atom once, in `credited` of
its target token. -/

/-- **The settlement rounding stays out of the pools.** The same trade without it does the same to both pools and
goes through or not alike; only fee custody gains the rounding on top. -/
theorem run_rounding :
    run N most markup full policy a b bucket q k =
      if rebuilds full policy = 0 ∧ q.rounding ≠ 0 then none
      else (run N most markup full policy a b bucket { q with roundIn := 0, roundOut := 0 } k).map
        fun r => { r with custody := r.custody + q.rounding } := by
  unfold run
  split
  · rfl
  · simp only [Quote.rounding, Nat.add_zero, ne_eq, not_true_eq_false, and_false, ite_false, Option.map_bind,
      Option.map_map, Function.comp_def]
    rfl

/-- **A leftover only moves into `credited`.** The same trade without the leftovers does everything else alike and
goes through or not alike; each token's `credited` gains its leftover on top. -/
theorem run_leftover :
    run N most markup full policy a b bucket q k =
      (run N most markup full policy a b bucket q { k with leftIn := 0, leftOut := 0 }).map fun r =>
        { r with input := { r.input with credited := r.input.credited + k.leftIn }
                 output := { r.output with credited := r.output.credited + k.leftOut } } := by
  unfold run
  split
  · rfl
  · simp only [Pool.rebuild_left (left := k.leftIn), Pool.rebuild_left (left := k.leftOut), Option.map_bind,
      Option.bind_map, Option.map_map, Function.comp_def]

/-- **Every atom of the settlement rounding and every leftover atom is accounted for, exactly once.** Against the
same trade with neither, fee custody gains exactly the rounding, the `credited` interest of each token exactly its
leftover, and nothing else differs: what LPs hold falls by each leftover and not at all by the rounding. -/
theorem run_accounts (h : run N most markup full policy a b bucket q k = some r) :
    ∃ r₀, run N most markup full policy a b bucket { q with roundIn := 0, roundOut := 0 }
        { k with leftIn := 0, leftOut := 0 } = some r₀ ∧
      r.custody = r₀.custody + q.rounding ∧ r₀.custody = q.claimable ∧
      r.input = { r₀.input with credited := r₀.input.credited + k.leftIn } ∧
      r.output = { r₀.output with credited := r₀.output.credited + k.leftOut } ∧
      r.input.own N = r₀.input.own N - k.leftIn ∧ r.output.own N = r₀.output.own N - k.leftOut ∧
      r.locked = r₀.locked ∧ r.lost = r₀.lost ∧ r.written = r₀.written ∧ r.shortIn = r₀.shortIn ∧
        r.shortOut = r₀.shortOut := by
  rw [run_rounding] at h
  split at h
  · cases h
  · obtain ⟨r', h', rfl⟩ := Option.map_eq_some_iff.1 h
    rw [run_leftover] at h'
    obtain ⟨r₀, h₀, rfl⟩ := Option.map_eq_some_iff.1 h'
    obtain ⟨-, o, s, b', t, u, -, -, -, -, -, rfl⟩ := run_steps h₀
    refine ⟨_, h₀, rfl, ?_, rfl, rfl, ?_, ?_, rfl, rfl, rfl, rfl, rfl⟩
    · simp [Quote.rounding]
    · simp only [Pool.own_eq]; push_cast; ring
    · simp only [Pool.own_eq]; push_cast; ring

/-- **A trade that pays for no rebuild pays no settlement rounding**: a full close or a liquidation books only its
claimable fee in fee custody. -/
theorem run_free (h0 : rebuilds full policy = 0) (h : run N most markup full policy a b bucket q k = some r) :
    q.rounding = 0 ∧ r.custody = q.claimable := by
  obtain ⟨hg, o, s, b', t, u, -, -, -, -, -, rfl⟩ := run_steps h
  have : q.rounding = 0 := by
    by_contra hr
    exact hg ⟨h0, hr⟩
  exact ⟨this, by simp [this]⟩

/-! ### The interest ledger never refuses a repayment

`settle_public_interest` stops a trade that pays more interest than leaves the books. Rounding can't cause that. -/

/-- Loans that each owe at least their principal, as every loan does (`principal_le_debt`, `Held.repaid`), owe it
together too. -/
theorem covered_of_loans (hN : 0 < N) {i : ℕ} (loans : List (ℕ × ℕ)) (h : ∀ q ∈ loans, q.2 ≤ ofShares N q.1 i) :
    (loans.map Prod.snd).sum ≤ ofShares N (loans.map Prod.fst).sum i := by
  have h1 : (loans.map Prod.snd).sum ≤ ((loans.map Prod.fst).map fun x => ofShares N x i).sum := by
    rw [List.map_map]
    exact List.sum_le_sum h
  exact h1.trans (sum_ofShares_le hN _)

/-- Both debt buckets owe at least their principal. -/
def Covered (N : ℕ) (s : Leverage.Side) : Prop :=
  s.isolatedPrincipal ≤ ofShares N s.isolated s.index ∧ s.fixedPrincipal ≤ ofShares N s.fixed s.index

/-- The interest a repayment brings in leaves the books. For a liquidation, whose numbers come from outside the
kernel, the loans have to be covered before and after it. -/
theorem repay_covered {policy : Leverage.Policy} {s : Leverage.Side} {out gross : ℕ} {t : Leverage.Step}
    (h : Leverage.repay N most policy s out gross = some t)
    (hl : ∀ shares principal, policy ≠ .liquidate shares principal)
    (hcover : (∃ isolated full shares principal reduced repayment,
      policy = .settle isolated full shares principal reduced repayment) → Covered N s ∧ Covered N t.side) :
    t.cleared.interest ≤ due N s - due N t.side := by
  unfold Leverage.repay at h
  split at h
  · obtain rfl := Option.some.inj h; exact Nat.zero_le _
  · obtain rfl := Option.some.inj h; exact Nat.zero_le _
  · obtain ⟨c, hc, rfl⟩ := Option.map_eq_some_iff.1 h
    exact (clear_due hc).1.ge
  · rename_i shares principal burn
    split at h
    · split at h
      · obtain rfl := Option.some.inj h; exact Nat.zero_le _
      · cases h
    · split at h
      · obtain ⟨c, hc, h⟩ := Option.bind_eq_some_iff.1 h
        split at h
        · obtain rfl := Option.some.inj h
          exact (clear_due hc).1.ge
        · cases h
      · cases h
  · exact absurd rfl (hl _ _)
  · rename_i isolated full shares principal reduced repayment
    obtain ⟨⟨c1, c2⟩, c3, c4⟩ := hcover ⟨_, _, _, _, _, _, rfl⟩
    cases isolated <;> simp only [Bool.false_eq_true, ite_false, ite_true] at h <;> split at h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, h5, h6, h7⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := Leverage.reduction_add (N := N) (s := s.fixed) (i := s.index) (n := shares)
      simp only [Leverage.Side.lessFixed] at c3 c4
      simp only [due, unrealized, Leverage.Side.lessFixed]
      omega
    · cases h
    · rename_i g
      obtain ⟨-, h1, -, h2, h3, h5, h6, h7⟩ := g
      obtain rfl := Option.some.inj h
      have h4 := Leverage.reduction_add (N := N) (s := s.isolated) (i := s.index) (n := shares)
      simp only [Leverage.Side.less] at c3 c4
      simp only [due, unrealized, Leverage.Side.less]
      omega
    · cases h

/-- **Once the kernel accepts a trade, only missing cash can make the interest ledger refuse it.** `hcash` asks for
the protocol's part of the interest paid, which the program sets aside before it lets the output go
(`settlement_cash_out`). -/
theorem settled_isSome (hN : 0 < N) {paid out gross : ℕ} {o : Leverage.Outcome}
    (hcover : a.side.isolatedPrincipal ≤ ofShares N a.side.isolated a.side.index)
    (hfit : ofShares N b.side.isolated b.side.index ≤ most) (ha : Ready N a) (hb : Ready N b)
    (ho : Leverage.run N most policy a.side b.side paid out gross = some o)
    (hl : ∀ shares principal, policy ≠ .liquidate shares principal)
    (hc : (∃ isolated full shares principal reduced repayment,
      policy = .settle isolated full shares principal reduced repayment) → Covered N b.side ∧ Covered N o.output)
    (hcash : (Interest.shares b.unpaid (due N b.side + b.funding) (due N b.side - due N o.output)
      o.cleared.interest).1 ≤ o.output.cash) : (settled N markup policy a b o).isSome := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := run_due hN hcover hfit ho
  obtain ⟨k1, k2⟩ := Leverage.run_kept hN hfit ho
  have hpaid : o.cleared.interest ≤ due N b.side - due N o.output := by
    unfold Leverage.run at ho
    split at ho
    · obtain ⟨t, ht, ho⟩ := Option.bind_eq_some_iff.1 ho
      obtain ⟨⟨x, added⟩, -, ho⟩ := Option.bind_eq_some_iff.1 ho
      split at ho
      · obtain rfl := Option.some.inj ho
        exact repay_covered ht hl hc
      · cases ho
    · cases ho
  have hlive : o.output.cash ≤ o.output.live := by
    have h7 := hb.sound.reserve
    simp only [Leverage.Side.excess, Leverage.Side.debt] at k2 h7
    omega
  unfold settled
  dsimp only
  split
  · rfl
  · rw [Option.isSome_map]
    unfold Pool.settle
    dsimp only
    split
    · rfl
    · have h8 : due N a.side - due N o.input = 0 := by omega
      have h9 := Interest.shares_spec (unpaid := a.unpaid) (interest := due N a.side + a.funding)
        (removed := due N a.side - due N o.input) (paid := 0) ha.sound.owed (by omega) (Nat.zero_le _)
      dsimp only at h9
      rw [ite_eq_left ⟨Nat.zero_le _, by omega, by omega⟩]
      rfl
  · rw [Option.isSome_map]
    unfold Pool.settle
    dsimp only
    split
    · rw [ite_eq_left (by omega)]
      rfl
    · rw [ite_eq_left ⟨hpaid, by omega, hcash⟩]
      rfl

end Trade

end Dusk
