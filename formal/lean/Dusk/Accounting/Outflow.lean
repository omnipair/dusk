import Dusk.Arithmetic.MulDiv
import Mathlib.Analysis.Complex.ExponentialBounds
import Mathlib.Analysis.SpecialFunctions.Exponential
import Mathlib.Analysis.SpecialFunctions.Pow.Real
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Positivity
import Mathlib.Tactic.Ring

/-!
# The outflow breaker

`transitions/outflow.rs`. A meter has a level, raised by every metered outflow and drained by the
cap over its configured period, and a floor that follows the vault balances and sizes the cap. Levels, floors
and caps are in billionths of an atom.

* `outflow_le`: over any stretch of time the outflow is at most the limit at the last outflow plus
  what drained. `window_le` uses a fixed period. `policy_window` permits changing refill rates.
* `nextFloor_between`, `nextFloor_rise`: a floor stays between its old value and the balance that
  stood, and moves up only by the part that the elapsed time allows.
* `cap_operator`: an operator can slow exits but not stop them.
* `over_iff`, `over_limit`, `over_of_limit`: the comparison without division against the published limit: exact for exits, within one unit on the default lane. `lane_bounds` covers all configured shares.
* `room_iff`: a payout passes the meter exactly when it is at most `payout_room`.
* `decay_near`: the breaker's own decay factor is within 115 billionths of the exact one.
-/

namespace Dusk

namespace Outflow

variable {N : ℕ}

/-! ## Caps and limits -/

/-- `cap_scaled`: the burst cap times 10,000. `operator` is the operator's cap in atoms, zero for
none, and `share` the effective share in basis points. -/
def capScaled (N share operator floor : ℕ) : ℕ :=
  if floor = 0 then 0
  else max (if operator = 0 then floor * share else min (floor * share) (max (operator * (N * 10000)) (floor * 500)))
    (N * 10000)

/-- `cap_nad`. -/
def cap (N share operator floor : ℕ) : ℕ := capScaled N share operator floor / 10000

/-- `limit_nad`; `lane` is 10,000 or, for borrows and payouts, 7,500 basis points. -/
def limit (N share operator floor lane : ℕ) : ℕ := cap N share operator floor * lane / 10000

/-- The check in `commit_outflows` compares without dividing. For exits (the whole cap) it refuses
exactly the levels above the limit that users are shown. -/
theorem over_iff {share operator floor level : ℕ} :
    capScaled N share operator floor * 10000 < level * (10000 * 10000) ↔ limit N share operator floor 10000 < level := by
  unfold limit cap
  generalize capScaled N share operator floor = c
  omega

/-- On either lane the check never refuses a level at or below the limit users are shown. -/
theorem over_limit {share operator floor lane level : ℕ} (hl : lane = 10000 ∨ lane = 7500) :
    capScaled N share operator floor * lane < level * (10000 * 10000) → limit N share operator floor lane < level := by
  unfold limit cap
  generalize capScaled N share operator floor = c
  rcases hl with rfl | rfl <;> omega

/-- On the 75% lane the shown limit is floored twice, so the check refuses every level more than one
unit above it, and may accept a level one unit above it. -/
theorem over_of_limit {share operator floor lane level : ℕ} (hl : lane = 10000 ∨ lane = 7500) :
    limit N share operator floor lane + 1 < level → capScaled N share operator floor * lane < level * (10000 * 10000) := by
  unfold limit cap
  generalize capScaled N share operator floor = c
  rcases hl with rfl | rfl <;> omega

/-- That unit is real: at 75% a level one unit above the shown limit passes the check. -/
example : ¬ (15000 * 7500 < 1 * (10000 * 10000)) ∧ 15000 / 10000 * 7500 / 10000 < 1 := by decide

/-- However low the operator sets its cap, each burst keeps 5% of the floor, or the protocol's share
if that is lower. -/
theorem cap_operator {share operator floor : ℕ} : floor * min share 500 ≤ capScaled N share operator floor := by
  unfold capScaled
  split
  · rename_i h; simp [h]
  · refine le_trans ?_ (le_max_left _ _)
    have h1 : floor * min share 500 ≤ floor * share := Nat.mul_le_mul_left _ (min_le_left _ _)
    have h2 : floor * min share 500 ≤ floor * 500 := Nat.mul_le_mul_left _ (min_le_right _ _)
    split
    · exact h1
    · exact le_min h1 (h2.trans (le_max_right _ _))

/-- The cap is the protocol's share of the floor at most, or a single atom. -/
theorem cap_le {share operator floor : ℕ} : capScaled N share operator floor ≤ max (floor * share) (N * 10000) := by
  unfold capScaled
  split
  · exact Nat.zero_le _
  · refine max_le_max ?_ le_rfl
    split
    · exact le_rfl
    · exact min_le_left _ _

/-- `payout_room`: whole atoms that still fit under a limit. -/
def room (N limit level : ℕ) : ℕ := (limit - level) / N

/-- **A payout of the room or less is never refused**, and the room is the most that isn't. -/
theorem room_iff {limit level paid : ℕ} (hN : 0 < N) (h : level ≤ limit) :
    level + paid * N ≤ limit ↔ paid ≤ room N limit level := by
  unfold room
  rw [Nat.le_div_iff_mul_le hN]
  omega

/-! ## Levels -/

/-- The level after draining `released` and letting `out` leave. -/
def nextLevel (level released out : ℕ) : ℕ := level - released + out

/-- Whatever flows in meanwhile, the outflow of any `n` steps is at most the last level plus what
drained. -/
theorem outflow_le (level released out : ℕ → ℕ)
    (hstep : ∀ k, level (k + 1) = nextLevel (level k) (released k) (out k)) (n : ℕ) :
    ((List.range n).map out).sum ≤ level n + ((List.range n).map released).sum := by
  induction n with
  | zero => simp
  | succ n ih =>
    rw [List.range_succ, List.map_append, List.map_append, List.sum_append, List.sum_append, hstep n]
    simp only [nextLevel, List.map_cons, List.map_nil, List.sum_singleton]
    omega

/-- **The daily bound.** Take any stretch that ends with an outflow, with `top` the largest cap in
force: what left is at most `top · (1 + T / day)`. -/
theorem window_le {day top : ℕ} (level caps elapsed out : ℕ → ℕ)
    (hstep : ∀ k, level (k + 1) = nextLevel (level k) (caps k * elapsed k / day) (out k)) (n : ℕ)
    (hcap : ∀ k < n, caps k ≤ top) (hlast : level n ≤ top) :
    ((List.range n).map out).sum * day ≤ top * (day + ((List.range n).map elapsed).sum) := by
  have h1 := outflow_le level (fun k => caps k * elapsed k / day) out hstep n
  have h2 : ∀ m ≤ n, ((List.range m).map fun k => caps k * elapsed k / day).sum * day ≤
      top * ((List.range m).map elapsed).sum := by
    intro m
    induction m with
    | zero => intro _; simp
    | succ m ih =>
      intro hm
      rw [List.range_succ, List.map_append, List.map_append, List.sum_append, List.sum_append]
      simp only [List.map_cons, List.map_nil, List.sum_singleton]
      rw [Nat.add_mul, Nat.mul_add]
      refine Nat.add_le_add (ih (by omega)) ((Nat.div_mul_le_self _ _).trans ?_)
      exact Nat.mul_le_mul_right _ (hcap m (by omega))
  calc ((List.range n).map out).sum * day
      ≤ (level n + ((List.range n).map fun k => caps k * elapsed k / day).sum) * day := Nat.mul_le_mul_right _ h1
    _ ≤ top * day + top * ((List.range n).map elapsed).sum := by
        rw [Nat.add_mul]; exact Nat.add_le_add (Nat.mul_le_mul_right _ hlast) (h2 n le_rfl)
    _ = _ := by ring

/-! ## Configurable refill periods -/

/-- Zero means no emergency ceiling. A positive legacy value remains active. -/
def effectiveShare (normal emergency : ℕ) : ℕ :=
  if emergency = 0 then normal else min normal emergency

theorem share_bounds (normal emergency : ℕ) :
    effectiveShare normal emergency ≤ normal ∧
    (0 < emergency → effectiveShare normal emergency ≤ emergency) := by
  unfold effectiveShare
  split <;> omega

/-- Compare rates before rounding, as in the program's refill_terms.
For an active ceiling the faster refill is never chosen. -/
def release (burst period emergency day elapsed : ℕ) : ℕ :=
  if emergency * period < burst * day then emergency * elapsed / day
  else burst * elapsed / period

theorem rate_bound {a b p q : ℕ} (hp : 0 < p)
    (h : a * q ≤ b * p) (t : ℕ) : a * t / p * q ≤ b * t := by
  apply Nat.le_of_mul_le_mul_right _ hp
  calc
    _ = a * t / p * p * q := by ring
    _ ≤ a * t * q := Nat.mul_le_mul_right q (Nat.div_mul_le_self _ _)
    _ = a * q * t := by ring
    _ ≤ b * p * t := Nat.mul_le_mul_right _ h
    _ = b * t * p := by ring

theorem release_eq_min {burst period emergency day elapsed : ℕ}
    (hp : 0 < period) (hd : 0 < day) :
    release burst period emergency day elapsed =
      min (burst * elapsed / period) (emergency * elapsed / day) := by
  unfold release
  split
  · rename_i h
    exact (min_eq_right ((Nat.le_div_iff_mul_le hp).2 (rate_bound hd h.le elapsed))).symm
  · rename_i h
    exact (min_eq_left ((Nat.le_div_iff_mul_le hd).2 (rate_bound hp (le_of_not_gt h) elapsed))).symm

/-- If a burst already respects the emergency ceiling, refills at least
one day long always use the market rate. -/
theorem long_period {burst period emergency day elapsed : ℕ}
    (hc : burst ≤ emergency) (hp : day ≤ period) :
    release burst period emergency day elapsed = burst * elapsed / period := by
  exact ite_eq_right (not_lt_of_ge (Nat.mul_le_mul hc hp))

/-- Compare the exact cross-products used for the two operator settings.
This bounds a rate, not the total amount available after idle time. -/
theorem policy_rate {bps period maxDaily : ℕ} (hp : 0 < period)
    (valid : bps * 24 ≤ maxDaily * period) (hours : ℕ) :
    bps * hours / period * 24 ≤ maxDaily * hours :=
  rate_bound hp valid hours

/-- The lane comparison can differ from the twice-rounded displayed
limit by at most one internal unit for any allowed lane share. -/
theorem lane_bounds {scaled lane : ℕ} (hl : lane ≤ 10000) :
    scaled / 10000 * lane / 10000 ≤ scaled * lane / 100000000 ∧
    scaled * lane / 100000000 ≤ scaled / 10000 * lane / 10000 + 1 := by
  have lo := Nat.mul_le_mul_right lane (Nat.div_mul_le_self scaled 10000)
  have hi := Nat.mul_le_mul_right lane (Nat.lt_div_mul_add (a := scaled) (b := 10000) (by decide)).le
  rw [Nat.add_mul, Nat.mul_right_comm (scaled / 10000)] at hi
  rw [Nat.mul_right_comm (scaled / 10000)] at lo
  omega

/-- A changing market policy can be bounded by two independent maxima.
Use the largest applicable burst on the last step, and a common upper
bound on the refill rate across every interval, in the same meter units. -/
theorem policy_window {day burst daily : ℕ} (level released elapsed out : ℕ → ℕ)
    (hstep : ∀ k, level (k + 1) = nextLevel (level k) (released k) (out k))
    (n : ℕ) (hrate : ∀ k < n, released k * day ≤ daily * elapsed k)
    (hlast : level n ≤ burst) :
    ((List.range n).map out).sum * day ≤
      burst * day + daily * ((List.range n).map elapsed).sum := by
  have bound : ∀ m ≤ n, ((List.range m).map released).sum * day ≤
      daily * ((List.range m).map elapsed).sum := by
    intro m
    induction m with
    | zero => intro _; simp
    | succ m ih =>
      intro hm
      simp only [List.range_succ, List.map_append, List.map_singleton, List.sum_append,
        List.sum_singleton, Nat.add_mul, Nat.mul_add]
      exact Nat.add_le_add (ih (by omega)) (hrate m (by omega))
  refine (Nat.mul_le_mul_right day (outflow_le level released out hstep n)).trans ?_
  rw [Nat.add_mul]
  exact Nat.add_le_add (Nat.mul_le_mul_right _ hlast) (bound n le_rfl)

/-! ## Floors -/

/-- One floor step of `advance` for a floor already set: toward the balance `obs` that stood, with
the decay factors for falls and rises. `warm` is false during warmup, when the floor falls at
once. -/
def nextFloor (N fall rise : ℕ) (warm : Bool) (floor obs : ℕ) : ℕ :=
  if obs < floor then if warm then obs + (floor - obs) * fall / N else obs
  else obs - (obs - floor) * rise / N

theorem nextFloor_between {fall rise floor obs : ℕ} {warm : Bool} (hf : fall ≤ N) (hr : rise ≤ N) :
    min floor obs ≤ nextFloor N fall rise warm floor obs ∧ nextFloor N fall rise warm floor obs ≤ max floor obs := by
  have h1 : (floor - obs) * fall / N ≤ floor - obs := by
    apply Nat.div_le_of_le_mul; rw [Nat.mul_comm N]; exact Nat.mul_le_mul_left _ hf
  have h2 : (obs - floor) * rise / N ≤ obs - floor := by
    apply Nat.div_le_of_le_mul; rw [Nat.mul_comm N]; exact Nat.mul_le_mul_left _ hr
  unfold nextFloor
  generalize (floor - obs) * fall / N = a at *
  generalize (obs - floor) * rise / N = b at *
  split
  · split <;> omega
  · omega

/-- A balance that arrives lifts the floor by its unretained part only, rounded up. With no time
elapsed (`rise = N`) it lifts it by nothing. -/
theorem nextFloor_rise {fall rise floor obs : ℕ} {warm : Bool} (hN : 0 < N) (hr : rise ≤ N) (h : floor ≤ obs) :
    (nextFloor N fall rise warm floor obs - floor) * N < (obs - floor) * (N - rise) + N := by
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le h
  obtain ⟨w, rfl⟩ := Nat.exists_eq_add_of_le hr
  unfold nextFloor
  rw [ite_eq_right (by omega), Nat.add_sub_cancel_left, Nat.add_sub_cancel_left]
  have h1 := Nat.lt_div_mul_add (a := d * rise) hN
  have h2 : d * rise / (rise + w) ≤ d := by
    apply Nat.div_le_of_le_mul; rw [Nat.mul_comm (rise + w)]; exact Nat.mul_le_mul_left _ (Nat.le_add_right _ _)
  generalize d * rise / (rise + w) = q at *
  rw [show floor + d - q - floor = d - q by omega, Nat.sub_mul, Nat.mul_add d]
  have h3 : d * (rise + w) = d * rise + d * w := Nat.mul_add _ _ _
  omega

/-! ## The decay factor -/

/-- The loop of `decay_nad` over the terms `t, …, 1` of `e^(-y / N)`. -/
def fold (N y : ℕ) : ℕ → ℕ → ℕ
  | 0, s => s
  | t + 1, s => fold N y t (N - y * s / ((t + 1) * N))

/-- `decay_nad` after `t` milliseconds: whole half-lives shift, the rest uses eight terms.
`ln2` is the natural logarithm of two times `N`. -/
def decay (N ln2 t half : ℕ) : ℕ :=
  if 64 ≤ t / half then 0 else fold N (t % half * ln2 / half) 8 N / 2 ^ (t / half)

/-- One term: the rounding adds less than one unit, and an earlier error shrinks. -/
theorem step_near (hN : 0 < N) {y s t : ℕ} {H e : ℝ} (hy : y ≤ N) (hs : s ≤ N) (ht : 0 < t)
    (h : |(s : ℝ) - N * H| ≤ e) :
    N - y * s / (t * N) ≤ N ∧
      |((N - y * s / (t * N) : ℕ) : ℝ) - N * (1 - (y / N : ℝ) / t * H)| ≤ (y / N : ℝ) / t * e + 1 := by
  have hN' : (0 : ℝ) < N := by exact_mod_cast hN
  have ht' : (0 : ℝ) < t := by exact_mod_cast ht
  have hle : y * s / (t * N) ≤ N := by
    apply Nat.div_le_of_le_mul
    calc y * s ≤ N * N := Nat.mul_le_mul hy hs
      _ ≤ t * N * N := by nlinarith [Nat.mul_pos hN hN]
  refine ⟨Nat.sub_le _ _, ?_⟩
  rw [Nat.cast_sub hle]
  have h1 : ((y * s / (t * N) : ℕ) : ℝ) ≤ (y / N : ℝ) / t * s := by
    refine Nat.cast_div_le.trans (le_of_eq ?_)
    push_cast; field_simp
  have h2 : (y / N : ℝ) / t * s < ((y * s / (t * N) : ℕ) : ℝ) + 1 := by
    have := Nat.lt_div_mul_add (a := y * s) (b := t * N) (Nat.mul_pos ht hN)
    have h3 : ((y * s : ℕ) : ℝ) < ((y * s / (t * N) : ℕ) + 1) * ((t * N : ℕ) : ℝ) := by
      exact_mod_cast (by linarith : y * s < (y * s / (t * N) + 1) * (t * N))
    push_cast at h3
    rw [show (y / N : ℝ) / t * s = (y * s) / (t * N) by field_simp, div_lt_iff₀ (by positivity)]
    exact_mod_cast h3
  have hc : 0 ≤ (y / N : ℝ) / t := by positivity
  have h4 : |(y / N : ℝ) / t * (s - N * H)| ≤ (y / N : ℝ) / t * e := by
    rw [abs_mul, abs_of_nonneg hc]; exact mul_le_mul_of_nonneg_left h hc
  rw [abs_le] at h4 ⊢
  constructor <;> nlinarith [h4.1, h4.2]

/-! ## One meter -/

/-- `OutflowMeter`: `floor_init_slot` is one plus the slot at which the floor was set. -/
structure Meter where
  level : ℕ
  floor : ℕ
  init : ℕ
deriving DecidableEq, Repr

/-- `OutflowState::advance` for one meter that watched the balance `stood` since the slot `last`.
A slot is 200 ms; `day` is also the warm-up. -/
def Meter.advance (N ln2 day fall rise share operator last slot stood : ℕ) (m : Meter) : Meter :=
  let elapsed := if last = 0 then 0 else (slot - last) * 200
  if elapsed = 0 then m
  else
    let obs := stood * N
    let floor :=
      if m.init = 0 then (if 0 < obs then obs else m.floor)
      else nextFloor N (decay N ln2 elapsed fall) (decay N ln2 elapsed rise)
        (decide (day ≤ (slot - (m.init - 1)) * 200)) m.floor obs
    let init := if floor = 0 then 0 else if m.init = 0 ∧ 0 < obs then slot + 1 else m.init
    ⟨m.level - cap N share operator floor * elapsed / day, floor, init⟩

/-- Nothing done within a slot moves the clock. -/
theorem Meter.advance_same {ln2 day fall rise share operator slot stood : ℕ} {m : Meter} :
    m.advance N ln2 day fall rise share operator slot slot stood = m := by
  simp [Meter.advance]

/-- The level drains by the cap after the floor step, over the whole interval. -/
theorem Meter.advance_level {ln2 day fall rise share operator last slot stood : ℕ} {m : Meter} :
    (m.advance N ln2 day fall rise share operator last slot stood).level =
      m.level - cap N share operator (m.advance N ln2 day fall rise share operator last slot stood).floor *
        (if last = 0 then 0 else (slot - last) * 200) / day := by
  unfold Meter.advance
  dsimp only
  generalize (if last = 0 then 0 else (slot - last) * 200) = elapsed
  by_cases h : elapsed = 0
  · subst h; simp
  · rw [ite_eq_right h]

/-- The emergency capacity is the cap without an absolute operator limit.
Both terms retain the same one-atom minimum on a positive floor. -/
theorem emergency_burst {normal emergency operator floor : ℕ} (he : 0 < emergency) :
    cap N (effectiveShare normal emergency) operator floor ≤ cap N emergency 0 floor := by
  by_cases hf : floor = 0
  · simp [cap, capScaled, hf]
  apply Nat.div_le_div_right
  refine cap_le.trans ?_
  simp only [capScaled, hf, ite_false, ite_true]
  exact max_le_max (Nat.mul_le_mul_left _ ((share_bounds _ _).2 he)) le_rfl

/-- Model the configured meter from supplied terms. Floor evolution uses
the independent warmup clock. Compute usage from the original level, so
the auxiliary fixed-period step's drain is discarded. -/
def Meter.configured (N ln2 day warmup fall rise normal emergency period operator last slot stood : ℕ)
    (m : Meter) : Meter :=
  let share := effectiveShare normal emergency
  let next := m.advance N ln2 warmup fall rise share operator last slot stood
  let elapsed := if last = 0 then 0 else (slot - last) * 200
  let burst := cap N share operator next.floor
  let drained := if emergency = 0 then burst * elapsed / period
    else release burst period (cap N emergency 0 next.floor) day elapsed
  { next with level := m.level - drained }

theorem Meter.configured_same {ln2 day warmup fall rise normal emergency period operator slot stood : ℕ}
    {m : Meter} :
    m.configured N ln2 day warmup fall rise normal emergency period operator slot slot stood = m := by
  simp [Meter.configured, Meter.advance_same, release]

/-- This is the default-period specialization exercised by the retained recordings. -/
theorem Meter.default_eq {ln2 day fall rise normal emergency operator last slot stood : ℕ} {m : Meter} :
    m.configured N ln2 day day fall rise normal emergency day operator last slot stood =
    m.advance N ln2 day fall rise (effectiveShare normal emergency) operator last slot stood := by
  unfold Meter.configured
  dsimp only
  by_cases he : emergency = 0
  · rw [ite_eq_left he, ← Meter.advance_level]
  · rw [ite_eq_right he, long_period (emergency_burst (by omega)) le_rfl, ← Meter.advance_level]

/-- `1 - z/1·(1 - z/2·(… (1 - z/8)))`. -/
noncomputable def horner (z : ℝ) : ℕ → ℝ → ℝ
  | 0, h => h
  | t + 1, h => horner z t (1 - z / (t + 1 : ℕ) * h)

theorem horner_eq (z : ℝ) : horner z 8 1 = ∑ i ∈ Finset.range 9, (-z) ^ i / i.factorial := by
  simp only [horner, Finset.sum_range_succ, Finset.sum_range_zero, Nat.factorial]
  push_cast
  ring

/-- The eight terms are within `1.1e-7`, as the source comment says, up to `y / N = ln 2`. -/
theorem exp_near {z : ℝ} (h0 : 0 ≤ z) (h1 : z ≤ 6931471806 / 10 ^ 10) :
    |horner z 8 1 - Real.exp (-z)| ≤ 11 / 10 ^ 8 := by
  have h := Real.exp_bound (x := -z) (by rw [abs_neg, abs_of_nonneg h0]; linarith) (n := 10) (by norm_num)
  rw [abs_neg, abs_of_nonneg h0, Finset.sum_range_succ, ← horner_eq] at h
  have h2 : z ^ 9 ≤ (6931471806 / 10 ^ 10) ^ 9 := pow_le_pow_left₀ h0 h1 9
  have h3 : z ^ 10 ≤ (6931471806 / 10 ^ 10) ^ 10 := pow_le_pow_left₀ h0 h1 10
  have h4 : 0 ≤ z ^ 9 := by positivity
  have h5 : z ^ 10 * ((Nat.succ 10 : ℕ) / ((Nat.factorial 10 : ℕ) * (10 : ℕ) : ℝ)) ≤ 8 / 10 ^ 9 := by
    calc _ ≤ (6931471806 / 10 ^ 10 : ℝ) ^ 10 * ((Nat.succ 10 : ℕ) / ((Nat.factorial 10 : ℕ) * (10 : ℕ) : ℝ)) := by
          gcongr
      _ ≤ 8 / 10 ^ 9 := by norm_num [Nat.factorial]
  have h6 : (-z) ^ 9 / (Nat.factorial 9 : ℕ) = -(z ^ 9 / 362880) := by
    norm_num [Nat.factorial]; ring
  have h7 : z ^ 9 / 362880 ≤ 1018 / 10 ^ 10 := by
    calc z ^ 9 / 362880 ≤ (6931471806 / 10 ^ 10 : ℝ) ^ 9 / 362880 := by gcongr
      _ ≤ 1018 / 10 ^ 10 := by norm_num
  have h8 : 0 ≤ z ^ 9 / 362880 := by positivity
  rw [h6, abs_le] at h
  rw [abs_le]
  constructor <;> linarith [h.1, h.2]

/-- What the rounding of the remaining terms adds to an error `e`. -/
noncomputable def drift : ℕ → ℝ → ℝ
  | 0, e => e
  | t + 1, e => drift t (7 / 10 / (t + 1 : ℕ) * e + 1)

theorem fold_near (hN : 0 < N) {y : ℕ} (hy : (y : ℝ) / N ≤ 7 / 10) : ∀ (t s : ℕ) (h e : ℝ), s ≤ N → 0 ≤ e →
    |(s : ℝ) - N * h| ≤ e → |(fold N y t s : ℝ) - N * horner (y / N) t h| ≤ drift t e
  | 0, _, _, _, _, _, he => he
  | t + 1, s, h, e, hs, h0, he => by
    have hN' : (0 : ℝ) < N := by exact_mod_cast hN
    have hyN : y ≤ N := by
      rw [div_le_iff₀ hN'] at hy
      have : (y : ℝ) ≤ N := hy.trans (by linarith)
      exact_mod_cast this
    obtain ⟨h1, h2⟩ := step_near hN hyN hs (Nat.succ_pos t) he
    refine fold_near hN hy t _ _ _ h1 (by positivity) (h2.trans ?_)
    have h3 : (y / N : ℝ) / (t + 1 : ℕ) ≤ 7 / 10 / (t + 1 : ℕ) := by gcongr
    have := mul_le_mul_of_nonneg_right h3 h0
    linarith

theorem exp_sub_le {a b : ℝ} (h0 : 0 ≤ a) (h : a ≤ b) : Real.exp (-a) - Real.exp (-b) ≤ b - a := by
  have h1 := Real.one_sub_le_exp_neg (b - a)
  have h2 : Real.exp (-b) = Real.exp (-a) * Real.exp (-(b - a)) := by rw [← Real.exp_add]; congr 1; ring
  have h3 : Real.exp (-a) ≤ 1 := Real.exp_le_one_iff.2 (by linarith)
  have h4 : 0 ≤ Real.exp (-a) := (Real.exp_pos _).le
  rw [h2]
  nlinarith

/-- The breaker's decay factor is within 115 billionths of `2^(-t / half)`, for every elapsed time
and half-life. -/
theorem decay_near {t half : ℕ} (hh : 0 < half) :
    |(decay (10 ^ 9) 693147180 t half : ℝ) - 10 ^ 9 * (2 : ℝ) ^ (-(t / half : ℝ))| ≤ 115 := by
  have hh' : (0 : ℝ) < half := by exact_mod_cast hh
  have l1 := Real.log_two_gt_d9
  have l2 := Real.log_two_lt_d9
  have split : (t : ℝ) / half = (t / half : ℕ) + ((t % half : ℕ) : ℝ) / half := by
    have h : (t : ℝ) = half * (t / half : ℕ) + (t % half : ℕ) := by exact_mod_cast (Nat.div_add_mod t half).symm
    rw [eq_comm, ← sub_eq_zero]
    field_simp
    linarith
  have hr : ((t % half : ℕ) : ℝ) / half < 1 := by
    rw [div_lt_one hh']; exact_mod_cast Nat.mod_lt _ hh
  have hr0 : (0 : ℝ) ≤ ((t % half : ℕ) : ℝ) / half := by positivity
  have pow2 : (2 : ℝ) ^ (-(t / half : ℝ)) =
      Real.exp (-(((t % half : ℕ) : ℝ) / half * Real.log 2)) / 2 ^ (t / half) := by
    rw [split, neg_add, Real.rpow_add (by norm_num), Real.rpow_neg (by norm_num), Real.rpow_natCast,
      Real.rpow_def_of_pos (by norm_num), show Real.log 2 * -(((t % half : ℕ) : ℝ) / half) =
        -(((t % half : ℕ) : ℝ) / half * Real.log 2) by ring]
    exact inv_mul_eq_div _ _
  rw [pow2]
  generalize hq : t / half = k at *
  unfold decay
  rw [hq]
  have hexp : Real.exp (-(((t % half : ℕ) : ℝ) / half * Real.log 2)) ≤ 1 :=
    Real.exp_le_one_iff.2 (by nlinarith)
  have hexp0 := Real.exp_pos (-(((t % half : ℕ) : ℝ) / half * Real.log 2))
  split
  · rename_i h64
    have h1 : (2 : ℝ) ^ 64 ≤ 2 ^ k := pow_le_pow_right₀ (by norm_num) h64
    have h2 : 10 ^ 9 * (Real.exp (-(((t % half : ℕ) : ℝ) / half * Real.log 2)) / 2 ^ k) ≤ 1 := by
      rw [← mul_div_assoc, div_le_one (by positivity)]
      nlinarith
    have h3 : 0 ≤ 10 ^ 9 * (Real.exp (-(((t % half : ℕ) : ℝ) / half * Real.log 2)) / 2 ^ k) := by positivity
    rw [Nat.cast_zero, zero_sub, abs_neg, abs_of_nonneg h3]
    linarith
  · -- The argument of the series, rounded down, is within two billionths of the exact one.
    generalize hy : t % half * 693147180 / half = y
    have y1 : (y : ℝ) ≤ ((t % half : ℕ) : ℝ) / half * 693147180 := by
      rw [← hy]; refine Nat.cast_div_le.trans (le_of_eq ?_); push_cast; ring
    have y2 : ((t % half : ℕ) : ℝ) / half * 693147180 < y + 1 := by
      have h := Nat.lt_div_mul_add (a := t % half * 693147180) (b := half) hh
      rw [hy] at h
      have h' : ((t % half : ℕ) : ℝ) * 693147180 < (y + 1) * half := by exact_mod_cast (by linarith)
      rw [div_mul_eq_mul_div, div_lt_iff₀ hh']; exact h'
    generalize ((t % half : ℕ) : ℝ) / half = r at *
    have z0 : (0 : ℝ) ≤ y / (10 ^ 9 : ℕ) := by positivity
    have z1 : (y : ℝ) / (10 ^ 9 : ℕ) ≤ 6931471806 / 10 ^ 10 := by
      rw [div_le_iff₀ (by norm_num)]; push_cast; nlinarith
    have hf := fold_near (N := 10 ^ 9) (by norm_num) (y := y) (by linarith) 8 (10 ^ 9) 1 0 le_rfl le_rfl (by simp)
    have he := exp_near z0 z1
    have hd : drift 8 0 ≤ 21 / 10 := by norm_num [drift]
    have a1 : (y : ℝ) / (10 ^ 9 : ℕ) ≤ r * Real.log 2 := by
      rw [div_le_iff₀ (by norm_num)]; push_cast; nlinarith
    have a2 : r * Real.log 2 - (y : ℝ) / (10 ^ 9 : ℕ) ≤ 18 / 10 ^ 10 := by
      rw [sub_le_iff_le_add, ← sub_le_iff_le_add', le_div_iff₀ (by norm_num)]; push_cast; nlinarith
    have b1 := exp_sub_le z0 a1
    have b2 : Real.exp (-(r * Real.log 2)) ≤ Real.exp (-((y : ℝ) / (10 ^ 9 : ℕ))) :=
      Real.exp_le_exp.2 (by linarith)
    generalize fold (10 ^ 9) y 8 (10 ^ 9) = s at *
    generalize horner ((y : ℝ) / (10 ^ 9 : ℕ)) 8 1 = H at *
    generalize Real.exp (-((y : ℝ) / (10 ^ 9 : ℕ))) = E at *
    generalize Real.exp (-(r * Real.log 2)) = X at *
    have c : |(s : ℝ) - 10 ^ 9 * X| ≤ 114 := by
      push_cast at hf
      rw [abs_le] at hf he ⊢
      constructor <;> linarith [hf.1, hf.2, he.1, he.2]
    have two : (1 : ℝ) ≤ 2 ^ k := one_le_pow₀ (by norm_num)
    have d1 : ((s / 2 ^ k : ℕ) : ℝ) ≤ s / 2 ^ k := by
      refine Nat.cast_div_le.trans (le_of_eq ?_); push_cast; rfl
    have d2 : (s : ℝ) / 2 ^ k < ((s / 2 ^ k : ℕ) : ℝ) + 1 := by
      have h := Nat.lt_div_mul_add (a := s) (b := 2 ^ k) (by positivity)
      rw [div_lt_iff₀ (by positivity)]
      exact_mod_cast (by linarith : s < (s / 2 ^ k + 1) * 2 ^ k)
    have d3 : |(s : ℝ) / 2 ^ k - 10 ^ 9 * (X / 2 ^ k)| ≤ 114 := by
      rw [show (s : ℝ) / 2 ^ k - 10 ^ 9 * (X / 2 ^ k) = (s - 10 ^ 9 * X) / 2 ^ k by ring, abs_div,
        abs_of_pos (show (0 : ℝ) < 2 ^ k by positivity)]
      exact (div_le_self (abs_nonneg _) two).trans c
    rw [abs_le] at d3 ⊢
    constructor <;> linarith [d3.1, d3.2]

end Outflow

end Dusk
