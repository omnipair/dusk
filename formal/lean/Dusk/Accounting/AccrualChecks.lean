import Dusk.Accounting.Accrual
import Dusk.Accounting.Debt
import Dusk.Accounting.Interest
import Dusk.Arithmetic.MulDiv

/-!
# Accrual always completes

Interest accrues before anything else reads a debt, so an accrual that returned an error would
lock the market, repayments included. Here `accrue_risk_rate`, `bounded_accrual_index` and the
protocol's index carry every check and every plain operator of the Rust code, in `Res`.

* `accrueRes_eq`: with a valid configuration no stored rate, signal or idle time gives an error
  or a panic.
* `boundedRes_eq`, `boundedRes_zero`: the index step returns a value or asks for less time, and
  no time at all always fits. So the search in `accrue_side` ends with a step that fits.
* `Interest.protocolStep_bound`: the protocol's index stays below half of its `u128`.
* `Accrual.step_total`: the arithmetic of `accrue_side` as a whole returns from every valid state,
  and the state it leaves is valid again.
-/

namespace Dusk

namespace Rate

variable {t h start : ℕ}

/-! ## The factor -/

/-- The loop of `fractional_factor`. -/
def loopRes (x : ℕ) : ℕ → ℕ → ℕ → ℕ → Res ℕ
  | 0, _, _, sum => .ok sum
  | fuel + 1, n, term, sum =>
    pmul 128 scale n >>= fun d =>
    mulDiv term x d >>= fun term =>
    padd 128 sum term >>= fun sum =>
    if term = 0 then .ok sum else loopRes x fuel (n + 1) term sum

/-- `fractional_factor`. -/
def factorRes (t h : ℕ) : Res ℕ :=
  pmod t h >>= fun part =>
  pmul 128 ln2 part >>= fun p =>
  pdiv p h >>= fun x =>
  loopRes x 18 1 scale scale

theorem loopRes_eq {x : ℕ} (hx : x < 2 ^ 128) : ∀ fuel n term sum, 0 < n → n + fuel ≤ 19 →
    sum + loop scale x fuel n term < 2 ^ 128 →
    loopRes x fuel n term sum = .ok (sum + loop scale x fuel n term) := by
  intro fuel
  induction fuel with
  | zero => intro n term sum _ _ _; rfl
  | succ fuel ih =>
    intro n term sum hn hf hs
    have hd : scale * n < 2 ^ 128 := by
      have : scale * n ≤ scale * 19 := Nat.mul_le_mul_left _ (by omega)
      refine lt_of_le_of_lt this ?_
      unfold scale; norm_num
    have hd0 : 0 < scale * n := Nat.mul_pos scale_pos hn
    have e : loop scale x (fuel + 1) n term = if term * x / (scale * n) = 0 then 0
        else term * x / (scale * n) + loop scale x fuel (n + 1) (term * x / (scale * n)) := rfl
    rw [e] at hs ⊢
    unfold loopRes
    rw [pmul_ok hd, Res.ok_bind, mulDiv_eq hx hd0 hd]
    generalize term * x / (scale * n) = q at *
    by_cases h0 : q = 0
    · subst h0
      rw [ite_eq_left rfl] at hs ⊢
      rw [ite_eq_left (by norm_num), Res.ok_bind, padd_ok hs, Res.ok_bind, ite_eq_left rfl]
    · rw [ite_eq_right h0] at hs ⊢
      rw [ite_eq_left (by omega), Res.ok_bind, padd_ok (by omega), Res.ok_bind, ite_eq_right h0,
        ih (n + 1) q (sum + q) (Nat.succ_pos _) (by omega) (by rw [add_assoc]; exact hs), add_assoc]

theorem partialGrowth_le (hh : 0 < h) : partialGrowth t h ≤ 2 := by
  have hh' : (0 : ℝ) < h := by exact_mod_cast hh
  have hf1 : ((t % h : ℕ) : ℝ) / h ≤ 1 := by
    rw [div_le_one hh']; exact_mod_cast (Nat.mod_lt _ hh).le
  calc partialGrowth t h ≤ Real.exp (Real.log 2 * 1) :=
        Real.exp_le_exp.2 (mul_le_mul_of_nonneg_left hf1 (Real.log_nonneg (by norm_num)))
    _ = 2 := by rw [mul_one, Real.exp_log (by norm_num)]

theorem growthFactor_le (hh : 0 < h) : growthFactor t h ≤ 2 * scale := by
  have h1 := (growthFactor_bounds (t := t) hh).2
  have h2 := mul_le_mul_of_nonneg_left (partialGrowth_le (t := t) hh) (Nat.cast_nonneg (α := ℝ) scale)
  have h3 : (growthFactor t h : ℝ) ≤ ((2 * scale : ℕ) : ℝ) := by
    rw [Nat.cast_mul, Nat.cast_ofNat]; linarith
  exact_mod_cast h3

theorem factorRes_eq (hh : 0 < h) (hh' : h < 2 ^ 64) : factorRes t h = .ok (growthFactor t h) := by
  have hm := Nat.mod_lt t hh
  have hp : ln2 * (t % h) < 2 ^ 128 := by
    calc ln2 * (t % h) < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' (by unfold ln2; norm_num) (hm.trans hh')
      _ = 2 ^ 128 := by rw [← pow_add]
  have hf := growthFactor_le (t := t) hh
  have hs : 2 * scale < 2 ^ 128 := by unfold scale; norm_num
  unfold factorRes
  rw [pmod_ok hh.ne', Res.ok_bind, pmul_ok hp, Res.ok_bind, pdiv_ok hh.ne', Res.ok_bind]
  exact loopRes_eq (lt_of_le_of_lt (Nat.div_le_self _ _) hp) 18 1 scale scale one_pos le_rfl
    (lt_of_le_of_lt hf hs)

/-! ## One evolution -/

/-- `evolve`. -/
def evolveRes (start t h : ℕ) (rising : Bool) : Res ℕ :=
  pdiv t h >>= fun whole =>
  factorRes t h >>= fun f =>
  if rising then
    require (whole < 128) >>= fun _ =>
    cmul 128 start (shl 128 1 whole) >>= fun doubled => mulDiv doubled f scale
  else if 128 ≤ whole then .ok 0
  else mulDiv (start / 2 ^ whole) scale f

theorem factor_lt (hh : 0 < h) : growthFactor t h < 2 ^ 128 :=
  lt_of_le_of_lt (growthFactor_le hh) (by unfold scale; norm_num)

theorem evolveRes_up (hh : 0 < h) (hh' : h < 2 ^ 64) :
    evolveRes start t h true =
      if t / h < 128 ∧ rise start t h < 2 ^ 128 then .ok (rise start t h) else .err := by
  have hle : start * 2 ^ (t / h) ≤ rise start t h := by
    unfold rise
    rw [Nat.le_div_iff_mul_le scale_pos]
    exact Nat.mul_le_mul_left _ (growthFactor_bounds hh).1
  unfold evolveRes
  rw [pdiv_ok hh.ne', Res.ok_bind, factorRes_eq hh hh', Res.ok_bind, ite_eq_left rfl]
  by_cases hw : t / h < 128
  · have h1 : 1 * 2 ^ (t / h) < 2 ^ 128 := by
      rw [one_mul]; exact Nat.pow_lt_pow_right (by norm_num) hw
    rw [require_of hw, Res.ok_bind, shl_of_lt h1, one_mul]
    by_cases hd : start * 2 ^ (t / h) < 2 ^ 128
    · rw [cmul_ok hd, Res.ok_bind, mulDiv_eq (factor_lt hh) scale_pos (by unfold scale; norm_num)]
      change (if rise start t h < 2 ^ 128 then _ else _) = _
      by_cases hr : rise start t h < 2 ^ 128
      · rw [ite_eq_left hr, ite_eq_left ⟨hw, hr⟩]; rfl
      · rw [ite_eq_right hr, ite_eq_right (fun h => hr h.2)]
    · rw [cmul_err hd, Res.err_bind, ite_eq_right (fun h => hd (lt_of_le_of_lt hle h.2))]
  · rw [show require (t / h < 128) = .err by unfold require; rw [ite_eq_right hw], Res.err_bind,
      ite_eq_right (fun h => hw h.1)]

theorem evolveRes_down (hh : 0 < h) (hh' : h < 2 ^ 64) (hs : start < 2 ^ 128) :
    evolveRes start t h false = .ok (fall start t h) := by
  have hf := (growthFactor_bounds (t := t) hh).1
  have hle := (fall_bounds (start := start) (t := t) hh).1
  unfold evolveRes
  rw [pdiv_ok hh.ne', Res.ok_bind, factorRes_eq hh hh', Res.ok_bind, ite_eq_right (by decide)]
  by_cases hw : 128 ≤ t / h
  · have : start / 2 ^ (t / h) = 0 :=
      Nat.div_eq_of_lt (lt_of_lt_of_le hs (Nat.pow_le_pow_right (by norm_num) hw))
    rw [ite_eq_left hw]; unfold fall; rw [this, Nat.zero_mul, Nat.zero_div]
  · rw [ite_eq_right hw, mulDiv_eq (by unfold scale; norm_num) (scale_pos.trans_le hf) (factor_lt hh)]
    change (if fall start t h < 2 ^ 128 then _ else _) = _
    rw [ite_eq_left (lt_of_le_of_lt hle hs)]; rfl

/-! ## The crossing -/

/-- The bit loop of `half_life_crossing_ms`. -/
def bitsRes : ℕ → ℕ → ℕ → Res ℕ
  | 0, _, f => .ok f
  | k + 1, r, f =>
    pmul 128 r r >>= fun p =>
    pdiv p scale >>= fun q =>
    if 2 * scale ≤ q then bitsRes k (q / 2) (f ||| shl 128 1 k) else bitsRes k q f

theorem bitsRes_eq : ∀ k r f, k ≤ 32 → scale ≤ r → r < 2 * scale →
    bitsRes k r f = .ok (bits scale k r f) := by
  intro k
  induction k with
  | zero => intro r f _ _ _; rfl
  | succ k ih =>
    intro r f hk h1 h2
    have hsq : scale ≤ r * r / scale := by
      rw [Nat.le_div_iff_mul_le scale_pos]; exact Nat.mul_le_mul h1 h1
    have hsq2 : r * r / scale < 4 * scale := by
      rw [Nat.div_lt_iff_lt_mul scale_pos]
      calc r * r < (2 * scale) * (2 * scale) := Nat.mul_lt_mul'' h2 h2
        _ = _ := by ring
    have hp : r * r < 2 ^ 128 := by
      refine lt_of_lt_of_le (Nat.mul_lt_mul'' h2 h2) ?_
      unfold scale; norm_num
    have hk2 : 1 * 2 ^ k < 2 ^ 128 := by
      rw [one_mul]; exact Nat.pow_lt_pow_right (by norm_num) (by omega)
    unfold bitsRes bits
    rw [pmul_ok hp, Res.ok_bind, pdiv_ok scale_pos.ne', Res.ok_bind, shl_of_lt hk2, one_mul]
    generalize r * r / scale = q at *
    split
    · exact ih _ _ (by omega) (by omega) (by omega)
    · exact ih _ _ (by omega) hsq (by omega)

/-- The normalizing shift of `half_life_crossing_ms`. -/
def wholeRes (high low : ℕ) : Res ℕ :=
  psub (Nat.log2 high) (Nat.log2 low) >>= fun whole =>
  if high / 2 ^ whole < low then psub whole 1 else .ok whole

/-- The time from the whole bits and the `k` fractional bits of the logarithm. -/
def timeRes (k whole fraction h : ℕ) : Res ℕ :=
  padd 128 (shl 128 whole k) fraction >>= fun sum =>
  pmul 128 sum h >>= fun p =>
  if p / 2 ^ k < 2 ^ 64 then .ok (p / 2 ^ k) else .err

/-- The logarithm to `k` fractional bits, times the half-life. -/
def logRes (k whole high low h : ℕ) : Res ℕ :=
  mulDiv high scale (shl 128 low whole) >>= fun ratio =>
  bitsRes k ratio 0 >>= fun fraction => timeRes k whole fraction h

/-- `half_life_crossing_ms`. -/
def crossingRes (high low h : ℕ) : Res ℕ :=
  require (0 < low ∧ low ≤ high) >>= fun _ =>
  wholeRes high low >>= fun whole => logRes 32 whole high low h

theorem wholeRes_eq {high low : ℕ} (hl : 0 < low) (hle : low ≤ high) :
    wholeRes high low = .ok (wholePart high low) := by
  have hmono : Nat.log2 low ≤ Nat.log2 high := by
    have a := Nat.log2_self_le hl.ne'
    have b := Nat.lt_log2_self (n := high)
    by_contra hcon
    rw [not_le] at hcon
    have := Nat.pow_le_pow_right (show 0 < 2 by norm_num) (Nat.succ_le_of_lt hcon)
    rw [Nat.succ_eq_add_one] at this
    omega
  unfold wholeRes wholePart
  rw [psub_ok hmono, Res.ok_bind]
  dsimp only
  split
  · rename_i h1
    refine psub_ok (Nat.one_le_iff_ne_zero.2 fun h0 => ?_)
    rw [h0, pow_zero, Nat.div_one] at h1
    omega
  · rfl

theorem timeRes_eq {k w g : ℕ} (hk : k ≤ 32) (hw : w < 128) (hg : g < 2 ^ k) (hh' : h < 2 ^ 64)
    (hc : (w * 2 ^ k + g) * h / 2 ^ k < 2 ^ 64) :
    timeRes k w g h = .ok ((w * 2 ^ k + g) * h / 2 ^ k) := by
  have hk' : 2 ^ k ≤ 2 ^ 32 := Nat.pow_le_pow_right (by norm_num) hk
  have hsum : w * 2 ^ k + g < 2 ^ 39 := by
    calc w * 2 ^ k + g < w * 2 ^ k + 2 ^ k := Nat.add_lt_add_left hg _
      _ = (w + 1) * 2 ^ k := by ring
      _ ≤ 2 ^ 7 * 2 ^ 32 := Nat.mul_le_mul (by omega) hk'
      _ = 2 ^ 39 := by norm_num
  have h39 : (2 : ℕ) ^ 39 < 2 ^ 128 := by norm_num
  have hprod : (w * 2 ^ k + g) * h < 2 ^ 128 := by
    refine lt_of_lt_of_le (Nat.mul_lt_mul'' hsum hh') ?_
    norm_num
  unfold timeRes
  rw [shl_of_lt (lt_of_le_of_lt (Nat.le_add_right _ _) (hsum.trans h39)), padd_ok (hsum.trans h39),
    Res.ok_bind, pmul_ok hprod, Res.ok_bind, ite_eq_left hc]

theorem logRes_eq {k w high low : ℕ} (hk : k ≤ 32) (hl : 0 < low) (w1 : low * 2 ^ w ≤ high)
    (w2 : high < 2 * (low * 2 ^ w)) (hh : high < 2 ^ 128) (hh' : h < 2 ^ 64)
    (hc : (w * 2 ^ k + bits scale k (high * scale / (low * 2 ^ w)) 0) * h / 2 ^ k < 2 ^ 64) :
    logRes k w high low h =
      .ok ((w * 2 ^ k + bits scale k (high * scale / (low * 2 ^ w)) 0) * h / 2 ^ k) := by
  have hlw : 0 < low * 2 ^ w := by positivity
  have hw : w < 128 := by
    by_contra hcon
    rw [not_lt] at hcon
    have h1 := Nat.pow_le_pow_right (show 0 < 2 by norm_num) hcon
    have h2 := Nat.le_mul_of_pos_left (2 ^ w) hl
    omega
  have r1 : scale ≤ high * scale / (low * 2 ^ w) := by
    rw [Nat.le_div_iff_mul_le hlw, mul_comm]; exact Nat.mul_le_mul_right _ w1
  have r2 : high * scale / (low * 2 ^ w) < 2 * scale := by
    rw [Nat.div_lt_iff_lt_mul hlw]
    calc high * scale < 2 * (low * 2 ^ w) * scale := Nat.mul_lt_mul_of_pos_right w2 scale_pos
      _ = _ := by ring
  have hS : 2 * scale < 2 ^ 128 := by unfold scale; norm_num
  have hS' : scale < 2 ^ 128 := by unfold scale; norm_num
  have hlt : low * 2 ^ w < 2 ^ 128 := lt_of_le_of_lt w1 hh
  obtain ⟨g, g1, g2, -⟩ := bits_spec scale_pos k _ 0 r1 r2
  rw [Nat.zero_mul, Nat.zero_add] at g1
  have ratio : mulDiv high scale (shl 128 low w) = .ok (high * scale / (low * 2 ^ w)) := by
    rw [shl_of_lt hlt, mulDiv_eq hS' hlw hlt, ite_eq_left (r2.trans hS)]
  unfold logRes
  rw [ratio, Res.ok_bind, bitsRes_eq k _ _ hk r1 r2, Res.ok_bind]
  rw [g1] at hc ⊢
  exact timeRes_eq hk hw g2 hh' hc

theorem crossingRes_eq {high low : ℕ} (hl : 0 < low) (hle : low ≤ high) (hh : high < 2 ^ 128)
    (hh' : h < 2 ^ 64) (hc : crossing scale high low h < 2 ^ 64) :
    crossingRes high low h = .ok (crossing scale high low h) := by
  obtain ⟨w1, w2⟩ := wholePart_spec hl hle
  unfold crossingRes
  rw [require_of ⟨hl, hle⟩, Res.ok_bind, wholeRes_eq hl hle, Res.ok_bind]
  exact logRes_eq le_rfl hl w1 w2 hh hh' hc

/-! ## The areas -/

/-- The area under an exponential stretch. `K` is `RATE_TO_NAD`, `10 ^ 9`. -/
def areaRes (K change h : ℕ) : Res ℕ := pmul 128 h K >>= fun k => mulDiv change k ln2

theorem areaRes_eq {K change : ℕ} (hk : h * K < 2 ^ 128) (ha : change * (h * K) / ln2 < 2 ^ 128) :
    areaRes K change h = .ok (change * (h * K) / ln2) := by
  have h1 : 0 < ln2 := by unfold ln2; norm_num
  have h2 : ln2 < 2 ^ 128 := by unfold ln2; norm_num
  have hd := mulDiv_eq (v := change) hk h1 h2
  rw [ite_eq_left ha] at hd
  unfold areaRes
  rw [pmul_ok hk, Res.ok_bind, hd]

theorem flatRes_eq {K rate : ℕ} (hK : 0 < K) (hK' : K < 2 ^ 128) (ht : t < 2 ^ 128)
    (ha : rate * t / K < 2 ^ 128) : mulDiv rate t K = .ok (rate * t / K) := by
  rw [mulDiv_eq ht hK hK', ite_eq_left ha]

/-! ## The step -/

/-- The part of `accrue_risk_rate` that may meet a bound. -/
def untilRes (K start bound t h : ℕ) (rising : Bool) : Res (ℕ × ℕ) :=
  (if rising then crossingRes bound start h else crossingRes start bound h) >>= fun cross =>
  evolveRes start (min t cross) h rising >>= fun stop =>
  areaRes K (start - stop + (stop - start)) h >>= fun a =>
  (if cross ≤ t then psub t (min t cross) >>= fun rest => mulDiv bound rest K else .ok 0) >>= fun tail =>
  cadd 128 a tail >>= fun total => .ok (if cross ≤ t then bound else stop, total)

/-- `riseUntil` and `fallUntil` with a general scale for the area. -/
def untilValue (K start stop bound t h cross : ℕ) : ℕ × ℕ :=
  if cross ≤ t then (bound, (start - stop + (stop - start)) * (h * K) / ln2 + bound * (t - min t cross) / K)
  else (stop, (start - stop + (stop - start)) * (h * K) / ln2)

theorem untilRes_eq {K stop bound cross : ℕ} {rising : Bool} (hK : 0 < K) (hK' : K < 2 ^ 128)
    (hk : h * K < 2 ^ 128) (ht : t < 2 ^ 128)
    (hcross : (if rising then crossingRes bound start h else crossingRes start bound h) = .ok cross)
    (hstop : evolveRes start (min t cross) h rising = .ok stop)
    (hsum : (untilValue K start stop bound t h cross).2 < 2 ^ 128) :
    untilRes K start bound t h rising = .ok (untilValue K start stop bound t h cross) := by
  unfold untilRes
  unfold untilValue at hsum ⊢
  rw [hcross, Res.ok_bind, hstop, Res.ok_bind]
  generalize start - stop + (stop - start) = change at *
  by_cases hct : cross ≤ t
  · rw [ite_eq_left hct] at hsum
    dsimp only at hsum
    rw [ite_eq_left hct, ite_eq_left hct, ite_eq_left hct, psub_ok (min_le_left _ _), Res.ok_bind,
      areaRes_eq hk (lt_of_le_of_lt (Nat.le_add_right _ _) hsum), Res.ok_bind,
      flatRes_eq hK hK' (lt_of_le_of_lt (Nat.sub_le _ _) ht) (lt_of_le_of_lt (Nat.le_add_left _ _) hsum),
      Res.ok_bind, cadd_ok hsum, Res.ok_bind]
  · rw [ite_eq_right hct] at hsum
    dsimp only at hsum
    rw [ite_eq_right hct, ite_eq_right hct, ite_eq_right hct, areaRes_eq hk hsum, Res.ok_bind, Res.ok_bind,
      cadd_ok hsum, Res.ok_bind, Nat.add_zero]

theorem untilValue_rise {bound cross : ℕ} (hh : 0 < h) :
    untilValue (10 ^ 9) start (rise start (min t cross) h) bound t h cross = riseUntil start bound t h cross := by
  have hle := (rise_bounds (start := start) (t := min t cross) hh).1
  unfold untilValue riseUntil area flat
  rw [Nat.sub_eq_zero_of_le hle, Nat.zero_add]

theorem untilValue_fall {bound cross : ℕ} (hh : 0 < h) :
    untilValue (10 ^ 9) start (fall start (min t cross) h) bound t h cross = fallUntil start bound t h cross := by
  have hle := (fall_bounds (start := start) (t := min t cross) hh).1
  unfold untilValue fallUntil area flat
  rw [Nat.sub_eq_zero_of_le hle, Nat.add_zero]

/-! ## The areas fit -/

theorem flat_lt {rate : ℕ} (hr : rate ≤ ceilingRate) (ht : t < 2 ^ 64) : flat rate t < 2 ^ 128 := by
  have h1 := (flat_bounds rate t).2
  have h2 : (rate : ℝ) ≤ (2 ^ 64 - 1) * 10 ^ 9 := by rw [← ceilingRate_real]; exact_mod_cast hr
  have h3 : (t : ℝ) ≤ 2 ^ 64 - 1 := by
    have : ((t + 1 : ℕ) : ℝ) ≤ ((2 ^ 64 : ℕ) : ℝ) := by exact_mod_cast ht
    push_cast at this; linarith
  have h4 : (rate : ℝ) * t ≤ (2 ^ 64 - 1) * 10 ^ 9 * (2 ^ 64 - 1) :=
    mul_le_mul h2 h3 (Nat.cast_nonneg _) (by norm_num)
  have h5 : (flat rate t : ℝ) < 2 ^ 128 := by
    refine h1.trans_lt ?_
    rw [div_lt_iff₀ (by norm_num)]
    refine h4.trans_lt ?_
    norm_num
  exact_mod_cast h5

/-- The arithmetic of both cases: a stretch of `x` ms at a rate of at most `2 ^ 64 - 1`, then the
rest of `T` at a constant rate of at most the same. At the ceiling for the longest time less than
`2 ^ 65` is left. -/
theorem sum_lt {A B R C x T : ℝ} (hA : A ≤ R * x / 10 ^ 9 * (1 + 1 / 10 ^ 17) + 8) (hB : B ≤ C * (T - x) / 10 ^ 9)
    (hR : R ≤ (2 ^ 64 - 1) * 10 ^ 9) (hC : C ≤ (2 ^ 64 - 1) * 10 ^ 9) (hx0 : 0 ≤ x) (hxT : x ≤ T)
    (hx : x ≤ 106272000000) (hT : T ≤ 2 ^ 64 - 1) : A + B < 2 ^ 128 := by
  have h1 := mul_le_mul_of_nonneg_right hR hx0
  have h2 := mul_le_mul_of_nonneg_right hC (sub_nonneg.2 hxT)
  norm_num at hA hB h1 h2 hT ⊢
  linarith

theorem time_le (ht : t < 2 ^ 64) : (t : ℝ) ≤ 2 ^ 64 - 1 := by
  have : ((t + 1 : ℕ) : ℝ) ≤ ((2 ^ 64 : ℕ) : ℝ) := by exact_mod_cast ht
  push_cast at this; linarith

theorem stretch_le {cross : ℕ} (hh' : h ≤ 2592000000) (hcross : cross < 41 * h) :
    ((min t cross : ℕ) : ℝ) ≤ 106272000000 := by
  have h0 : min t cross ≤ cross := min_le_right _ _
  have : min t cross ≤ 106272000000 := by omega
  exact_mod_cast this

theorem ceiling_le {rate : ℕ} (hr : rate ≤ ceilingRate) : (rate : ℝ) ≤ (2 ^ 64 - 1) * 10 ^ 9 := by
  rw [← ceilingRate_real]; exact_mod_cast hr

theorem riseUntil_lt {bound cross : ℕ} (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start)
    (hb : bound ≤ ceilingRate) (hc : (start : ℝ) * (2 : ℝ) ^ ((cross : ℝ) / h) ≤ bound)
    (hcross : cross < 41 * h) (ht : t < 2 ^ 64) : (riseUntil start bound t h cross).2 < 2 ^ 128 := by
  have hhq : (0 : ℝ) < h := by exact_mod_cast hh
  have h1 := (rise_area (start := start) (t := min t cross) hh hh' hs).2
  have hP : (start : ℝ) * (2 : ℝ) ^ (((min t cross : ℕ) : ℝ) / h) ≤ (2 ^ 64 - 1) * 10 ^ 9 := by
    refine le_trans (mul_le_mul_of_nonneg_left ?_ (Nat.cast_nonneg _)) (hc.trans (ceiling_le hb))
    exact Real.rpow_le_rpow_of_exponent_le (by norm_num)
      (div_le_div_of_nonneg_right (by exact_mod_cast min_le_right t cross) hhq.le)
  have h4 := (flat_bounds bound (t - min t cross)).2
  rw [Nat.cast_sub (min_le_left _ _)] at h4
  have h5 : (area (rise start (min t cross) h - start) h : ℝ) + flat bound (t - min t cross) < 2 ^ 128 :=
    sum_lt (by linarith) h4 hP (ceiling_le hb) (Nat.cast_nonneg _) (by exact_mod_cast min_le_left t cross)
      (stretch_le hh' hcross) (time_le ht)
  have h6 : area (rise start (min t cross) h - start) h + flat bound (t - min t cross) < 2 ^ 128 := by
    exact_mod_cast h5
  unfold riseUntil
  dsimp only
  split
  · exact h6
  · exact lt_of_le_of_lt (Nat.le_add_right _ _) h6

theorem fallUntil_lt {bound cross : ℕ} (hs : start ≤ ceilingRate) (hb : bound ≤ ceilingRate)
    (hh' : h ≤ 2592000000) (hcross : cross < 41 * h)
    (hc : ∀ s, s ≤ cross → (area (start - fall start s h) h : ℝ) ≤ start * s / 10 ^ 9 * (1 + 1 / 10 ^ 17) + 8)
    (ht : t < 2 ^ 64) : (fallUntil start bound t h cross).2 < 2 ^ 128 := by
  have h1 := hc (min t cross) (min_le_right _ _)
  have h4 := (flat_bounds bound (t - min t cross)).2
  rw [Nat.cast_sub (min_le_left _ _)] at h4
  have h5 : (area (start - fall start (min t cross) h) h : ℝ) + flat bound (t - min t cross) < 2 ^ 128 :=
    sum_lt h1 h4 (ceiling_le hs) (ceiling_le hb) (Nat.cast_nonneg _) (by exact_mod_cast min_le_left t cross)
      (stretch_le hh' hcross) (time_le ht)
  have h6 : area (start - fall start (min t cross) h) h + flat bound (t - min t cross) < 2 ^ 128 := by
    exact_mod_cast h5
  unfold fallUntil
  dsimp only
  split
  · exact h6
  · exact lt_of_le_of_lt (Nat.le_add_right _ _) h6

/-- A change of rate is worth at most four times itself. -/
theorem area_le_four {change : ℕ} (hh' : h ≤ 2592000000) : area change h ≤ 4 * change := by
  unfold area
  have h1 : h * 10 ^ 9 ≤ 4 * ln2 := by unfold ln2; omega
  calc change * (h * 10 ^ 9) / ln2 ≤ change * (4 * ln2) / ln2 :=
        Nat.div_le_div_right (Nat.mul_le_mul_left _ h1)
    _ = 4 * change * ln2 / ln2 := by ring_nf
    _ = 4 * change := Nat.mul_div_cancel _ (by unfold ln2; norm_num)

/-! ## The function -/

/-- `accrue_risk_rate`, with `K = RATE_TO_NAD`. -/
def accrueRes (K : ℕ) (c : Bands) (previous : ℕ) (signal : Option ℕ) (utilization t : ℕ) : Res (ℕ × ℕ) :=
  require c.Valid >>= fun _ =>
  require (utilization ≤ 10000) >>= fun _ =>
  if t = 0 then .ok (previous, 0)
  else
    match c.move signal utilization with
    | .hold => mulDiv (clampRate previous) t K >>= fun a => .ok (clampRate previous, a)
    | .up =>
      match evolveRes (clampRate previous) t c.halfLife true with
      | .ok stop =>
        if stop ≤ ceilingRate then
          psub stop (clampRate previous) >>= fun change =>
          areaRes K change c.halfLife >>= fun a => .ok (stop, a)
        else untilRes K (clampRate previous) ceilingRate t c.halfLife true
      | .err => untilRes K (clampRate previous) ceilingRate t c.halfLife true
      | .panic => .panic
    | .down => untilRes K (clampRate previous) floorRate t c.halfLife false

theorem ceilingRate_lt : ceilingRate < 2 ^ 95 := by unfold ceilingRate; norm_num

theorem untilRes_up (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start) (hs' : start ≤ ceilingRate)
    (ht : t < 2 ^ 64) : untilRes (10 ^ 9) start ceilingRate t h true =
      .ok (riseUntil start ceilingRate t h (crossing scale ceilingRate start h)) := by
  have h0 : 0 < start := lt_of_lt_of_le (by unfold floorRate; norm_num) hs
  have hh64 : h < 2 ^ 64 := lt_of_le_of_lt hh' (by norm_num)
  have hc128 : ceilingRate < 2 ^ 128 := ceilingRate_lt.trans (by norm_num)
  have hlt := crossing_lt hh hs hs' le_rfl
  have hc := crossing_le scale_pos h0 hs' hh
  have hrise : ∀ s, s ≤ crossing scale ceilingRate start h → rise start s h ≤ ceilingRate :=
    fun s hs => rise_le_ceiling h0 hs' hh hs
  have hres : crossingRes ceilingRate start h = .ok (crossing scale ceilingRate start h) :=
    crossingRes_eq h0 hs' hc128 hh64 (by omega)
  have hsum := riseUntil_lt hh hh' hs le_rfl hc hlt ht
  generalize crossing scale ceilingRate start h = cross at *
  have hw : min t cross / h < 128 := by
    rw [Nat.div_lt_iff_lt_mul hh]
    have := min_le_right t cross
    omega
  rw [← untilValue_rise hh] at hsum ⊢
  refine untilRes_eq (by norm_num) (by norm_num) (by omega) (by omega) ?_ ?_ hsum
  · rw [ite_eq_left rfl, hres]
  · rw [evolveRes_up hh hh64, ite_eq_left ⟨hw, lt_of_le_of_lt (hrise _ (min_le_right _ _)) hc128⟩]

theorem untilRes_down (hh : 0 < h) (hh' : h ≤ 2592000000) (hs : floorRate ≤ start) (hs' : start ≤ ceilingRate)
    (ht : t < 2 ^ 64) : untilRes (10 ^ 9) start floorRate t h false =
      .ok (fallUntil start floorRate t h (crossing scale start floorRate h)) := by
  have h0 : 0 < floorRate := by unfold floorRate; norm_num
  have hh64 : h < 2 ^ 64 := lt_of_le_of_lt hh' (by norm_num)
  have hs128 : start < 2 ^ 128 := lt_of_le_of_lt hs' (ceilingRate_lt.trans (by norm_num))
  have hlt := crossing_lt hh le_rfl hs hs'
  have hres : crossingRes start floorRate h = .ok (crossing scale start floorRate h) :=
    crossingRes_eq h0 hs hs128 hh64 (by omega)
  have hsum := fallUntil_lt hs' floor_le_ceiling hh' hlt (fun s hsc => (fall_area hh hh' hs hsc).2) ht
  generalize crossing scale start floorRate h = cross at *
  rw [← untilValue_fall hh] at hsum ⊢
  refine untilRes_eq (by norm_num) (by norm_num) (by omega) (by omega) ?_ ?_ hsum
  · rw [ite_eq_right (by decide), hres]
  · exact evolveRes_down hh hh64 hs128

/-- **The rate step always completes.** With a valid configuration, whatever rate is stored and
however long the market was idle, `accrue_risk_rate` returns the model's rate and interest. -/
theorem accrueRes_eq {c : Bands} {previous utilization : ℕ} {signal : Option ℕ} (hc : c.Valid)
    (hu : utilization ≤ 10000) (ht : t < 2 ^ 64) :
    accrueRes (10 ^ 9) c previous signal utilization t = .ok (accrue c previous signal utilization t) := by
  have hh := hc.halfLife_pos
  have hh' := hc.2.2.2.2.2
  have hh64 : c.halfLife < 2 ^ 64 := lt_of_le_of_lt hh' (by norm_num)
  have ht128 : t < 2 ^ 128 := ht.trans (by norm_num)
  obtain ⟨hb1, hb2⟩ := clampRate_bounds (previous := previous)
  unfold accrueRes accrue
  rw [require_of hc, Res.ok_bind, require_of hu, Res.ok_bind]
  by_cases h0 : t = 0
  · rw [ite_eq_left h0, ite_eq_left h0]
  rw [ite_eq_right h0, ite_eq_right h0]
  dsimp only
  rw [show min (max previous floorRate) ceilingRate = clampRate previous from rfl]
  generalize clampRate previous = start at *
  cases c.move signal utilization <;> dsimp only
  · have hup := untilRes_up hh hh' hb1 hb2 ht
    rw [evolveRes_up hh hh64]
    by_cases h1 : t / c.halfLife < 128 ∧ rise start t c.halfLife < 2 ^ 128
    · rw [ite_eq_left h1]
      dsimp only
      by_cases h2 : rise start t c.halfLife ≤ ceilingRate
      · have h3 := (rise_bounds (start := start) (t := t) hh).1
        have h4 : area (rise start t c.halfLife - start) c.halfLife < 2 ^ 128 := by
          refine lt_of_le_of_lt (area_le_four hh') ?_
          have h5 := ceilingRate_lt
          have h6 : 4 * (rise start t c.halfLife - start) < 4 * 2 ^ 95 := by omega
          exact h6.trans (by norm_num)
        have h7 : areaRes (10 ^ 9) (rise start t c.halfLife - start) c.halfLife =
            .ok (area (rise start t c.halfLife - start) c.halfLife) := areaRes_eq (by omega) h4
        rw [ite_eq_left h2, ite_eq_left ⟨h1.1, h2⟩, psub_ok h3, Res.ok_bind, h7, Res.ok_bind]
      · rw [ite_eq_right h2, ite_eq_right (fun h => h2 h.2), hup]
    · rw [ite_eq_right h1]
      dsimp only
      rw [ite_eq_right (fun h => h1 ⟨h.1, lt_of_le_of_lt h.2 (ceilingRate_lt.trans (by norm_num))⟩), hup]
  · have h1 : mulDiv start t (10 ^ 9) = .ok (flat start t) :=
      flatRes_eq (by norm_num) (by norm_num) ht128 (flat_lt hb2 ht)
    rw [h1, Res.ok_bind]
  · exact untilRes_down hh hh' hb1 hb2 ht

/-- The interest of a step also leaves room in its `u128`. -/
theorem accrue_fits {c : Bands} {previous utilization : ℕ} {signal : Option ℕ} (hc : c.Valid)
    (ht : t < 2 ^ 64) : (accrue c previous signal utilization t).2 < 2 ^ 128 := by
  have hh := hc.halfLife_pos
  have hh' := hc.2.2.2.2.2
  obtain ⟨hb1, hb2⟩ := clampRate_bounds (previous := previous)
  have h00 : 0 < clampRate previous := lt_of_lt_of_le (by unfold floorRate; norm_num) hb1
  unfold accrue
  by_cases h0 : t = 0
  · rw [ite_eq_left h0]; norm_num
  rw [ite_eq_right h0]
  dsimp only
  rw [show min (max previous floorRate) ceilingRate = clampRate previous from rfl]
  generalize clampRate previous = start at *
  cases c.move signal utilization <;> dsimp only
  · split
    · rename_i h1
      have h2 := h1.2
      refine lt_of_le_of_lt (area_le_four hh') ?_
      have h5 := ceilingRate_lt
      have h6 : 4 * (rise start t c.halfLife - start) < 4 * 2 ^ 95 := by omega
      exact h6.trans (by norm_num)
    · exact riseUntil_lt hh hh' hb1 le_rfl (crossing_le scale_pos h00 hb2 hh)
        (crossing_lt hh hb1 hb2 le_rfl) ht
  · exact flat_lt hb2 ht
  · exact fallUntil_lt hb2 floor_le_ceiling hh' (crossing_lt hh le_rfl hb1 hb2)
      (fun s hsc => (fall_area hh hh' hb1 hsc).2) ht

end Rate

/-! ## The index step -/

namespace Debt

/-- The sums of `unbounded_accrual_index`. -/
def sumRes (D B index remainder markup whole part mw mf : ℕ) : Res (ℕ × ℕ) :=
  cmul 128 mf D >>= fun v =>
  cmul 128 part (B + markup) >>= fun w =>
  cadd 128 v w >>= fun sum =>
  cadd 128 sum remainder >>= fun fraction =>
  cadd 128 index whole >>= fun a =>
  cadd 128 a mw >>= fun b =>
  cadd 128 b (fraction / (D * B)) >>= fun next => .ok (next, fraction % (D * B))

/-- `unbounded_accrual_index`, with `D = NAD · MS_PER_YEAR` and `B = BPS_DENOMINATOR`. Every
denominator is positive, so its only error is `MarketMathOverflow`. -/
def indexRes (D B index remainder apr markup : ℕ) : Res (ℕ × ℕ) :=
  mulDivRem index apr D >>= fun base =>
  mulDivRem base.1 markup B >>= fun mark => sumRes D B index remainder markup base.1 base.2 mark.1 mark.2

theorem sumRes_eq {D B index remainder markup whole part mw mf : ℕ}
    (hDB : 8 * (D * B) < 2 ^ 128) (hm : markup ≤ B) (hr : remainder < D * B) (hp : part < D) (hf : mf < B) :
    sumRes D B index remainder markup whole part mw mf =
      if index + whole + mw + (mf * D + part * (B + markup) + remainder) / (D * B) < 2 ^ 128 then
        .ok (index + whole + mw + (mf * D + part * (B + markup) + remainder) / (D * B),
          (mf * D + part * (B + markup) + remainder) % (D * B))
      else .err := by
  have h3 : mf * D ≤ D * B := by
    rw [Nat.mul_comm D]; exact Nat.mul_le_mul_right _ hf.le
  have h4 : part * (B + markup) ≤ 2 * (D * B) := by
    calc part * (B + markup) ≤ D * (2 * B) := Nat.mul_le_mul hp.le (by omega)
      _ = 2 * (D * B) := by ring
  unfold sumRes
  rw [cmul_ok (by omega), Res.ok_bind, cmul_ok (by omega), Res.ok_bind, cadd_ok (by omega), Res.ok_bind,
    cadd_ok (by omega), Res.ok_bind]
  generalize (mf * D + part * (B + markup) + remainder) / (D * B) = q
  generalize (mf * D + part * (B + markup) + remainder) % (D * B) = r
  by_cases h5 : index + whole < 2 ^ 128
  · rw [cadd_ok h5, Res.ok_bind]
    by_cases h6 : index + whole + mw < 2 ^ 128
    · rw [cadd_ok h6, Res.ok_bind]
      by_cases h7 : index + whole + mw + q < 2 ^ 128
      · rw [cadd_ok h7, Res.ok_bind, ite_eq_left h7]
      · rw [cadd_err h7, Res.err_bind, ite_eq_right h7]
    · rw [cadd_err h6, Res.err_bind, ite_eq_right (by omega)]
  · rw [cadd_err h5, Res.err_bind, ite_eq_right (by omega)]

/-- The index step returns the model's index, or an error exactly when that leaves a `u128`. -/
theorem indexRes_eq {D B index remainder apr markup : ℕ} (hD : 0 < D) (hB : 0 < B) (hDB : 8 * (D * B) < 2 ^ 128)
    (hm : markup ≤ B) (ha : apr < 2 ^ 128) (hr : remainder < D * B) :
    indexRes D B index remainder apr markup =
      if (accrue D B index remainder apr markup).1 < 2 ^ 128 then .ok (accrue D B index remainder apr markup)
      else .err := by
  have hDB1 : D ≤ D * B := Nat.le_mul_of_pos_right _ hB
  have hDB2 : B ≤ D * B := Nat.le_mul_of_pos_left _ hD
  have hD128 : D < 2 ^ 128 := by omega
  have hB128 : B < 2 ^ 128 := by omega
  have hbase := mulDivRem_eq (v := index) ha hD hD128
  have hmark := mulDivRem_eq (v := index * apr / D) (lt_of_le_of_lt hm hB128) hB hB128
  have hsum := sumRes_eq (index := index) (whole := index * apr / D) (mw := index * apr / D * markup / B)
    hDB hm hr (Nat.mod_lt (index * apr) hD) (Nat.mod_lt (index * apr / D * markup) hB)
  have e : accrue D B index remainder apr markup =
      (index + index * apr / D + index * apr / D * markup / B +
          (index * apr / D * markup % B * D + index * apr % D * (B + markup) + remainder) / (D * B),
        (index * apr / D * markup % B * D + index * apr % D * (B + markup) + remainder) % (D * B)) := rfl
  rw [e]
  dsimp only
  unfold exactQuotient at hbase hmark
  unfold indexRes
  rw [hbase]
  have g1 : index * apr / D ≤ index + index * apr / D + index * apr / D * markup / B +
      (index * apr / D * markup % B * D + index * apr % D * (B + markup) + remainder) / (D * B) := by
    rw [Nat.add_assoc, Nat.add_right_comm]; exact Nat.le_add_left _ _
  have g2 : index * apr / D * markup / B ≤ index + index * apr / D + index * apr / D * markup / B +
      (index * apr / D * markup % B * D + index * apr % D * (B + markup) + remainder) / (D * B) := by
    rw [Nat.add_right_comm]; exact Nat.le_add_left _ _
  by_cases h1 : index * apr / D < 2 ^ 128
  · rw [ite_eq_left h1, Res.ok_bind]
    dsimp only
    rw [hmark]
    by_cases h2 : index * apr / D * markup / B < 2 ^ 128
    · rw [ite_eq_left h2, Res.ok_bind]
      exact hsum
    · rw [ite_eq_right h2, Res.err_bind, ite_eq_right (fun h => h2 (lt_of_le_of_lt g2 h))]
  · rw [ite_eq_right h1, Res.err_bind, ite_eq_right (fun h => h1 (lt_of_le_of_lt g1 h))]

/-! ## The bounded step -/

/-- Every debt bucket of `shares` fits a `u64` at `index`. -/
def Fits (N index : ℕ) (shares : List ℕ) : Prop := ∀ s ∈ shares, ofShares N s index < 2 ^ 64

instance {N index : ℕ} {shares : List ℕ} : Decidable (Fits N index shares) := by unfold Fits; infer_instance

/-- The largest index at which every bucket fits, `none` without debt. -/
def ceiling (N : ℕ) (shares : List ℕ) : Option ℕ :=
  ((shares.filter (· ≠ 0)).map fun s => (2 ^ 64 * N - 1) / s).min?

/-- `Debt::shares_to_debt`. -/
def ofSharesRes (N shares index : ℕ) : Res ℕ :=
  if shares = 0 then .ok 0 else cmul 128 shares index >>= fun p => pdiv p N

/-- Each bucket's debt. -/
def debtsRes (N index : ℕ) : List ℕ → Res (List ℕ)
  | [] => .ok []
  | s :: rest => ofSharesRes N s index >>= fun d => debtsRes N index rest >>= fun ds => .ok (d :: ds)

/-- `bounded_accrual_index`: the next index, its remainder and each bucket's debt, or `none` when
some bucket would leave its `u64`. -/
def boundedRes (N D B : ℕ) (shares : List ℕ) (index remainder apr markup : ℕ) :
    Res (Option (ℕ × ℕ × List ℕ)) :=
  require (N ≤ index ∧ remainder < D * B) >>= fun _ =>
  match ceiling N shares with
  | none => .err
  | some top =>
    require (index ≤ top) >>= fun _ =>
    match indexRes D B index remainder apr markup with
    | .panic => .panic
    | .err => .ok none
    | .ok next =>
      if next.1 ≤ top then debtsRes N next.1 shares >>= fun debts => .ok (some (next.1, next.2, debts))
      else .ok none

/-- An index is within the ceiling exactly when every bucket still fits. -/
theorem ceiling_iff {N index top : ℕ} {shares : List ℕ} (hN : 0 < N) (h : ceiling N shares = some top) :
    index ≤ top ↔ Fits N index shares := by
  unfold ceiling at h
  rw [List.min?_eq_some_iff] at h
  obtain ⟨h1, h2⟩ := h
  have key : ∀ s, 0 < s → (index ≤ (2 ^ 64 * N - 1) / s ↔ ofShares N s index < 2 ^ 64) := by
    intro s hs
    have := index_ceiling_iff (M := 2 ^ 64 - 1) (index := index) hN hs
    rw [show 2 ^ 64 - 1 + 1 = 2 ^ 64 by norm_num] at this
    rw [this]
    omega
  constructor
  · intro hle s hs
    rcases Nat.eq_zero_or_pos s with rfl | hs0
    · unfold ofShares; rw [Nat.zero_mul, Nat.zero_div]; norm_num
    · refine (key s hs0).1 (hle.trans (h2 _ (List.mem_map.2 ⟨s, List.mem_filter.2 ⟨hs, ?_⟩, rfl⟩)))
      simpa using hs0.ne'
  · intro hf
    obtain ⟨s, hs, rfl⟩ := List.mem_map.1 h1
    obtain ⟨hs1, hs2⟩ := List.mem_filter.1 hs
    exact (key s (Nat.pos_of_ne_zero (by simpa using hs2))).2 (hf s hs1)

theorem ceiling_some {N : ℕ} {shares : List ℕ} (h : ∃ s ∈ shares, s ≠ 0) : ∃ top, ceiling N shares = some top := by
  obtain ⟨s, hs, h0⟩ := h
  unfold ceiling
  refine Option.ne_none_iff_exists'.1 fun hn => ?_
  rw [List.min?_eq_none_iff, List.map_eq_nil_iff, List.filter_eq_nil_iff] at hn
  exact hn s hs (by simpa using h0)

theorem debtsRes_eq {N index : ℕ} (hN : 0 < N) (hN' : 2 ^ 64 * N ≤ 2 ^ 128) : ∀ {shares : List ℕ},
    Fits N index shares → debtsRes N index shares = .ok (shares.map fun s => ofShares N s index) := by
  intro shares
  induction shares with
  | nil => intro _; rfl
  | cons s rest ih =>
    intro hf
    have h1 : ofSharesRes N s index = .ok (ofShares N s index) := by
      have h2 := hf s List.mem_cons_self
      unfold ofSharesRes
      unfold ofShares at h2 ⊢
      by_cases h0 : s = 0
      · rw [ite_eq_left h0, h0, Nat.zero_mul, Nat.zero_div]
      · rw [Nat.div_lt_iff_lt_mul hN] at h2
        rw [ite_eq_right h0, cmul_ok (lt_of_lt_of_le h2 hN'), Res.ok_bind, pdiv_ok hN.ne']
    unfold debtsRes
    rw [h1, Res.ok_bind, ih (fun x hx => hf x (List.mem_cons_of_mem _ hx)), Res.ok_bind, List.map_cons]

/-- **The bounded step cannot fail on a debt that fits.** It returns the model's index when every
bucket still fits there, and otherwise asks for less time. -/
theorem boundedRes_eq {N D B index remainder apr markup : ℕ} {shares : List ℕ} (hN : 0 < N)
    (hN' : 2 ^ 64 * N ≤ 2 ^ 128) (hD : 0 < D) (hB : 0 < B) (hDB : 8 * (D * B) < 2 ^ 128) (hm : markup ≤ B)
    (ha : apr < 2 ^ 128) (hs : ∃ s ∈ shares, s ≠ 0) (hi : N ≤ index) (hr : remainder < D * B)
    (hf : Fits N index shares) :
    boundedRes N D B shares index remainder apr markup =
      .ok (if Fits N (accrue D B index remainder apr markup).1 shares then
        some ((accrue D B index remainder apr markup).1, (accrue D B index remainder apr markup).2,
          shares.map fun s => ofShares N s (accrue D B index remainder apr markup).1)
      else none) := by
  obtain ⟨top, htop⟩ := ceiling_some (N := N) hs
  have htop' : top < 2 ^ 128 := by
    have h1 := htop
    unfold ceiling at h1
    rw [List.min?_eq_some_iff] at h1
    obtain ⟨s, -, rfl⟩ := List.mem_map.1 h1.1
    have := Nat.div_le_self (2 ^ 64 * N - 1) s
    have h0 : 0 < 2 ^ 64 * N := by positivity
    omega
  unfold boundedRes
  rw [require_of ⟨hi, hr⟩, Res.ok_bind, htop]
  dsimp only
  rw [require_of ((ceiling_iff hN htop).2 hf), Res.ok_bind, indexRes_eq hD hB hDB hm ha hr]
  generalize accrue D B index remainder apr markup = next at *
  by_cases h1 : next.1 < 2 ^ 128
  · rw [ite_eq_left h1]
    dsimp only
    by_cases h2 : next.1 ≤ top
    · have h3 := (ceiling_iff hN htop).1 h2
      rw [ite_eq_left h2, ite_eq_left h3, debtsRes_eq hN hN' h3, Res.ok_bind]
    · rw [ite_eq_right h2, ite_eq_right (fun h => h2 ((ceiling_iff hN htop).2 h))]
  · rw [ite_eq_right h1]
    dsimp only
    rw [ite_eq_right (fun h => h1 (lt_of_le_of_lt ((ceiling_iff hN htop).2 h) htop'))]

/-- No interest leaves the index and its remainder where they were. -/
theorem accrue_none {D B index remainder markup : ℕ} (hr : remainder < D * B) :
    accrue D B index remainder 0 markup = (index, remainder) := by
  unfold accrue
  simp only [Nat.mul_zero, Nat.zero_div, Nat.zero_mod, Nat.zero_mul, Nat.add_zero, Nat.zero_add]
  rw [Nat.div_eq_of_lt hr, Nat.mod_eq_of_lt hr, Nat.add_zero]

/-- **No time at all always fits**, so `accrue_side` has a step to fall back on. -/
theorem boundedRes_zero {N D B index remainder markup : ℕ} {shares : List ℕ} (hN : 0 < N)
    (hN' : 2 ^ 64 * N ≤ 2 ^ 128) (hD : 0 < D) (hB : 0 < B) (hDB : 8 * (D * B) < 2 ^ 128) (hm : markup ≤ B)
    (hs : ∃ s ∈ shares, s ≠ 0) (hi : N ≤ index) (hr : remainder < D * B) (hf : Fits N index shares) :
    boundedRes N D B shares index remainder 0 markup =
      .ok (some (index, remainder, shares.map fun s => ofShares N s index)) := by
  rw [boundedRes_eq hN hN' hD hB hDB hm (by norm_num) hs hi hr hf, accrue_none hr]
  dsimp only
  rw [ite_eq_left hf]

/-- The search of `accrue_side` after the whole interval did not fit; `fits n` says that `n` slots
do. -/
def search (fits : ℕ → Bool) : ℕ → ℕ → ℕ → ℕ
  | 0, low, _ => low
  | k + 1, low, high =>
    if high - low ≤ 1 then low
    else if fits (low + (high - low) / 2) then search fits k (low + (high - low) / 2) high
    else search fits k low (low + (high - low) / 2)

/-- The number of slots `accrue_side` commits then. -/
def committed (fits : ℕ → Bool) (elapsed : ℕ) : ℕ :=
  if 1 < elapsed ∧ fits 1 = true then search fits 6 1 elapsed else 0

theorem search_spec {fits : ℕ → Bool} : ∀ k low high, fits low = true → low < high →
    fits (search fits k low high) = true ∧ low ≤ search fits k low high ∧ search fits k low high < high := by
  intro k
  induction k with
  | zero => intro low high h1 h2; exact ⟨h1, le_rfl, h2⟩
  | succ k ih =>
    intro low high h1 h2
    unfold search
    split
    · exact ⟨h1, le_rfl, h2⟩
    · split
      · rename_i h3 h4
        obtain ⟨a, b, c⟩ := ih (low + (high - low) / 2) high h4 (by omega)
        exact ⟨a, by omega, c⟩
      · obtain ⟨a, b, c⟩ := ih low (low + (high - low) / 2) h1 (by omega)
        exact ⟨a, b, by omega⟩

/-- **What the search commits was checked to fit**, or is no time at all, and is less than the
interval that did not fit. The rest stays pending. -/
theorem committed_spec {fits : ℕ → Bool} {elapsed : ℕ} (he : 0 < elapsed) :
    (committed fits elapsed = 0 ∨ fits (committed fits elapsed) = true) ∧ committed fits elapsed < elapsed := by
  unfold committed
  split
  · rename_i h
    obtain ⟨a, -, c⟩ := search_spec (fits := fits) 6 1 elapsed h.2 h.1
    exact ⟨Or.inr a, c⟩
  · exact ⟨Or.inl rfl, he⟩

end Debt

/-! ## The protocol's index -/

namespace Interest

/-- **The protocol's index stays below its share of the borrow index's growth.** `N` is one, and
`m` at most `10000` bps, so the share is at most a half. The bound survives every step, and a
change of markup between steps. -/
theorem protocolStep_bound {N Q den d m index fraction borrow : ℕ} (hN : 0 < N) (hm : m ≤ 10000)
    (hden : den = (10000 + m) * N) (hb : N ≤ borrow)
    (h : 2 * N * (index * Q + fraction) ≤ (borrow - N) * (Q * Q)) :
    2 * N * ((protocolStep Q den d m index fraction).1 * Q + (protocolStep Q den d m index fraction).2) ≤
      (borrow + d - N) * (Q * Q) := by
  have hden0 : 0 < den := by rw [hden]; positivity
  rw [protocolStep_exact hden0]
  have h1 : 2 * N * (d * m * Q * Q / den) ≤ d * (Q * Q) := by
    rcases Nat.eq_zero_or_pos m with rfl | hm0
    · simp
    · have h2 : d * m * Q * Q / den * den ≤ d * m * Q * Q := Nat.div_mul_le_self _ _
      generalize d * m * Q * Q / den = x at *
      refine Nat.le_of_mul_le_mul_right (c := m) ?_ hm0
      calc 2 * N * x * m = x * (2 * m * N) := by ring
        _ ≤ x * den := Nat.mul_le_mul_left _ (by rw [hden]; exact Nat.mul_le_mul_right _ (by omega))
        _ ≤ d * m * Q * Q := h2
        _ = d * (Q * Q) * m := by ring
  calc 2 * N * (index * Q + fraction + d * m * Q * Q / den)
      = 2 * N * (index * Q + fraction) + 2 * N * (d * m * Q * Q / den) := by ring
    _ ≤ (borrow - N) * (Q * Q) + d * (Q * Q) := Nat.add_le_add h h1
    _ = (borrow + d - N) * (Q * Q) := by rw [← Nat.add_mul]; congr 1; omega

/-- With a borrow index inside its ceiling, the protocol's index stays below half of a `u128`. -/
theorem protocol_lt {N Q index fraction borrow : ℕ} (hN : 0 < N) (hQ : 0 < Q) (hb : borrow ≤ Q * N)
    (h : 2 * N * (index * Q + fraction) ≤ (borrow - N) * (Q * Q)) : 2 * index ≤ Q * Q := by
  have h1 : 2 * N * (index * Q) ≤ Q * N * (Q * Q) :=
    (Nat.mul_le_mul_left _ (Nat.le_add_right _ _)).trans
      (h.trans (Nat.mul_le_mul_right _ ((Nat.sub_le _ _).trans hb)))
  refine Nat.le_of_mul_le_mul_right (c := N * Q) ?_ (by positivity)
  calc 2 * index * (N * Q) = 2 * N * (index * Q) := by ring
    _ ≤ Q * N * (Q * Q) := h1
    _ = Q * Q * (N * Q) := by ring

/-- The protocol part of `accrue_side`, with `k = 64` fractional bits. -/
def protocolRes (k den d m index fraction : ℕ) : Res (ℕ × ℕ) :=
  mulDivRem d (shl 128 m k) den >>= fun s =>
  pdiv (shl 128 s.2 k) den >>= fun q =>
  padd 128 q fraction >>= fun f =>
  cadd 128 index s.1 >>= fun v =>
  cadd 128 v (f / 2 ^ k) >>= fun v => .ok (v, f % 2 ^ k)

theorem protocolRes_eq {k den d m index fraction : ℕ} (hden0 : 0 < den) (hm : m * 2 ^ k < 2 ^ 128)
    (hden : den * 2 ^ k < 2 ^ 127) (hf : fraction < 2 ^ 127)
    (hfit : (protocolStep (2 ^ k) den d m index fraction).1 < 2 ^ 128) :
    protocolRes k den d m index fraction = .ok (protocolStep (2 ^ k) den d m index fraction) := by
  have hQ : 0 < 2 ^ k := by positivity
  have hden' : den < 2 ^ 128 := by
    have : den ≤ den * 2 ^ k := Nat.le_mul_of_pos_right _ hQ
    omega
  have hr := Nat.mod_lt (d * (m * 2 ^ k)) hden0
  have h1 := mulDivRem_eq (v := d) hm hden0 hden'
  unfold exactQuotient at h1
  unfold protocolStep at hfit ⊢
  dsimp only at hfit ⊢
  unfold protocolRes
  rw [shl_of_lt hm, h1]
  generalize d * (m * 2 ^ k) / den = w at *
  generalize d * (m * 2 ^ k) % den = r at *
  have h2 : r * 2 ^ k < 2 ^ 127 := lt_of_le_of_lt (Nat.mul_le_mul_right _ hr.le) hden
  have h3 : r * 2 ^ k / den ≤ r * 2 ^ k := Nat.div_le_self _ _
  have h4 : index + w < 2 ^ 128 := lt_of_le_of_lt (Nat.le_add_right _ _) hfit
  rw [ite_eq_left (lt_of_le_of_lt (Nat.le_add_left _ _) h4), Res.ok_bind]
  dsimp only
  rw [shl_of_lt (by omega), pdiv_ok hden0.ne', Res.ok_bind, padd_ok (by omega), Res.ok_bind,
    cadd_ok h4, Res.ok_bind, cadd_ok hfit, Res.ok_bind]

end Interest

/-! ## The whole step of a side -/

namespace Accrual

open Rate Debt Interest

/-- What `accrue_side` keeps per asset: the rate at scale `10 ^ 18` (stored as quotient and
remainder by `10 ^ 9`), the borrow index with its remainder, and the protocol's index with its
fraction. -/
structure Side where
  rate : ℕ
  index : ℕ
  remainder : ℕ
  protocolIndex : ℕ
  protocolFraction : ℕ

/-- What does not change during a step: the controller, the markup and the shares of the three
debt buckets, with `N = NAD`, `D = NAD · MS_PER_YEAR` and `B = BPS_DENOMINATOR`. -/
structure Terms where
  bands : Bands
  markup : ℕ
  shares : List ℕ
  N : ℕ
  D : ℕ
  B : ℕ

/-- The terms a market can have. -/
structure Terms.Valid (m : Terms) : Prop where
  bands : m.bands.Valid
  markup : m.markup ≤ 10000
  debt : ∃ s ∈ m.shares, s ≠ 0
  one : m.N = 10 ^ 9
  year : m.D = m.N * 31536000000
  bps : m.B = 10000

/-- A state between two accruals. -/
structure Side.Ready (s : Side) (m : Terms) : Prop where
  rate : s.rate ≤ ceilingRate
  one : m.N ≤ s.index
  remainder : s.remainder < m.D * m.B
  fits : Fits m.N s.index m.shares
  fraction : s.protocolFraction < 2 ^ 64
  protocol : 2 * m.N * (s.protocolIndex * 2 ^ 64 + s.protocolFraction) ≤ (s.index - m.N) * (2 ^ 64 * 2 ^ 64)

/-- One try of `accrue_side`: the rate and interest of `n` slots and the index they lead to. -/
def attempt (m : Terms) (signal : Option ℕ) (utilization : ℕ) (s : Side) (n : ℕ) :
    Res (ℕ × Option (ℕ × ℕ × List ℕ)) :=
  accrueRes (10 ^ 9) m.bands s.rate signal utilization (n * 200) >>= fun a =>
  boundedRes m.N m.D m.B m.shares s.index s.remainder a.2 m.markup >>= fun next => .ok (a.1, next)

/-- The bisection of `accrue_side`, every probe of which may fail. -/
def searchRes (probe : ℕ → Res Bool) : ℕ → ℕ → ℕ → Res ℕ
  | 0, low, _ => .ok low
  | k + 1, low, high =>
    if high - low ≤ 1 then .ok low
    else probe (low + (high - low) / 2) >>= fun fits =>
      if fits then searchRes probe k (low + (high - low) / 2) high
      else searchRes probe k low (low + (high - low) / 2)

/-- The rest of the step: the rate with its markup, the protocol's index and the new state. -/
def commit (m : Terms) (s : Side) (rate : ℕ) (next : ℕ × ℕ × List ℕ) : Res Side :=
  mulDiv (rate / 10 ^ 9) (m.B + m.markup) m.B >>= fun _ =>
  if m.markup = 0 then .ok ⟨rate, next.1, next.2.1, s.protocolIndex, s.protocolFraction⟩
  else
    psub next.1 s.index >>= fun d =>
    protocolRes 64 ((m.B + m.markup) * m.N) d m.markup s.protocolIndex s.protocolFraction >>= fun p =>
    .ok ⟨rate, next.1, next.2.1, p.1, p.2⟩

/-- `accrue_side` for a side with debt and `elapsed > 0` slots to accrue: the new state and the
slots it covers. -/
def step (m : Terms) (signal : Option ℕ) (utilization : ℕ) (s : Side) (elapsed : ℕ) : Res (Side × ℕ) :=
  let try' := attempt m signal utilization s
  let probe n := try' n >>= fun r => .ok r.2.isSome
  try' elapsed >>= fun first =>
  match first.2 with
  | some next => commit m s first.1 next >>= fun s => .ok (s, elapsed)
  | none =>
    (if 1 < elapsed then
      probe 1 >>= fun fits => if fits then searchRes probe 6 1 elapsed else .ok 0
    else .ok 0) >>= fun n =>
    try' n >>= fun last =>
    match last.2 with
    | some next => commit m s last.1 next >>= fun s => .ok (s, n)
    | none => .err

/-! ### Every part returns -/

variable {m : Terms} {s : Side} {signal : Option ℕ} {utilization : ℕ}

/-- The rate and the interest of `n` slots. -/
def interest (m : Terms) (signal : Option ℕ) (utilization : ℕ) (s : Side) (n : ℕ) : ℕ × ℕ :=
  Rate.accrue m.bands s.rate signal utilization (n * 200)

/-- The index and its remainder after `n` slots. -/
def indexAfter (m : Terms) (signal : Option ℕ) (utilization : ℕ) (s : Side) (n : ℕ) : ℕ × ℕ :=
  Debt.accrue m.D m.B s.index s.remainder (interest m signal utilization s n).2 m.markup

theorem Terms.Valid.sizes (hm : m.Valid) : 0 < m.N ∧ 2 ^ 64 * m.N ≤ 2 ^ 128 ∧ 0 < m.D ∧ 0 < m.B ∧
    8 * (m.D * m.B) < 2 ^ 128 ∧ m.markup ≤ m.B := by
  rw [hm.year, hm.one, hm.bps]
  exact ⟨by norm_num, by norm_num, by norm_num, by norm_num, by norm_num, hm.markup⟩

theorem attempt_eq (hm : m.Valid) (hs : s.Ready m) (hu : utilization ≤ 10000) {n : ℕ} (hn : n * 200 < 2 ^ 64) :
    attempt m signal utilization s n = .ok ((interest m signal utilization s n).1,
      if Fits m.N (indexAfter m signal utilization s n).1 m.shares then
        some ((indexAfter m signal utilization s n).1, (indexAfter m signal utilization s n).2,
          m.shares.map fun x => ofShares m.N x (indexAfter m signal utilization s n).1)
      else none) := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hm.sizes
  unfold attempt
  rw [accrueRes_eq hm.bands hu hn, Res.ok_bind,
    boundedRes_eq h1 h2 h3 h4 h5 h6 (accrue_fits hm.bands hn) hm.debt hs.one hs.remainder hs.fits, Res.ok_bind]
  rfl

/-- Whether `n` slots fit. -/
def fitsAfter (m : Terms) (signal : Option ℕ) (utilization : ℕ) (s : Side) (n : ℕ) : Bool :=
  decide (Fits m.N (indexAfter m signal utilization s n).1 m.shares)

theorem searchRes_eq {probe : ℕ → Res Bool} {fits : ℕ → Bool} : ∀ k low high,
    (∀ n, n ≤ high → probe n = .ok (fits n)) → low < high →
    searchRes probe k low high = .ok (search fits k low high) := by
  intro k
  induction k with
  | zero => intro low high _ _; rfl
  | succ k ih =>
    intro low high hp hlt
    unfold searchRes search
    split
    · rfl
    · rw [hp _ (by omega), Res.ok_bind]
      split
      · exact ih _ _ hp (by omega)
      · exact ih _ _ (fun n hn => hp n (by omega)) (by omega)

/-- Committing `n` slots that fit returns, and leaves a state ready for the next step. -/
theorem commit_eq (hm : m.Valid) (hs : s.Ready m) {rate index remainder : ℕ} {debts : List ℕ}
    (hrate : rate ≤ ceilingRate) (hle : s.index ≤ index) (hr : remainder < m.D * m.B)
    (hf : Fits m.N index m.shares) :
    ∃ s' : Side, commit m s rate (index, remainder, debts) = .ok s' ∧ s'.Ready m ∧ s'.rate = rate ∧
      s'.index = index ∧ s'.remainder = remainder := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hm.sizes
  have hmark := hm.markup
  -- The rate with its markup.
  have hq : rate / 10 ^ 9 ≤ 2 ^ 64 := by
    have : rate < 2 ^ 95 := lt_of_le_of_lt hrate ceilingRate_lt
    refine (Nat.div_lt_of_lt_mul ?_).le
    refine lt_of_le_of_lt hrate ?_
    unfold ceilingRate; norm_num
  have hx : mulDiv (rate / 10 ^ 9) (m.B + m.markup) m.B = .ok (rate / 10 ^ 9 * (m.B + m.markup) / m.B) := by
    rw [mulDiv_eq (by rw [hm.bps]; omega) h4 (by rw [hm.bps]; norm_num), ite_eq_left]
    refine lt_of_le_of_lt (Nat.div_le_of_le_mul (n := 2 * 2 ^ 64) ?_) (by norm_num)
    calc rate / 10 ^ 9 * (m.B + m.markup) ≤ 2 ^ 64 * (2 * m.B) := Nat.mul_le_mul hq (by omega)
      _ = m.B * (2 * 2 ^ 64) := by ring
  unfold commit
  rw [hx, Res.ok_bind]
  dsimp only
  by_cases h0 : m.markup = 0
  · rw [ite_eq_left h0]
    refine ⟨_, rfl, ⟨hrate, hs.one.trans hle, hr, hf, hs.fraction, ?_⟩, rfl, rfl, rfl⟩
    exact hs.protocol.trans (Nat.mul_le_mul_right _ (Nat.sub_le_sub_right hle _))
  · rw [ite_eq_right h0, psub_ok hle, Res.ok_bind]
    have hden : (m.B + m.markup) * m.N = (10000 + m.markup) * m.N := by rw [hm.bps]
    have hden0 : 0 < (m.B + m.markup) * m.N := by positivity
    have hstep := protocolStep_bound (Q := 2 ^ 64) (d := index - s.index) h1 hmark hden hs.one hs.protocol
    rw [Nat.add_sub_cancel' hle] at hstep
    -- The next protocol index is below half of a `u128`.
    obtain ⟨y, hy, hy0⟩ := hm.debt
    have hidx : index ≤ 2 ^ 64 * m.N := by
      have h7 := hf y hy
      unfold ofShares at h7
      rw [Nat.div_lt_iff_lt_mul h1] at h7
      exact (Nat.le_mul_of_pos_left _ (Nat.pos_of_ne_zero hy0)).trans h7.le
    have hlt := protocol_lt h1 (by positivity) hidx hstep
    have hfit : (protocolStep (2 ^ 64) ((m.B + m.markup) * m.N) (index - s.index) m.markup s.protocolIndex
        s.protocolFraction).1 < 2 ^ 128 := by
      have : (2 : ℕ) ^ 64 * 2 ^ 64 = 2 ^ 128 := by norm_num
      omega
    have hres := protocolRes_eq (k := 64) hden0
      (lt_of_le_of_lt (Nat.mul_le_mul_right _ hmark) (by norm_num))
      (by
        rw [hm.one, hm.bps]
        refine lt_of_le_of_lt (Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _
          (show 10000 + m.markup ≤ 20000 by omega))) (by norm_num))
      (hs.fraction.trans (by norm_num)) hfit
    rw [hres, Res.ok_bind]
    exact ⟨_, rfl, ⟨hrate, hs.one.trans hle, hr, hf, Nat.mod_lt _ (by positivity), hstep⟩, rfl, rfl, rfl⟩

/-- **Accrual always completes.** From a valid state with debt, for any signal, utilization and
idle time, the step returns. It covers `n` of the `elapsed` slots, all of them if they fit, charges
exactly the interest of those `n` slots, and leaves a valid state.

This covers the rate, the borrow index, the debt buckets and the protocol's index. Splitting the
interest between protocol, operator and LPs is in `Interest` and `Revenue`. -/
theorem step_total (hm : m.Valid) (hs : s.Ready m) (hu : utilization ≤ 10000) {elapsed : ℕ}
    (he : 0 < elapsed) (ht : elapsed * 200 < 2 ^ 64) :
    ∃ s' n, step m signal utilization s elapsed = .ok (s', n) ∧ n ≤ elapsed ∧ s'.Ready m ∧
      (fitsAfter m signal utilization s elapsed = true → n = elapsed) ∧
      s'.rate = (interest m signal utilization s n).1 ∧
      (s'.index, s'.remainder) = indexAfter m signal utilization s n := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hm.sizes
  have htry : ∀ n, n ≤ elapsed → attempt m signal utilization s n = .ok ((interest m signal utilization s n).1,
      if Fits m.N (indexAfter m signal utilization s n).1 m.shares then
        some ((indexAfter m signal utilization s n).1, (indexAfter m signal utilization s n).2,
          m.shares.map fun x => ofShares m.N x (indexAfter m signal utilization s n).1)
      else none) := fun n hn => attempt_eq hm hs hu (lt_of_le_of_lt (Nat.mul_le_mul_right _ hn) ht)
  -- Committing any number of slots that fit.
  have hcommit : ∀ n, fitsAfter m signal utilization s n = true → ∃ s', commit m s (interest m signal utilization s n).1
      ((indexAfter m signal utilization s n).1, (indexAfter m signal utilization s n).2,
        m.shares.map fun x => ofShares m.N x (indexAfter m signal utilization s n).1) = .ok s' ∧ s'.Ready m ∧
      s'.rate = (interest m signal utilization s n).1 ∧
      (s'.index, s'.remainder) = indexAfter m signal utilization s n := by
    intro n hn
    have hrate : (interest m signal utilization s n).1 ≤ ceilingRate := by
      unfold interest
      rcases Nat.eq_zero_or_pos (n * 200) with h0 | h0
      · rw [h0]; unfold Rate.accrue; rw [ite_eq_left rfl]; exact hs.rate
      · exact (accrue_rate hm.bands h0).2
    obtain ⟨s', a, b, c, d, e⟩ := commit_eq (debts := m.shares.map fun x =>
      ofShares m.N x (indexAfter m signal utilization s n).1) hm hs hrate le_accrue
      (accrue_remainder_lt h3 h4) (of_decide_eq_true hn)
    exact ⟨s', a, b, c, by rw [d, e]; rfl⟩
  -- Without time nothing changes, so that fits.
  have hzero : fitsAfter m signal utilization s 0 = true := by
    unfold fitsAfter indexAfter interest
    rw [Nat.zero_mul]
    unfold Rate.accrue
    rw [ite_eq_left rfl]
    dsimp only
    rw [accrue_none hs.remainder]
    exact decide_eq_true hs.fits
  have hprobe : ∀ n, n ≤ elapsed → (attempt m signal utilization s n >>= fun r => Res.ok r.2.isSome) =
      .ok (fitsAfter m signal utilization s n) := by
    intro n hn
    rw [htry n hn, Res.ok_bind]
    unfold fitsAfter
    dsimp only
    split
    · rename_i h; rw [decide_eq_true h]; rfl
    · rename_i h; rw [decide_eq_false h]; rfl
  unfold step
  dsimp only
  rw [htry elapsed le_rfl, Res.ok_bind]
  dsimp only
  by_cases hfit : Fits m.N (indexAfter m signal utilization s elapsed).1 m.shares
  · rw [ite_eq_left hfit]
    dsimp only
    obtain ⟨s', a, b, c, d⟩ := hcommit elapsed (decide_eq_true hfit)
    rw [a, Res.ok_bind]
    exact ⟨s', elapsed, rfl, le_rfl, b, fun _ => rfl, c, d⟩
  · rw [ite_eq_right hfit]
    dsimp only
    -- The search returns `committed`.
    have hsearch : (if 1 < elapsed then
        (attempt m signal utilization s 1 >>= fun r => Res.ok r.2.isSome) >>= fun fits =>
          if fits then searchRes (fun n => attempt m signal utilization s n >>= fun r => .ok r.2.isSome) 6 1 elapsed
          else .ok 0
        else .ok 0) = .ok (committed (fitsAfter m signal utilization s) elapsed) := by
      unfold committed
      by_cases h1 : 1 < elapsed
      · rw [ite_eq_left h1, hprobe 1 h1.le, Res.ok_bind]
        by_cases h2 : fitsAfter m signal utilization s 1 = true
        · rw [ite_eq_left h2, ite_eq_left ⟨h1, h2⟩]
          exact searchRes_eq 6 1 elapsed hprobe h1
        · rw [ite_eq_right h2, ite_eq_right (fun h => h2 h.2)]
      · rw [ite_eq_right h1, ite_eq_right (fun h => h1 h.1)]
    obtain ⟨hc1, hc2⟩ := committed_spec (fits := fitsAfter m signal utilization s) he
    have hn : fitsAfter m signal utilization s (committed (fitsAfter m signal utilization s) elapsed) = true := by
      rcases hc1 with h | h
      · rw [h]; exact hzero
      · exact h
    rw [hsearch, Res.ok_bind]
    generalize committed (fitsAfter m signal utilization s) elapsed = n at *
    rw [htry n hc2.le, Res.ok_bind]
    dsimp only
    rw [ite_eq_left (of_decide_eq_true hn)]
    dsimp only
    obtain ⟨s', a, b, c, d⟩ := hcommit n hn
    rw [a, Res.ok_bind]
    exact ⟨s', n, rfl, hc2.le, b, fun h => absurd (of_decide_eq_true h) hfit, c, d⟩

end Accrual

end Dusk
