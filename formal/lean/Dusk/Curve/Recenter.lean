import Dusk.Curve.Backing

/-!
# What a move of the center costs

The program moves the center of a concentrated curve when the depth behind a share doesn't fall
(`Center.State.advance_kept`), and only toward the pool's price (`Center.State.advance_between`). This file says
what that rule is worth to liquidity providers.

* `around_mono`: a band of fixed width and liquidity is worth more at a price, the closer its center is to it.
* `curve_toward`: so is the curve the program builds, up to two units of its price coordinate.
* `Life.value_kept`: after any number of moves and trades, at every price that no move led away from, the
  reserves are worth what the first curve would have held there, up to rounding. Such moves cost nothing at the
  prices they lead to. A price that comes back after a move finds a curve that is worth less there than the
  old one: that is the cost of every pool that follows its price, and no rule about the depth removes it.
* `no_free_move`: with the same reserves, a curve moved toward the pool's price never has more depth. This is why
  the depth can only be kept when retained fees are paid in.
-/

namespace Dusk

/-- Going from `a` to `b` leads toward `q` and doesn't pass it. -/
def Toward (a b q : ℚ) : Prop := (a ≤ b ∧ b ≤ q) ∨ (q ≤ b ∧ b ≤ a)

theorem Toward.refl {a q : ℚ} : Toward a a q := (le_total a q).imp (fun h => ⟨le_rfl, h⟩) fun h => ⟨h, le_rfl⟩

theorem Toward.trans {a b c q : ℚ} (h : Toward a b q) (h' : Toward b c q) : Toward a c q := by
  unfold Toward at *
  rcases h with ⟨h1, h2⟩ | ⟨h1, h2⟩ <;> rcases h' with ⟨h3, h4⟩ | ⟨h3, h4⟩
  · exact .inl ⟨h1.trans h3, h4⟩
  · have e : b = q := le_antisymm h2 (h3.trans h4)
    subst e
    exact .inl ⟨h1.trans h3, h4⟩
  · have e : b = q := le_antisymm (h3.trans h4) h1
    subst e
    exact .inr ⟨h3, h4.trans h2⟩
  · exact .inr ⟨h3, h4.trans h2⟩

namespace Layer

/-- Value at the price `q²` of what the layer holds there, in quote. -/
def value (k : Layer) (q : ℚ) : ℚ := k.Y q + q ^ 2 * k.X q

/-- A layer of width `w` around the square-root price `s`. -/
def around (L s w : ℚ) : Layer := ⟨L, s / w, s * w⟩

variable {L s s' w q : ℚ}

theorem around_proper (hL : 0 ≤ L) (hs : 0 < s) (hw : 1 < w) : (around L s w).Proper := by
  have h0 : 0 < w := by linarith
  refine ⟨hL, div_pos hs h0, ?_⟩
  change s / w < s * w
  rw [div_lt_iff₀ h0]
  have : s * 1 < s * (w * w) := mul_lt_mul_of_pos_left (by nlinarith) hs
  linarith

theorem value_above (hL : 0 ≤ L) (hs : 0 < s) (hw : 1 < w) (h : s * w ≤ q) :
    (around L s w).value q = L * (s * w - s / w) := by
  have hk := around_proper hL hs hw
  have h1 : (around L s w).clamp q = s * w := hk.clamp_above h
  unfold value X Y
  rw [h1]
  change L * (s * w) - L * (s / w) + q ^ 2 * (L / (s * w) - L / (s * w)) = _
  ring

theorem value_inside (h : s / w ≤ q) (h' : q ≤ s * w) (hq : 0 < q) :
    (around L s w).value q = L * (2 * q - s / w - q ^ 2 / (s * w)) := by
  have h1 : (around L s w).clamp q = q := Proper.clamp_inside h h'
  unfold value X Y
  rw [h1]
  change L * q - L * (s / w) + q ^ 2 * (L / q - L / (s * w)) = _
  field_simp
  ring

theorem value_below (hL : 0 ≤ L) (hs : 0 < s) (hw : 1 < w) (h : q ≤ s / w) :
    (around L s w).value q = L * (q ^ 2 * (w / s - 1 / (s * w))) := by
  have hk := around_proper hL hs hw
  have h1 : (around L s w).clamp q = s / w := hk.clamp_below h
  have h0 : 0 < w := by linarith
  unfold value X Y
  rw [h1]
  change L * (s / w) - L * (s / w) + q ^ 2 * (L / (s / w) - L / (s * w)) = _
  field_simp
  ring

/-- **The closer the center of a layer is to a price, the more the layer is worth there.** -/
theorem around_mono (hL : 0 ≤ L) (hs : 0 < s) (hs' : 0 < s') (hw : 1 < w) (hq : 0 < q) (h : Toward s s' q) :
    (around L s w).value q ≤ (around L s' w).value q := by
  have h0 : 0 < w := by linarith
  have hww : 1 < w * w := by nlinarith
  -- Both centers inside their layers.
  have inside : q ≤ s * w → q ≤ s' * w → s / w ≤ q → s' / w ≤ q → (s' - s) * (q ^ 2 - s * s') ≥ 0 →
      (around L s w).value q ≤ (around L s' w).value q := by
    intro h1 h2 h3 h4 h5
    rw [value_inside h3 h1 hq, value_inside h4 h2 hq]
    refine mul_le_mul_of_nonneg_left ?_ hL
    have e : 2 * q - s' / w - q ^ 2 / (s' * w) - (2 * q - s / w - q ^ 2 / (s * w)) =
        (s' - s) * (q ^ 2 - s * s') / (s * s' * w) := by field_simp; ring
    have : 0 ≤ (s' - s) * (q ^ 2 - s * s') / (s * s' * w) := div_nonneg h5 (by positivity)
    linarith
  have hsw : ∀ {t : ℚ}, 0 < t → t / w ≤ t ∧ t ≤ t * w := fun {t} ht =>
    ⟨(div_le_iff₀ h0).2 (le_mul_of_one_le_right ht.le hw.le), le_mul_of_one_le_right ht.le hw.le⟩
  have hmul : s * w ≤ s' * w ↔ s ≤ s' := mul_le_mul_iff_of_pos_right h0
  have hdiv : s / w ≤ s' / w ↔ s ≤ s' := div_le_div_iff_of_pos_right h0
  have hdiv' : s' / w ≤ s / w ↔ s' ≤ s := div_le_div_iff_of_pos_right h0
  have hmul' : s' * w ≤ s * w ↔ s' ≤ s := mul_le_mul_iff_of_pos_right h0
  rcases h with ⟨h1, h2⟩ | ⟨h1, h2⟩
  · -- The center moves up.
    rcases le_total q (s * w) with h3 | h3
    · refine inside h3 (h3.trans (hmul.2 h1)) ((hsw hs).1.trans (h1.trans h2)) ((hsw hs').1.trans h2) ?_
      have : s * s' ≤ q ^ 2 := by nlinarith
      exact mul_nonneg (by linarith) (by linarith)
    rw [value_above hL hs hw h3]
    rcases le_total (s' * w) q with h4 | h4
    · rw [value_above hL hs' hw h4]
      refine mul_le_mul_of_nonneg_left ?_ hL
      have e : s' * w - s' / w - (s * w - s / w) = (s' - s) * (w * w - 1) / w := by field_simp
      have : 0 ≤ (s' - s) * (w * w - 1) / w := div_nonneg (mul_nonneg (by linarith) (by linarith)) h0.le
      linarith
    · rw [value_inside ((hsw hs').1.trans h2) h4 hq]
      refine mul_le_mul_of_nonneg_left ?_ hL
      -- Compare both with the layer that ends at the price.
      have h5 : s * w - s / w ≤ q - q / (w * w) := by
        have e : q - q / (w * w) - (s * w - s / w) = (q - s * w) * (w * w - 1) / (w * w) := by field_simp
        have : 0 ≤ (q - s * w) * (w * w - 1) / (w * w) :=
          div_nonneg (mul_nonneg (by linarith) (by linarith)) (by positivity)
        linarith
      have e : 2 * q - s' / w - q ^ 2 / (s' * w) - (q - q / (w * w)) =
          (s' * w - q) * (q * w - s') / (s' * (w * w)) := by field_simp; ring
      have : 0 ≤ (s' * w - q) * (q * w - s') / (s' * (w * w)) := by
        refine div_nonneg (mul_nonneg (by linarith) ?_) (by positivity)
        have := le_mul_of_one_le_right hq.le hw.le
        linarith
      linarith
  · -- And down.
    rcases le_total (s / w) q with h3 | h3
    · refine inside ((h1.trans h2).trans (hsw hs).2) (h1.trans (hsw hs').2) h3 ((hdiv'.2 h2).trans h3) ?_
      have : q ^ 2 ≤ s * s' := by nlinarith
      exact mul_nonneg_of_nonpos_of_nonpos (by linarith) (by linarith)
    rw [value_below hL hs hw h3]
    rcases le_total q (s' / w) with h4 | h4
    · rw [value_below hL hs' hw h4]
      refine mul_le_mul_of_nonneg_left (mul_le_mul_of_nonneg_left ?_ (sq_nonneg q)) hL
      have e : w / s' - 1 / (s' * w) - (w / s - 1 / (s * w)) = (s - s') * (w * w - 1) / (s * s' * w) := by
        field_simp
      have : 0 ≤ (s - s') * (w * w - 1) / (s * s' * w) :=
        div_nonneg (mul_nonneg (by linarith) (by linarith)) (by positivity)
      linarith
    · rw [value_inside h4 (h1.trans (hsw hs').2) hq]
      refine mul_le_mul_of_nonneg_left ?_ hL
      have h3' : q * w ≤ s := by rwa [le_div_iff₀ h0] at h3
      have h4' : s' ≤ q * w := by rwa [div_le_iff₀ h0] at h4
      have h5 : q ^ 2 * (w / s - 1 / (s * w)) ≤ q - q / (w * w) := by
        have e : q - q / (w * w) - q ^ 2 * (w / s - 1 / (s * w)) =
            q * (s - q * w) * (w * w - 1) / (s * (w * w)) := by field_simp
        have : 0 ≤ q * (s - q * w) * (w * w - 1) / (s * (w * w)) :=
          div_nonneg (mul_nonneg (mul_nonneg hq.le (by linarith)) (by linarith)) (by positivity)
        linarith
      have e : 2 * q - s' / w - q ^ 2 / (s' * w) - (q - q / (w * w)) =
          (q * w - s') * (s' * w - q) / (s' * (w * w)) := by field_simp; ring
      have : 0 ≤ (q * w - s') * (s' * w - q) / (s' * (w * w)) := by
        refine div_nonneg (mul_nonneg (by linarith) ?_) (by positivity)
        have := (hsw hs').2
        linarith
      linarith

/-! ## Rounded bounds -/

/-- Bounds that are rounded down by at most `e` change the value of a layer by at most `L e`. -/
theorem value_near {a b : Layer} {e : ℚ} (ha : a.Proper) (hb : b.Proper) (hL : a.L = b.L) (hq : 0 < q)
    (h1 : a.lower ≤ b.lower) (h2 : b.lower ≤ a.lower + e) (h3 : a.upper ≤ b.upper) (h4 : b.upper ≤ a.upper + e) :
    a.value q ≤ b.value q + b.L * e ∧ b.value q ≤ a.value q + b.L * e := by
  have hL0 := hb.L_nonneg
  have hal := ha.lower_pos
  have hbl := hb.lower_pos
  have hau := ha.upper_pos
  have hbu := hb.upper_pos
  have halu := ha.lt
  have hblu := hb.lt
  -- The value is the least over the points of the layer, so any point bounds it.
  have bound : ∀ {k : Layer}, k.Proper → ∀ m, k.lower ≤ m → m ≤ k.upper →
      k.value q ≤ k.L * (m - k.lower + q ^ 2 * (1 / m - 1 / k.upper)) := by
    intro k hk m hm hm'
    have h := hk.support (q := m) hq
    have e1 : k.Y m + q ^ 2 * k.X m = k.L * (m - k.lower + q ^ 2 * (1 / m - 1 / k.upper)) := by
      unfold X Y; rw [Proper.clamp_inside hm hm']; ring
    rwa [e1] at h
  have at_clamp : ∀ {k : Layer}, k.Proper →
      k.value q = k.L * (k.clamp q - k.lower + q ^ 2 * (1 / k.clamp q - 1 / k.upper)) := by
    intro k _; unfold value X Y; ring
  have scaled : ∀ {u v : ℚ}, u ≤ v + e → b.L * u ≤ b.L * v + b.L * e := fun h => by
    have := mul_le_mul_of_nonneg_left h hL0; linarith
  have inv : ∀ {m m' : ℚ}, 0 < m → m ≤ m' → 0 ≤ q ^ 2 * (1 / m - 1 / m') := fun h h' =>
    mul_nonneg (sq_nonneg q) (sub_nonneg.2 (one_div_le_one_div_of_le h h'))
  have hupper : 0 ≤ q ^ 2 * (1 / a.upper - 1 / b.upper) := inv hau h3
  constructor
  · -- Take the point of `b`, or the upper end of `a`.
    rw [at_clamp hb]
    have h5 : b.lower ≤ b.clamp q := Proper.lower_le_clamp
    have h6 := hb.clamp_le_upper (p := q)
    have h7 := inv (hbl.trans_le h5) h6
    rcases le_total (b.clamp q) a.upper with h8 | h8
    · refine (bound ha (b.clamp q) (h1.trans h5) h8).trans ?_
      rw [hL]; exact scaled (by linarith)
    · refine (bound ha a.upper halu.le le_rfl).trans ?_
      rw [hL]; exact scaled (by rw [sub_self, mul_zero]; linarith)
  · rw [at_clamp ha, hL]
    -- The step of the upper end is worth at most its length at prices up to it.
    have hstep : q ^ 2 ≤ a.upper * b.upper → q ^ 2 * (1 / a.upper - 1 / b.upper) ≤ b.upper - a.upper := by
      intro h
      have e1 : q ^ 2 * (1 / a.upper - 1 / b.upper) = q ^ 2 / (a.upper * b.upper) * (b.upper - a.upper) := by
        field_simp
      rw [e1]
      exact mul_le_of_le_one_left (by linarith) ((div_le_one (by positivity)).2 h)
    rcases le_total q a.upper with h5 | h5
    · have hstep' := hstep (by nlinarith)
      have h6 : a.lower ≤ a.clamp q := Proper.lower_le_clamp
      have h7 := ha.clamp_le_upper (p := q)
      have h8 : q ≤ a.clamp q := by
        unfold clamp; exact (le_min le_rfl h5).trans (le_max_right _ _)
      rcases le_total b.lower (a.clamp q) with h9 | h9
      · refine (bound hb (a.clamp q) h9 (h7.trans h3)).trans (scaled ?_)
        linarith
      · refine (bound hb b.lower le_rfl hblu.le).trans (scaled ?_)
        have := inv (hal.trans_le h6) h9
        linarith
    · have e1 : a.clamp q = a.upper := ha.clamp_above h5
      rw [e1]
      rcases le_total b.upper q with h6 | h6
      · refine (bound hb b.upper hblu.le le_rfl).trans (scaled ?_)
        rw [sub_self, mul_zero, sub_self, mul_zero]
        linarith
      · rcases le_total b.lower q with h7 | h7
        · refine (bound hb q h7 h6).trans (scaled ?_)
          rw [sub_self, mul_zero]
          have e2 : q ^ 2 * (1 / q - 1 / b.upper) = q - q ^ 2 / b.upper := by field_simp
          have e3 : b.upper - q - (q - q ^ 2 / b.upper) = (b.upper - q) ^ 2 / b.upper := by field_simp
          have : 0 ≤ (b.upper - q) ^ 2 / b.upper := by positivity
          rw [e2]
          linarith
        · refine (bound hb b.lower le_rfl hblu.le).trans (scaled ?_)
          rw [sub_self, sub_self, mul_zero]
          have e2 : q ^ 2 * (1 / b.lower - 1 / b.upper) ≤ b.upper - b.lower := by
            have e3 : q ^ 2 * (1 / b.lower - 1 / b.upper) =
                q ^ 2 / (b.lower * b.upper) * (b.upper - b.lower) := by field_simp
            rw [e3]
            exact mul_le_of_le_one_left (by linarith) ((div_le_one (by positivity)).2 (by nlinarith))
          linarith

end Layer

namespace Native

/-! ## The curves the program builds -/

/-- The center's square root on the program's price coordinate. -/
def root (center : ℕ) : ℚ := Nat.sqrt (center * sqrtScale) / sqrtScale

/-- A layer whose ends the program computes from the rounded root `s` and the width `W`. -/
def layerOf (L : ℚ) (s W : ℕ) : Layer :=
  ⟨L, ((s * shareScale / W : ℕ) : ℚ) / sqrtScale, ((s * W / shareScale : ℕ) : ℚ) / sqrtScale⟩

theorem sqrtScale_pos : (0 : ℚ) < sqrtScale := by unfold sqrtScale; positivity

theorem width_gt {bps : ℕ} (h : 0 < bps) : shareScale < Parameters.width bps := by
  unfold Parameters.width
  rw [Nat.lt_iff_add_one_le, Nat.le_sqrt']
  unfold shareScale
  have h1 : 100000 ≤ 10 ^ 9 * bps / 10000 := by omega
  generalize 10 ^ 9 * bps / 10000 = m at *
  nlinarith

theorem layerOf_near {L : ℚ} {s W : ℕ} (hW : 0 < W) :
    (layerOf L s W).lower ≤ (Layer.around L (s / sqrtScale) (W / shareScale)).lower ∧
      (Layer.around L (s / sqrtScale) (W / shareScale)).lower ≤ (layerOf L s W).lower + 1 / sqrtScale ∧
      (layerOf L s W).upper ≤ (Layer.around L (s / sqrtScale) (W / shareScale)).upper ∧
      (Layer.around L (s / sqrtScale) (W / shareScale)).upper ≤ (layerOf L s W).upper + 1 / sqrtScale := by
  have hS := sqrtScale_pos
  have hN := Frame.shareScale_pos
  have hWq : (0 : ℚ) < W := by exact_mod_cast hW
  obtain ⟨h1, h2⟩ := floor_error (s * shareScale) W hW
  obtain ⟨h3, h4⟩ := floor_error (s * W) shareScale (by unfold shareScale; positivity)
  have e1 : (s / sqrtScale : ℚ) / (W / shareScale) = ((s * shareScale : ℕ) : ℚ) / W / sqrtScale := by
    rw [Nat.cast_mul]; field_simp
  have e2 : (s / sqrtScale : ℚ) * (W / shareScale) = ((s * W : ℕ) : ℚ) / shareScale / sqrtScale := by
    rw [Nat.cast_mul]; field_simp
  unfold layerOf Layer.around
  dsimp only
  rw [e1, e2, ← add_div, ← add_div]
  exact ⟨div_le_div_of_nonneg_right h1 hS.le, div_le_div_of_nonneg_right h2.le hS.le,
    div_le_div_of_nonneg_right h3 hS.le, div_le_div_of_nonneg_right h4.le hS.le⟩

/-- Rounded, a layer is worth at most two units of the price coordinate less when its center moves toward a
price. -/
theorem layerOf_toward {L q : ℚ} {s s' W : ℕ} (hW : shareScale < W) (h1 : (layerOf L s W).Proper)
    (h2 : (layerOf L s' W).Proper) (hq : 0 < q) (h : Toward (s / sqrtScale) (s' / sqrtScale) q) :
    (layerOf L s W).value q ≤ (layerOf L s' W).value q + 2 * L / sqrtScale := by
  have hS := sqrtScale_pos
  have hN := Frame.shareScale_pos
  have hW0 : 0 < W := (Nat.zero_le _).trans_lt hW
  have hw : (1 : ℚ) < W / shareScale := by rw [one_lt_div hN]; exact_mod_cast hW
  have hL : 0 ≤ L := h1.L_nonneg
  have pos : ∀ {t : ℕ}, (layerOf L t W).Proper → (0 : ℚ) < t / sqrtScale := by
    intro t ht
    refine div_pos ?_ hS
    rcases Nat.eq_zero_or_pos t with h0 | h0
    · exfalso
      have := ht.lower_pos
      subst h0
      unfold layerOf at this
      simp at this
    · exact_mod_cast h0
  have hs := pos h1
  have hs' := pos h2
  obtain ⟨a1, a2, a3, a4⟩ := layerOf_near (L := L) (s := s) hW0
  obtain ⟨b1, b2, b3, b4⟩ := layerOf_near (L := L) (s := s') hW0
  have h3 := (Layer.value_near h1 (Layer.around_proper hL hs hw) rfl hq a1 a2 a3 a4).1
  have h4 := (Layer.value_near h2 (Layer.around_proper hL hs' hw) rfl hq b1 b2 b3 b4).2
  have h5 := Layer.around_mono hL hs hs' hw hq h
  change _ ≤ _ + L * (1 / sqrtScale) at h3
  change _ ≤ _ + L * (1 / sqrtScale) at h4
  have e : 2 * L / sqrtScale = L * (1 / sqrtScale) + L * (1 / sqrtScale) := by ring
  linarith

/-- The real curve of scale one that a frame's program rounds. -/
def Frame.curve (f : Frame) : Shape := if f.nested then f.shoulderCurve else f.bandCurve

theorem Frame.rounds_curve {f : Frame} {t : ℕ} (hs : f.share < shareScale) (h0 : f.Accepts t) :
    f.Rounds f.curve := by
  unfold Rounds curve
  cases hn : f.nested
  · have h := fits_band hn hs h0
    simp only [claimError, baseError, quoteError, lower, upper, tailShare, hn, Bool.false_eq_true,
      ite_false]
    exact ⟨_, _, h⟩
  · have h := fits_nested hn hs h0
    simp only [claimError, baseError, quoteError, lower, upper, tailShare, hn, ite_true]
    exact ⟨_, _, h⟩

theorem stack_value {n : ℕ} {price : ℕ → ℚ} {sides : ℕ → Side × Side} {tail q : ℚ} {core shoulder : Layer}
    (hq : 0 < q) :
    (stack n price sides tail core shoulder).V q = 2 * tail * q + core.value q + shoulder.value q := by
  change tail * q + core.Y q + shoulder.Y q + q ^ 2 * (tail / q + core.X q + shoulder.X q) = _
  unfold Layer.value
  have e : q ^ 2 * (tail / q) = tail * q := by field_simp
  linear_combination e

/-- **A curve is worth at least as much at a price after its center moved toward it**, up to two units of the
price coordinate. -/
theorem curve_toward {p : Parameters} (hp : p.Valid) (ha : p.amplification ≠ shareScale) {c c' : ℕ} {q : ℚ}
    (h1 : (p.frame c).Accepts shapeScale) (h2 : (p.frame c').Accepts shapeScale) (hq : 0 < q)
    (h : Toward (root c) (root c') q) :
    (p.frame c).curve.V q ≤ (p.frame c').curve.V q + 2 * (p.frame c).sigma / sqrtScale := by
  have hvalid := hp
  unfold Parameters.Valid at hvalid
  rw [ite_eq_right ha] at hvalid
  have hcore : shareScale < p.coreWidth := width_gt hvalid.2.1
  have houter : shareScale < p.outerWidth := width_gt (Nat.add_pos_left hvalid.2.1 _)
  have hshare := hp.share_lt ha
  have core : ∀ (t : ℕ) (L : ℚ), (⟨L, ((p.frame t).coreLower : ℚ) / sqrtScale,
      ((p.frame t).coreUpper : ℚ) / sqrtScale⟩ : Layer) = layerOf L (Nat.sqrt (t * sqrtScale)) p.coreWidth :=
    fun _ _ => rfl
  have outer : ∀ (t : ℕ) (L : ℚ), (⟨L, ((p.frame t).outerLower : ℚ) / sqrtScale,
      ((p.frame t).outerUpper : ℚ) / sqrtScale⟩ : Layer) = layerOf L (Nat.sqrt (t * sqrtScale)) p.outerWidth :=
    fun _ _ => rfl
  have hsigma : (p.frame c').sigma = (p.frame c).sigma := by
    have e : ∀ t, (p.frame t).share = p.share := fun _ => rfl
    unfold Frame.sigma; rw [e, e]
  unfold Frame.curve
  have hn : (p.frame c').nested = (p.frame c).nested := rfl
  rw [hn]
  cases hnested : (p.frame c).nested
  · -- One band.
    have key : ∀ {t : ℕ}, (p.frame t).Accepts shapeScale →
        (layerOf (p.frame c).sigma (Nat.sqrt (t * sqrtScale)) p.coreWidth).Proper := by
      intro t ht
      obtain ⟨hl, hlu, -⟩ := Frame.rounded_band (f := p.frame t) hnested hshare ht
      refine ⟨Frame.sigma_nonneg, div_pos (by exact_mod_cast hl) sqrtScale_pos,
        div_lt_div_of_pos_right (by exact_mod_cast hlu) sqrtScale_pos⟩
    have h3 := layerOf_toward hcore (key h1) (key h2) hq h
    have empty : ∀ l u : ℚ, (⟨0, l, u⟩ : Layer).value q = 0 := by
      intro l u; unfold Layer.value Layer.X Layer.Y; simp
    simp only [Bool.false_eq_true, ite_false]
    unfold Frame.bandCurve bandShape
    rw [stack_value hq, stack_value hq, empty, empty, hsigma, core, core]
    linarith
  · -- A core within a shoulder, with half of the liquidity each.
    have h3 := h1.nested hnested
    have h4 := h2.nested (hn.trans hnested)
    have c3 := h3.core_proper
    have c4 := h4.core_proper
    have o3 := h3.outer_proper
    have o4 := h4.outer_proper
    unfold Frame.coreLayer at c3 c4
    unfold Frame.outerLayer at o3 o4
    rw [core] at c3 c4
    rw [outer] at o3 o4
    rw [hsigma] at c4 o4
    have h5 := layerOf_toward hcore c3 c4 hq h
    have h6 := layerOf_toward houter o3 o4 hq h
    simp only [ite_true]
    unfold Frame.shoulderCurve nestedShape Frame.coreLayer Frame.outerLayer
    rw [stack_value hq, stack_value hq, hsigma, core, core, outer, outer]
    have e : 2 * (p.frame c).sigma / (sqrtScale : ℚ) =
        2 * ((p.frame c).sigma / 2) / sqrtScale + 2 * ((p.frame c).sigma / 2) / sqrtScale := by ring
    linarith

/-! ## Trades and moves -/

section

variable {p : Parameters} {center n N : ℕ} {η δ F S q : ℚ} {s : ℕ → State}

theorem rebuild_accepts_shape {x y : ℕ} {c : Curve} (ha : p.amplification ≠ shareScale)
    (h : rebuild p center x y = some c) : (p.frame center).Accepts shapeScale := by
  obtain ⟨hs, -⟩ := rebuild_layers ha h
  unfold Frame.solve at hs
  split at hs
  · assumption
  · cases hs

/-- What a pool holds after `n` swaps, at any price: the curve it started from, less the rounding. -/
theorem History.value_at {K : Shape} (hK : (p.frame center).Rounds K) (h : History p center η n s)
    (hb : History.Within p center n s N δ η F S) (ha : p.amplification ≠ shareScale) (hη : 0 ≤ η) (hη1 : η ≤ 1)
    (hq : 0 < q) :
    ((s 0).curve.scale : ℚ) * K.V q ≤ (s n).quote + q ^ 2 * (s n).base +
      ((p.frame center).claims S + δ / 11 +
        2 * (p.frame center).capital * (p.frame center).loss δ η S (s n).fits n) * q := by
  obtain ⟨h1, h2⟩ := h.invariant hK hb ha hη hη1
  have h3 := h1 q hq
  have hV0 := hK.le_worth hq
  have hV1 := hK.worth_le hq
  have hτ := hK.tail_pos
  have hsw := (hK.swapLoss_pos hb.deep.1).trans_le (hK.swapLoss_le (h.span_nonneg hb hη))
  have hc := hK.carried_nonneg (h.span_nonneg hb hη) (s n).fits
  have hL := (h.loss_nonneg hb ha hη).2.2 (s n).fits n
  have hZ : 0 ≤ (p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S := by
    positivity
  generalize (p.frame center).carried η S (s n).fits + (s n).age * (p.frame center).settledLoss δ η S = Z at *
  generalize (p.frame center).loss δ η S (s n).fits n = L at *
  generalize (p.frame center).tailShare = τ at *
  have hV : 0 ≤ K.V q := le_trans (by positivity) hV0
  have h4 := mul_le_mul_of_nonneg_right h2 hV
  have h5 : Z * q ≤ Z / (2 * τ) * K.V q := by
    have := mul_le_mul_of_nonneg_left hV0 (show 0 ≤ Z / (2 * τ) by positivity)
    have e : Z / (2 * τ) * (2 * τ * q) = Z * q := by field_simp
    linarith
  have h6 := mul_le_mul_of_nonneg_left hV1 hL
  linarith

end

/-- A pool that trades around each of `m + 1` centers in turn. Between them the program moves the center, and
does so only when the recorded depth per share, `scale · N / supply` rounded down, doesn't fall. The reserves may
grow by the bucket. -/
structure Life (p : Parameters) (η : ℚ) (N supply m : ℕ) (center n : ℕ → ℕ) (s : ℕ → ℕ → State) : Prop where
  trades : ∀ k, k ≤ m → History p (center k) η (n k) (s k)
  moves : ∀ k, k < m → (s k (n k)).curve.scale * N / supply ≤ (s (k + 1) 0).curve.scale * N / supply

section

variable {p : Parameters} {N M supply m : ℕ} {center n : ℕ → ℕ} {η δ F S q : ℚ} {s : ℕ → ℕ → State}

/-- What the trades around the center `k` can lose of the scale. -/
def Life.lost (p : Parameters) (δ η S : ℚ) (center n : ℕ → ℕ) (s : ℕ → ℕ → State) (k : ℕ) : ℚ :=
  (p.frame (center k)).loss δ η S (s k (n k)).fits (n k)

/-- One recorded unit of depth per share is all that a move can hide. -/
theorem scale_of_record {T T' : ℕ} (hN : 0 < N) (hs : 0 < supply) (h : T * N / supply ≤ T' * N / supply) :
    (T : ℚ) ≤ T' + supply / N := by
  have h1 : T * N < (T * N / supply + 1) * supply := by
    rw [Nat.add_mul, Nat.one_mul, Nat.mul_comm (T * N / supply)]; exact Nat.lt_mul_div_succ _ hs
  have h2 := (Nat.mul_le_mul_right supply h).trans (Nat.div_mul_le_self (T' * N) supply)
  have h3 : T * N ≤ T' * N + supply := by
    rw [Nat.add_mul, Nat.one_mul] at h1; omega
  have hNq : (0 : ℚ) < N := by exact_mod_cast hN
  have h4 : (T : ℚ) * N ≤ T' * N + supply := by exact_mod_cast h3
  have e : (T' : ℚ) + supply / N = (T' * N + supply) / N := by field_simp
  rw [e, le_div_iff₀ hNq]
  exact h4

theorem Life.scale_kept (h : Life p η N supply m center n s) (hN : 0 < N) (hs : 0 < supply)
    (hb : ∀ k, k ≤ m → History.Within p (center k) (n k) (s k) M δ η F S) (ha : p.amplification ≠ shareScale)
    (hη : 0 ≤ η) (hη1 : η ≤ 1) :
    ((s 0 0).curve.scale : ℚ) ≤ (s m 0).curve.scale +
      ((Finset.range m).sum (Life.lost p δ η S center n s) + m * (supply / N)) := by
  induction m with
  | zero => simp
  | succ m ih =>
    have h1 := ih ⟨fun k hk => h.trades k (by omega), fun k hk => h.moves k (by omega)⟩
      fun k hk => hb k (by omega)
    have h2 := (h.trades m (Nat.le_succ m)).scale_kept (hb m (Nat.le_succ m)) ha hη hη1
    have h3 := scale_of_record hN hs (h.moves m (Nat.lt_succ_self m))
    rw [Finset.sum_range_succ]
    change _ ≤ _ + Life.lost p δ η S center n s m at h2
    push_cast
    linarith

/-- **Moves toward a price cost nothing there.** Take any number of trades and moves of the center, none of
which leads away from the price `q²` or past it. At that price the reserves are worth what the first curve
would have held there, less the rounding of the trades and one recorded unit of depth per share for each move. -/
theorem Life.value_kept (h : Life p η N supply m center n s) (hN : 0 < N) (hs : 0 < supply)
    (hb : ∀ k, k ≤ m → History.Within p (center k) (n k) (s k) M δ η F S) (ha : p.amplification ≠ shareScale)
    (hη : 0 ≤ η) (hη1 : η ≤ 1) (hq : 0 < q)
    (ht : ∀ k, k < m → Toward (root (center k)) (root (center (k + 1))) q) :
    ((s 0 0).curve.scale : ℚ) * (p.frame (center 0)).curve.V q ≤
      (s m (n m)).quote + q ^ 2 * (s m (n m)).base +
        ((p.frame (center m)).claims S + δ / 11 + 2 * (p.frame (center m)).capital *
          ((Finset.range (m + 1)).sum (Life.lost p δ η S center n s) + m * (supply / N))) * q +
        2 * (p.frame (center 0)).sigma * (s 0 0).curve.scale / sqrtScale := by
  have h0 := h.trades 0 (Nat.zero_le m)
  have hm := h.trades m le_rfl
  have hvalid := (rebuild_pos h0.start).1
  have hacc := rebuild_accepts_shape ha h0.start
  have haccm := rebuild_accepts_shape ha hm.start
  have hK := Frame.rounds_curve (hvalid.share_lt ha) haccm
  -- All moves together lead toward the price.
  have hall : ∀ j, j ≤ m → Toward (root (center 0)) (root (center j)) q := by
    intro j
    induction j with
    | zero => intro _; exact .refl
    | succ j ih => intro hj; exact (ih (by omega)).trans (ht j (by omega))
  have h1 := curve_toward hvalid ha hacc haccm hq (hall m le_rfl)
  have h2 := h.scale_kept hN hs hb ha hη hη1
  have h3 := hm.value_at hK (hb m le_rfl) ha hη hη1 hq
  have h4 := hK.worth_le hq
  have h5 := hK.le_worth hq
  have hτ := hK.tail_pos
  have hsum : 0 ≤ (Finset.range m).sum (Life.lost p δ η S center n s) + m * ((supply : ℚ) / N) := by
    refine add_nonneg (Finset.sum_nonneg fun k hk => ?_) (by positivity)
    have hk := (Finset.mem_range.1 hk).le
    exact ((h.trades k hk).loss_nonneg (hb k hk) ha hη).2.2 _ _
  rw [Finset.sum_range_succ]
  change _ ≤ _ + ((p.frame (center m)).claims S + δ / 11 + 2 * (p.frame (center m)).capital *
    Life.lost p δ η S center n s m) * q at h3
  have hT : (0 : ℚ) ≤ (s 0 0).curve.scale := Nat.cast_nonneg _
  have hV : 0 ≤ (p.frame (center m)).curve.V q := le_trans (by positivity) h5
  have h6 := mul_le_mul_of_nonneg_left h1 hT
  have h7 := mul_le_mul_of_nonneg_right h2 hV
  have h8 := mul_le_mul_of_nonneg_left h4 hsum
  have e : ((s 0 0).curve.scale : ℚ) * (2 * (p.frame (center 0)).sigma / sqrtScale) =
      2 * (p.frame (center 0)).sigma * (s 0 0).curve.scale / sqrtScale := by ring
  linarith

end

/-! ## Why a move has to be paid for -/

/-- **No move toward the price is free.** At its own price `q²`, where the first curve holds about the pool's
base, a curve fitted to the same reserves around a center closer to `q²` has no more depth, up to one fit. -/
theorem no_free_move {p : Parameters} {center center' x y : ℕ} {c c' : Curve} {δ : ℚ}
    (h : rebuild p center x y = some c) (h' : rebuild p center' x y = some c')
    (ha : p.amplification ≠ shareScale)
    (hd : (p.frame center).Deep δ c.scale ((p.frame center).claims c.scale))
    (hd' : (p.frame center').Deep δ c'.scale ((p.frame center').claims c'.scale)) :
    ∃ q : ℚ, 0 < q ∧
      |c.scale * (p.frame center).curve.X q - x| * q ≤
        (p.frame center).errors + 2 * (p.frame center).fitLoss δ c.scale ∧
      (Toward (root center) (root center') q →
        ((c'.scale : ℚ) - (c.scale + (p.frame center).fitLoss δ c.scale)) * (2 * (p.frame center').tailShare * q) ≤
          ((p.frame center').claims c'.scale + δ / 11) * q +
            (c.scale + (p.frame center).fitLoss δ c.scale) * (2 * (p.frame center).sigma / sqrtScale)) := by
  obtain ⟨hvalid, hx, hy⟩ := rebuild_pos h
  have hacc := rebuild_accepts_shape ha h
  have hacc' := rebuild_accepts_shape ha h'
  have hK := Frame.rounds_curve (hvalid.share_lt ha) hacc
  have hK' := Frame.rounds_curve (hvalid.share_lt ha) hacc'
  obtain ⟨hs, -⟩ := rebuild_layers ha h
  obtain ⟨hs', -⟩ := rebuild_layers ha h'
  have hT : (0 : ℚ) ≤ c.scale := Nat.cast_nonneg _
  have hfit := hK.le_fitLoss hd.1 hT
  have hfit0 : 0 ≤ (p.frame center).fitLoss δ c.scale := by
    have h1 := hK.fitLoss_ge hd.1 hT
    have h2 := hK.claims_nonneg hT
    have h3 := hK.two_le
    linarith [hd.1]
  obtain ⟨q, hq, h1, h2⟩ := hK.worth hs hx hy hd
  refine ⟨q, hq, h2, fun ht => ?_⟩
  have h3 := hK'.backed hs' hx hy hd' q hq
  have h4 := curve_toward hvalid ha hacc hacc' hq ht
  have h5 := hK'.le_worth hq
  have hτ := hK'.tail_pos
  have hV : 0 ≤ (p.frame center).curve.V q :=
    le_trans (mul_nonneg (mul_nonneg two_pos.le hK.tail_pos.le) hq.le) (hK.le_worth hq)
  have hsg : 0 ≤ 2 * (p.frame center).sigma / (sqrtScale : ℚ) :=
    div_nonneg (mul_nonneg two_pos.le Frame.sigma_nonneg) sqrtScale_pos.le
  have h6 := mul_le_mul_of_nonneg_right (show (c.scale : ℚ) + (1 + (7 / 2 * (p.frame center).errors +
    3 * (p.frame center).claims c.scale + δ / 4) / (p.frame center).tailShare) ≤
    c.scale + (p.frame center).fitLoss δ c.scale by linarith) hV
  generalize (p.frame center).fitLoss δ c.scale = W at *
  generalize 2 * (p.frame center).sigma / (sqrtScale : ℚ) = g at *
  have h7 := mul_le_mul_of_nonneg_left h4 (show 0 ≤ (c.scale : ℚ) + W by linarith)
  have h8 : 0 ≤ (p.frame center').claims c'.scale := hK'.claims_nonneg (Nat.cast_nonneg _)
  rcases le_total (c'.scale : ℚ) (c.scale + W) with h9 | h9
  · have : ((c'.scale : ℚ) - (c.scale + W)) * (2 * (p.frame center').tailShare * q) ≤ 0 :=
      mul_nonpos_of_nonpos_of_nonneg (by linarith) (by positivity)
    have : 0 ≤ ((p.frame center').claims c'.scale + δ / 11) * q :=
      mul_nonneg (by linarith [hd.1]) hq.le
    have := mul_nonneg (show 0 ≤ (c.scale : ℚ) + W by linarith) hsg
    linarith
  · have := mul_le_mul_of_nonneg_left h5 (sub_nonneg.2 h9)
    linarith

end Native

end Dusk
