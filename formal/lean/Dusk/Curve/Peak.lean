import Dusk.Curve.Recenter

/-!
# What the amplification setting means

`liquidity_shares_nad` in `transitions/amm/curve.rs` takes an amplification and one or two widths, and derives
how much of a pool's liquidity goes into the layers. The setting is documented as the depth at the center,
relative to a constant product pool with the same reserves.

* `share_near`: the derived share is right up to three billionths.
* `peak_amplification`: so is the depth of the curve the program builds, whatever its center. At the highest
  amplification a market can have, 2,000, that is an error of at most six millionths of the setting.
-/

namespace Dusk

namespace Layer

/-- What a layer is worth at its own center. -/
theorem value_center {L s w : ℚ} (hs : 0 < s) (hw : 1 < w) :
    (around L s w).value s = 2 * s * (L * (1 - 1 / w)) := by
  have h0 : 0 < w := by linarith
  rw [value_inside ((div_le_iff₀ h0).2 (le_mul_of_one_le_right hs.le hw.le)) (le_mul_of_one_le_right hs.le hw.le) hs]
  field_simp
  ring

end Layer

namespace Native

variable {p : Parameters} {center : ℕ}

/-- The mean of the inverse widths, before rounding. -/
def Parameters.inverse (p : Parameters) : ℚ :=
  if p.fade = 0 then (shareScale : ℚ) / p.coreWidth
  else ((shareScale : ℚ) / p.coreWidth + shareScale / p.outerWidth) / 2

section

variable {N W V : ℕ}

theorem inverse_floor (hN : 0 < N) (hW : 0 < W) :
    ((N * N / W : ℕ) : ℚ) / N ≤ (N : ℚ) / W ∧ (N : ℚ) / W ≤ ((N * N / W : ℕ) : ℚ) / N + 1 / N := by
  have hNq : (0 : ℚ) < N := by exact_mod_cast hN
  have hWq : (0 : ℚ) < W := by exact_mod_cast hW
  obtain ⟨h1, h2⟩ := floor_error (N * N) W hW
  have e : (N : ℚ) / W = ((N * N : ℕ) : ℚ) / W / N := by rw [Nat.cast_mul]; field_simp
  rw [e, ← add_div]
  exact ⟨div_le_div_of_nonneg_right h1 hNq.le, div_le_div_of_nonneg_right h2.le hNq.le⟩

theorem mean_floor (hN : 0 < N) (hW : 0 < W) (hV : 0 < V) :
    (((N * N / W + N * N / V) / 2 : ℕ) : ℚ) / N ≤ ((N : ℚ) / W + N / V) / 2 ∧
      ((N : ℚ) / W + N / V) / 2 ≤ (((N * N / W + N * N / V) / 2 : ℕ) : ℚ) / N + 3 / 2 / N := by
  have hNq : (0 : ℚ) < N := by exact_mod_cast hN
  obtain ⟨a1, a2⟩ := inverse_floor hN hW
  obtain ⟨b1, b2⟩ := inverse_floor hN hV
  generalize N * N / W = a at *
  generalize N * N / V = b at *
  have h1 : (((a + b) / 2 : ℕ) : ℚ) ≤ ((a : ℚ) + b) / 2 := by
    rw [le_div_iff₀ (by norm_num)]
    exact_mod_cast Nat.div_mul_le_self (a + b) 2
  have h2 : ((a : ℚ) + b) / 2 ≤ (((a + b) / 2 : ℕ) : ℚ) + 1 / 2 := by
    have : a + b ≤ 2 * ((a + b) / 2) + 1 := by omega
    have : (a : ℚ) + b ≤ 2 * (((a + b) / 2 : ℕ) : ℚ) + 1 := by exact_mod_cast this
    linarith
  have h3 := div_le_div_of_nonneg_right h1 hNq.le
  have h4 := div_le_div_of_nonneg_right h2 hNq.le
  have e1 : ((a : ℚ) + b) / 2 / N = ((a : ℚ) / N + b / N) / 2 := by ring
  have e2 : ((((a + b) / 2 : ℕ) : ℚ) + 1 / 2) / N = (((a + b) / 2 : ℕ) : ℚ) / N + 1 / 2 / N := by ring
  have e3 : (3 : ℚ) / 2 / N = 1 / N + 1 / 2 / N := by ring
  rw [e1] at h3 h4
  rw [e2] at h4
  constructor <;> linarith

/-- `σ` is the share, `I` the rounded mean of the inverse widths and `m` the exact one. -/
theorem share_floor {A I : ℕ} {m : ℚ} (hN : 0 < N) (hA : N < A) (hI : 0 < I) (hIN : I ≤ N)
    (hs : (N - N * N / A) * N / I < N) (h1 : (I : ℚ) / N ≤ m) (h2 : m ≤ (I : ℚ) / N + 3 / 2 / N) :
    |1 - (((N - N * N / A) * N / I : ℕ) : ℚ) / N * m - N / A| ≤ 3 / N := by
  have hNq : (0 : ℚ) < N := by exact_mod_cast hN
  have hAq : (0 : ℚ) < A := by exact_mod_cast hN.trans hA
  have hIq : (0 : ℚ) < I := by exact_mod_cast hI
  obtain ⟨a1, a2⟩ := inverse_floor hN (hN.trans hA)
  have hle : N * N / A ≤ N := Nat.div_le_of_le_mul (Nat.mul_le_mul_right N hA.le)
  obtain ⟨b1, b2⟩ := floor_error ((N - N * N / A) * N) I hI
  rw [Nat.cast_mul, Nat.cast_sub hle] at b1 b2
  generalize (N - N * N / A) * N / I = σ at *
  generalize N * N / A = k at *
  have hσ : (0 : ℚ) ≤ σ := Nat.cast_nonneg _
  have hσN : (σ : ℚ) / N ≤ 1 := by rw [div_le_one hNq]; exact_mod_cast hs.le
  have hσ0 : (0 : ℚ) ≤ (σ : ℚ) / N := div_nonneg hσ hNq.le
  rw [le_div_iff₀ hIq] at b1
  rw [div_lt_iff₀ hIq] at b2
  -- The product of the share and the rounded mean.
  have c1 : (σ : ℚ) / N * (I / N) ≤ 1 - k / N := by
    have e : (σ : ℚ) / N * (I / N) = σ * I / (N * N) := by field_simp
    have e' : (1 : ℚ) - k / N = ((N : ℚ) - k) * N / (N * N) := by field_simp
    rw [e, e']
    exact div_le_div_of_nonneg_right b1 (by positivity)
  have c2 : 1 - (k : ℚ) / N ≤ (σ : ℚ) / N * (I / N) + 1 / N := by
    have e : (σ : ℚ) / N * (I / N) + 1 / N = (σ * I + N) / (N * N) := by field_simp
    have e' : (1 : ℚ) - k / N = ((N : ℚ) - k) * N / (N * N) := by field_simp
    rw [e, e']
    have : (I : ℚ) ≤ N := by exact_mod_cast hIN
    exact div_le_div_of_nonneg_right (by linarith) (by positivity)
  have d1 := mul_le_mul_of_nonneg_left h1 hσ0
  have d2 := mul_le_mul_of_nonneg_left h2 hσ0
  have d3 : (σ : ℚ) / N * (3 / 2 / N) ≤ 1 * (3 / 2 / N) := mul_le_mul_of_nonneg_right hσN (by positivity)
  rw [mul_add] at d2
  have e3 : (3 : ℚ) / N = 1 / N + 1 / N + 1 / N := by ring
  have e4 : (3 : ℚ) / 2 / N = 1 / N + 1 / N / 2 := by ring
  have h0 : (0 : ℚ) < 1 / N := by positivity
  rw [abs_le]
  constructor <;> linarith

end

theorem Parameters.outerWidth_gt (hp : p.Valid) (ha : p.amplification ≠ shareScale) :
    shareScale < p.coreWidth ∧ shareScale < p.outerWidth := by
  unfold Parameters.Valid at hp
  rw [ite_eq_right ha] at hp
  exact ⟨width_gt hp.2.1, width_gt (Nat.add_pos_left hp.2.1 _)⟩

theorem Parameters.averageInverse_near (hp : p.Valid) (ha : p.amplification ≠ shareScale) :
    0 < p.averageInverse ∧ p.averageInverse ≤ shareScale ∧ (p.averageInverse : ℚ) / shareScale ≤ p.inverse ∧
      p.inverse ≤ (p.averageInverse : ℚ) / shareScale + 3 / 2 / shareScale := by
  obtain ⟨h1, h2⟩ := outerWidth_gt hp ha
  have hN : 0 < shareScale := by unfold shareScale; positivity
  have hle : ∀ {W : ℕ}, shareScale < W → shareScale * shareScale / W ≤ shareScale := fun hW =>
    Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ hW.le)
  have hpos : 0 < p.averageInverse := by
    rcases Nat.eq_zero_or_pos p.averageInverse with h | h
    · exfalso
      unfold Parameters.Valid Parameters.share at hp
      rw [ite_eq_right ha, ite_eq_right ha, h, Nat.div_zero] at hp
      exact absurd hp.2.2.2.2.1 (lt_irrefl 0)
    · exact h
  refine ⟨hpos, ?_⟩
  unfold Parameters.averageInverse Parameters.inverse
  split
  · obtain ⟨a, b⟩ := inverse_floor hN (hN.trans h1)
    refine ⟨hle h1, a, b.trans ?_⟩
    have : (1 : ℚ) / shareScale ≤ 3 / 2 / shareScale :=
      div_le_div_of_nonneg_right (by norm_num) (Nat.cast_nonneg _)
    linarith
  · obtain ⟨a, b⟩ := mean_floor hN (hN.trans h1) (hN.trans h2)
    refine ⟨?_, a, b⟩
    have a1 := hle h1
    have a2 := hle h2
    generalize shareScale * shareScale / p.coreWidth = x at *
    generalize shareScale * shareScale / p.outerWidth = y at *
    generalize shareScale = n at *
    omega

/-- What is left of a unit of liquidity after the layers took theirs is the inverse of the amplification. -/
theorem share_near (hp : p.Valid) (ha : p.amplification ≠ shareScale) :
    |1 - (p.share : ℚ) / shareScale * p.inverse - shareScale / p.amplification| ≤ 3 / shareScale := by
  obtain ⟨h1, h2, h3, h4⟩ := Parameters.averageInverse_near hp ha
  have hs := hp.share_lt ha
  have hv := hp
  unfold Parameters.Valid at hv
  rw [ite_eq_right ha] at hv
  unfold Parameters.share at hs ⊢
  rw [ite_eq_right ha] at hs ⊢
  exact share_floor (by unfold shareScale; positivity) hv.1 h1 h2 hs h3 h4

/-- A layer whose ends the program rounded, at its center. -/
theorem layerOf_center {L : ℚ} {s W : ℕ} (hW : shareScale < W) (hs : 0 < s) (h : (layerOf L s W).Proper) :
    |(layerOf L s W).value (s / sqrtScale) - 2 * (s / sqrtScale) * (L * (1 - shareScale / W))| ≤ L / sqrtScale := by
  have hS := sqrtScale_pos
  have hN := Frame.shareScale_pos
  have hW0 : 0 < W := (Nat.zero_le _).trans_lt hW
  have hw : (1 : ℚ) < W / shareScale := by rw [one_lt_div hN]; exact_mod_cast hW
  have hq : (0 : ℚ) < s / sqrtScale := div_pos (by exact_mod_cast hs) hS
  obtain ⟨a1, a2, a3, a4⟩ := layerOf_near (L := L) (s := s) hW0
  obtain ⟨b1, b2⟩ := Layer.value_near h (Layer.around_proper h.L_nonneg hq hw) rfl hq a1 a2 a3 a4
  rw [Layer.value_center hq hw, one_div_div] at b1 b2
  change _ ≤ _ + L * (1 / sqrtScale) at b1
  change _ ≤ _ + L * (1 / sqrtScale) at b2
  rw [mul_one_div] at b1 b2
  change _ ≤ 2 * (s / sqrtScale : ℚ) * (L * (1 - shareScale / W)) + _ at b1
  change 2 * (s / sqrtScale : ℚ) * (L * (1 - shareScale / W)) ≤ _ at b2
  rw [abs_le]
  constructor <;> linarith

/-- **At its center a pool has as many times the depth of a constant product pool with the same reserves as its
amplification says.** One unit of a constant product pool is worth `2 q` at the price `q²`. One unit of the
program's curve is worth that divided by the amplification, up to three billionths and the rounding of the
price bounds. -/
theorem peak_amplification (hp : p.Valid) (ha : p.amplification ≠ shareScale)
    (h0 : (p.frame center).Accepts shapeScale) :
    |(p.frame center).curve.V (root center) / (2 * root center) - shareScale / p.amplification| ≤
      3 / shareScale + 1 / (2 * Nat.sqrt (center * sqrtScale)) := by
  have hS := sqrtScale_pos
  obtain ⟨w1, w2⟩ := Parameters.outerWidth_gt hp ha
  have hshare := hp.share_lt ha
  have hσ1 : (p.frame center).sigma ≤ 1 := (Frame.sigma_lt_one hshare).le
  have hs0 : 0 < Nat.sqrt (center * sqrtScale) := by
    rcases Nat.eq_zero_or_pos (Nat.sqrt (center * sqrtScale)) with h | h
    · exfalso
      have e : (p.frame center).coreLower = 0 ∧ (p.frame center).coreUpper = 0 := by
        unfold Parameters.frame
        dsimp only
        rw [h, Nat.zero_mul, Nat.zero_mul, Nat.zero_div, Nat.zero_div]
        exact ⟨rfl, rfl⟩
      have := h0.2
      split at this
      · exact absurd this.2.2.1 (by rw [e.1, e.2]; exact lt_irrefl 0)
      · exact absurd this.1 (by rw [e.1, e.2]; exact lt_irrefl 0)
    · exact h
  have hq : 0 < root center := div_pos (by exact_mod_cast hs0) hS
  have hbound := share_near hp ha
  have core : ∀ L : ℚ, (⟨L, ((p.frame center).coreLower : ℚ) / sqrtScale,
      ((p.frame center).coreUpper : ℚ) / sqrtScale⟩ : Layer) =
        layerOf L (Nat.sqrt (center * sqrtScale)) p.coreWidth := fun _ => rfl
  have outer : ∀ L : ℚ, (⟨L, ((p.frame center).outerLower : ℚ) / sqrtScale,
      ((p.frame center).outerUpper : ℚ) / sqrtScale⟩ : Layer) =
        layerOf L (Nat.sqrt (center * sqrtScale)) p.outerWidth := fun _ => rfl
  -- The value at the center, up to the rounding of the bounds.
  have key : |(p.frame center).curve.V (root center) -
      2 * root center * (1 - (p.frame center).sigma * p.inverse)| ≤ (p.frame center).sigma / sqrtScale := by
    unfold Frame.curve
    cases hnested : (p.frame center).nested
    · have hfade : p.fade = 0 := by
        have : decide (0 < p.fade) = false := hnested
        simpa using this
      obtain ⟨hl, hlu, -⟩ := Frame.rounded_band (f := p.frame center) hnested hshare h0
      have h1 : (layerOf (p.frame center).sigma (Nat.sqrt (center * sqrtScale)) p.coreWidth).Proper :=
        ⟨Frame.sigma_nonneg, div_pos (by exact_mod_cast hl) hS, div_lt_div_of_pos_right (by exact_mod_cast hlu) hS⟩
      have h2 := layerOf_center w1 hs0 h1
      have empty : ∀ l u q : ℚ, (⟨0, l, u⟩ : Layer).value q = 0 := by
        intro l u q; unfold Layer.value Layer.X Layer.Y; simp
      simp only [Bool.false_eq_true, ite_false]
      unfold Frame.bandCurve bandShape Parameters.inverse
      rw [stack_value hq, empty, core, ite_eq_left hfade]
      change |(layerOf _ _ _).value (root center) - 2 * root center * _| ≤ _ at h2
      rw [abs_le] at h2 ⊢
      constructor <;> linarith [h2.1, h2.2]
    · have hfade : ¬ p.fade = 0 := by
        have : decide (0 < p.fade) = true := hnested
        have := of_decide_eq_true this
        omega
      have h1 := h0.nested hnested
      have c1 := h1.core_proper
      have o1 := h1.outer_proper
      unfold Frame.coreLayer at c1
      unfold Frame.outerLayer at o1
      rw [core] at c1
      rw [outer] at o1
      have h2 := layerOf_center w1 hs0 c1
      have h3 := layerOf_center w2 hs0 o1
      simp only [ite_true]
      unfold Frame.shoulderCurve nestedShape Frame.coreLayer Frame.outerLayer Parameters.inverse
      rw [stack_value hq, core, outer, ite_eq_right hfade]
      change |(layerOf _ _ _).value (root center) - 2 * root center * _| ≤ _ at h2
      change |(layerOf _ _ _).value (root center) - 2 * root center * _| ≤ _ at h3
      have e : (p.frame center).sigma / (sqrtScale : ℚ) =
        (p.frame center).sigma / 2 / sqrtScale + (p.frame center).sigma / 2 / sqrtScale := by ring
      rw [e]
      rw [abs_le] at h2 h3 ⊢
      constructor <;> linarith [h2.1, h2.2, h3.1, h3.2]
  have hroot : 1 / (2 * (Nat.sqrt (center * sqrtScale) : ℚ)) * (2 * root center) = 1 / sqrtScale := by
    have : (Nat.sqrt (center * sqrtScale) : ℚ) ≠ 0 := by exact_mod_cast hs0.ne'
    unfold root; field_simp
  have h2q : 0 < 2 * root center := by linarith
  have e : (p.frame center).curve.V (root center) / (2 * root center) - shareScale / p.amplification =
      ((p.frame center).curve.V (root center) - 2 * root center * (1 - (p.frame center).sigma * p.inverse)) /
        (2 * root center) + (1 - (p.share : ℚ) / shareScale * p.inverse - shareScale / p.amplification) := by
    have hσ : (p.frame center).sigma = (p.share : ℚ) / shareScale := rfl
    rw [hσ]; field_simp; ring
  rw [e]
  refine (abs_add_le _ _).trans ?_
  rw [abs_div, abs_of_pos h2q, add_comm (3 / (shareScale : ℚ))]
  refine add_le_add ?_ hbound
  rw [div_le_iff₀ h2q, hroot]
  exact key.trans (div_le_div_of_nonneg_right hσ1 hS.le)

end Native

end Dusk
