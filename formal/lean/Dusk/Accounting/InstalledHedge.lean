import Dusk.Accounting.EntryCheck
import Dusk.Accounting.VaultRounding

/-! Reconstruct at a single fixed mark after cash settlement.
The continuous proof is for the two active vaults and a positive static book.
A frozen holder participates only through the static shares. The discrete
proof bounds *value* at that mark. Indexed exposure and the pricing point
must still be checked against the resulting integer state. -/
namespace Dusk.InstalledHedge

/-- N static receipts own x outside the target vaults. E is one
vault's marked equity. The other vault funds q*x/N of this asset. -/
theorem matched_axis {N x E q : ℚ} (n : 0 < N) (hx : 0 < x)
    (e : 0 ≤ E) (hq : 0 ≤ q) :
    let b := N*E/x
    let supply := N+b+q
    let reserve := x+E+q*x/N
    b*reserve/supply = E ∧ q*reserve/supply = q*x/N ∧
    N*reserve/supply = x := by
  let b := N*E/x
  have pos : 0 < N+b+q := by unfold b; positivity
  change b * _ / (N+b+q) = _ ∧ q * _ / (N+b+q) = _ ∧ N * _ / (N+b+q) = _
  refine ⟨?_,?_,?_⟩ <;> rw [div_eq_iff pos.ne'] <;> unfold b <;> field_simp

/-- The same supply must serve both axes. An ideal matched reconstruction
returns each vault's target equity, offsets both borrowed claims, and
preserves the ordinary portfolio x,y in the model. -/
theorem joint {N x y E F : ℚ} (n : 0 < N) (hx : 0 < x) (hy : 0 < y)
    (e : 0 ≤ E) (f : 0 ≤ F) :
    let b := N*E/x
    let q := N*F/y
    let s := N+b+q
    let X := x+E+q*x/N
    let Y := y+F+b*y/N
    b*X/s = E ∧ b*Y/s = b*y/N ∧ q*Y/s = F ∧ q*X/s = q*x/N ∧
    N*X/s = x ∧ N*Y/s = y := by
  have a := matched_axis n hx e (show 0 ≤ N*F/y by positivity)
  have z := matched_axis n hy f (show 0 ≤ N*E/x by positivity)
  dsimp only at a z ⊢
  rw [add_right_comm N (N*F/y) (N*E/x)] at z
  exact ⟨a.1,z.2.1,z.1,a.2.1,a.2.2,z.2.2⟩

/-- Paying out the whole atoms of a conservative remainder leaves less
than one atom plus the error in the remainder calculation. The latter is
an independent obligation, not assumed zero for the implementation. -/
theorem dust_from_floor {exact lower unit err : ℚ} (u : 0 < unit)
    (lo : lower ≤ exact) (hi : exact ≤ lower + err) :
    let paid : ℚ := ⌊lower / unit⌋ * unit
    0 ≤ exact-paid ∧ exact-paid < unit+err := by
  have a := (le_div_iff₀ u).mp (Int.floor_le (lower / unit))
  have b := (div_lt_iff₀ u).mp (Int.lt_floor_add_one (lower / unit))
  dsimp only
  constructor <;> linarith

/-- A conservative mint or burn and credit can cost the updating holder
at most the part of its own remainder that belongs to other shareholders. -/
theorem shared_dust {frac own other : ℚ} (f : 0 ≤ frac) (g : frac ≤ 1)
    (d : own ≤ 1) (q : 0 ≤ other) :
    own - frac*(own+other) ≤ 1-frac := by
  linarith only [mul_nonneg f q, mul_nonneg (sub_nonneg.mpr g) (sub_nonneg.mpr d)]

/-- Across both legs, the ordinary shares' reserve claim is the outside
book plus the signed holder error and the two residuals at the same mark.
Here the other vault's borrowed leg is denominated in this target. -/
theorem outside_claim {reserve own peer otherDebt credit oldEquity gap mark loss : ℚ}
    (account : oldEquity = own + gap*mark + credit + loss) :
    reserve-own-peer =
      (reserve-otherDebt+credit-oldEquity) + loss + gap*mark - (peer-otherDebt) := by
  rw [account]
  ring

/-- Scale the borrowed-token gap by total shares. With the other leg
fixed at B shares (including ordinary holders) and a reserve of A before
synthetic principal, the numerator is affine in shares and principal. -/
theorem gap_numerator {h B A d : ℚ} (s : 0 < B+h) :
    (h*(A+d)/(B+h)-d)*(B+h) = h*A-d*B := by
  field_simp
  ring

/-- Fixing the peer turns the target into a linear equation. The candidate
solves the gap equation exactly before directed integer rounding. -/
theorem conditional_match {a b k v e : ℚ} (hk : 0 < k) (h : 0 < k*b-v*a) :
    let d := e*a/(k*b-v*a)
    let shares := (e + d*v)/k
    shares*a = d*b := by
  let d := e*a/(k*b-v*a)
  have net : d*(k*b-v*a) = e*a := div_mul_cancel₀ _ h.ne'
  change ((e+d*v)/k)*a = d*b
  rw [div_mul_eq_mul_div, div_eq_iff hk.ne']
  linarith only [net]

/-- For a monotone indexed debt, adjacent bracketing values suffice.
Any attainable amount is either at or below lo, or at or above hi. -/
theorem nearest_bracket {x lo hi d : ℚ} (lower : lo ≤ x) (upper : x ≤ hi)
    (outside : d ≤ lo ∨ hi ≤ d) :
    |(if hi-x < x-lo then hi else lo) - x| ≤ |d-x| := by
  rcases outside with l|r
  · rw [abs_of_nonpos (show d-x ≤ 0 by linarith)]
    split
    · rw [abs_of_nonneg (by linarith)]
      linarith
    · rw [abs_of_nonpos (by linarith)]
      linarith
  · rw [abs_of_nonneg (show 0 ≤ d-x by linarith)]
    split
    · rw [abs_of_nonneg (by linarith)]
      linarith
    · rw [abs_of_nonpos (by linarith)]
      linarith

/-- The other side's sub-atom remainder is the most a vault can gain.
Both remainders must be expressed in this vault's units. -/
theorem gain_bound {frac own other : ℚ} (g : frac ≤ 1)
    (d : 0 ≤ own) (q : 0 ≤ other) :
    -other ≤ own - frac*(own+other) := by
  linarith only [mul_nonneg (sub_nonneg.mpr g) (add_nonneg d q)]

/-- Depth is constrained by the ordinary balance *after* vault allocation.
A perfectly matched vault (gap = 0) removes its marked equity from the
target axis, independent of how much synthetic funding was installed.
A signed gap contributes only the price vs reserve-ratio difference. -/
theorem ordinary_axis {net credit claim gap mark ratio equity : ℚ}
    (rights : equity = claim + gap*mark + credit) :
    net-credit-(claim+gap*ratio) = net-equity+gap*(mark-ratio) := by
  rw [rights]
  ring

/-- No credit or claim split can keep the old point if the shortfall
exceeds all admitted equity, exposure and integer allowances together. -/
theorem depth_limit {net credit claim gap mark ratio equity oldEquity point
    loss exposure rounding stored : ℚ}
    (rights : equity = claim + gap*mark + credit)
    (holder : oldEquity - equity ≤ loss)
    (residual : gap*(mark-ratio) ≤ exposure)
    (integer : stored ≤ net-credit-(claim+gap*ratio)+rounding)
    (short : net-oldEquity+loss+exposure+rounding < point) : stored < point := by
  rw [ordinary_axis rights] at integer
  linarith only [integer,holder,residual,short]

/-- Static holders cannot be diluted if corrected shares were rounded
against each adjusting vault. This also covers a frozen peer. All variables
except share counts are in a single numeraire. -/
theorem static_preserved {s K db dq mb mq lb lq : ℚ}
    (b : mb*K+lb ≤ db) (q : mq*K+lq ≤ dq) (total : 0 < s+mb+mq) :
    K ≤ (s*K + db + dq - lb - lq)/(s+mb+mq) := by
  rw [le_div_iff₀ total]
  linarith only [b,q]

/-- Each adjusting vault loses at most its own uncredited fraction,
regardless of the peer's contribution to the common share price. -/
theorem holder_bound {h m oldK newK oldDebt delta credit eps : ℚ}
    (shares : 0 ≤ h+m) (retained : oldK ≤ newK)
    (dust : delta < m*oldK + credit + eps) :
    h*oldK - oldDebt < (h+m)*newK - (oldDebt+delta) + credit + eps := by
  linarith only [dust, mul_le_mul_of_nonneg_left retained shares]

/-- Replacing debt and the corresponding funded asset together and moving
the credit out of reserves leaves the net book unchanged. -/
theorem booked (reserve oldDebt newDebt credit : ℚ) :
    (reserve - oldDebt + newDebt - credit) - newDebt + credit = reserve - oldDebt := by
  ring

/-- When amounts are converted at the same positive denominator, the
difference of the separately floored values costs at most one extra unit
above the converted gap. This works in either direction. -/
theorem converted_gap {claim debt gap other n d : ℕ} (hd : 0 < d)
    (within : ((claim : ℤ) - debt).natAbs ≤ gap) :
    ((↑(claim * other * n / d) : ℤ) - ↑(debt * other * n / d)).natAbs ≤
      gap * other * n / d + 1 := by
  have carry (x y : ℕ) : (x+y)/d ≤ x/d + y/d + 1 := by
    have hx := Ownership.floor_bounds x hd
    have hy := Ownership.floor_bounds y hd
    have hs := Ownership.floor_bounds (x+y) hd
    by_contra! h
    have bad := Nat.mul_le_mul_right d (Nat.succ_le_of_lt h)
    simp only [Nat.succ_mul, Nat.add_mul] at bad
    omega
  have bound (x y : ℕ) (h : x ≤ y + gap) :
      x * other * n / d ≤ y * other * n / d + gap * other * n / d + 1 := by
    have hmul := Nat.mul_le_mul_right n (Nat.mul_le_mul_right other h)
    rw [Nat.add_mul, Nat.add_mul] at hmul
    exact (Nat.div_le_div_right hmul).trans (carry _ _)
  have up := bound claim debt (by omega)
  have down := bound debt claim (by omega)
  omega

/-- At a common mark, the raw settlement test suffices for recognition
without assuming a bound on the marked exposure or relying on dust. -/
theorem recognized_raw {delta : ℤ}
    {reserve supply index unit other n d claim debt gap navAmount extra : ℕ}
    (hd : 0 < d) (within : ((claim : ℤ) - debt).natAbs ≤ gap)
    (hg : gap ≤ cdiv reserve (max 1 supply) + cdiv index (10^9)) (fits : gap < 2^64) :
    VaultRounding.recognize delta ((↑(claim * other * n / d) : ℤ) - ↑(debt * other * n / d))
      navAmount extra (VaultRounding.tolerance reserve supply index unit other n d) = 0 := by
  apply VaultRounding.recognized_step hg fits
  have h := converted_gap (other := other) (n := n) hd within
  omega

end Dusk.InstalledHedge
