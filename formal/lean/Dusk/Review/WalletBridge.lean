import Dusk.Accounting.ExecutionBounds
import Dusk.Accounting.TransferFee
import Dusk.Accounting.SwapCost

/-! The transition uses the post-prefix book. S is the positive price scale. The transition from the original
market to that book, token account state and the mint's fee schedule are inputs.
Values supplied to this model are successful, representable amounts. -/
namespace Dusk.WalletReview
open ShareMove ExecutionBounds

/-- Only an adjustment with no stored mark consumes the fallback.
The same mark is reused for both legs. -/
def readBook (S x y f g : ℕ) (stored fallback : Option ℕ) : Option (ℕ × ℕ) :=
  if f = 0 ∧ g = 0 then
    if 0 < x ∧ 0 < y then some (x,y) else none
  else
    match stored with
    | some p => Ownership.adjust x y f g p S
    | none => fallback.bind fun p => Ownership.adjust x y f g p S

theorem no_read {S x y : ℕ} (stored fallback : Option ℕ) (hx : 0 < x) (hy : 0 < y) :
    readBook S x y 0 0 stored fallback = some (x,y) := by
  simp [readBook,hx,hy]

theorem positive {x y f g p S a b : ℕ}
    (ok : Ownership.adjust x y f g p S = some (a,b)) : 0 < a ∧ 0 < b := by
  unfold Ownership.adjust at ok
  dsimp only at ok
  split at ok
  · rename_i h
    cases ok
    exact ⟨h.2.2.1,h.2.2.2⟩
  · contradiction

theorem active_book {S x y f g a b p : ℕ} {stored fallback : Option ℕ}
    (hS : 0 < S) (due : 0 < f ∨ 0 < g) (hp : 0 < p)
    (source : stored = some p ∨ (stored = none ∧ fallback = some p))
    (result : readBook S x y f g stored fallback = some (a,b)) :
    0 < a ∧ 0 < b ∧ a*p + b*S ≤ x*p + y*S ∧
      x*p + y*S < a*p + b*S + p + S := by
  unfold readBook at result
  rw [ite_eq_right (by omega : ¬ (f = 0 ∧ g = 0))] at result
  have hadj : Ownership.adjust x y f g p S = some (a,b) := by
    rcases source with h | ⟨h,k⟩
    · rw [h] at result; exact result
    · rw [h,k] at result; exact result
  have value := Ownership.adjust_value hp hS hadj
  exact ⟨(positive hadj).1,(positive hadj).2,value⟩

/-- Derive both minimal gross transfers from independent capped
fee schedules. Each transfers exactly the required net atoms. -/
theorem funded_mint {x y s u v : ℕ} (hx : 0 < x) (hy : 0 < y)
    (hs : 0 < s) (hu : 0 < u) (hv : 0 < v)
    (a b : Fee) (ha : a.rate ≤ 10000) (hb : b.rate ≤ 10000)
    (capA capB n : ℕ) :
    let payA := a.gross (buy x s u n)
    let payB := b.gross (buy y s v n)
    (n ≤ min (a.net capA*u*s/x) (b.net capB*v*s/y) ↔ payA ≤ capA ∧ payB ≤ capB) ∧
      a.net payA = buy x s u n ∧ b.net payB = buy y s v n := by
  refine ⟨?_,Fee.net_gross ha,Fee.net_gross hb⟩
  rw [mint_iff x y s u v _ _ n hx hy hs hu hv,Fee.le_net_iff ha,Fee.le_net_iff hb]

/-- A wallet minimum after the exact capped fee, on the actual book. -/
theorem paid_minimum {s u : ℕ} (hs : 0 < s) (hu : 0 < u)
    (f : Fee) (hf : f.rate ≤ 10000) (x n wanted : ℕ) :
    wanted ≤ f.net (payout x s u n) ↔ f.gross wanted * (s*u) ≤ x*n := by
  rw [Fee.le_net_iff hf]
  unfold payout
  rw [Nat.div_div_eq_div_mul,Nat.le_div_iff_mul_le (Nat.mul_pos hs hu)]

/-- The fee rule and the book may differ on each withdrawal leg. -/
theorem after_funding {S x y f g a b p s u v : ℕ} {stored fallback : Option ℕ}
    (hS : 0 < S) (due : 0 < f ∨ 0 < g) (hp : 0 < p)
    (source : stored = some p ∨ (stored = none ∧ fallback = some p))
    (result : readBook S x y f g stored fallback = some (a,b))
    (hs : 0 < s) (hu : 0 < u) (hv : 0 < v)
    (fa fb : Fee) (ha : fa.rate ≤ 10000) (hb : fb.rate ≤ 10000)
    (n minA minB : ℕ) :
    a*p+b*S ≤ x*p+y*S ∧
    ((minA ≤ fa.net (payout a s u n) ∧ minB ≤ fb.net (payout b s v n)) ↔
      fa.gross minA * (s*u) ≤ a*n ∧ fb.gross minB * (s*v) ≤ b*n) := by
  have h := active_book hS due hp source result
  exact ⟨h.2.2.1,and_congr (paid_minimum hs hu fa ha a n minA)
    (paid_minimum hs hv fb hb b n minB)⟩

/-- One item per rebuild, with all rates expressed in the same input
asset but potentially different end marks and credit denominators. -/
structure Item where
  loss : ℕ
  bound : ℕ
  rate : ℕ
  denom : ℕ
  credit : ℕ
  scale : ℕ

def actual (a : Item) := a.loss*a.rate*a.scale
def available (a : Item) := a.credit*a.denom
def divisor (a : Item) := a.denom*a.scale
def allowance (a : Item) :=
  cdiv (a.bound*a.rate*a.scale - available a) (divisor a)
def Ready (a : Item) := a.loss < a.bound ∧ 0 < a.denom ∧ 0 < a.scale

theorem cost_le {a : Item} (h : Ready a) :
    (actual a : ℚ) / divisor a ≤ (available a : ℚ) / divisor a + allowance a := by
  obtain ⟨hl,hd,hs⟩ := h
  have bound : cdiv (actual a - available a) (divisor a) ≤ allowance a :=
    SwapCost.gap_upper _ _ _ _ _ _ hl hd hs
  have hp : 0 < divisor a := Nat.mul_pos hd hs
  have hn := (cdiv_le_iff hp).1 bound
  have he : actual a ≤ available a + allowance a * divisor a := by omega
  have hr : 0 < (divisor a:ℚ) := by exact_mod_cast hp
  rw [← sub_le_iff_le_add', ← sub_div, div_le_iff₀ hr, sub_le_iff_le_add']
  exact_mod_cast he

def total (f : Item → ℚ) (xs : List Item) := (xs.map f).sum

/-- Sum of the per-rebuild bounds covers the net cost across varying
closing marks, given one separate allocation of credit for each event. -/
theorem variable_marks (xs : List Item) (h : ∀ i ∈ xs, Ready i) :
    total (fun a => (actual a:ℚ) / divisor a) xs ≤
    total (fun a => (available a:ℚ) / divisor a) xs + total (fun a => (allowance a:ℚ)) xs := by
  unfold total
  induction xs with
  | nil => simp
  | cons i xs ih =>
    simp only [List.map_cons, List.sum_cons]
    have a := cost_le (h i (by simp))
    have b := ih (fun j hj => h j (List.mem_cons_of_mem i hj))
    linarith only [a,b]
end Dusk.WalletReview
