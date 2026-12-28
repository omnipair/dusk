import Dusk.Arithmetic.LimbWide
import Dusk.Accounting.Outflow

/-!
# Clamps and saturations without a proof (`programs/dusk`, commit `6cca9378`)

The Z3 site report (`formal/z3/sites.toml`) lists these as clamps with a written reason.
Each model here keeps the program's widths, and each theorem states what the clamp does
to the value, for every input.

* `splitSurcharge_spec` (`Market::split_dynamic_surcharge`): the retained and paid parts
  add up to the surcharge; the retained part never takes the recenter bucket past the live
  reserve the trade leaves (capped at `u64::MAX`); nothing panics.
* `amountIn_eq` (`AmmSwapQuote::amount_in`): neither saturating addition ever saturates on
  a quote the swap accepts; the whole input is the trader's credit, exactly.
* `refillStep_spec` (the arithmetic of `Market::refill_depth_from_fee`): the offset moves
  toward zero by at most half the normalized fee and at most the LPs' kept fee, never past
  zero, and the `i128` conversion and addition never fail for a nonpositive offset.
* `checkpoint_spec` (`Market::checkpoint_oracle_risk_depth`): at a loss the recognized tail
  is `min(scaled, current)` and the loss record grows by exactly what was cut, unless it
  is already at `u128::MAX`; otherwise the scaled ceiling is kept. A scaled ceiling that
  does not fit `u128` falls back to the live tail.
* `decayNad_eq` (`outflow::decay_nad`, with its `wrapping_mul`s, `slots_to_ms`, and
  `half_life_ms.max(1)`): equal to `Outflow.decay`, the model behind `Outflow.decay_near`,
  for every half-life up to `u64::MAX / ln 2` (all breaker half-lives are at most a day);
  `NAD` when the elapsed milliseconds do not fit `u64`; it never panics.
-/

namespace Dusk

namespace Clamps

/-! ## `split_dynamic_surcharge` -/

/-- `split_dynamic_surcharge`: `live` is the side's `u128` live reserve, `protected` its
recenter bucket (`protected_recenter_reserve`). -/
def splitSurcharge (retain : Bool) (surcharge live amountIn bucket : ℕ) : Res (ℕ × ℕ) :=
  if surcharge = 0 ∨ retain = false then .ok (0, surcharge)
  else
    cadd 128 live amountIn >>= fun l =>
    let room := min l (2 ^ 64 - 1) - bucket
    psub surcharge (min surcharge room) >>= fun paid => .ok (min surcharge room, paid)

/-- **The split conserves the surcharge** and the bucket stays within the live reserve
after the trade: `protected + retained ≤ max(protected, min(live + amount_in, u64::MAX))`.
It errs only if the live reserve plus the input passes `u128`, and never panics. -/
theorem splitSurcharge_spec {retain : Bool} {s live a p : ℕ} (h : live + a < 2 ^ 128) :
    ∃ r q, splitSurcharge retain s live a p = .ok (r, q) ∧ r + q = s ∧
      p + r ≤ max p (min (live + a) (2 ^ 64 - 1)) := by
  unfold splitSurcharge
  by_cases h0 : s = 0 ∨ retain = false
  · exact ⟨0, s, by rw [ite_eq_left h0], by omega, by omega⟩
  rw [ite_eq_right h0, cadd_ok h, Res.ok_bind]
  dsimp only
  refine ⟨min s (min (live + a) (2 ^ 64 - 1) - p), s - min s (min (live + a) (2 ^ 64 - 1) - p),
    by rw [psub_ok (min_le_left _ _), Res.ok_bind], by omega, by omega⟩

/-! ## `amount_in` -/

/-- `SettlementRounding::total`: `base_vault.saturating_add(quote_vault)`. -/
def total (bv qv : ℕ) : ℕ := min (bv + qv) (2 ^ 64 - 1)

/-- `amount_in`: `reserve_credit.saturating_add(total)`. -/
def amountIn (reserveCredit bv qv : ℕ) : ℕ := min (reserveCredit + total bv qv) (2 ^ 64 - 1)

/-- **No saturation on an accepted swap.** The swap requires `rounding_paid == 0 ||
credit > rounding_paid` for `rounding_paid = total`, then prices `credit - rounding_paid`.
Then the total is the exact sum of the two vaults' payments, and `amount_in` returns the
trader's whole credit. -/
theorem amountIn_eq {credit bv qv : ℕ} (hc : credit < 2 ^ 64)
    (hreq : total bv qv = 0 ∨ total bv qv < credit) :
    total bv qv = bv + qv ∧ amountIn (credit - total bv qv) bv qv = credit := by
  unfold amountIn total at *
  constructor <;> omega

/-! ## The step of `refill_depth_from_fee` -/

/-- The arithmetic of `refill_depth_from_fee` before the fit: `fee` and `kept` are the
base fee and the LP fee kept, already normalized (`normalize_amount` raises the scale
exactly). `funded = min(fee / 2, kept)`, `moved = i128::try_from(|offset|.min(funded))?`,
`next = offset.checked_add(moved)?`, `require!(next <= 0)`. `none` is "no step". -/
def refillStep (offset : ℤ) (fee kept : ℕ) : Res (Option ℤ) :=
  let moved := min offset.natAbs (min (fee / 2) kept)
  if 2 ^ 127 ≤ moved then .err
  else if moved = 0 then .ok none
  else if 2 ^ 127 ≤ offset + moved then .err
  else require (offset + moved ≤ 0) >>= fun _ => .ok (some (offset + moved))

/-- **The refill never passes the inventory and never pays more than half the fee.** For a
nonpositive offset of an `i128` and a normalized fee below `2 ^ 128`, the step is either
none or `next = offset + moved` with `offset ≤ next ≤ 0`, `moved ≤ fee / 2` and
`moved ≤ kept`; no error is possible. -/
theorem refillStep_spec {offset : ℤ} {fee kept : ℕ} (ho : offset ≤ 0) (ho' : -2 ^ 127 ≤ offset)
    (hf : fee < 2 ^ 128) :
    ∃ r, refillStep offset fee kept = .ok r ∧
      ∀ next, r = some next →
        offset ≤ next ∧ next ≤ 0 ∧ (next - offset).toNat ≤ fee / 2 ∧ (next - offset).toNat ≤ kept := by
  unfold refillStep
  dsimp only
  set m := min offset.natAbs (min (fee / 2) kept) with hm
  have hmo : (m : ℤ) ≤ -offset := by
    have : m ≤ offset.natAbs := min_le_left _ _
    have e : (offset.natAbs : ℤ) = -offset := by omega
    exact_mod_cast (show (m : ℤ) ≤ offset.natAbs by exact_mod_cast this).trans e.le
  have hm2 : m ≤ fee / 2 := le_trans (min_le_right _ _) (min_le_left _ _)
  have hmk : m ≤ kept := le_trans (min_le_right _ _) (min_le_right _ _)
  by_cases hbig : 2 ^ 127 ≤ m
  · exfalso
    have : (2 : ℤ) ^ 127 ≤ m := by exact_mod_cast hbig
    by_cases h0 : offset = -2 ^ 127
    · -- `|offset| = 2^127` would need `fee / 2 ≥ 2^127`, but the fee is below `2^128`.
      have : fee / 2 < 2 ^ 127 := by omega
      omega
    · omega
  rw [ite_eq_right hbig]
  by_cases hz : m = 0
  · exact ⟨none, by rw [ite_eq_left hz], fun _ h => by cases h⟩
  rw [ite_eq_right hz, ite_eq_right (by omega), require_of (by omega), Res.ok_bind]
  refine ⟨_, rfl, fun next h => ?_⟩
  cases h
  refine ⟨by omega, by omega, ?_, ?_⟩ <;> simp only [add_sub_cancel_left, Int.toNat_natCast] <;> omega

/-! ## The clamp of `checkpoint_oracle_risk_depth` -/

/-- The recognized tail and the loss record after a checkpoint with a recorded ceiling
(`recognized_ordinary_supply = r0 > 0`): `rescale` is `mul_div_u128`, falling back to
`current` for the tail and to `0` for the record when the quotient does not fit. -/
def checkpoint (atLoss : Bool) (tail record current ordinary r0 : ℕ) : Res (ℕ × ℕ) :=
  let rescale := fun (value : ℕ) =>
    if ordinary = r0 then Res.ok value else Limb.mulDivRem value ordinary r0 >>= fun s => .ok s.1
  let orElse := fun (v : Res ℕ) (d : ℕ) => match v with | .ok x => .ok x | _ => Res.ok d
  orElse (rescale tail) current >>= fun scaled =>
  orElse (rescale record) 0 >>= fun record =>
  if atLoss then .ok (min scaled current, min (record + (scaled - min scaled current)) (2 ^ 128 - 1))
  else .ok (scaled, record)

/-- The scaled value: exact when it fits `u128`, the fallback otherwise. -/
def scaledOr (value ordinary r0 fallback : ℕ) : ℕ :=
  if ordinary = r0 then value
  else if value * ordinary / r0 < 2 ^ 128 then value * ordinary / r0 else fallback

/-- **At a loss the ceiling drops to the live tail and the record keeps the cut.** For
`u128` inputs and a nonzero recorded supply: the recognized tail is `min(scaled, current)`,
never above the live tail, and the record grows by exactly `scaled - recognized` unless it
saturates at `u128::MAX`. Otherwise the scaled ceiling and record are kept. -/
theorem checkpoint_spec {atLoss : Bool} {tail record current ordinary r0 : ℕ}
    (ht : tail < 2 ^ 128) (hr : record < 2 ^ 128) (ho : ordinary < 2 ^ 128) (h0 : 0 < r0)
    (h0' : r0 < 2 ^ 128) :
    checkpoint atLoss tail record current ordinary r0
      = .ok (if atLoss then
          (min (scaledOr tail ordinary r0 current) current,
            min (scaledOr record ordinary r0 0 +
              (scaledOr tail ordinary r0 current - min (scaledOr tail ordinary r0 current) current))
              (2 ^ 128 - 1))
        else (scaledOr tail ordinary r0 current, scaledOr record ordinary r0 0)) := by
  have hs : ∀ v fallback, v < 2 ^ 128 →
      (match (if ordinary = r0 then Res.ok v else
          Limb.mulDivRem v ordinary r0 >>= fun s => Res.ok s.1) with
        | .ok x => Res.ok x | _ => Res.ok fallback) = Res.ok (scaledOr v ordinary r0 fallback) := by
    intro v fallback hv
    unfold scaledOr
    by_cases he : ordinary = r0
    · rw [ite_eq_left he, ite_eq_left he]
    · rw [ite_eq_right he, ite_eq_right he, Limb.mulDivRem_eq hv ho h0 h0']
      unfold exactQuotient
      by_cases hq : v * ordinary / r0 < 2 ^ 128
      · rw [ite_eq_left hq, ite_eq_left hq]; rfl
      · rw [ite_eq_right hq, ite_eq_right hq]; rfl
  unfold checkpoint
  dsimp only
  rw [hs tail current ht, Res.ok_bind, hs record 0 hr, Res.ok_bind]
  cases atLoss <;> rfl

/-! ## `decay_nad` -/

/-- `NAD`, as a literal. -/
def nad : ℕ := 1000000000
/-- `NATURAL_LOG_OF_TWO_NAD`. -/
def ln2 : ℕ := 693147180

theorem nad_eq : nad = 10 ^ 9 := by norm_num [nad]

/-- `slots_to_ms(start, end)`: `end.checked_sub(start)?.checked_mul(200)`. -/
def slotsToMs (last slot : ℕ) : Option ℕ :=
  if last ≤ slot ∧ (slot - last) * 200 < 2 ^ 64 then some ((slot - last) * 200) else none

/-- `for term in (1..=8).rev() { series = N - y.wrapping_mul(series) / term.wrapping_mul(N) }`. -/
def seriesLoop (N y : ℕ) : ℕ → ℕ → Res ℕ
  | 0, s => .ok s
  | t + 1, s => psub N (wmul 64 y s / wmul 64 (t + 1) N) >>= fun s => seriesLoop N y t s

/-- `decay_nad(last, slot, half_life_ms)`. -/
def decayNad (last slot half : ℕ) : Res ℕ :=
  match slotsToMs last slot with
  | none => .ok nad
  | some dt =>
    if 64 ≤ dt / max half 1 then .ok 0
    else
      seriesLoop nad (wmul 64 (dt % max half 1) ln2 / max half 1) 8 nad >>= fun s =>
      .ok (s / 2 ^ (dt / max half 1))

/-- The series loop with its wrapping multiplications is `Outflow.fold`: no product wraps
and no subtraction underflows. -/
theorem seriesLoop_eq {N y : ℕ} (hN : 0 < N) (hN' : 8 * N * N < 2 ^ 64) (hy : y ≤ N) :
    ∀ t s, t ≤ 8 → s ≤ N → seriesLoop N y t s = .ok (Outflow.fold N y t s) := by
  intro t
  induction t with
  | zero => intro s _ _; rfl
  | succ t ih =>
    intro s ht hs
    unfold seriesLoop Outflow.fold
    have hNN : N * N ≤ 8 * N * N := by nlinarith
    have hys : y * s < 2 ^ 64 := lt_of_le_of_lt (le_trans (Nat.mul_le_mul hy hs) hNN) hN'
    have htn : (t + 1) * N < 2 ^ 64 := by
      have : (t + 1) * N ≤ 8 * N * N := by nlinarith
      omega
    have hle : y * s / ((t + 1) * N) ≤ N := by
      apply Nat.div_le_of_le_mul
      calc y * s ≤ N * N := Nat.mul_le_mul hy hs
        _ ≤ (t + 1) * N * N := Nat.mul_le_mul_right _ (Nat.le_mul_of_pos_left _ (by omega))
    unfold wmul
    rw [Nat.mod_eq_of_lt hys, Nat.mod_eq_of_lt htn, psub_ok hle, Res.ok_bind]
    exact ih _ (by omega) (Nat.sub_le _ _)

theorem decay_side {h : ℕ} (hh : h ≤ (2 ^ 64 - 1) / ln2) (hpos : 0 < h) (dt : ℕ) :
    dt % h * ln2 < 2 ^ 64 ∧ dt % h * ln2 / h ≤ nad := by
  have hmod : dt % h < h := Nat.mod_lt _ hpos
  have hl : 0 < ln2 := by norm_num [ln2]
  constructor
  · have h2 : dt % h * ln2 < h * ln2 := Nat.mul_lt_mul_of_pos_right hmod hl
    have h3 : h * ln2 ≤ (2 ^ 64 - 1) / ln2 * ln2 := Nat.mul_le_mul_right _ hh
    have h4 : (2 ^ 64 - 1) / ln2 * ln2 ≤ 2 ^ 64 - 1 := Nat.div_mul_le_self _ _
    omega
  · apply Nat.div_le_of_le_mul
    calc dt % h * ln2 ≤ h * ln2 := Nat.mul_le_mul_right _ hmod.le
      _ ≤ h * nad := Nat.mul_le_mul_left _ (by norm_num [ln2, nad])

/-- **`decay_nad` is `Outflow.decay`**, the model `Outflow.decay_near` bounds, for every
half-life up to `u64::MAX / ln 2` milliseconds (a zero half-life reads as one). Its
`wrapping_mul`s never wrap and its subtractions never underflow. When the slots run
backwards or the elapsed milliseconds do not fit `u64` it returns `NAD`, keeping all. -/
theorem decayNad_eq {last slot half : ℕ} (hh : half ≤ (2 ^ 64 - 1) / ln2) :
    decayNad last slot half
      = match slotsToMs last slot with
        | none => .ok nad
        | some dt => .ok (Outflow.decay nad ln2 dt (max half 1)) := by
  unfold decayNad
  cases slotsToMs last slot with
  | none => rfl
  | some dt =>
    dsimp only
    unfold Outflow.decay
    by_cases h64 : 64 ≤ dt / max half 1
    · rw [ite_eq_left h64, ite_eq_left h64]
    rw [ite_eq_right h64, ite_eq_right h64]
    have h1 : max half 1 ≤ (2 ^ 64 - 1) / ln2 := by
      have : 1 ≤ (2 ^ 64 - 1) / ln2 := by norm_num [ln2]
      omega
    obtain ⟨hmul, hy⟩ := decay_side h1 (by omega) dt
    have hN : 8 * nad * nad < 2 ^ 64 := by norm_num [nad]
    rw [show wmul 64 (dt % max half 1) ln2 = dt % max half 1 * ln2 from Nat.mod_eq_of_lt hmul,
      seriesLoop_eq (by norm_num [nad]) hN hy 8 nad le_rfl le_rfl, Res.ok_bind]

/-- **The breaker's decay, as the program computes it, is within 115 billionths of
`2^(-dt / half)`** for every elapsed time it can represent and every half-life up to
`u64::MAX / ln 2` milliseconds. -/
theorem decayNad_near {last slot half dt : ℕ} (hh : half ≤ (2 ^ 64 - 1) / ln2) (hpos : 0 < half)
    (hdt : slotsToMs last slot = some dt) :
    ∃ v, decayNad last slot half = .ok v ∧
      |(v : ℝ) - 10 ^ 9 * (2 : ℝ) ^ (-(dt / half : ℝ))| ≤ 115 := by
  refine ⟨_, by rw [decayNad_eq hh, hdt], ?_⟩
  rw [show max half 1 = half by omega, nad_eq]
  exact Outflow.decay_near hpos

end Clamps

end Dusk
