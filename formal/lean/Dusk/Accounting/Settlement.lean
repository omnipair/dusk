import Dusk.Accounting.Hedge
import Dusk.Accounting.Debt
import Dusk.Arithmetic.MulDiv

/-!
# Rebuilding the vaults after a trade

`Market::settle_hlp_equity` and `prepare_concentrated_hlp_transition_from_end` (`liquidity/hlp/engine.rs`).
The rules are those of `formal/SPEC-hlp.md`, section *Settlement*:

* **R1** A rebuild keeps each active vault's equity whole at the price the trade ends at: its whole srLP
  shares, less its debt, plus what it leaves over, are worth its equity, to within one market unit.
* **R2** The debt is fixed first, as the largest whole debt within the vault's claim on the borrowed token,
  then the shares follow from equity and debt together, so nothing passes to or from the srLP outside the
  vault through the hedge.
* **R3** The part of a share the vault can't hold goes to its holders as interest, in whole target atoms
  (`hold_hlp_leftover`); only the part of an atom below that stays in the pool, for the srLP outside the vault.
  Whoever makes the vault rebuild pays for it (`SettlementRounding`, `Trade.lean`).
* **R4** A frozen vault keeps its shares, debt and the reserve its debt funds.
* **R5** The new curve reserve is the pool's own tokens, less the leftovers, plus what the new debts fund.

The model is the algorithm the code documents, in unbounded integers; `Differential.lean` compares it with the
recorded program (`settled`, `rebuilt`, `rescue_settled`). The theorems are the promises:

* `settle_accounts` (R1, R3): equity plus the debt's value is exactly the shares' worth, the rest and less
  than a unit. `leftover_le`, `leftover_lt`: the leftover is that rest in whole atoms. `outside_lt`: what
  stays in the pool for the srLP outside the vault is less than one target atom and one unit.
  `rounding_covers`: the settlement rounding paid in the vault's own token covers it.
* `within_le`, `within_ge` (R2): the debt is within its claim, at most `index / N` atoms below it.
  `settle_owes_le`: the vault never owes more than the shares its equity alone is worth claim.
  `settle_short_le`: a vault left short owes more than its claim by less than the claim of the shares it
  gave up. `settle_shares_le`: those are never more than its equity alone is worth.
* `plan_reserve` (R5): every atom of a rebuilt reserve is the pool's own, a leftover or a new debt's, once.
* `read_back` (kept from the earlier model): what the next trade reads back of the settled reserves is worth
  what the ordinary shares are, to three curve units of each token.

Retired with the code they described (89e25446): the canonical-debt settlement `End.settle`, `ownAtoms`,
`own_near`, `part_lower`, `part_upper`, `claim_window`, `canonical_window`, `token_loss`, `token_loss_young`,
`token_gain`, `settle_eq`, `settle_isSome`, `ordinary_loss`, `ordinary_loss_young`, `ordinary_gain`,
`End.conserved`, `read_back_worth`, `value_loss`, `value_loss_young`, `value_gain`, `carry_exact`
(see `formal/CLAIMS-hlp.md`). Funding carry is gone, so no vault carries interest in its debt.
-/

namespace Dusk

namespace Settlement

/-! ## Prices -/

/-- `HlpCurvePrices::convert` from the borrowed token to the target, at a price written as `n / d`: `value_at`
for a quote vault (`n` the base price, `d = 10^18`), `amount_for` for a base vault (`n = 10^18`, `d` the price).
`up` rounds up. -/
def conv (n d : ℕ) (up : Bool) (a : ℕ) : ℕ := if up then cdiv (a * n) d else a * n / d

theorem conv_zero (n d : ℕ) (up : Bool) : conv n d up 0 = 0 := by
  unfold conv cdiv; split <;> simp

theorem conv_mono {n d a b : ℕ} (h : a ≤ b) : conv n d false a ≤ conv n d false b :=
  Nat.div_le_div_right (Nat.mul_le_mul_right _ h)

/-- Valuing part of an amount rounded down is worth at most that part of it rounded up. -/
theorem conv_part {n d a s o S : ℕ} (hd : 0 < d) (h : a * S ≤ s * o) :
    conv n d false a * S ≤ s * conv n d true o := by
  unfold conv
  simp only [Bool.false_eq_true, ite_false, ite_true]
  have h1 : (a * n / d) * S ≤ a * n * S / d := by
    rw [Nat.le_div_iff_mul_le hd]
    calc a * n / d * S * d = a * n / d * d * S := by ring
      _ ≤ a * n * S := Nat.mul_le_mul_right _ (Nat.div_mul_le_self _ _)
  have h2 : a * n * S / d ≤ s * o * n / d := Nat.div_le_div_right (by
    calc a * n * S = a * S * n := by ring
      _ ≤ s * o * n := Nat.mul_le_mul_right _ h)
  have h3 : s * o * n / d ≤ s * cdiv (o * n) d := by
    refine Nat.div_le_of_le_mul ?_
    have := (cdiv_le_iff (p := o * n) (q := cdiv (o * n) d) hd).1 le_rfl
    calc s * o * n = s * (o * n) := by ring
      _ ≤ s * (cdiv (o * n) d * d) := Nat.mul_le_mul_left _ this
      _ = d * (s * cdiv (o * n) d) := by ring
  exact h1.trans (h2.trans h3)

/-! ## The debt within a claim -/

/-- `hlp_debt_within`: the debt shares worth the whole atoms below `claim` units (`unit` to an atom), and that
debt in atoms, at the borrow index `index` (`N` is one). -/
def within (N unit index claim : ℕ) : ℕ × ℕ :=
  let shares := ((claim / unit + 1) * N - 1) / index
  (shares, Debt.ofShares N shares index)

/-- **The debt is never more than the claim.** -/
theorem within_le {N unit index claim : ℕ} (hN : 0 < N) :
    (within N unit index claim).2 * unit ≤ claim := by
  unfold within Debt.ofShares
  dsimp only
  generalize ha : claim / unit = a
  have h1 : (((a + 1) * N - 1) / index) * index ≤ (a + 1) * N - 1 := Nat.div_mul_le_self _ _
  have hpos : 1 ≤ (a + 1) * N := Nat.mul_pos (Nat.succ_pos a) hN
  have h2 : (((a + 1) * N - 1) / index) * index / N ≤ a := by
    have : (((a + 1) * N - 1) / index) * index / N < a + 1 := (Nat.div_lt_iff_lt_mul hN).2 (by omega)
    omega
  calc (((a + 1) * N - 1) / index) * index / N * unit ≤ a * unit := Nat.mul_le_mul_right _ h2
    _ ≤ claim := by rw [← ha]; exact Nat.div_mul_le_self _ _

/-- **And at most `index / N` atoms below it.** -/
theorem within_ge {N unit index claim : ℕ} (hN : 0 < N) (hi : N ≤ index) :
    claim / unit ≤ (within N unit index claim).2 + index / N := by
  unfold within Debt.ofShares
  dsimp only
  generalize claim / unit = a
  have hi0 : 0 < index := lt_of_lt_of_le hN hi
  have hpos : 1 ≤ (a + 1) * N := Nat.mul_pos (Nat.succ_pos a) hN
  generalize hX : (a + 1) * N - 1 = X
  generalize hs : X / index = s
  have h1 : X < s * index + index := by rw [← hs]; exact Nat.lt_div_mul_add hi0
  have e1 := Nat.div_add_mod (s * index) N
  have e2 := Nat.div_add_mod index N
  have m1 := Nat.mod_lt (s * index) hN
  have m2 := Nat.mod_lt index hN
  generalize s * index / N = d at *
  generalize index / N = q at *
  have hC : N * (a + 1) = X + 1 := by rw [Nat.mul_comm]; omega
  have hD : N * (d + q + 2) = N * d + N * q + 2 * N := by ring
  have key : N * (a + 1) < N * (d + q + 2) := by omega
  have := Nat.lt_of_mul_lt_mul_left key
  omega

/-! ## One vault -/

/-- What a rebuild gives a vault: whole srLP shares, debt shares, a debt in atoms, and `rest`, the value
beyond whole shares that goes to its holders, in market units of the target. -/
structure Vault where
  shares : ℕ
  debtShares : ℕ
  debt : ℕ
  rest : ℕ
deriving DecidableEq, Repr

/-- The inputs of `settle_hlp_equity` for one vault: what the `supply` shares outside active vaults claim of
the target (`own`) and of the borrowed token (`other`), the vault's `equity`, the units of a borrowed atom,
the borrow index, and the price `n / d` of the borrowed token in the target. -/
structure Input where
  N : ℕ
  supply : ℕ
  own : ℕ
  other : ℕ
  equity : ℕ
  unit : ℕ
  index : ℕ
  n : ℕ
  d : ℕ

namespace Input

variable (x : Input)

/-- What the outside shares are worth in the target, their borrowed claim rounded up. -/
def outside : ℕ := x.own + conv x.n x.d true x.other

/-- What `shares` claim of the borrowed token, in units. -/
def claim (shares : ℕ) : ℕ := shares * x.other / x.supply

/-- The debt that `shares` cover (`covered_by`). -/
def cover (shares : ℕ) : ℕ × ℕ := within x.N x.unit x.index (x.claim shares)

/-- Equity and a debt together, the debt valued down. -/
def worth (debt : ℕ) : ℕ := conv x.n x.d false (debt * x.unit) + x.equity

/-- The shares the equity alone is worth, which fix the debt first. -/
def first : ℕ := x.supply * x.equity / x.own

/-- The first debt, and the value equity and that debt give. -/
def c0 : ℕ × ℕ := x.cover x.first
def value : ℕ := x.worth x.c0.2
/-- The whole shares that value buys, and what is left of a share, in units. -/
def sh : ℕ := x.supply * x.value / x.outside
def rest0 : ℕ := x.supply * x.value % x.outside / x.supply
/-- Short: the shares claim less than the first debt. -/
def short : Prop := x.sh * x.other < x.c0.2 * x.unit * x.supply
instance : Decidable x.short := inferInstanceAs (Decidable (_ < _))
/-- The debt the shares themselves cover, what it is worth less, and the rest that leaves. -/
def c1 : ℕ × ℕ := x.cover x.sh
def drop : ℕ := x.value - x.worth x.c1.2
def left : Option ℕ := if x.drop ≤ x.rest0 then some (x.rest0 - x.drop) else none
/-- A short vault takes the debt its shares cover, unless that would leave it more than its equity and its rest
is no more than half of it. -/
def takes : Bool := x.left.isSome || decide (x.equity / 2 < x.rest0)

/-- The search before the last check: shares, debt shares, debt, and the rest if there is one. -/
def place : ℕ × ℕ × ℕ × Option ℕ :=
  if x.short ∧ x.c1.2 < x.c0.2 ∧ x.takes then (x.sh, x.c1.1, x.c1.2, x.left)
  else (x.sh, x.c0.1, x.c0.2, some x.rest0)

/-- `settle_hlp_equity`, its leftover still in market units. A rest worth more than half the equity, or none,
leaves the vault nothing but its equity, owed to its holders. -/
def settle : Vault :=
  if x.equity = 0 then ⟨0, 0, 0, 0⟩
  else
    match x.place with
    | (shares, debtShares, debt, some r) => if x.equity / 2 < r then ⟨0, 0, 0, x.equity⟩ else ⟨shares, debtShares, debt, r⟩
    | (_, _, _, none) => ⟨0, 0, 0, x.equity⟩

end Input

/-- The leftover in whole target atoms (`unit` to an atom), scaled from the `principal` receipts it was
counted for to the `receipts` live: what receipts burned directly would have had stays in the pool. -/
def leftover (unit receipts principal rest equity : ℕ) : ℕ :=
  let l := min rest equity / unit
  if 0 < l ∧ principal ≠ receipts then l * receipts / principal else l


/-! ## What a rebuild promises -/

namespace Input

variable {x : Input}

theorem value_split :
    x.supply * x.value = x.sh * x.outside + x.supply * x.rest0 + x.supply * x.value % x.outside % x.supply := by
  have h1 := Nat.div_add_mod (x.supply * x.value) x.outside
  have h2 := Nat.div_add_mod (x.supply * x.value % x.outside) x.supply
  unfold sh rest0
  rw [Nat.mul_comm (x.supply * x.value / x.outside)]
  omega

theorem worth_mono {a b : ℕ} (h : a ≤ b) : x.worth a ≤ x.worth b := by
  unfold worth
  exact Nat.add_le_add_right (conv_mono (Nat.mul_le_mul_right _ h)) _

/-- The search keeps the identity: equity and the debt chosen are worth the shares and the rest. -/
theorem place_accounts (hS : 0 < x.supply) {a b d r : ℕ} (h : x.place = (a, b, d, some r)) :
    ∃ q < x.supply, x.supply * x.worth d = a * x.outside + x.supply * r + q := by
  have hv := x.value_split
  have hq : x.supply * x.value % x.outside % x.supply < x.supply := Nat.mod_lt _ hS
  unfold place at h
  split_ifs at h with hc
  · obtain ⟨-, h2, h3⟩ := hc
    simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, -, rfl, h4⟩ := h
    unfold left at h4
    split_ifs at h4 with h5
    · obtain rfl := Option.some.inj h4
      have h6 : x.worth x.c1.2 ≤ x.value := worth_mono h2.le
      refine ⟨_, hq, ?_⟩
      unfold drop at h5 ⊢
      have h7 : x.supply * x.worth x.c1.2 + x.supply * (x.value - x.worth x.c1.2) = x.supply * x.value := by
        rw [← Nat.mul_add, Nat.add_sub_cancel' h6]
      have h8 : x.supply * (x.rest0 - (x.value - x.worth x.c1.2)) + x.supply * (x.value - x.worth x.c1.2) =
          x.supply * x.rest0 := by rw [← Nat.mul_add, Nat.sub_add_cancel h5]
      omega
  · simp only [Prod.mk.injEq, Option.some.injEq] at h
    obtain ⟨rfl, -, rfl, rfl⟩ := h
    exact ⟨_, hq, hv⟩

/-- **R1, R3: every unit is accounted for once.** Equity and the debt's value are exactly what the shares
are worth at the end price, the rest that goes to the vault's holders, and less than a unit. -/
theorem settle_accounts (hS : 0 < x.supply) :
    ∃ q < x.supply, x.supply * x.worth x.settle.debt = x.settle.shares * x.outside + x.supply * x.settle.rest + q := by
  unfold settle
  split_ifs with h0
  · exact ⟨0, hS, by simp [worth, conv_zero, h0]⟩
  · rcases hp : x.place with ⟨a, b, d, _ | r⟩
    · exact ⟨0, hS, by simp [worth, conv_zero]⟩
    · simp only []
      split_ifs
      · exact ⟨0, hS, by simp [worth, conv_zero]⟩
      · exact x.place_accounts hS hp

/-- The rest is never more than the equity. -/
theorem settle_rest_le : x.settle.rest ≤ x.equity := by
  unfold settle
  split_ifs with h0
  · exact Nat.zero_le _
  · rcases x.place with ⟨a, b, d, _ | r⟩
    · exact le_rfl
    · simp only []
      split_ifs with h1
      · exact le_rfl
      · simp only []; omega

end Input

/-- The leftover is the rest in whole atoms, less what directly burned receipts would have had. -/
theorem leftover_le {unit receipts principal rest equity : ℕ} (hr : receipts ≤ principal) :
    leftover unit receipts principal rest equity * unit ≤ min rest equity := by
  unfold leftover
  dsimp only
  have h1 : min rest equity / unit * unit ≤ min rest equity := Nat.div_mul_le_self _ _
  split_ifs with h
  · refine le_trans (Nat.mul_le_mul_right _ ?_) h1
    calc min rest equity / unit * receipts / principal ≤ min rest equity / unit * principal / principal :=
          Nat.div_le_div_right (Nat.mul_le_mul_left _ hr)
      _ = min rest equity / unit := Nat.mul_div_cancel _ (by omega)
  · exact h1

/-- With every receipt live, the leftover misses less than an atom of the rest. -/
theorem leftover_lt {unit receipts rest equity : ℕ} (hu : 0 < unit) (hr : rest ≤ equity) :
    rest < (leftover unit receipts receipts rest equity + 1) * unit := by
  unfold leftover
  dsimp only
  rw [min_eq_left hr]
  simp only [ne_eq, not_true_eq_false, and_false, ite_false]
  rw [Nat.add_mul, Nat.one_mul]
  exact Nat.lt_div_mul_add hu

/-- **R3: what stays in the pool is less than one target atom and one unit.** With every receipt live, equity
and the debt's value are the shares' worth, the leftover in whole atoms, and `e` units of a share's worth that
stay with the srLP outside the vault, with `e < supply * (unit + 1)`. -/
theorem outside_lt {x : Input} {unit receipts : ℕ} (hS : 0 < x.supply) (hu : 0 < unit) :
    ∃ e < x.supply * (unit + 1), x.supply * x.worth x.settle.debt =
      x.settle.shares * x.outside + x.supply * (leftover unit receipts receipts x.settle.rest x.equity * unit) + e := by
  obtain ⟨q, hq, h⟩ := x.settle_accounts hS
  have h1 := leftover_le (unit := unit) (receipts := receipts) (rest := x.settle.rest) (equity := x.equity) le_rfl
  have h2 := leftover_lt (receipts := receipts) hu x.settle_rest_le
  rw [min_eq_left x.settle_rest_le] at h1
  generalize leftover unit receipts receipts x.settle.rest x.equity = l at *
  obtain ⟨m, hm⟩ := Nat.exists_eq_add_of_le h1
  refine ⟨x.supply * m + q, ?_, ?_⟩
  · have : m < unit := by rw [Nat.add_mul, Nat.one_mul] at h2; omega
    have : x.supply * m + x.supply ≤ x.supply * unit := by
      rw [← Nat.mul_add_one]; exact Nat.mul_le_mul_left _ this
    rw [Nat.mul_add_one]; omega
  · rw [h, hm, Nat.mul_add]; ring

/-- **The settlement rounding pays for what a rebuild leaves in the pool**, when it is paid in the vault's own
token: `cdiv (unit + 3) unit` atoms (`settlement_rounding_atoms`) are worth more than the under one atom and
one unit that `outside_lt` leaves. Paid in the other token it is converted at the higher of price and EMA at
the trade's start, so it covers the loss at the end price as long as that price has not moved against the
vault by more than the three spare units (spec, open point S-3). -/
theorem rounding_covers {x : Input} {unit receipts : ℕ} (hS : 0 < x.supply) (hu : 0 < unit) :
    ∃ e < x.supply * (cdiv (unit + 3) unit * unit), x.supply * x.worth x.settle.debt =
      x.settle.shares * x.outside + x.supply * (leftover unit receipts receipts x.settle.rest x.equity * unit) + e := by
  obtain ⟨e, he, h⟩ := outside_lt (receipts := receipts) hS hu (x := x)
  refine ⟨e, lt_of_lt_of_le he (Nat.mul_le_mul_left _ ?_), h⟩
  have := (cdiv_le_iff (p := unit + 3) (q := cdiv (unit + 3) unit) hu).1 le_rfl
  omega

/-! ## Both vaults -/

/-- A vault on record: its srLP shares, debt shares, debt principal, and the reserve its debt funds. -/
structure Held where
  shares : ℕ
  debtShares : ℕ
  principal : ℕ
  live : ℕ
deriving DecidableEq, Repr

/-- What the plan installs for a vault: shares, debt shares, debt, the reserve the debt funds, and the
leftover in atoms. -/
structure Placed where
  shares : ℕ
  debtShares : ℕ
  debt : ℕ
  live : ℕ
  leftover : ℕ
deriving DecidableEq, Repr

/-- The state a rebuild starts from (`prepare_concentrated_hlp_transition_from_end`): the srLP claims of the
`supply` shares outside active vaults, the equities at the end point, the units of an atom, the borrow
indexes, the base price in quote at the scale `10^18`, each vault's receipts and principal receipts, which
vaults are frozen, and both vaults on record. The base vault borrows quote. -/
structure Start where
  N : ℕ
  ownBase : ℕ
  ownQuote : ℕ
  baseEquity : ℕ
  quoteEquity : ℕ
  supply : ℕ
  baseUnit : ℕ
  quoteUnit : ℕ
  baseIndex : ℕ
  quoteIndex : ℕ
  price : ℕ
  baseReceipts : ℕ
  basePrincipal : ℕ
  quoteReceipts : ℕ
  quotePrincipal : ℕ
  baseFrozen : Bool
  quoteFrozen : Bool
  baseVault : Held
  quoteVault : Held

namespace Start

variable (t : Start)

/-- The base vault values its quote debt with `amount_for`, the quote vault its base debt with `value_at`. -/
def baseInput : Input :=
  ⟨t.N, t.supply, t.ownBase, t.ownQuote, t.baseEquity, t.quoteUnit, t.quoteIndex, 10 ^ 18, t.price⟩
def quoteInput : Input :=
  ⟨t.N, t.supply, t.ownQuote, t.ownBase, t.quoteEquity, t.baseUnit, t.baseIndex, t.price, 10 ^ 18⟩

/-- A frozen vault keeps what it has (R4); an active one is settled (R1-R3). -/
def place (frozen : Bool) (h : Held) (borrowedIndex : ℕ) (x : Input) (unit receipts principal : ℕ) : Placed :=
  if frozen then ⟨h.shares, h.debtShares, Debt.ofShares t.N h.debtShares borrowedIndex, h.live, 0⟩
  else
    let v := x.settle
    ⟨v.shares, v.debtShares, v.debt, v.debt, leftover unit receipts principal v.rest x.equity⟩

def base : Placed := t.place t.baseFrozen t.baseVault t.quoteIndex t.baseInput t.baseUnit t.baseReceipts t.basePrincipal
def quote : Placed :=
  t.place t.quoteFrozen t.quoteVault t.baseIndex t.quoteInput t.quoteUnit t.quoteReceipts t.quotePrincipal

/-- The funding an active vault pays at the rebuild: all it owes above its principal. -/
def baseInterest : ℕ :=
  if t.baseFrozen then 0 else Debt.ofShares t.N t.baseVault.debtShares t.quoteIndex - t.baseVault.principal
def quoteInterest : ℕ :=
  if t.quoteFrozen then 0 else Debt.ofShares t.N t.quoteVault.debtShares t.baseIndex - t.quoteVault.principal

/-- The pool's own tokens a trade's rebuild counts, in atoms: the book of the ordinary shares and the
equities at the end point, each floored. -/
def ownAfterTrade (bookBase bookQuote : ℕ) : ℕ × ℕ :=
  (bookBase / t.baseUnit + t.baseEquity / t.baseUnit, bookQuote / t.quoteUnit + t.quoteEquity / t.quoteUnit)

/-- A rebuild around the reserves the pool holds (`preserve_current_ordinary_reserves`): the curve reserves
less what the old debts fund and the funding paid. -/
def ownInPlace (curveBase curveQuote oldBaseLive oldQuoteLive : ℕ) : ℤ × ℤ :=
  ((curveBase : ℤ) - oldBaseLive - t.quoteInterest, (curveQuote : ℤ) - oldQuoteLive - t.baseInterest)

/-- **R5**: the new curve reserves, from the pool's own tokens. -/
def reserves (own : ℤ × ℤ) : ℤ × ℤ :=
  (own.1 - t.base.leftover + t.quote.live, own.2 - t.quote.leftover + t.base.live)

end Start



namespace Input

variable {x : Input}

theorem settle_cases : x.settle = ⟨0, 0, 0, 0⟩ ∨ x.settle = ⟨0, 0, 0, x.equity⟩ ∨
    (x.settle.shares = x.sh ∧ x.settle.debt = x.c0.2) ∨
    (x.settle.shares = x.sh ∧ x.settle.debt = x.c1.2 ∧ x.c1.2 < x.c0.2) := by
  unfold settle
  split_ifs with h0
  · exact Or.inl rfl
  · unfold place
    split_ifs with hc
    · rcases hl : x.left with _ | r
      · exact Or.inr (Or.inl rfl)
      · simp only []
        split_ifs
        · exact Or.inr (Or.inl rfl)
        · exact Or.inr (Or.inr (Or.inr ⟨rfl, rfl, hc.2.1⟩))
    · simp only []
      split_ifs
      · exact Or.inr (Or.inl rfl)
      · exact Or.inr (Or.inr (Or.inl ⟨rfl, rfl⟩))

/-- The first debt is within the claim of the shares the equity alone is worth. -/
theorem c0_le (hN : 0 < x.N) : x.c0.2 * x.unit ≤ x.claim x.first := within_le hN

/-- **R2: a vault never owes more than the shares its equity alone is worth claim.** -/
theorem settle_debt_le (hN : 0 < x.N) : x.settle.debt * x.unit ≤ x.claim x.first := by
  rcases x.settle_cases with h | h | ⟨-, h⟩ | ⟨-, h, h'⟩ <;> rw [h]
  · simp
  · simp
  · exact x.c0_le hN
  · exact le_trans (Nat.mul_le_mul_right _ h'.le) (x.c0_le hN)

/-- The shares never buy more than the equity alone is worth: the debt they take with them is worth at
most what they claim of the borrowed token. -/
theorem sh_le (hN : 0 < x.N) (hd : 0 < x.d) (ho : 0 < x.own) : x.sh ≤ x.first := by
  have h1 : x.c0.2 * x.unit * x.supply ≤ x.first * x.other := by
    calc x.c0.2 * x.unit * x.supply ≤ x.claim x.first * x.supply := Nat.mul_le_mul_right _ (x.c0_le hN)
      _ ≤ x.first * x.other := Nat.div_mul_le_self _ _
  have h2 := conv_part (n := x.n) hd h1
  have h3 : x.supply * x.equity < (x.first + 1) * x.own := by
    unfold first; rw [Nat.add_mul, Nat.one_mul]; exact Nat.lt_div_mul_add ho
  have hO : 0 < x.outside := by unfold outside; omega
  unfold sh
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hO]
  unfold value worth outside
  have e : x.supply * (conv x.n x.d false (x.c0.2 * x.unit) + x.equity) =
      conv x.n x.d false (x.c0.2 * x.unit) * x.supply + x.supply * x.equity := by ring
  have e2 : (x.first + 1) * (x.own + conv x.n x.d true x.other) =
      (x.first + 1) * x.own + x.first * conv x.n x.d true x.other + conv x.n x.d true x.other := by ring
  rw [e, Nat.succ_eq_add_one, e2]
  omega

theorem settle_shares_le (hN : 0 < x.N) (hd : 0 < x.d) (ho : 0 < x.own) : x.settle.shares ≤ x.first := by
  rcases x.settle_cases with h | h | ⟨h, -⟩ | ⟨h, -⟩ <;> rw [h]
  · exact Nat.zero_le _
  · exact Nat.zero_le _
  · exact x.sh_le hN hd ho
  · exact x.sh_le hN hd ho

/-- **R2: and owes at most `index / N` atoms less than its shares claim.** -/
theorem settle_claim_le (hN : 0 < x.N) (hi : x.N ≤ x.index) (hd : 0 < x.d) (ho : 0 < x.own) :
    x.claim x.settle.shares / x.unit ≤ x.settle.debt + x.index / x.N := by
  have hc : x.claim x.sh / x.unit ≤ x.claim x.first / x.unit :=
    Nat.div_le_div_right (Nat.div_le_div_right (Nat.mul_le_mul_right _ (x.sh_le hN hd ho)))
  rcases x.settle_cases with h | h | ⟨h1, h2⟩ | ⟨h1, h2, -⟩
  · rw [h]; simp [claim]
  · rw [h]; simp [claim]
  · rw [h1, h2]; exact hc.trans (within_ge hN hi)
  · rw [h1, h2]; exact within_ge hN hi

end Input

namespace Start

/-- **R5: each atom of a rebuilt reserve is counted once**: the pool's own, less the leftover handed to the
vault's holders, plus what the new debt funds. -/
theorem reserves_accounts (t : Start) (own : ℤ × ℤ) :
    (t.reserves own).1 + t.base.leftover = own.1 + t.quote.live ∧
      (t.reserves own).2 + t.quote.leftover = own.2 + t.base.live := by
  unfold reserves; constructor <;> ring

/-- **R4: a frozen vault keeps its shares, its debt and the reserve that debt funds, and leaves nothing over.** -/
theorem frozen_kept (t : Start) {h : Held} {i : ℕ} {x : Input} {u r p : ℕ} :
    t.place true h i x u r p = ⟨h.shares, h.debtShares, Debt.ofShares t.N h.debtShares i, h.live, 0⟩ := rfl

end Start

end Settlement

/-! ## What the next trade reads back (kept from the earlier model) -/

namespace Hedge

section ReadBack

theorem floor_near {m d : ℕ} (hd : 0 < d) : ((m / d : ℕ) : ℚ) ≤ m / d ∧ (m : ℚ) / d < (m / d : ℕ) + 1 := by
  have hd' : (0 : ℚ) < d := by exact_mod_cast hd
  constructor
  · rw [le_div_iff₀ hd']; exact_mod_cast Nat.div_mul_le_self m d
  · rw [div_lt_iff₀ hd']; exact_mod_cast (by rw [Nat.add_mul, Nat.one_mul]; exact Nat.lt_div_mul_add hd :
      m < (m / d + 1) * d)

/-- What a claim beyond a debt is worth is rounded toward zero. -/
theorem net_near {c d u v : ℕ} (hv : 0 < v) :
    ((c : ℚ) - d) * (u / v) - 1 < Book.net c d u v ∧ (Book.net c d u v : ℚ) < ((c : ℚ) - d) * (u / v) + 1 := by
  unfold Book.net
  split
  · rename_i h
    obtain ⟨h1, h2⟩ := floor_near (m := (d - c) * u) hv
    have e : (((d - c) * u : ℕ) : ℚ) / v = -(((c : ℚ) - d) * (u / v)) := by
      rw [Nat.cast_mul, Nat.cast_sub h.le]; ring
    rw [e] at h1 h2
    generalize (d - c) * u / v = m at *
    generalize ((c : ℚ) - d) * (u / v) = x at *
    push_cast
    constructor <;> linarith
  · rename_i h
    push Not at h
    obtain ⟨h1, h2⟩ := floor_near (m := (c - d) * u) hv
    have e : (((c - d) * u : ℕ) : ℚ) / v = ((c : ℚ) - d) * (u / v) := by
      rw [Nat.cast_mul, Nat.cast_sub h]; ring
    rw [e] at h1 h2
    generalize (c - d) * u / v = m at *
    generalize ((c : ℚ) - d) * (u / v) = x at *
    push_cast
    constructor <;> linarith

/-- **The reserves read back are worth what the ordinary shares are**, at the reserve ratio `Q / B` and
up to three curve units of each token, whatever the shares and the debts. -/
theorem read_back {B Q n h k dq db : ℕ} (hB : 0 < B) (hQ : 0 < Q) (hn : 0 < n) :
    let r := fromInventory B Q (n + h + k) h k dq db
    let P : ℚ := Q / B
    let worth : ℚ := P * (n * B / (n + h + k : ℕ)) + n * Q / (n + h + k : ℕ)
    worth - (P + 1) < P * r.base + r.quote ∧ P * r.base + r.quote < worth + 3 * (P + 1) := by
  intro r P worth
  have hS : 0 < n + h + k := by omega
  have hB' : (0 : ℚ) < B := by exact_mod_cast hB
  have hQ' : (0 : ℚ) < Q := by exact_mod_cast hQ
  have hS' : (0 : ℚ) < (n + h + k : ℕ) := by exact_mod_cast hS
  have hP : 0 < P := div_pos hQ' hB'
  obtain ⟨a1, a2⟩ := floor_near (m := B * h) hS
  obtain ⟨a3, a4⟩ := floor_near (m := Q * h) hS
  obtain ⟨a5, a6⟩ := floor_near (m := Q * k) hS
  obtain ⟨a7, a8⟩ := floor_near (m := B * k) hS
  obtain ⟨b1, b2⟩ := net_near (c := Q * h / (n + h + k)) (d := dq) (u := B) hQ
  obtain ⟨b3, b4⟩ := net_near (c := B * k / (n + h + k)) (d := db) (u := Q) hB
  have hr1 : (r.base : ℚ) = B - ((B * h / (n + h + k) : ℕ) + Book.net (Q * h / (n + h + k)) dq B Q) - db := by
    have : r.base = B - ((B * h / (n + h + k) : ℕ) + Book.net (Q * h / (n + h + k)) dq B Q) - db := rfl
    rw [this, Int.cast_sub, Int.cast_sub, Int.cast_add]
    rfl
  have hr2 : (r.quote : ℚ) = Q - ((Q * k / (n + h + k) : ℕ) + Book.net (B * k / (n + h + k)) db Q B) - dq := by
    have : r.quote = Q - ((Q * k / (n + h + k) : ℕ) + Book.net (B * k / (n + h + k)) db Q B) - dq := rfl
    rw [this, Int.cast_sub, Int.cast_sub, Int.cast_add]
    rfl
  rw [hr1, hr2]
  have e1 : P * (((B * h : ℕ) : ℚ) / (n + h + k : ℕ)) = ((Q * h : ℕ) : ℚ) / (n + h + k : ℕ) := by
    simp only [P]; push_cast; field_simp
  have e2 : P * (((B * k : ℕ) : ℚ) / (n + h + k : ℕ)) = ((Q * k : ℕ) : ℚ) / (n + h + k : ℕ) := by
    simp only [P]; push_cast; field_simp
  have e3 : worth = 2 * (Q - ((Q * h : ℕ) : ℚ) / (n + h + k : ℕ) - ((Q * k : ℕ) : ℚ) / (n + h + k : ℕ)) := by
    simp only [worth, P]; push_cast at hS' ⊢; have := hS'.ne'; field_simp; ring
  have e4 : P * B = Q := by simp only [P]; field_simp
  have e5 (x : ℚ) : P * (x * (B / Q)) = x := by simp only [P]; field_simp
  rw [e3]
  have c1 := mul_le_mul_of_nonneg_left a1 hP.le
  have c2 := mul_lt_mul_of_pos_left a2 hP
  have c3 := mul_le_mul_of_nonneg_left a7 hP.le
  have c4 := mul_lt_mul_of_pos_left a8 hP
  have c5 := mul_lt_mul_of_pos_left b1 hP
  have c6 := mul_lt_mul_of_pos_left b2 hP
  rw [e1] at c1 c2
  rw [e2] at c3 c4
  rw [mul_sub, e5] at c5
  rw [mul_add, e5] at c6
  change _ < ((_ : ℚ) - _) * P + 1 at b4
  change ((_ : ℚ) - _) * P - 1 < _ at b3
  generalize ((Q * h : ℕ) : ℚ) / (n + h + k : ℕ) = x at *
  generalize ((Q * k : ℕ) : ℚ) / (n + h + k : ℕ) = y at *
  generalize ((B * h / (n + h + k) : ℕ) : ℚ) = f1 at *
  generalize ((Q * h / (n + h + k) : ℕ) : ℚ) = f2 at *
  generalize ((Q * k / (n + h + k) : ℕ) : ℚ) = f3 at *
  generalize ((B * k / (n + h + k) : ℕ) : ℚ) = f4 at *
  generalize ((Book.net (Q * h / (n + h + k)) dq B Q : ℤ) : ℚ) = m1 at *
  generalize ((Book.net (B * k / (n + h + k)) db Q B : ℤ) : ℚ) = m2 at *
  constructor <;> nlinarith

end ReadBack

end Hedge

end Dusk
