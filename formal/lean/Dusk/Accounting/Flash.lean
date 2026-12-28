import Dusk.Accounting.Liquidation
import Dusk.Accounting.TransferFee
import Mathlib.Algebra.Order.Field.Basic
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Ring

/-!
# Who gets what in a liquidation

`transitions/flash_liquidation.rs`, `flash_settlement.rs` and `amm_liquidation.rs`. A flash
liquidation quotes a payment when it begins and splits it when it settles. Other positions can
borrow or repay in between, which moves the last atom of the debt that a burn removes.

* `cash_near`: the cash quoted for a burn is never less than the debt it removes, and at most one
  atom more, whatever other positions do in between.
* `Quote.settle_covered`: the quoted payment always covers the settlement, so a buyer who pays it
  can't be refused, and the owner gets the quoted surplus and at most two atoms more.
* `partialOffer_spec`: a partial fill burns at most half the debt, leaves collateral behind and lowers
  the debt per collateral.
* `always_liquidatable`: every eligible position has a partial fill that helps it or an open full close.
* `partial_helps_iff`: the equity above which partial fills help, as documented.
* `full_gap_le`: a full close of a solvent position writes off at most the discount.
* `emergency_split`: an emergency sale always pays its caller, and every atom is accounted for.
-/

namespace Dusk

namespace Liquidation

/-! ## The quote -/

/-- `FlashLiquidationQuote`, the money part. -/
structure Quote where
  full : Bool
  repayment : ℕ
  fee : ℕ
  owner : ℕ
deriving DecidableEq, Repr

/-- `bounded_share_repayment`: the cash for a burn of `n` shares. -/
def cash (N index n : ℕ) : ℕ := cdiv (n * index) N

/-- What the quote compares with what the settlement finds. -/
theorem cash_near {N index n aggregate : ℕ} (hN : 0 < N) (h : n ≤ aggregate) :
    Debt.reduction N aggregate index n ≤ cash N index n ∧ cash N index n ≤ Debt.reduction N aggregate index n + 1 := by
  have h1 : n * index ≤ cash N index n * N := (cdiv_le_iff hN).1 le_rfl
  refine ⟨Debt.reduction_le_of_mul_le hN h h1, ?_⟩
  refine le_trans ?_ (Nat.add_le_add_right (Debt.le_reduction (i := index) hN h) 1)
  unfold cash Debt.ofShares cdiv
  split <;> omega

/-- A full close: the collateral at the discount pays the debt, then the fee, then the owner. -/
def fullQuote (value discount cash : ℕ) : Quote :=
  let purchase := cdiv (value * (10000 - discount)) 10000
  let repayment := min purchase cash
  let charge := fee repayment (purchase - repayment)
  ⟨true, repayment, charge, purchase - repayment - charge⟩

/-- A partial fill pays for its burn and the fee. -/
def partialQuote (cash : ℕ) : Quote := ⟨false, cash, cdiv (cash * 300) 10000, 0⟩

/-- What the buyer has to deliver: two atoms of the owner's are held in reserve. -/
def Quote.payment (f : Fee) (q : Quote) : ℕ := f.gross (q.repayment + q.fee) + f.gross (q.owner + 2)

/-! ## The settlement -/

/-- `FlashAmmSettlementTerms`. -/
structure Settled where
  repayment : ℕ
  fee : ℕ
  owner : ℕ
  obligation : ℕ
deriving DecidableEq, Repr

/-- `flash_amm_settlement_terms`: `debt` is what the burn removes at that moment. -/
def Quote.settle (f : Fee) (q : Quote) (debt : ℕ) : Option Settled :=
  let budget := q.repayment + q.fee + q.owner
  if q.full = false ∧ q.repayment < debt then none
  else
    let repayment := if q.full then min budget debt else debt
    let charge := Liquidation.fee repayment (min (budget - repayment) q.fee)
    let owner := budget - repayment - charge
    some ⟨repayment, charge, owner, repayment + charge + f.gross owner⟩

/-- One atom less repaid lowers the fee by at most one. -/
theorem fee_succ_le {a : ℕ} : cdiv ((a + 1) * 300) 10000 ≤ cdiv (a * 300) 10000 + 1 := by
  rw [cdiv_le_iff (by norm_num)]
  have h := (cdiv_le_iff (p := a * 300) (d := 10000) (q := cdiv (a * 300) 10000) (by norm_num)).1 le_rfl
  calc (a + 1) * 300 = a * 300 + 300 := by ring
    _ ≤ cdiv (a * 300) 10000 * 10000 + 10000 := Nat.add_le_add h (by norm_num)
    _ = _ := by ring

theorem fee_mono {a b : ℕ} (h : a ≤ b) : cdiv (a * 300) 10000 ≤ cdiv (b * 300) 10000 := by
  rw [cdiv_le_iff (by norm_num)]
  exact (Nat.mul_le_mul_right _ h).trans ((cdiv_le_iff (by norm_num)).1 le_rfl)

/-- What every quote satisfies: the fee fits what the repayment leaves, and it is the 3% unless the
surplus is smaller. -/
structure Quote.Valid (q : Quote) (cash : ℕ) : Prop where
  repaid : q.repayment ≤ cash
  part : q.full = false → q.repayment = cash
  whole : q.repayment < cash → q.fee = 0 ∧ q.owner = 0
  charge : q.fee ≤ cdiv (q.repayment * 300) 10000

theorem fullQuote_valid (value discount cash : ℕ) : (fullQuote value discount cash).Valid cash := by
  unfold fullQuote Liquidation.fee
  generalize cdiv (value * (10000 - discount)) 10000 = purchase
  refine ⟨min_le_right _ _, fun h => absurd h (by simp), fun h => ?_, min_le_left _ _⟩
  dsimp only at h ⊢
  have : min purchase cash = purchase := by omega
  rw [this]
  simp

theorem partialQuote_valid (cash : ℕ) : (partialQuote cash).Valid cash :=
  ⟨le_rfl, fun _ => rfl, fun h => absurd h (lt_irrefl _), le_rfl⟩

/-- **A buyer who delivers the quoted payment is never refused.** `debt` is what the burn removes
at settlement, within an atom of the cash that was quoted. Every atom goes somewhere, and the
owner gets the quoted surplus or up to two atoms more. -/
theorem Quote.settle_covered {f : Fee} {q : Quote} {cash debt : ℕ} (hr : f.rate ≤ 10000) (hq : q.Valid cash)
    (h1 : debt ≤ cash) (h2 : cash ≤ debt + 1) :
    ∃ s, q.settle f debt = some s ∧ s.obligation ≤ q.payment f ∧
      s.repayment + s.fee + s.owner = q.repayment + q.fee + q.owner ∧ q.owner ≤ s.owner ∧ s.owner ≤ q.owner + 2 ∧
        s.repayment ≤ debt := by
  obtain ⟨a1, a0, a2, a3⟩ := hq
  unfold Quote.settle Quote.payment
  dsimp only
  -- What the debt repayment becomes.
  have key : ∀ r, r ≤ debt → r ≤ q.repayment → q.repayment ≤ r + 1 →
      let charge := Liquidation.fee r (min (q.repayment + q.fee + q.owner - r) q.fee)
      let owner := q.repayment + q.fee + q.owner - r - charge
      r + charge + f.gross owner ≤ f.gross (q.repayment + q.fee) + f.gross (q.owner + 2) ∧
        r + charge + owner = q.repayment + q.fee + q.owner ∧ q.owner ≤ owner ∧ owner ≤ q.owner + 2 := by
    intro r _ hr1 hr2 charge owner
    have c1 : charge ≤ q.fee := (min_le_right _ _).trans (min_le_right _ _)
    have c2 : q.fee ≤ charge + 1 := by
      have : q.fee ≤ cdiv (r * 300) 10000 + 1 := by
        refine a3.trans (le_trans ?_ fee_succ_le)
        exact fee_mono hr2
      show q.fee ≤ min (cdiv (r * 300) 10000) (min (q.repayment + q.fee + q.owner - r) q.fee) + 1
      omega
    have o1 : r + charge + owner = q.repayment + q.fee + q.owner := by omega
    have o2 : owner ≤ q.owner + 2 := by omega
    refine ⟨?_, o1, by omega, o2⟩
    have g1 := Fee.gross_mono (f := f) hr o2
    have g2 := Fee.le_gross (f := f) (n := q.repayment + q.fee) hr
    omega
  cases hf : q.full with
  | false =>
    have h : debt ≤ q.repayment := h1.trans (a0 hf).ge
    rw [ite_eq_right (fun hc => absurd hc.2 (by omega))]
    simp only [Bool.false_eq_true, ite_false]
    obtain ⟨k1, k2, k3, k4⟩ := key debt le_rfl h (by omega)
    exact ⟨_, rfl, k1, k2, k3, k4, le_rfl⟩
  | true =>
    rw [ite_eq_right (by simp)]
    simp only [ite_true]
    rcases Nat.lt_or_ge q.repayment cash with h | h
    · obtain ⟨b1, b2⟩ := a2 h
      obtain ⟨k1, k2, k3, k4⟩ := key (min (q.repayment + q.fee + q.owner) debt) (min_le_right _ _)
        (by omega) (by omega)
      exact ⟨_, rfl, k1, k2, k3, k4, min_le_right _ _⟩
    · obtain ⟨k1, k2, k3, k4⟩ := key (min (q.repayment + q.fee + q.owner) debt) (min_le_right _ _)
        (by omega) (by omega)
      exact ⟨_, rfl, k1, k2, k3, k4, min_le_right _ _⟩

/-! ## The quote of a position -/

/-- `LiquidationHealth`. -/
structure Health where
  value : ℕ
  debt : ℕ
  margin : ℕ
deriving DecidableEq, Repr

/-- `rates`: the buyer's discount in basis points. -/
def Health.discount (h : Health) : ℕ := 50 + 450 * progress h.value h.debt h.margin / 10000

/-- What a flash quote reads from the market: the collateral's EMA price, the units in an atom of
the collateral and of the debt, the borrow index, and the transfer fees of the collateral when it is
delivered and when health is judged, and of the debt token. -/
structure Scene where
  price : ℕ
  unit : ℕ
  atom : ℕ
  index : ℕ
  delivery : Fees
  judged : Fees
  paid : Fee

/-- A borrow or leverage position; `margin` is its maintenance rate at an amount of collateral. -/
structure Target where
  shares : ℕ
  collateral : ℕ
  margin : ℕ → ℕ

/-- `FlashLiquidationQuote`: the money, the shares burned, the collateral released, and the health
that is left. -/
structure Offer where
  quote : Quote
  shares : ℕ
  collateral : ℕ
  after : Health
deriving DecidableEq, Repr

namespace Scene

variable (N S : ℕ) (s : Scene) (t : Target)

/-- `liquidation_value`, in atoms of the debt. -/
def worth (credit : ℕ) : ℕ := credit * s.unit * s.price / S / s.atom

/-- `flash_liquidation_health`, for what is left of the position. -/
def health (shares collateral : ℕ) : Health :=
  ⟨s.worth S (s.judged.credit collateral), Debt.ofShares N shares s.index, t.margin (max collateral 1)⟩

/-- `partial_flash_fill`: the collateral that a burn of `n` shares releases, and the health it
leaves. A partial never takes all the collateral. -/
def fill (discount n : ℕ) : Option (ℕ × Health) :=
  let paid := cash N s.index n
  let out := s.delivery.effective.gross
    (debit S ((paid + cdiv (paid * 300) 10000) * s.atom) discount s.price s.unit)
  if t.collateral ≤ out then none else some (out, s.health N S t (t.shares - n) (t.collateral - out))

/-- Whether a burn of `n` shares improves health. -/
def helps (n : ℕ) : Bool :=
  let before := s.health N S t t.shares t.collateral
  match s.fill N S t before.discount n with
  | some (_, after) => decide (improves before.value before.debt after.value after.debt)
  | none => false

/-- `quote_flash_liquidation` for a partial fill of at most `most` atoms. -/
def partialOffer (most : ℕ) : Option Offer :=
  let before := s.health N S t t.shares t.collateral
  let n := min (min (most * N / s.index) t.shares) (closeFactor t.shares 5000)
  if ¬ eligible before.value before.debt before.margin ∨ n = 0 ∨ s.helps N S t n = false then none
  else (s.fill N S t before.discount n).map fun r => ⟨partialQuote (cash N s.index n), n, r.1, r.2⟩

/-- `quote_flash_liquidation` for a full close: open to insolvent positions, and to those that the
largest partial fill doesn't help. -/
def fullOffer : Option Offer :=
  let before := s.health N S t t.shares t.collateral
  let half := closeFactor t.shares 5000
  if ¬ eligible before.value before.debt before.margin ∨
      (before.debt < before.value ∧ 0 < half ∧ s.helps N S t half = true) then none
  else some ⟨fullQuote (s.worth S (s.delivery.credit t.collateral)) before.discount (cash N s.index t.shares),
    t.shares, t.collateral, ⟨0, 0, t.margin 1⟩⟩

end Scene

variable {N S : ℕ} {s : Scene} {t : Target}

/-- A burn that helps releases less than all the collateral, and lowers the debt per unit of
collateral value. -/
theorem helps_spec {n : ℕ} (h : s.helps N S t n = true) :
    let before := s.health N S t t.shares t.collateral
    ∃ out after, s.fill N S t before.discount n = some (out, after) ∧ out < t.collateral ∧
      improves before.value before.debt after.value after.debt := by
  intro before
  unfold Scene.helps at h
  dsimp only at h
  generalize hr : s.fill N S t before.discount n = r at h
  cases r with
  | none => cases h
  | some r =>
    refine ⟨r.1, r.2, rfl, ?_, of_decide_eq_true h⟩
    unfold Scene.fill at hr
    dsimp only at hr
    split at hr
    · cases hr
    · rename_i h1
      have := Option.some.inj hr
      subst this
      exact Nat.lt_of_not_le h1

/-- What a partial fill satisfies: it burns some shares but at most half and never all, releases
less than all the collateral, and lowers the debt per unit of collateral value. -/
theorem partialOffer_spec {most : ℕ} {o : Offer} (h : s.partialOffer N S t most = some o) :
    let before := s.health N S t t.shares t.collateral
    0 < o.shares ∧ o.shares * 2 ≤ t.shares ∧ o.shares < t.shares ∧ o.collateral < t.collateral ∧
      improves before.value before.debt o.after.value o.after.debt ∧
        o.quote = partialQuote (cash N s.index o.shares) := by
  intro before
  unfold Scene.partialOffer at h
  dsimp only at h
  have hc := closeFactor_eq (amount := t.shares) (factor := 5000)
  have hn : min (min (most * N / s.index) t.shares) (closeFactor t.shares 5000) ≤ closeFactor t.shares 5000 :=
    min_le_right _ _
  generalize min (min (most * N / s.index) t.shares) (closeFactor t.shares 5000) = n at h hn
  split at h
  · cases h
  rename_i h1
  push Not at h1
  obtain ⟨-, h2, h3⟩ := h1
  obtain ⟨out, after, h4, h5, h6⟩ := helps_spec (Bool.eq_true_of_not_eq_false h3)
  rw [h4] at h
  have := Option.some.inj h
  subst this
  dsimp only
  obtain ⟨h7, h8⟩ := hc
  have h9 : closeFactor t.shares 5000 ≤ t.shares * 5000 / 10000 := by rw [h7]; exact min_le_left _ _
  exact ⟨by omega, by omega, by omega, h5, h6, rfl⟩

/-- **Every eligible position can be liquidated**: the largest partial fill improves its health, or
the full close is open. `most` stands for a buyer with enough cash. -/
theorem always_liquidatable {most : ℕ} (hi : 0 < s.index) (hmost : t.shares * s.index ≤ most * N)
    (h : let before := s.health N S t t.shares t.collateral
      eligible before.value before.debt before.margin) :
    (s.partialOffer N S t most).isSome ∨ (s.fullOffer N S t).isSome := by
  dsimp only at h
  have h1 : t.shares ≤ most * N / s.index := (Nat.le_div_iff_mul_le hi).2 hmost
  have h2 : closeFactor t.shares 5000 ≤ t.shares := by
    rw [closeFactor_eq.1]; exact (min_le_right _ _).trans (Nat.sub_le _ _)
  have h3 : min (min (most * N / s.index) t.shares) (closeFactor t.shares 5000) = closeFactor t.shares 5000 := by
    omega
  by_cases hh : 0 < closeFactor t.shares 5000 ∧ s.helps N S t (closeFactor t.shares 5000) = true
  · left
    obtain ⟨h4, h5⟩ := hh
    obtain ⟨out, after, h6, -, -⟩ := helps_spec h5
    unfold Scene.partialOffer
    dsimp only
    rw [h3, ite_eq_right (by rw [h5]; push Not; exact ⟨h, h4.ne', by simp⟩), h6]
    rfl
  · right
    unfold Scene.fullOffer
    dsimp only
    rw [ite_eq_right (by push Not; exact ⟨h, fun _ h4 h5 => hh ⟨h4, h5⟩⟩)]
    rfl

/-! ## Which fills are allowed -/

/-- **The line where partial fills start to help**, before rounding. `e` is the equity over the
collateral value and `m` the maintenance margin; the discount is the ramp's `0.5% + 4.5% (1 − e/m)`
and the fee 3%. A partial helps when the collateral covers the debt more than
`1.03 / (1 − discount)` times. -/
theorem partial_helps_iff {e m : ℚ} (hm : 0 < m) (he : 0 ≤ e) (hem : e ≤ m) (h1 : e < 1) :
    1.03 / (1 - (0.005 + 0.045 * (1 - e / m))) < 1 / (1 - e) ↔ 0.08 / (1.03 + 0.045 / m) < e := by
  have hq : e / m ≤ 1 := (div_le_one hm).2 hem
  have hq0 : 0 ≤ e / m := div_nonneg he hm.le
  rw [div_lt_div_iff₀ (by linarith) (by linarith), div_lt_iff₀ (by positivity)]
  have : e * (1.03 + 0.045 / m) = 1.03 * e + 0.045 * (e / m) := by ring
  rw [this]
  constructor <;> intro h <;> linarith

/-- **A full close of a solvent position leaves unpaid at most the discount**: less than 5% of the
collateral's value. -/
theorem full_gap_le {value discount owed : ℕ} (hd : discount ≤ 500) (h : owed ≤ value) :
    let q := fullQuote value discount owed
    (owed - q.repayment) * 10000 ≤ value * discount ∧ (owed - q.repayment) * 20 ≤ value := by
  intro q
  have h1 : value * (10000 - discount) ≤ cdiv (value * (10000 - discount)) 10000 * 10000 :=
    (cdiv_le_iff (by norm_num)).1 le_rfl
  have h2 : value * (10000 - discount) + value * discount = value * 10000 := by
    rw [← Nat.mul_add]; congr 1; omega
  have h3 : value * discount ≤ value * 500 := Nat.mul_le_mul_left _ hd
  have h4 : q.repayment = min (cdiv (value * (10000 - discount)) 10000) owed := rfl
  rw [h4]
  generalize cdiv (value * (10000 - discount)) 10000 = purchase at *
  generalize value * (10000 - discount) = a at *
  generalize value * discount = b at *
  constructor <;> omega

/-! ## The emergency sale -/

/-- What `prepare_emergency_candidate` does with the sale's output. -/
structure Emergency where
  reward : ℕ
  rewardDebit : ℕ
  repayment : ℕ
  fee : ℕ
  owner : ℕ
deriving DecidableEq, Repr

/-- The caller is paid first, then the debt, the fee and the owner. -/
def emergency (f : Fees) (output rewardBps debt : ℕ) : Option Emergency :=
  let reward := f.credit output * rewardBps / 10000
  let rewardDebit := f.effective.gross reward
  if output < rewardDebit then none
  else
    let budget := output - rewardDebit
    let repayment := min debt budget
    let charge := fee repayment (budget - repayment)
    some ⟨reward, rewardDebit, repayment, charge, budget - repayment - charge⟩

/-- **An emergency sale can always pay its caller**, transfer fee included, and every atom of the
output is accounted for. The owner is paid only once the debt is repaid in full. -/
theorem emergency_split {f : Fees} {output rewardBps debt : ℕ} (hr : f.effective.rate ≤ 10000)
    (hb : rewardBps ≤ 10000) :
    ∃ s, emergency f output rewardBps debt = some s ∧
      s.rewardDebit + s.repayment + s.fee + s.owner = output ∧ s.repayment ≤ debt ∧
        (0 < s.fee + s.owner → s.repayment = debt) := by
  have h1 : f.credit output * rewardBps / 10000 ≤ f.effective.net output := by
    refine le_trans ?_ (min_le_left _ (f.pending.net output))
    apply Nat.div_le_of_le_mul
    rw [Nat.mul_comm]
    exact Nat.mul_le_mul_right _ hb
  have h2 := (Fee.le_net_iff hr).1 h1
  unfold emergency
  dsimp only
  rw [ite_eq_right (by omega)]
  have h3 : ∀ budget, fee (min debt budget) (budget - min debt budget) ≤ budget - min debt budget :=
    fun _ => min_le_right _ _
  have h4 := h3 (output - f.effective.gross (f.credit output * rewardBps / 10000))
  refine ⟨_, rfl, ?_, min_le_left _ _, fun h => ?_⟩
  · dsimp only; omega
  · dsimp only at h ⊢; omega

end Liquidation

end Dusk
