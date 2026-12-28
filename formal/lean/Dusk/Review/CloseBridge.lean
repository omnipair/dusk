import Dusk.Accounting.SettlementComposition
import Dusk.Curve.Reference

/-! The comparison begins at supplied geometry, risk, share counts and
the result of reading the ordinary book. Executing the account handlers
and proving that the reconstruction emits these inputs remain separate. -/
namespace Dusk.CloseReview
open Native ExecutionBounds SettlementComposition

/-- Native, frozen, initialized branch on a live curve. Derive both shifted
balances from the selected region at the EMA and the recorded priced point.
Shift is checked before multiplying by the vault's share count. -/
theorem frozen_native {g : Geometry} {p i x y sx sy px py h s a b : ℕ}
    (hi : g.regionAt p = some i) (hg : g.pointAt p = some (sx,sy))
    (ok : flashPair true false true x y sx sy px py h s = some (a,b)) :
    let r := Nat.sqrt (p * sqrtScale)
    let X := (g.active.getD i 0 * sqrtScale / r : ℕ)
    let Y := (g.active.getD i 0 * r / sqrtScale : ℕ)
    0 < r ∧
    (sx:ℤ) = X + (g.claim i).1 ∧ (sy:ℤ) = Y + (g.claim i).2 ∧
    (a*s ≤ (x+sx-px)*h ∧ (x+sx-px)*h < (a+1)*s) ∧
    (b*s ≤ (y+sy-py)*h ∧ (y+sy-py)*h < (b+1)*s) := by
  obtain ⟨r,u,v⟩ := Geometry.pointAt_eq hi hg
  exact ⟨r,u,v,flash_pair_bounds ok⟩

/-- Zero is a valid ordinary book coordinate. A negative coordinate makes
the checked offset subtraction fail. Checked u128 addition is modeled too. -/
def validBook (x y : ℕ) (bx by0 : ℤ) : Bool :=
  decide (0 ≤ (x:ℤ)+bx ∧ (x:ℤ)+bx < 2^128 ∧ 0 ≤ (y:ℤ)+by0 ∧ (y:ℤ)+by0 < 2^128)

/-- On a successful integrated state read, checked book arithmetic selects
the settlement branch. Native spot lies between the two combined marks. -/
theorem close_preserves {g : Geometry} {x y atom pay total gross : ℕ}
    {base : Bool} {most least : Option ℕ} {c : Exit.Claim} {own borrowed S low high native : ℕ}
    (bookX bookY : ℕ) (ox oy : ℤ)
    (hS : 0 < S) (hl : 0 < low) (hn : 0 < native)
    (ha : 0 < atom) (ht : 0 < total)
    (h1 : c.own * total ≤ c.burned * own) (h2 : c.borrowed * total ≤ c.burned * borrowed)
    (ok : (if validBook bookX bookY ox oy then
       Exit.settleMark S (min low native) (max high native) base atom pay c
       else Exit.settle g x y base atom pay most least c) = some gross) :
    let P : ℚ := (native:ℚ)/S
    ∃ x' y' : ℕ, (x' = x ∧ y' = y ∨ (validBook bookX bookY ox oy = false ∧ Native.Quoted g x y x' y')) ∧
      ((total:ℚ) - c.burned) / total * Exit.worth base P 1 (own * atom) (borrowed * pay) +
        (P * x' + 1 * (y':ℚ) - (P * x + 1 * (y:ℚ))) ≤
          Exit.worth base P 1 ((own - gross) * atom) ((borrowed - c.repaid) * pay) := by
  intro P
  have hr : P*S = native := div_mul_cancel₀ _ (by positivity)
  have lo : ((min low native:ℕ):ℚ) ≤ P*S := by rw [hr]; exact_mod_cast min_le_right low native
  have hi : P*S ≤ ((max high native:ℕ):ℚ) := by rw [hr]; exact_mod_cast le_max_right high native
  exact settle_either (validBook bookX bookY ox oy) hS (lt_min hl hn) lo hi ha ht h1 h2 ok

/-- A one-share change moves the floored value by at most the ceiling
of one share's value. No exact divisibility is required. -/
theorem tick {m n r s : ℕ} (hs : 0 < s) (h : m ≤ n + 1) :
    m*r/s ≤ n*r/s + cdiv r s := by
  apply Nat.le_of_lt_succ
  rw [Nat.div_lt_iff_lt_mul hs]
  have a := Nat.mul_le_mul_right r h
  rw [Nat.add_mul, Nat.one_mul] at a
  have b := (Ownership.floor_bounds (n*r) hs).2
  have c := (Ownership.ceil_bounds r hs).1
  rw [Nat.succ_mul, Nat.add_mul]
  omega

/-- If the share and debt-share counts are each at most one tick from
a common balanced pair, the raw tolerance follows from the two valuations.
Both final raw values must be representable for the saturated bound. -/
theorem raw {reserve supply index h h0 k k0 : ℕ} (hs : 0 < supply)
    (h1 : h ≤ h0 + 1) (h2 : h0 ≤ h + 1) (k1 : k ≤ k0 + 1) (k2 : k0 ≤ k + 1)
    (balance : h0*reserve/supply = k0*index/(10^9))
    (ch : h*reserve/supply < 2^64) (db : k*index/(10^9) < 2^64) :
    (((h*reserve/supply:ℕ):ℤ) - ((k*index/(10^9):ℕ):ℤ)).natAbs ≤
        ShareMove.allowance reserve supply index := by
  have a := tick (r := reserve) hs h1
  have b := tick (r := reserve) hs h2
  have c := tick (r := index) (by norm_num : 0 < (10:ℕ)^9) k1
  have e := tick (r := index) (by norm_num : 0 < (10:ℕ)^9) k2
  have natGap (a b : ℕ) :
      ((a:ℤ) - (b:ℤ)).natAbs = (a-b)+(b-a) := by
    rcases le_total b a with ba | ab
    · rw [← Int.ofNat_sub ba, Int.natAbs_natCast, Nat.sub_eq_zero_of_le ba, add_zero]
    · rw [← Int.natAbs_neg, neg_sub, ← Int.ofNat_sub ab, Int.natAbs_natCast,
        Nat.sub_eq_zero_of_le ab, zero_add]
  rw [ShareMove.allowance_eq, max_eq_left hs, natGap]
  rcases le_total (h*reserve/supply) (k*index/10^9) with ab | ba
  · rw [Nat.sub_eq_zero_of_le ab, zero_add]
    apply le_min
    · exact (Nat.sub_le _ _).trans (Nat.le_sub_one_of_lt db)
    · rw [Nat.sub_le_iff_le_add]
      omega
  · rw [Nat.sub_eq_zero_of_le ba, add_zero]
    apply le_min
    · exact (Nat.sub_le _ _).trans (Nat.le_sub_one_of_lt ch)
    · rw [Nat.sub_le_iff_le_add]
      omega

theorem suppressed {reserve supply index h h0 k k0 : ℕ} (hs : 0 < supply)
    (h1 : h ≤ h0 + 1) (h2 : h0 ≤ h + 1) (k1 : k ≤ k0 + 1) (k2 : k0 ≤ k + 1)
    (balance : h0*reserve/supply = k0*index/(10^9))
    (ch : h*reserve/supply < 2^64) (db : k*index/(10^9) < 2^64)
    (delta : ℤ) (unit other n d navAmount extra : ℕ) (hd : 0 < d) :
    let claim := h*reserve/supply
    let debt := k*index/(10^9)
    VaultRounding.recognize delta ((↑(claim*other*n/d):ℤ) - ↑(debt*other*n/d))
      navAmount extra (VaultRounding.tolerance reserve supply index unit other n d) = 0 :=
  allowance_recognized (claim := h*reserve/supply) (debt := k*index/(10^9)) hd
    (raw hs h1 h2 k1 k2 balance ch db)
end Dusk.CloseReview
