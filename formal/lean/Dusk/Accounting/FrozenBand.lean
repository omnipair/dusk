import Dusk.Arithmetic.MulDiv

namespace Dusk.FrozenBand

/-- Rust accepts an overflowing final multiplication in the lower price check.
    Its threshold fits in u128, so overflow implies the inequality. -/
def lower (p : ℕ) : Prop :=
  (if p * 10100 < 2 ^ 128 then 10 ^ 18 * 10000 ≤ p * 10100 else True)

theorem lower_iff (p : ℕ) : lower p ↔ 10 ^ 18 * 10000 ≤ p * 10100 := by
  unfold lower
  split
  · exact Iff.rfl
  next h =>
    exact iff_of_true trivial (le_trans (by decide : 10 ^ 18 * 10000 ≤ (2 ^ 128 : ℕ)) (le_of_not_gt h))

def pair (sym own other : ℕ) : Prop :=
  0 < sym ∧ 0 < own ∧ 0 < other ∧
  ∃ limit p, mulDiv own 10100 10000 = .ok limit ∧ sym ≤ limit ∧
    mulDiv sym other (10 ^ 18) = .ok p ∧ lower p

/-- Exact admission, including the two checked quotient limits and the
    integer ceiling implicit in the reciprocal-side comparison. -/
def allowed (sym own other : ℕ) : Prop :=
  0 < sym ∧ 0 < own ∧ 0 < other ∧
  own * 10100 / 10000 < 2 ^ 128 ∧ sym * 10000 ≤ own * 10100 ∧
  sym * other / 10 ^ 18 < 2 ^ 128 ∧
  cdiv (10 ^ 18 * 10000) 10100 * 10 ^ 18 ≤ sym * other

theorem pair_iff (sym own other : ℕ) (ho : other < 2 ^ 128) :
    pair sym own other ↔ allowed sym own other := by
  unfold pair allowed
  rw [mulDiv_eq (n := 10100) (by decide) (by decide) (by decide),
      mulDiv_eq ho (by decide) (by decide)]
  have eq : lower (sym * other / 10 ^ 18) ↔
      cdiv (10 ^ 18 * 10000) 10100 * 10 ^ 18 ≤ sym * other := by
    rw [lower_iff, ← Nat.le_div_iff_mul_le (by decide : 0 < 10 ^ 18), cdiv_le_iff (by decide)]
  have top : sym ≤ own * 10100 / 10000 ↔ sym * 10000 ≤ own * 10100 :=
    Nat.le_div_iff_mul_le (by decide)
  constructor
  · rintro ⟨hs,h1,h2,limit,p,hlim,hlt,hp,hlo⟩
    split at hlim
    next a =>
      split at hp
      next b =>
        cases hlim
        cases hp
        exact ⟨hs,h1,h2,a,top.mp hlt,b,eq.mp hlo⟩
      next => contradiction
    next => contradiction
  · rintro ⟨hs,h1,h2,a,hlt,b,hlo⟩
    rw [ite_eq_left a, ite_eq_left b]
    exact ⟨hs,h1,h2,_,_,rfl,top.mpr hlt,rfl,eq.mpr hlo⟩

def accepts (quote : Bool) (baseSym quoteSym baseDir quoteDir : ℕ) : Prop :=
  pair baseSym baseDir quoteDir ∧ (quote = true → pair quoteSym quoteDir baseDir)

theorem accepts_iff (quote : Bool) (baseSym quoteSym baseDir quoteDir : ℕ)
    (hb : baseDir < 2 ^ 128) (hq : quoteDir < 2 ^ 128) :
    accepts quote baseSym quoteSym baseDir quoteDir ↔
      allowed baseSym baseDir quoteDir ∧ (quote = true → allowed quoteSym quoteDir baseDir) := by
  unfold accepts
  rw [pair_iff _ _ _ hq, pair_iff _ _ _ hb]

end Dusk.FrozenBand
