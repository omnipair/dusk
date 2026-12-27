import Dusk.Arithmetic.Division
import Dusk.Wide.Mul

/-!
# `div_floor_u512`

Knuth's algorithm D on 32-bit digits, written out by hand in
`transitions/amm/curve.rs`. Its add-back branch runs for about two in `2 ^ 32`
quotient digits, so random tests almost never reach it, and it depends on
`wrapping_sub` and truncating casts. `divFloorU512_eq` proves the quotient is
exact for every 512-bit numerator and denominator, on every branch.
-/

namespace Dusk

local notation "β" => (2 ^ 32 : ℕ)

theorem β_sq : β * β = 2 ^ 64 := by rw [← pow_add]

/-! ## Digit rows -/

/-- Borrowing `q` from the lowest digit into the rest of a row. -/
theorem borrow_assemble {b d out pw c e v vs u us borrow q : ℕ}
    (hrest : out + e * vs + q = us + pw * c) (hdigit : d + (e * v + borrow) = u + b * q) :
    d + b * out + e * (v + b * vs) + borrow = u + b * us + pw * b * c := by
  calc d + b * out + e * (v + b * vs) + borrow
      = (d + (e * v + borrow)) + b * (out + e * vs) := by ring
    _ = u + b * (out + e * vs + q) := by rw [hdigit]; ring
    _ = _ := by rw [hrest]; ring

/-- `digit << shift | carry` over a slice, low digit first. The last carry is
returned; the program relies on it being zero. -/
def shiftRow (shift : ℕ) : List ℕ → ℕ → List ℕ × ℕ
  | [], carry => ([], carry)
  | digit :: rest, carry =>
    let tail := shiftRow shift rest (digit / 2 ^ (32 - shift))
    ((shl 32 digit shift ||| carry) :: tail.1, tail.2)

theorem shiftRow_eq {shift : ℕ} (hs0 : 0 < shift) (hs : shift < 32) :
    ∀ (l : List ℕ) (carry : ℕ), InBase β l → carry < 2 ^ shift →
      InBase β (shiftRow shift l carry).1 ∧ (shiftRow shift l carry).1.length = l.length ∧
      (shiftRow shift l carry).2 < 2 ^ shift ∧
      Nat.ofDigits β (shiftRow shift l carry).1 + β ^ l.length * (shiftRow shift l carry).2
        = Nat.ofDigits β l * 2 ^ shift + carry := by
  intro l
  have hpow : 2 ^ (32 - shift) * 2 ^ shift = β := by rw [← pow_add]; congr 1; omega
  induction l with
  | nil => intro carry _ hc; simp [shiftRow, InBase, hc]
  | cons digit rest ih =>
    intro carry hl hc
    obtain ⟨hd, hl⟩ := inBase_cons.1 hl
    have hnext : digit / 2 ^ (32 - shift) < 2 ^ shift := by
      rw [Nat.div_lt_iff_lt_mul (by positivity), mul_comm, hpow]; exact hd
    obtain ⟨h1, h2, h3, h4⟩ := ih _ hl hnext
    have hsplit : digit * 2 ^ shift
        = shl 32 digit shift + β * (digit / 2 ^ (32 - shift)) := by
      unfold shl
      have : digit * 2 ^ shift / β = digit / 2 ^ (32 - shift) := by
        rw [← hpow, Nat.mul_div_mul_right _ _ (by positivity)]
      rw [← this]; exact (Nat.mod_add_div _ _).symm
    -- The shifted digit is a multiple of `2 ^ shift`, so `|` adds the carry.
    have hmul : ∃ k, shl 32 digit shift = k * 2 ^ shift := by
      refine ⟨digit % 2 ^ (32 - shift), ?_⟩
      unfold shl
      rw [← hpow, Nat.mul_mod_mul_right]
    obtain ⟨k, hk⟩ := hmul
    have hor : (shl 32 digit shift ||| carry) = shl 32 digit shift + carry := by
      rw [hk, or_shift_eq_add hc]
    have hlt : shl 32 digit shift + carry < β := by
      have h : shl 32 digit shift < β := Nat.mod_lt _ (by positivity)
      rw [hk] at h ⊢
      have : k < 2 ^ (32 - shift) := by
        rw [← hpow] at h; exact Nat.lt_of_mul_lt_mul_right h
      calc k * 2 ^ shift + carry < k * 2 ^ shift + 2 ^ shift := by omega
        _ = (k + 1) * 2 ^ shift := by ring
        _ ≤ 2 ^ (32 - shift) * 2 ^ shift := Nat.mul_le_mul_right _ this
        _ = β := hpow
    unfold shiftRow
    dsimp only
    rw [hor]
    refine ⟨inBase_cons.2 ⟨hlt, h1⟩, by simp [h2], h3, ?_⟩
    rw [Nat.ofDigits_cons, Nat.ofDigits_cons, List.length_cons, pow_succ β rest.length]
    have h := carry_assemble (b := β) (d := shl 32 digit shift + carry) (left := 2 ^ shift)
      (right := digit) (old := 0) (window := 0) (carry := carry) (q := digit / 2 ^ (32 - shift))
      (rhs := Nat.ofDigits β rest) (by rw [h4]; ring) (by rw [mul_comm (2 ^ shift) digit, hsplit]; ring)
    rw [h]; ring

/-- Multiply and subtract: `u[j + i] -= low(estimate * v[i] + borrow)`. -/
def mulSubRow (estimate : ℕ) : List ℕ → List ℕ → ℕ → Res (List ℕ × ℕ)
  | v :: vs, u :: us, borrow =>
    pmul 64 estimate v >>= fun m =>
    padd 64 m borrow >>= fun product =>
    let low := product % β
    padd 64 (product / β) (if u < low then 1 else 0) >>= fun borrow =>
    mulSubRow estimate vs us borrow >>= fun rest => .ok (wsub 32 u low :: rest.1, rest.2)
  | _, _, borrow => .ok ([], borrow)

theorem mulSubRow_eq {estimate : ℕ} (he : estimate < β) : ∀ (vs us : List ℕ) (borrow : ℕ),
    vs.length = us.length → InBase β vs → InBase β us → borrow < β →
    ∃ out b, mulSubRow estimate vs us borrow = .ok (out, b) ∧ InBase β out ∧ b < β ∧
      out.length = vs.length ∧
      Nat.ofDigits β out + estimate * Nat.ofDigits β vs + borrow
        = Nat.ofDigits β us + β ^ vs.length * b := by
  intro vs
  induction vs with
  | nil =>
    intro us borrow hlen _ _ hb
    have : us = [] := List.length_eq_zero_iff.1 hlen.symm
    subst this
    exact ⟨[], borrow, by unfold mulSubRow; rfl, by simp [InBase], hb, rfl, by simp⟩
  | cons v vs ih =>
    intro us borrow hlen hv hu hb
    cases us with
    | nil => simp at hlen
    | cons u us =>
      obtain ⟨hv0, hv⟩ := inBase_cons.1 hv
      obtain ⟨hu0, hu⟩ := inBase_cons.1 hu
      have hprod : estimate * v ≤ 18446744065119617025 := by
        calc estimate * v ≤ (β - 1) * (β - 1) := Nat.mul_le_mul (by omega) (by omega)
          _ = _ := by norm_num
      generalize hm : estimate * v = m at *
      -- Borrow stays one digit: a full high word forces a zero low word.
      have hstep : ∃ b', b' = (m + borrow) / β + (if u < (m + borrow) % β then 1 else 0) ∧ b' < β ∧
          wsub 32 u ((m + borrow) % β) < β ∧
          wsub 32 u ((m + borrow) % β) + (m + borrow) = u + β * b' := by
        refine ⟨_, rfl, ?_, Nat.mod_lt _ (by positivity), ?_⟩
        · rw [p32] at *; split <;> omega
        · unfold wsub; rw [p32] at *; split <;> omega
      obtain ⟨b', hb', hb'lt, hd, hval⟩ := hstep
      obtain ⟨out, b, hrun, hout, hbl, hlen', hval'⟩ := ih us b' (by simpa using hlen) hv hu hb'lt
      refine ⟨wsub 32 u ((m + borrow) % β) :: out, b, ?_, inBase_cons.2 ⟨hd, hout⟩, hbl,
        by simp [hlen'], ?_⟩
      · unfold mulSubRow
        rw [pmul_ok (by rw [hm, p64]; omega), Res.ok_bind, hm,
          padd_ok (by rw [p64]; rw [p32] at hb; omega), Res.ok_bind]
        dsimp only
        rw [padd_ok (by rw [← hb']; exact lt_trans hb'lt (by norm_num)), Res.ok_bind, ← hb', hrun,
          Res.ok_bind]
      · rw [Nat.ofDigits_cons, Nat.ofDigits_cons, Nat.ofDigits_cons, List.length_cons, pow_succ β vs.length]
        generalize wsub 32 u ((m + borrow) % β) = d at *
        exact borrow_assemble hval' (by rw [hm]; exact hval)

/-- Add back: `u[j + i] += v[i] + carry`, truncated to a digit. -/
def addBackRow : List ℕ → List ℕ → ℕ → Res (List ℕ × ℕ)
  | v :: vs, u :: us, carry =>
    padd 64 u v >>= fun s =>
    padd 64 s carry >>= fun sum =>
    addBackRow vs us (sum / β) >>= fun rest => .ok (sum % β :: rest.1, rest.2)
  | _, _, carry => .ok ([], carry)

theorem addBackRow_eq : ∀ (vs us : List ℕ) (carry : ℕ),
    vs.length = us.length → InBase β vs → InBase β us → carry ≤ 1 →
    ∃ out c, addBackRow vs us carry = .ok (out, c) ∧ InBase β out ∧ c ≤ 1 ∧
      out.length = vs.length ∧
      Nat.ofDigits β out + β ^ vs.length * c
        = Nat.ofDigits β us + Nat.ofDigits β vs + carry := by
  intro vs
  induction vs with
  | nil =>
    intro us carry hlen _ _ hc
    have : us = [] := List.length_eq_zero_iff.1 hlen.symm
    subst this
    exact ⟨[], carry, by unfold addBackRow; rfl, by simp [InBase], hc, rfl, by simp⟩
  | cons v vs ih =>
    intro us carry hlen hv hu hc
    cases us with
    | nil => simp at hlen
    | cons u us =>
      obtain ⟨hv0, hv⟩ := inBase_cons.1 hv
      obtain ⟨hu0, hu⟩ := inBase_cons.1 hu
      have hc' : (u + v + carry) / β ≤ 1 := by rw [p32] at *; omega
      obtain ⟨out, c, hrun, hout, hcl, hlen', hval⟩ := ih us _ (by simpa using hlen) hv hu hc'
      refine ⟨(u + v + carry) % β :: out, c, ?_,
        inBase_cons.2 ⟨Nat.mod_lt _ (by positivity), hout⟩, hcl, by simp [hlen'], ?_⟩
      · unfold addBackRow
        rw [p32] at *
        rw [padd_ok (by rw [p64]; omega), Res.ok_bind, padd_ok (by rw [p64]; omega), Res.ok_bind,
          hrun, Res.ok_bind]
      · have hdm := Nat.mod_add_div (u + v + carry) β
        generalize (u + v + carry) % β = d at *
        generalize (u + v + carry) / β = q at *
        rw [Nat.ofDigits_cons, Nat.ofDigits_cons, Nat.ofDigits_cons, List.length_cons, pow_succ β vs.length]
        have h := carry_assemble (b := β) (left := 1) (right := v) (old := u) (carry := carry)
          (rhs := Nat.ofDigits β vs) (window := Nat.ofDigits β us) (d := d) (q := q)
          (by rw [hval]; ring) (by rw [hdm]; ring)
        rw [h]; ring

/-! ## One quotient digit -/

/-- `while remainder < BASE && estimate * v2 > (remainder << 32) | u3
{ estimate -= 1; remainder += divisor }`. -/
def refine (v1 v2 u3 : ℕ) : ℕ → ℕ → ℕ → Res ℕ
  | 0, _, _ => .panic
  | fuel + 1, estimate, remainder =>
    if remainder < β then
      pmul 64 estimate v2 >>= fun lhs =>
      if (shl 64 remainder 32 ||| u3) < lhs then
        psub estimate 1 >>= fun estimate =>
        padd 64 remainder v1 >>= fun remainder => refine v1 v2 u3 fuel estimate remainder
      else .ok estimate
    else .ok estimate

/-- The refined estimate `e'` is not below the true digit `t`, and passes the
two-digit test. -/
theorem refine_spec {v1 v2 u3 dividend t : ℕ} (hv1' : v1 < β) (hv2 : v2 < β)
    (hu3 : u3 < β) (ht : t * (v1 * β + v2) ≤ dividend * β + u3) :
    ∀ (fuel e r : ℕ), e * v1 + r = dividend → t ≤ e → e < β → β ≤ r + fuel * v1 →
      ∃ e', refine v1 v2 u3 (fuel + 1) e r = .ok e' ∧ t ≤ e' ∧ e' ≤ e ∧
        e' * (v1 * β + v2) ≤ dividend * β + u3 := by
  -- With `r ≥ β` the test cannot fail, so the loop may stop.
  have stop : ∀ e r : ℕ, e * v1 + r = dividend → e < β → β ≤ r →
      e * (v1 * β + v2) ≤ dividend * β + u3 := by
    intro e r hinv he hr
    refine digit_not_big hinv ?_
    calc e * v2 ≤ β * β := Nat.mul_le_mul he.le hv2.le
      _ ≤ β * r := Nat.mul_le_mul_left _ hr
      _ ≤ β * r + u3 := Nat.le_add_right _ _
  intro fuel
  induction fuel with
  | zero =>
    intro e r hinv hle he hfuel
    unfold refine
    rw [ite_eq_right (by omega)]
    exact ⟨e, rfl, hle, le_refl _, stop e r hinv he (by omega)⟩
  | succ fuel ih =>
    intro e r hinv hle he hfuel
    unfold refine
    by_cases hrB : r < β
    · have h1 : e * v2 < 2 ^ 64 := by rw [← β_sq]; exact Nat.mul_lt_mul'' he hv2
      have h2 : shl 64 r 32 = r * β := by
        apply shl_of_lt; rw [← β_sq]; exact Nat.mul_lt_mul_of_pos_right hrB (by positivity)
      rw [ite_eq_left hrB, pmul_ok h1, Res.ok_bind, h2, or_shift_eq_add hu3]
      by_cases hc : r * β + u3 < e * v2
      · have hgt := digit_too_big hinv (B := β) (v0 := v2) (next := u3) (by rw [mul_comm]; exact hc)
        have hlt : t < e := by
          by_contra hcon
          have : e * (v1 * β + v2) ≤ t * (v1 * β + v2) := Nat.mul_le_mul_right _ (by omega)
          omega
        rw [ite_eq_left hc, psub_ok (by omega), Res.ok_bind,
          padd_ok (by rw [p32] at *; rw [p64]; omega), Res.ok_bind]
        have hinv' : (e - 1) * v1 + (r + v1) = dividend := by
          obtain ⟨p, rfl⟩ : ∃ p, e = p + 1 := ⟨e - 1, by omega⟩
          simp only [Nat.add_sub_cancel]; rw [← hinv]; ring
        obtain ⟨e', h3, h4, h5, h6⟩ := ih (e - 1) (r + v1) hinv' (by omega) (by omega)
          (by rw [Nat.succ_mul] at hfuel; omega)
        exact ⟨e', h3, h4, by omega, h6⟩
      · rw [ite_eq_right hc]
        exact ⟨e, rfl, hle, le_refl _, digit_not_big hinv (by rw [mul_comm β r]; omega)⟩
    · rw [ite_eq_right hrB]
      exact ⟨e, rfl, hle, le_refl _, stop e r hinv he (by omega)⟩

/-- Leading digits bound the quotient digit from both sides. `P` is the weight
of the digits below the top two of `v`. -/
theorem estimate_bounds {b P L U V N v1 v2 D u3 : ℕ} (hL : L < P) (hU : U < P) (hv1 : 0 < v1)
    (hV : V = L + P * (v1 * b + v2)) (hN : N = U + P * (D * b + u3)) :
    N / V * (v1 * b + v2) ≤ D * b + u3 ∧
    ∀ e, e < b → e * (v1 * b + v2) ≤ D * b + u3 → e ≤ N / V + 1 := by
  have hP : 0 < P := by omega
  constructor
  · have h1 : N / V * V ≤ N := Nat.div_mul_le_self _ _
    generalize N / V = t at *
    have h2 : P * (t * (v1 * b + v2)) < P * (D * b + u3 + 1) := by
      calc P * (t * (v1 * b + v2)) ≤ t * V := by rw [hV]; nlinarith [Nat.zero_le (t * L)]
        _ ≤ N := h1
        _ < P * (D * b + u3 + 1) := by rw [hN, mul_add P (D * b + u3) 1]; omega
    have := Nat.lt_of_mul_lt_mul_left h2
    omega
  · intro e he hle
    rcases Nat.eq_zero_or_pos b with h0 | hb
    · omega
    have hVpos : 0 < V := by
      rw [hV]
      have : 0 < P * (v1 * b + v2) := Nat.mul_pos hP (by positivity)
      omega
    have hPV : e * L ≤ V := by
      calc e * L ≤ b * P := Nat.mul_le_mul he.le hL.le
        _ = P * (1 * b) := by ring
        _ ≤ P * (v1 * b + v2) :=
          Nat.mul_le_mul_left _ (le_trans (Nat.mul_le_mul_right _ hv1) (Nat.le_add_right _ _))
        _ ≤ V := by rw [hV]; exact Nat.le_add_left _ _
    have h3 : e * V ≤ V + N := by
      calc e * V = e * L + P * (e * (v1 * b + v2)) := by rw [hV]; ring
        _ ≤ V + P * (D * b + u3) := Nat.add_le_add hPV (Nat.mul_le_mul_left _ hle)
        _ ≤ V + N := by rw [hN]; omega
    rcases Nat.eq_zero_or_pos e with h | h
    · rw [h]; exact Nat.zero_le _
    obtain ⟨p, rfl⟩ : ∃ p, e = p + 1 := ⟨e - 1, by omega⟩
    have : p ≤ N / V := (Nat.le_div_iff_mul_le hVpos).2 (by rw [add_mul] at h3; omega)
    omega

/-- One pass of the main loop over the window `u[j ..= j + n]`. Returns the
quotient digit and the window's low `n` digits; the top digit is cleared. -/
def divStep (v window : List ℕ) : Res (ℕ × List ℕ) :=
  let n := v.length
  let divisor := v.getD (n - 1) 0
  let top := window.getD n 0
  let dividend := shl 64 top 32 ||| window.getD (n - 1) 0
  pdiv dividend divisor >>= fun quotient =>
  let estimate := min quotient (β - 1)
  pmul 64 estimate divisor >>= fun product =>
  psub dividend product >>= fun remainder =>
  refine divisor (v.getD (n - 2) 0) (window.getD (n - 2) 0) 3 estimate remainder >>= fun estimate =>
  mulSubRow estimate v (window.take n) 0 >>= fun row =>
  if top < row.2 then
    psub estimate 1 >>= fun estimate =>
    addBackRow v row.1 0 >>= fun back => .ok (estimate % β, back.1)
  else .ok (estimate % β, row.1)

/-- Splits off the top of a little-endian digit list. -/
theorem split_last {l : List ℕ} {n : ℕ} (h : l.length = n + 1) :
    ∃ init last, l = init ++ [last] ∧ init.length = n :=
  ⟨l.take n, l.getD n 0, by
    conv_lhs => rw [← List.take_append_drop n l]
    rw [List.drop_eq_getElem_cons (by omega), List.drop_eq_nil_of_le (by omega),
      List.getD_eq_getElem _ _ (by omega)], by simp [h]⟩

theorem getD_append_at {l r : List ℕ} {n : ℕ} (h : l.length = n) (k : ℕ) :
    (l ++ r).getD (n + k) 0 = r.getD k 0 := by
  rw [List.getD_append_right _ _ _ _ (by omega)]; congr 1; omega

/-- Settling the borrow: `low` and `b` come from subtracting `e * V`, where `e`
is the true digit or one more. -/
theorem settle_borrow {Q V N R t e low b top w : ℕ} (hN : N = w + Q * top) (hR : t * V + R = N)
    (hRV : R < V) (hVQ : V < Q) (hlow : low < Q) (hsub : low + e * V = w + Q * b)
    (he : e = t ∨ e = t + 1) :
    (e = t ∧ b = top ∧ low = R) ∨ (e = t + 1 ∧ b = top + 1 ∧ low + V = R + Q) := by
  have step : ∀ x y : ℕ, x < y → Q * x + Q ≤ Q * y := by
    intro x y h
    calc Q * x + Q = Q * (x + 1) := by ring
      _ ≤ Q * y := Nat.mul_le_mul_left _ h
  rcases he with rfl | rfl
  · left
    have hb : b = top := by
      rcases Nat.lt_trichotomy b top with h | h | h
      · have := step _ _ h; omega
      · exact h
      · have := step _ _ h; omega
    subst hb
    exact ⟨rfl, rfl, by omega⟩
  · right
    rw [add_mul, one_mul] at hsub
    have hb : b = top + 1 := by
      rcases Nat.lt_trichotomy b (top + 1) with h | h | h
      · have : Q * b ≤ Q * top := Nat.mul_le_mul_left _ (by omega)
        omega
      · exact h
      · have h1 := step _ _ h
        rw [mul_add, mul_one] at h1; omega
    subst hb
    rw [mul_add, mul_one] at hsub
    exact ⟨rfl, rfl, by omega⟩

/-- One pass produces the true quotient digit and the true remainder: the
estimate is at most one too large, and then the borrow triggers one add-back. -/
theorem divStep_eq {v window : List ℕ} {n : ℕ} (hn : v.length = n + 2)
    (hw : window.length = n + 3) (hv : InBase β v) (hwin : InBase β window)
    (htop : 2 ^ 31 ≤ v.getD (n + 1) 0) (hlt : Nat.ofDigits β window < Nat.ofDigits β v * β) :
    ∃ low, divStep v window = .ok (Nat.ofDigits β window / Nat.ofDigits β v, low) ∧
      InBase β low ∧ low.length = n + 2 ∧
      Nat.ofDigits β low = Nat.ofDigits β window % Nat.ofDigits β v := by
  -- Name the leading digits.
  obtain ⟨v', v1, rfl, hv'⟩ := split_last hn
  obtain ⟨vl, v2, rfl, hvl⟩ := split_last hv'
  obtain ⟨w', top, rfl, hw'⟩ := split_last hw
  obtain ⟨w'', next, hw1, hw''⟩ := split_last hw'
  obtain ⟨ul, u3, hw2, hul⟩ := split_last hw''
  have hwl : w' = ul ++ [u3, next] := by rw [hw1, hw2]; simp
  have hv1D : (vl ++ [v2] ++ [v1]).getD (n + 1) 0 = v1 := getD_append_at hv' 0
  have hv2D : (vl ++ [v2] ++ [v1]).getD n 0 = v2 := by
    rw [List.append_assoc]; exact getD_append_at hvl 0
  have htopD : (w' ++ [top]).getD (n + 2) 0 = top := getD_append_at hw' 0
  have hnextD : (w' ++ [top]).getD (n + 1) 0 = next := by
    rw [hwl, List.append_assoc]; exact getD_append_at hul 1
  have hu3D : (w' ++ [top]).getD n 0 = u3 := by
    rw [hwl, List.append_assoc]; exact getD_append_at hul 0
  rw [hv1D] at htop
  have hbase := hwin
  obtain ⟨hw'b, htopb⟩ := inBase_append.1 hbase
  have htopβ : top < β := htopb top (by simp)
  rw [hwl] at hw'b
  obtain ⟨hulb, h2b⟩ := inBase_append.1 hw'b
  have hu3β : u3 < β := h2b u3 (by simp)
  have hnextβ : next < β := h2b next (by simp)
  have hvb := hv
  rw [List.append_assoc] at hvb
  obtain ⟨hvlb, hv2b⟩ := inBase_append.1 hvb
  have hv2β : v2 < β := hv2b v2 (by simp)
  have hv1β : v1 < β := hv2b v1 (by simp)
  have hv1pos : 0 < v1 := lt_of_lt_of_le (by positivity) htop
  -- Values.
  have hV : Nat.ofDigits β (vl ++ [v2] ++ [v1])
      = Nat.ofDigits β vl + β ^ n * (v1 * β + v2) := by
    rw [List.append_assoc, Nat.ofDigits_append, hvl]
    simp only [List.cons_append, List.nil_append, Nat.ofDigits_cons, Nat.ofDigits_nil]
    generalize β = b; ring
  have hN : Nat.ofDigits β (w' ++ [top])
      = Nat.ofDigits β ul + β ^ n * ((top * β + next) * β + u3) := by
    rw [hwl, List.append_assoc, Nat.ofDigits_append, hul]
    simp only [List.cons_append, List.nil_append, Nat.ofDigits_cons, Nat.ofDigits_nil]
    generalize β = b; ring
  have hNw : Nat.ofDigits β (w' ++ [top]) = Nat.ofDigits β w' + β ^ (n + 2) * top := by
    rw [Nat.ofDigits_append, hw', Nat.ofDigits_singleton]
  have hVlt : Nat.ofDigits β (vl ++ [v2] ++ [v1]) < β ^ (n + 2) := by
    have := ofDigits_lt hv; rwa [hn] at this
  obtain ⟨hdigit, hatmost⟩ := estimate_bounds (b := β)
    (by have := ofDigits_lt hvlb; rwa [hvl] at this)
    (by have := ofDigits_lt hulb; rwa [hul] at this) hv1pos hV hN
  have hVpos : 0 < Nat.ofDigits β (vl ++ [v2] ++ [v1]) := by
    rw [hV]
    have : 0 < β ^ n * (v1 * β + v2) := Nat.mul_pos (by positivity) (by positivity)
    omega
  have htβ : Nat.ofDigits β (w' ++ [top]) / Nat.ofDigits β (vl ++ [v2] ++ [v1]) < β := by
    rw [Nat.div_lt_iff_lt_mul hVpos, mul_comm]; exact hlt
  have hR := Nat.div_add_mod' (Nat.ofDigits β (w' ++ [top])) (Nat.ofDigits β (vl ++ [v2] ++ [v1]))
  have hRV := Nat.mod_lt (Nat.ofDigits β (w' ++ [top])) hVpos
  have hvrow : (vl ++ [v2] ++ [v1]).length = w'.length := by rw [hn, hw']
  have hw'base : InBase β w' := by rw [hwl]; exact inBase_append.2 ⟨hulb, h2b⟩
  have hshl : shl 64 top 32 = top * β := by
    apply shl_of_lt; rw [← β_sq]; exact Nat.mul_lt_mul_of_pos_right htopβ (by positivity)
  unfold divStep
  dsimp only
  rw [hn, show n + 2 - 1 = n + 1 from rfl, show n + 2 - 2 = n from rfl, hv1D, hv2D, htopD, hnextD,
    hu3D, List.take_left' hw', hshl, or_shift_eq_add hnextβ]
  obtain ⟨V, hVdef⟩ : ∃ V, Nat.ofDigits β (vl ++ [v2] ++ [v1]) = V := ⟨_, rfl⟩
  obtain ⟨N, hNdef⟩ : ∃ N, Nat.ofDigits β (w' ++ [top]) = N := ⟨_, rfl⟩
  obtain ⟨D, hD⟩ : ∃ D, top * β + next = D := ⟨_, rfl⟩
  rw [hVdef] at hVlt hdigit hatmost hVpos htβ hR hRV ⊢
  rw [hNdef] at hNw hdigit hatmost htβ hR hRV ⊢
  rw [hD] at hdigit hatmost ⊢
  have hDlt : D < 2 ^ 64 := by
    rw [← hD, ← β_sq]
    calc top * β + next < top * β + β := by omega
      _ = (top + 1) * β := by ring
      _ ≤ β * β := Nat.mul_le_mul_right _ htopβ
  -- The first estimate.
  have hest : N / V ≤ min (D / v1) (β - 1) := by
    refine le_min ((Nat.le_div_iff_mul_le hv1pos).2 ?_) (by omega)
    have h1 : N / V * v1 * β < (D + 1) * β := by
      calc N / V * v1 * β ≤ N / V * (v1 * β + v2) := by
            rw [mul_assoc]; exact Nat.mul_le_mul_left _ (Nat.le_add_right _ _)
        _ ≤ D * β + u3 := hdigit
        _ < (D + 1) * β := by rw [add_mul]; omega
    have := Nat.lt_of_mul_lt_mul_right h1
    omega
  have hprod : min (D / v1) (β - 1) * v1 ≤ D :=
    le_trans (Nat.mul_le_mul_right _ (min_le_left _ _)) (Nat.div_mul_le_self _ _)
  have hestβ : min (D / v1) (β - 1) < β := lt_of_le_of_lt (min_le_right _ _) (by norm_num)
  rw [pdiv_ok hv1pos.ne', Res.ok_bind, pmul_ok (lt_of_le_of_lt hprod hDlt), Res.ok_bind,
    psub_ok hprod, Res.ok_bind]
  obtain ⟨e0, he0⟩ : ∃ e0, min (D / v1) (β - 1) = e0 := ⟨_, rfl⟩
  rw [he0] at hest hprod hestβ ⊢
  obtain ⟨e, hrefine, hle, hee, htest⟩ := refine_spec hv1β hv2β hu3β hdigit 2 e0 (D - e0 * v1)
    (by omega) hest hestβ (by omega)
  have heβ : e < β := lt_of_le_of_lt hee hestβ
  have he1 := hatmost e heβ htest
  obtain ⟨low, b, hrow, hlowb, hbβ, hlowlen, hsub⟩ :=
    mulSubRow_eq heβ (vl ++ [v2] ++ [v1]) w' 0 hvrow hv hw'base (by positivity)
  rw [hn, hVdef] at hsub
  rw [hn] at hlowlen
  have hlowlt : Nat.ofDigits β low < β ^ (n + 2) := by
    have := ofDigits_lt hlowb; rwa [hlowlen] at this
  rw [hrefine, Res.ok_bind, hrow, Res.ok_bind]
  dsimp only
  rcases settle_borrow hNw hR hRV hVlt hlowlt (by omega) (by omega : e = N / V ∨ e = N / V + 1) with
    ⟨rfl, rfl, hval⟩ | ⟨rfl, rfl, hval⟩
  · -- No borrow out of the top digit: the estimate was the digit.
    rw [ite_eq_right (lt_irrefl _), Nat.mod_eq_of_lt htβ]
    exact ⟨low, rfl, hlowb, hlowlen, hval⟩
  · -- One too large: a single add-back restores the remainder.
    obtain ⟨back, c, hback, hbackb, hc, hbacklen, hbackval⟩ :=
      addBackRow_eq (vl ++ [v2] ++ [v1]) low 0 (by rw [hn, hlowlen]) hv hlowb (by norm_num)
    rw [hn] at hbacklen hbackval
    have hbacklt : Nat.ofDigits β back < β ^ (n + 2) := by
      have := ofDigits_lt hbackb; rwa [hbacklen] at this
    rw [ite_eq_left (Nat.lt_succ_self _), psub_ok (Nat.le_add_left 1 _), Res.ok_bind, hback, Res.ok_bind,
      Nat.add_sub_cancel, Nat.mod_eq_of_lt htβ]
    refine ⟨back, rfl, hbackb, hbacklen, ?_⟩
    rw [hVdef] at hbackval
    rcases (by omega : c = 0 ∨ c = 1) with rfl | rfl <;> omega

/-! ## The main loop and the short division -/

/-- `for j in (0..=m - n).rev()`: `digits` are `u[m - n], .., u[0]`, `rem` is the
window above them and `q` the quotient digits found so far. -/
def divLoop (v : List ℕ) : List ℕ → List ℕ → List ℕ → Res (List ℕ)
  | [], _, q => .ok q
  | u :: digits, rem, q =>
    divStep v (u :: rem) >>= fun s => divLoop v digits s.2 (s.1 :: q)

/-- Value of digits listed from the most significant, continuing from `acc`. -/
def horner (digits : List ℕ) (acc : ℕ) : ℕ := digits.foldl (fun acc u => acc * β + u) acc

theorem divLoop_eq {v : List ℕ} {n : ℕ} (hn : v.length = n + 2) (hv : InBase β v)
    (htop : 2 ^ 31 ≤ v.getD (n + 1) 0) : ∀ (digits rem q : List ℕ), InBase β digits →
    InBase β rem → rem.length = n + 2 → Nat.ofDigits β rem < Nat.ofDigits β v →
    ∃ out, divLoop v digits rem q = .ok out ∧
      Nat.ofDigits β out
        = horner digits (Nat.ofDigits β q * Nat.ofDigits β v + Nat.ofDigits β rem)
          / Nat.ofDigits β v := by
  have hVpos : ∀ rem, Nat.ofDigits β rem < Nat.ofDigits β v → 0 < Nat.ofDigits β v :=
    fun _ h => by omega
  intro digits
  induction digits with
  | nil =>
    intro rem q _ _ _ hlt
    refine ⟨q, rfl, ?_⟩
    unfold horner
    rw [List.foldl_nil, mul_comm, Nat.mul_add_div (hVpos _ hlt), Nat.div_eq_of_lt hlt, add_zero]
  | cons u digits ih =>
    intro rem q hd hr hlen hlt
    obtain ⟨hu, hd⟩ := inBase_cons.1 hd
    have hV := hVpos _ hlt
    have hwin : Nat.ofDigits β (u :: rem) < Nat.ofDigits β v * β := by
      rw [Nat.ofDigits_cons]
      calc u + β * Nat.ofDigits β rem < β + β * Nat.ofDigits β rem := by omega
        _ = (Nat.ofDigits β rem + 1) * β := by ring
        _ ≤ Nat.ofDigits β v * β := Nat.mul_le_mul_right _ hlt
    obtain ⟨low, hstep, hlow, hlowlen, hval⟩ :=
      divStep_eq hn (by simp [hlen]) hv (inBase_cons.2 ⟨hu, hr⟩) htop hwin
    obtain ⟨out, hrun, hout⟩ := ih low (Nat.ofDigits β (u :: rem) / Nat.ofDigits β v :: q) hd hlow
      hlowlen (by rw [hval]; exact Nat.mod_lt _ hV)
    refine ⟨out, by unfold divLoop; rw [hstep, Res.ok_bind]; exact hrun, ?_⟩
    rw [hout, hval, Nat.ofDigits_cons]
    unfold horner
    rw [List.foldl_cons]
    congr 2
    have hdm := Nat.div_add_mod' (Nat.ofDigits β (u :: rem)) (Nat.ofDigits β v)
    rw [Nat.ofDigits_cons] at hdm ⊢
    generalize Nat.ofDigits β v = V at *
    generalize (u + β * Nat.ofDigits β rem) / V = d at *
    generalize (u + β * Nat.ofDigits β rem) % V = r at *
    calc (d + β * Nat.ofDigits β q) * V + r = β * Nat.ofDigits β q * V + (d * V + r) := by ring
      _ = _ := by rw [hdm]; ring

/-- The `n == 1` branch. -/
def shortDiv (v0 : ℕ) : List ℕ → ℕ → List ℕ → Res (List ℕ)
  | [], _, q => .ok q
  | u :: digits, remainder, q =>
    pdivmod (shl 64 remainder 32 ||| u) v0 >>= fun s => shortDiv v0 digits s.2 (s.1 % β :: q)

theorem shortDiv_eq {v0 : ℕ} (hv0 : 0 < v0) (hvβ : v0 < β) : ∀ (digits : List ℕ) (r : ℕ)
    (q : List ℕ), InBase β digits → r < v0 →
    ∃ out, shortDiv v0 digits r q = .ok out ∧
      Nat.ofDigits β out = horner digits (Nat.ofDigits β q * v0 + r) / v0 := by
  intro digits
  induction digits with
  | nil =>
    intro r q _ hr
    refine ⟨q, rfl, ?_⟩
    unfold horner
    rw [List.foldl_nil, mul_comm, Nat.mul_add_div hv0, Nat.div_eq_of_lt hr, add_zero]
  | cons u digits ih =>
    intro r q hd hr
    obtain ⟨hu, hd⟩ := inBase_cons.1 hd
    have hs : shl 64 r 32 = r * β := by
      apply shl_of_lt; rw [← β_sq]
      exact Nat.mul_lt_mul_of_pos_right (by omega) (by positivity)
    have hq : (r * β + u) / v0 < β := by
      rw [Nat.div_lt_iff_lt_mul hv0]
      calc r * β + u < r * β + β := by omega
        _ = (r + 1) * β := by ring
        _ ≤ v0 * β := Nat.mul_le_mul_right _ hr
        _ = β * v0 := mul_comm _ _
    obtain ⟨out, hrun, hout⟩ := ih ((r * β + u) % v0) ((r * β + u) / v0 % β :: q) hd
      (Nat.mod_lt _ hv0)
    refine ⟨out, ?_, ?_⟩
    · unfold shortDiv pdivmod
      rw [hs, or_shift_eq_add hu, ite_eq_right hv0.ne', Res.ok_bind]
      exact hrun
    · rw [hout, Nat.ofDigits_cons, Nat.mod_eq_of_lt hq]
      unfold horner
      rw [List.foldl_cons]
      congr 2
      have hdm := Nat.div_add_mod' (r * β + u) v0
      generalize (r * β + u) / v0 = d at *
      generalize (r * β + u) % v0 = r' at *
      calc (d + β * Nat.ofDigits β q) * v0 + r' = β * Nat.ofDigits β q * v0 + (d * v0 + r') := by
            ring
        _ = _ := by rw [hdm]; ring

/-! ## The whole function -/

/-- `div_floor_u512`. `Nat.digits` lists the `bits().div_ceil(32)` digits the
program loads, and the result is read back from its digit array. -/
def divFloorU512 (numerator denominator : ℕ) : Res ℕ :=
  if denominator = 0 then .err
  else if numerator < denominator then .ok 0
  else
    let v := Nat.digits β denominator
    let u := Nat.digits β numerator
    let n := v.length
    let m := u.length
    (if n = 1 then shortDiv (v.getD 0 0) u.reverse 0 []
    else
      let shift := leadingZeros 32 (v.getD (n - 1) 0)
      let u := if 0 < shift then (shiftRow shift (u ++ [0]) 0).1 else u ++ [0]
      let v := if 0 < shift then (shiftRow shift v 0).1 else v
      divLoop v (u.take (m - n + 1)).reverse (u.drop (m - n + 1)) []) >>= fun q =>
    .ok (Nat.ofDigits β q)

theorem horner_reverse (l : List ℕ) (acc : ℕ) :
    horner l.reverse acc = Nat.ofDigits β l + β ^ l.length * acc := by
  unfold horner
  induction l generalizing acc with
  | nil => simp
  | cons x l ih =>
    rw [List.reverse_cons, List.foldl_append, ih, Nat.ofDigits_cons, List.length_cons,
      pow_succ β l.length]
    simp only [List.foldl_cons, List.foldl_nil]
    generalize β = b; ring

/-- A digit list whose value reaches `t * β ^ k` has a top digit of at least `t`. -/
theorem top_digit_ge {l : List ℕ} {k t : ℕ} (hl : InBase β l) (hlen : l.length = k + 1)
    (hval : t * β ^ k ≤ Nat.ofDigits β l) : t ≤ l.getD k 0 := by
  obtain ⟨init, last, rfl, hinit⟩ := split_last hlen
  have hlow : Nat.ofDigits β init < β ^ k := by
    have := ofDigits_lt (inBase_append.1 hl).1; rwa [hinit] at this
  rw [Nat.ofDigits_append, hinit, Nat.ofDigits_singleton] at hval
  have h0 : (init ++ [last]).getD k 0 = last := getD_append_at hinit 0
  rw [h0]
  have : t * β ^ k < (last + 1) * β ^ k := by
    calc t * β ^ k ≤ Nat.ofDigits β init + β ^ k * last := hval
      _ < β ^ k + β ^ k * last := by omega
      _ = (last + 1) * β ^ k := by ring
  have := Nat.lt_of_mul_lt_mul_right this
  omega

/-- Shifting a whole number left by `shift` bits, digit by digit, when the
result still fits the same digits. -/
theorem shift_digits {l : List ℕ} {shift : ℕ} (hl : InBase β l) (hs : shift < 32)
    (hfit : Nat.ofDigits β l * 2 ^ shift < β ^ l.length) :
    ∃ out, (if 0 < shift then (shiftRow shift l 0).1 else l) = out ∧ InBase β out ∧
      out.length = l.length ∧ Nat.ofDigits β out = Nat.ofDigits β l * 2 ^ shift := by
  by_cases h : 0 < shift
  · obtain ⟨h1, h2, h3, h4⟩ := shiftRow_eq h hs l 0 hl (by positivity)
    refine ⟨_, ite_eq_left h, h1, h2, ?_⟩
    have hc : (shiftRow shift l 0).2 = 0 := by
      by_contra hne
      have : β ^ l.length * 1 ≤ β ^ l.length * (shiftRow shift l 0).2 :=
        Nat.mul_le_mul_left _ (Nat.one_le_iff_ne_zero.2 hne)
      omega
    rw [hc] at h4; omega
  · have : shift = 0 := by omega
    subst this
    exact ⟨l, ite_eq_right h, hl, rfl, by simp⟩

/-- `div_floor_u512` is exact division on every branch, for every numerator
and every nonzero denominator. It never panics. -/
theorem divFloorU512_eq {N D : ℕ} (hD : 0 < D) : divFloorU512 N D = .ok (N / D) := by
  have hβ : 1 < β := by norm_num
  unfold divFloorU512
  rw [ite_eq_right hD.ne']
  by_cases hlt : N < D
  · rw [ite_eq_left hlt, Nat.div_eq_of_lt hlt]
  rw [ite_eq_right hlt]
  rw [not_lt] at hlt
  dsimp only
  have hvb := digits_inBase hβ D
  have hub := digits_inBase hβ N
  have hV := Nat.ofDigits_digits β D
  have hN := Nat.ofDigits_digits β N
  have hvne : Nat.digits β D ≠ [] := Nat.digits_ne_nil_iff_ne_zero.2 hD.ne'
  have hnm : (Nat.digits β D).length ≤ (Nat.digits β N).length :=
    Nat.le_length_digits_le _ _ _ hlt
  have hlast : ∀ h : Nat.digits β D ≠ [], (Nat.digits β D).getLast h ≠ 0 :=
    fun _ => Nat.getLast_digit_ne_zero β hD.ne'
  have hNlt : N < β ^ (Nat.digits β N).length := Nat.lt_base_pow_length_digits hβ
  generalize Nat.digits β D = v at *
  generalize Nat.digits β N = u at *
  by_cases h1 : v.length = 1
  · rw [ite_eq_left h1]
    obtain ⟨v0, rfl⟩ := List.length_eq_one_iff.1 h1
    rw [Nat.ofDigits_singleton] at hV
    subst hV
    obtain ⟨out, hrun, hout⟩ := shortDiv_eq hD (hvb v0 (by simp)) u.reverse 0 []
      (fun x hx => hub x (List.mem_reverse.1 hx)) hD
    rw [show [v0].getD 0 0 = v0 from rfl, hrun, Res.ok_bind, hout, horner_reverse, hN]
    simp
  rw [ite_eq_right h1]
  obtain ⟨n, hn⟩ : ∃ n, v.length = n + 2 :=
    ⟨v.length - 2, by have := List.length_pos_iff.2 hvne; omega⟩
  -- Normalisation: the leading digit of the divisor gets its top bit set.
  obtain ⟨vl, v1, rfl, hvl⟩ := split_last hn
  have hv1D : (vl ++ [v1]).getD (n + 1) 0 = v1 := getD_append_at hvl 0
  have hv1β : v1 < β := hvb v1 (by simp)
  have hv1pos : 0 < v1 := by
    have := hlast hvne
    rw [List.getLast_append_singleton] at this; omega
  obtain ⟨hb1, hb2⟩ := normalize_bounds hv1pos hv1β
  have hs32 : leadingZeros 32 v1 < 32 := by
    unfold leadingZeros
    have : 0 < Nat.size v1 := Nat.size_pos.2 hv1pos
    omega
  rw [hn, show n + 2 - 1 = n + 1 from rfl, hv1D]
  obtain ⟨s, hs⟩ : ∃ s, leadingZeros 32 v1 = s := ⟨_, rfl⟩
  rw [hs] at hb1 hb2 hs32 ⊢
  have hvllt : Nat.ofDigits β vl < β ^ (n + 1) := by
    have := ofDigits_lt (inBase_append.1 hvb).1; rwa [hvl] at this
  have hVval : D = Nat.ofDigits β vl + β ^ (n + 1) * v1 := by
    rw [← hV, Nat.ofDigits_append, hvl, Nat.ofDigits_singleton]
  have hv1s : v1 + 1 ≤ 2 ^ (32 - s) := by
    have hpow : 2 ^ (32 - s) * 2 ^ s = β := by rw [← pow_add]; congr 1; omega
    rw [← hpow] at hb2
    exact Nat.lt_of_mul_lt_mul_right hb2
  have hVfit : D * 2 ^ s < β ^ (n + 2) := by
    have hpow : 2 ^ (32 - s) * 2 ^ s = β := by rw [← pow_add]; congr 1; omega
    calc D * 2 ^ s < (β ^ (n + 1) * (v1 + 1)) * 2 ^ s :=
          Nat.mul_lt_mul_of_pos_right (by rw [hVval, mul_add, mul_one]; omega) (by positivity)
      _ ≤ (β ^ (n + 1) * 2 ^ (32 - s)) * 2 ^ s :=
          Nat.mul_le_mul_right _ (Nat.mul_le_mul_left _ hv1s)
      _ = β ^ (n + 1) * β := by rw [mul_assoc, hpow]
      _ = β ^ (n + 2) := (pow_succ _ _).symm
  obtain ⟨v', hv', hv'b, hv'len, hv'val⟩ := shift_digits (shift := s) hvb hs32
    (by rw [hV, hn]; exact hVfit)
  have hu0b : InBase β (u ++ [0]) := inBase_append.2 ⟨hub, by simp [InBase]⟩
  have hu0val : Nat.ofDigits β (u ++ [0]) = N := by
    rw [Nat.ofDigits_append, hN, Nat.ofDigits_singleton, mul_zero, add_zero]
  obtain ⟨u', hu', hu'b, hu'len, hu'val⟩ := shift_digits (shift := s) hu0b hs32 (by
    rw [hu0val, List.length_append, List.length_singleton, pow_succ]
    exact Nat.mul_lt_mul'' hNlt (Nat.pow_lt_pow_right (by norm_num) hs32))
  rw [hv', hu']
  rw [hV] at hv'val
  rw [hu0val] at hu'val
  rw [hn] at hv'len hnm
  rw [List.length_append, List.length_singleton] at hu'len
  obtain ⟨m, hm⟩ : ∃ m, u.length = m := ⟨_, rfl⟩
  rw [hm] at hu'len hnm hNlt ⊢
  -- The first window is below the divisor.
  have hsplit : Nat.ofDigits β (u'.take (m - (n + 2) + 1))
      + β ^ (m - (n + 2) + 1) * Nat.ofDigits β (u'.drop (m - (n + 2) + 1)) = N * 2 ^ s := by
    have htl : (u'.take (m - (n + 2) + 1)).length = m - (n + 2) + 1 := by
      rw [List.length_take]; omega
    conv_rhs => rw [← hu'val, ← List.take_append_drop (m - (n + 2) + 1) u', Nat.ofDigits_append, htl]
  have hDpow : β ^ (n + 1) ≤ D := by
    rw [hVval]
    calc β ^ (n + 1) = β ^ (n + 1) * 1 := (mul_one _).symm
      _ ≤ β ^ (n + 1) * v1 := Nat.mul_le_mul_left _ hv1pos
      _ ≤ _ := Nat.le_add_left _ _
  have hrem : Nat.ofDigits β (u'.drop (m - (n + 2) + 1)) < Nat.ofDigits β v' := by
    rw [hv'val]
    have h3 : β ^ (m - (n + 2) + 1) * Nat.ofDigits β (u'.drop (m - (n + 2) + 1))
        < β ^ (m - (n + 2) + 1) * (β ^ (n + 1) * 2 ^ s) := by
      calc _ ≤ N * 2 ^ s := by rw [← hsplit]; exact Nat.le_add_left _ _
        _ < β ^ m * 2 ^ s := Nat.mul_lt_mul_of_pos_right hNlt (by positivity)
        _ = _ := by rw [← mul_assoc, ← pow_add]; congr 2; omega
    exact lt_of_lt_of_le (Nat.lt_of_mul_lt_mul_left h3) (Nat.mul_le_mul_right _ hDpow)
  have htop : 2 ^ 31 ≤ v'.getD (n + 1) 0 := by
    apply top_digit_ge hv'b hv'len
    rw [hv'val]
    calc 2 ^ 31 * β ^ (n + 1) ≤ v1 * 2 ^ s * β ^ (n + 1) := Nat.mul_le_mul_right _ hb1
      _ = β ^ (n + 1) * v1 * 2 ^ s := by ring
      _ ≤ D * 2 ^ s := Nat.mul_le_mul_right _ (by rw [hVval]; exact Nat.le_add_left _ _)
  obtain ⟨out, hrun, hout⟩ := divLoop_eq hv'len hv'b htop (u'.take (m - (n + 2) + 1)).reverse
    (u'.drop (m - (n + 2) + 1)) []
    (fun x hx => hu'b x (List.mem_of_mem_take (List.mem_reverse.1 hx)))
    (fun x hx => hu'b x (List.mem_of_mem_drop hx)) (by rw [List.length_drop]; omega) hrem
  have htl : (u'.take (m - (n + 2) + 1)).length = m - (n + 2) + 1 := by
    rw [List.length_take]; omega
  rw [hrun, Res.ok_bind, hout, horner_reverse, htl, Nat.ofDigits_nil, zero_mul, zero_add, hsplit,
    hv'val, Nat.mul_div_mul_right _ _ (by positivity)]

end Dusk
