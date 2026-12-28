import Dusk.Accounting.Bucket
import Dusk.Accounting.ExecutionBounds
import Dusk.Accounting.Observed

/-! Deposit funding. The model starts at supplied geometry, book offsets,
raw units and EMA observations. The ordinary book addition is checked before
the retained frozen leg is included. The signed addition is checked before
subtracting the spot point. -/
namespace Dusk.ChargeReview

structure Leg where
  ordinary : ℕ
  offset : ℤ
  frozen : Bool
  retained : ℕ
  atEma : ℕ
  atSpot : ℕ

def book (l : Leg) : ℤ := l.ordinary + l.offset
def funded (l : Leg) : ℕ := if l.frozen then l.retained else 0
def owner (l : Leg) : ℕ := (book l).toNat + funded l
def exactLeg (l : Leg) : ℤ := l.atEma + book l + funded l - l.atSpot

def native (l : Leg) : Option ℕ :=
  if 0 ≤ book l ∧ book l < (2:ℤ)^128 ∧ owner l < 2^128 ∧
     l.atEma + owner l < 2^127 ∧ l.atSpot < 2^127 ∧
     l.atSpot ≤ l.atEma + owner l
  then some (l.atEma + owner l - l.atSpot) else none

theorem native_exact {l : Leg} {v : ℕ} (h : native l = some v) :
    exactLeg l = v ∧ v < 2^127 ∧ 0 ≤ book l ∧ 0 ≤ exactLeg l := by
  unfold native at h
  split at h
  · rename_i ok
    simp only [Option.some.injEq] at h
    unfold exactLeg
    unfold owner at ok h
    omega
  · contradiction

def pick {α : Type} (base : Bool) (x y : α) := if base then (x,y) else (y,x)

def selected (guided base : Bool) (p q : ℕ) (x y : Leg) : Option (ℕ × ℕ) :=
  if guided then
    let price := if base then p else q
    if 0 < price ∧ price < 2^128 then some (10^18,price) else none
  else do
    let a ← native x
    let b ← native y
    let pair := pick base a b
    if 0 < pair.1 then some pair else none

theorem guided_ok (base : Bool) (p q : ℕ) (x y : Leg) :
    let price := if base then p else q
    selected true base p q x y = some (10^18,price) ↔ 0 < price ∧ price < 2^128 := by
  simp [selected]

theorem native_ok {base : Bool} {p q t b : ℕ} {x y : Leg}
    (h : selected false base p q x y = some (t,b)) :
    0 < t ∧ t < 2^127 ∧ b < 2^127 ∧ pick base (exactLeg x) (exactLeg y) = ((t:ℤ),(b:ℤ)) := by
  cases hx : native x with
  | none => simp [selected,hx] at h
  | some a =>
    cases hy : native y with
    | none => simp [selected,hx,hy] at h
    | some z =>
      have hu := native_exact hx
      have hv := native_exact hy
      cases base <;> simp [selected, hx, hy, pick] at h <;>
        simp [pick,hu.1,hv.1] <;> omega

theorem valid {guided base : Bool} {p q t b : ℕ} {x y : Leg}
    (h : selected guided base p q x y = some (t,b)) :
    0 < t ∧ t < 2^128 ∧ b < 2^128 := by
  cases guided
  · have hz := native_ok h
    omega
  · simp [selected] at h
    split at h <;> simp_all <;> omega

/-- The bucket implementation skips zero. -/
def applyCharge (D limit elapsed f : ℕ) (s : Bucket.State) :=
  if f = 0 then some s else Bucket.borrow D limit elapsed f s

theorem accept (D limit elapsed f : ℕ) (s : Bucket.State) :
    (applyCharge D limit elapsed f s).isSome ↔ f ≤ Bucket.remaining D limit elapsed s := by
  unfold applyCharge
  by_cases h : f = 0
  · simp [h]
  rw [ite_eq_right h]
  exact Bucket.borrow_iff (by omega)

/-- On successful normalization, multiply-divide and conversion to a raw
atom count, the charge is exactly the rational floor, and the admission
test can be stated without rounded division. The limit is from before
the deposit, and the charge is from the selected basis afterwards. -/
theorem admission {guided base : Bool} {p q t b : ℕ} {x y : Leg}
    (sel : selected guided base p q x y = some (t,b))
    (a u v D limit elapsed : ℕ) (s : Bucket.State)
    (hv : 0 < v) (hfit : a*u*b/t < 2^128) :
    let f := Ownership.funding a u v t b
    mulDiv (a*u) b t = .ok (a*u*b/t) ∧
    f * (t*v) ≤ a*u*b ∧ a*u*b < (f+1)*(t*v) ∧
    ((applyCharge D limit elapsed f s).isSome ↔
      a*u*b < (Bucket.remaining D limit elapsed s + 1) * (t*v)) := by
  have ⟨ht,htop,hb⟩ := valid sel
  have h := Ownership.funding_bounds a u b ht hv
  refine ⟨by rw [mulDiv_eq hb ht htop, ite_eq_left hfit],h.1,h.2,?_⟩
  rw [accept]
  unfold Ownership.funding
  rw [Nat.div_div_eq_div_mul, ← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul (Nat.mul_pos ht hv)]

/-- The symmetric EMA used for a guided charge survives a same-slot
refresh even when the directional price changes. -/
theorem same_guided {s : Observed.Side}
    (h1 : s.average.1 ≠ 0) (h2 : s.directional.1 ≠ 0) (h3 : s.seen ≠ 0)
    (spot : ℤ) (a u v : ℕ) :
    Ownership.funding a u v (10^18) (s.refresh (10^9) (10^9) (10^9) spot).average.1.toNat =
    Ownership.funding a u v (10^18) s.average.1.toNat := by
  rw [(Observed.Side.refresh_same_slot (N := 10^9) h1 h2 h3 spot).1]
end Dusk.ChargeReview
