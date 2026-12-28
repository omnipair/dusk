import Dusk.Accounting.Ownership

namespace Dusk.ShareMove

structure Leg where
  reserve : ℕ
  shares : ℕ
  live : ℕ
  unit : ℕ
  frozen : Bool

def limit (l : Leg) (s : ℕ) := cdiv l.reserve s + l.unit

def pending (l : Leg) (s : ℕ) : Prop :=
  let c := l.reserve * l.shares / s
  l.shares ≠ 0 ∧ l.frozen = false ∧
    limit l s < (c - l.live) + (l.live - c)

/-- Integer comparison without rounding a claim or taking an absolute difference.
    The upper limit is open, the lower limit is closed. -/
def within (l : Leg) (s : ℕ) : Prop :=
  l.shares = 0 ∨ l.frozen = true ∨
    ((l.live - limit l s) * s ≤ l.reserve * l.shares ∧
      l.reserve * l.shares < (l.live + limit l s + 1) * s)

theorem leg_iff (l : Leg) {s : ℕ} (hs : 0 < s) : ¬ pending l s ↔ within l s := by
  unfold pending within
  rw [← Nat.le_div_iff_mul_le hs, ← Nat.div_lt_iff_lt_mul hs]
  cases hf : l.frozen <;> simp
  omega

def admitted (a b : Leg) (s : ℕ) (book hasPrefix : Bool) : Prop :=
  hasPrefix = true ∨ book = false ∨ ¬ (s ≠ 0 ∧ (pending a s ∨ pending b s))

theorem prefix_iff (a b : Leg) (s : ℕ) (book hasPrefix : Bool) :
    admitted a b s book hasPrefix ↔ hasPrefix = true ∨ book = false ∨ s = 0 ∨
      (within a s ∧ within b s) := by
  by_cases h : s = 0
  · simp [admitted, h]
  have hs := Nat.pos_of_ne_zero h
  simp only [admitted, h, ne_eq, not_false_eq_true, true_and, false_or,
    not_or, leg_iff _ hs]

/-- Same saturation as u64 conversion followed by saturating addition.
    This bounds the stated allowance itself, not the error of a rebuild. -/
def allowance (reserve supply index : ℕ) :=
  min (2 ^ 64 - 1) (min (2 ^ 64 - 1) (cdiv index (10 ^ 9)) + cdiv reserve (max supply 1))

theorem allowance_eq (reserve supply index : ℕ) :
    allowance reserve supply index =
      min (2 ^ 64 - 1) (cdiv index (10 ^ 9) + cdiv reserve (max supply 1)) := by
  unfold allowance
  omega

/-- Atom amounts at an unchanged ordinary book. The inner conversion is
    in normalized units, the outer one in units of the particular token. -/
def buy (owned owners unit shares : ℕ) :=
  cdiv (cdiv (owned * shares) owners) unit

def payout (owned owners unit shares : ℕ) :=
  owned * shares / owners / unit

theorem buy_iff (owned owners unit shares cap : ℕ) (ho : 0 < owned)
    (hs : 0 < owners) (hu : 0 < unit) :
    buy owned owners unit shares ≤ cap ↔ shares ≤ cap * unit * owners / owned := by
  unfold buy
  rw [cdiv_le_iff hu, cdiv_le_iff hs, Nat.le_div_iff_mul_le ho, Nat.mul_comm owned]

/-- For a fixed pair of positive book balances the minimum of the two floors
    is exactly the greatest affordable number of shares. -/
theorem mint_iff (x y owners u v cx cy n : ℕ) (hx : 0 < x) (hy : 0 < y)
    (hs : 0 < owners) (hu : 0 < u) (hv : 0 < v) :
    n ≤ min (cx*u*owners/x) (cy*v*owners/y) ↔
      buy x owners u n ≤ cx ∧ buy y owners v n ≤ cy := by
  rw [le_min_iff, buy_iff _ _ _ _ _ hx hs hu, buy_iff _ _ _ _ _ hy hs hv]

theorem buy_eq (x s u n : ℕ) (hs : 0 < s) (hu : 0 < u) :
    buy x s u n = cdiv (x*n) (s*u) := by
  have eq : ∀ q, buy x s u n ≤ q ↔ cdiv (x*n) (s*u) ≤ q := by
    intro q
    unfold buy
    rw [cdiv_le_iff hu, cdiv_le_iff hs, cdiv_le_iff (Nat.mul_pos hs hu), Nat.mul_assoc q, Nat.mul_comm u]
  exact le_antisymm ((eq _).mpr le_rfl) ((eq _).mp le_rfl)

theorem book_spread (x s u n : ℕ) (hs : 0 < s) (hu : 0 < u) :
    payout x s u n ≤ buy x s u n ∧ buy x s u n ≤ payout x s u n + 1 := by
  rw [buy_eq x s u n hs hu]
  unfold payout
  rw [Nat.div_div_eq_div_mul]
  unfold cdiv
  split <;> omega

/-- A rate truncated to nine decimals cannot overstate payout at the same
    book. For n shares, the underquote is bounded by ceil(n / 10^9) atoms. -/
theorem preview_payout (x s u n : ℕ) (hs : 0 < s) (hu : 0 < u) :
    let shown := Ownership.rate (some (x,s)) 0 0 u * n / 10^9
    shown ≤ payout x s u n ∧ payout x s u n ≤ shown + cdiv n (10^9) := by
  let k := (10^9 : ℕ)
  let r := x*k / (s*u)
  have hk : 0 < k := by decide
  have hd := Nat.mul_pos hs hu
  have hr := Ownership.floor_bounds (x*k) hd
  have hp := Ownership.floor_bounds (r*n) hk
  have he := (Ownership.ceil_bounds n hk).1
  change r*n/k ≤ x*n/s/u ∧ x*n/s/u ≤ r*n/k + cdiv n k
  rw [Nat.div_div_eq_div_mul]
  change r*(s*u) ≤ x*k ∧ x*k < r*(s*u) + s*u at hr
  constructor
  · apply (Nat.le_div_iff_mul_le hd).mpr
    apply Nat.le_of_mul_le_mul_right _ hk
    calc
      r*n/k * (s*u) * k = r*n/k*k * (s*u) := by ring
      _ ≤ r*n * (s*u) := Nat.mul_le_mul_right _ hp.1
      _ = r * (s*u) * n := by ring
      _ ≤ x*k*n := Nat.mul_le_mul_right n hr.1
      _ = x*n*k := by ring
  · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hd]
    apply Nat.lt_of_mul_lt_mul_right (show _ * k < _ * k from ?_)
    calc
      x*n*k = x*k*n := by ring
      _ ≤ (r*(s*u)+s*u)*n := Nat.mul_le_mul_right n hr.2.le
      _ = (r*n+n)*(s*u) := by ring
      _ < (r*n/k*k+k+cdiv n k*k)*(s*u) :=
        Nat.mul_lt_mul_of_pos_right (by omega) hd
      _ = (r*n/k+cdiv n k).succ * (s*u) * k := by rw [Nat.succ_eq_add_one]; ring

open Integrity

/-- For live endpoints the ownership scale (excluding both vaults) and
    the subsequent inventory clip preserve the price ray up to their two
    separate integer budgets. Resets and the pricing oracle are separate. -/
theorem scaled_clip {m : Policy} {s t : State} {before after vaults b q : ℕ}
    (hs : s.live) (ht : t.live)
    (h : run m s (.shares (before-vaults) (after-vaults) b q) = some t) :
    let mid := scaled s (before-vaults) (after-vaults)
    t.x ≤ b ∧ t.y ≤ q ∧ |t.ray - s.ray| ≤ budget s mid + budget mid t := by
  obtain ⟨hn,hm,hc⟩ := shares_factor ht h
  obtain ⟨_,_,hx,hy,_⟩ := keep_bounds hc
  refine ⟨hx,hy,?_⟩
  have h1 := scale_bound hn hs hm
  have h2 := ray_bound hm ht hc
  rw [abs_le] at h1 h2 ⊢
  constructor <;> linarith

end Dusk.ShareMove
