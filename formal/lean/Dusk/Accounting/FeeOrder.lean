import Dusk.Arithmetic.LimbWide

/-!
# Fee-order arithmetic (`programs/leverage_delegate/src/instructions/fee/`, commit `6cca9378`)

A fee order claims an LP's srLP fees and reinvests or converts them. Its arithmetic is in
`fee/math.rs`; `execute.rs` sizes the swap's minimum output. Models keep the program's
widths: `u128` products panic past `u128` (`pmul`), `checked_*` and `?` are `Err`
(`cmul`, `.err`), `<<` and `wrapping_sub` drop bits (`shl`, `wsub`).

Results, for all `u64` amounts and `u128` prices:

* `mulDivFloor_eq`: `mul_div_floor(a, b, d)` is `⌊a · b / d⌋` over the 256-bit product, or
  `None` exactly when `d = 0` or the quotient passes `u128`; its 128-step bit loop is exact
  and nothing in it panics.
* `quoteValue_eq`: `quote_value` is the single floor `⌊b · 10^qd · p / (10^18 · 10^bd)⌋`, or
  `Err` when a power of ten, a scaled amount or the result passes `u128`.
* `baseValue_eq`: `base_value` is the single floor `⌊q · 10^bd · 10^18 / (p · 10^qd)⌋`, or
  `Err` for a zero price or the same overflows.
* `lessBps_eq`, `lessBps_bounds`: `less_bps(x, s)` is `x - ⌊x · s / 10^4⌋ = ⌈x · (10^4 - s) / 10^4⌉`,
  for `s ≤ 10^4`. It **panics** when `x · s` passes `u128` (`lessBps_panic`).
* `rebalancingSwap_base`, `rebalancingSwap_quote`, `rebalancingSwap_none`: the swap that
  brings claimed amounts to the reserve ratio. It never sells more than is held and never
  errs once the reserve value `V` and `V + Rq` fit `u128`. `base_residual`, `quote_residual`:
  the amount is within one atom of the exact real solution, and valued at the order's price
  `P = V / Rb`, the surplus left on the sold side lies in `(-1, 1 + V/Rq)` base atoms
  (selling base) or `(-1, 1 + Rq/V)` quote atoms (selling quote, `V > 0`).
* `proportionalSrlp_eq`, `proportionalSrlp_le_dusk`: `proportional_srlp` is
  `min(⌊b · S / Rb⌋, ⌊q · S / Rq⌋)`, exactly Dusk's `srlp_for_deposit` on the same reserves
  and supply, and never above it. Dusk then scales the mint down for a protected recenter
  bucket (`bucket_scaled_le`), which can bring it below the order's minimum.
* The swap allowance (`SWAP_ROUNDING_UNITS = 8`): `allowance_covers` gives the exact
  sufficient condition under which the minimum output is met by a swap that pays `R`
  input atoms of settlement rounding, a rounded-up fee and a floored output at the
  valuation price. `selfRounding_eq` computes Dusk's `settlement_rounding_atoms` for a
  vault whose target is the input token: 2 atoms, or 4 when the input token's decimals are
  the market's amount scale (12 or more). `allowance_short` is a concrete market (two
  18-decimal tokens at price 0.99) where the minimum exceeds the output: the allowance
  does not cover Dusk's rounding there.
-/

namespace Dusk

namespace FeeOrder

/-! ## `mul_div_floor` -/

/-- One pass of the long division in `mul_div_floor`: `carry = remainder >> 127;
remainder = (remainder << 1) | ((low >> bit) & 1); if carry == 1 || remainder >= d {
remainder = remainder.wrapping_sub(d); quotient |= 1 << bit }`, on `(remainder, quotient)`. -/
def divStep (low d bit : ℕ) (s : ℕ × ℕ) : ℕ × ℕ :=
  if s.1 / 2 ^ 127 = 1 ∨ d ≤ (shl 128 s.1 1 ||| low / 2 ^ bit % 2) then
    (wsub 128 (shl 128 s.1 1 ||| low / 2 ^ bit % 2) d, s.2 ||| 2 ^ bit)
  else (shl 128 s.1 1 ||| low / 2 ^ bit % 2, s.2)

/-- `for bit in (0..k).rev()`. -/
def divLoop (low d : ℕ) : ℕ → ℕ × ℕ → ℕ × ℕ
  | 0, s => s
  | k + 1, s => divLoop low d k (divStep low d k s)

/-- `mul_div_floor(a, b, d)`: the Rust `Option` inside `Res`. The column sums are those
of `full_product` (`Limb.productCarry`). -/
def mulDivFloor (a b d : ℕ) : Res (Option ℕ) :=
  if d = 0 then .ok none
  else if a * b < 2 ^ 128 then pdiv (a * b) d >>= fun q => .ok (some q)
  else
    pmul 128 (a % 2 ^ 64) (b % 2 ^ 64) >>= fun p00 =>
    pmul 128 (a % 2 ^ 64) (b / 2 ^ 64) >>= fun p01 =>
    pmul 128 (a / 2 ^ 64) (b % 2 ^ 64) >>= fun p10 =>
    pmul 128 (a / 2 ^ 64) (b / 2 ^ 64) >>= fun p11 =>
    Limb.productCarry p00 p01 p10 p11 >>= fun hl =>
    if d ≤ hl.1 then .ok none else .ok (some (divLoop hl.2 d 128 (hl.1, 0)).2)

/-- One pass doubles the running dividend and brings down a bit: the quotient gains that
bit and the remainder stays below `d`. -/
theorem divStep_eq {low d k r Q : ℕ} (hd : d < 2 ^ 128) (hr : r < d) :
    divStep low d k (r, Q * 2 ^ (k + 1))
      = ((2 * (Q * d + r) + low / 2 ^ k % 2) % d,
          (2 * (Q * d + r) + low / 2 ^ k % 2) / d * 2 ^ k) := by
  unfold divStep
  dsimp only
  have hb2 : low / 2 ^ k % 2 < 2 := Nat.mod_lt _ (by norm_num)
  generalize low / 2 ^ k % 2 = b at *
  have hsh : shl 128 r 1 ||| b = r % 2 ^ 127 * 2 + b := by
    have e : shl 128 r 1 = r % 2 ^ 127 * 2 ^ 1 := by
      unfold shl
      rw [show (2 : ℕ) ^ 128 = 2 ^ 127 * 2 ^ 1 by norm_num, Nat.mul_mod_mul_right]
    rw [e, or_shift_eq_add (by simpa using hb2), pow_one]
  have hq : Q * 2 ^ (k + 1) ||| 2 ^ k = Q * 2 ^ (k + 1) + 2 ^ k :=
    or_shift_eq_add (Nat.pow_lt_pow_right (by norm_num) (by omega))
  have hr' := Nat.div_add_mod' r (2 ^ 127)
  have hlow : r % 2 ^ 127 < 2 ^ 127 := Nat.mod_lt _ (by positivity)
  have hc : r / 2 ^ 127 < 2 := by
    rw [Nat.div_lt_iff_lt_mul (by positivity)]
    calc r < 2 ^ 128 := lt_trans hr hd
      _ = 2 * 2 ^ 127 := by norm_num
  have hQ : 2 * (Q * d + r) + b = 2 * Q * d + (2 * r + b) := by ring
  rw [hsh, hQ]
  generalize r / 2 ^ 127 = c at *
  generalize r % 2 ^ 127 = r0 at *
  subst hr'
  by_cases hge : d ≤ 2 * (c * 2 ^ 127 + r0) + b
  · obtain ⟨e1, e2⟩ := div_mod_unique' (p := 2 * Q * d + (2 * (c * 2 ^ 127 + r0) + b)) (d := d)
      (q := 2 * Q + 1) (r := 2 * (c * 2 ^ 127 + r0) + b - d) (by omega)
      (by rw [add_mul, one_mul]; omega)
    have hcond : c = 1 ∨ d ≤ r0 * 2 + b := by
      rcases Nat.lt_or_ge c 1 with h | h
      · right; have : c = 0 := by omega
        subst this; omega
      · left; omega
    rw [ite_eq_left hcond, hq, e1, e2]
    unfold wsub
    refine Prod.ext ?_ ?_
    · dsimp only
      rcases Nat.lt_or_ge c 1 with h | h
      · have : c = 0 := by omega
        subst this
        rw [Nat.mod_eq_sub_mod (by omega), Nat.mod_eq_of_lt (by omega)]; omega
      · have : c = 1 := by omega
        subst this
        rw [Nat.mod_eq_of_lt (by omega)]; omega
    · dsimp only; rw [pow_succ]; ring
  · have hc0 : c = 0 := by
      rcases Nat.lt_or_ge c 1 with h | h
      · omega
      · exfalso; apply hge; omega
    subst hc0
    obtain ⟨e1, e2⟩ := div_mod_unique' (p := 2 * Q * d + (2 * (0 * 2 ^ 127 + r0) + b)) (d := d)
      (q := 2 * Q) (r := 2 * (0 * 2 ^ 127 + r0) + b) (not_le.1 hge) (by ring)
    have hcond : ¬ (0 = 1 ∨ d ≤ r0 * 2 + b) := by omega
    rw [ite_eq_right hcond, e1, e2]
    refine Prod.ext ?_ ?_
    · dsimp only; omega
    · dsimp only; rw [pow_succ]; ring

/-- The running dividend after `128 - k` bits: `high`, then the top bits of `low`. -/
def running (high low k : ℕ) : ℕ := high * 2 ^ (128 - k) + low / 2 ^ k

theorem running_succ {high low k : ℕ} (hk : k < 128) :
    running high low k = 2 * running high low (k + 1) + low / 2 ^ k % 2 := by
  unfold running
  have e1 : 2 ^ (128 - k) = 2 * 2 ^ (128 - (k + 1)) := by
    rw [← pow_succ']; congr 1; omega
  have e2 : low / 2 ^ (k + 1) = low / 2 ^ k / 2 := by rw [pow_succ, Nat.div_div_eq_div_mul]
  have e3 := Nat.div_add_mod (low / 2 ^ k) 2
  rw [e1, e2, mul_left_comm]
  omega

/-- **The bit loop is exact long division**: after all 128 bits the quotient and the
remainder of `high · 2 ^ 128 + low` by `d`, for `high < d`. -/
theorem divLoop_eq {high low d : ℕ} (hd : d < 2 ^ 128) (hd0 : 0 < d) :
    ∀ k, k ≤ 128 → ∀ r Q, r = running high low k % d → Q = running high low k / d →
      divLoop low d k (r, Q * 2 ^ k)
        = ((high * 2 ^ 128 + low) % d, (high * 2 ^ 128 + low) / d) := by
  intro k
  induction k with
  | zero =>
    intro _ r Q hr hQ
    unfold divLoop
    unfold running at hr hQ
    simp only [Nat.sub_zero, pow_zero, Nat.div_one] at hr hQ
    rw [hr, hQ, pow_zero, mul_one]
  | succ k ih =>
    intro hk r Q hr hQ
    unfold divLoop
    have hrd : r < d := by rw [hr]; exact Nat.mod_lt _ hd0
    rw [divStep_eq hd hrd]
    have hM := Nat.div_add_mod' (running high low (k + 1)) d
    rw [← hr, ← hQ] at hM
    have hrun := running_succ (high := high) (low := low) (by omega : k < 128)
    have e : 2 * (Q * d + r) + low / 2 ^ k % 2 = running high low k := by
      rw [hrun, ← hM]
    rw [e]
    exact ih (by omega) _ _ rfl rfl

/-- **`mul_div_floor` is exact**: `⌊a · b / d⌋` when `d > 0` and the quotient fits `u128`,
`None` otherwise. No overflow check inside it fires. -/
theorem mulDivFloor_eq {a b d : ℕ} (ha : a < 2 ^ 128) (hb : b < 2 ^ 128) (hd : d < 2 ^ 128) :
    mulDivFloor a b d
      = .ok (if d = 0 then none else if a * b / d < 2 ^ 128 then some (a * b / d) else none) := by
  unfold mulDivFloor
  rcases Nat.eq_zero_or_pos d with rfl | hd0
  · simp
  rw [ite_eq_right hd0.ne', ite_eq_right hd0.ne']
  by_cases hp : a * b < 2 ^ 128
  · rw [ite_eq_left hp, pdiv_ok hd0.ne', Res.ok_bind,
      ite_eq_left (lt_of_le_of_lt (Nat.div_le_self _ _) hp)]
  rw [ite_eq_right hp]
  have ha1 : a / 2 ^ 64 < 2 ^ 64 := by omega
  have hb1 : b / 2 ^ 64 < 2 ^ 64 := by omega
  have ha0 : a % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have hb0 : b % 2 ^ 64 < 2 ^ 64 := Nat.mod_lt _ (by positivity)
  have bound : ∀ x y : ℕ, x < 2 ^ 64 → y < 2 ^ 64 → x * y ≤ Limb.limbMax := fun x y hx hy =>
    Nat.mul_le_mul (by omega) (by omega)
  rw [pmul_ok (Limb.limb_mul_lt ha0 hb0), Res.ok_bind, pmul_ok (Limb.limb_mul_lt ha0 hb1),
    Res.ok_bind, pmul_ok (Limb.limb_mul_lt ha1 hb0), Res.ok_bind,
    pmul_ok (Limb.limb_mul_lt ha1 hb1), Res.ok_bind,
    Limb.productCarry_eq (bound _ _ ha0 hb0) (bound _ _ ha0 hb1) (bound _ _ ha1 hb0)
      (bound _ _ ha1 hb1), Res.ok_bind]
  have key : a / 2 ^ 64 * (b / 2 ^ 64) * 2 ^ 128
      + (a % 2 ^ 64 * (b / 2 ^ 64) + a / 2 ^ 64 * (b % 2 ^ 64)) * 2 ^ 64
      + a % 2 ^ 64 * (b % 2 ^ 64) = a * b := by
    have ea := Nat.div_add_mod' a (2 ^ 64)
    have eb := Nat.div_add_mod' b (2 ^ 64)
    conv_rhs => rw [← ea, ← eb]
    rw [show (2 : ℕ) ^ 128 = 2 ^ 64 * 2 ^ 64 by rw [← pow_add]]
    ring
  rw [key]
  dsimp only
  have hiff : a * b / d < 2 ^ 128 ↔ a * b / 2 ^ 128 < d := by
    rw [Nat.div_lt_iff_lt_mul hd0, Nat.div_lt_iff_lt_mul (by positivity), Nat.mul_comm (2 ^ 128) d]
  by_cases hq : a * b / 2 ^ 128 < d
  · rw [ite_eq_right (not_le.2 hq), ite_eq_left (hiff.2 hq)]
    have hlow : a * b % 2 ^ 128 < 2 ^ 128 := Nat.mod_lt _ (by positivity)
    have h0 : (a * b / 2 ^ 128) = (a * b / 2 ^ 128) % d := (Nat.mod_eq_of_lt hq).symm
    have hrun : running (a * b / 2 ^ 128) (a * b % 2 ^ 128) 128 = a * b / 2 ^ 128 := by
      unfold running; rw [Nat.sub_self, pow_zero, mul_one, Nat.div_eq_of_lt hlow, add_zero]
    have := divLoop_eq (high := a * b / 2 ^ 128) (low := a * b % 2 ^ 128) hd hd0 128 le_rfl
      (a * b / 2 ^ 128) 0 (by rw [hrun]; exact h0) (by rw [hrun, Nat.div_eq_of_lt hq])
    rw [zero_mul] at this
    rw [this, Nat.div_add_mod']
  · rw [ite_eq_left (not_lt.1 hq), ite_eq_right (mt hiff.1 hq)]

/-! ## Values at the order's price -/

/-- `PRICE_SCALE`. -/
abbrev priceScale : ℕ := 10 ^ 18

/-- `pow10(decimals)`: `10u128.checked_pow(decimals)`, `Err` past `u128`. -/
def pow10 (decimals : ℕ) : Res ℕ := if 10 ^ decimals < 2 ^ 128 then .ok (10 ^ decimals) else .err

/-- `.ok_or(..)?` on an `Option`. -/
def orErr (r : Option ℕ) : Res ℕ :=
  match r with
  | some v => .ok v
  | none => .err

/-- `quote_value(base, price_e18, base_decimals, quote_decimals)`. -/
def quoteValue (base price bd qd : ℕ) : Res ℕ :=
  pow10 qd >>= fun sq => cmul 128 base sq >>= fun scaled =>
  pow10 bd >>= fun sb => cmul 128 priceScale sb >>= fun den =>
  mulDivFloor scaled price den >>= orErr

/-- **`quote_value` is one floor**, `⌊b · 10^qd · p / (10^18 · 10^bd)⌋`, or `Err` when a power of
ten, a scaled amount or the result passes `u128`. -/
theorem quoteValue_eq {base price bd qd : ℕ} (hp : price < 2 ^ 128) :
    quoteValue base price bd qd
      = if 10 ^ qd < 2 ^ 128 ∧ base * 10 ^ qd < 2 ^ 128 ∧ priceScale * 10 ^ bd < 2 ^ 128 ∧
          base * 10 ^ qd * price / (priceScale * 10 ^ bd) < 2 ^ 128 then
        .ok (base * 10 ^ qd * price / (priceScale * 10 ^ bd)) else .err := by
  unfold quoteValue pow10
  by_cases h1 : 10 ^ qd < 2 ^ 128
  swap
  · rw [ite_eq_right h1, Res.err_bind, ite_eq_right (by tauto)]
  rw [ite_eq_left h1, Res.ok_bind]
  by_cases h2 : base * 10 ^ qd < 2 ^ 128
  swap
  · rw [cmul_err h2, Res.err_bind, ite_eq_right (by tauto)]
  rw [cmul_ok h2, Res.ok_bind]
  by_cases h3 : priceScale * 10 ^ bd < 2 ^ 128
  swap
  · by_cases h3' : 10 ^ bd < 2 ^ 128
    · rw [ite_eq_left h3', Res.ok_bind, cmul_err h3, Res.err_bind, ite_eq_right (by tauto)]
    · rw [ite_eq_right h3', Res.err_bind, ite_eq_right (by tauto)]
  have h3' : 10 ^ bd < 2 ^ 128 := lt_of_le_of_lt (Nat.le_mul_of_pos_left _ (by positivity)) h3
  have hd0 : priceScale * 10 ^ bd ≠ 0 := by positivity
  rw [ite_eq_left h3', Res.ok_bind, cmul_ok h3, Res.ok_bind, mulDivFloor_eq h2 hp h3,
    ite_eq_right hd0, Res.ok_bind]
  by_cases h4 : base * 10 ^ qd * price / (priceScale * 10 ^ bd) < 2 ^ 128
  · rw [ite_eq_left h4, ite_eq_left ⟨h1, h2, h3, h4⟩]; rfl
  · rw [ite_eq_right h4, ite_eq_right (by tauto)]; rfl

/-- `base_value(quote, price_e18, base_decimals, quote_decimals)`. -/
def baseValue (quote price bd qd : ℕ) : Res ℕ :=
  pow10 bd >>= fun sb => cmul 128 quote sb >>= fun scaled =>
  (mulDivFloor scaled priceScale price >>= orErr) >>= fun atPrice =>
  pow10 qd >>= fun sq => pdiv atPrice sq

/-- **`base_value` is one floor**, `⌊q · 10^bd · 10^18 / (p · 10^qd)⌋`: dividing by the price
first loses nothing. `Err` for a zero price or when an intermediate passes `u128`. -/
theorem baseValue_eq {quote price bd qd : ℕ} (hp : price < 2 ^ 128) :
    baseValue quote price bd qd
      = if 0 < price ∧ 10 ^ bd < 2 ^ 128 ∧ quote * 10 ^ bd < 2 ^ 128 ∧
          quote * 10 ^ bd * priceScale / price < 2 ^ 128 ∧ 10 ^ qd < 2 ^ 128 then
        .ok (quote * 10 ^ bd * priceScale / (price * 10 ^ qd)) else .err := by
  unfold baseValue pow10
  by_cases h1 : 10 ^ bd < 2 ^ 128
  swap
  · rw [ite_eq_right h1, Res.err_bind, ite_eq_right (by tauto)]
  rw [ite_eq_left h1, Res.ok_bind]
  by_cases h2 : quote * 10 ^ bd < 2 ^ 128
  swap
  · rw [cmul_err h2, Res.err_bind, ite_eq_right (by tauto)]
  rw [cmul_ok h2, Res.ok_bind, mulDivFloor_eq h2 (by norm_num) hp]
  rcases Nat.eq_zero_or_pos price with rfl | hp0
  · rw [ite_eq_left rfl, Res.ok_bind]
    simp only [lt_irrefl, false_and, ↓reduceIte]
    rfl
  rw [ite_eq_right hp0.ne', Res.ok_bind]
  by_cases h4 : quote * 10 ^ bd * priceScale / price < 2 ^ 128
  swap
  · rw [ite_eq_right h4]
    simp only [h4, false_and, and_false, ↓reduceIte]
    rfl
  rw [ite_eq_left h4]
  show (Res.ok _ >>= _) = _
  rw [Res.ok_bind]
  by_cases h5 : 10 ^ qd < 2 ^ 128
  · rw [ite_eq_left h5, Res.ok_bind, pdiv_ok (by positivity), ite_eq_left ⟨hp0, h1, h2, h4, h5⟩,
      Nat.div_div_eq_div_mul]
  · rw [ite_eq_right h5, Res.err_bind, ite_eq_right (by tauto)]

/-! ## `less_bps` -/

/-- `less_bps(amount, bps)`: `amount - amount * bps / 10_000`. -/
def lessBps (amount bps : ℕ) : Res ℕ := pmul 128 amount bps >>= fun p => psub amount (p / 10000)

theorem lessBps_eq {amount bps : ℕ} (hbps : bps ≤ 10000) (h : amount * bps < 2 ^ 128) :
    lessBps amount bps = .ok (amount - amount * bps / 10000) := by
  unfold lessBps
  have : amount * bps / 10000 ≤ amount := by
    apply Nat.div_le_of_le_mul
    calc amount * bps ≤ amount * 10000 := Nat.mul_le_mul_left _ hbps
      _ = 10000 * amount := Nat.mul_comm _ _
  rw [pmul_ok h, Res.ok_bind, psub_ok this]

/-- `less_bps` panics, reverting the execution, when `amount * bps` passes `u128`. -/
theorem lessBps_panic {amount bps : ℕ} (h : ¬ amount * bps < 2 ^ 128) :
    lessBps amount bps = .panic := by
  unfold lessBps pmul; rw [ite_eq_right h]; rfl

/-- `less_bps` rounds the result up: it is `⌈amount · (10^4 - bps) / 10^4⌉`. -/
theorem lessBps_bounds {amount bps : ℕ} (hbps : bps ≤ 10000) :
    amount * (10000 - bps) ≤ (amount - amount * bps / 10000) * 10000 ∧
      (amount - amount * bps / 10000) * 10000 < amount * (10000 - bps) + 10000 := by
  have e := Nat.div_add_mod (amount * bps) 10000
  have hm := Nat.mod_lt (amount * bps) (by norm_num : 0 < 10000)
  have hle : amount * bps ≤ amount * 10000 := Nat.mul_le_mul_left _ hbps
  have hs : amount * (10000 - bps) = amount * 10000 - amount * bps := Nat.mul_sub _ _ _
  rw [hs]
  generalize amount * bps / 10000 = t at *
  generalize amount * bps % 10000 = m at *
  generalize amount * bps = x at *
  have : t ≤ amount := by omega
  rw [Nat.sub_mul]
  omega

/-! ## `rebalancing_swap` -/

/-- `rebalancing_swap(base, quote, base_reserve, quote_reserve, price_e18, ..)`. The
`then_some` argument, with its `u64::try_from(..)?`, is evaluated before the test. -/
def rebalancingSwap (base quote rb rq price bd qd : ℕ) : Res (Option (Bool × ℕ)) :=
  require (0 < rb ∧ 0 < rq) >>= fun _ =>
  quoteValue rb price bd qd >>= fun v =>
  cadd 128 v rq >>= fun den =>
  (mulDivFloor quote rb rq >>= orErr) >>= fun qib =>
  if qib < base then
    psub base qib >>= fun surplus =>
    (mulDivFloor surplus rq den >>= orErr) >>= fun sell =>
    (if sell < 2 ^ 64 then .ok sell else .err) >>= fun sell =>
    .ok (if 0 < sell then some (true, sell) else none)
  else
    (mulDivFloor base rq rb >>= orErr) >>= fun biq =>
    if biq < quote then
      psub quote biq >>= fun surplus =>
      (mulDivFloor surplus v den >>= orErr) >>= fun sell =>
      (if sell < 2 ^ 64 then .ok sell else .err) >>= fun sell =>
      .ok (if 0 < sell then some (false, sell) else none)
    else .ok none

theorem orErr_floor {a b d : ℕ} (ha : a < 2 ^ 128) (hb : b < 2 ^ 128) (hd0 : 0 < d)
    (hd : d < 2 ^ 128) (hq : a * b / d < 2 ^ 128) :
    (mulDivFloor a b d >>= orErr) = .ok (a * b / d) := by
  rw [mulDivFloor_eq ha hb hd, ite_eq_right hd0.ne', ite_eq_left hq]; rfl

section Rebalance

variable {base quote rb rq price bd qd V : ℕ}

/-- **Selling base.** When the claimed base exceeds what the claimed quote is worth at the
reserve ratio, the order sells `x = ⌊(b - ⌊q·Rb/Rq⌋) · Rq / (V + Rq)⌋` base, `V` the quote value of
the base reserve. It never sells more than it holds and never errs. -/
theorem rebalancingSwap_base (hb : base < 2 ^ 64) (hq : quote < 2 ^ 64) (hrb0 : 0 < rb)
    (hrb : rb < 2 ^ 64) (hrq0 : 0 < rq) (hrq : rq < 2 ^ 64)
    (hv : quoteValue rb price bd qd = .ok V) (hV : V + rq < 2 ^ 128)
    (hf : quote * rb / rq < base) :
    rebalancingSwap base quote rb rq price bd qd
      = .ok (if 0 < (base - quote * rb / rq) * rq / (V + rq) then
          some (true, (base - quote * rb / rq) * rq / (V + rq)) else none) ∧
      (base - quote * rb / rq) * rq / (V + rq) ≤ base := by
  have hle : (base - quote * rb / rq) * rq / (V + rq) ≤ base - quote * rb / rq := by
    apply Nat.div_le_of_le_mul
    calc (base - quote * rb / rq) * rq ≤ (base - quote * rb / rq) * (V + rq) :=
          Nat.mul_le_mul_left _ (by omega)
      _ = (V + rq) * (base - quote * rb / rq) := Nat.mul_comm _ _
  have hle' := le_trans hle (Nat.sub_le _ _)
  refine ⟨?_, hle'⟩
  have hqr : quote * rb < 2 ^ 128 := Limb.limb_mul_lt hq hrb
  have hs64 : base - quote * rb / rq < 2 ^ 64 := lt_of_le_of_lt (Nat.sub_le _ _) hb
  have hsr : (base - quote * rb / rq) * rq < 2 ^ 128 := Limb.limb_mul_lt hs64 hrq
  unfold rebalancingSwap
  rw [require_of ⟨hrb0, hrq0⟩, Res.ok_bind, hv, Res.ok_bind, cadd_ok hV, Res.ok_bind,
    orErr_floor (by omega) (by omega) hrq0 (by omega) (lt_of_le_of_lt (Nat.div_le_self _ _) hqr),
    Res.ok_bind, ite_eq_left hf, psub_ok hf.le, Res.ok_bind,
    orErr_floor (by omega) (by omega) (by omega) hV (lt_of_le_of_lt (Nat.div_le_self _ _) hsr),
    Res.ok_bind, ite_eq_left (lt_of_le_of_lt hle' hb), Res.ok_bind]

/-- **Selling quote.** When instead the claimed quote exceeds what the claimed base is
worth at the reserve ratio, the order sells `y = ⌊(q - ⌊b·Rq/Rb⌋) · V / (V + Rq)⌋` quote. -/
theorem rebalancingSwap_quote (hb : base < 2 ^ 64) (hq : quote < 2 ^ 64) (hrb0 : 0 < rb)
    (hrb : rb < 2 ^ 64) (hrq0 : 0 < rq) (hrq : rq < 2 ^ 64)
    (hv : quoteValue rb price bd qd = .ok V) (hV : V + rq < 2 ^ 128)
    (hf : ¬ quote * rb / rq < base) (hg : base * rq / rb < quote) :
    rebalancingSwap base quote rb rq price bd qd
      = .ok (if 0 < (quote - base * rq / rb) * V / (V + rq) then
          some (false, (quote - base * rq / rb) * V / (V + rq)) else none) ∧
      (quote - base * rq / rb) * V / (V + rq) ≤ quote := by
  have hle : (quote - base * rq / rb) * V / (V + rq) ≤ quote - base * rq / rb := by
    apply Nat.div_le_of_le_mul
    calc (quote - base * rq / rb) * V ≤ (quote - base * rq / rb) * (V + rq) :=
          Nat.mul_le_mul_left _ (by omega)
      _ = (V + rq) * (quote - base * rq / rb) := Nat.mul_comm _ _
  have hle' := le_trans hle (Nat.sub_le _ _)
  refine ⟨?_, hle'⟩
  have hqr : quote * rb < 2 ^ 128 := Limb.limb_mul_lt hq hrb
  have hbr : base * rq < 2 ^ 128 := Limb.limb_mul_lt hb hrq
  have hV' : V < 2 ^ 128 := by omega
  have hs64 : quote - base * rq / rb < 2 ^ 64 := lt_of_le_of_lt (Nat.sub_le _ _) hq
  unfold rebalancingSwap
  rw [require_of ⟨hrb0, hrq0⟩, Res.ok_bind, hv, Res.ok_bind, cadd_ok hV, Res.ok_bind,
    orErr_floor (by omega) (by omega) hrq0 (by omega) (lt_of_le_of_lt (Nat.div_le_self _ _) hqr),
    Res.ok_bind, ite_eq_right hf,
    orErr_floor (by omega) (by omega) hrb0 (by omega) (lt_of_le_of_lt (Nat.div_le_self _ _) hbr),
    Res.ok_bind, ite_eq_left hg, psub_ok hg.le, Res.ok_bind,
    orErr_floor (by omega) hV' (by omega) hV (lt_of_le_of_lt hle (by omega)), Res.ok_bind,
    ite_eq_left (lt_of_le_of_lt hle' hq), Res.ok_bind]

/-- Neither side has a surplus: nothing is sold. -/
theorem rebalancingSwap_none (hb : base < 2 ^ 64) (hq : quote < 2 ^ 64) (hrb0 : 0 < rb)
    (hrb : rb < 2 ^ 64) (hrq0 : 0 < rq) (hrq : rq < 2 ^ 64)
    (hv : quoteValue rb price bd qd = .ok V) (hV : V + rq < 2 ^ 128)
    (hf : ¬ quote * rb / rq < base) (hg : ¬ base * rq / rb < quote) :
    rebalancingSwap base quote rb rq price bd qd = .ok none := by
  have hqr : quote * rb < 2 ^ 128 := Limb.limb_mul_lt hq hrb
  have hbr : base * rq < 2 ^ 128 := Limb.limb_mul_lt hb hrq
  unfold rebalancingSwap
  rw [require_of ⟨hrb0, hrq0⟩, Res.ok_bind, hv, Res.ok_bind, cadd_ok hV, Res.ok_bind,
    orErr_floor (by omega) (by omega) hrq0 (by omega) (lt_of_le_of_lt (Nat.div_le_self _ _) hqr),
    Res.ok_bind, ite_eq_right hf,
    orErr_floor (by omega) (by omega) hrb0 (by omega) (lt_of_le_of_lt (Nat.div_le_self _ _) hbr),
    Res.ok_bind, ite_eq_right hg]

end Rebalance

/-- **The base sale is within one atom of the exact one.** With `D = V + Rq` and the exact
real sale `x* = (b·Rq - q·Rb) / D`: `x* - 1 < x < x* + 1`. Valued at `P = V / Rb`, what is left,
`(b - x, q + x·P)`, has the base-side surplus `E / Rq` with `E = b·Rq - q·Rb - x·D` (zero at the
reserve ratio) in `(-1, D / Rq) = (-1, 1 + V / Rq)` base atoms. -/
theorem base_residual {b q rb rq V : ℕ} (hrq0 : 0 < rq) (hf : q * rb / rq < b) :
    q * rb < b * rq ∧
      (b - q * rb / rq) * rq / (V + rq) * (V + rq) < b * rq - q * rb + rq ∧
      b * rq - q * rb < ((b - q * rb / rq) * rq / (V + rq) + 1) * (V + rq) ∧
      -(rq : ℤ) < (b : ℤ) * rq - q * rb - ((b - q * rb / rq) * rq / (V + rq) : ℕ) * (V + rq) ∧
      (b : ℤ) * rq - q * rb - ((b - q * rb / rq) * rq / (V + rq) : ℕ) * (V + rq) < V + rq := by
  have hD : 0 < V + rq := by omega
  have f1 := Nat.div_mul_le_self (q * rb) rq
  have f2 := Nat.lt_div_mul_add (a := q * rb) hrq0
  have x1 := Nat.div_mul_le_self ((b - q * rb / rq) * rq) (V + rq)
  have x2 := Nat.lt_div_mul_add (a := (b - q * rb / rq) * rq) hD
  have hlt : q * rb / rq * rq + rq ≤ b * rq := by
    have := Nat.mul_le_mul_right rq hf; rw [Nat.succ_mul] at this; exact this
  have hsub : (b - q * rb / rq) * rq = b * rq - q * rb / rq * rq := Nat.sub_mul _ _ _
  obtain ⟨h1, h2, h3⟩ : q * rb < b * rq ∧
      (b - q * rb / rq) * rq / (V + rq) * (V + rq) < b * rq - q * rb + rq ∧
      b * rq - q * rb < ((b - q * rb / rq) * rq / (V + rq) + 1) * (V + rq) := by
    rw [hsub] at x1 x2 ⊢
    rw [add_mul, one_mul]
    generalize (b * rq - q * rb / rq * rq) / (V + rq) = y at *
    generalize q * rb / rq * rq = F at *
    generalize b * rq = B at *
    generalize q * rb = Qr at *
    generalize V + rq = D at *
    omega
  refine ⟨h1, h2, h3, ?_, ?_⟩
  · have := h2; zify [h1.le] at this; push_cast at this ⊢; linarith
  · have := h3; zify [h1.le] at this; push_cast at this ⊢; linarith

/-- **The quote sale is within one atom of the exact one**, `y* = (q·Rb - b·Rq) · V / (Rb · D)`.
Valued at `P = V / Rb`, the quote-side surplus left, `(q - y) - (b + y / P) · Rq / Rb`, is
`-F / (Rb · V)` with `F = (b·Rq - q·Rb)·V + y·Rb·D`, which lies in `(-Rb·D, Rb·V)`: between `-1`
and `D / V = 1 + Rq / V` quote atoms. -/
theorem quote_residual {b q rb rq V : ℕ} (hrb0 : 0 < rb) (hrq0 : 0 < rq) (hV0' : 0 < V)
    (hg : b * rq / rb < q) :
    -((rb : ℤ) * (V + rq))
        < ((b : ℤ) * rq - q * rb) * V + ((q - b * rq / rb) * V / (V + rq) : ℕ) * rb * (V + rq) ∧
      ((b : ℤ) * rq - q * rb) * V + ((q - b * rq / rb) * V / (V + rq) : ℕ) * rb * (V + rq)
        < rb * V := by
  have hD : 0 < V + rq := by omega
  have g1 := Nat.div_mul_le_self (b * rq) rb
  have g2 := Nat.lt_div_mul_add (a := b * rq) hrb0
  have y1 := Nat.div_mul_le_self ((q - b * rq / rb) * V) (V + rq)
  have y2 := Nat.lt_div_mul_add (a := (q - b * rq / rb) * V) hD
  have hsub : (q - b * rq / rb) * V = q * V - b * rq / rb * V := Nat.sub_mul _ _ _
  have hgq : b * rq / rb * V ≤ q * V := Nat.mul_le_mul_right _ hg.le
  rw [hsub] at y1 y2 ⊢
  generalize (q * V - b * rq / rb * V) / (V + rq) = z at *
  generalize b * rq / rb = g at *
  have e1 : (z : ℤ) * (V + rq) ≤ (q : ℤ) * V - g * V := by
    zify [hgq] at y1; linarith
  have e2 : (q : ℤ) * V - g * V < z * (V + rq) + (V + rq) := by
    zify [hgq] at y2; linarith
  have e3 : (g : ℤ) * rb ≤ b * rq := by exact_mod_cast g1
  have e4 : (b : ℤ) * rq < g * rb + rb := by
    zify at g2; linarith
  have hV0 : (0 : ℤ) ≤ V := by positivity
  have hrb' : (0 : ℤ) < rb := by exact_mod_cast hrb0
  constructor
  · -- `z·D·Rb > (q - g)·V·Rb - D·Rb ≥ (q·Rb - b·Rq)·V - D·Rb`.
    have m1 : ((q : ℤ) * V - g * V) * rb < (z * (V + rq) + (V + rq)) * rb :=
      mul_lt_mul_of_pos_right e2 hrb'
    have m2 : (g : ℤ) * rb * V ≤ b * rq * V := mul_le_mul_of_nonneg_right e3 hV0
    nlinarith
  · have m1 : (z : ℤ) * (V + rq) * rb ≤ ((q : ℤ) * V - g * V) * rb :=
      mul_le_mul_of_nonneg_right e1 hrb'.le
    have hVpos : (0 : ℤ) < V := by exact_mod_cast hV0'
    have m3 : (b : ℤ) * rq * V < (g * rb + rb) * V := mul_lt_mul_of_pos_right e4 hVpos
    nlinarith

/-! ## `proportional_srlp` against Dusk's mint -/

/-- `side(amount, reserve)`: `mul_div_floor(amount, supply, reserve).unwrap_or(0)`. -/
def side (amount supply reserve : ℕ) : Res ℕ :=
  mulDivFloor amount supply reserve >>= fun r => .ok (r.getD 0)

/-- `proportional_srlp(base, quote, base_reserve, quote_reserve, supply)`. -/
def proportionalSrlp (base quote rb rq supply : ℕ) : Res ℕ :=
  if rb = 0 ∨ rq = 0 then .ok 0
  else side base supply rb >>= fun x => side quote supply rq >>= fun y => .ok (min x y)

/-- Dusk's `ReserveShares::shares_for_deposit(reserve_before, deposit_amount)`. -/
def sharesForDeposit (supply reserve amount : ℕ) : Res ℕ :=
  if supply = 0 ∨ reserve = 0 then .ok amount
  else cmul 128 amount supply >>= fun p => if p / reserve < 2 ^ 64 then .ok (p / reserve) else .err

/-- Dusk's `srlp_for_deposit` once the pool has liquidity: the smaller side's shares. -/
def srlpForDeposit (supply rb rq base quote : ℕ) : Res ℕ :=
  sharesForDeposit supply rb base >>= fun x => sharesForDeposit supply rq quote >>= fun y =>
  .ok (min x y)

theorem side_eq {amount supply reserve : ℕ} (ha : amount < 2 ^ 64) (hs : supply < 2 ^ 64)
    (hr0 : 0 < reserve) (hr : reserve < 2 ^ 64) :
    side amount supply reserve = .ok (amount * supply / reserve) := by
  unfold side
  have hp : amount * supply < 2 ^ 128 := Limb.limb_mul_lt ha hs
  rw [mulDivFloor_eq (by omega) (by omega) (by omega), ite_eq_right hr0.ne',
    ite_eq_left (lt_of_le_of_lt (Nat.div_le_self _ _) hp), Res.ok_bind]
  rfl

/-- **`proportional_srlp` is `min(⌊b·S/Rb⌋, ⌊q·S/Rq⌋)`** for `u64` amounts, reserves and supply. -/
theorem proportionalSrlp_eq {b q rb rq S : ℕ} (hb : b < 2 ^ 64) (hq : q < 2 ^ 64)
    (hrb0 : 0 < rb) (hrb : rb < 2 ^ 64) (hrq0 : 0 < rq) (hrq : rq < 2 ^ 64) (hS : S < 2 ^ 64) :
    proportionalSrlp b q rb rq S = .ok (min (b * S / rb) (q * S / rq)) := by
  unfold proportionalSrlp
  rw [ite_eq_right (by omega), side_eq hb hS hrb0 hrb, Res.ok_bind, side_eq hq hS hrq0 hrq,
    Res.ok_bind]

/-- **The order's expected mint is Dusk's**: whenever Dusk's `srlp_for_deposit` accepts a
deposit on the reserves and supply the order read (a pool with liquidity), it mints exactly
`proportional_srlp`; when Dusk refuses (a side's shares pass `u64`), the order's minimum
does not fit `u64` either. Dusk then scales the mint down for a protected recenter bucket
(`bucket_scaled_le`), so the final mint is at most `proportional_srlp`. -/
theorem proportionalSrlp_le_dusk {b q rb rq S m : ℕ} (hb : b < 2 ^ 64) (hq : q < 2 ^ 64)
    (hrb0 : 0 < rb) (hrb : rb < 2 ^ 64) (hrq0 : 0 < rq) (hrq : rq < 2 ^ 64) (hS0 : 0 < S)
    (hS : S < 2 ^ 64) (hm : srlpForDeposit S rb rq b q = .ok m) :
    proportionalSrlp b q rb rq S = .ok m := by
  rw [proportionalSrlp_eq hb hq hrb0 hrb hrq0 hrq hS]
  unfold srlpForDeposit sharesForDeposit at hm
  rw [ite_eq_right (by omega), cmul_ok (Limb.limb_mul_lt hb hS), Res.ok_bind] at hm
  by_cases h1 : b * S / rb < 2 ^ 64
  · rw [ite_eq_left h1, Res.ok_bind, ite_eq_right (by omega), cmul_ok (Limb.limb_mul_lt hq hS),
      Res.ok_bind] at hm
    by_cases h2 : q * S / rq < 2 ^ 64
    · rw [ite_eq_left h2, Res.ok_bind] at hm; exact hm
    · rw [ite_eq_right h2, Res.err_bind] at hm; cases hm
  · rw [ite_eq_right h1, Res.err_bind] at hm; cases hm

/-- Dusk's scaling for a protected recenter bucket, `⌊srlp · R / (R + B)⌋`, never raises
the mint. With `B > 0` it can bring it below the order's minimum (`less_bps` of
`proportional_srlp`), and the deposit then reverts. -/
theorem bucket_scaled_le (srlp R B : ℕ) : srlp * R / (R + B) ≤ srlp := by
  rcases Nat.eq_zero_or_pos (R + B) with h | h
  · rw [h, Nat.div_zero]; exact Nat.zero_le _
  · apply Nat.div_le_of_le_mul
    calc srlp * R ≤ srlp * (R + B) := Nat.mul_le_mul_left _ (Nat.le_add_right _ _)
      _ = (R + B) * srlp := Nat.mul_comm _ _

/-! ## The swap allowance, `SWAP_ROUNDING_UNITS = 12` -/

/-- A swap minimum with an allowance of `k` coarse units: `less_bps(value(amount), slippage)`
less `k · (value(1) + 1)`, saturating. `value(x) = ⌊x · n / m⌋` is `quote_value` or `base_value`
at the order's price (`quoteValue_eq`, `baseValue_eq`). -/
def minOutK (k a n m s : ℕ) : ℕ :=
  (a * n / m - a * n / m * s / 10000) - k * (n / m + 1)

/-- The code's minimum: twelve coarse units (`SWAP_ROUNDING_UNITS`). -/
def minOut (a n m s : ℕ) : ℕ := minOutK 12 a n m s

/-- **When the allowance covers Dusk's rounding.** Let the swap pay `R` input atoms of hLP
settlement rounding, then a fee `F` rounded up from a rate `f` on what is left, and return
at least the floor of the rest at the valuation price (`out ≥ ⌊(a - R - F) · n / m⌋`: the
price impact of the curve is what the owner's slippage covers, so it is left out). If the
slippage covers the fee rate and `(R + 1) · n + m ≤ k · (⌊n/m⌋ + 1) · m`, that is
`(R + 1) · value(1 atom) + 1 ≤ k units`, the swap meets the minimum with `k` units. -/
theorem allowance_covers {k a R F n m s f out : ℕ} (hm : 0 < m) (hfs : f ≤ s) (hs : s ≤ 10000)
    (hRF : R + F ≤ a) (hF : F * 10000 < (a - R) * f + 10000)
    (hout : (a - R - F) * n / m ≤ out) (hcond : (R + 1) * n + m ≤ k * (n / m + 1) * m) :
    minOutK k a n m s ≤ out := by
  obtain ⟨A, rfl⟩ : ∃ A, a = A + R + F := ⟨a - R - F, by omega⟩
  rw [show A + R + F - R - F = A by omega] at hout
  rw [show A + R + F - R = A + F by omega] at hF
  unfold minOutK
  have hWm : (A + R + F) * n / m * m ≤ (A + R + F) * n := Nat.div_mul_le_self _ _
  obtain ⟨hL1, hL2⟩ := lessBps_bounds (amount := (A + R + F) * n / m) hs
  have ho : A * n < (out + 1) * m := by
    have := Nat.lt_div_mul_add (a := A * n) hm
    have h2 := Nat.mul_le_mul_right m hout
    calc A * n < A * n / m * m + m := this
      _ ≤ out * m + m := by omega
      _ = (out + 1) * m := by ring
  generalize (A + R + F) * n / m = W at *
  generalize W - W * s / 10000 = L at *
  generalize n / m = v at *
  generalize k * (v + 1) = U at *
  suffices hmain : L ≤ out + U by omega
  by_contra hcon
  rw [not_le] at hcon
  have c1 : (W : ℤ) * m ≤ (A + R + F) * n := by exact_mod_cast hWm
  have c2 : (L : ℤ) * 10000 < W * (10000 - s) + 10000 := by
    have := hL2; zify [hs] at this; exact this
  have c3 : (F : ℤ) * 10000 < (A + F) * f + 10000 := by exact_mod_cast hF
  have c4 : (A : ℤ) * n < (out + 1) * m := by exact_mod_cast ho
  have c5 : (out : ℤ) + U < L := by exact_mod_cast hcon
  have c6 : ((R : ℤ) + 1) * n + m ≤ U * m := by exact_mod_cast hcond
  have hs' : (s : ℤ) ≤ 10000 := by exact_mod_cast hs
  have hfs' : (f : ℤ) ≤ s := by exact_mod_cast hfs
  have hnn : (0 : ℤ) ≤ n := by positivity
  have hm' : (0 : ℤ) < m := by exact_mod_cast hm
  have i1 : ((W : ℤ) * m) * (10000 - s) ≤ ((A + R + F) * n) * (10000 - s) :=
    mul_le_mul_of_nonneg_right c1 (by linarith)
  have i2 : (L : ℤ) * 10000 * m < ((W : ℤ) * (10000 - s) + 10000) * m :=
    mul_lt_mul_of_pos_right c2 hm'
  have i3 : (F : ℤ) * 10000 * n ≤ (((A : ℤ) + F) * f + 10000) * n :=
    mul_le_mul_of_nonneg_right c3.le hnn
  have i4 : ((out : ℤ) + U + 1) * 10000 * m ≤ (L : ℤ) * 10000 * m := by
    have : ((out : ℤ) + U + 1) * 10000 ≤ L * 10000 := by linarith
    exact mul_le_mul_of_nonneg_right this hm'.le
  have i5 : (A : ℤ) * n * f ≤ (A : ℤ) * n * s := mul_le_mul_of_nonneg_left hfs' (by positivity)
  have i6 : (F : ℤ) * n * f ≤ (F : ℤ) * n * s := mul_le_mul_of_nonneg_left hfs' (by positivity)
  have i7 : (0 : ℤ) ≤ (R : ℤ) * n * s := by positivity
  have i8 : (0 : ℤ) ≤ (F : ℤ) * n * s := by positivity
  nlinarith

/-- `settlement_rounding_atoms` for a vault whose target is the token paid with:
`denormalize_amount_ceil(normalize_amount(1) + VALUATION_UNITS)` at the market's amount
scale `S = max(12, base decimals, quote decimals)`. Two atoms when the token is coarser
than the scale; four when its decimals are the scale itself. -/
theorem selfRounding_eq {d S : ℕ} (h : d ≤ S) :
    Price.rescale (Price.rescale 1 d S false + 3) S d true = if d < S then 2 else 4 := by
  unfold Price.rescale
  rw [ite_eq_left h, one_mul]
  rcases Nat.lt_or_ge d S with hlt | hge
  · rw [ite_eq_right (by omega), ite_eq_left hlt]
    unfold Price.quotient cdiv
    simp only [↓reduceIte]
    have hp : 10 ≤ 10 ^ (S - d) :=
      calc 10 = 10 ^ 1 := by norm_num
        _ ≤ 10 ^ (S - d) := Nat.pow_le_pow_right (by norm_num) (by omega)
    have e1 : (10 ^ (S - d) + 3) / 10 ^ (S - d) = 1 := by
      rw [Nat.div_eq_iff (by positivity)]; constructor <;> omega
    have e2 : (10 ^ (S - d) + 3) % 10 ^ (S - d) = 3 := by
      rw [Nat.add_mod_left, Nat.mod_eq_of_lt (by omega)]
    rw [e1, e2]; norm_num
  · have hd : d = S := le_antisymm h hge
    subst hd
    rw [ite_eq_left le_rfl, Nat.sub_self, pow_zero, mul_one, ite_eq_right (lt_irrefl d)]

/-- **An allowance of eight units falls short on two 18-decimal tokens at price 0.99** (the
code's first constant, replaced by twelve). Selling 100 base atoms: a coarse unit is one atom
(`⌊0.99⌋ + 1`), so the minimum is `99 - 8 = 91`. Dusk charges
the base vault 4 atoms (`selfRounding_eq`) and the quote vault `⌈4 / 0.99⌉ = 5` (its target's
4 units valued in base, rounded up; the EMA valuation can only raise it). With both vaults
active, the trade's one-atom fee earns neither vault a whole atom back (neither holds all
senior srLP), so `R ≥ 9`, and even a fee-free swap at the valuation price returns at most
`⌊91 · 0.99⌋ = 90 < 91`. Dusk's swap fails its minimum and the execution reverts. -/
theorem allowance_short :
    let p := 99 * 10 ^ 16
    quoteValue 1 p 18 18 = .ok 0 ∧ quoteValue 100 p 18 18 = .ok 99 ∧ lessBps 99 100 = .ok 99 ∧
      minOutK 8 100 (10 ^ 18 * p) (priceScale * 10 ^ 18) 100 = 91 ∧
      Price.rescale (Price.rescale 1 18 18 false + 3) 18 18 true = 4 ∧
      cdiv (4 * priceScale) p = 5 ∧
      ∀ R out, 9 ≤ R → R ≤ 100 → out ≤ (100 - R) * (10 ^ 18 * p) / (priceScale * 10 ^ 18) →
        out < minOutK 8 100 (10 ^ 18 * p) (priceScale * 10 ^ 18) 100 := by
  intro p
  have hq : ∀ x, x ≤ 100 → quoteValue x p 18 18 = .ok (x * 10 ^ 18 * p / (priceScale * 10 ^ 18)) := by
    intro x hx
    rw [quoteValue_eq (by norm_num [p])]
    rw [ite_eq_left]
    refine ⟨by norm_num, by omega, by norm_num, ?_⟩
    calc x * 10 ^ 18 * p / (priceScale * 10 ^ 18) ≤ x * 10 ^ 18 * p := Nat.div_le_self _ _
      _ < 2 ^ 128 := by norm_num [p]; omega
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · rw [hq 1 (by norm_num)]; norm_num [p, priceScale]
  · rw [hq 100 (by norm_num)]; norm_num [p, priceScale]
  · rw [lessBps_eq (by norm_num) (by norm_num)]
  · unfold minOutK; norm_num [p, priceScale]
  · rw [selfRounding_eq le_rfl]; norm_num
  · unfold cdiv; norm_num [p, priceScale]
  · intro R out h9 h100 hout
    have : (100 - R) * (10 ^ 18 * p) / (priceScale * 10 ^ 18) ≤ 90 := by
      have hm : (100 - R) * (10 ^ 18 * p) ≤ 91 * (10 ^ 18 * p) := Nat.mul_le_mul_right _ (by omega)
      calc (100 - R) * (10 ^ 18 * p) / (priceScale * 10 ^ 18)
          ≤ 91 * (10 ^ 18 * p) / (priceScale * 10 ^ 18) := Nat.div_le_div_right hm
        _ = 90 := by norm_num [p, priceScale]
    have hmin : minOutK 8 100 (10 ^ 18 * p) (priceScale * 10 ^ 18) 100 = 91 := by
      unfold minOutK; norm_num [p, priceScale]
    omega

/-- **Twelve units cover Dusk's rounding at every price.** A spot swap pays at most 4 atoms
of the input token for its own vault (`selfRounding_eq`) and at most the input atoms worth 4
units of the other token, rounded up, for the other vault: `R · n ≤ 5 · n + 4 · m`, with
`n / m` the value of one input atom in output atoms. Then the condition of
`allowance_covers` holds with twelve units, so the swap meets the code's minimum. -/
theorem allowance_twelve {R n m : ℕ} (hm : 0 < m) (hR : R * n ≤ 5 * n + 4 * m) :
    (R + 1) * n + m ≤ 12 * (n / m + 1) * m := by
  have h1 := Nat.lt_div_mul_add (a := n) hm
  have e1 : (R + 1) * n = R * n + n := by ring
  have e2 : 12 * (n / m + 1) * m = 12 * (n / m * m) + 12 * m := by ring
  rw [e1, e2]
  generalize R * n = t at *
  generalize n / m * m = q at *
  omega

end FeeOrder

end Dusk
