import Mathlib.Algebra.BigOperators.Group.List.Basic
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Positivity
import Mathlib.Tactic.Ring

/-!
# Daily funding bucket and supplied limits

`DailyBorrowBucket` fills with what is borrowed and drains by the limit once per refill period, evenly and
without losing the fraction of an atom between two calls. A borrow has to leave the bucket at or
below the limit.

* `decay_split`: draining in two steps is draining in one, so extra calls don't change the bucket.
* `repay_decay`: repaying before or after a drain gives the same bucket.
* `borrowed_le`: borrowers can take at most the limit, plus what drained since, plus what was repaid.
  At a fixed limit that is the limit at one moment and twice the limit within a day (`day_le`).
-/

namespace Dusk

namespace Bucket

/-- `borrowed_bucket` and `decay_remainder_ms`. -/
structure State where
  filled : ℕ
  remainder : ℕ
  deriving DecidableEq

/-- `decay_to_slot` after `t` milliseconds; `D` is the refill period in milliseconds. -/
def decay (D limit t : ℕ) (s : State) : State :=
  if s.filled = 0 then ⟨0, 0⟩
  else if t = 0 then s
  else if s.filled ≤ (limit * t + s.remainder) / D then ⟨0, 0⟩
  else ⟨s.filled - (limit * t + s.remainder) / D, (limit * t + s.remainder) % D⟩

/-- `record_borrow`: `none` when the limit doesn't allow it. -/
def borrow (D limit t amount : ℕ) (s : State) : Option State :=
  let s := decay D limit t s
  if s.filled + amount ≤ limit then some ⟨s.filled + amount, s.remainder⟩ else none

/-- `record_repayment`. -/
def repay (amount : ℕ) (s : State) : State := ⟨s.filled - amount, s.remainder⟩

/-- `remaining`. -/
def remaining (D limit t : ℕ) (s : State) : ℕ := limit - (decay D limit t s).filled

variable {D limit t u amount : ℕ} {s : State}

/-- The bucket in units of `1 / D` of an atom, less what has drained of the next atom. -/
def State.level (D : ℕ) (s : State) : ℕ := s.filled * D - s.remainder

/-- The level drains by exactly `limit` per day, down to zero. -/
theorem decay_level (hD : 0 < D) (hr : s.remainder < D) :
    (decay D limit t s).level D = s.level D - limit * t ∧ (decay D limit t s).remainder < D := by
  unfold decay State.level
  split
  · rename_i h; rw [h]; simp [hD]
  · split
    · rename_i h; rw [h]; simp [hr]
    · have h1 := Nat.div_add_mod (limit * t + s.remainder) D
      have h2 := Nat.mod_lt (limit * t + s.remainder) hD
      generalize (limit * t + s.remainder) / D = q at *
      generalize (limit * t + s.remainder) % D = r at *
      split
      · rename_i h
        have h3 : s.filled * D ≤ D * q := by rw [Nat.mul_comm D]; exact Nat.mul_le_mul_right D h
        refine ⟨?_, hD⟩
        dsimp only
        omega
      · rename_i h
        refine ⟨?_, h2⟩
        dsimp only
        rw [Nat.sub_mul, Nat.mul_comm q D]
        omega

/-- An empty bucket keeps no fraction. -/
theorem decay_empty (h : (decay D limit t s).filled = 0) : (decay D limit t s).remainder = 0 := by
  unfold decay at h ⊢
  split
  · rfl
  · rename_i h0
    rw [ite_eq_right h0] at h
    split
    · rename_i h1; rw [ite_eq_left h1] at h; exact absurd h h0
    · rename_i h1
      rw [ite_eq_right h1] at h
      split
      · rfl
      · rename_i h2; rw [ite_eq_right h2] at h; dsimp only at h; omega

theorem decay_split (hD : 0 < D) :
    decay D limit u (decay D limit t s) = decay D limit (t + u) s := by
  have zero : ∀ v, decay D limit v ⟨0, 0⟩ = ⟨0, 0⟩ := fun v => by unfold decay; rw [ite_eq_left rfl]
  by_cases h0 : s.filled = 0
  · have : ∀ v, decay D limit v s = ⟨0, 0⟩ := fun v => by unfold decay; rw [ite_eq_left h0]
    rw [this, this, zero]
  by_cases ht : t = 0
  · subst ht
    have : decay D limit 0 s = s := by unfold decay; rw [ite_eq_right h0, ite_eq_left rfl]
    rw [this, Nat.zero_add]
  have h1 := Nat.div_add_mod (limit * t + s.remainder) D
  have h2 := Nat.mod_lt (limit * t + s.remainder) hD
  have e : (limit * (t + u) + s.remainder) = D * ((limit * t + s.remainder) / D) +
      (limit * u + (limit * t + s.remainder) % D) := by rw [Nat.mul_add]; omega
  have e1 : (limit * (t + u) + s.remainder) / D = (limit * t + s.remainder) / D +
      (limit * u + (limit * t + s.remainder) % D) / D := by rw [e, Nat.mul_add_div hD]
  have e2 : (limit * (t + u) + s.remainder) % D = (limit * u + (limit * t + s.remainder) % D) % D := by
    rw [e, Nat.mul_add_mod]
  have whole : decay D limit (t + u) s =
      if s.filled ≤ (limit * (t + u) + s.remainder) / D then ⟨0, 0⟩
      else ⟨s.filled - (limit * (t + u) + s.remainder) / D, (limit * (t + u) + s.remainder) % D⟩ := by
    unfold decay; rw [ite_eq_right h0, ite_eq_right (by omega)]
  have first : decay D limit t s =
      if s.filled ≤ (limit * t + s.remainder) / D then ⟨0, 0⟩
      else ⟨s.filled - (limit * t + s.remainder) / D, (limit * t + s.remainder) % D⟩ := by
    unfold decay; rw [ite_eq_right h0, ite_eq_right ht]
  rw [whole, first, e1, e2]
  generalize (limit * t + s.remainder) / D = q at *
  generalize (limit * t + s.remainder) % D = r at *
  by_cases h3 : s.filled ≤ q
  · rw [ite_eq_left h3, zero, ite_eq_left (h3.trans (Nat.le_add_right _ _))]
  · rw [ite_eq_right h3]
    by_cases hu : u = 0
    · subst hu
      have hr : (limit * 0 + r) / D = 0 := by rw [Nat.mul_zero, Nat.zero_add]; exact Nat.div_eq_of_lt h2
      have hr' : (limit * 0 + r) % D = r := by rw [Nat.mul_zero, Nat.zero_add]; exact Nat.mod_eq_of_lt h2
      rw [hr, hr', Nat.add_zero, ite_eq_right h3]
      unfold decay
      rw [ite_eq_right (by dsimp only; omega), ite_eq_left rfl]
    · unfold decay
      dsimp only
      rw [ite_eq_right (by omega : ¬ s.filled - q = 0), ite_eq_right hu]
      generalize (limit * u + r) / D = q'
      by_cases h4 : s.filled - q ≤ q'
      · rw [ite_eq_left h4, ite_eq_left (by omega)]
      · rw [ite_eq_right h4, ite_eq_right (by omega)]
        congr 1
        omega

/-- **Repaying and draining commute**, so it doesn't matter that `record_repayment` doesn't drain first. The
two can only differ in the fraction kept by an empty bucket, which the next drain clears. -/
theorem repay_decay : (decay D limit t (repay amount s)).filled = (repay amount (decay D limit t s)).filled ∧
    decay D limit u (decay D limit t (repay amount s)) = decay D limit u (repay amount (decay D limit t s)) := by
  have key : (decay D limit t (repay amount s)).filled = (repay amount (decay D limit t s)).filled ∧
      ((decay D limit t (repay amount s)).filled ≠ 0 →
        decay D limit t (repay amount s) = repay amount (decay D limit t s)) := by
    unfold decay repay
    dsimp only
    generalize (limit * t + s.remainder) / D = q
    generalize (limit * t + s.remainder) % D = r
    by_cases h0 : s.filled = 0
    · rw [ite_eq_left (by omega), ite_eq_left h0]; simp
    by_cases h1 : s.filled - amount = 0
    · rw [ite_eq_left h1, ite_eq_right h0]
      refine ⟨?_, fun h => absurd rfl h⟩
      split
      · exact h1.symm
      · split <;> dsimp only <;> omega
    rw [ite_eq_right h1, ite_eq_right h0]
    by_cases ht : t = 0
    · rw [ite_eq_left ht, ite_eq_left ht]; exact ⟨rfl, fun _ => rfl⟩
    rw [ite_eq_right ht, ite_eq_right ht]
    by_cases h2 : s.filled - amount ≤ q
    · rw [ite_eq_left h2]
      refine ⟨?_, fun h => absurd rfl h⟩
      split <;> dsimp only <;> omega
    · rw [ite_eq_right h2, ite_eq_right (by omega)]
      dsimp only
      exact ⟨by omega, fun _ => by congr 1; omega⟩
  refine ⟨key.1, ?_⟩
  by_cases h : (decay D limit t (repay amount s)).filled = 0
  · have h' := key.1 ▸ h
    have e : ∀ x : State, x.filled = 0 → decay D limit u x = ⟨0, 0⟩ := fun x hx => by
      unfold decay; rw [ite_eq_left hx]
    rw [e _ h, e _ h']
  · rw [key.2 h]

/-- A borrow is allowed up to what `remaining` reports. -/
theorem borrow_iff (h : 0 < amount) :
    (borrow D limit t amount s).isSome ↔ amount ≤ remaining D limit t s := by
  unfold borrow remaining
  dsimp only
  split <;> simp only [Option.isSome_some, Option.isSome_none, true_iff, Bool.false_eq_true, false_iff] <;> omega

/-! ## Any series of borrows and repayments -/

inductive Event
  /-- `t` milliseconds after the last drain, at the limit of that moment. -/
  | borrow (limit t amount : ℕ)
  | repay (amount : ℕ)
  /-- A drain on its own, before the limit is changed. -/
  | drain (limit t : ℕ)

def step (D : ℕ) (s : State) : Event → Option State
  | .borrow limit t amount => borrow D limit t amount s
  | .repay amount => some (repay amount s)
  | .drain limit t => some (decay D limit t s)

def run (D : ℕ) : State → List Event → Option State
  | s, [] => some s
  | s, e :: es => (step D s e).bind fun s => run D s es

def Event.borrowed : Event → ℕ
  | .borrow _ _ amount => amount
  | _ => 0

def Event.repaid : Event → ℕ
  | .repay amount => amount
  | _ => 0

/-- What drains during the event, in units of `1 / D` of an atom. -/
def Event.drained : Event → ℕ
  | .borrow limit t _ => limit * t
  | .drain limit t => limit * t
  | .repay _ => 0

theorem step_level (hD : 0 < D) {s' : State} {e : Event} (hr : s.remainder < D) (h : step D s e = some s') :
    s.level D + e.borrowed * D ≤ s'.level D + e.repaid * D + e.drained ∧ s'.remainder < D := by
  cases e with
  | borrow limit t amount =>
    obtain ⟨h1, h2⟩ := decay_level (limit := limit) (t := t) hD hr
    have h3 := @decay_empty D limit t s
    unfold step borrow at h
    dsimp only at h
    split at h
    case isFalse => cases h
    case isTrue =>
      obtain rfl := Option.some.inj h
      refine ⟨?_, h2⟩
      unfold Event.borrowed Event.repaid Event.drained State.level at *
      dsimp only
      generalize decay D limit t s = x at *
      rw [Nat.add_mul]
      rcases Nat.eq_zero_or_pos x.filled with h4 | h4
      · rw [h3 h4]; rw [h3 h4] at h1; omega
      · have : D ≤ x.filled * D := Nat.le_mul_of_pos_left _ h4
        omega
  | repay amount =>
    obtain rfl := Option.some.inj h
    refine ⟨?_, hr⟩
    unfold Event.borrowed Event.repaid Event.drained State.level repay
    dsimp only
    rw [Nat.sub_mul]
    omega
  | drain limit t =>
    obtain rfl := Option.some.inj h
    obtain ⟨h1, h2⟩ := decay_level (limit := limit) (t := t) hD hr
    refine ⟨?_, h2⟩
    simp only [Event.borrowed, Event.repaid, Event.drained, Nat.zero_mul, Nat.add_zero]
    omega

theorem run_level (hD : 0 < D) : ∀ (es : List Event) {s s' : State}, s.remainder < D → run D s es = some s' →
    s.level D + (es.map Event.borrowed).sum * D ≤
      s'.level D + (es.map Event.repaid).sum * D + (es.map Event.drained).sum ∧ s'.remainder < D := by
  intro es
  induction es with
  | nil => intro s s' hr h; obtain rfl := Option.some.inj h; simp [hr]
  | cons e es ih =>
    intro s s' hr h
    obtain ⟨m, h1, h2⟩ := Option.bind_eq_some_iff.1 h
    obtain ⟨a1, a2⟩ := step_level hD hr h1
    obtain ⟨b1, b2⟩ := ih a2 h2
    refine ⟨?_, b2⟩
    simp only [List.map_cons, List.sum_cons, Nat.add_mul]
    omega

/-- **The limit on public borrowing.** Whatever happens before it, a borrow that goes through leaves the total
borrowed at most the limit at that moment, plus what drained since the start, plus what was repaid. -/
theorem borrowed_le (hD : 0 < D) {es : List Event} {s' : State} (hr : s.remainder < D)
    (h : run D s (es ++ [.borrow limit t amount]) = some s') :
    ((es.map Event.borrowed).sum + amount) * D ≤
      limit * D + (es.map Event.repaid).sum * D + ((es.map Event.drained).sum + limit * t) := by
  have h1 := (run_level hD _ hr h).1
  have h2 : s'.filled ≤ limit := by
    clear h1 hr
    induction es generalizing s with
    | nil =>
      obtain ⟨m, h3, h4⟩ := Option.bind_eq_some_iff.1 h
      obtain rfl := Option.some.inj h4
      unfold step borrow at h3
      dsimp only at h3
      split at h3
      · rename_i h5; obtain rfl := Option.some.inj h3; exact h5
      · cases h3
    | cons e es ih =>
      obtain ⟨m, -, h4⟩ := Option.bind_eq_some_iff.1 h
      exact ih h4
  have h3 : s'.level D ≤ limit * D := (Nat.sub_le _ _).trans (Nat.mul_le_mul_right _ h2)
  simp only [List.map_append, List.map_cons, List.map_nil, List.sum_append, List.sum_cons, List.sum_nil,
    Event.borrowed, Event.repaid, Event.drained, Nat.add_zero] at h1
  omega

/-- At one limit, **at most twice the limit is borrowed within a day**, net of what is repaid in it. -/
theorem day_le (hD : 0 < D) {es : List Event} {s' : State} (hr : s.remainder < D)
    (h : run D s (es ++ [.borrow limit t amount]) = some s')
    (hday : (es.map Event.drained).sum + limit * t ≤ limit * D) :
    (es.map Event.borrowed).sum + amount ≤ 2 * limit + (es.map Event.repaid).sum := by
  have h1 := borrowed_le hD hr h
  refine Nat.le_of_mul_le_mul_right ?_ hD
  have : (2 * limit + (es.map Event.repaid).sum) * D = limit * D + limit * D + (es.map Event.repaid).sum * D := by ring
  omega

/-- The borrowed side's daily cap, given the already converted virtual
reserve and the actual reserve in atoms. The caller selects the side.
Successful Rust conversions and the supplied depths are external premises. -/
def sideLimit (virtualAtoms curveAtoms bps : ℕ) : ℕ :=
  min virtualAtoms curveAtoms * bps / 10000

theorem sideLimit_bounds (virtualAtoms curveAtoms bps : ℕ) :
    let n := min virtualAtoms curveAtoms * bps
    let l := sideLimit virtualAtoms curveAtoms bps
    l * 10000 ≤ n ∧ n < (l + 1) * 10000 := by
  unfold sideLimit
  dsimp only
  omega

/-- When converting the virtual depth only saturates the integer result
at the atom maximum, the recorded curve reserve already enforces that
maximum. This is the single-state formula used by the replay. -/
theorem sideLimit_saturation {reserve maxAtoms : ℕ} (hr : reserve ≤ maxAtoms)
    (depth atom bps : ℕ) :
    sideLimit (min (depth / atom) maxAtoms) reserve bps =
      min (depth / atom) reserve * bps / 10000 := by
  simp only [sideLimit, min_assoc, min_eq_right hr]

/-- Compare the same stored bucket at the same evaluation time. Elapsed
time since the previous update can be nonzero. A smaller cap can drain
at most as much usage and leaves at most as much available capacity. -/
theorem remaining_mono {lo hi : ℕ} (h : lo ≤ hi) :
    remaining D lo t s ≤ remaining D hi t s := by
  have hq : (lo * t + s.remainder) / D ≤ (hi * t + s.remainder) / D :=
    Nat.div_le_div_right (Nat.add_le_add_right (Nat.mul_le_mul_right t h) _)
  have hf : (decay D hi t s).filled ≤ (decay D lo t s).filled := by
    unfold decay
    split
    · exact le_rfl
    split
    · exact le_rfl
    split <;> split <;> dsimp only <;> omega
  unfold remaining
  omega

/-- Conditional comparison only. There is no swap operation here. The
market transition must still establish the ordering of clipped depths
and preserve the bucket, its clock, side selection and rate. -/
theorem capacity_le_of_depth_le {v₀ c₀ v₁ c₁ bps : ℕ}
    (hd : min v₁ c₁ ≤ min v₀ c₀) :
    remaining D (sideLimit v₁ c₁ bps) t s ≤ remaining D (sideLimit v₀ c₀ bps) t s := by
  exact remaining_mono (Nat.div_le_div_right (Nat.mul_le_mul_right bps hd))

/-- On changing periods the stored fraction is rounded down. The reduction
is less than one tick of the new denominator and cannot create credit. -/
def rebase (oldPeriod newPeriod remainder : ℕ) : ℕ :=
  remainder * newPeriod / oldPeriod

theorem rebase_bounds {oldPeriod newPeriod remainder : ℕ}
    (ho : 0 < oldPeriod) (hn : 0 < newPeriod) (hr : remainder < oldPeriod) :
    rebase oldPeriod newPeriod remainder < newPeriod ∧
    rebase oldPeriod newPeriod remainder * oldPeriod ≤ remainder * newPeriod ∧
    remainder * newPeriod < rebase oldPeriod newPeriod remainder * oldPeriod + oldPeriod := by
  unfold rebase
  refine ⟨(Nat.div_lt_iff_lt_mul ho).2 ?_, Nat.div_mul_le_self _ _, Nat.lt_div_mul_add ho⟩
  rw [Nat.mul_comm newPeriod]
  exact Nat.mul_lt_mul_of_pos_right hr hn

/-- Changing the period preserves whole atoms of usage. Rescaling the
fraction can only increase the normalized level, by less than one tick
of the new period. This includes the empty-bucket case. -/
def changePeriod (oldPeriod newPeriod : ℕ) (s : State) : State :=
  { s with remainder := rebase oldPeriod newPeriod s.remainder }

theorem change_level {D' : ℕ} (ho : 0 < D) (hn : 0 < D') (hr : s.remainder < D) :
    s.level D * D' ≤ (changePeriod D D' s).level D' * D ∧
    (changePeriod D D' s).level D' * D < s.level D * D' + D := by
  have ⟨_, lo, hi⟩ := rebase_bounds ho hn hr
  simp only [State.level, changePeriod, Nat.sub_mul]
  rw [Nat.mul_right_comm s.filled D' D]
  omega

/-- Apply elapsed time at the old rate before changing the denominator.
The new level is no lower than that exact drained level, even if the
operator shortens the period while some capacity is in use. -/
theorem checkpoint_bound {D' : ℕ} (ho : 0 < D) (hn : 0 < D') (hr : s.remainder < D) :
    let next := changePeriod D D' (decay D limit t s)
    next.remainder < D' ∧
    (s.level D - limit * t) * D' ≤ next.level D' * D ∧
    next.level D' * D < (s.level D - limit * t) * D' + D := by
  have ⟨heq, rem⟩ := decay_level (limit := limit) (t := t) ho hr
  rw [← heq]
  exact ⟨(rebase_bounds ho hn rem).1, change_level ho hn rem⟩

/-- Scaling and flooring a supplied depth cannot exceed the configured
daily release rate. Actual bucket use also depends on earlier fractional
credit, changing depth and any principal repayments. -/
theorem funding_rate {v c bps period : ℕ} (valid : bps * 24 ≤ 5000 * period) :
    sideLimit v c bps * 10000 * 24 ≤ min v c * (5000 * period) := by
  unfold sideLimit
  refine (Nat.mul_le_mul_right 24 (Nat.div_mul_le_self _ _)).trans ?_
  rw [Nat.mul_assoc]
  exact Nat.mul_le_mul_left _ valid

end Bucket

end Dusk
