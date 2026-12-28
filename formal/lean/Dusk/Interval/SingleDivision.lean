import Dusk.Interval.Ops
import Dusk.Arithmetic.LimbWide

/-! Q56 interval endpoints from a single quotient and nonzero-remainder bit.
The small power-of-two branch is given its shift and mask semantics as natural
division and modulus. Widening uses the actual limb model. -/
namespace Dusk.Interval

def oneDivision (a b d : ℕ) : Res (ℕ × ℕ) :=
  if d = 0 then .err
  else if a * b < 2^128 then
    if d = 2^56 then .ok (a*b / 2^56, a*b % 2^56)
    else Limb.divRemNative (a*b) d
  else Limb.mulDivRem a b d

theorem division_eq {a b d : ℕ} (ha : a < 2^128) (hb : b < 2^128) (hd : d < 2^128) :
    oneDivision a b d = if d = 0 then .err else exactQuotient (a*b) d := by
  unfold oneDivision
  split
  · rfl
  have hpos : 0 < d := by omega
  split
  · rename_i small
    have hfit : a*b / d < 2^128 := lt_of_le_of_lt (Nat.div_le_self _ _) small
    unfold exactQuotient
    rw [ite_eq_left hfit]
    split
    · rename_i pow
      rw [pow]
    · exact Limb.divRemNative_eq small hpos hd
  · exact Limb.mulDivRem_eq ha hb hpos hd

def fromParts (q r : ℕ) : Option Interval :=
  let hi := q + if r = 0 then 0 else 1
  if hi < 2^128 ∧ q < 2^127 ∧ hi < 2^127 then some ⟨q,hi⟩ else none

def singleRatio (n d : ℕ) : Option Interval :=
  match oneDivision n (2^56) d with
  | .ok (q,r) => fromParts q r
  | _ => none

/-- Both the rejection boundary and the two actual endpoints. Narrowing
to i128 happens before applying the sign, even at the negative limit. -/
theorem singleRatio_eq {n d : ℕ} (hn : n < 2^128) (hd : d < 2^128) :
    singleRatio n d =
      if 0 < d ∧ cdiv (n*2^56) d < 2^127 then
        some ⟨(n*2^56 / d : ℕ), cdiv (n*2^56) d⟩ else none := by
  unfold singleRatio
  rw [division_eq hn (by norm_num) hd]
  unfold exactQuotient
  by_cases hz : d = 0
  · simp [hz]
  rw [ite_eq_right hz]
  have le : n * 2^56 / d ≤ cdiv (n * 2^56) d := Nat.le_add_right _ _
  by_cases fits : n * 2^56 / d < 2^128
  · rw [ite_eq_left fits]
    change (if cdiv (n*2^56) d < 2^128 ∧ n*2^56/d < 2^127 ∧ cdiv (n*2^56) d < 2^127
      then some (⟨(n*2^56 / d : ℕ), cdiv (n*2^56) d⟩ : Interval) else none) = _
    have eq : (cdiv (n*2^56) d < 2^128 ∧ n*2^56/d < 2^127 ∧ cdiv (n*2^56) d < 2^127) =
        (0 < d ∧ cdiv (n*2^56) d < 2^127) := by apply propext; omega
    simp only [eq]
  · rw [ite_eq_right fits, ite_eq_right (show ¬(0 < d ∧ cdiv (n*2^56) d < 2^127) by omega)]

theorem singleRatio_has {n d : ℕ} {i : Interval} (hn : n < 2^128) (hd : d < 2^128)
    (h : singleRatio n d = some i) : i.Has ((n : ℝ) / d) := by
  rw [singleRatio_eq hn hd] at h
  split at h
  · rename_i valid
    cases h
    have bound := cdiv_bound (p := n * 2^56) valid.1
    have e : ((n * 2^56 : ℕ) : ℝ) / d = (n : ℝ) / d * 2^56 := by push_cast; ring
    rw [e] at bound
    simp only [Has, Int.cast_natCast]
    exact bound
  · contradiction

/-- Sign-dependent endpoint selection after one division, for the in-range
branch of rounded_ratio. The magnitude of a negative lower endpoint rounds up. -/
def selectMagnitude (q r : ℕ) (up negative : Bool) :=
  q + if (up ^^ negative) && (r != 0) then 1 else 0

theorem selectMagnitude_eq (p d : ℕ) (up negative : Bool) :
    selectMagnitude (p/d) (p%d) up negative =
      if up ^^ negative then cdiv p d else p/d := by
  cases up <;> cases negative <;> by_cases h : p % d = 0 <;> simp [selectMagnitude,cdiv,h]

end Dusk.Interval
