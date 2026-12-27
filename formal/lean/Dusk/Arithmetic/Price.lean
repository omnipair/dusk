import Dusk.Arithmetic.MulDiv
import Dusk.Arithmetic.Sqrt

/-!
# Prices

`math/price.rs` and `rescale_amount`. Every conversion between prices, amounts and
values is one quotient `numerator · SCALE / denominator`, computed on one of three paths.
All three return the exact floor or ceiling, or an error when it does not fit `u128`.
-/

namespace Dusk

namespace Price

/-- `p / d`, rounded as asked. -/
def quotient (up : Bool) (p d : ℕ) : ℕ := if up then cdiv p d else p / d

/-- `round`. -/
def round (up : Bool) (q r : ℕ) : Res ℕ := if up = true ∧ r ≠ 0 then cadd 128 q 1 else .ok q

theorem round_eq {up : Bool} {p d : ℕ} (h : p / d < 2 ^ 128) :
    round up (p / d) (p % d) =
      if quotient up p d < 2 ^ 128 then .ok (quotient up p d) else .err := by
  unfold round quotient cdiv
  cases up with
  | false =>
    rw [ite_eq_right (fun h' : false = true ∧ p % d ≠ 0 => Bool.noConfusion h'.1),
      ite_eq_right Bool.false_ne_true, ite_eq_left h]
  | true =>
    rw [ite_eq_left rfl]
    by_cases h0 : p % d = 0
    · rw [ite_eq_right (fun h' : true = true ∧ p % d ≠ 0 => h'.2 h0), ite_eq_left h0, Nat.add_zero,
        ite_eq_left h]
    · rw [ite_eq_left ⟨rfl, h0⟩, ite_eq_right h0]
      by_cases h1 : p / d + 1 < 2 ^ 128
      · rw [cadd_ok h1, ite_eq_left h1]
      · rw [cadd_err h1, ite_eq_right h1]

theorem quotient_ge {up : Bool} {p d : ℕ} : p / d ≤ quotient up p d := by
  unfold quotient cdiv; split
  · exact Nat.le_add_right _ _
  · exact le_rfl

/-- The two-quotient path of `scaled_quotient`, for `scale = whole · nad`. -/
def split (whole nad numerator denominator : ℕ) (up : Bool) : Res ℕ :=
  mulDivRem numerator whole denominator >>= fun s =>
  mulDivRem s.2 nad denominator >>= fun t =>
  cmul 128 s.1 nad >>= fun q =>
  cadd 128 q t.1 >>= fun q => round up q t.2

/-- The one-product path. -/
def single (product denominator : ℕ) (up : Bool) : Res ℕ :=
  divRemNative product denominator >>= fun s => round up s.1 s.2

/-- `PriceMath::scaled_quotient`. -/
def scaled (scale nad numerator denominator : ℕ) (up : Bool) : Res ℕ :=
  require (0 < denominator) >>= fun _ =>
  let rest :=
    if 2 ^ 64 ≤ denominator ∧ numerator * scale < 2 ^ 128 then
      single (numerator * scale) denominator up
    else split (scale / nad) nad numerator denominator up
  if numerator < 2 ^ 64 ∧ denominator < 2 ^ 64 ∧ scale < 2 ^ 64 then
    wideningMul numerator scale >>= fun product =>
    if product / 2 ^ 64 < denominator then single product denominator up else rest
  else rest

theorem single_eq {p d : ℕ} {up : Bool} (hd : 0 < d) (hp : p < 2 ^ 128) :
    single p d up = if quotient up p d < 2 ^ 128 then .ok (quotient up p d) else .err := by
  unfold single
  rw [divRemNative_eq hd, Res.ok_bind]
  exact round_eq (lt_of_le_of_lt (Nat.div_le_self _ _) hp)

theorem split_eq {w nad n d : ℕ} {up : Bool} (hw : w < 2 ^ 128) (hnad0 : 0 < nad)
    (hnad : nad < 2 ^ 128) (hd0 : 0 < d) (hd : d < 2 ^ 128) :
    split w nad n d up =
      if quotient up (n * (w * nad)) d < 2 ^ 128 then .ok (quotient up (n * (w * nad)) d) else .err := by
  unfold split
  rw [mulDivRem_eq hw hd0 hd]
  have hdm := Nat.div_add_mod (n * w) d
  have hlt := Nat.mod_lt (n * w) hd0
  have hp : n * (w * nad) = d * (n * w / d * nad) + n * w % d * nad := by
    calc n * (w * nad) = n * w * nad := by ring
      _ = (d * (n * w / d) + n * w % d) * nad := by rw [hdm]
      _ = _ := by ring
  have hq : n * (w * nad) / d = n * w / d * nad + n * w % d * nad / d := by
    rw [hp, Nat.mul_add_div hd0]
  have hr : n * (w * nad) % d = n * w % d * nad % d := by rw [hp, Nat.mul_add_mod]
  unfold exactQuotient
  by_cases h1 : n * w / d < 2 ^ 128
  · rw [ite_eq_left h1, Res.ok_bind]
    dsimp only
    rw [mulDivRem_eq hnad hd0 hd]
    unfold exactQuotient
    have h2 : n * w % d * nad / d < nad := by
      rw [Nat.div_lt_iff_lt_mul hd0, mul_comm nad]
      exact Nat.mul_lt_mul_of_pos_right hlt hnad0
    rw [ite_eq_left (lt_trans h2 hnad), Res.ok_bind]
    dsimp only
    by_cases h3 : n * (w * nad) / d < 2 ^ 128
    · have h3' := h3
      rw [hq] at h3'
      rw [cmul_ok (lt_of_le_of_lt (Nat.le_add_right _ _) h3'), Res.ok_bind, cadd_ok h3', Res.ok_bind,
        ← hq, ← hr]
      exact round_eq h3
    · have h4 : ¬ quotient up (n * (w * nad)) d < 2 ^ 128 :=
        fun h => h3 (lt_of_le_of_lt quotient_ge h)
      rw [ite_eq_right h4]
      by_cases h5 : n * w / d * nad < 2 ^ 128
      · rw [cmul_ok h5, Res.ok_bind, cadd_err (by rw [← hq]; exact h3)]; rfl
      · rw [cmul_err h5]; rfl
  · have h4 : ¬ quotient up (n * (w * nad)) d < 2 ^ 128 := by
      intro h
      have h5 : n * w / d ≤ n * w / d * nad := Nat.le_mul_of_pos_right _ hnad0
      have h6 := lt_of_le_of_lt (quotient_ge (up := up)) h
      rw [hq] at h6
      exact h1 (lt_of_le_of_lt (h5.trans (Nat.le_add_right _ _)) h6)
    rw [ite_eq_right h1, ite_eq_right h4]; rfl

/-- **Every path is exact.** `scaled_quotient` returns `numerator · scale / denominator`
rounded as asked, and an error exactly when that does not fit `u128`. -/
theorem scaled_eq {w nad n d : ℕ} {up : Bool} (hw : w * nad < 2 ^ 128) (hnad0 : 0 < nad)
    (hw0 : 0 < w) (hd0 : 0 < d) (hd : d < 2 ^ 128) :
    scaled (w * nad) nad n d up =
      if quotient up (n * (w * nad)) d < 2 ^ 128 then .ok (quotient up (n * (w * nad)) d) else .err := by
  unfold scaled
  rw [require_of hd0, Res.ok_bind]
  dsimp only
  have hnad : nad < 2 ^ 128 := lt_of_le_of_lt (Nat.le_mul_of_pos_left _ hw0) hw
  have hwlt : w < 2 ^ 128 := lt_of_le_of_lt (Nat.le_mul_of_pos_right _ hnad0) hw
  have hrest : (if 2 ^ 64 ≤ d ∧ n * (w * nad) < 2 ^ 128 then single (n * (w * nad)) d up
      else split (w * nad / nad) nad n d up) =
      if quotient up (n * (w * nad)) d < 2 ^ 128 then .ok (quotient up (n * (w * nad)) d) else .err := by
    split
    · rename_i h; exact single_eq hd0 h.2
    · rw [Nat.mul_div_cancel _ hnad0]; exact split_eq hwlt hnad0 hnad hd0 hd
  split
  · rename_i h
    rw [wideningMul_eq h.1 h.2.2, Res.ok_bind]
    split
    · apply single_eq hd0
      calc n * (w * nad) < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' h.1 h.2.2
        _ = 2 ^ 128 := by rw [← pow_add]
    · exact hrest
  · exact hrest

/-- `NAD` and `PRICE_SCALE`. -/
abbrev nad : ℕ := 10 ^ 9
abbrev priceScale : ℕ := 10 ^ 9 * 10 ^ 9

/-- `Price::from_reserves`, `amount_for` and `invert` all reduce to this instance. -/
theorem price_eq {n d : ℕ} {up : Bool} (hd0 : 0 < d) (hd : d < 2 ^ 128) :
    scaled priceScale nad n d up =
      if quotient up (n * priceScale) d < 2 ^ 128 then .ok (quotient up (n * priceScale) d) else .err :=
  scaled_eq (by norm_num) (by norm_num) (by norm_num) hd0 hd

/-! ## Selling and buying back a value -/

/-- Converting a base amount to quote and back, both floored, never gains base. -/
theorem value_amount_le {S amount price : ℕ} (hp : 0 < price) :
    amount * price / S * S / price ≤ amount := by
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hp, Nat.succ_eq_add_one]
  have h1 : amount * price / S * S ≤ amount * price := Nat.div_mul_le_self _ _
  have h2 : amount * price < (amount + 1) * price := Nat.mul_lt_mul_of_pos_right (Nat.lt_succ_self _) hp
  omega

/-- Rounding the value up and the amount down recovers at least the amount. -/
theorem amount_le_value_up {S amount price : ℕ} (hS : 0 < S) (hp : 0 < price) :
    amount ≤ cdiv (amount * price) S * S / price := by
  rw [Nat.le_div_iff_mul_le hp]
  exact (cdiv_le_iff hS).1 le_rfl

/-! ## The square-root coordinate -/

/-- `Price::sqrt` above the range of one `u128` product: `isqrt(price) · NAD + d`. -/
def sqrtWide (nad scale price : ℕ) : Res ℕ :=
  isqrt price >>= fun root =>
  pmul 128 root root >>= fun square =>
  psub price square >>= fun excess =>
  pmul 128 2 root >>= fun double =>
  pmul 128 double nad >>= fun linear =>
  pmul 128 excess scale >>= fun constant =>
  pmul 128 excess nad >>= fun numerator =>
  divRemNative numerator double >>= fun s =>
  pmul 128 s.1 s.1 >>= fun t =>
  pmul 128 linear s.1 >>= fun u =>
  padd 128 t u >>= fun lhs =>
  (if constant < lhs then psub s.1 1 else .ok s.1) >>= fun delta =>
  pmul 128 root nad >>= fun high => padd 128 high delta

/-- `Price::sqrt`. -/
def sqrt (nad scale price : ℕ) : Res ℕ :=
  if price * scale < 2 ^ 128 then isqrt (price * scale) else sqrtWide nad scale price

/-- With `r = isqrt p` and `e = p - r²`, the root of `p · N²` is `r · N + x`, where `x` is
`⌊e N / 2r⌋` or one less. -/
theorem sqrt_split {p r e N x : ℕ} (hp : p = r * r + e) (he : e ≤ 2 * r) (hN : N ≤ 2 * r)
    (hx : x = e * N / (2 * r)) (hr : 0 < r) :
    Nat.sqrt (p * (N * N)) = r * N + if e * (N * N) < x * x + 2 * r * N * x then x - 1 else x := by
  have hr2 : 0 < 2 * r := by omega
  have h1 : x * (2 * r) ≤ e * N := by rw [hx]; exact Nat.div_mul_le_self _ _
  have h2 : e * N < x * (2 * r) + 2 * r := by rw [hx]; exact Nat.lt_div_mul_add hr2
  have hxN : x ≤ N := by
    rw [hx]; apply Nat.div_le_of_le_mul; exact Nat.mul_le_mul_right _ he
  have h3 : x * (2 * r) * N ≤ e * (N * N) := by
    calc x * (2 * r) * N ≤ e * N * N := Nat.mul_le_mul_right _ h1
      _ = e * (N * N) := by ring
  symm
  rw [Nat.eq_sqrt]
  split
  · rename_i hc
    -- `x ≥ 1`: a zero estimate always passes the test.
    obtain ⟨y, rfl⟩ : ∃ y, x = y + 1 := by
      cases x with
      | zero => simp at hc
      | succ y => exact ⟨y, rfl⟩
    rw [Nat.add_sub_cancel]
    constructor
    · -- `(y N..)`: dropping one unit frees `2 r N ≥ y²`.
      have h4 : y * y ≤ 2 * r * N := by
        calc y * y ≤ N * N := Nat.mul_le_mul (by omega) (by omega)
          _ ≤ 2 * r * N := Nat.mul_le_mul_right _ hN
      calc (r * N + y) * (r * N + y) = r * r * (N * N) + (2 * r * N * y + y * y) := by ring
        _ ≤ r * r * (N * N) + (2 * r * N * y + 2 * r * N) := by omega
        _ = r * r * (N * N) + (y + 1) * (2 * r) * N := by ring
        _ ≤ r * r * (N * N) + e * (N * N) := Nat.add_le_add_left h3 _
        _ = p * (N * N) := by rw [hp]; ring
    · calc p * (N * N) = r * r * (N * N) + e * (N * N) := by rw [hp]; ring
        _ < r * r * (N * N) + ((y + 1) * (y + 1) + 2 * r * N * (y + 1)) := Nat.add_lt_add_left hc _
        _ = (r * N + y + 1) * (r * N + y + 1) := by ring
  · rename_i hc
    push Not at hc
    constructor
    · calc (r * N + x) * (r * N + x) = r * r * (N * N) + (x * x + 2 * r * N * x) := by ring
        _ ≤ r * r * (N * N) + e * (N * N) := Nat.add_le_add_left hc _
        _ = p * (N * N) := by rw [hp]; ring
    · rcases Nat.eq_zero_or_pos N with h0 | hN0
      · subst h0; simp
      · have h5 : e * (N * N) < (x * (2 * r) + 2 * r) * N := by
          calc e * (N * N) = e * N * N := by ring
            _ < _ := Nat.mul_lt_mul_of_pos_right h2 hN0
        calc p * (N * N) = r * r * (N * N) + e * (N * N) := by rw [hp]; ring
          _ < r * r * (N * N) + (x * (2 * r) + 2 * r) * N := Nat.add_lt_add_left h5 _
          _ ≤ (r * N + x + 1) * (r * N + x + 1) := by nlinarith [Nat.zero_le (x * x), Nat.zero_le x]

theorem mul_lt_pow {a b m n k : ℕ} (ha : a < 2 ^ m) (hb : b < 2 ^ n) (h : m + n ≤ k) : a * b < 2 ^ k :=
  calc a * b < 2 ^ m * 2 ^ n := Nat.mul_lt_mul'' ha hb
    _ = 2 ^ (m + n) := (pow_add _ _ _).symm
    _ ≤ 2 ^ k := Nat.pow_le_pow_right (by norm_num) h

theorem lt_pow_of_le {a m n : ℕ} (ha : a < 2 ^ m) (h : m ≤ n) : a < 2 ^ n :=
  lt_of_lt_of_le ha (Nat.pow_le_pow_right (by norm_num) h)

theorem add_lt_pow {a b m k : ℕ} (ha : a < 2 ^ m) (hb : b < 2 ^ m) (h : m + 1 ≤ k) : a + b < 2 ^ k :=
  lt_pow_of_le (m := m + 1) (by rw [pow_succ]; omega) h

/-- Above the one-product range, `2 · isqrt(price)` exceeds the scale's root. -/
theorem root_large {N price : ℕ} (hN : N < 2 ^ 30) (hbig : 2 ^ 128 ≤ price * (N * N)) :
    N ≤ 2 * Nat.sqrt price ∧ 0 < Nat.sqrt price := by
  have hhigh := Nat.lt_succ_sqrt price
  generalize Nat.sqrt price = r at *
  have h1 : 2 ^ 34 ≤ r + 1 := by
    by_contra hc
    push Not at hc
    have h2 : (r + 1) * N < 2 ^ 64 := mul_lt_pow hc hN (by norm_num)
    have h3 : (r + 1) * N * ((r + 1) * N) < 2 ^ 128 := mul_lt_pow h2 h2 (by norm_num)
    have h4 : price * (N * N) ≤ (r + 1) * N * ((r + 1) * N) := by
      calc price * (N * N) ≤ (r + 1) * (r + 1) * (N * N) := Nat.mul_le_mul_right _ hhigh.le
        _ = _ := by ring
    exact absurd hbig (not_le.2 (lt_of_le_of_lt h4 h3))
  have e30 : (2 : ℕ) ^ 30 = 1073741824 := by norm_num
  have e34 : (2 : ℕ) ^ 34 = 17179869184 := by norm_num
  rw [e30] at hN
  rw [e34] at h1
  omega

/-- The wide path never overflows and returns the exact floor root. -/
theorem sqrtWide_eq {N price : ℕ} (hN : N < 2 ^ 30) (hp : price < 2 ^ 128)
    (hbig : 2 ^ 128 ≤ price * (N * N)) :
    sqrtWide N (N * N) price = .ok (Nat.sqrt (price * (N * N))) := by
  obtain ⟨hNr, hr0⟩ := root_large hN hbig
  have hlow := Nat.sqrt_le price
  have hhigh := Nat.lt_succ_sqrt price
  have hroot : Nat.sqrt price < 2 ^ 64 := by
    rw [Nat.sqrt_lt, ← pow_add]; exact hp
  unfold sqrtWide
  rw [isqrt_eq hp, Res.ok_bind]
  generalize Nat.sqrt price = r at *
  obtain ⟨e, he⟩ : ∃ e, price = r * r + e := ⟨_, (Nat.add_sub_cancel' hlow).symm⟩
  have hsub : price - r * r = e := by omega
  have he2 : e ≤ 2 * r := by
    rw [Nat.succ_eq_add_one] at hhigh
    have : (r + 1) * (r + 1) = r * r + 2 * r + 1 := by ring
    omega
  have hr2 : 2 * r < 2 ^ 65 := by rw [pow_succ]; omega
  have hx0 : e * N / (2 * r) ≤ N := by
    apply Nat.div_le_of_le_mul; exact Nat.mul_le_mul_right _ he2
  have hfin := sqrt_split (N := N) (x := e * N / (2 * r)) he he2 hNr rfl hr0
  have b1 : 2 * r * N < 2 ^ 95 := mul_lt_pow hr2 hN (by norm_num)
  have b2 : e * (N * N) < 2 ^ 125 :=
    mul_lt_pow (lt_of_le_of_lt he2 hr2) (mul_lt_pow hN hN (k := 60) (by norm_num)) (by norm_num)
  have b3 : e * N < 2 ^ 95 := mul_lt_pow (lt_of_le_of_lt he2 hr2) hN (by norm_num)
  have b7 : r * N < 2 ^ 94 := mul_lt_pow hroot hN (by norm_num)
  rw [pmul_ok (lt_of_le_of_lt hlow hp), Res.ok_bind, psub_ok hlow, Res.ok_bind, hsub,
    pmul_ok (lt_pow_of_le hr2 (by norm_num)), Res.ok_bind, pmul_ok (lt_pow_of_le b1 (by norm_num)),
    Res.ok_bind, pmul_ok (lt_pow_of_le b2 (by norm_num)), Res.ok_bind,
    pmul_ok (lt_pow_of_le b3 (by norm_num)), Res.ok_bind, divRemNative_eq (by omega), Res.ok_bind]
  dsimp only
  generalize e * N / (2 * r) = x at *
  have hx : x < 2 ^ 30 := lt_of_le_of_lt hx0 hN
  have b4 : x * x < 2 ^ 60 := mul_lt_pow hx hx (by norm_num)
  have b5 : 2 * r * N * x < 2 ^ 125 := mul_lt_pow b1 hx (by norm_num)
  have b6 : x * x + 2 * r * N * x < 2 ^ 126 :=
    add_lt_pow (lt_pow_of_le b4 (by norm_num)) b5 (by norm_num)
  have hfinal : ∀ d, d ≤ x → r * N + d < 2 ^ 128 := fun d hd =>
    add_lt_pow b7 (lt_pow_of_le (lt_of_le_of_lt hd hx) (by norm_num)) (by norm_num)
  rw [pmul_ok (lt_pow_of_le b4 (by norm_num)), Res.ok_bind, pmul_ok (lt_pow_of_le b5 (by norm_num)),
    Res.ok_bind, padd_ok (lt_pow_of_le b6 (by norm_num)), Res.ok_bind, hfin]
  split
  · rename_i hlt
    have hx1 : 1 ≤ x := by
      rcases Nat.eq_zero_or_pos x with h | h
      · rw [h, Nat.mul_zero, Nat.mul_zero] at hlt; exact absurd hlt (Nat.not_lt_zero _)
      · exact h
    rw [psub_ok hx1, Res.ok_bind, pmul_ok (lt_pow_of_le b7 (by norm_num)), Res.ok_bind,
      padd_ok (hfinal _ (Nat.sub_le _ _))]
  · rw [Res.ok_bind, pmul_ok (lt_pow_of_le b7 (by norm_num)), Res.ok_bind, padd_ok (hfinal _ le_rfl)]

/-- **`Price::sqrt` is the exact floor root for every `u128` price**, on both paths. -/
theorem sqrt_eq {N price : ℕ} (hN : N < 2 ^ 30) (hp : price < 2 ^ 128) :
    sqrt N (N * N) price = .ok (Nat.sqrt (price * (N * N))) := by
  unfold sqrt
  split
  · rename_i h; exact isqrt_eq h
  · rename_i h; exact sqrtWide_eq hN hp (not_lt.1 h)

/-! ## Decimal scales -/

/-- `rescale_amount`, for scales inside its table of powers of ten. -/
def rescale (amount source target : ℕ) (up : Bool) : ℕ :=
  if source ≤ target then amount * 10 ^ (target - source)
  else quotient up amount (10 ^ (source - target))

/-- Raising an amount to the market scale and flooring it back is the identity. -/
theorem rescale_roundTrip {amount source target : ℕ} (up : Bool) (h : source ≤ target) :
    rescale (rescale amount source target up) target source up = amount := by
  unfold rescale
  rw [ite_eq_left h]
  rcases Nat.eq_or_lt_of_le h with rfl | hlt
  · simp
  · rw [ite_eq_right (by omega)]
    have hpos : 0 < 10 ^ (target - source) := by positivity
    unfold quotient cdiv
    rw [Nat.mul_div_cancel _ hpos, Nat.mul_mod_left]
    simp

/-- Lowering the scale loses less than one unit of the coarser one. -/
theorem rescale_down {amount source target : ℕ} (h : target < source) :
    rescale amount source target false * 10 ^ (source - target) ≤ amount ∧
      amount ≤ rescale amount source target true * 10 ^ (source - target) := by
  have hn : ¬ source ≤ target := by omega
  unfold rescale quotient
  simp only [hn, ite_false, ite_true, Bool.false_eq_true]
  exact ⟨Nat.div_mul_le_self _ _, (cdiv_le_iff (by positivity)).1 le_rfl⟩

end Price

end Dusk
