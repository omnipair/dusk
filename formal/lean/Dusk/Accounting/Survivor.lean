import Dusk.Accounting.SettlementDomain

/-! Native terminal close after the loss waterfall. One vault was burned.
The remaining vault borrows the closed vault's target token. Reserve and
leg are in token atoms. The tolerance comparison is in normalized units. -/
namespace Dusk.Survivor

structure Leg where
  reserve : ℕ
  unit : ℕ
  supply : ℕ
  shares : ℕ
  borrowed : ℕ
  frozen : Bool

def Leg.claim (v : Leg) := v.reserve * v.unit * v.shares / v.supply

def Leg.limit (v : Leg) :=
  (v.reserve * v.unit + v.supply - 1) / v.supply + v.unit

def Leg.gap (v : Leg) :=
  (v.claim - v.borrowed * v.unit) + (v.borrowed * v.unit - v.claim)

def Leg.pending (v : Leg) : Bool :=
  decide (0 < v.supply ∧ 0 < v.shares ∧ v.frozen = false ∧ v.limit < v.gap)

theorem at_boundary (v : Leg) (h : v.gap = v.limit) : v.pending = false := by
  simp [Leg.pending, h]

theorem active_bounds (v : Leg) (hs : 0 < v.supply) (hv : 0 < v.shares)
    (ha : v.frozen = false) :
    v.pending = false ↔
      v.claim ≤ v.borrowed * v.unit + v.limit ∧ v.borrowed * v.unit ≤ v.claim + v.limit := by
  simp [Leg.pending, hs, hv, ha, Leg.gap]
  omega

/-- Old deficits stay on the wind-down path. A newly wiped side or a book
that still fails after the freeze calls for flash only if the pre-close
target cash covers the claim. The book check is an observed premise. -/
inductive Action where
  | keep | rebuild | flash
  deriving DecidableEq

def choose (oldWipe newWipe fits pending : Bool) (cash claim : ℕ) : Action :=
  if oldWipe then .keep
  else if newWipe || !fits then
    if claim ≤ cash then .flash else .keep
  else if pending then .rebuild else .keep

theorem flash_iff (w z ok p : Bool) (c t : ℕ) :
    choose w z ok p c t = .flash ↔
      w = false ∧ (z = true ∨ ok = false) ∧ t ≤ c := by
  cases w <;> cases z <;> cases ok <;> cases p <;> by_cases h : t ≤ c <;> simp [choose, h]

theorem rebuild_iff (w z ok p : Bool) (c t : ℕ) :
    choose w z ok p c t = .rebuild ↔
      w = false ∧ z = false ∧ ok = true ∧ p = true := by
  cases w <;> cases z <;> cases ok <;> cases p <;> by_cases h : t ≤ c <;> simp [choose, h]

/-- Cross multiplication characterizes enough cash for the floored claim. -/
theorem flash_cash (reserve burned supply cash : ℕ) (hs : 0 < supply) :
    reserve * burned / supply ≤ cash ↔ reserve * burned < (cash + 1) * supply := by
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hs]

/-- Burning the closed vault's shares then replacing the survivor's shares
cannot dilute ordinary ownership when the same delta hits the two supplies. -/
theorem ordinary_preserved (supply closed survivor minted burned : ℕ)
    (h : closed + survivor ≤ supply) (hb : burned ≤ survivor) :
    supply - closed - burned + minted - (survivor - burned + minted) =
      supply - closed - survivor := by
  omega

/-- A successful native close must retire its vault. Rebuilding also
clears the active survivor's exemption and bucket anchor and consumes the
residual. A flash refusal has no committed post-state. -/
def expected (oldWipe newWipe fits : Bool) (cash reserve closed supply : ℕ)
    (v : Leg) (exempt anchor : ℕ) : List ℕ :=
  let claim := reserve * closed / supply
  let p := !oldWipe && !newWipe && fits && v.pending
  match choose oldWipe newWipe fits p cash claim with
  | .flash => [2, 0, claim, 0, 0, 0, 0, 0]
  | .rebuild => [1, 1, claim, supply - closed - v.shares, 0, 0, 1, 0]
  | .keep => [0, 0, claim, supply - closed - v.shares, exempt, anchor, 1, 0]

end Dusk.Survivor
