import Dusk.Accounting.Growth

/-!
# Swap fees of a vault within one slot

`transitions/liquidity/hlp/mod.rs`: `checkpoint_yield_from_srlp_shares`, `credit_hlp_growth` and
`fee_srlp_shares`. A vault pays the fees it earned in a slot at its first checkpoint in a later one, and
earns them on no more srLP than backs the fewest receipts it had in that slot.

* `Vault.publish_exact`: publishing loses nothing and invents nothing.
* `Steps.index`: from a vault's first checkpoint in a slot to the end of the slot, no receipt is paid.
  So receipts minted and burned within one slot, as with a flash loan, earn nothing.
* `Steps.eligible_le`: whatever is minted in the slot, the vault's part of a fee is that of the receipts
  it started the slot with, or fewer; the rest stays with the ordinary holders.

`Step` assumes what the program does before every mint or burn of receipts: a checkpoint.
-/

namespace Dusk.SlotFees

/-- The fields of `HlpVault` for one token's swap fees. -/
structure Vault where
  /-- srLP the vault holds. -/
  shares : ℕ
  /-- `hlp_supply`. -/
  receipts : ℕ
  /-- `fee_slot`. -/
  slot : ℕ
  /-- `fee_slot_supply`. -/
  low : ℕ
  /-- The pool's fee index at the last checkpoint. -/
  seen : ℕ
  /-- The vault's part of an atom at that index. -/
  carry : ℕ
  /-- Fees not paid to receipts yet. -/
  waiting : ℕ
  /-- What one receipt has been paid, times `2 ^ 64`. -/
  index : ℕ
  rest : ℕ

/-- `credit_hlp_growth`: waiting fees, index and remainder. -/
def publish (receipts waiting index rest new : ℕ) : ℕ × ℕ × ℕ :=
  if receipts = 0 ∨ (waiting + new = 0 ∧ rest = 0) then (waiting + new, index, rest)
  else
    let d := Growth.distribute (waiting + new) receipts rest
    (0, index + d.1, d.2)

theorem publish_exact {receipts waiting index rest new : ℕ} :
    let p := publish receipts waiting index rest new
    p.2.1 * receipts + p.2.2 + p.1 * 2 ^ 64 = index * receipts + rest + (waiting + new) * 2 ^ 64 := by
  intro p
  simp only [p, publish]
  split
  · rfl
  · have h : (Growth.distribute (waiting + new) receipts rest).1 * receipts +
        (Growth.distribute (waiting + new) receipts rest).2 = (waiting + new) * 2 ^ 64 + rest := Growth.distribute_exact
    dsimp only
    rw [zero_mul, add_zero, add_mul]
    generalize (waiting + new) * 2 ^ 64 = w at *
    omega

namespace Vault

/-- `fee_srlp_shares`: srLP that earns a fee in the slot `now`. -/
def eligible (v : Vault) (now : ℕ) : ℕ :=
  if now ≠ v.slot ∨ v.receipts ≤ v.low then v.shares else v.shares * v.low / v.receipts

/-- `checkpoint_yield_from_srlp_shares`, at the pool's fee index `global`. -/
def checkpoint (v : Vault) (global shares now : ℕ) : Vault :=
  let a := Growth.accrue shares (global - v.seen) v.carry
  let p := publish (if now ≠ v.slot then v.receipts else 0) v.waiting v.index v.rest a.1
  { v with
    slot := now
    low := if now ≠ v.slot then v.receipts else min v.low v.receipts
    seen := global
    carry := a.2
    waiting := p.1
    index := p.2.1
    rest := p.2.2 }

/-- The first checkpoint of a slot records all receipts and leaves nothing waiting. -/
theorem checkpoint_first {v : Vault} {global shares now : ℕ} (h : now ≠ v.slot) :
    (v.checkpoint global shares now).low = v.receipts ∧
      (0 < v.receipts → (v.checkpoint global shares now).waiting = 0) := by
  unfold checkpoint
  dsimp only
  rw [ite_eq_left h, ite_eq_left h]
  refine ⟨rfl, fun hr => ?_⟩
  unfold publish
  split
  · rename_i h1
    dsimp only
    omega
  · rfl

/-- A later one pays nothing. -/
theorem checkpoint_later {v : Vault} {global shares now : ℕ} (h : v.slot = now) :
    (v.checkpoint global shares now).index = v.index ∧ (v.checkpoint global shares now).rest = v.rest ∧
      (v.checkpoint global shares now).low = min v.low v.receipts ∧
        (v.checkpoint global shares now).waiting = v.waiting + (Growth.accrue shares (global - v.seen) v.carry).1 := by
  have h1 : ¬now ≠ v.slot := not_not.2 h.symm
  unfold checkpoint
  dsimp only
  rw [ite_eq_right h1, ite_eq_right h1]
  unfold publish
  rw [ite_eq_left (.inl rfl)]
  exact ⟨rfl, rfl, rfl, rfl⟩

end Vault

/-- What can happen to a vault in the slot `now`: a checkpoint, or a mint, a burn or a new hedge, which the
program always checkpoints first. -/
inductive Step (now : ℕ) : Vault → Vault → Prop
  | checkpoint (v : Vault) (global shares : ℕ) : Step now v (v.checkpoint global shares now)
  | change (v : Vault) (receipts shares : ℕ) (h : v.slot = now) :
      Step now v { v with receipts := receipts, shares := shares }

/-- Any number of them. -/
inductive Steps (now : ℕ) : Vault → Vault → Prop
  | refl (v : Vault) : Steps now v v
  | step {v w z : Vault} : Steps now v w → Step now w z → Steps now v z

variable {now : ℕ} {v w : Vault}

theorem Step.keep (h : Step now v w) (hv : v.slot = now) : w.slot = now ∧ w.index = v.index ∧ w.low ≤ v.low := by
  cases h with
  | checkpoint global shares =>
    obtain ⟨h1, -, h2, -⟩ := Vault.checkpoint_later (global := global) (shares := shares) hv
    exact ⟨rfl, h1, h2 ▸ min_le_left _ _⟩
  | change receipts shares h => exact ⟨hv, rfl, le_rfl⟩

theorem Steps.keep (h : Steps now v w) (hv : v.slot = now) : w.slot = now ∧ w.index = v.index ∧ w.low ≤ v.low := by
  induction h with
  | refl => exact ⟨hv, rfl, le_rfl⟩
  | step _ hs ih =>
    obtain ⟨h1, h2, h3⟩ := ih
    obtain ⟨h4, h5, h6⟩ := hs.keep h1
    exact ⟨h4, h5.trans h2, h6.trans h3⟩

/-- **Receipts minted and burned within one slot are paid no swap fee**: after the first checkpoint of a slot
no receipt is paid until the next slot. -/
theorem Steps.index (h : Steps now v w) (hv : v.slot = now) : w.index = v.index := (h.keep hv).2.1

/-- **Nor do they take one from anybody else.** Per receipt, the srLP that earns in the slot is at most what
the vault's srLP was on the receipts of its first checkpoint. -/
theorem Steps.eligible_le {global shares : ℕ} (hv : v.slot ≠ now) (h : Steps now (v.checkpoint global shares now) w) :
    w.eligible now * w.receipts ≤ w.shares * v.receipts ∨ w.receipts ≤ v.receipts := by
  obtain ⟨h1, -, h2⟩ := h.keep rfl
  rw [(Vault.checkpoint_first hv.symm).1] at h2
  unfold Vault.eligible
  split
  · rename_i h3
    right
    omega
  · left
    exact (Nat.div_mul_le_self _ _).trans (Nat.mul_le_mul_left _ h2)

theorem Vault.eligible_le_shares : v.eligible now ≤ v.shares := by
  unfold Vault.eligible
  split
  · exact le_rfl
  · rename_i h
    exact Nat.div_le_of_le_mul (by rw [mul_comm v.receipts]; exact Nat.mul_le_mul_left _ (by omega))

end Dusk.SlotFees
