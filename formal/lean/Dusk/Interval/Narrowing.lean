import Dusk.Interval.SingleDivision

namespace Dusk.Interval

/-- Branch selection, including the checked product and Q56 mask. We keep the
    exact remainder until the caller tests it for zero. -/
def branchDivision (a b d : ℕ) : Res (ℕ × ℕ) :=
  if d = 0 then .err else
  Limb.checkedProduct a b >>= fun product =>
    match product with
    | none => Limb.mulDivRem a b d
    | some p =>
      if d = 2^56 then .ok (p >>> 56, p &&& (2^56 - 1))
      else Limb.divRemNative p d

theorem branchDivision_eq {a b d : ℕ} (ha : a < 2^128) (hb : b < 2^128) :
    branchDivision a b d = oneDivision a b d := by
  unfold branchDivision oneDivision
  rw [Limb.checkedProduct_eq ha hb, Res.ok_bind]
  by_cases fit : a * b < 2 ^ 128
  · rw [ite_eq_left fit, ite_eq_left fit]
    simp only [Nat.shiftRight_eq_div_pow, Nat.and_two_pow_sub_one_eq_mod]
  · rw [ite_eq_right fit, ite_eq_right fit]

/-- Exact floor for the older reciprocal-based wide helper, including the
    branch where its quotient fails the final u128 check. -/
theorem reciprocal_floor (a d : ℕ) (hd : 0 < d) :
    let seed := a * ((2 ^ 128 - 1) / d) / 2 ^ 72
    seed + (a * 2 ^ 56 - seed * d) / d = a * 2 ^ 56 / d := by
  intro seed
  have hs : seed * d ≤ a * 2 ^ 56 := by
    apply Nat.le_of_mul_le_mul_right _ (by decide : 0 < 2 ^ 72)
    calc
      seed * d * 2 ^ 72 = seed * 2 ^ 72 * d := by ring
      _ ≤ a * ((2 ^ 128 - 1) / d) * d := Nat.mul_le_mul_right d (Nat.div_mul_le_self _ _)
      _ = a * ((2 ^ 128 - 1) / d * d) := Nat.mul_assoc _ _ _
      _ ≤ a * 2 ^ 128 := Nat.mul_le_mul_left a ((Nat.div_mul_le_self _ _).trans (by decide))
      _ = a * 2 ^ 56 * 2 ^ 72 := by rw [mul_assoc, ← pow_add]
  conv_rhs => rw [← Nat.sub_add_cancel hs, Nat.add_mul_div_right _ _ hd]
  exact add_comm _ _

theorem wide_fits (a b d : ℕ) (up : Bool) (hd : 0 < d) :
    (unsignedRatioWide a b d up).isSome = decide (a*b/d < 2^128) := by
  unfold unsignedRatioWide
  dsimp only
  by_cases h : d = 2^56
  · subst d
    rw [ite_eq_left rfl]
    split <;> simp_all
  rw [ite_eq_right h]
  by_cases hb : b = 2^56
  · subst b
    rw [ite_eq_left rfl, reciprocal_floor _ _ hd]
    split <;> simp_all
  rw [ite_eq_right hb]
  split <;> simp_all

theorem unsigned_spec (a b d : ℕ) (up : Bool) :
    unsignedRatio a b d up =
      if 0 < d ∧ a*b/d < 2^128 then some (if up then cdiv (a*b) d else a*b/d) else none := by
  have fits : (unsignedRatio a b d up).isSome = decide (0 < d ∧ a*b/d < 2^128) := by
    unfold unsignedRatio
    split
    next hz => simp [hz]
    next hz =>
      have hd : 0 < d := Nat.pos_of_ne_zero hz
      split
      next small =>
        have hq := lt_of_le_of_lt (Nat.div_le_self (a*b) d) small
        simp only [Option.isSome_some, hd, hq, and_self, decide_true]
      next =>
        rw [wide_fits a b d up hd]
        simp only [hd, true_and]
  cases hs : unsignedRatio a b d up with
  | none =>
    rw [hs] at fits
    rw [ite_eq_right (of_decide_eq_false fits.symm)]
  | some q =>
    rw [hs] at fits
    rw [ite_eq_left (of_decide_eq_true fits.symm), (unsignedRatio_eq hs).2]

def signedOne (a b d : ℤ) (up : Bool) : Option ℤ :=
  let neg := decide (a < 0) ^^ decide (b < 0) ^^ decide (d < 0)
  match branchDivision a.natAbs b.natAbs d.natAbs with
  | .ok (q,r) =>
    let m := selectMagnitude q r up neg
    if m < 2^128 ∧ m < 2^127 then some (if neg then -(m : ℤ) else m) else none
  | _ => none

/-- Every old signed caller can be reused after imposing the Rust narrow
    check. Even negative 2^127 in magnitude fails before negation. -/
theorem signedOne_eq {a b d : ℤ} (up : Bool) (ha : a.natAbs < 2^128)
    (hb : b.natAbs < 2^128) (hd : d.natAbs < 2^128) :
    signedOne a b d up = (roundedRatio a b d up).bind
      (fun x => if x.natAbs < 2^127 then some x else none) := by
  unfold signedOne roundedRatio
  dsimp only
  rw [branchDivision_eq ha hb, division_eq ha hb hd, unsigned_spec]
  by_cases hz : d.natAbs = 0
  · simp [hz]
  have hp : 0 < d.natAbs := Nat.pos_of_ne_zero hz
  rw [ite_eq_right hz]
  unfold exactQuotient
  by_cases hq : a.natAbs * b.natAbs / d.natAbs < 2^128
  · rw [ite_eq_left hq, ite_eq_left ⟨hp,hq⟩]
    simp only [selectMagnitude_eq, Option.map_some, Option.bind_some]
    generalize (decide (a < 0) ^^ decide (b < 0) ^^ decide (d < 0)) = neg
    generalize (if (up ^^ neg) = true then cdiv (a.natAbs * b.natAbs) d.natAbs else
      a.natAbs * b.natAbs / d.natAbs) = mag
    have e : (mag < 2^128 ∧ mag < 2^127) ↔ mag < 2^127 := by omega
    cases neg <;> simp only [Bool.false_eq_true, ↓reduceIte, Int.natAbs_neg, Int.natAbs_natCast, e]
  · rw [ite_eq_right hq, ite_eq_right (fun h => hq h.2)]
    rfl

theorem signedOne_bound {a b d x : ℤ} {up : Bool} (ha : a.natAbs < 2^128)
    (hb : b.natAbs < 2^128) (hd : d.natAbs < 2^128) (hx : signedOne a b d up = some x) :
    x.natAbs < 2^127 ∧ d ≠ 0 ∧
      if up then (a : ℝ) * b / d ≤ x else (x : ℝ) ≤ (a : ℝ) * b / d := by
  rw [signedOne_eq up ha hb hd, Option.bind_eq_some_iff] at hx
  obtain ⟨y,hy,he⟩ := hx
  split at he
  next h => cases he; exact ⟨h, roundedRatio_bound hy⟩
  next => contradiction

def joinEnds (lower upper : Option ℕ) : Option Interval := do
  let lo ← lower
  let hi ← upper
  return ⟨lo,hi⟩

theorem joined_iff (q c d : ℕ) (hle : q ≤ c) :
    (if 0 < d ∧ c < 2^127 then some (⟨q,c⟩ : Interval) else none) =
      narrowEnds (joinEnds (if 0 < d ∧ q < 2^128 then some q else none)
        (if 0 < d ∧ q < 2^128 then some c else none)) := by
  by_cases f : 0 < d ∧ q < 2^128
  · have e : (0 < d ∧ c < 2^127) ↔ (q < 2^127 ∧ c < 2^127) := by omega
    rw [ite_eq_left f, ite_eq_left f]
    change _ = narrowEnds (some ⟨q,c⟩)
    simp only [narrowEnds, Option.bind_some, Int.natAbs_natCast, e]
  · have e : ¬(0 < d ∧ c < 2^127) := by omega
    rw [ite_eq_right e, ite_eq_right f]
    rfl

/-- Equality to the two-call model with both signed endpoint checks. -/
theorem singleRatio_legacy {n d : ℕ} (hn : n < 2^128) (hd : d < 2^128) :
    singleRatio n d = narrowEnds (unsignedEndpoints n d) := by
  have hle : n * 2^56 / d ≤ cdiv (n * 2^56) d := Nat.le_add_right _ _
  have hlo := unsigned_spec n (2^56) d false
  have hhi := unsigned_spec n (2^56) d true
  exact (singleRatio_eq hn hd).trans ((joined_iff _ _ d hle).trans
    (congrArg narrowEnds (congrArg₂ joinEnds hlo hhi)).symm)

theorem singleRatio_checked {n d : ℕ} (hn : n < 2^128) (hd : d < 2^128) :
    singleRatio n d = ratio n d := singleRatio_legacy hn hd

end Dusk.Interval
