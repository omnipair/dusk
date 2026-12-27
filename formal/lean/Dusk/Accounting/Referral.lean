import Mathlib.Algebra.BigOperators.Group.List.Basic
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Positivity
import Mathlib.Tactic.Ring

/-!
# A referral partner's share

A partner earns a share of the protocol's interest on the debt shares they referred.
`ReferralDebtBasis` keeps what those shares have earned since they were issued, in units of `2^-64`
of an atom. `with_protocol_revenue_and_carry` pays the partner when shares are repaid, out of
what the protocol receives in the same payment. What that can't cover is carried in whole atoms, and
the rest of the division in units of `1 / (2^64 · 10^4)` of an atom.

* `pay_le`: a payment never takes more than the protocol's part of it.
* `afterLoss_le`: nothing is earned on interest that a liquidation canceled.
* `life_exact`: over the life of a position, however it is borrowed and repaid, the partner is paid the
  share of the protocol interest its shares earned, less what is still owed or carried. Nothing is
  rounded away.
-/

namespace Dusk

namespace Referral

/-- What a partner is still owed: whole atoms and a fraction. -/
structure Carry where
  atoms : ℕ
  fraction : ℕ

/-- `with_protocol_revenue_and_carry` with `Q = 2 ^ 64` and `B = 10 ^ 4`: the payment and the new
carry. `earned` is the protocol's interest on the retired shares, in units of `1 / Q`. -/
def pay (Q B revenue share earned : ℕ) (c : Carry) : ℕ × Carry :=
  let whole := earned / Q * share
  let fraction := whole % B * Q + earned % Q * share + c.fraction
  let available := c.atoms + (whole / B + fraction / (B * Q))
  let paid := min available revenue
  (paid, ⟨available - paid, fraction % (B * Q)⟩)

variable {Q B revenue share earned : ℕ} {c : Carry}

/-- The carry in units of `1 / (B Q)` of an atom. -/
def Carry.units (B Q : ℕ) (c : Carry) : ℕ := c.atoms * (B * Q) + c.fraction

/-- **Nothing a partner earns is lost or invented.** -/
theorem pay_exact :
    (pay Q B revenue share earned c).1 * (B * Q) + (pay Q B revenue share earned c).2.units B Q =
      earned * share + c.units B Q := by
  unfold pay Carry.units
  dsimp only
  have h1 := Nat.div_add_mod earned Q
  have h2 := Nat.div_add_mod (earned / Q * share) B
  have h3 := Nat.div_add_mod (earned / Q * share % B * Q + earned % Q * share + c.fraction) (B * Q)
  generalize hw : earned / Q * share / B = w at *
  generalize hx : earned / Q * share % B = x at *
  generalize hf : (x * Q + earned % Q * share + c.fraction) / (B * Q) = f at *
  generalize hg : (x * Q + earned % Q * share + c.fraction) % (B * Q) = g at *
  have hle : min (c.atoms + (w + f)) revenue ≤ c.atoms + (w + f) := min_le_left _ _
  generalize min (c.atoms + (w + f)) revenue = paid at *
  obtain ⟨rest, hr⟩ := Nat.exists_eq_add_of_le hle
  have e : earned * share = (B * w + x) * Q + earned % Q * share := by
    calc earned * share = (Q * (earned / Q) + earned % Q) * share := by rw [h1]
      _ = earned / Q * share * Q + earned % Q * share := by ring
      _ = _ := by rw [h2]
  rw [hr, Nat.add_sub_cancel_left, e]
  calc paid * (B * Q) + (rest * (B * Q) + g) = (paid + rest) * (B * Q) + g := by ring
    _ = (c.atoms + (w + f)) * (B * Q) + g := by rw [hr]
    _ = c.atoms * (B * Q) + w * (B * Q) + (B * Q * f + g) := by ring
    _ = c.atoms * (B * Q) + w * (B * Q) + (x * Q + earned % Q * share + c.fraction) := by rw [h3]
    _ = _ := by ring

/-- A payment is covered by the protocol's part of it. -/
theorem pay_le : (pay Q B revenue share earned c).1 ≤ revenue := min_le_right _ _

theorem pay_fraction_lt (h : 0 < B * Q) : (pay Q B revenue share earned c).2.fraction < B * Q := Nat.mod_lt _ h

/-- Whole atoms are only carried when the payment couldn't cover them. -/
theorem pay_atoms (h : (pay Q B revenue share earned c).2.atoms ≠ 0) :
    (pay Q B revenue share earned c).1 = revenue := by
  unfold pay at h ⊢
  dsimp only at h ⊢
  omega

/-! ## What the debt shares have earned -/

/-- `ReferralDebtBasis`. -/
structure Basis where
  index : ℕ
  extra : ℕ

/-- What `held` shares have earned and not been paid for when the protocol index is `index`. -/
def Basis.owed (held index : ℕ) (b : Basis) : ℕ := (index - b.index) * held + b.extra

/-- `ReferralDebtBasis::issue`: new shares start without earnings of their own. -/
def Basis.issue (held issued index : ℕ) (b : Basis) : Basis :=
  if issued = 0 then b
  else if held = 0 then ⟨index, 0⟩
  else ⟨index - b.owed held index / (held + issued), b.owed held index % (held + issued)⟩

/-- `ReferralDebtBasis::realize`: what the burned shares earned. -/
def Basis.realize (burned index : ℕ) (b : Basis) : ℕ × Basis :=
  ((index - b.index) * burned + min b.extra burned, ⟨b.index, b.extra - min b.extra burned⟩)

/-- The extra units are fewer than the shares, or there are none. -/
def Basis.Ready (held index : ℕ) (b : Basis) : Prop := b.index ≤ index ∧ (b.extra = 0 ∨ b.extra < held)

variable {held issued burned index d : ℕ} {b : Basis}

/-- The rebased index is never negative. -/
theorem issue_le (h : b.Ready held index) (hh : 0 < held) :
    b.owed held index / (held + issued) ≤ index - b.index := by
  obtain ⟨-, h2⟩ := h
  have h3 : b.extra < held := by omega
  refine Nat.lt_succ_iff.1 (Nat.div_lt_of_lt_mul ?_)
  unfold Basis.owed
  calc (index - b.index) * held + b.extra < (index - b.index) * held + held := by omega
    _ = held * (index - b.index).succ := by rw [Nat.succ_eq_add_one]; ring
    _ ≤ (held + issued) * (index - b.index).succ := Nat.mul_le_mul_right _ (Nat.le_add_right _ _)

/-- **Issuing shares leaves the earnings as they are.** -/
theorem issue_owed (h : b.Ready held index) :
    (b.issue held issued index).owed (held + issued) index = b.owed held index ∧
      (b.issue held issued index).Ready (held + issued) index := by
  unfold Basis.issue
  split
  · rename_i h0
    subst h0
    exact ⟨rfl, h⟩
  split
  · rename_i h1 h0
    subst h0
    obtain ⟨-, h2⟩ := h
    refine ⟨?_, le_refl _, Or.inl rfl⟩
    unfold Basis.owed
    dsimp only
    rw [Nat.sub_self]
    omega
  · rename_i h1 h0
    have hle := issue_le (issued := issued) h (Nat.pos_of_ne_zero h0)
    have hdm := Nat.div_add_mod (b.owed held index) (held + issued)
    have hlt := Nat.mod_lt (b.owed held index) (show 0 < held + issued by omega)
    generalize b.owed held index = w at *
    generalize w / (held + issued) = q at *
    generalize w % (held + issued) = r at *
    refine ⟨?_, Nat.sub_le _ _, Or.inr hlt⟩
    unfold Basis.owed
    dsimp only
    have : index - (index - q) = q := by omega
    rw [this, Nat.mul_comm q]
    exact hdm

/-- **What a repayment realizes and what stays owed add up.** -/
theorem realize_owed (h : b.Ready held index) (hb : burned ≤ held) :
    (b.realize burned index).1 + (b.realize burned index).2.owed (held - burned) index = b.owed held index ∧
      (b.realize burned index).2.Ready (held - burned) index := by
  obtain ⟨h1, h2⟩ := h
  obtain ⟨rest, rfl⟩ := Nat.exists_eq_add_of_le hb
  unfold Basis.realize Basis.owed Basis.Ready
  dsimp only
  rw [Nat.add_sub_cancel_left, Nat.mul_add]
  refine ⟨?_, h1, ?_⟩ <;> omega

/-- Interest accrues on every share held. -/
theorem accrue_owed (h : b.Ready held index) :
    b.owed held (index + d) = b.owed held index + d * held ∧ b.Ready held (index + d) := by
  obtain ⟨h1, h2⟩ := h
  refine ⟨?_, by omega, h2⟩
  unfold Basis.owed
  have : index + d - b.index = index - b.index + d := by omega
  rw [this, Nat.add_mul]
  omega

/-! ## The life of a position -/

inductive Event
  /-- The protocol's index rises. -/
  | accrue (d : ℕ)
  /-- Shares are added. -/
  | issue (shares : ℕ)
  /-- Shares are repaid, and `revenue` of the payment is the protocol's. -/
  | repay (shares revenue : ℕ)

/-- `earned` is the sum of `d * held` over the accruals, for the theorem only. -/
structure Life where
  held : ℕ
  index : ℕ
  basis : Basis
  carry : Carry
  paid : ℕ
  earned : ℕ

/-- One event; `none` when more is repaid than held. -/
def Life.step (Q B share : ℕ) (l : Life) : Event → Option Life
  | .accrue d => some { l with index := l.index + d, earned := l.earned + d * l.held }
  | .issue shares => some { l with held := l.held + shares, basis := l.basis.issue l.held shares l.index }
  | .repay shares revenue =>
    if shares ≤ l.held then
      let r := l.basis.realize shares l.index
      let p := pay Q B revenue share r.1 l.carry
      some { l with held := l.held - shares, basis := r.2, carry := p.2, paid := l.paid + p.1 }
    else none

def Life.run (Q B share : ℕ) : Life → List Event → Option Life
  | l, [] => some l
  | l, e :: es => (l.step Q B share e).bind fun l => l.run Q B share es

/-- Paid, carried and still owed are the share of what was earned. -/
def Life.Balanced (Q B share : ℕ) (l : Life) : Prop :=
  l.paid * (B * Q) + l.carry.units B Q + l.basis.owed l.held l.index * share = l.earned * share ∧
    l.basis.Ready l.held l.index

theorem step_balanced {l l' : Life} {e : Event} (h : l.Balanced Q B share) (hs : l.step Q B share e = some l') :
    l'.Balanced Q B share := by
  obtain ⟨h1, h2⟩ := h
  cases e with
  | accrue d =>
    obtain rfl := Option.some.inj hs
    obtain ⟨a1, a2⟩ := accrue_owed (d := d) h2
    refine ⟨?_, a2⟩
    dsimp only
    rw [a1, Nat.add_mul, Nat.add_mul]
    omega
  | issue shares =>
    obtain rfl := Option.some.inj hs
    obtain ⟨a1, a2⟩ := issue_owed (issued := shares) h2
    refine ⟨?_, a2⟩
    dsimp only
    rw [a1]
    exact h1
  | repay shares revenue =>
    unfold Life.step at hs
    dsimp only at hs
    split at hs
    case isFalse => cases hs
    case isTrue hle =>
      obtain rfl := Option.some.inj hs
      obtain ⟨a1, a2⟩ := realize_owed h2 hle
      refine ⟨?_, a2⟩
      dsimp only
      have a3 := pay_exact (Q := Q) (B := B) (revenue := revenue) (share := share)
        (earned := (l.basis.realize shares l.index).1) (c := l.carry)
      rw [← a1, Nat.add_mul] at h1
      rw [Nat.add_mul]
      omega

/-- **Over any life of a position a partner is paid exactly the share of the protocol interest its shares
earned**, less what is still owed on the open shares or carried. -/
theorem life_exact : ∀ (es : List Event) {l l' : Life}, l.Balanced Q B share → l.run Q B share es = some l' →
    l'.Balanced Q B share := by
  intro es
  induction es with
  | nil => intro l l' h hr; obtain rfl := Option.some.inj hr; exact h
  | cons e es ih =>
    intro l l' h hr
    obtain ⟨m, h1, h2⟩ := Option.bind_eq_some_iff.1 hr
    exact ih (step_balanced h h1) h2

/-- A new position owes nothing. -/
theorem new_balanced (index : ℕ) : Life.Balanced Q B share ⟨0, index, ⟨0, 0⟩, ⟨0, 0⟩, 0, 0⟩ := by
  refine ⟨?_, Nat.zero_le _, Or.inl rfl⟩
  unfold Carry.units Basis.owed
  simp

/-- When every share is repaid, nothing is owed: all that is left is the carry. -/
theorem closed_exact {l : Life} (h : l.Balanced Q B share) (h0 : l.held = 0) :
    l.paid * (B * Q) + l.carry.units B Q = l.earned * share := by
  obtain ⟨h1, h2, h3⟩ := h
  have : l.basis.owed l.held l.index = 0 := by
    unfold Basis.owed; rw [h0, Nat.mul_zero]; omega
  rw [this, Nat.zero_mul, Nat.add_zero] at h1
  exact h1

/-! ## Interest that was canceled -/

/-- `realized_referral_protocol`: a liquidation that cancels part of the interest scales what the shares
earned by the part that was paid. -/
def afterLoss (earned paid canceled : ℕ) : ℕ := if canceled = 0 then earned else earned * paid / (paid + canceled)

/-- A partner earns nothing on interest nobody paid. -/
theorem afterLoss_le {earned paid canceled : ℕ} :
    afterLoss earned paid canceled ≤ earned ∧ afterLoss earned paid canceled * (paid + canceled) ≤ earned * paid := by
  unfold afterLoss
  split
  · rename_i h
    subst h
    exact ⟨le_rfl, le_rfl⟩
  · exact ⟨Nat.div_le_of_le_mul (by rw [Nat.mul_comm]; exact Nat.mul_le_mul_right _ (Nat.le_add_right _ _)),
      Nat.div_mul_le_self _ _⟩

end Referral

end Dusk
