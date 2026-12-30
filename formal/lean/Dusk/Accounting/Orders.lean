import Dusk.Accounting.Lending
import Dusk.Accounting.Leverage

/-!
# Delegated closes and the order program

`quote_delegated_close_payout` in `instructions/leverage/close_leverage.rs`, the protection
health functions, and the arithmetic of the `leverage_delegate` program: its fee, the escrow of an
entry order, the split of a vault exit and the settlement of a protection order.

* `payout_conserved`, `payout_paid`: a delegated close hands out the whole residual, pays as much of
  it as the breaker's room allows, and parks the rest for the owner.
* `payout_fees`: nobody but the owner gets more than the published fees.
* `part_add`: splitting an order never lowers its fee.
* `Entry.funded`: an entry order funded at creation can pay its bounty and fee at execution, as long
  as the mint's transfer fee stays the same.
* `exit_spec`, `exit_isSome`: a vault exit pays the owner the signed minimum, and the protocol fee
  can't stop it.
* `spend_keeper`: a keeper gets back exactly what a protection cost, plus the reward.
* `slack_covers`: a repayment of the whole allowance counts as one.
* `trigger_first`, `leverage_trigger_first`: a protection order can run before a liquidation can.
-/

namespace Dusk.Orders

variable {f : Fee} {x y n b : ℕ}

/-! ## Fees -/

/-- A share of an amount in basis points, rounded up: `order_protocol_fee` at 10, the executor's
incentive at 500. -/
def part (x bps : ℕ) : ℕ := cdiv (x * bps) 10000

theorem part_bounds : x * b ≤ part x b * 10000 ∧ part x b * 10000 < x * b + 10000 := by
  unfold part cdiv
  generalize x * b = p
  split <;> omega

theorem part_le (hb : b ≤ 10000) : part x b ≤ x :=
  (cdiv_le_iff (by norm_num)).2 (Nat.mul_le_mul_left _ hb)

theorem part_mono (h : x ≤ y) : part x b ≤ part y b := by
  refine (cdiv_le_iff (by norm_num)).2 ((Nat.mul_le_mul_right _ h).trans part_bounds.1)

/-- "Rounded up in raw token units so splitting orders cannot avoid the fee." -/
theorem part_add : part (x + y) b ≤ part x b + part y b := by
  refine (cdiv_le_iff (by norm_num)).2 ?_
  rw [Nat.add_mul, Nat.add_mul]
  exact Nat.add_le_add part_bounds.1 part_bounds.1

theorem part_eq_zero (hb : 0 < b) : part x b = 0 ↔ x = 0 := by
  have h := part_bounds (x := x) (b := b)
  constructor
  · intro h0
    rw [h0, Nat.zero_mul] at h
    rcases Nat.mul_eq_zero.1 (Nat.le_zero.1 h.1) with h1 | h1 <;> omega
  · rintro rfl
    simp [part, cdiv]

/-- `gross_debit_for_net`: what has to be sent so that `n` arrive. -/
def debit (f : Fee) (n : ℕ) : ℕ := if n = 0 then 0 else n + f.inverse n

theorem debit_eq (hr : f.rate ≤ 10000) : debit f n = f.gross n := by
  unfold debit
  split
  · rename_i h
    subst h
    unfold Fee.gross
    split <;> simp
  · exact Fee.gross_for_credit hr (by omega)

theorem net_debit (hr : f.rate ≤ 10000) : f.net (debit f n) = n := by rw [debit_eq hr, Fee.net_gross hr]

theorem net_le_of_le_debit (hr : f.rate ≤ 10000) (h : x ≤ debit f n) : f.net x ≤ n :=
  (Fee.net_mono hr h).trans (net_debit hr).le

/-- Paying in two transfers instead of one costs at most an atom or the mint's maximum fee. -/
theorem net_two (hr : f.rate ≤ 10000) :
    f.net x + f.net y ≤ f.net (x + y) ∧ f.net (x + y) ≤ f.net x + f.net y + max 1 f.most := by
  refine ⟨Fee.net_add hr, ?_⟩
  rw [Fee.net_eq hr, Fee.net_eq hr, Fee.net_eq hr, Nat.add_mul]
  generalize x * (10000 - f.rate) = p
  generalize y * (10000 - f.rate) = q
  omega

/-! ## A delegated close -/

/-- `DelegatedClosePayoutQuote`, as amounts sent. -/
structure Payout where
  protocol : ℕ
  executor : ℕ
  owner : ℕ
  parked : ℕ
deriving DecidableEq, Repr

/-- `quote_delegated_close_payout`: the protocol first, then the executor, then the owner, all within
the outflow breaker's `room`. -/
def payout (f : Fee) (residual value basis room : ℕ) : Payout :=
  let protocol := min (min (debit f (part value 10)) residual) room
  let executor := min (min (debit f (part basis 500)) (residual - protocol)) (room - protocol)
  let share := residual - protocol - executor
  let owner := min share (room - protocol - executor)
  ⟨protocol, executor, owner, share - owner⟩

variable {residual value basis room : ℕ}

/-- Net immediate credit plus one withdrawal at the quoted transfer fee. -/
def Payout.ownerCredit (p : Payout) (fee : Fee) : ℕ := fee.net p.owner + fee.net p.parked

/-- The single-transfer quote is an upper bound on what the two legs pay. -/
theorem payout_split_credit (hr : f.rate ≤ 10000) (p : Payout) :
    p.ownerCredit f ≤ f.net (p.owner + p.parked) ∧
    f.net (p.owner + p.parked) ≤ p.ownerCredit f + max 1 f.most :=
  net_two hr

/-- **The whole residual is handed out.** -/
theorem payout_conserved :
    let p := payout f residual value basis room
    p.protocol + p.executor + p.owner + p.parked = residual := by
  dsimp only [payout]
  generalize debit f (part value 10) = a
  generalize debit f (part basis 500) = c
  omega

/-- **What is paid now is all the room allows**, so nothing is parked when it all fits. -/
theorem payout_paid :
    let p := payout f residual value basis room
    p.protocol + p.executor + p.owner = min residual room := by
  dsimp only [payout]
  generalize debit f (part value 10) = a
  generalize debit f (part basis 500) = c
  omega

/-- **Nobody but the owner gets more than the published fees**, and both get them in full when the
proceeds and the room can pay them. -/
theorem payout_fees (hr : f.rate ≤ 10000) :
    let p := payout f residual value basis room
    f.net p.protocol ≤ part value 10 ∧ f.net p.executor ≤ part basis 500 ∧
      (debit f (part value 10) + debit f (part basis 500) ≤ min residual room →
        f.net p.protocol = part value 10 ∧ f.net p.executor = part basis 500) := by
  dsimp only [payout]
  refine ⟨net_le_of_le_debit hr ((min_le_left _ _).trans (min_le_left _ _)),
    net_le_of_le_debit hr ((min_le_left _ _).trans (min_le_left _ _)), fun h => ?_⟩
  have h1 : min (min (debit f (part value 10)) residual) room = debit f (part value 10) := by omega
  rw [h1]
  have h2 : min (min (debit f (part basis 500)) (residual - debit f (part value 10)))
      (room - debit f (part value 10)) = debit f (part basis 500) := by omega
  rw [h2]
  exact ⟨net_debit hr, net_debit hr⟩

/-- The owner's share, paid or parked, is short of the residual by no more than those fees. -/
theorem payout_owner :
    let p := payout f residual value basis room
    residual ≤ p.owner + p.parked + debit f (part value 10) + debit f (part basis 500) := by
  dsimp only [payout]
  generalize debit f (part value 10) = a
  generalize debit f (part basis 500) = c
  omega

/-! ## The protocol fee of an order -/

/-- `collect_with_budget`: what is sent to the treasury for an order worth `value`. -/
def collect (f : Fee) (value most : ℕ) : ℕ :=
  if f.net (min (debit f (part value 10)) most) = 0 then 0 else min (debit f (part value 10)) most

theorem collect_le {most : ℕ} : collect f value most ≤ most := by
  unfold collect
  split
  · exact Nat.zero_le _
  · exact min_le_right _ _

/-- The treasury never gets more than the fee, gets all of it when the budget allows, and nothing is
sent that would arrive as nothing. -/
theorem collect_spec (hr : f.rate ≤ 10000) {most : ℕ} :
    f.net (collect f value most) ≤ part value 10 ∧
      (debit f (part value 10) ≤ most → f.net (collect f value most) = part value 10) ∧
      (0 < collect f value most → 0 < f.net (collect f value most)) := by
  have h0 : f.net 0 = 0 := Nat.le_zero.1 Fee.net_le
  unfold collect
  split
  · rename_i h
    refine ⟨by rw [h0]; exact Nat.zero_le _, fun h1 => ?_, fun h1 => absurd h1 (lt_irrefl _)⟩
    rw [min_eq_left h1, net_debit hr] at h
    rw [h0, h]
  · rename_i h
    refine ⟨net_le_of_le_debit hr (min_le_left _ _), fun h1 => ?_, fun _ => Nat.pos_of_ne_zero h⟩
    rw [min_eq_left h1, net_debit hr]

/-- With no budget the amount sent is the whole gross fee, the one a protection order reserves. -/
theorem collect_all (hr : f.rate ≤ 10000) {most : ℕ} (h : debit f (part value 10) ≤ most) :
    collect f value most = debit f (part value 10) := by
  unfold collect
  rw [min_eq_left h, net_debit hr]
  split
  · rename_i h0
    rw [h0]
    rfl
  · rfl

/-! ## Vault exits -/

/-- What an executed hLP order sends to the executor, the treasury and the owner. -/
structure Exit where
  incentive : ℕ
  protocol : ℕ
  owner : ℕ
deriving DecidableEq, Repr

/-- `ExecuteHlpOrder`: 5% to the executor and the signed minimum to the owner come first, the
protocol fee takes only what they leave. -/
def exit (f : Fee) (output least : ℕ) : Option Exit :=
  let incentive := debit f (min output (part output 500))
  let guarded := incentive + debit f least
  if output < guarded then none
  else
    let protocol := collect f output (output - guarded)
    some ⟨incentive, protocol, output - incentive - protocol⟩

variable {output least : ℕ} {e : Exit}

/-- **The owner gets the signed minimum after transfer fees**, the executor the advertised share,
and nothing is left over. -/
theorem exit_spec (hr : f.rate ≤ 10000) (h : exit f output least = some e) :
    e.incentive + e.protocol + e.owner = output ∧ least ≤ f.net e.owner ∧ least ≤ e.owner ∧
      f.net e.incentive = part output 500 ∧ f.net e.protocol ≤ part output 10 := by
  unfold exit at h
  dsimp only at h
  rw [min_eq_right (part_le (by norm_num))] at h
  split at h
  · exact absurd h (by simp)
  · rename_i h1
    have h2 := Option.some.inj h
    subst h2
    dsimp only
    have h3 := collect_le (f := f) (value := output)
      (most := output - (debit f (part output 500) + debit f least))
    have h4 : debit f least ≤ output - debit f (part output 500) - collect f output
        (output - (debit f (part output 500) + debit f least)) := by omega
    have h5 : least ≤ f.net (output - debit f (part output 500) - collect f output
        (output - (debit f (part output 500) + debit f least))) := by
      rw [Fee.le_net_iff hr, ← debit_eq hr]
      exact h4
    exact ⟨by omega, h5, h5.trans Fee.net_le, net_debit hr, (collect_spec hr).1⟩

/-- **The protocol fee can't strand an exit**: it runs whenever the executor and the owner can be
paid. -/
theorem exit_isSome (hr : f.rate ≤ 10000) :
    (exit f output least).isSome = true ↔ f.gross (part output 500) + f.gross least ≤ output := by
  unfold exit
  dsimp only
  rw [min_eq_right (part_le (by norm_num)), debit_eq hr, debit_eq hr]
  split
  · rename_i h
    simp only [Option.isSome_none, Bool.false_eq_true, false_iff]
    omega
  · rename_i h
    simp only [Option.isSome_some, true_iff]
    omega

/-! ## Entry orders -/

/-- `LeverageEntryOrder`, and the separate deposit for the protocol fee. -/
structure Entry where
  deposit : ℕ
  margin : ℕ
  least : ℕ
  bounty : ℕ
  multiplier : ℕ
  escrow : ℕ
deriving DecidableEq, Repr

/-- `CreateLeverageEntryOrder`, given what the vault was credited with. -/
def Entry.create (f : Fee) (deposit least bounty multiplier escrow : ℕ) : Option Entry :=
  let margin := deposit - debit f bounty
  if deposit < debit f bounty ∨ margin < least ∨ margin = 0 ∨
      escrow < debit f (part (margin * multiplier / 10000) 10) then none
  else some ⟨deposit, margin, least, bounty, multiplier, escrow⟩

/-- `execution_margin`: the bounty comes out of the deposit first. -/
def Entry.forward (o : Entry) (bounty : ℕ) : Option ℕ :=
  if o.deposit < bounty then none
  else if min (o.deposit - bounty) o.margin < o.least then none
  else some (min (o.deposit - bounty) o.margin)

/-- Whatever the mint's fee has become, the margin sent is one the owner signed and leaves the
executor's bounty in the vault. -/
theorem Entry.forward_spec {o : Entry} {bounty m : ℕ} (h : o.forward bounty = some m) :
    o.least ≤ m ∧ m ≤ o.margin ∧ m + bounty ≤ o.deposit := by
  unfold Entry.forward at h
  split at h
  · exact absurd h (by simp)
  · split at h
    · exact absurd h (by simp)
    · have h1 := Option.some.inj h
      omega

/-- What the vault pays at execution: the margin, the bounty, the protocol fee on the opened
position, and the rest back to the owner. -/
structure Entry.Filled where
  margin : ℕ
  bounty : ℕ
  fee : ℕ
  refund : ℕ
deriving DecidableEq, Repr

def Entry.fill (o : Entry) (f : Fee) (credited debt : ℕ) : Option Entry.Filled :=
  match o.forward (debit f o.bounty) with
  | none => none
  | some m =>
    let fee := debit f (part (credited + debt) 10)
    if o.deposit + o.escrow < m + debit f o.bounty + fee then none
    else some ⟨m, debit f o.bounty, fee, o.deposit + o.escrow - (m + debit f o.bounty + fee)⟩

/-- The position never exceeds the notional its fee was escrowed for. -/
theorem notional_le {m margin multiplier credited debt : ℕ} (hm : 10000 ≤ multiplier) (h : m ≤ margin)
    (hc : credited ≤ m) (hd : debt ≤ Leverage.debtFromMargin m multiplier) :
    credited + debt ≤ margin * multiplier / 10000 := by
  have h1 := (Leverage.debtFromMargin_bounds (margin := m) hm).1
  have h2 : (credited + debt) * 10000 ≤ margin * multiplier :=
    (Nat.mul_le_mul_right _ (Nat.add_le_add hc hd)).trans (h1.trans (Nat.mul_le_mul_right _ h))
  exact (Nat.le_div_iff_mul_le (by norm_num)).2 h2

/-- **An order funded at creation can be executed** while the mint's transfer fee is unchanged: the
recorded margin goes in, the executor gets exactly the promised bounty, the treasury exactly the fee
on the opened position, and everything else returns to the owner. -/
theorem Entry.funded (hr : f.rate ≤ 10000) {deposit least bounty multiplier escrow credited debt : ℕ}
    {o : Entry} (h : Entry.create f deposit least bounty multiplier escrow = some o)
    (hm : 10000 ≤ multiplier) (hc : credited ≤ o.margin)
    (hd : debt ≤ Leverage.debtFromMargin o.margin multiplier) :
    ∃ r, o.fill f credited debt = some r ∧ r.margin = o.margin ∧ f.net r.bounty = bounty ∧
      f.net r.fee = part (credited + debt) 10 ∧
      r.margin + r.bounty + r.fee + r.refund = deposit + escrow := by
  unfold Entry.create at h
  dsimp only at h
  split at h
  · exact absurd h (by simp)
  · rename_i h1
    have h2 := Option.some.inj h
    subst h2
    dsimp only at hc hd ⊢
    push Not at h1
    obtain ⟨h3, h4, -, h6⟩ := h1
    have h7 : debit f (part (credited + debt) 10) ≤ escrow := by
      refine le_trans ?_ h6
      rw [debit_eq hr, debit_eq hr]
      exact Fee.gross_mono hr (part_mono (notional_le hm le_rfl hc hd))
    have h8 : Entry.forward ⟨deposit, deposit - debit f bounty, least, bounty, multiplier, escrow⟩
        (debit f bounty) = some (deposit - debit f bounty) := by
      unfold Entry.forward
      dsimp only
      rw [min_self, ite_eq_right (Nat.not_lt.2 h3), ite_eq_right (Nat.not_lt.2 h4)]
    refine ⟨⟨deposit - debit f bounty, debit f bounty, debit f (part (credited + debt) 10),
      deposit + escrow - (deposit - debit f bounty + debit f bounty + debit f (part (credited + debt) 10))⟩,
      ?_, rfl, net_debit hr, net_debit hr, ?_⟩
    · unfold Entry.fill
      dsimp only
      rw [h8]
      dsimp only
      rw [ite_eq_right (by omega)]
    · dsimp only
      omega

/-! ## Protection orders -/

/-- `ExecuteProtectionOrder` after a keeper paid `paid` out of pocket: the reward, what is sent to
the keeper, and what is sent to the treasury. Their sum is `required_output`, the least the redeemed
LP must yield. -/
structure Spend where
  reward : ℕ
  keeper : ℕ
  protocol : ℕ
deriving DecidableEq, Repr

def spend (f : Fee) (paid rate : ℕ) : Spend :=
  ⟨paid * rate / 10000, debit f (paid + paid * rate / 10000), debit f (part (f.net paid) 10)⟩

def Spend.required (s : Spend) : ℕ := s.keeper + s.protocol

/-- **The keeper gets back exactly the payment and the reward**, and the treasury the fee on what
reached the position. -/
theorem spend_keeper (hr : f.rate ≤ 10000) {paid rate : ℕ} :
    f.net (spend f paid rate).keeper = paid + (spend f paid rate).reward ∧
      f.net (spend f paid rate).protocol = part (f.net paid) 10 := ⟨net_debit hr, net_debit hr⟩

/-- On a mint without a transfer fee a protection costs the sponsor at most the payment, the keeper's
rate and 10 basis points, plus an atom. -/
theorem spend_required {paid rate most : ℕ} :
    (spend ⟨0, most⟩ paid rate).required * 10000 < paid * (10000 + rate + 10) + 10000 := by
  have h0 : ∀ n, debit ⟨0, most⟩ n = n := fun n => by
    rw [debit_eq (Nat.zero_le _)]
    simp [Fee.gross]
  have h1 : Fee.net ⟨0, most⟩ paid = paid := by simp [Fee.net, Fee.take]
  unfold Spend.required spend
  dsimp only
  rw [h0, h0, h1]
  have h2 := (part_bounds (x := paid) (b := 10)).2
  have h3 := Nat.div_mul_le_self (paid * rate) 10000
  generalize part paid 10 = q at *
  generalize paid * rate / 10000 = z at *
  linarith

/-- `ProtectionOrder::accepts_health`. `cap` is the payment allowance, `burnable` the most LP the
order may burn now. -/
def accepts (before after lp paid slack target cap burnable : ℕ) : Bool :=
  decide (before < after) && (decide (target ≤ after) || (decide (cap ≤ paid + slack) || decide (lp = burnable)))

/-- An execution never settles without improving health. -/
theorem accepts_spec {before after lp paid slack target cap burnable : ℕ} :
    accepts before after lp paid slack target cap burnable = true ↔
      before < after ∧ (target ≤ after ∨ cap ≤ paid + slack ∨ lp = burnable) := by
  simp [accepts]

theorem gross_add_le (hr : f.rate < 10000) {k : ℕ} :
    f.gross (n + k) ≤ f.gross n + cdiv (k * 10000) (10000 - f.rate) := by
  have hw : 0 < 10000 - f.rate := by omega
  refine (Fee.le_net_iff hr.le).1 (le_trans ?_ (Fee.net_add hr.le))
  rw [Fee.net_gross hr.le]
  refine Nat.add_le_add_left ?_ _
  rw [Fee.net_eq hr.le]
  refine le_trans ?_ (le_max_left _ _)
  rw [Nat.le_div_iff_mul_le (by norm_num)]
  exact (cdiv_le_iff hw).1 le_rfl

/-- **A repayment of the whole allowance counts as one**, although Dusk burns whole debt shares and
takes only their price: unless it clears the debt, the debit is within `ceil(index) + 1` of the
allowance. The condition on the transfer fee holds up to 66% at index 1 and up to 50% below an index
of 2. -/
theorem slack_covers {N i position aggregate most : ℕ} (hN : 0 < N) (hi : N ≤ i) (hp : position ≤ aggregate)
    (hr : f.rate < 10000) (hk : cdiv i N * 10000 ≤ (cdiv i N + 2) * (10000 - f.rate)) :
    Debt.burnFor N position aggregate i (f.net most) = position ∨
      most ≤ f.gross (Debt.reduction N aggregate i (Debt.burnFor N position aggregate i (f.net most))) +
        (cdiv i N + 1) := by
  have h1 := (Debt.burnFor_cash_le (N := N) (i := i) (m := f.net most) hN hp).1
  rcases Nat.eq_or_lt_of_le h1 with h2 | h2
  · exact Or.inl h2
  · right
    generalize hB : Debt.burnFor N position aggregate i (f.net most) = B at *
    have h3 : f.net most < Debt.reduction N aggregate i (B + 1) := by
      by_contra hc
      have := Debt.burnFor_max (N := N) (i := i) (m := f.net most) hN hi hp h2 (Nat.not_lt.1 hc)
      omega
    have h4 : Debt.reduction N aggregate i (B + 1) ≤ Debt.reduction N aggregate i B + cdiv i N := by
      have h5 : Debt.ofShares N (aggregate - (B + 1) + 1) i ≤
          Debt.ofShares N (aggregate - (B + 1)) i + cdiv i N := by
        unfold Debt.ofShares
        rw [Nat.add_mul, Nat.one_mul]
        have h6 : i ≤ cdiv i N * N := (cdiv_le_iff hN).1 le_rfl
        calc ((aggregate - (B + 1)) * i + i) / N ≤ ((aggregate - (B + 1)) * i + cdiv i N * N) / N :=
              Nat.div_le_div_right (Nat.add_le_add_left h6 _)
          _ = (aggregate - (B + 1)) * i / N + cdiv i N := Nat.add_mul_div_right _ _ hN
      rw [show aggregate - (B + 1) + 1 = aggregate - B by omega] at h5
      unfold Debt.reduction
      omega
    have h7 : f.gross (f.net most + 1) ≤ f.gross (Debt.reduction N aggregate i B + cdiv i N) :=
      Fee.gross_mono hr.le (by omega)
    have h8 : ¬ f.gross (f.net most + 1) ≤ most := fun hc => by
      have := (Fee.le_net_iff hr.le).2 hc
      omega
    have h9 := gross_add_le (n := Debt.reduction N aggregate i B) (k := cdiv i N) hr
    have h10 : cdiv (cdiv i N * 10000) (10000 - f.rate) ≤ cdiv i N + 2 := (cdiv_le_iff (by omega)).2 hk
    omega

/-! ## Protection health -/

/-- `borrow_protection_health_bps_with_credit` with the position's collateral factor as weight, and
`leverage_reference_protection_health` with `10,000 - maintenance - 1`. `M` is the largest `u64`. -/
def health (M value weight debt : ℕ) : ℕ := if debt = 0 then M else min (value * weight / debt) M

/-- Values are compared in units, the liquidation test in whole atoms of the debt token. -/
theorem health_le {M value weight atom debt : ℕ} (ha : 0 < atom) (hw : weight ≤ debt) (h0 : 0 < debt)
    (h : value / atom * weight ≤ debt * 10000) : health M value weight (debt * atom) ≤ 10000 := by
  unfold health
  rw [ite_eq_right (Nat.mul_pos h0 ha).ne']
  refine (min_le_left _ _).trans (Nat.lt_succ_iff.1 ((Nat.div_lt_iff_lt_mul (Nat.mul_pos h0 ha)).2 ?_))
  have h1 : value < (value / atom + 1) * atom := by
    rw [Nat.mul_comm]
    exact Nat.lt_mul_div_succ value ha
  rcases Nat.eq_zero_or_pos weight with h2 | h2
  · subst h2
    rw [Nat.mul_zero]
    positivity
  · calc value * weight < (value / atom + 1) * atom * weight := Nat.mul_lt_mul_of_pos_right h1 h2
      _ = (value / atom * weight + weight) * atom := by ring
      _ ≤ (debt * 10000 + debt) * atom := Nat.mul_le_mul_right _ (Nat.add_le_add h hw)
      _ = Nat.succ 10000 * (debt * atom) := by rw [Nat.succ_eq_add_one]; ring

/-- **A protection order can run before the position can be liquidated**: an eligible borrow position
has a protection health of at most 10,000, and every order triggers above that. For debts of at least
as many atoms as the collateral factor has basis points. -/
theorem trigger_first {M value cf atom debt : ℕ} (ha : 0 < atom) (h1 : 0 < cf) (h2 : cf < 10000) (hd : cf ≤ debt)
    (h : Liquidation.eligible (value / atom) debt (Lending.maintenance cf)) :
    health M value cf (debt * atom) ≤ 10000 := by
  have e : Lending.maintenance cf = 10000 - cf := by unfold Lending.maintenance; omega
  rw [e] at h
  refine health_le ha hd h.1 ?_
  have h3 : value / atom ≤ debt ∨ (value / atom - debt) * 10000 ≤ value / atom * (10000 - cf) := h.2
  generalize value / atom = v at *
  obtain ⟨w, hw⟩ := Nat.exists_eq_add_of_le h2.le
  have e1 : v * 10000 = v * cf + v * w := by rw [hw, Nat.mul_add]
  rw [show 10000 - cf = w by omega] at h3
  generalize v * cf = p at *
  generalize v * w = q at *
  rcases h3 with h4 | h4 <;> omega

/-- The same for a leverage position with a maintenance rate `m`. -/
theorem leverage_trigger_first {M value m atom debt : ℕ} (ha : 0 < atom) (hm : m < 10000)
    (hd : 10000 - m - 1 ≤ debt) (h : Liquidation.eligible (value / atom) debt m) :
    health M value (10000 - m - 1) (debt * atom) ≤ 10000 := by
  refine health_le ha hd h.1 ?_
  have h3 : value / atom ≤ debt ∨ (value / atom - debt) * 10000 ≤ value / atom * m := h.2
  generalize value / atom = v at *
  obtain ⟨w, hw⟩ := Nat.exists_eq_add_of_lt hm
  have e1 : v * 10000 = v * m + v * w + v := by rw [hw]; ring
  rw [show 10000 - m - 1 = w by omega]
  generalize v * m = p at *
  generalize v * w = q at *
  rcases h3 with h4 | h4 <;> omega

end Dusk.Orders
