import Dusk.Accounting.Margin
import Mathlib.Logic.Function.Iterate

/-!
# Launch fees

`effective_base_fee_bps_at`, `effective_market_cap_fee_bps_at` and `effective_base_fee_bps_for_swap_at` in
`transitions/market_config.rs`. A new market can start with a higher base fee that falls to the normal one, either
with time or with the price of the launched token, and can charge more for large buys in its first days.

* `Schedule.fee_bounds`, `Schedule.priced_bounds`: a scheduled fee lies between the normal fee and the launch fee.
* `Schedule.fee_start`, `Schedule.fee_end`: it starts at the launch fee and ends at the normal fee.
* `Schedule.fee_antitone`, `Schedule.priced_antitone`: it never rises as time passes, or as the price rises.
* `steps_eq`: the two floors that count price steps are one exact floor.
* `sized_bounds`, `sized_first`, `sized_mono`: a buy pays the scheduled fee up to the reference size, then more with
  every started reference amount, and never more than the governed maximum.
* `Limits.fee_bounds`: what any swap pays.
-/

namespace Dusk

namespace Launch

/-- `LAUNCH_FEE_DECAY_LINEAR` and `LAUNCH_FEE_DECAY_EXPONENTIAL`. -/
inductive Decay
  | linear
  | halving
  deriving DecidableEq

/-- The launch fee, the normal fee, and the seconds between them. -/
structure Schedule where
  base : ℕ
  start : ℕ
  duration : ℕ
  decay : Decay

/-- What `validate` requires. -/
structure Schedule.Valid (s : Schedule) : Prop where
  higher : s.base < s.start
  long : 0 < s.duration

/-! ## Falling with time -/

namespace Schedule

variable (s : Schedule)

/-- What is left of the premium after `elapsed` seconds. -/
def premium (elapsed : ℕ) : ℕ :=
  match s.decay with
  | .linear => cdiv ((s.start - s.base) * (s.duration - elapsed)) s.duration
  | .halving => cdiv (s.start - s.base) (2 ^ min (elapsed * 16 / s.duration) 15)

/-- `effective_base_fee_bps_at`. -/
def fee (elapsed : ℕ) : ℕ := if s.duration ≤ elapsed then s.base else s.base + s.premium elapsed

variable {s} {elapsed later : ℕ}

theorem premium_le (h : s.Valid) : s.premium elapsed ≤ s.start - s.base := by
  unfold premium
  split
  · rw [cdiv_le_iff h.long]; exact Nat.mul_le_mul_left _ (Nat.sub_le _ _)
  · rw [cdiv_le_iff (by positivity)]; exact Nat.le_mul_of_pos_right _ (by positivity)

/-- The fee lies between the normal fee and the launch fee. -/
theorem fee_bounds (h : s.Valid) : s.base ≤ s.fee elapsed ∧ s.fee elapsed ≤ s.start := by
  have h1 := premium_le (elapsed := elapsed) h
  have h2 := h.higher
  unfold fee
  split <;> omega

theorem fee_start (h : s.Valid) : s.fee 0 = s.start := by
  have h1 := h.long
  have h2 := h.higher
  have h3 : s.premium 0 = s.start - s.base := by
    refine Nat.le_antisymm (premium_le h) ?_
    unfold premium
    split
    · refine Nat.le_of_mul_le_mul_right ?_ h1
      rw [Nat.sub_zero]
      exact Margin.le_cdiv_mul h1
    · have := Margin.le_cdiv_mul (p := s.start - s.base) (d := 1) Nat.one_pos
      simpa using this
  unfold fee
  rw [ite_eq_right (by omega), h3]
  omega

theorem fee_end (h : s.duration ≤ elapsed) : s.fee elapsed = s.base := by unfold fee; rw [ite_eq_left h]

theorem premium_antitone (h : s.Valid) (hl : elapsed ≤ later) : s.premium later ≤ s.premium elapsed := by
  have hd := h.long
  unfold premium
  split
  · exact Margin.cdiv_mono (Nat.mul_le_mul_left _ (Nat.sub_le_sub_left hl _)) hd
  · -- A longer time halves the premium at least as often.
    have h1 : min (elapsed * 16 / s.duration) 15 ≤ min (later * 16 / s.duration) 15 :=
      min_le_min_right _ (Nat.div_le_div_right (Nat.mul_le_mul_right _ hl))
    generalize min (elapsed * 16 / s.duration) 15 = m at *
    generalize min (later * 16 / s.duration) 15 = n at *
    rw [cdiv_le_iff (by positivity)]
    exact (Margin.le_cdiv_mul (by positivity)).trans
      (Nat.mul_le_mul_left _ (Nat.pow_le_pow_right two_pos h1))

/-- **The fee never rises again.** -/
theorem fee_antitone (h : s.Valid) (hl : elapsed ≤ later) : s.fee later ≤ s.fee elapsed := by
  have h1 := premium_antitone h hl
  unfold fee
  split <;> split <;> omega

/-! ## Falling with the price -/

end Schedule

/-- How far the price of the launched token is above the first price, in steps of `step` basis points. -/
def steps (step current reference : ℕ) : ℕ :=
  if current ≤ reference then 0 else (current - reference) * 10000 / reference / step

/-- The comment in the program: the two floors are exact. -/
theorem steps_eq (step current reference : ℕ) :
    steps step current reference = (current - reference) * 10000 / (reference * step) := by
  unfold steps
  split
  · rename_i h; rw [Nat.sub_eq_zero_of_le h, Nat.zero_mul, Nat.zero_div]
  · exact Nat.div_div_eq_div_mul _ _ _

theorem steps_mono {step current later reference : ℕ} (h : current ≤ later) :
    steps step current reference ≤ steps step later reference := by
  rw [steps_eq, steps_eq]
  exact Nat.div_le_div_right (Nat.mul_le_mul_right _ (Nat.sub_le_sub_right h _))

/-- The price schedule: what each period takes off, and how many there are. -/
structure Path where
  step : ℕ
  periods : ℕ
  reduction : ℕ

structure Path.Valid (p : Path) : Prop where
  step : 0 < p.step
  periods : 0 < p.periods
  reduction : 0 < p.reduction
  part : p.reduction < 10000

namespace Schedule

/-- The launch fee after `n` periods, before the floor at the normal fee. -/
def reduced (s : Schedule) (reduction n : ℕ) : ℕ :=
  match s.decay with
  | .linear => s.start - n * reduction
  | .halving => (fun f => cdiv (f * (10000 - reduction)) 10000)^[n] s.start

/-- `effective_market_cap_fee_bps_at`. `offset` counts the periods that a market skips at its start. -/
def priced (s : Schedule) (p : Path) (offset current reference elapsed : ℕ) : ℕ :=
  if s.duration ≤ elapsed then s.base
  else max (s.reduced p.reduction (min (offset + steps p.step current reference) p.periods)) s.base

variable {s : Schedule} {p : Path} {offset current reference elapsed later n m : ℕ}

theorem reduced_succ : s.reduced p.reduction (n + 1) ≤ s.reduced p.reduction n := by
  unfold reduced
  split
  · rw [Nat.add_mul]; omega
  · rw [Function.iterate_succ_apply', cdiv_le_iff (by norm_num)]
    exact Nat.mul_le_mul_left _ (Nat.sub_le _ _)

theorem reduced_antitone (h : n ≤ m) : s.reduced p.reduction m ≤ s.reduced p.reduction n := by
  induction m, h using Nat.le_induction with
  | base => exact le_rfl
  | succ m _ ih => exact reduced_succ.trans ih

theorem reduced_zero : s.reduced p.reduction 0 = s.start := by
  unfold reduced; split <;> simp

/-- The fee lies between the normal fee and the launch fee. -/
theorem priced_bounds (h : s.Valid) :
    s.base ≤ s.priced p offset current reference elapsed ∧ s.priced p offset current reference elapsed ≤ s.start := by
  have h1 := reduced_antitone (s := s) (p := p) (Nat.zero_le (min (offset + steps p.step current reference) p.periods))
  rw [reduced_zero] at h1
  have h2 := h.higher
  unfold priced
  split <;> omega

/-- Without skipped periods, a buy at or below the first price pays the launch fee. -/
theorem priced_start (h : s.Valid) (hc : current ≤ reference) (he : elapsed < s.duration) :
    s.priced p 0 current reference elapsed = s.start := by
  have h2 := h.higher
  unfold priced steps
  rw [ite_eq_right (by omega), ite_eq_left hc, Nat.add_zero, Nat.zero_min, reduced_zero]
  omega

theorem priced_end (h : s.duration ≤ elapsed) : s.priced p offset current reference elapsed = s.base := by
  unfold priced; rw [ite_eq_left h]

/-- **The fee never rises when the price does**, nor when time passes at one price. -/
theorem priced_antitone {higher : ℕ} (hc : current ≤ higher) (hl : elapsed ≤ later) :
    s.priced p offset higher reference later ≤ s.priced p offset current reference elapsed := by
  have h1 : min (offset + steps p.step current reference) p.periods ≤
      min (offset + steps p.step higher reference) p.periods :=
    min_le_min_right _ (Nat.add_le_add_left (steps_mono hc) _)
  have h2 := reduced_antitone (s := s) (p := p) h1
  unfold priced
  split <;> split <;> omega

end Schedule

/-! ## Larger buys -/

/-- The size limiter: a buy of `gross` pays `increment` more for every started `reference` after the first, and at
most `most`. -/
def sized (fee reference increment most gross : ℕ) : ℕ := min (fee + (cdiv gross reference - 1) * increment) most

section

variable {fee reference increment most gross : ℕ}

theorem sized_bounds (h : fee ≤ most) :
    fee ≤ sized fee reference increment most gross ∧ sized fee reference increment most gross ≤ most := by
  unfold sized; omega

/-- The first reference amount adds nothing. -/
theorem sized_first (h : fee ≤ most) (hr : 0 < reference) (hg : gross ≤ reference) :
    sized fee reference increment most gross = fee := by
  have h1 : cdiv gross reference ≤ 1 := by rw [cdiv_le_iff hr]; omega
  unfold sized
  rw [Nat.sub_eq_zero_of_le h1, Nat.zero_mul, Nat.add_zero, Nat.min_eq_left h]

/-- A started reference amount counts in full. -/
theorem sized_next {n : ℕ} (hr : 0 < reference) (h : (n + 1) * reference < gross) (h' : gross ≤ (n + 2) * reference) :
    sized fee reference increment most gross = min (fee + (n + 1) * increment) most := by
  have h1 : cdiv gross reference ≤ n + 2 := (cdiv_le_iff hr).2 h'
  have h2 : ¬cdiv gross reference ≤ n + 1 := by rw [cdiv_le_iff hr]; omega
  unfold sized
  rw [show cdiv gross reference = n + 2 by omega]
  rfl

/-- **A larger buy never pays a lower rate.** -/
theorem sized_mono {larger : ℕ} (hr : 0 < reference) (h : gross ≤ larger) :
    sized fee reference increment most gross ≤ sized fee reference increment most larger := by
  unfold sized
  exact min_le_min_right _ (Nat.add_le_add_left
    (Nat.mul_le_mul_right _ (Nat.sub_le_sub_right (Margin.cdiv_mono h hr) 1)) _)

end

/-! ## What a swap pays -/

/-- The size limiter's settings. -/
structure Limiter where
  reference : ℕ
  increment : ℕ
  most : ℕ
  duration : ℕ

/-- A market's launch settings. `none` for what it doesn't use. -/
structure Limits where
  /-- The normal fee. -/
  base : ℕ
  schedule : Option (Schedule × Option Path)
  limiter : Option Limiter

/-- `validate`, as far as the fees need it. -/
structure Limits.Valid (l : Limits) : Prop where
  schedule : ∀ s p, l.schedule = some (s, p) → s.Valid ∧ s.base = l.base
  limiter : ∀ r, l.limiter = some r → 0 < r.reference ∧ l.base < r.most ∧
    ∀ s p, l.schedule = some (s, p) → s.start ≤ r.most

/-- The scheduled fee. The prices are those of the launched token. -/
def Limits.scheduled (l : Limits) (offset current reference elapsed : ℕ) : ℕ :=
  match l.schedule with
  | none => l.base
  | some (s, none) => s.fee elapsed
  | some (s, some p) => s.priced p offset current reference elapsed

/-- `effective_base_fee_bps_for_swap_at`. `buys` says that the swap buys the launched token. -/
def Limits.fee (l : Limits) (buys : Bool) (gross offset current reference elapsed : ℕ) : ℕ :=
  let fee := l.scheduled offset current reference elapsed
  match l.limiter with
  | none => fee
  | some r =>
    if r.duration ≤ elapsed ∨ buys = false ∨ gross = 0 then fee
    else sized fee r.reference r.increment r.most gross

/-- The most that a swap can pay. -/
def Limits.most (l : Limits) : ℕ :=
  match l.limiter, l.schedule with
  | some r, _ => r.most
  | none, some (s, _) => s.start
  | none, none => l.base

variable {l : Limits} {buys : Bool} {gross offset current first elapsed : ℕ}

theorem Limits.scheduled_bounds (h : l.Valid) :
    l.base ≤ l.scheduled offset current first elapsed ∧ l.scheduled offset current first elapsed ≤ l.most := by
  have h1 := h.schedule
  have h2 := h.limiter
  unfold scheduled most
  rcases hs : l.schedule with _ | ⟨s, p⟩ <;> rcases hr : l.limiter with _ | r
  · exact ⟨le_rfl, le_rfl⟩
  · exact ⟨le_rfl, (h2 r hr).2.1.le⟩
  · obtain ⟨h3, h4⟩ := h1 s p hs
    rcases p with _ | p
    · have := s.fee_bounds (elapsed := elapsed) h3; dsimp only; omega
    · have := s.priced_bounds (p := p) (offset := offset) (current := current) (reference := first)
        (elapsed := elapsed) h3
      dsimp only; omega
  · obtain ⟨h3, h4⟩ := h1 s p hs
    have h5 := (h2 r hr).2.2 s p hs
    rcases p with _ | p
    · have := s.fee_bounds (elapsed := elapsed) h3; dsimp only; omega
    · have := s.priced_bounds (p := p) (offset := offset) (current := current) (reference := first)
        (elapsed := elapsed) h3
      dsimp only; omega

/-- **No swap pays less than the normal base fee, or more than the launch settings allow.** -/
theorem Limits.fee_bounds (h : l.Valid) :
    l.base ≤ l.fee buys gross offset current first elapsed ∧
      l.fee buys gross offset current first elapsed ≤ l.most := by
  have h1 := l.scheduled_bounds (offset := offset) (current := current) (first := first) (elapsed := elapsed) h
  unfold fee
  rcases hr : l.limiter with _ | r
  · exact h1
  · have e : l.most = r.most := by unfold most; rw [hr]
    dsimp only
    split
    · exact h1
    · rw [e] at h1 ⊢
      have := sized_bounds (fee := l.scheduled offset current first elapsed) (reference := r.reference)
        (increment := r.increment) (most := r.most) (gross := gross) h1.2
      omega

/-- After the launch every swap pays the normal fee. -/
theorem Limits.fee_after (h : l.Valid) (hs : ∀ s p, l.schedule = some (s, p) → s.duration ≤ elapsed)
    (hr : ∀ r, l.limiter = some r → r.duration ≤ elapsed) :
    l.fee buys gross offset current first elapsed = l.base := by
  have h1 : l.scheduled offset current first elapsed = l.base := by
    unfold scheduled
    rcases hl : l.schedule with _ | ⟨s, p⟩
    · rfl
    · have h2 := (h.schedule s p hl).2
      rcases p with _ | p
      · exact (Schedule.fee_end (hs s none hl)).trans h2
      · exact (Schedule.priced_end (hs s (some p) hl)).trans h2
  unfold fee
  rcases hl : l.limiter with _ | r
  · exact h1
  · dsimp only
    rw [ite_eq_left (.inl (hr r hl)), h1]

end Launch

end Dusk
