import Dusk.Accounting.Entry
import Dusk.Accounting.EntryPrecision

/-! Rational benchmarks for a fixed entry mark. These conditions are
additional proof obligations, not assumptions that all recorded mints meet them.
P is principal supply, H counts live holders only. F is the waiting fee
value. L is the live credit left after settlement. -/
namespace Dusk.EntryCheck

theorem live_iff {P H m A B F L : ℚ} (p : 0 < P) (h : 0 < H) (z : 0 ≤ m) :
    H*A/P + F ≤ H*B/(P+m) + H*(F+L)/(H+m) ↔
    (H*A+F*P)*(P+m)*(H+m) ≤ P*H*(B*(H+m)+(F+L)*(P+m)) := by
  have pm := add_pos_of_pos_of_nonneg p z
  have hm := add_pos_of_pos_of_nonneg h z
  field_simp

theorem new_iff {P H m B F L paid : ℚ} (p : 0 < P) (h : 0 < H) (z : 0 ≤ m) :
    m*B/(P+m) + m*(F+L)/(H+m) ≤ paid ↔
    m*(B*(H+m)+(F+L)*(P+m)) ≤ paid*(P+m)*(H+m) := by
  have pm := add_pos_of_pos_of_nonneg p z
  have hm := add_pos_of_pos_of_nonneg h z
  field_simp

/-- The fee shared at entry cancels only for unchanged live supply. Testing
a larger fee is conservative for the old cohort at fixed m. -/
theorem conservative_live {P H m A B F L upperA lowerB upperF lowerL : ℚ}
    (p : 0 < P) (h : 0 < H) (z : 0 ≤ m)
    (ha : A ≤ upperA) (hb : lowerB ≤ B) (hf : F ≤ upperF) (hl : lowerL ≤ L)
    (ok : H*upperA/P + upperF ≤ H*lowerB/(P+m) + H*(upperF+lowerL)/(H+m)) :
    H*A/P + F ≤ H*B/(P+m) + H*(F+L)/(H+m) := by
  have pm := add_pos_of_pos_of_nonneg p z
  have hm := add_pos_of_pos_of_nonneg h z
  have left := div_le_div_of_nonneg_right (mul_le_mul_of_nonneg_left ha h.le) p.le
  have right := div_le_div_of_nonneg_right (mul_le_mul_of_nonneg_left hb h.le) pm.le
  have small : H*(upperF+lowerL)/(H+m) - H*(F+L)/(H+m) ≤ upperF-F := by
    rw [← sub_div, div_le_iff₀ hm]
    linarith only [mul_nonneg h.le (sub_nonneg.mpr hl), mul_nonneg z (sub_nonneg.mpr hf)]
  linarith only [ok,left,right,small]

/-- The minimum protects against losing a fraction of a receipt relative to
an ideal mint of n/d. There is no NAV-accuracy hypothesis or conclusion. -/
theorem receipt_cutoff {n d k : ℕ} (hd : 0 < d) (hk : 0 < k) (hm : k ≤ n / d) :
    (n % d)*k < n := by
  exact lt_of_lt_of_le (Nat.mul_lt_mul_of_pos_right (Nat.mod_lt _ hd) hk)
    (by rw [Nat.mul_comm]; exact (Nat.le_div_iff_mul_le hd).mp hm)

/-- Increasing receipt precision cannot fix the 100.8 versus 100 example.
If entrant and incumbents receive the same receipt count they split the
200.8 equally, regardless of the number of receipts. -/
theorem example_equal_issue {s : ℚ} (hs : 0 < s) :
    s * (100.8 + 100) / (s+s) = 100.4 := by
  rw [div_eq_iff (by positivity : s+s ≠ 0)]
  ring

/-- Upward valuation brackets the same rational entitlement as nav_conservative.
All reserves here are scaled before taking the pro-rata share. -/
def upperNav (x y h t debt n d : ℕ) : ℕ :=
  cdiv (x*h) t + cdiv (cdiv (y*h) t * n) d - debt*n/d

theorem upper_ok {x y h t debt n d : ℕ} (ht : 0 < t) (hd : 0 < d) :
    x*h*d + y*h*n ≤ (upperNav x y h t debt n d*d + debt*n)*t := by
  have hx := Nat.mul_le_mul_right d (Ownership.ceil_bounds (x*h) ht).1
  have hy := Nat.mul_le_mul_right n (Ownership.ceil_bounds (y*h) ht).1
  have hc := Nat.mul_le_mul_right t (Ownership.ceil_bounds (cdiv (y*h) t*n) hd).1
  have ho := Nat.mul_le_mul_right t (Ownership.floor_bounds (debt*n) hd).1
  have cover : cdiv (x*h) t + cdiv (cdiv (y*h) t * n) d ≤
      upperNav x y h t debt n d + debt*n/d := by
    unfold upperNav
    omega
  have ha := Nat.mul_le_mul_right t (Nat.mul_le_mul_right d cover)
  linarith only [hx,hy,hc,ho,ha]

/-- Tangent upper bound on the part of a live payout bought by m new
receipts. The integer implementation rounds both terms upward. -/
theorem tangent {H m r : ℚ} (h : 0 < H) (z : 0 ≤ m) (hr : 0 ≤ r) :
    m/(H+m) ≤ (r*r + H*m)/((H+r)*(H+r)) := by
  rw [div_le_div_iff₀ (by positivity) (by positivity)]
  linarith only [mul_nonneg h.le (sq_nonneg (m-r))]

def refineMint (P H A B U F L paid r : ℕ) : ℕ :=
  let R := P-H
  let Y := F+L
  let G := B+L-A
  let D := min G paid
  let T := H+r
  let X := cdiv (cdiv (Y*r) T*r) T
  let C := cdiv (Y*R) T
  let oldCredit := G + (L-X)*R/H - cdiv ((X-L)*R) H
  let newCredit := D - cdiv (X*R) P
  let old := oldCredit*P / (A + cdiv (F*P) H + cdiv (C*P) T)
  let entrant := newCredit*P / (U+Y-D + cdiv (C*H) T)
  max r (min old entrant)

def repeatMint (P H A B U F L paid : ℕ) : ℕ :=
  let D := min (B + L - A) paid
  if P = H ∨ F+L = 0 then D*P/(U+F+L-D) else
    let step := refineMint P H A B U F L paid
    step (step (step 0))

/-- Each whole unit after a rebuild is accounted for once. A cash
shortfall stays in the pool, with no liability carried forward. -/
theorem cash_split (gross live principal cash : ℕ) (hp : 0 < principal)
    (hl : live ≤ principal) :
    let holders := gross * live / principal
    let due := gross - holders
    let paid := min due cash
    holders + paid + (due - paid) = gross ∧ paid ≤ cash ∧
      (paid < due → paid = cash) := by
  have h : gross * live / principal ≤ gross := by
    have hh := Nat.mul_le_mul_left gross hl
    exact (Nat.le_of_mul_le_mul_right ((Nat.div_mul_le_self _ _).trans hh) hp)
  dsimp
  omega

/-- At most P/H times as many principal rights as live rights after entry.
The scaled waiting fee W covers the old live cohort for every m. -/
theorem live_bound {P H m A B F L D W : ℚ} (p : 0 < P) (h : 0 < H)
    (z : 0 ≤ m) (hp : H ≤ P) (f : 0 ≤ F) (l : 0 ≤ L)
    (credit : A+D ≤ B+L) (scale : F*P*P ≤ W*H*H)
    (mint : m*(B+L-D+W) ≤ D*P) :
    H*A/P + F ≤ H*B/(P+m) + H*(F+L)/(H+m) := by
  rw [live_iff p h z]
  have room : m*W ≤ P*(B+L-A)-m*A := by
    linarith only [mint, mul_le_mul_of_nonneg_left credit (by positivity : 0 ≤ P+m)]
  have shield : F*m*P*(P+m) ≤ H*(H+m)*(m*W) := by
    apply le_of_mul_le_mul_right _ h
    have extra := mul_nonneg (sub_nonneg.mpr hp) z
    have a := mul_le_mul_of_nonneg_left extra (by positivity : 0 ≤ F*m*P)
    have b := mul_le_mul_of_nonneg_right scale (by positivity : 0 ≤ m*(H+m))
    linarith only [a,b]
  have surplus := mul_nonneg (by positivity : 0 ≤ P*H*L) (sub_nonneg.mpr hp)
  linarith only [shield, surplus, mul_le_mul_of_nonneg_left room (by positivity : 0 ≤ H*(H+m))]

theorem entrant_bound {P H m B F L D W : ℚ} (p : 0 < P) (h : 0 < H)
    (z : 0 ≤ m) (hp : H ≤ P) (f : 0 ≤ F+L)
    (scale : (F+L)*P ≤ W*H) (mint : m*(B+W-D) ≤ D*P) :
    m*B/(P+m) + m*(F+L)/(H+m) ≤ D := by
  rw [new_iff p h z]
  have base : F+L ≤ W := by
    apply le_of_mul_le_mul_right _ h
    exact (mul_le_mul_of_nonneg_left hp f).trans scale
  have right : (F+L)*(P+m) ≤ W*(H+m) := by
    linarith only [scale, mul_le_mul_of_nonneg_right base z]
  linarith only [mul_le_mul_of_nonneg_left right z,
    mul_le_mul_of_nonneg_right mint (by positivity : 0 ≤ H+m)]

end Dusk.EntryCheck
