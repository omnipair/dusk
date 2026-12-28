import Dusk.Curve.Native
import Mathlib.Tactic.Positivity

/-!
# Changing the shape of a live curve

An operator announces a new shape, and swaps move the curve towards it in steps.
`ConcentrationRamp::candidate` interpolates amplification and widths one by one. Between two
valid shapes that can ask for more amplification than the widths carry; it is then capped.

* `candidate_some`: every step between valid shapes is a valid shape, so a ramp can't get stuck on one it
  can't apply. The one exception has an amplification of `1 + 10^-9` and a fade.
* `candidate_between`: a step never leaves the range of the two shapes, except that the cap can
  lower the amplification or the fade.
* `steps_valid`: the same for every later step, which starts from the shape applied last.
-/

namespace Dusk

namespace Native

/-- `lerp`, `e` slots into the `d` that are left. -/
def lerp (e d a b : ℕ) : ℕ := if a ≤ b then a + (b - a) * e / d else a - (a - b) * e / d

/-- The most amplification that widths with the average inverse `w` carry above the smallest tail. -/
def carried (N tail w : ℕ) : ℕ := N * N / (N - (N - tail) * w / N)

/-- `ConcentrationRamp::candidate`; `none` when it fails its last check. -/
def candidate (e d : ℕ) (s t : Parameters) : Option Parameters :=
  if d ≤ e then some t
  else if e = 0 then some s
  else
    let a := lerp e d s.amplification t.amplification
    if a = shareScale then some ⟨a, 0, 0⟩
    else
      let core := max 1 (lerp e d s.core t.core)
      let p : Parameters := ⟨a, core, lerp e d s.fade t.fade⟩
      if p.Valid then some p
      else
        let fade := min p.fade (65535 - core)
        let most := carried shareScale (shareScale / 10000) (Parameters.averageInverse ⟨a, core, fade⟩)
        let q : Parameters := ⟨min a most, core, fade⟩
        if q.Valid then some q else none

theorem lerp_between {e d a b : ℕ} (h : e ≤ d) : min a b ≤ lerp e d a b ∧ lerp e d a b ≤ max a b := by
  have key : ∀ x : ℕ, x * e / d ≤ x := fun x =>
    Nat.div_le_of_le_mul (by rw [Nat.mul_comm d]; exact Nat.mul_le_mul_left _ h)
  unfold lerp
  split
  · have := key (b - a); generalize (b - a) * e / d = q at *; omega
  · have := key (a - b); generalize (a - b) * e / d = q at *; omega

/-! ## The cap -/

variable {N M w a : ℕ}

/-- At the capped amplification the tail keeps its minimum. -/
theorem share_le (h : a * (N - (N - M) * w / N) ≤ N * N) (ha : 0 < a) :
    (N - N * N / a) * N / w ≤ N - M := by
  have h1 : N - (N - M) * w / N ≤ N * N / a := (Nat.le_div_iff_mul_le ha).2 (by rw [Nat.mul_comm]; exact h)
  have h2 : N - N * N / a ≤ (N - M) * w / N := by
    generalize (N - M) * w / N = q at *
    generalize N * N / a = r at *
    omega
  apply Nat.div_le_of_le_mul
  calc (N - N * N / a) * N ≤ (N - M) * w / N * N := Nat.mul_le_mul_right _ h2
    _ ≤ (N - M) * w := Nat.div_mul_le_self _ _
    _ = w * (N - M) := Nat.mul_comm _ _

theorem share_pos (hN : 0 < N) (hw : 0 < w) (hwN : w ≤ N) (h : N < a) : 0 < (N - N * N / a) * N / w := by
  have h1 : N * N / a < N := Nat.div_lt_of_lt_mul (Nat.mul_lt_mul_of_pos_right h hN)
  refine Nat.div_pos (hwN.trans ?_) hw
  exact Nat.le_mul_of_pos_left _ (by omega)

/-- Two units of concentrated liquidity need an amplification two units above one. -/
theorem share_two (hN : 2 < N) (hw : 0 < w) (hwN : w ≤ N) (h : N + 1 < a) : 2 ≤ (N - N * N / a) * N / w := by
  have h1 : N * N / a < N - 1 := by
    apply Nat.div_lt_of_lt_mul
    obtain ⟨n, rfl⟩ : ∃ n, N = n + 3 := ⟨N - 3, by omega⟩
    calc (n + 3) * (n + 3) < (n + 3 + 2) * (n + 3 - 1) := by
          rw [show n + 3 - 1 = n + 2 by omega]; nlinarith
      _ ≤ a * (n + 3 - 1) := Nat.mul_le_mul_right _ (by omega)
  rw [Nat.le_div_iff_mul_le hw]
  exact Nat.mul_le_mul (by omega) hwN

/-- The widths of a valid shape carry some amplification. -/
theorem lt_carried (hN : 100 ≤ N) (hM0 : 0 < M) (hM : 4 * M ≤ N) (hw : 2 * N ≤ 6 * w + 12) (hwN : w ≤ N) :
    N + 1 < carried N M w ∧ 0 < N - (N - M) * w / N := by
  have hN0 : 0 < N := by omega
  have h1 : N ≤ 5 * ((N - M) * w / N) := by
    have h2 : N * N ≤ 4 * ((N - M) * w) + 6 * N := by
      have h3 : 3 * N ≤ 4 * (N - M) := by omega
      generalize N - M = k at *
      nlinarith [Nat.mul_le_mul h3 hw]
    have h4 := Nat.lt_div_mul_add (a := (N - M) * w) hN0
    generalize (N - M) * w / N = q at *
    have h5 : N * N ≤ (4 * q + 10) * N := by
      calc N * N ≤ 4 * ((N - M) * w) + 6 * N := h2
        _ ≤ 4 * (q * N + N) + 6 * N := by omega
        _ = _ := by ring
    have h6 := Nat.le_of_mul_le_mul_right h5 hN0
    omega
  have h2 : (N - M) * w / N ≤ N - M := by
    apply Nat.div_le_of_le_mul
    rw [Nat.mul_comm]
    exact Nat.mul_le_mul_right _ hwN
  unfold carried
  generalize (N - M) * w / N = q at *
  have h3 : 0 < N - q := by omega
  refine ⟨?_, h3⟩
  rw [Nat.lt_iff_add_one_le, Nat.le_div_iff_mul_le h3]
  have h4 : 5 * (N - q) ≤ 4 * N := by omega
  generalize N - q = m at *
  nlinarith [Nat.mul_le_mul_left (N + 2) h4]

/-! ## The widths -/

/-- The square root of one plus a width, between one and three. -/
theorem width_bounds {N bps : ℕ} (h : bps < 2 ^ 16) :
    N ≤ Nat.sqrt ((N + N * bps / 10000) * N) ∧ Nat.sqrt ((N + N * bps / 10000) * N) ≤ 3 * N := by
  constructor
  · rw [Nat.le_sqrt]
    exact Nat.mul_le_mul_right _ (Nat.le_add_right _ _)
  · rw [← Nat.sqrt_eq (3 * N)]
    apply Nat.sqrt_le_sqrt
    have h1 : N * bps / 10000 ≤ 8 * N := by
      apply Nat.div_le_of_le_mul
      calc N * bps ≤ N * 80000 := Nat.mul_le_mul_left _ (by omega)
        _ = _ := by ring
    calc (N + N * bps / 10000) * N ≤ (9 * N) * N := Nat.mul_le_mul_right _ (by omega)
      _ = 3 * N * (3 * N) := by ring

/-- Its inverse, in the same units. -/
theorem inverse_bounds {N s : ℕ} (hN : 0 < N) (h1 : N ≤ s) (h2 : s ≤ 3 * N) :
    N ≤ 3 * (N * N / s) + 3 ∧ N * N / s ≤ N := by
  have hs : 0 < s := by omega
  constructor
  · have h3 := Nat.lt_div_mul_add (a := N * N) hs
    generalize N * N / s = q at *
    have h4 : N * N < (3 * q + 3) * N := by
      calc N * N < q * s + s := h3
        _ = (q + 1) * s := by ring
        _ ≤ (q + 1) * (3 * N) := Nat.mul_le_mul_left _ h2
        _ = _ := by ring
    exact (Nat.lt_of_mul_lt_mul_right h4).le
  · exact Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ h1)

theorem averageInverse_bounds {p : Parameters} (h : p.core + p.fade < 2 ^ 16) :
    2 * shareScale ≤ 6 * p.averageInverse + 12 ∧ p.averageInverse ≤ shareScale := by
  have hN : 0 < shareScale := by norm_num [shareScale]
  obtain ⟨a1, a2⟩ := width_bounds (N := shareScale) (bps := p.core) (by omega)
  obtain ⟨b1, b2⟩ := width_bounds (N := shareScale) h
  obtain ⟨c1, c2⟩ := inverse_bounds hN a1 a2
  obtain ⟨d1, d2⟩ := inverse_bounds hN b1 b2
  unfold Parameters.averageInverse
  change shareScale ≤ 3 * (shareScale * shareScale / p.coreWidth) + 3 at c1
  change shareScale * shareScale / p.coreWidth ≤ shareScale at c2
  change shareScale ≤ 3 * (shareScale * shareScale / p.outerWidth) + 3 at d1
  change shareScale * shareScale / p.outerWidth ≤ shareScale at d2
  generalize shareScale * shareScale / p.coreWidth = x at *
  generalize shareScale * shareScale / p.outerWidth = y at *
  split <;> omega

/-! ## Every step is a valid shape -/

/-- Raising the widths' own cap makes any shape with a positive core valid. -/
theorem capped_valid {a core fade : ℕ} (hc : 0 < core) (hf : core + fade < 2 ^ 16) (ha : shareScale < a)
    (hex : a ≠ shareScale + 1 ∨ fade = 0) :
    (Parameters.mk (min a (carried shareScale (shareScale / 10000)
      (Parameters.averageInverse ⟨a, core, fade⟩))) core fade).Valid := by
  obtain ⟨w1, w2⟩ := averageInverse_bounds (p := ⟨a, core, fade⟩) hf
  have e : Parameters.averageInverse ⟨min a (carried shareScale (shareScale / 10000)
      (Parameters.averageInverse ⟨a, core, fade⟩)), core, fade⟩ = Parameters.averageInverse ⟨a, core, fade⟩ := rfl
  have hN : 100 ≤ shareScale := by norm_num [shareScale]
  have hM0 : 0 < shareScale / 10000 := by norm_num [shareScale]
  have hM : 4 * (shareScale / 10000) ≤ shareScale := by norm_num [shareScale]
  unfold Parameters.Valid Parameters.share
  rw [e]
  dsimp only
  generalize Parameters.averageInverse ⟨a, core, fade⟩ = w at *
  generalize shareScale / 10000 = M at *
  generalize shareScale = N at *
  obtain ⟨c1, c2⟩ := lt_carried hN hM0 hM w1 w2
  have hw : 0 < w := by omega
  have hcap : min a (carried N M w) * (N - (N - M) * w / N) ≤ N * N :=
    (Nat.mul_le_mul_right _ (min_le_right _ _)).trans (Nat.div_mul_le_self _ _)
  have hgt : N < min a (carried N M w) := lt_min ha (by omega)
  have hne : min a (carried N M w) ≠ N := hgt.ne'
  have hle := share_le hcap (by omega)
  have hpos := share_pos (by omega) hw w2 hgt
  have htwo : 0 < fade → 2 ≤ (N - N * N / min a (carried N M w)) * N / w := fun h0 =>
    share_two (by omega) hw w2 (lt_min (by omega) c1)
  generalize min a (carried N M w) = a' at *
  rw [ite_eq_right hne, ite_eq_right hne]
  refine ⟨hgt, hc, hf, ?_, hpos, htwo⟩
  generalize (N - N * N / a') * N / w = c at *
  omega

theorem Valid.widths {p : Parameters} (h : p.Valid) : p.core + p.fade < 2 ^ 16 ∧ shareScale ≤ p.amplification := by
  unfold Parameters.Valid at h
  split at h
  · rename_i h0; exact ⟨by omega, h0.ge⟩
  · exact ⟨h.2.2.1, h.1.le⟩

/-- **Every step of a ramp between valid shapes is a valid shape.** The exception is an amplification of one
part in `10^9` above one, with a fade. -/
theorem candidate_some {e d : ℕ} {s t : Parameters} (hs : s.Valid) (ht : t.Valid) :
    (∃ q, candidate e d s t = some q ∧ q.Valid) ∨
      (lerp e d s.amplification t.amplification = shareScale + 1 ∧ lerp e d s.fade t.fade ≠ 0) := by
  unfold candidate
  split
  · exact Or.inl ⟨_, rfl, ht⟩
  split
  · exact Or.inl ⟨_, rfl, hs⟩
  rename_i hd _
  have hle : e ≤ d := by omega
  obtain ⟨s1, s2⟩ := Valid.widths hs
  obtain ⟨t1, t2⟩ := Valid.widths ht
  obtain ⟨a1, -⟩ := lerp_between (a := s.amplification) (b := t.amplification) hle
  obtain ⟨-, c2⟩ := lerp_between (a := s.core) (b := t.core) hle
  dsimp only
  generalize lerp e d s.amplification t.amplification = a at *
  generalize lerp e d s.core t.core = c at *
  generalize lerp e d s.fade t.fade = f at *
  split
  · rename_i h
    refine Or.inl ⟨_, rfl, ?_⟩
    unfold Parameters.Valid
    dsimp only
    rw [ite_eq_left h]
    exact ⟨rfl, rfl⟩
  rename_i hne
  split
  · rename_i h; exact Or.inl ⟨_, rfl, h⟩
  by_cases hex : a = shareScale + 1 ∧ f ≠ 0
  · exact Or.inr hex
  · left
    have hcore : max 1 c ≤ 65535 := by omega
    have h := capped_valid (a := a) (core := max 1 c) (fade := min f (65535 - max 1 c)) (by omega) (by omega)
      (by omega) (by omega)
    rw [ite_eq_left h]
    exact ⟨_, rfl, h⟩

/-- A step stays between the two shapes, or below them where the cap applies. -/
theorem candidate_between {e d : ℕ} {s t q : Parameters} (h : candidate e d s t = some q) :
    q.amplification ≤ max s.amplification t.amplification ∧ q.core ≤ max s.core (max t.core 1) ∧
      q.fade ≤ max s.fade t.fade := by
  unfold candidate at h
  split at h
  · obtain rfl := Option.some.inj h; omega
  split at h
  · obtain rfl := Option.some.inj h; omega
  rename_i hd _
  have hle : e ≤ d := by omega
  have a2 := (lerp_between (a := s.amplification) (b := t.amplification) hle).2
  have c2 := (lerp_between (a := s.core) (b := t.core) hle).2
  have f2 := (lerp_between (a := s.fade) (b := t.fade) hle).2
  dsimp only at h
  generalize lerp e d s.amplification t.amplification = a at *
  generalize lerp e d s.core t.core = c at *
  generalize lerp e d s.fade t.fade = f at *
  split at h
  · obtain rfl := Option.some.inj h; dsimp only; omega
  split at h
  · obtain rfl := Option.some.inj h; dsimp only; omega
  split at h
  · obtain rfl := Option.some.inj h; dsimp only; omega
  · cases h

/-- A ramp in steps: each entry is the time since the last applied step, and the shape that is applied last is
where the next step starts. A step that fails leaves the shape and the schedule as they are. -/
def steps (t : Parameters) : ℕ → Parameters → List ℕ → ℕ × Parameters
  | left, s, [] => (left, s)
  | left, s, e :: es =>
    match candidate e left s t with
    | some q => steps t (left - e) q es
    | none => steps t left s es

/-- **At any time during a ramp the live shape is valid.** -/
theorem steps_valid {t : Parameters} (ht : t.Valid) : ∀ (es : List ℕ) (left : ℕ) {s : Parameters}, s.Valid →
    (steps t left s es).2.Valid := by
  intro es
  induction es with
  | nil => intro left s hs; exact hs
  | cons e es ih =>
    intro left s hs
    have key : ∀ q, candidate e left s t = some q → q.Valid := by
      intro q h
      unfold candidate at h
      split at h
      · obtain rfl := Option.some.inj h; exact ht
      split at h
      · obtain rfl := Option.some.inj h; exact hs
      dsimp only at h
      split at h
      · rename_i h0
        obtain rfl := Option.some.inj h
        unfold Parameters.Valid
        dsimp only
        rw [ite_eq_left h0]
        exact ⟨rfl, rfl⟩
      split at h
      · rename_i h0; obtain rfl := Option.some.inj h; exact h0
      split at h
      · rename_i h0; obtain rfl := Option.some.inj h; exact h0
      · cases h
    unfold steps
    cases h : candidate e left s t with
    | none => exact ih _ hs
    | some q => exact ih _ (key q h)

/-- The last step reaches the announced shape. -/
theorem steps_end {t s : Parameters} {e left : ℕ} (h : left ≤ e) : (steps t left s [e]).2 = t := by
  unfold steps candidate
  rw [ite_eq_left h]
  rfl

end Native

end Dusk
