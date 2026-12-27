import Dusk.Curve.Backing

/-!
# The backing theorems on one pool

The shape is the README's example: amplification 4, a core of 1% and a shoulder of 4%, centered
on a price of one. The pool holds a million whole tokens of each side, in units of `10^-12`.
Someone sells 1,000 tokens and buys back with everything they got. The program keeps its curve after the
first swap and fits a new one after the second. Lean's kernel runs the program's model of both swaps, which
shows that the theorems' hypotheses can be met, and evaluates the bounds.
-/

namespace Dusk

deriving instance DecidableEq for Res

namespace Native

deriving instance DecidableEq for Frame, Geometry, Curve

namespace Example

def shape : Parameters := ⟨4 * 10 ^ 9, 100, 400⟩
def center : ℕ := 10 ^ 18

/-- The curve the program fits to given reserves. -/
def fit (x y : ℕ) : Curve := (rebuild shape center x y).getD ⟨shape.frame center, 0, 0, .cpmm 0⟩

/-- The pool before, between and after the two swaps. -/
def s : ℕ → State
  | 0 => ⟨1000000000000000000, 1000000000000000000, fit (10 ^ 18) (10 ^ 18), 0, 0⟩
  | 1 => ⟨1001000000000000000, 999000249937515454, fit (10 ^ 18) (10 ^ 18), 1, 0⟩
  | _ => ⟨1000000000000000001, 1000000000000000000, fit 1000000000000000001 1000000000000000000, 0, 1⟩

theorem scales : (s 0).curve.scale = 4000000002688250097 ∧ (s 2).curve.scale = 4000000002688250099 := by
  decide +kernel

/-- Both swaps are quotes of the program on the first curve. -/
theorem sale : Quoted (s 0).curve.geometry (s 0).base (s 0).quote (s 1).base (s 1).quote := by
  refine ⟨10 ^ 15, ⟨1001000000000000000, 999000249937515454, 0, 999750062484546⟩, .inl ⟨.inl ?_, ?_, ?_⟩⟩ <;>
    decide +kernel

theorem purchase : Quoted (s 1).curve.geometry (s 1).base (s 1).quote (s 2).base (s 2).quote := by
  refine ⟨999750062484546, ⟨1000000000000000000, 1000000000000000001, 0, 999999999999999⟩,
    .inr ⟨.inl ?_, ?_, ?_⟩⟩ <;> decide +kernel

theorem history : History shape center 0 2 s where
  start := by decide +kernel
  fresh := ⟨rfl, rfl⟩
  step i hi := by
    have h : i = 0 ∨ i = 1 := by omega
    rcases h with rfl | rfl
    · exact .inl ⟨⟨_, _, sale, by rw [sub_zero, one_mul], by rw [sub_zero, one_mul]⟩, rfl, rfl, rfl⟩
    · exact .inr ⟨⟨_, _, _, _, _, _, purchase, .none, by rw [sub_zero, one_mul], by rw [sub_zero, one_mul],
        by decide +kernel, by rw [sub_zero, one_mul], by rw [sub_zero, one_mul]⟩, rfl, rfl⟩

theorem frame_eq : shape.frame center =
    ⟨995037190320968370, 1004987562000000000, 975900073516113978, 1024695076000000000, 761059232, true⟩ := by
  decide +kernel

/-- A swap costs the pool at most 116 quote units per unit of the square-root price. A token with six decimals
has `10^6` units in its smallest amount. -/
theorem swapLoss_le : (shape.frame center).swapLoss 1 ≤ 116 := by
  rw [frame_eq]
  norm_num [Frame.swapLoss, Frame.errors, Frame.baseError, Frame.quoteError, Frame.lower, Frame.upper, sqrtScale]

/-- A fit costs at most 471 units of a scale of `5 · 10^18`. -/
theorem fitLoss_le : (shape.frame center).fitLoss 1 (5 * 10 ^ 18) ≤ 471 := by
  rw [frame_eq]
  norm_num [Frame.fitLoss, Frame.claims, claimLoss, Frame.claimError, Frame.errors, Frame.baseError,
    Frame.quoteError, Frame.lower, Frame.upper, Frame.tailShare, Frame.sigma, sqrtScale, shapeScale, shareScale]

/-- Nothing gets lost at the settlement in this pool. -/
theorem settledLoss_eq (S : ℚ) : (shape.frame center).settledLoss 1 0 S = (shape.frame center).swapLoss 1 := by
  unfold Frame.settledLoss; ring

/-- The pool of the example is large enough for a million swaps on one curve. -/
theorem deep : (shape.frame center).Deep 1 (10 ^ 18)
    ((shape.frame center).claims (5 * 10 ^ 18) +
      (10 ^ 6 : ℕ) * (shape.frame center).settledLoss 1 0 (5 * 10 ^ 18)) := by
  rw [settledLoss_eq, frame_eq]
  norm_num [Frame.Deep, Frame.swapLoss, Frame.claims, claimLoss, Frame.claimError, Frame.errors, Frame.baseError,
    Frame.quoteError, Frame.lower, Frame.upper, Frame.tailShare, Frame.sigma, sqrtScale, shapeScale, shareScale]

theorem within : History.Within shape center 2 s (10 ^ 6) 1 0 (10 ^ 18) (5 * 10 ^ 18) where
  low i hi := by
    have : ∀ i ≤ 2, 10 ^ 18 ≤ (s i).curve.scale := by decide +kernel
    exact_mod_cast this i hi
  high i hi := by
    have : ∀ i ≤ 2, (s i).curve.scale ≤ 5 * 10 ^ 18 := by decide +kernel
    exact_mod_cast this i hi
  age i hi := by
    have : ∀ i < 2, (s i).age < 10 ^ 6 := by decide +kernel
    exact this i hi
  deep := deep

/-- The scale after the two swaps and the fit, from the theorem. -/
example : ((s 0).curve.scale : ℚ) ≤ (s 2).curve.scale + 957 := by
  have h := history.scale_kept within (by decide) le_rfl zero_le_one
  have h1 := swapLoss_le
  have h2 := fitLoss_le
  have h3 : (shape.frame center).swapLoss 1 / (2 * (shape.frame center).tailShare) ≤ 243 := by
    have e : (shape.frame center).tailShare = 238940768 / 1000000000 := by
      rw [frame_eq]; norm_num [Frame.tailShare, Frame.sigma, shareScale]
    rw [e, div_le_iff₀ (by norm_num)]
    linarith
  unfold Frame.loss at h
  rw [settledLoss_eq] at h
  rw [show (s 2).fits = 1 from rfl] at h
  push_cast at h
  generalize (shape.frame center).swapLoss 1 / (2 * (shape.frame center).tailShare) = w at h h3
  linarith

/-- And the value of the reserves after the first swap, at the pool's own price. -/
example : ∃ q : ℚ, 0 < q ∧
    ((s 0).quote : ℚ) + q ^ 2 * (s 0).base ≤ (s 1).quote + q ^ 2 * (s 1).base + 117 * q := by
  have hfit : (shape.frame center).fitLoss 1 (s 0).curve.scale ≤ 471 := by
    rw [scales.1, frame_eq]
    norm_num [Frame.fitLoss, Frame.claims, claimLoss, Frame.claimError, Frame.errors, Frame.baseError,
      Frame.quoteError, Frame.lower, Frame.upper, Frame.tailShare, Frame.sigma, sqrtScale, shapeScale, shareScale]
  obtain ⟨K, hK⟩ := rebuild_rounds (by decide) history.start
  have h0 := hK.fitLoss_ge (δ := 1) one_pos (Nat.cast_nonneg (s 0).curve.scale)
  have h1 := hK.claims_nonneg (Nat.cast_nonneg (s 0).curve.scale)
  have h2 := hK.two_le
  have h3 := hK.swapLoss_pos (δ := 1) one_pos
  have h4 := hK.claims_nonneg (show (0 : ℚ) ≤ 5 * 10 ^ 18 by norm_num)
  have h5 : 10 ≤ (shape.frame center).swapLoss 1 := by unfold Frame.swapLoss; linarith
  obtain ⟨q, hq, h, -⟩ := Quoted.value_kept (F := 10 ^ 18) (δ := 1) (e := 0) history.start history.start
    (by decide) sale
    (by rw [sub_self, abs_zero]) (within.low 0 (by norm_num)) (within.low 0 (by norm_num))
    (hK.deep_mono deep le_rfl (by rw [settledLoss_eq]; push_cast; linarith) (by linarith))
  refine ⟨q, hq, h.trans ?_⟩
  have := mul_le_mul_of_nonneg_right (show (shape.frame center).swapLoss 1 + 1 / 11 ≤ 117 by
    linarith [swapLoss_le]) hq.le
  linarith

end Example

end Native

end Dusk
