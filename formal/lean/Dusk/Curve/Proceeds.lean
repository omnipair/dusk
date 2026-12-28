import Dusk.Curve.Integrity
import Dusk.Accounting.Recovery

/-! FV-000. Integer proceeds for a constant-product quote across a sequence of loss clips.
A quote is a fresh probe, not an executed trade on the path. Both endpoints use the same
gross input. Fee, settlement charge and bonus are explicit terms, whose authorization
must be checked separately. No oracle-guided or concentrated quote is assumed to be CPMM. -/

namespace Dusk.Integrity

/-- The amount actually payable in whole output atoms when a normalized CPMM
quote is rounded down. The unit is the number of normalized units per atom. -/
def atoms (x y d unit : ℕ) := y * d / ((x + d) * unit)

theorem atoms_interval {x y d unit : ℕ} (hx : 0 < x) (hu : 0 < unit) :
    (atoms x y d unit : ℚ) * unit ≤ out x y d ∧
    out x y d < ((atoms x y d unit : ℚ) + 1) * unit := by
  have hd : (0 : ℚ) < (x : ℚ) + d := by positivity
  have h : 0 < (x + d) * unit := by positivity
  unfold out atoms
  constructor
  · apply (le_div_iff₀ hd).mpr
    rw [mul_right_comm, mul_assoc]
    exact_mod_cast Nat.div_mul_le_self (y*d) ((x+d)*unit)
  · apply (div_lt_iff₀ hd).mpr
    rw [mul_right_comm, mul_assoc]
    exact_mod_cast (Nat.div_lt_iff_lt_mul h).mp (Nat.lt_succ_self (y*d / ((x+d)*unit)))

/-- Change caused solely by delivering a different amount to the same post-state curve.
Signed, so a higher charge does not create an extra positive allowance. -/
def repricing (x y d D : ℕ) : ℚ :=
  (y : ℚ) * x * ((D : ℚ) - d) / (((x : ℚ) + D) * ((x : ℚ) + d))

theorem repricing_exact {x : ℕ} (hx : 0 < x) (y d D : ℕ) :
    out x y D - out x y d = repricing x y d D := by
  have a : (0 : ℚ) < (x : ℚ) + D := by positivity
  have b : (0 : ℚ) < (x : ℚ) + d := by positivity
  unfold repricing out
  field_simp
  ring

def State.input (s : State) (base : Bool) := if base then s.x else s.y
def State.output (s : State) (base : Bool) := if base then s.y else s.x

variable {s t u : State} {m : Policy} {b q : ℕ} {base : Bool} {d : ℕ} {cost : ℚ}

theorem input_live (hs : s.live) (base : Bool) : 0 < s.input base := by
  cases base
  · exact hs.2
  · exact hs.1

/-- Only a change in the priced point can spend the per-clip allowance. -/
def clipCost (s t : State) (base : Bool) (d : ℕ) : ℚ :=
  if s.x = t.x ∧ s.y = t.y then 0 else
    (s.output base : ℚ) * d / (((s.input base : ℚ) + d) * ((t.input base : ℚ) + d))

theorem clip_quote (hs : s.live) (ht : t.live) (h : run m s (.keep b q) = some t)
    (base : Bool) (d : ℕ) :
    out (t.input base) (t.output base) d ≤
    out (s.input base) (s.output base) d + clipCost s t base d := by
  unfold clipCost
  split
  · rename_i e
    simp [State.input, State.output, e.1, e.2]
  cases base
  · exact (both_quotes hs ht h d).2
  · exact (both_quotes hs ht h d).1

/-- The budget is determined by the actual path at the original net input.
Require live intermediate states so no denominator can vanish. -/
inductive Clips (m : Policy) (base : Bool) (d : ℕ) : State → State → ℚ → Prop
  | start {s : State} (hs : s.live) : Clips m base d s s 0
  | step {s t u : State} {cost : ℚ} {b q : ℕ} (prev : Clips m base d s t cost) (h : run m t (.keep b q) = some u)
      (hu : u.live) : Clips m base d s u (cost + clipCost t u base d)

theorem clips_quote (h : Clips m base d s t cost) :
    s.live ∧ t.live ∧ out (t.input base) (t.output base) d ≤
    out (s.input base) (s.output base) d + cost := by
  induction h with
  | start hs => exact ⟨hs, hs, by simp⟩
  | step _ h hu ih =>
    obtain ⟨hs, ht, hi⟩ := ih
    refine ⟨hs, hu, ?_⟩
    have last := clip_quote ht hu h base d
    linarith

/-- One final conversion to atoms. Repeated loss clips do not get an extra
whole output atom per step. The budget may be tight, including zero. -/
theorem atoms_bound {x y X Y d D unit limit : ℕ}
    (hx : 0 < x) (hX : 0 < X) (hu : 0 < unit)
    (h : out X Y D ≤ out x y d + (limit : ℚ) * unit) :
    atoms X Y D unit ≤ atoms x y d unit + limit := by
  have lo := (atoms_interval (y := Y) (d := D) hX hu).1
  have hi := (atoms_interval (y := y) (d := d) hx hu).2
  by_contra! bad
  have gap : (atoms x y d unit : ℚ) + limit + 1 ≤ (atoms X Y D unit : ℚ) := by
    exact_mod_cast Nat.succ_le_of_lt bad
  have scaled := mul_le_mul_of_nonneg_right gap (Nat.cast_nonneg (α := ℚ) unit)
  linarith

/-- Both probes start with the same gross amount. All input charges are in input
atoms. A bonus is paid separately in output atoms. -/
structure Probe where
  fee : ℕ
  charge : ℕ
  bonus : ℕ

def Probe.net (p : Probe) (gross unit : ℕ) := (gross - (p.fee + p.charge)) * unit

/-- Net input gain in normalized units depends only on the change in input charges. -/
theorem net_difference {gross : ℕ} (i : ℕ) {before after : Probe}
    (hb : before.fee + before.charge ≤ gross) (ha : after.fee + after.charge ≤ gross) :
    (after.net gross i : ℚ) - before.net gross i =
      ((before.fee + before.charge : ℕ) - ((after.fee + after.charge : ℕ) : ℚ)) * i := by
  unfold Probe.net
  rw [Nat.cast_mul, Nat.cast_mul, Nat.cast_sub ha, Nat.cast_sub hb]
  ring

def proceeds (s : State) (base : Bool) (gross i o : ℕ) (p : Probe) :=
  atoms (s.input base) (s.output base) (p.net gross i) o + p.bonus

/-- A one-sided gross proceeds bound for both directions. Only the net-input
change is repriced. Neither the bonus nor its authorization is hidden in rounding. -/
theorem gross_bound {gross i o limit : ℕ} {before after : Probe}
    (ho : 0 < o)
    (hb : before.fee + before.charge ≤ gross) (ha : after.fee + after.charge ≤ gross)
    (path : Clips m base (before.net gross i) s t cost)
    (bound : cost + (t.output base : ℚ) * t.input base *
      (((before.fee + before.charge : ℕ) - ((after.fee + after.charge : ℕ) : ℚ)) * i) /
      (((t.input base : ℚ) + after.net gross i) * ((t.input base : ℚ) + before.net gross i))
      ≤ (limit : ℚ) * o) :
    proceeds t base gross i o after + before.bonus ≤
      proceeds s base gross i o before + after.bonus + limit := by
  obtain ⟨hs, ht, h⟩ := clips_quote path
  have hx := input_live hs base
  have hX := input_live ht base
  have change := repricing_exact hX (t.output base) (before.net gross i) (after.net gross i)
  unfold repricing at change
  rw [net_difference i hb ha] at change
  have k := atoms_bound (y := s.output base) (Y := t.output base)
    (d := before.net gross i) (D := after.net gross i) (limit := limit) hx hX ho (by linarith)
  unfold proceeds
  omega

/-- Nonnegative whole-atom allowance determined by curve coordinates and input
charges. This definition never reads a measured output or a reported bonus. -/
def allowance (t : State) (base : Bool) (gross i o : ℕ) (before after : Probe) (cost : ℚ) : ℕ :=
  ⌈(cost + repricing (t.input base) (t.output base) (before.net gross i) (after.net gross i)) / o⌉₊

theorem gross_atoms {gross i o : ℕ} {before after : Probe}
    (ho : 0 < o) (hb : before.fee + before.charge ≤ gross)
    (ha : after.fee + after.charge ≤ gross)
    (path : Clips m base (before.net gross i) s t cost) :
    proceeds t base gross i o after + before.bonus ≤ proceeds s base gross i o before +
      after.bonus + allowance t base gross i o before after cost := by
  apply gross_bound ho hb ha path
  unfold allowance repricing
  rw [net_difference i hb ha]
  exact (div_le_iff₀ (by positivity : (0 : ℚ) < o)).mp (Nat.le_ceil _)

/-- When the after-bonus follows the specified recovery schedule it is funded
by vault equity and capped by the matched input's value. All amounts on the
right of the inequality are expressed in whole output atoms. -/
theorem recovery_proceeds {gross i o debt claim exempt input equity num den : ℕ}
    {before after : Probe} (ho : 0 < o) (hb : before.fee + before.charge ≤ gross)
    (ha : after.fee + after.charge ≤ gross)
    (path : Clips m base (before.net gross i) s t cost)
    (schedule : after.bonus = Recovery.bonus debt claim exempt input equity num den) :
    proceeds t base gross i o after + before.bonus ≤ proceeds s base gross i o before +
      min equity (min (Recovery.gap debt claim exempt) input * num / den / 19) +
      allowance t base gross i o before after cost := by
  have h := gross_atoms ho hb ha path
  have cap : after.bonus ≤ min equity (min (Recovery.gap debt claim exempt) input * num / den / 19) := by
    rw [schedule]
    apply le_min Recovery.bonus_le
    apply (Nat.le_div_iff_mul_le (by decide : 0 < 19)).mpr
    rw [Nat.mul_comm]
    exact Recovery.bonus_fair
  exact h.trans (Nat.add_le_add_right (Nat.add_le_add_left cap _) _)

/-- A write-off recorded as an equal increment to debt and its exemption
cannot introduce a bonus when all other pricing inputs stay fixed. -/
theorem exempt_writeoff (debt claim exempt loss input equity num den : ℕ) :
    Recovery.quote (debt + loss) claim (exempt + loss) input equity num den =
    Recovery.quote debt claim exempt input equity num den := by
  have e : Recovery.gap (debt + loss) claim (exempt + loss) = Recovery.gap debt claim exempt := by
    unfold Recovery.gap
    omega
  unfold Recovery.quote
  rw [e]

end Dusk.Integrity
