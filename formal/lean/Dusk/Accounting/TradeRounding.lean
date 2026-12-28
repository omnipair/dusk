import Dusk.Accounting.Ownership

/-! Successful trade rounding with two vaults. The mark and directional EMA
are already bound, and the eligible shares are for the trade slot. This is a
lower bound on the fee credit and a proof of the arithmetic of the charge.
It does not assert that the stated rebuild valuation allowance covers a vault's
realized change in equity, or that the credit is ultimately collected. -/
namespace Dusk.TradeRounding

/-- Values in normalized units. For an input in the other mint, n/d is
the spot conversion in the required direction, ema/10^18 is the EMA in
that same direction. Both conversions and the final atom count round up. -/
def atoms (active same : Bool) (unit inputUnit n d ema : ℕ) :=
  let lost := unit + 3
  if active then
    if same then cdiv lost inputUnit
    else cdiv (max (cdiv (lost*n) d) (cdiv (lost*ema) (10^18))) inputUnit
  else 0

theorem atoms_both {unit inputUnit n d ema : ℕ} (hu : 0 < inputUnit) (hd : 0 < d) :
    let q := atoms true false unit inputUnit n d ema
    (unit+3)*n ≤ q*inputUnit*d ∧ (unit+3)*ema ≤ q*inputUnit*10^18 := by
  let v := max (cdiv ((unit+3)*n) d) (cdiv ((unit+3)*ema) (10^18))
  have hv := (Ownership.ceil_bounds v hu).1
  have lhs := le_trans (le_max_left _ _) hv
  have rhs := le_trans (le_max_right _ _) hv
  exact ⟨(cdiv_le_iff hd).mp lhs, (cdiv_le_iff (by norm_num)).mp rhs⟩

def kept (base protocol : ℕ) := base - base*protocol/10000

theorem kept_mono {a b protocol : ℕ} (h : a ≤ b) (hp : protocol ≤ 10000) :
    kept a protocol ≤ kept b protocol := by
  obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le h
  have hk := Nat.mul_le_mul_left k hp
  simp only [kept,Nat.add_mul]
  omega

def lower (gross owed fee protocol : ℕ) :=
  kept (cdiv ((gross-owed)*fee) 10000) protocol

/-- Allowing for the full rebuild expense before calculating the base fee
never overstates the LP fee if the actual expense stays within that limit. -/
theorem lower_le {paid owed gross fee protocol : ℕ} (h : paid ≤ owed) (hp : protocol ≤ 10000) :
    lower gross owed fee protocol ≤ kept (cdiv ((gross-paid)*fee) 10000) protocol := by
  apply kept_mono _ hp
  rw [cdiv_le_iff (by norm_num)]
  exact le_trans (Nat.mul_le_mul_right fee (Nat.sub_le_sub_left h gross))
    (Ownership.ceil_bounds _ (by norm_num)).1

def pair (a b baseShares quoteShares supply minimum : ℕ) :=
  (Rounding.charge a baseShares supply minimum,
   Rounding.charge b quoteShares supply minimum)

theorem pair_le (a b bs qs supply minimum : ℕ) :
    (pair a b bs qs supply minimum).1 + (pair a b bs qs supply minimum).2 ≤ a + b :=
  Nat.add_le_add (Nat.sub_le _ _) (Nat.sub_le _ _)

def actualSenior (init : Bool) (fee junior carry : ℕ) :=
  if init then fee - (Revenue.bpsShare fee junior carry).1 else fee

/-- Both obligations are covered by their own charge plus their own share
of senior fees. An absent vault has zero owed. With no eligible shares the
two charges are the original amounts. Applies to nonsaturating totals. -/
theorem pair_covered (init : Bool) (a b bs qs supply gross fee protocol junior carry : ℕ)
    (hp : protocol ≤ 10000) (hj : junior ≤ 10000) (hc : carry < 10000) :
    let bound := Rounding.sureSenior init (lower gross (a+b) fee protocol) junior
    let q := pair a b bs qs supply bound
    let actual := actualSenior init (lower gross (q.1+q.2) fee protocol) junior carry
    a ≤ q.1 + actual*bs / max 1 supply ∧ b ≤ q.2 + actual*qs / max 1 supply := by
  intro bound q actual
  have h : bound ≤ actual :=
    Rounding.sureSenior_le init (lower_le (pair_le a b bs qs supply bound) hp) hj hc
  exact ⟨(Rounding.charge_covered (owed := a) (shares := bs) (supply := supply) h).1,
         (Rounding.charge_covered (owed := b) (shares := qs) (supply := supply) h).1⟩

/-- Fee funding is disjoint when the eligibility snapshot is valid. -/
theorem disjoint {bs qs supply : ℕ} (fee : ℕ) (h : bs+qs ≤ supply) :
    fee*bs / max 1 supply + fee*qs / max 1 supply ≤ fee := by
  have hpos : 0 < max 1 supply := by omega
  apply Nat.le_of_mul_le_mul_right _ hpos
  rw [Nat.add_mul]
  apply le_trans (Nat.add_le_add (Nat.div_mul_le_self _ _) (Nat.div_mul_le_self _ _))
  rw [← Nat.mul_add]
  exact Nat.mul_le_mul_left _ (by omega)

/-- Instantiation of the single-vault direct burn, using the independently
observed 23 senior atoms and both eligible supplies. -/
theorem direct_burn :
    atoms true true 1000000 1000000 1 1 1 = 2 ∧
    lower 15652 2 30 0 = 47 ∧
    pair 0 2 0 139116231 1631955187 23 = (0,1) ∧
    pair 0 2 0 139116231 1599316104 23 = (0,0) := by decide

end Dusk.TradeRounding
