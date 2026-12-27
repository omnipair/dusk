import Dusk.Arithmetic.MulDiv
import Dusk.Arithmetic.Sqrt

/-!
# `geometric_mean_floor`

The liquidity of a constant-product pool is `floor (sqrt (x * y))`, where the product can need 256
bits. The program takes the root of the leading 64 bits of each reserve, improves it with one Newton
step, and then corrects it by one unit at a time with exact comparisons.

* `geometricMean_exact`: a value it returns is the exact floor root, whatever the reserves.
* `geometricMean_eq`: it always returns one for reserves below `2^127`. The 32 corrections it allows
  are more than enough: the Newton step is at most 19 units too high.
-/

namespace Dusk

/-- The bits dropped from the two reserves. Each keeps 64 bits, one of them 63 when the total would be
odd. -/
def meanShifts (x y : ℕ) : ℕ × ℕ :=
  let a := 128 - leadingZeros 128 x - 64
  let b := 128 - leadingZeros 128 y - 64
  if (a + b) % 2 = 1 then if 0 < a then (a + 1, b) else (a, b + 1) else (a, b)

/-- The corrections: down while the square is above the product, up while the next one still fits. -/
def meanLoop (x y : ℕ) : ℕ → ℕ → Res ℕ
  | 0, _ => .err
  | fuel + 1, c =>
    ratioLte c x y c >>= fun low =>
    if low = false then csub c 1 >>= meanLoop x y fuel
    else
      cadd 128 c 1 >>= fun next =>
      ratioLte next x y next >>= fun high => if high = true then meanLoop x y fuel next else .ok c

/-- `geometric_mean_floor`. -/
def geometricMean (x y : ℕ) : Res ℕ :=
  if x * y < 2 ^ 128 then isqrt (x * y)
  else
    let s := meanShifts x y
    cmul 128 (x / 2 ^ s.1) (y / 2 ^ s.2) >>= fun top =>
    isqrt top >>= fun root =>
    let seed := shl 128 root ((s.1 + s.2) / 2)
    require (0 < seed) >>= fun _ =>
    mulDiv x y seed >>= fun other =>
    require (seed ≤ other) >>= fun _ =>
    cadd 128 seed ((other - seed) / 2) >>= meanLoop x y 32

/-! ## The corrections -/

theorem meanLoop_exact {x y : ℕ} (hx : 0 < x) : ∀ {fuel c out : ℕ}, 0 < c →
    meanLoop x y fuel c = .ok out → out = Nat.sqrt (x * y) := by
  intro fuel
  induction fuel with
  | zero => intro c out _ h; exact absurd h (by simp [meanLoop])
  | succ fuel ih =>
    intro c out hc h
    unfold meanLoop at h
    rw [ratioLte_eq hx hc, Res.ok_bind] at h
    by_cases h1 : c * c ≤ y * x
    · rw [ite_eq_right (by simp [h1])] at h
      obtain ⟨next, h2, h3⟩ := Res.bind_eq_ok.1 h
      have h4 : next = c + 1 := by
        unfold cadd at h2
        split at h2
        · exact (Res.ok.inj h2).symm
        · exact absurd h2 (by simp)
      subst h4
      rw [ratioLte_eq hx (Nat.succ_pos _), Res.ok_bind] at h3
      by_cases h5 : (c + 1) * (c + 1) ≤ y * x
      · rw [ite_eq_left (by simp [h5])] at h3
        exact ih (Nat.succ_pos _) h3
      · rw [ite_eq_right (by simp [h5])] at h3
        rw [← Res.ok.inj h3, Nat.mul_comm x]
        exact Nat.eq_sqrt.2 ⟨h1, not_le.1 h5⟩
    · rw [ite_eq_left (by simp [h1])] at h
      obtain ⟨next, h2, h3⟩ := Res.bind_eq_ok.1 h
      have h4 : next = c - 1 := by
        unfold csub at h2
        split at h2
        · exact (Res.ok.inj h2).symm
        · exact absurd h2 (by simp)
      subst h4
      rcases Nat.eq_zero_or_pos (c - 1) with h6 | h6
      · -- One is never too large, so `c = 1` was not corrected.
        have h7 : c = 1 := by omega
        subst h7
        have h8 : y * x = 0 := by omega
        rw [h6] at h3
        cases fuel with
        | zero => exact absurd h3 (by simp [meanLoop])
        | succ fuel =>
          unfold meanLoop ratioLte at h3
          simp [require] at h3
      · exact ih h6 h3

theorem meanLoop_eq {x y : ℕ} (hx : 0 < x) (hr : 0 < Nat.sqrt (x * y)) : ∀ {fuel c : ℕ},
    Nat.sqrt (x * y) ≤ c → c < Nat.sqrt (x * y) + fuel → c + 1 < 2 ^ 128 →
      meanLoop x y fuel c = .ok (Nat.sqrt (x * y)) := by
  intro fuel
  induction fuel with
  | zero => intro c h1 h2; omega
  | succ fuel ih =>
    intro c h1 h2 h3
    have hc : 0 < c := lt_of_lt_of_le hr h1
    unfold meanLoop
    rw [ratioLte_eq hx hc, Res.ok_bind]
    rcases Nat.eq_or_lt_of_le h1 with h4 | h4
    · have h5 : c * c ≤ y * x := by rw [← h4, Nat.mul_comm y]; exact Nat.sqrt_le _
      have h6 : ¬ (c + 1) * (c + 1) ≤ y * x := by
        rw [← h4, Nat.mul_comm y]; exact not_le.2 (Nat.lt_succ_sqrt _)
      rw [ite_eq_right (by simp [h5])]
      unfold cadd
      rw [ite_eq_left h3, Res.ok_bind, ratioLte_eq hx (Nat.succ_pos _), Res.ok_bind,
        ite_eq_right (by simp [h6]), h4]
    · have h5 : ¬ c * c ≤ y * x := by
        rw [Nat.mul_comm y, not_le]; exact Nat.sqrt_lt.1 h4
      rw [ite_eq_left (by simp [h5])]
      unfold csub
      rw [ite_eq_left (by omega), Res.ok_bind]
      exact ih (by omega) (by omega) (by omega)

/-! ## The seed -/

/-- The leading bits of a number that was shifted. -/
theorem top_bounds {x a n : ℕ} (hn : Nat.size x = 64 + n) (ha : a = n ∨ a = n + 1) :
    2 ^ 62 ≤ x / 2 ^ a ∧ x / 2 ^ a < 2 ^ 64 := by
  have h1 : 2 ^ (63 + n) ≤ x := Nat.lt_size.1 (by omega)
  have h2 : x < 2 ^ (64 + n) := by rw [← hn]; exact Nat.lt_size_self x
  constructor
  · rw [Nat.le_div_iff_mul_le (by positivity), ← pow_add]
    exact (Nat.pow_le_pow_right (by norm_num) (by omega)).trans h1
  · rw [Nat.div_lt_iff_lt_mul (by positivity), ← pow_add]
    exact h2.trans_le (Nat.pow_le_pow_right (by norm_num) (by omega))

/-- Two factors that are at most four times apart lose little when both are cut. -/
theorem both_cut {X Y : ℕ} (h1 : X ≤ 4 * Y) (h2 : Y ≤ 4 * X) :
    (X + 1) * (Y + 1) ≤ (Nat.sqrt (X * Y) + 3) ^ 2 := by
  have h3 := Nat.lt_succ_sqrt (X * Y)
  generalize Nat.sqrt (X * Y) = k at *
  have h3' : X * Y < (k + 1) * (k + 1) := h3
  have h4 : 2 * (X + Y) < 5 * (k + 1) := by
    refine lt_of_pow_lt_pow_left₀ 2 (Nat.zero_le _) ?_
    zify at h1 h2 h3' ⊢
    nlinarith [mul_nonneg (sub_nonneg.2 h1) (sub_nonneg.2 h2)]
  nlinarith

/-- The same when only the first one is cut. -/
theorem one_cut {X Y : ℕ} (h2 : Y ≤ 4 * X) : (X + 1) * Y ≤ (Nat.sqrt (X * Y) + 3) ^ 2 := by
  have h3 := Nat.lt_succ_sqrt (X * Y)
  generalize Nat.sqrt (X * Y) = k at *
  have h3' : X * Y < (k + 1) * (k + 1) := h3
  have h4 : Y < 2 * (k + 1) := by
    refine lt_of_pow_lt_pow_left₀ 2 (Nat.zero_le _) ?_
    nlinarith [Nat.mul_le_mul_right Y h2]
  nlinarith

/-- One Newton step from a seed `k * E` that is at most `3 * E` below the root. -/
theorem newton_near {n k E : ℕ} (hk : 0 < k) (hE : 0 < E) (hkE : E ≤ 4 * k) (h1 : (k * E) ^ 2 ≤ n)
    (h2 : n < ((k + 3) * E) ^ 2) :
    k * E ≤ Nat.sqrt n ∧ k * E ≤ n / (k * E) ∧ n / (k * E) ≤ Nat.sqrt n + 3 * E + 37 ∧
      Nat.sqrt n ≤ k * E + (n / (k * E) - k * E) / 2 ∧
      k * E + (n / (k * E) - k * E) / 2 ≤ Nat.sqrt n + 19 := by
  have hs : 0 < k * E := Nat.mul_pos hk hE
  have h3 : k * E ≤ Nat.sqrt n := Nat.le_sqrt'.2 h1
  have h4 : Nat.sqrt n < (k + 3) * E := Nat.sqrt_lt'.2 h2
  have h5 : k * E ≤ n / (k * E) := by rw [Nat.le_div_iff_mul_le hs]; nlinarith
  have h6 := sqrt_le_newton (value := n) hs
  have h7 : n < (Nat.sqrt n + 1) * (Nat.sqrt n + 1) := Nat.lt_succ_sqrt n
  -- With `d` the distance from the seed to one above the root, `d ^ 2 ≤ 36 * k * E`.
  obtain ⟨d, hd⟩ : ∃ d, Nat.sqrt n + 1 = k * E + d := ⟨Nat.sqrt n + 1 - k * E, by omega⟩
  have h8 : d ≤ 3 * E := by nlinarith
  have h9 : d * d ≤ 36 * (k * E) := by
    calc d * d ≤ (3 * E) * (3 * E) := Nat.mul_le_mul h8 h8
      _ = 9 * E * E := by ring
      _ ≤ 9 * E * (4 * k) := Nat.mul_le_mul_left _ hkE
      _ = _ := by ring
  have h10 : n / (k * E) ≤ k * E + 2 * d + 36 := by
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hs]
    rw [hd] at h7
    nlinarith
  generalize n / (k * E) = q at *
  generalize k * E = s at *
  refine ⟨h3, h5, by omega, by omega, by omega⟩

theorem leading_eq {x : ℕ} (h : x < 2 ^ 128) : 128 - leadingZeros 128 x = Nat.size x := by
  have := Nat.size_le.2 h
  unfold leadingZeros; omega

theorem lt_cut (x a : ℕ) : x < (x / 2 ^ a + 1) * 2 ^ a := by
  have h1 := Nat.div_add_mod' x (2 ^ a)
  have h2 := Nat.mod_lt x (show 0 < 2 ^ a by positivity)
  rw [Nat.add_mul]; omega

/-- The seed is below the root, by less than three units of its last place. `u` and `v` are the
cut factors rounded up. -/
theorem seed_from {x y a b e u v : ℕ} (he : a + b = 2 * e) (hu : x < u * 2 ^ a) (hv : y ≤ v * 2 ^ b)
    (h0 : 0 < v) (h : u * v ≤ (Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) + 3) ^ 2) :
    (Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) * 2 ^ e) ^ 2 ≤ x * y ∧
      x * y < ((Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) + 3) * 2 ^ e) ^ 2 := by
  have h1 : (2 ^ e) ^ 2 = 2 ^ a * 2 ^ b := by rw [← pow_mul, ← pow_add, he, Nat.mul_comm]
  have h2 := Nat.sqrt_le' (x / 2 ^ a * (y / 2 ^ b))
  constructor
  · rw [mul_pow, h1]
    calc Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) ^ 2 * (2 ^ a * 2 ^ b)
        ≤ x / 2 ^ a * (y / 2 ^ b) * (2 ^ a * 2 ^ b) := Nat.mul_le_mul_right _ h2
      _ = (x / 2 ^ a * 2 ^ a) * (y / 2 ^ b * 2 ^ b) := by ring
      _ ≤ x * y := Nat.mul_le_mul (Nat.div_mul_le_self _ _) (Nat.div_mul_le_self _ _)
  · rw [mul_pow, h1]
    calc x * y ≤ x * (v * 2 ^ b) := Nat.mul_le_mul_left _ hv
      _ < u * 2 ^ a * (v * 2 ^ b) := Nat.mul_lt_mul_of_pos_right hu (by positivity)
      _ = u * v * (2 ^ a * 2 ^ b) := by ring
      _ ≤ _ := Nat.mul_le_mul_right _ h

/-- What the seed is built from, in the wide case. -/
theorem seed_spec {x y : ℕ} (hx : x < 2 ^ 128) (hy : y < 2 ^ 128) (h : 2 ^ 128 ≤ x * y) :
    ∃ a b e : ℕ, meanShifts x y = (a, b) ∧ (a + b) / 2 = e ∧ x / 2 ^ a < 2 ^ 64 ∧ y / 2 ^ b < 2 ^ 64 ∧
      0 < Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) ∧ 2 ^ e ≤ 4 * Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) ∧ e ≤ 64 ∧
      (Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) * 2 ^ e) ^ 2 ≤ x * y ∧
      x * y < ((Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) + 3) * 2 ^ e) ^ 2 := by
  have hsx := Nat.size_le.2 hx
  have hsy := Nat.size_le.2 hy
  have hx0 : 0 < x := Nat.pos_of_ne_zero fun h0 => by simp [h0] at h
  have hy0 : 0 < y := Nat.pos_of_ne_zero fun h0 => by simp [h0] at h
  have hshift : meanShifts x y =
      (if (Nat.size x - 64 + (Nat.size y - 64)) % 2 = 1 then
        if 0 < Nat.size x - 64 then (Nat.size x - 64 + 1, Nat.size y - 64)
        else (Nat.size x - 64, Nat.size y - 64 + 1)
      else (Nat.size x - 64, Nat.size y - 64)) := by
    unfold meanShifts
    rw [leading_eq hx, leading_eq hy]
  -- One reserve needs more than 64 bits.
  have hwide : 64 < Nat.size x ∨ 64 < Nat.size y := by
    by_contra hc
    have h1 : x < 2 ^ 64 := Nat.size_le.1 (by omega)
    have h2 : y < 2 ^ 64 := Nat.size_le.1 (by omega)
    have h3 : x * y < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' h1 h2
    rw [← pow_add] at h3
    exact absurd h (not_le.2 h3)
  generalize hm : Nat.size x - 64 = m at *
  generalize hn : Nat.size y - 64 = n at *
  have h62 : (2 : ℕ) ^ 62 = 4611686018427387904 := by norm_num
  have h64 := p64
  rcases Nat.eq_zero_or_pos m with hm0 | hm0
  · -- Only `y` is cut.
    subst hm0
    have hn0 : 0 < n := by omega
    have hx64 : x < 2 ^ 64 := Nat.size_le.1 (by omega)
    obtain ⟨b, e, hb, hbe, hs⟩ : ∃ b e, (b = n ∨ b = n + 1) ∧ b = 2 * e ∧ meanShifts x y = (0, b) := by
      rw [hshift]
      by_cases ho : (0 + n) % 2 = 1
      · exact ⟨n + 1, (n + 1) / 2, Or.inr rfl, by omega, by rw [ite_eq_left ho]; simp⟩
      · exact ⟨n, n / 2, Or.inl rfl, by omega, by rw [ite_eq_right ho]⟩
    obtain ⟨h1, h2⟩ := top_bounds (x := y) (a := b) (by omega) hb
    refine ⟨0, b, e, hs, by omega, ?_⟩
    have hcut := one_cut (X := y / 2 ^ b) (Y := x) (by omega)
    have hroot : 2 ^ 31 ≤ Nat.sqrt (y / 2 ^ b * x) := by
      rw [Nat.le_sqrt']
      calc (2 ^ 31) ^ 2 = 2 ^ 62 * 1 := by norm_num
        _ ≤ _ := Nat.mul_le_mul h1 hx0
    have hpow : 2 ^ e ≤ 2 ^ 32 := Nat.pow_le_pow_right (by norm_num) (by omega)
    have hfrom := seed_from (x := y) (y := x) (a := b) (b := 0) (e := e) (by omega) (lt_cut y b)
      (v := x) (by simp) hx0 (by simpa using hcut)
    simp only [pow_zero, Nat.div_one] at hfrom ⊢
    rw [Nat.mul_comm y x, Nat.mul_comm (y / 2 ^ b) x] at hfrom
    rw [Nat.mul_comm (y / 2 ^ b) x] at hroot
    have h31 : (2 : ℕ) ^ 31 = 2147483648 := by norm_num
    have h32 := p32
    exact ⟨hx64, h2, by omega, by omega, by omega, hfrom.1, hfrom.2⟩
  · rcases Nat.eq_zero_or_pos n with hn0 | hn0
    · -- Only `x` is cut.
      subst hn0
      have hy64 : y < 2 ^ 64 := Nat.size_le.1 (by omega)
      obtain ⟨a, e, ha, hae, hs⟩ : ∃ a e, (a = m ∨ a = m + 1) ∧ a = 2 * e ∧ meanShifts x y = (a, 0) := by
        rw [hshift]
        by_cases ho : (m + 0) % 2 = 1
        · exact ⟨m + 1, (m + 1) / 2, Or.inr rfl, by omega, by rw [ite_eq_left ho, ite_eq_left hm0]⟩
        · exact ⟨m, m / 2, Or.inl rfl, by omega, by rw [ite_eq_right ho]⟩
      obtain ⟨h1, h2⟩ := top_bounds (x := x) (a := a) (by omega) ha
      refine ⟨a, 0, e, hs, by omega, ?_⟩
      have hcut := one_cut (X := x / 2 ^ a) (Y := y) (by omega)
      have hroot : 2 ^ 31 ≤ Nat.sqrt (x / 2 ^ a * y) := by
        rw [Nat.le_sqrt']
        calc (2 ^ 31) ^ 2 = 2 ^ 62 * 1 := by norm_num
          _ ≤ _ := Nat.mul_le_mul h1 hy0
      have hpow : 2 ^ e ≤ 2 ^ 32 := Nat.pow_le_pow_right (by norm_num) (by omega)
      have hfrom := seed_from (x := x) (y := y) (a := a) (b := 0) (e := e) (by omega) (lt_cut x a)
        (v := y) (by simp) hy0 (by simpa using hcut)
      simp only [pow_zero, Nat.div_one] at hfrom ⊢
      have h31 : (2 : ℕ) ^ 31 = 2147483648 := by norm_num
      have h32 := p32
      exact ⟨h2, hy64, by omega, by omega, by omega, hfrom.1, hfrom.2⟩
    · -- Both are cut.
      obtain ⟨a, e, ha, hab, hs⟩ :
          ∃ a e, (a = m ∨ a = m + 1) ∧ a + n = 2 * e ∧ meanShifts x y = (a, n) := by
        rw [hshift]
        by_cases ho : (m + n) % 2 = 1
        · exact ⟨m + 1, (m + n + 1) / 2, Or.inr rfl, by omega, by rw [ite_eq_left ho, ite_eq_left hm0]⟩
        · exact ⟨m, (m + n) / 2, Or.inl rfl, by omega, by rw [ite_eq_right ho]⟩
      obtain ⟨h1, h2⟩ := top_bounds (x := x) (a := a) (by omega) ha
      obtain ⟨h3, h4⟩ := top_bounds (x := y) (a := n) (by omega) (Or.inl rfl)
      refine ⟨a, n, e, hs, by omega, h2, h4, ?_⟩
      have hcut := both_cut (X := x / 2 ^ a) (Y := y / 2 ^ n) (by omega) (by omega)
      have hroot : 2 ^ 62 ≤ Nat.sqrt (x / 2 ^ a * (y / 2 ^ n)) := by
        rw [Nat.le_sqrt]; exact Nat.mul_le_mul h1 h3
      have hle : e ≤ 64 := by omega
      have hpow : 2 ^ e ≤ 2 ^ 64 := Nat.pow_le_pow_right (by norm_num) hle
      have hfrom := seed_from (x := x) (y := y) (a := a) (b := n) (e := e) hab (lt_cut x a)
        (v := y / 2 ^ n + 1) (lt_cut y n).le (Nat.succ_pos _) hcut
      exact ⟨by omega, by omega, hle, hfrom.1, hfrom.2⟩

/-! ## The function -/

/-- **A returned value is the exact floor root of the product**, whatever the reserves. -/
theorem geometricMean_exact {x y out : ℕ} (h : geometricMean x y = .ok out) : out = Nat.sqrt (x * y) := by
  unfold geometricMean at h
  split at h
  · rename_i h1
    rw [isqrt_eq h1] at h
    exact (Res.ok.inj h).symm
  · rename_i h1
    have hx0 : 0 < x := Nat.pos_of_ne_zero fun h0 => by simp [h0] at h1
    dsimp only at h
    obtain ⟨_, _, h⟩ := Res.bind_eq_ok.1 h
    obtain ⟨_, _, h⟩ := Res.bind_eq_ok.1 h
    obtain ⟨_, h2, h⟩ := Res.bind_eq_ok.1 h
    obtain ⟨_, _, h⟩ := Res.bind_eq_ok.1 h
    obtain ⟨_, _, h⟩ := Res.bind_eq_ok.1 h
    obtain ⟨c, h3, h⟩ := Res.bind_eq_ok.1 h
    have h4 := (cadd_eq_ok.1 h3).2
    exact meanLoop_exact hx0 (by have := require_eq_ok.1 h2; omega) h

/-- **`geometric_mean_floor` returns the floor root** for all reserves below `2^127`. -/
theorem geometricMean_eq {x y : ℕ} (hx : x < 2 ^ 127) (hy : y < 2 ^ 127) :
    geometricMean x y = .ok (Nat.sqrt (x * y)) := by
  have h127 : (2 : ℕ) ^ 128 = 2 * 2 ^ 127 := by norm_num
  have h71 : (2 : ℕ) ^ 127 = 2 ^ 56 * 2 ^ 71 := by norm_num
  have hx' : x < 2 ^ 128 := by omega
  have hy' : y < 2 ^ 128 := by omega
  unfold geometricMean
  split
  · rename_i h1; exact isqrt_eq h1
  rename_i h1
  have hx0 : 0 < x := Nat.pos_of_ne_zero fun h0 => by simp [h0] at h1
  obtain ⟨a, b, e, hs, he, h2, h3, h4, h5, h6, h7, h8⟩ := seed_spec hx' hy' (not_lt.1 h1)
  rw [hs]
  dsimp only
  rw [he]
  have hprod : x / 2 ^ a * (y / 2 ^ b) < 2 ^ 128 := by
    calc x / 2 ^ a * (y / 2 ^ b) < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul'' h2 h3
      _ = _ := by norm_num
  rw [cmul_ok hprod, Res.ok_bind, isqrt_eq hprod, Res.ok_bind]
  generalize Nat.sqrt (x / 2 ^ a * (y / 2 ^ b)) = k at *
  have hE : 0 < 2 ^ e := by positivity
  obtain ⟨n1, n2, n3, n4, n5⟩ := newton_near h4 hE h5 h7 h8
  have hroot : Nat.sqrt (x * y) < 2 ^ 127 := by
    rw [Nat.sqrt_lt]; exact Nat.mul_lt_mul'' hx hy
  have hseed : 0 < k * 2 ^ e := Nat.mul_pos h4 hE
  have hE' : 2 ^ e ≤ 2 ^ 64 := Nat.pow_le_pow_right (by norm_num) h6
  have h64 : (2 : ℕ) ^ 64 < 2 ^ 71 := by norm_num
  have h40 : (100 : ℕ) < 2 ^ 71 := by norm_num
  rw [shl_of_lt (by omega), require_of hseed, Res.ok_bind, mulDiv_eq hy' hseed (by omega), ite_eq_left (by omega),
    Res.ok_bind, require_of n2, Res.ok_bind, cadd_ok (by omega), Res.ok_bind]
  exact meanLoop_eq hx0 (by omega) n4 (by omega) (by omega)

end Dusk
