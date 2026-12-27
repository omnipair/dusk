import Dusk.Accounting.Margin
import Dusk.Arithmetic.Risk
import Mathlib.Analysis.SpecialFunctions.Pow.Real
import Mathlib.Analysis.Complex.ExponentialBounds

/-!
# What risk has observed

Debt is admitted at averages of past prices and depths, so that a price or a depth made for one
transaction counts for nothing. Here are `Risk::refreshed`, `cap_at_trade_start` and the ceiling on
the depth of a curve that follows an oracle (`transitions/oracle.rs`).

* `capped_value`: comparing an average with a price as a pair compares the values they stand for.
* `Side.refresh_same_slot`: inside one slot the symmetric average does not move and the directional one
  can only fall. `Side.refresh_average`: the average takes the price seen last time, not the current one.
* `Depths.refresh_le`, `Depths.refresh_same_slot`: the depth that admits debt is never above the current or
  the last observed depth, and inside one slot it can only fall.
* `Depths.climb`: with observations of at most `D`, after a time `T` it has closed at most
  `1 - 2^(-T/h)` of its distance to `D`, plus a billionth per refresh.
* `Ceiling.run_share`: no sequence of trades, deposits, withdrawals and losses raises the recognized tail
  behind one ordinary share. `Ceiling.depth_le`: recognized depth is never above the live depth.
* `Ceiling.reshape_share`: when the curve's shape changes, the recognized part of the tail stays the same
  up to rounding down.
-/

namespace Dusk

namespace Observed

open Risk

/-! ## The weight of the past -/

/-- `ema_decay_nad`: the weight of the old average after some slots, in billionths. -/
def weight (last current half : ℕ) : ℕ :=
  if current < last ∨ 2 ^ 64 ≤ (current - last) * 200 ∨ current = last ∨ half = 0 then 10 ^ 9
  else decay (2 ^ 128) (10 ^ 9) 5 (min ((current - last) * 200 * 693147180 / half) (2 ^ 63 - 1))

theorem weight_same (s half : ℕ) : weight s s half = 10 ^ 9 := by simp [weight]

theorem weight_le (last current half : ℕ) : weight last current half ≤ 10 ^ 9 := by
  unfold weight
  split
  · exact le_rfl
  · exact (decay_bounds (by norm_num) (by norm_num) _ _).1

/-- **The past never fades faster than its half-life says**, up to one billionth. -/
theorem le_weight {last current half : ℕ} (hh : 0 < half) :
    (2 : ℝ) ^ (-(((current - last) * 200 : ℕ) / half : ℝ)) - 1 / 10 ^ 9 ≤ (weight last current half : ℝ) / 10 ^ 9 := by
  have hh' : (0 : ℝ) < half := by exact_mod_cast hh
  have h9 : (0 : ℝ) < 10 ^ 9 := by norm_num
  have hone : ∀ t : ℕ, (2 : ℝ) ^ (-((t : ℝ) / half)) ≤ 1 := fun t =>
    Real.rpow_le_one_of_one_le_of_nonpos (by norm_num) (neg_nonpos.2 (by positivity))
  unfold weight
  split
  · have := hone ((current - last) * 200)
    rw [Nat.cast_pow, Nat.cast_ofNat, div_self h9.ne']
    linarith [div_pos one_pos h9]
  · generalize (current - last) * 200 = t
    generalize hx : min (t * 693147180 / half) (2 ^ 63 - 1) = x
    have h1 := (decay_bounds (N := 10 ^ 9) (W := 2 ^ 128) (by norm_num) (by norm_num) 5 x).2
    have h2 : (10 : ℝ) ^ 9 * Real.exp (-(x / (10 ^ 9 : ℕ) : ℝ)) - 1 < (decay (2 ^ 128) (10 ^ 9) 5 x : ℕ) := by
      have h3 := Nat.sub_one_lt_floor (((10 ^ 9 : ℕ) : ℝ) * Real.exp (-(x / (10 ^ 9 : ℕ) : ℝ)))
      rw [Nat.cast_pow, Nat.cast_ofNat] at h3
      have h4 : ((⌊(10 : ℝ) ^ 9 * Real.exp (-(x / ((10 : ℝ) ^ 9)))⌋₊ : ℕ) : ℝ) ≤
          (decay (2 ^ 128) (10 ^ 9) 5 x : ℕ) := by
        rw [Nat.cast_pow, Nat.cast_ofNat] at h1
        exact_mod_cast h1
      rw [Nat.cast_pow, Nat.cast_ofNat]
      linarith
    -- The program's logarithm of two is rounded down.
    have h5 : (x : ℝ) / 10 ^ 9 ≤ t / half * Real.log 2 := by
      have l1 := Real.log_two_gt_d9
      have h6 : (x : ℝ) ≤ (t * 693147180 : ℕ) / half := by
        rw [← hx]; exact (Nat.cast_le.2 (min_le_left _ _)).trans Nat.cast_div_le
      rw [div_le_iff₀ h9]
      refine h6.trans ?_
      push_cast
      rw [mul_div_right_comm, mul_assoc]
      refine mul_le_mul_of_nonneg_left ?_ (by positivity)
      linarith
    have h7 : (2 : ℝ) ^ (-((t : ℝ) / half)) ≤ Real.exp (-(x / (10 ^ 9 : ℕ) : ℝ)) := by
      rw [Real.rpow_def_of_pos (by norm_num), Nat.cast_pow, Nat.cast_ofNat]
      refine Real.exp_le_exp.2 ?_
      have : Real.log 2 * -((t : ℝ) / half) = -((t : ℝ) / half * Real.log 2) := by ring
      rw [this]
      exact neg_le_neg h5
    rw [le_div_iff₀ h9, sub_mul, div_mul_cancel₀ _ h9.ne']
    have h8 := mul_le_mul_of_nonneg_left h7 h9.le
    linarith

/-! ## Price averages -/

/-- `price_ema`, with its early returns: an unset side takes the observation, and no time or no
difference changes nothing. The pair is a value and a remainder in parts of `N`. -/
def track (N : ℤ) (e : ℤ × ℤ) (seen w : ℤ) : ℤ × ℤ :=
  if e.1 = 0 ∨ seen = 0 then (seen, 0)
  else if N ≤ w ∨ e = (seen, 0) then e
  else priceEma N e.1 e.2 seen w

/-- The smaller of an average and a price, compared as pairs. -/
def capped (e : ℤ × ℤ) (price : ℤ) : ℤ × ℤ := if e.1 < price ∨ e.1 = price ∧ e.2 ≤ 0 then e else (price, 0)

/-- **Pairs compare as the values they carry**, because a remainder stays within half a unit. -/
theorem capped_value {N : ℤ} (hN : 0 < N) {e : ℤ × ℤ} (h1 : -(N / 2) ≤ e.2) (h2 : e.2 < N / 2) (price : ℤ) :
    (capped e price).1 * N + (capped e price).2 = min (e.1 * N + e.2) (price * N) := by
  unfold capped
  rcases lt_trichotomy e.1 price with h | h | h
  · rw [ite_eq_left (Or.inl h), min_eq_left]
    have : (e.1 + 1) * N ≤ price * N := mul_le_mul_of_nonneg_right h hN.le
    have h3 : (e.1 + 1) * N = e.1 * N + N := by ring
    omega
  · rw [h]
    by_cases h3 : e.2 ≤ 0
    · rw [ite_eq_left (Or.inr ⟨rfl, h3⟩), min_eq_left (by omega), h]
    · rw [ite_eq_right (by omega), min_eq_right (by omega), add_zero]
  · rw [ite_eq_right (by omega), min_eq_right, add_zero]
    have : (price + 1) * N ≤ e.1 * N := mul_le_mul_of_nonneg_right h hN.le
    have h3 : (price + 1) * N = price * N + N := by ring
    omega

theorem capped_le (e : ℤ × ℤ) (price : ℤ) : (capped e price).1 ≤ price ∧ (capped e price).1 ≤ e.1 := by
  unfold capped
  split
  · rename_i h
    exact ⟨by omega, le_rfl⟩
  · rename_i h
    exact ⟨le_rfl, by dsimp only; omega⟩

/-- What risk keeps about one asset's price: both averages and the price seen last. -/
structure Side where
  average : ℤ × ℤ
  directional : ℤ × ℤ
  seen : ℤ
  deriving DecidableEq

/-- `observed_or_current`. -/
def Side.last (s : Side) (current : ℤ) : ℤ := if s.seen = 0 then current else s.seen

/-- `Risk::refreshed` for one asset, given the weights of the two averages. -/
def Side.refresh (s : Side) (N w wDir current : ℤ) : Side :=
  ⟨track N s.average (s.last current) w, capped (track N s.directional (s.last current) wDir) current, current⟩

/-- The symmetric average does not read the current price once one has been seen. -/
theorem Side.refresh_average {s : Side} (h : s.seen ≠ 0) (N w wDir : ℤ) (a b : ℤ) :
    (s.refresh N w wDir a).average = (s.refresh N w wDir b).average := by
  unfold Side.refresh Side.last
  dsimp only
  rw [ite_eq_right h, ite_eq_right h]

/-- **Inside one slot** the symmetric average stays and the directional one can only fall. -/
theorem Side.refresh_same_slot {s : Side} {N : ℤ} (h1 : s.average.1 ≠ 0) (h2 : s.directional.1 ≠ 0) (h3 : s.seen ≠ 0)
    (current : ℤ) :
    (s.refresh N N N current).average = s.average ∧
      (s.refresh N N N current).directional = capped s.directional current ∧
      (s.refresh N N N current).directional.1 ≤ s.directional.1 := by
  have hl : s.last current = s.seen := by unfold Side.last; rw [ite_eq_right h3]
  have ht : ∀ e : ℤ × ℤ, e.1 ≠ 0 → track N e s.seen N = e := fun e he => by
    unfold track
    rw [ite_eq_right (by tauto), ite_eq_left (Or.inl le_rfl)]
  unfold Side.refresh
  rw [hl, ht _ h1, ht _ h2]
  exact ⟨rfl, rfl, (capped_le _ _).2⟩

/-- The directional average is never above the current price. -/
theorem Side.refresh_directional (s : Side) (N w wDir current : ℤ) :
    (s.refresh N w wDir current).directional.1 ≤ current := (capped_le _ _).1

/-- An average moves from the old value toward the price seen last, never past it. -/
theorem track_between {N : ℤ} (hN : 0 < N) (he : N % 2 = 0) {e : ℤ × ℤ} (h1 : -(N / 2) ≤ e.2) (h2 : e.2 < N / 2)
    (h0 : e.1 ≠ 0) {seen w : ℤ} (hs : seen ≠ 0) (hw : 0 ≤ w) :
    min e.1 seen ≤ (track N e seen w).1 ∧ (track N e seen w).1 ≤ max e.1 seen := by
  unfold track
  rw [ite_eq_right (by tauto)]
  split
  · exact ⟨min_le_left _ _, le_max_left _ _⟩
  · rename_i h
    exact priceEma_between hN he hw (by omega) h1 h2

/-- `cap_at_trade_start`: after a trade that moved the price from `start` to `final`, the asset whose price rose
keeps the start as a cap. `quote` is the start as a price of the quote asset. -/
def capStart (b q : Side) (start final quote : ℤ) : Side × Side :=
  if start = 0 ∨ start = final then (b, q)
  else if start < final then ({ b with directional := capped b.directional start }, q)
  else (b, { q with directional := capped q.directional quote })

/-- It only lowers directional averages. -/
theorem capStart_le (b q : Side) (start final quote : ℤ) :
    let r := capStart b q start final quote
    r.1.directional.1 ≤ b.directional.1 ∧ r.2.directional.1 ≤ q.directional.1 ∧
      r.1.average = b.average ∧ r.2.average = q.average := by
  intro r
  simp only [r, capStart]
  split
  · exact ⟨le_rfl, le_rfl, rfl, rfl⟩
  split
  · exact ⟨(capped_le _ _).2, le_rfl, rfl, rfl⟩
  · exact ⟨le_rfl, (capped_le _ _).2, rfl, rfl⟩

/-! ## Depth -/

/-- The three depths that risk keeps. Zero means unset. -/
structure Depths where
  observed : ℕ
  average : ℕ
  admission : ℕ
  deriving DecidableEq

variable {N : ℕ}

/-- `Risk::refreshed` for the depths, given the weights of the average and of the admission depth. -/
def Depths.refresh (d : Depths) (N w wAdmission current : ℕ) : Depths :=
  let seen := if d.observed = 0 then current else d.observed
  ⟨current, if d.average = 0 then seen else ema N w d.average seen,
    min (min (if d.admission = 0 then seen else ema N wAdmission d.admission seen) seen) current⟩

/-- `apply_concentrated_curve_parameter_update`: a new shape takes the recognized depth from `before` to `after`
without any deposit, and the recorded depths move along. -/
def Depths.rescale (d : Depths) (before after : ℕ) : Depths :=
  if before = 0 then d else ⟨d.observed * after / before, d.average * after / before, d.admission * after / before⟩

/-- **A change of shape admits no debt**: the part of the recognized depth that counts is never larger afterwards,
and rounding costs it less than one unit. -/
theorem Depths.rescale_share (d : Depths) {before : ℕ} (h : 0 < before) (after : ℕ) :
    (d.rescale before after).admission * before ≤ d.admission * after ∧
      d.admission * after < ((d.rescale before after).admission + 1) * before := by
  unfold Depths.rescale
  rw [ite_eq_right h.ne']
  refine ⟨Nat.div_mul_le_self _ _, ?_⟩
  have := Nat.lt_div_mul_add (a := d.admission * after) h
  rw [add_mul, one_mul]
  exact this

/-- The depth seen last, or the current one before any. -/
def Depths.seen (d : Depths) (current : ℕ) : ℕ := if d.observed = 0 then current else d.observed

/-- The depth that admits debt is never above the current depth or the one seen last. -/
theorem Depths.refresh_le (d : Depths) (w v current : ℕ) :
    (d.refresh N w v current).admission ≤ current ∧ (d.refresh N w v current).admission ≤ d.seen current :=
  ⟨min_le_right _ _, (min_le_left _ _).trans (min_le_right _ _)⟩

/-- **Inside one slot** it can only fall, and the average does not move. -/
theorem Depths.refresh_same_slot {d : Depths} (hN : 0 < N) (h1 : d.average ≠ 0) (h2 : d.admission ≠ 0) (current : ℕ) :
    (d.refresh N N N current).average = d.average ∧ (d.refresh N N N current).admission ≤ d.admission := by
  have he : ∀ a b, ema N N a b = a := fun a b => by
    rw [ema_eq hN le_rfl, Nat.sub_self, mul_zero, zero_add, Nat.mul_div_cancel _ hN]
  unfold Depths.refresh
  dsimp only
  rw [ite_eq_right h1, ite_eq_right h2, he, he]
  exact ⟨rfl, (min_le_left _ _).trans (min_le_left _ _)⟩

/-- Once set it stays above zero, so it is never mistaken for unset. -/
theorem Depths.refresh_pos {d : Depths} {w v current : ℕ} (hv : v ≤ N) (hc : 0 < current) :
    0 < (d.refresh N w v current).admission := by
  unfold Depths.refresh
  dsimp only
  have hs : 0 < if d.observed = 0 then current else d.observed := by split <;> omega
  generalize (if d.observed = 0 then current else d.observed) = seen at *
  refine lt_min (lt_min ?_ hs) hc
  split
  · exact hs
  · rename_i h
    exact lt_of_lt_of_le (lt_min (Nat.pos_of_ne_zero h) hs) (ema_between hv).1

/-- One refresh keeps at least the weight's share of the distance to any higher depth. -/
theorem Depths.refresh_gap {d : Depths} {w v current D : ℕ} (hN : 0 < N) (hv : v ≤ N) (h0 : d.admission ≠ 0)
    (hD : d.seen current ≤ D) :
    ((D : ℝ) - d.admission) * (v / N) ≤ D - (d.refresh N w v current).admission := by
  have hN' : (0 : ℝ) < N := by exact_mod_cast hN
  have h1 : (d.refresh N w v current).admission ≤ ema N v d.admission (d.seen current) := by
    unfold Depths.refresh Depths.seen
    dsimp only
    rw [ite_eq_right h0]
    exact (min_le_left _ _).trans (min_le_left _ _)
  rw [ema_eq hN hv] at h1
  have h2 : ((d.refresh N w v current).admission : ℝ) ≤ (D * (N - v) + d.admission * v) / N := by
    refine (Nat.cast_le.2 h1).trans (Nat.cast_div_le.trans ?_)
    push_cast [Nat.cast_sub hv]
    refine div_le_div_of_nonneg_right ?_ hN'.le
    have h3 : (v : ℝ) ≤ N := by exact_mod_cast hv
    have h4 : ((d.seen current : ℕ) : ℝ) ≤ D := by exact_mod_cast hD
    have := mul_le_mul_of_nonneg_right h4 (sub_nonneg.2 h3)
    linarith
  have h5 : ((D : ℝ) * (N - v) + d.admission * v) / N = D - (D - d.admission) * (v / N) := by
    field_simp; ring
  linarith

/-- Refreshes one after another: the milliseconds since the last one, the weights and the current depth. -/
structure Tick where
  elapsed : ℕ
  weight : ℕ
  admissionWeight : ℕ
  current : ℕ

def Depths.run (N : ℕ) (d : Depths) : List Tick → Depths
  | [] => d
  | t :: ts => (d.refresh N t.weight t.admissionWeight t.current).run N ts

/-- **How fast admission depth can climb.** While no observation is above `D`, a time `T` closes at most
`1 - 2^(-T/half) + n/N` of the distance to `D` in `n` refreshes. A depth made for a transaction, a slot or
a few minutes therefore admits almost no debt. -/
theorem Depths.climb {half D : ℕ} (hN : 0 < N) :
    ∀ {ts : List Tick} {d : Depths}, d.admission ≠ 0 → d.observed ≤ D → d.observed ≠ 0 → d.admission ≤ D →
      (∀ t ∈ ts, 0 < t.current ∧ t.current ≤ D ∧ t.admissionWeight ≤ N ∧
        (2 : ℝ) ^ (-((t.elapsed : ℝ) / half)) - 1 / N ≤ (t.admissionWeight : ℝ) / N) →
      (d.run N ts).admission ≤ D ∧
      ((D : ℝ) - d.admission) * ((2 : ℝ) ^ (-(((ts.map Tick.elapsed).sum : ℕ) / half : ℝ)) - ts.length / N) ≤
        D - (d.run N ts).admission := by
  have hN' : (0 : ℝ) < N := by exact_mod_cast hN
  intro ts
  induction ts with
  | nil => intro d _ _ _ hA _; simp [Depths.run, hA]
  | cons t ts ih =>
    intro d h0 hD hne hA ht
    obtain ⟨c0, cD, hv, hp⟩ := ht t List.mem_cons_self
    have hseen : d.seen t.current = d.observed := by unfold Depths.seen; rw [ite_eq_right hne]
    have g := Depths.refresh_gap (D := D) (w := t.weight) (current := t.current) hN hv h0 (by rw [hseen]; exact hD)
    have hA1 : (d.refresh N t.weight t.admissionWeight t.current).admission ≤ D :=
      (Depths.refresh_le d _ _ _).1.trans cD
    obtain ⟨r1, r2⟩ := ih (d := d.refresh N t.weight t.admissionWeight t.current)
      (Depths.refresh_pos hv c0).ne' cD c0.ne' hA1 (fun s hs => ht s (List.mem_cons_of_mem _ hs))
    refine ⟨r1, ?_⟩
    change _ ≤ (D : ℝ) - ((d.refresh N t.weight t.admissionWeight t.current).run N ts).admission
    -- The exact shares multiply; the rounding adds up.
    have hsum : (2 : ℝ) ^ (-((((t :: ts).map Tick.elapsed).sum : ℕ) / half : ℝ)) =
        (2 : ℝ) ^ (-((t.elapsed : ℝ) / half)) * (2 : ℝ) ^ (-(((ts.map Tick.elapsed).sum : ℕ) / half : ℝ)) := by
      rw [← Real.rpow_add (by norm_num)]
      congr 1
      simp only [List.map_cons, List.sum_cons, Nat.cast_add]
      ring
    rw [hsum]
    have p1 : (2 : ℝ) ^ (-((t.elapsed : ℝ) / half)) ≤ 1 :=
      Real.rpow_le_one_of_one_le_of_nonpos (by norm_num) (neg_nonpos.2 (by positivity))
    have p0 : (0 : ℝ) < (2 : ℝ) ^ (-((t.elapsed : ℝ) / half)) := Real.rpow_pos_of_pos (by norm_num) _
    have q1 : (2 : ℝ) ^ (-(((ts.map Tick.elapsed).sum : ℕ) / half : ℝ)) ≤ 1 :=
      Real.rpow_le_one_of_one_le_of_nonpos (by norm_num) (neg_nonpos.2 (by positivity))
    generalize (2 : ℝ) ^ (-((t.elapsed : ℝ) / half)) = p at *
    generalize (2 : ℝ) ^ (-(((ts.map Tick.elapsed).sum : ℕ) / half : ℝ)) = q at *
    generalize ((d.refresh N t.weight t.admissionWeight t.current).run N ts).admission = z at *
    generalize (d.refresh N t.weight t.admissionWeight t.current).admission = y at *
    have hz : (z : ℝ) ≤ D := by exact_mod_cast r1
    have hx : (0 : ℝ) ≤ D - d.admission := sub_nonneg.2 (by exact_mod_cast hA)
    have en : ((t :: ts).length : ℝ) / N = ts.length / N + 1 / N := by rw [List.length_cons]; push_cast; ring
    rw [en]
    have e0 : (0 : ℝ) < 1 / N := by positivity
    have n0 : (0 : ℝ) ≤ ts.length / N := by positivity
    generalize (1 : ℝ) / N = ε at *
    generalize (ts.length : ℝ) / N = m at *
    generalize (t.admissionWeight : ℝ) / N = β at *
    rcases le_or_gt (q - m) 0 with hs | hs
    · -- The bound is already empty.
      have : p * q - (m + ε) ≤ 0 := by nlinarith
      nlinarith [mul_nonneg hx (neg_nonneg.2 this)]
    · have h1 : (D - d.admission) * β * (q - m) ≤ (D - y) * (q - m) := mul_le_mul_of_nonneg_right g hs.le
      have h2 : (p - ε) * (q - m) ≤ β * (q - m) := mul_le_mul_of_nonneg_right hp hs.le
      have h3 : p * q - (m + ε) ≤ (p - ε) * (q - m) := by nlinarith [mul_nonneg e0.le n0]
      calc (D - d.admission) * (p * q - (m + ε)) ≤ (D - d.admission) * (β * (q - m)) :=
            mul_le_mul_of_nonneg_left (h3.trans h2) hx
        _ ≤ (D - y) * (q - m) := by rw [← mul_assoc]; exact h1
        _ ≤ _ := r2

/-! ## The ceiling on oracle depth -/

/-- The tail that was recognized and the ordinary shares it was recorded for. No shares means unset. -/
structure Ceiling where
  tail : ℕ
  supply : ℕ
  deriving DecidableEq

variable {W : ℕ}

/-- The recorded tail at another number of ordinary shares. Beyond the word `W` it falls back to the live tail. -/
def Ceiling.at' (W : ℕ) (c : Ceiling) (supply current : ℕ) : ℕ :=
  if c.tail * supply / c.supply < W then c.tail * supply / c.supply else current

/-- `checkpoint_oracle_risk_depth`: `total` is the whole supply, `supply` the ordinary shares, `current` the live
tail. -/
def Ceiling.checkpoint (W : ℕ) (c : Ceiling) (total supply current : ℕ) (loss : Bool) : Ceiling :=
  if total ≤ 1000 then ⟨0, 0⟩
  else if c.supply = 0 then ⟨current, supply⟩
  else ⟨if loss then min (c.at' W supply current) current else c.at' W supply current, supply⟩

/-- `recognized_oracle_depth`: the part of the live depth that the ceiling recognizes. -/
def Ceiling.depth (c : Ceiling) (tail total : ℕ) : ℕ :=
  if c.supply = 0 then total else total * min c.tail tail / tail

/-- Recognized depth is never above the live depth. -/
theorem Ceiling.depth_le (c : Ceiling) (tail total : ℕ) : c.depth tail total ≤ total := by
  unfold Ceiling.depth
  split
  · exact le_rfl
  · rw [mul_comm]
    exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (min_le_right _ _))

/-- Nor above the live depth's share of the recorded tail. -/
theorem Ceiling.depth_ceiling {c : Ceiling} (h : c.supply ≠ 0) (tail total : ℕ) :
    c.depth tail total * tail ≤ total * c.tail := by
  unfold Ceiling.depth
  rw [ite_eq_right h]
  exact (Nat.div_mul_le_self _ _).trans (Nat.mul_le_mul_left _ (min_le_left _ _))

/-- The recorded tail never rises per share, and rounding costs less than one unit of it. -/
theorem Ceiling.at_le {c : Ceiling} (h : 0 < c.supply) {supply current : ℕ} (hw : current < W) :
    c.at' W supply current * c.supply ≤ c.tail * supply ∧
      (c.tail * supply / c.supply < W → c.tail * supply < (c.at' W supply current + 1) * c.supply) := by
  unfold Ceiling.at'
  split
  · refine ⟨Nat.div_mul_le_self _ _, fun _ => ?_⟩
    have := Nat.lt_div_mul_add (a := c.tail * supply) h
    rw [add_mul, one_mul]
    exact this
  · rename_i h1
    refine ⟨?_, fun h2 => absurd h2 h1⟩
    refine le_trans (Nat.mul_le_mul_right _ (hw.le.trans (not_lt.1 h1))) (Nat.div_mul_le_self _ _)

/-- With the same shares and no loss, a checkpoint changes nothing: a dip in the live tail is forgotten when it ends. -/
theorem Ceiling.checkpoint_same {c : Ceiling} {total current : ℕ} (ht : 1000 < total) (h : 0 < c.supply)
    (hw : c.tail < W) : c.checkpoint W total c.supply current false = c := by
  unfold Ceiling.checkpoint Ceiling.at'
  rw [ite_eq_right (by omega), ite_eq_right h.ne', Nat.mul_div_cancel _ h, ite_eq_left hw]
  rfl

/-- `apply_concentrated_curve_parameter_update`: a new shape scales the recorded tail with the live one, from `old`
to `new`. -/
def Ceiling.reshape (c : Ceiling) (old new : ℕ) : Ceiling := ⟨c.tail * new / old, c.supply⟩

/-- A change of shape never raises the part of the live tail that is recognized, and rounding costs it less than one
unit. -/
theorem Ceiling.reshape_share (c : Ceiling) {old new : ℕ} (h : 0 < old) :
    (c.reshape old new).tail * old ≤ c.tail * new ∧ c.tail * new < ((c.reshape old new).tail + 1) * old := by
  refine ⟨Nat.div_mul_le_self _ _, ?_⟩
  have := Nat.lt_div_mul_add (a := c.tail * new) h
  rw [add_mul, one_mul]
  exact this

/-- A loss lowers the ceiling to the live tail. -/
theorem Ceiling.checkpoint_loss {c : Ceiling} {total supply current : ℕ} :
    (c.checkpoint W total supply current true).tail ≤ current := by
  unfold Ceiling.checkpoint
  split
  · exact Nat.zero_le _
  split
  · exact le_rfl
  · exact min_le_right _ _

/-- A checkpoint: the supplies, the live tail and whether a loss was recorded. -/
structure Mark where
  total : ℕ
  supply : ℕ
  current : ℕ
  loss : Bool

def Ceiling.run (W : ℕ) (c : Ceiling) : List Mark → Ceiling
  | [] => c
  | m :: ms => (c.checkpoint W m.total m.supply m.current m.loss).run W ms

/-- **No sequence of trades, deposits, withdrawals and losses raises the recognized tail behind one ordinary
share**, as long as the pool has more than its locked shares. -/
theorem Ceiling.run_share : ∀ {ms : List Mark} {c : Ceiling}, 0 < c.supply →
    (∀ m ∈ ms, 1000 < m.total ∧ 0 < m.supply ∧ m.current < W) →
    0 < (c.run W ms).supply ∧ (c.run W ms).tail * c.supply ≤ c.tail * (c.run W ms).supply := by
  intro ms
  induction ms with
  | nil => intro c h _; exact ⟨h, le_rfl⟩
  | cons m ms ih =>
    intro c h hm
    obtain ⟨m1, m2, m3⟩ := hm m List.mem_cons_self
    have hs : (c.checkpoint W m.total m.supply m.current m.loss).supply = m.supply := by
      unfold Ceiling.checkpoint
      rw [ite_eq_right (by omega), ite_eq_right h.ne']
    have ht : (c.checkpoint W m.total m.supply m.current m.loss).tail * c.supply ≤ c.tail * m.supply := by
      refine le_trans (Nat.mul_le_mul_right _ ?_) (Ceiling.at_le h (supply := m.supply) m3).1
      unfold Ceiling.checkpoint
      rw [ite_eq_right (by omega), ite_eq_right h.ne']
      dsimp only
      split
      · exact min_le_left _ _
      · exact le_rfl
    obtain ⟨r1, r2⟩ := ih (c := c.checkpoint W m.total m.supply m.current m.loss) (by rw [hs]; exact m2)
      (fun x hx => hm x (List.mem_cons_of_mem _ hx))
    refine ⟨r1, ?_⟩
    change ((c.checkpoint W m.total m.supply m.current m.loss).run W ms).tail * c.supply ≤ _
    rw [hs] at r2
    refine Nat.le_of_mul_le_mul_right (c := m.supply) ?_ m2
    change _ ≤ c.tail * ((c.checkpoint W m.total m.supply m.current m.loss).run W ms).supply * m.supply
    generalize ((c.checkpoint W m.total m.supply m.current m.loss).run W ms).tail = t2 at *
    generalize ((c.checkpoint W m.total m.supply m.current m.loss).run W ms).supply = s2 at *
    generalize (c.checkpoint W m.total m.supply m.current m.loss).tail = t1 at *
    calc t2 * c.supply * m.supply = t2 * m.supply * c.supply := by ring
      _ ≤ t1 * s2 * c.supply := Nat.mul_le_mul_right _ r2
      _ = t1 * c.supply * s2 := by ring
      _ ≤ c.tail * m.supply * s2 := Nat.mul_le_mul_right _ ht
      _ = _ := by ring

end Observed

end Dusk
