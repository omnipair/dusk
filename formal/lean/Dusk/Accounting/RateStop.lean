import Dusk.Accounting.AccrualChecks

/- The elapsed-time shortcut in half_life_crossing_ms. The whole part occupies the
   upper bits. As in Rate.crossing, f holds just the low bits. -/
namespace Dusk.Rate

def cutBits (S base t h : ℕ) : ℕ → ℕ → ℕ → ℕ
  | 0, _, f => (base + f) * h / 2 ^ 32
  | k + 1, r, f =>
    if cdiv ((t + 1) * 2 ^ 32) h ≤ base + f then min (2 ^ 64 - 1) (t + 1)
    else if r = S then (base + f) * h / 2 ^ 32
    else if 2 * S ≤ r * r / S then cutBits S base t h k (r * r / S / 2) (f ||| 2 ^ k)
    else cutBits S base t h k (r * r / S) f

theorem bits_extend (S k r f : ℕ) : f ≤ bits S k r f := by
  induction k generalizing r f with
  | zero => simp [bits]
  | succ k ih =>
    rw [bits]
    split
    · exact Nat.left_le_or.trans (ih _ _)
    · exact ih _ _

theorem bits_at_scale {S : ℕ} (hs : 0 < S) (k f : ℕ) : bits S k S f = f := by
  induction k with
  | zero => rfl
  | succ k ih =>
    rw [bits, Nat.mul_div_cancel S hs, ite_eq_right (by omega)]
    exact ih

theorem cutBits_spec {S h : ℕ} (hs : 0 < S) (hh : 0 < h) (base t k r f : ℕ) :
    let full := (base + bits S k r f) * h / 2 ^ 32
    let got := cutBits S base t h k r f
    got = full ∨ (t < full ∧ got = min (2 ^ 64 - 1) (t + 1)) := by
  dsimp only
  induction k generalizing r f with
  | zero => exact Or.inl rfl
  | succ k ih =>
    rw [cutBits]
    split
    next stop =>
      right
      refine ⟨?_, rfl⟩
      apply (Nat.le_div_iff_mul_le (by decide : 0 < 2 ^ 32)).2
      exact ((cdiv_le_iff hh).1 stop).trans
        (Nat.mul_le_mul_right h (Nat.add_le_add_left (bits_extend S (k+1) r f) base))
    next =>
      split
      next eq =>
        subst r
        rw [bits_at_scale hs]
        exact Or.inl rfl
      next =>
        rw [bits]
        split
        · exact ih _ _
        · exact ih _ _

def cutCrossing (high low t h : ℕ) : ℕ :=
  let w := wholePart high low
  cutBits scale (w * 2 ^ 32) t h 32 (high * scale / (low * 2 ^ w)) 0

theorem cutCrossing_spec {high low h : ℕ} (t : ℕ) (hh : 0 < h) (hmax : h ≤ 2592000000)
    (hl : floorRate ≤ low) (hle : low ≤ high) (hu : high ≤ ceilingRate) :
    let full := crossing scale high low h
    let cut := cutCrossing high low t h
    cut < 2 ^ 64 ∧ min t cut = min t full ∧ (cut ≤ t ↔ full ≤ t) := by
  let w := wholePart high low
  have hb : crossing scale high low h < 2 ^ 64 := by
    have := crossing_lt hh hl hle hu
    omega
  have hr : cutCrossing high low t h = crossing scale high low h ∨
      (t < crossing scale high low h ∧ cutCrossing high low t h = min (2 ^ 64 - 1) (t + 1)) :=
    cutBits_spec scale_pos hh (w * 2 ^ 32) t 32 (high * scale / (low * 2 ^ w)) 0
  dsimp only
  omega

/-- Same exponential interval, same branch, same ending rate and integral, even if
    the abbreviated crossing itself differs. The zero-bound branch skips this code. -/
theorem cut_accrual_eq {high low h : ℕ} (t K start stop bound : ℕ) (rising : Bool)
    (hh : 0 < h) (hmax : h ≤ 2592000000) (hl : floorRate ≤ low) (hle : low ≤ high)
    (hu : high ≤ ceilingRate) :
    let full := crossing scale high low h
    let cut := cutCrossing high low t h
    evolveRes start (min t cut) h rising = evolveRes start (min t full) h rising ∧
    untilValue K start stop bound t h cut = untilValue K start stop bound t h full := by
  obtain ⟨_, htime, hbranch⟩ := cutCrossing_spec t hh hmax hl hle hu
  dsimp only
  unfold untilValue
  simp [htime, hbranch]

end Dusk.Rate
