import Dusk.Interval.Narrowing

/-! Caller-level propagation. A signed conversion can reject even when the
legacy unsigned computation has a value. No projection to a default interval. -/
namespace Dusk.Interval

def fitEnd (v : ℤ) := if v.natAbs < 2^127 then some v else none

def ends (a b : Option ℤ) : Option Interval := do
  let lo ← a
  let hi ← b
  return ⟨lo,hi⟩

theorem ends_narrow (a b : Option ℤ) :
    ends (a.bind fitEnd) (b.bind fitEnd) = narrowEnds (ends a b) := by
  cases a <;> cases b <;> simp [ends,narrowEnds,fitEnd]
  split_ifs <;> first | rfl | tauto

def inputFits (i : Interval) := i.lo.natAbs < 2^128 ∧ i.hi.natAbs < 2^128

theorem neg_inputs {i : Interval} (hi : inputFits i) : inputFits i.neg := by
  simpa [inputFits, neg] using And.intro hi.2 hi.1

/-- Both the four sign-selected product branches and each of the four
    mixed corners use this same checked pair. -/
def checkedCorners (a b c d : ℤ) :=
  ends (signedOne a b one false) (signedOne c d one true)

theorem corners_narrow {a b c d : ℤ}
    (ha : a.natAbs < 2^128) (hb : b.natAbs < 2^128)
    (hc : c.natAbs < 2^128) (hd : d.natAbs < 2^128) :
    checkedCorners a b c d = narrowEnds (corners a b c d) := by
  have ho : one.natAbs < 2^128 := by decide
  unfold checkedCorners
  rw [signedOne_eq false ha hb ho, signedOne_eq true hc hd ho]
  exact ends_narrow _ _

def checkedPositive (i j : Interval) :=
  if 0 ≤ i.lo then
    ends (signedOne i.lo one j.hi false) (signedOne i.hi one j.lo true)
  else
    ends (signedOne i.lo one j.lo false)
      (signedOne i.hi one (if i.hi ≤ 0 then j.hi else j.lo) true)

theorem positive_narrow {i j : Interval} (hi : inputFits i) (hj : inputFits j) :
    checkedPositive i j = narrowEnds (divPositive i j) := by
  have ho : one.natAbs < 2^128 := by decide
  unfold checkedPositive divPositive
  split
  · rw [signedOne_eq false hi.1 ho hj.2, signedOne_eq true hi.2 ho hj.1]
    exact ends_narrow _ _
  · have endFits : (if i.hi ≤ 0 then j.hi else j.lo).natAbs < 2^128 := by
      split
      · exact hj.2
      · exact hj.1
    rw [signedOne_eq false hi.1 ho hj.1, signedOne_eq true hi.2 ho endFits]
    exact ends_narrow _ _

abbrev negOK (i : Interval) := i.lo ≠ -(2^127) ∧ i.hi ≠ -(2^127)

def checkedDiv (i j : Interval) : Option Interval :=
  if 0 < j.lo ∨ j.hi < 0 then
    if j.hi < 0 then
      if negOK i ∧ negOK j then checkedPositive i.neg j.neg else none
    else checkedPositive i j
  else none

theorem div_narrow {i j : Interval} (hi : inputFits i) (hj : inputFits j) :
    checkedDiv i j = if j.hi < 0 ∧ ¬(negOK i ∧ negOK j) then none
      else narrowEnds (div i j) := by
  by_cases neg : j.hi < 0
  · by_cases h : negOK i ∧ negOK j
    · have live : 0 < j.lo ∨ j.hi < 0 := Or.inr neg
      have ok : ¬(j.hi < 0 ∧ ¬(negOK i ∧ negOK j)) := fun bad => bad.2 h
      unfold checkedDiv div
      rw [ite_eq_right ok, ite_eq_left live, ite_eq_left neg, ite_eq_left h,
        ite_eq_left live, ite_eq_left neg, positive_narrow (neg_inputs hi) (neg_inputs hj)]
    · simp [checkedDiv,neg,h]
  · by_cases pos : 0 < j.lo
    · simp [checkedDiv,div,neg,pos,positive_narrow hi hj]
    · simp [checkedDiv,div,neg,pos,narrowEnds]

theorem div_checked_iff {i j k : Interval} (hi : inputFits i) (hj : inputFits j) :
    checkedDiv i j = some k ↔ (j.hi < 0 → negOK i ∧ negOK j) ∧
      div i j = some k ∧ k.lo.natAbs < 2^127 ∧ k.hi.natAbs < 2^127 := by
  rw [div_narrow hi hj]
  split <;> simp only [narrowed_some, reduceCtorEq] <;> tauto

theorem div_checked_has {i j k : Interval} {x y : ℝ}
    (hi : inputFits i) (hj : inputFits j) (hx : i.Has x) (hy : j.Has y)
    (ok : checkedDiv i j = some k) : k.Has (x / y) ∧ y ≠ 0 := by
  have old := ((div_checked_iff hi hj).mp ok).2.1
  exact ⟨div_has hx hy old, div_ne_zero hy old⟩

/-- Strengthened ratio equality lifts through any subsequent partial function.
A rejected endpoint short-circuits that continuation. -/
theorem ratio_caller {α : Type} {n d : ℕ} (hn : n < 2^128) (hd : d < 2^128)
    (next : Interval → Option α) (result : α) :
    (singleRatio n d).bind next = some result ↔
      ∃ i, ratio n d = some i ∧ i.lo.natAbs < 2^127 ∧ i.hi.natAbs < 2^127 ∧
        next i = some result := by
  rw [singleRatio_checked hn hd, Option.bind_eq_some_iff]
  constructor
  · rintro ⟨i, h, r⟩
    exact ⟨i, h, (narrowed_some.mp h).2.1, (narrowed_some.mp h).2.2, r⟩
  · rintro ⟨i, h, _, _, r⟩
    exact ⟨i, h, r⟩

end Dusk.Interval
