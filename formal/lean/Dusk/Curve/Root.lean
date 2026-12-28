import Dusk.Wide.Sqrt

/-!
# `quadratic_root_floor`

The solver that rebuilds the curve scale from reserves: Dusk's counterpart of
Curve's `get_y`. It takes a closed-form estimate, confirms it with exact
512-bit arithmetic, and falls back to an exact square root and division.

The estimate is modelled as an arbitrary function. Whatever it returns, the
solver's result is the exact floor of the root (`rootFloor_sound`),
and when the discriminant fits 512 bits the solver always succeeds
(`rootFloor_complete`). There is no error bound to carry: the error is
zero units.
-/

namespace Dusk

set_option exponentiation.threshold 600

/-- `U512::checked_add`. -/
def addO (a b : ℕ) : Option ℕ := if a + b < 2 ^ 512 then some (a + b) else none
/-- `U512::checked_sub`. -/
def subO (a b : ℕ) : Option ℕ := if b ≤ a then some (a - b) else none
/-- `mul_u512`, by its proved specification `mulU512_eq`. -/
def mulO (a b : ℕ) : Option ℕ := if a * b < 2 ^ 512 then some (a * b) else none

theorem mulU512_eq_mulO (a b : ℕ) : mulU512 a b = .ok (mulO a b) := mulU512_eq a b

theorem addO_eq_some {a b c : ℕ} : addO a b = some c ↔ a + b < 2 ^ 512 ∧ c = a + b := by
  unfold addO; split <;> simp_all [eq_comm]
theorem subO_eq_some {a b c : ℕ} : subO a b = some c ↔ b ≤ a ∧ c = a - b := by
  unfold subO; split <;> simp_all [eq_comm]
theorem mulO_eq_some {a b c : ℕ} : mulO a b = some c ↔ a * b < 2 ^ 512 ∧ c = a * b := by
  unfold mulO; split <;> simp_all [eq_comm]

/-- The equation `q t² ± linear t ≤ c` that defines the curve scale. The sign
is negative when `negativeLinear`. -/
structure Quadratic where
  q : ℕ
  linear : ℕ
  negativeLinear : Bool
  c : ℕ

namespace Quadratic

/-- Signed linear coefficient. -/
def b (e : Quadratic) : ℤ := if e.negativeLinear then -(e.linear : ℤ) else e.linear

/-- `q t² + b t - c`. -/
def eval (e : Quadratic) (t : ℤ) : ℤ := e.q * t ^ 2 + e.b * t - e.c

/-- `t` is the floor of the positive root. -/
def IsFloorRoot (e : Quadratic) (t : ℕ) : Prop := e.eval t ≤ 0 ∧ 0 < e.eval (t + 1)

/-- The polynomial is convex and not positive at zero, so the scales at or
below the curve are exactly `0, .., t`. In particular the floor root is unique. -/
theorem IsFloorRoot.le_iff {e : Quadratic} {t : ℕ} (h : e.IsFloorRoot t) (s : ℕ) :
    e.eval s ≤ 0 ↔ s ≤ t := by
  have chord : ∀ x y : ℤ, 0 ≤ x → x ≤ y → y * e.eval x ≤ x * e.eval y := by
    intro x y hx hxy
    have hq : (0 : ℤ) ≤ e.q := Int.natCast_nonneg _
    have hc : (0 : ℤ) ≤ e.c := Int.natCast_nonneg _
    have key : x * e.eval y - y * e.eval x = e.q * x * y * (y - x) + e.c * (y - x) := by
      unfold eval; ring
    have h1 : 0 ≤ e.q * x * y * (y - x) :=
      mul_nonneg (mul_nonneg (mul_nonneg hq hx) (by omega)) (by omega)
    have h2 : 0 ≤ (e.c : ℤ) * (y - x) := mul_nonneg hc (by omega)
    omega
  constructor
  · intro hs
    by_contra hcon
    have hst : t + 1 ≤ s := by omega
    have h1 := chord (t + 1) s (by positivity) (by exact_mod_cast hst)
    have h2 : (0 : ℤ) < s * e.eval (t + 1) := mul_pos (by exact_mod_cast (by omega : 0 < s)) h.2
    have h3 : ((t : ℤ) + 1) * e.eval s ≤ 0 := mul_nonpos_of_nonneg_of_nonpos (by positivity) hs
    omega
  · intro hs
    rcases Nat.eq_zero_or_pos t with h0 | h0
    · have : s = 0 := by omega
      subst this
      simp [eval]
    · have h1 := chord s t (by positivity) (by exact_mod_cast hs)
      have h2 : (s : ℤ) * e.eval t ≤ 0 := mul_nonpos_of_nonneg_of_nonpos (by positivity) h.1
      have h3 : (t : ℤ) * e.eval s ≤ 0 := le_trans h1 h2
      by_contra hcon
      rw [not_le] at hcon
      have : 0 < (t : ℤ) * e.eval s := mul_pos (by exact_mod_cast h0) hcon
      omega

theorem IsFloorRoot.unique {e : Quadratic} {s t : ℕ} (hs : e.IsFloorRoot s) (ht : e.IsFloorRoot t) :
    s = t :=
  le_antisymm ((ht.le_iff s).1 hs.1) ((hs.le_iff t).1 ht.1)

/-- `quadratic_sides`. -/
def sides (e : Quadratic) (t : ℕ) : Option (ℕ × ℕ) := do
  let square ← mulO t t
  let quadraticTerm ← mulO e.q square
  let linearTerm ← mulO e.linear t
  if e.negativeLinear then
    let negative ← addO e.c linearTerm
    return (quadraticTerm, negative)
  else
    let positive ← addO quadraticTerm linearTerm
    return (positive, e.c)

/-- Both sides one step up: the polynomial at `t + 1` adds `q (2 t + 1) + b`. -/
def advance (e : Quadratic) (s : ℕ × ℕ) (rise : ℕ) : Option (ℕ × ℕ) := do
  let positive ← addO s.1 rise
  if e.negativeLinear then
    let negative ← addO s.2 e.linear
    return (positive, negative)
  else
    let positive ← addO positive e.linear
    return (positive, s.2)

/-- The confirmation loop of `confirmed_quadratic_root`. -/
def confirm (e : Quadratic) : ℕ → ℕ → Option ℕ
  | 0, _ => none
  | fuel + 1, candidate => do
    let s ← e.sides candidate
    if s.2 < s.1 then
      let candidate ← subO candidate 1
      confirm e fuel candidate
    else
      let twice ← addO candidate candidate
      let odd ← addO twice 1
      let rise ← mulO e.q odd
      let next ← e.advance s rise
      if next.1 ≤ next.2 then
        let candidate ← addO candidate 1
        confirm e fuel candidate
      else return candidate

theorem sides_spec {e : Quadratic} {t : ℕ} {s : ℕ × ℕ} (h : e.sides t = some s) :
    (s.1 : ℤ) - s.2 = e.eval t := by
  unfold sides at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, mulO_eq_some] at h
  obtain ⟨sq, ⟨-, rfl⟩, qt, ⟨-, rfl⟩, lt, ⟨-, rfl⟩, h⟩ := h
  unfold eval b
  cases hn : e.negativeLinear
  · simp only [hn, Bool.false_eq_true, ite_false, Option.bind_eq_some_iff, addO_eq_some,
      Option.pure_def, Option.some.injEq] at h ⊢
    obtain ⟨p, ⟨-, rfl⟩, rfl⟩ := h
    push_cast; ring
  · simp only [hn, ite_true, Option.bind_eq_some_iff, addO_eq_some, Option.pure_def,
      Option.some.injEq] at h ⊢
    obtain ⟨p, ⟨-, rfl⟩, rfl⟩ := h
    push_cast; ring

/-- Whatever candidate the loop starts from, an accepted value is the exact
floor root: both inequalities are checked before it is returned. -/
theorem confirm_sound {e : Quadratic} : ∀ (fuel candidate r : ℕ),
    e.confirm fuel candidate = some r → e.IsFloorRoot r := by
  intro fuel
  induction fuel with
  | zero => intro _ _ h; simp [confirm] at h
  | succ fuel ih =>
    intro t r h
    unfold confirm at h
    simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at h
    obtain ⟨s, hs, h⟩ := h
    have hval := sides_spec hs
    by_cases hc : s.2 < s.1
    · rw [ite_eq_left hc] at h
      simp only [Option.bind_eq_some_iff] at h
      obtain ⟨t', -, h⟩ := h
      exact ih t' r h
    rw [ite_eq_right hc] at h
    simp only [Option.bind_eq_some_iff, addO_eq_some, mulO_eq_some] at h
    obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rise, ⟨-, rfl⟩, next, hnext, h⟩ := h
    -- `next` holds the two sides at `t + 1`.
    have hstep : (next.1 : ℤ) - next.2 = e.eval (t + 1) := by
      have hexp : e.eval (t + 1) = e.eval t + (e.q * (2 * t + 1) + e.b) := by unfold eval; ring
      rw [hexp, ← hval]
      unfold advance at hnext
      unfold b
      cases hn : e.negativeLinear
      · simp only [hn, Bool.false_eq_true, ite_false, Option.bind_eq_bind, Option.bind_eq_some_iff,
          addO_eq_some, Option.pure_def, Option.some.injEq] at hnext ⊢
        obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := hnext
        push_cast; ring
      · simp only [hn, ite_true, Option.bind_eq_bind, Option.bind_eq_some_iff, addO_eq_some,
          Option.pure_def, Option.some.injEq] at hnext ⊢
        obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := hnext
        push_cast; ring
    by_cases hn : next.1 ≤ next.2
    · rw [ite_eq_left hn] at h
      simp only [Option.bind_eq_some_iff] at h
      obtain ⟨t', -, h⟩ := h
      exact ih t' r h
    · rw [ite_eq_right hn] at h
      simp only [Option.pure_def, Option.some.injEq] at h
      subst h
      exact ⟨by rw [← hval]; omega, by rw [← hstep]; omega⟩

/-- `quadratic_discriminant`: `linear² + 4 q c`, or `None` above 512 bits. -/
def discriminant (e : Quadratic) : Option ℕ := do
  let product ← mulO e.q e.c
  let double ← addO product product
  let quadruple ← addO double double
  let square ← mulO e.linear e.linear
  addO quadruple square

/-- The exact fallback: `(⌊√D⌋ ∓ linear) / (2 q)`. -/
def fallback (e : Quadratic) (d : ℕ) : Res ℕ :=
  sqrtFloorU512 d >>= fun root =>
  (if e.negativeLinear then cadd 512 root e.linear else csub root e.linear) >>= fun numerator =>
  cadd 512 e.q e.q >>= fun denominator => divFloorU512 numerator denominator

/-- `quadratic_root_floor`. `estimate` stands for the closed-form candidate and
its Newton step, given the scale shift; `none` is an abandoned estimate. -/
def rootFloor (e : Quadratic) (estimate : ℕ → Option ℕ) : Res ℕ :=
  match e.discriminant with
  | none =>
    let shift := max (Nat.size e.linear - 255) ((Nat.size e.q + Nat.size e.c - 509 + 1) / 2)
    match (estimate shift).bind (e.confirm 4) with
    | some r => .ok r
    | none => .err
  | some d =>
    match (estimate 0).bind (e.confirm 4) with
    | some r => .ok r
    | none => e.fallback d

theorem discriminant_spec {e : Quadratic} {d : ℕ} (h : e.discriminant = some d) :
    d < 2 ^ 512 ∧ (d : ℤ) = e.b ^ 2 + 4 * e.q * e.c := by
  unfold discriminant at h
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff, addO_eq_some, mulO_eq_some] at h
  obtain ⟨_, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, hlt, rfl⟩ := h
  refine ⟨hlt, ?_⟩
  have hb : e.b ^ 2 = (e.linear : ℤ) * e.linear := by unfold b; split <;> ring
  rw [hb]; push_cast; ring

/-- Flooring the square root first does not change the floored quotient, so the
fallback is the exact floor root too. -/
theorem fallback_isFloorRoot {e : Quadratic} {d n : ℕ} (hq : 0 < e.q)
    (hd : (d : ℤ) = e.b ^ 2 + 4 * e.q * e.c) (hn : (n : ℤ) = Nat.sqrt d - e.b) :
    e.IsFloorRoot (n / (e.q + e.q)) := by
  have hs1 : (Nat.sqrt d : ℤ) * Nat.sqrt d ≤ d := by exact_mod_cast Nat.sqrt_le d
  have hs2 : (d : ℤ) < (Nat.sqrt d + 1) * (Nat.sqrt d + 1) := by exact_mod_cast Nat.lt_succ_sqrt d
  have hs0 : (0 : ℤ) ≤ Nat.sqrt d := Int.natCast_nonneg _
  have hqz : (0 : ℤ) < e.q := by exact_mod_cast hq
  have hcz : (0 : ℤ) ≤ e.c := Int.natCast_nonneg _
  have hr1 : (n / (e.q + e.q) : ℕ) * (e.q + e.q) ≤ n := Nat.div_mul_le_self _ _
  have hr2 : n < (n / (e.q + e.q) + 1) * (e.q + e.q) := by
    have := Nat.lt_succ_iff.2 (le_refl (n / (e.q + e.q)))
    exact (Nat.div_lt_iff_lt_mul (by omega)).1 this
  generalize n / (e.q + e.q) = r at *
  have h1 : (r : ℤ) * (e.q + e.q) ≤ n := by exact_mod_cast hr1
  have h2 : (n : ℤ) < (r + 1) * (e.q + e.q) := by exact_mod_cast hr2
  rw [hn] at h1 h2
  -- Complete the square: `4 q · eval t = (2 q t + b)² - D`.
  have square : ∀ t : ℤ, 4 * e.q * e.eval t = (2 * e.q * t + e.b) ^ 2 - d := by
    intro t; rw [hd]; unfold eval; ring
  generalize (Nat.sqrt d : ℤ) = s at *
  constructor
  · have hle : 2 * (e.q : ℤ) * r + e.b ≤ s := by linarith
    by_cases hneg : 0 ≤ 2 * (e.q : ℤ) * r + e.b
    · have : (2 * (e.q : ℤ) * r + e.b) ^ 2 ≤ s * s := by nlinarith
      have h3 : 4 * (e.q : ℤ) * e.eval r ≤ 0 := by rw [square]; linarith
      by_contra hcon
      rw [not_le] at hcon
      have : 0 < 4 * (e.q : ℤ) * e.eval r := by positivity
      omega
    · -- Left of the vertex the polynomial is below its value at zero.
      rw [not_le] at hneg
      have hr0 : (0 : ℤ) ≤ r := Int.natCast_nonneg _
      have hqr : (0 : ℤ) ≤ e.q * r := by positivity
      have : (e.q : ℤ) * r + e.b ≤ 0 := by linarith
      have h4 : (r : ℤ) * (e.q * r + e.b) ≤ 0 := mul_nonpos_of_nonneg_of_nonpos hr0 this
      unfold eval; nlinarith
  · have hgt : s + 1 ≤ 2 * (e.q : ℤ) * (r + 1) + e.b := by
      have : s - e.b < (r + 1) * (e.q + e.q) := h2
      have h5 : (r + 1) * ((e.q : ℤ) + e.q) = 2 * e.q * (r + 1) := by ring
      omega
    have : (s + 1) * (s + 1) ≤ (2 * (e.q : ℤ) * (r + 1) + e.b) ^ 2 := by nlinarith
    have h3 : 0 < 4 * (e.q : ℤ) * e.eval (r + 1) := by rw [square]; linarith
    by_contra hcon
    rw [not_lt] at hcon
    have : 4 * (e.q : ℤ) * e.eval (r + 1) ≤ 0 :=
      mul_nonpos_of_nonneg_of_nonpos (by positivity) hcon
    omega

theorem estimate_sound {e : Quadratic} {candidate : Option ℕ} {r : ℕ}
    (h : candidate.bind (e.confirm 4) = some r) : e.IsFloorRoot r := by
  rw [Option.bind_eq_some_iff] at h
  obtain ⟨c, -, h⟩ := h
  exact confirm_sound 4 c r h

/-- The fallback runs without overflow and returns the exact floor root. -/
theorem fallback_eq {e : Quadratic} {d : ℕ} (hq : 0 < e.q) (hc : 0 < e.c)
    (h : e.discriminant = some d) : ∃ r, e.fallback d = .ok r ∧ e.IsFloorRoot r := by
  obtain ⟨hlt, hd⟩ := discriminant_spec h
  have hb : e.b ^ 2 = ((e.linear * e.linear : ℕ) : ℤ) := by
    unfold b; push_cast; split <;> ring
  have hdn : d = e.linear * e.linear + 4 * (e.q * e.c) := by
    rw [hb] at hd; zify; rw [hd]; push_cast; ring
  have hqc : e.q ≤ e.q * e.c := Nat.le_mul_of_pos_right _ hc
  have hroot : e.linear ≤ Nat.sqrt d := by rw [Nat.le_sqrt, hdn]; omega
  have h256 : Nat.sqrt d < 2 ^ 256 := by rw [Nat.sqrt_lt, ← pow_add]; exact hlt
  have h257 : (2 : ℕ) ^ 512 = 2 ^ 256 * 2 ^ 256 := by rw [← pow_add]
  have hsum : Nat.sqrt d + e.linear < 2 ^ 512 := by
    rw [h257]
    have : 2 ≤ 2 ^ 256 := by
      calc 2 = 2 ^ 1 := rfl
        _ ≤ 2 ^ 256 := Nat.pow_le_pow_right (by norm_num) (by norm_num)
    calc Nat.sqrt d + e.linear < 2 * 2 ^ 256 := by omega
      _ ≤ 2 ^ 256 * 2 ^ 256 := Nat.mul_le_mul_right _ this
  unfold fallback
  rw [sqrtFloorU512_eq hlt, Res.ok_bind]
  cases hn : e.negativeLinear
  · rw [ite_eq_right (by simp), csub_ok hroot, Res.ok_bind, cadd_ok (by omega), Res.ok_bind,
      divFloorU512_eq (by omega)]
    refine ⟨_, rfl, fallback_isFloorRoot hq hd ?_⟩
    unfold b; rw [hn]; push_cast [Nat.cast_sub hroot]; simp
  · rw [ite_eq_left rfl, cadd_ok hsum, Res.ok_bind, cadd_ok (by omega), Res.ok_bind,
      divFloorU512_eq (by omega)]
    refine ⟨_, rfl, fallback_isFloorRoot hq hd ?_⟩
    unfold b; rw [hn]; push_cast; simp

/-- For every estimate, a returned scale is the exact floor root. -/
theorem rootFloor_sound {e : Quadratic} {estimate : ℕ → Option ℕ} {r : ℕ} (hq : 0 < e.q)
    (hc : 0 < e.c) (h : e.rootFloor estimate = .ok r) : e.IsFloorRoot r := by
  unfold rootFloor at h
  cases hd : e.discriminant with
  | none =>
    rw [hd] at h
    dsimp only at h
    split at h
    · rename_i r' hr'
      cases h; exact estimate_sound hr'
    · cases h
  | some d =>
    rw [hd] at h
    dsimp only at h
    split at h
    · rename_i r' hr'
      cases h; exact estimate_sound hr'
    · obtain ⟨r', hr', hroot⟩ := fallback_eq hq hc hd
      rw [hr'] at h; cases h; exact hroot

/-- When the discriminant fits 512 bits the solver succeeds for every
estimate, including one that is missing or wrong. -/
theorem rootFloor_complete {e : Quadratic} (estimate : ℕ → Option ℕ) {d : ℕ} (hq : 0 < e.q)
    (hc : 0 < e.c) (hd : e.discriminant = some d) :
    ∃ r, e.rootFloor estimate = .ok r ∧ e.IsFloorRoot r := by
  unfold rootFloor
  rw [hd]
  dsimp only
  split
  · rename_i r hr
    exact ⟨r, rfl, estimate_sound hr⟩
  · exact fallback_eq hq hc hd

end Quadratic

end Dusk
