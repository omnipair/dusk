import Dusk.Curve.Rescale

/-!
# The scale of a curve fitted again

* `Found.worth`: the reserves a curve is fitted to are worth at most that curve at some price, with a few
  units of scale added.
* `Found.scale_le`: so if they back an earlier curve, its scale was at most a few units larger.
* `Found.deep`: reserves of a few multiples of `F` on both sides put the scale at `F` or more.
-/

namespace Dusk

namespace Native

variable {f : Frame} {K : Shape} {a b : ℕ → ℚ} {ε G H l u τ : ℚ} {x y T r k tk : ℕ}

/-! ## Size of the constants -/

theorem claimLoss_nonneg (he : 0 ≤ ε) (hl : 0 < l) (hlu : l ≤ u) {t : ℚ} (ht : 0 ≤ t) :
    0 ≤ claimLoss ε l u t := by
  have := hl.trans_le hlu
  unfold claimLoss; positivity

theorem claimLoss_mono (he : 0 ≤ ε) (hl : 0 < l) (hlu : l ≤ u) {s t : ℚ} (h : s ≤ t) :
    claimLoss ε l u s ≤ claimLoss ε l u t := by
  have := hl.trans_le hlu
  unfold claimLoss
  exact mul_le_mul_of_nonneg_right (mul_le_mul_of_nonneg_left h he) (by positivity)

/-- `G u + H / l` is at least two units, whatever the prices. -/
theorem two_le_errors (hl : 0 < l) (hlu : l ≤ u) (hG : 1 ≤ G) (hH : 1 ≤ H) : 2 ≤ G * u + H / l := by
  have hu := hl.trans_le hlu
  have h1 : 1 / u ≤ 1 / l := one_div_le_one_div_of_le hl hlu
  have h2 : 1 / l ≤ H / l := div_le_div_of_nonneg_right hH hl.le
  have h3 : u ≤ G * u := le_mul_of_one_le_left hu.le hG
  have h4 : 2 ≤ u + 1 / u := by
    have : 0 ≤ (u - 1) ^ 2 / u := by positivity
    have e : (u - 1) ^ 2 / u = u + 1 / u - 2 := by field_simp; ring
    linarith
  linarith

/-! ## The new scale -/

/-- Below the returned scale's successor the region's own curve is out of reach. -/
theorem Frame.Found.short (hf : f.Fits K a b ε G H l u τ) (h : f.Found x y T r k tk) (hx : 0 < x)
    (hy : 0 < y) (hr : r ≤ K.n) {s : ℕ} (hs : T < s) :
    ((x : ℚ) - s * a r) * (y - s * b r) < (s * K.c r) ^ 2 := by
  have h1 := (hf.scale x y r T hx hy hr h.scale_r).1 s
  exact not_le.1 fun hcon => absurd (h1.1 hcon) (by omega)

/-- At some price the reserves are worth at most the curve fitted to them, with a few units of scale added.
The curve holds about their base there. -/
theorem Frame.Found.worth (hf : f.Fits K a b ε G H l u τ) (h : f.Found x y T r k tk) (hx : 0 < x)
    (hy : 0 < y) (hr : r ≤ K.n) (hk : k ≤ K.n) {B δ : ℚ} (hδ : 0 < δ)
    (hB : claimLoss ε l u T + 3 * (G * u + H / l) + δ ≤ B) (deep : 11 * B ^ 2 ≤ δ * (T * τ)) :
    ∃ p, 0 < p ∧ (y : ℚ) + p ^ 2 * x ≤
        (T + 1 + (7 / 2 * (G * u + H / l) + 3 * claimLoss ε l u T + δ / 4) / τ) * K.V p ∧
      |T * K.X p - x| * p ≤
        G * u + 2 * (1 + (7 / 2 * (G * u + H / l) + 3 * claimLoss ε l u T + δ / 4) / τ) := by
  have hK := hf.valid
  have hw := hf.within
  have hl := hw.l_pos
  have hu := hw.u_pos
  obtain ⟨he, hG, hH⟩ := hf.errors
  have hτ := hf.tail_pos
  have hT : (0 : ℚ) < T := by exact_mod_cast h.pos
  have hM := two_le_errors hl hw.l_le hG hH
  have hc0 := claimLoss_nonneg he hl hw.l_le hT.le
  have hm : G * u ≤ G * u + H / l := le_add_of_nonneg_right (by positivity)
  have hGu : 0 ≤ G * u := by positivity
  have hRT := hf.rounded T h.accepts
  have hRk := hf.rounded tk h.accepts_k
  have hle : (T : ℚ) ≤ tk := by exact_mod_cast h.le
  have hxq : (0 : ℚ) < x := by exact_mod_cast hx
  -- The claims' error is `s` per unit of scale.
  have hs : ∀ t, claimLoss ε l u t = claimLoss ε l u 1 * t := by intro t; unfold claimLoss; ring
  have hs0 : 0 ≤ claimLoss ε l u 1 := claimLoss_nonneg he hl hw.l_le (by norm_num)
  have hW : ε * (T + 1) * u + ε * (T + 1) / l = claimLoss ε l u 1 * (T + 1) := by
    unfold claimLoss; ring
  rw [hs T] at hB hc0 ⊢
  generalize hs1 : claimLoss ε l u 1 = s at *
  generalize G * u + H / l = M at *
  have hlarge := large_of_deep hδ (by linarith) deep
  have hsτ : 11 * s ≤ τ := by
    refine le_of_mul_le_mul_right ?_ hT
    linarith
  have hτ1 : τ ≤ 1 := (hf.tail_le 0 (Nat.zero_le _)).trans (hf.whole 0 (Nat.zero_le _))
  have hA : T * τ ≤ (T + 1) * K.c r := mul_le_mul (by linarith) (hf.tail_le r hr) hτ.le (by linarith)
  have hA0 : 0 < ((T : ℚ) + 1) * K.c r := (mul_pos hT hτ).trans_le hA
  have hg : 0 ≤ ε * ((T : ℚ) + 1) := by positivity
  have ho := hf.off hr (t := (T : ℚ) + 1) (by linarith)
  have hshort := h.short hf hx hy hr (Nat.lt_succ_self T)
  push_cast at hshort
  -- One unit of scale holds at most two units of base, at the price's weight.
  have hX : ∀ p, 0 < p → 0 ≤ K.X p * p ∧ K.X p * p ≤ 2 := by
    intro p hp
    have h1 := hf.worth_le hp
    unfold Shape.V at h1
    refine ⟨(mul_pos (hK.X_pos p hp) hp).le, le_of_mul_le_mul_right ?_ hp⟩
    linarith [hK.Y_pos p hp]
  have hR : G * u + 2 + s * (T + 1) ≤ B := by linarith
  have hR0 : 0 ≤ G * u + 2 + s * (T + 1) := by positivity
  have hR2 : 2 * (G * u + 2 + s * (T + 1)) ^ 2 / ((T + 1) * K.c r) ≤ 2 / 11 * δ := by
    rw [div_le_iff₀ hA0]
    have h1 := pow_le_pow_left₀ hR0 hR 2
    have h3 := mul_le_mul_of_nonneg_left hA hδ.le
    linarith
  by_cases hfar : r + 1 = k
  · -- The tie-break kept the smaller scale, and the reserves lie past region `r`.
    have hrn : r < K.n := by omega
    have hP := hK.price_pos r hrn
    have hPu := hw.upper r hrn
    have hregion := h.region
    have h3 : T * K.X (K.price r) ≤ x + G := hRT.place_lower (by omega)
    have h4 : x ≤ tk * K.X (K.price r) + G := by
      have := hRk.place_upper (x := x) (by rw [h.region_k]; exact hrn)
      rwa [h.region_k] at this
    have htk : 0 < tk := h.pos.trans_le h.le
    have htkq : (0 : ℚ) < tk := by exact_mod_cast htk
    have hreach := ((hf.scale x y k tk hx hy hk h.scale_k).1 tk).2 le_rfl
    have hin := hf.inside hx hy hk h.scale_k htk htkq.le le_rfl
    have hinP : K.In k (K.price r) := by
      have := hK.in_upper (i := k) (by omega) hk
      rwa [show k - 1 = r by omega] at this
    have hv := hf.value hk htkq hreach hin.1 hinP
    rw [hs] at hv
    obtain ⟨h5, h6⟩ := ho.worth_of_far (m := G * u + 2) (S := s * tk) (G := G) hK hw hrn hg hg (by linarith)
      (by linarith) (by positivity) hτ (fun p hp => (hf.tail p hp).2) hA0 hshort (by
        have h7 := mul_le_mul_of_nonneg_right h3 hP.le
        have h8 := mul_le_mul_of_nonneg_left hPu (show 0 ≤ G by linarith)
        have h9 := (hX _ hP).2
        linarith) h4 hv (by rw [hW]; linarith)
    rw [hW] at h5 h6
    generalize 2 * (G * u + 2 + s * (T + 1)) ^ 2 / ((T + 1) * K.c r) = R2 at *
    suffices h7 : (G * u + 2 + G * u + s * (T + 1) + R2 + s * tk) / τ ≤ (7 / 2 * M + 3 * (s * T) + δ / 4) / τ by
      refine ⟨K.price r, hP, h6.trans (mul_le_mul_of_nonneg_right (by linarith) (hK.V_pos hP).le), ?_⟩
      -- The base lies between what the two scales hold at the boundary.
      have h8 : (tk : ℚ) - T ≤ 1 + (7 / 2 * M + 3 * (s * T) + δ / 4) / τ := by
        have := (le_div_iff₀ hτ).2 h5
        linarith
      obtain ⟨h9, h10⟩ := hX _ hP
      have h11 := mul_le_mul h8 h10 h9 (by
        have : 0 ≤ (7 / 2 * M + 3 * (s * T) + δ / 4) / τ := div_nonneg (by linarith) hτ.le
        linarith)
      have h12 := mul_le_mul_of_nonneg_right h3 hP.le
      have h13 := mul_le_mul_of_nonneg_right h4 hP.le
      have h14 := mul_le_mul_of_nonneg_left hPu (show 0 ≤ G by linarith)
      have h15 : 0 ≤ (7 / 2 * M + 3 * (s * T) + δ / 4) / τ := div_nonneg (by linarith) hτ.le
      rw [← abs_of_pos hP, ← abs_mul, abs_of_pos hP]
      exact abs_le.2 ⟨by linarith, by linarith⟩
    -- The larger root's own claims are off by no more than the rest.
    have h7 : 11 * (s * (tk - (T + 1))) ≤ G * u + 2 + G * u + s * (T + 1) + R2 + s * tk ∨ (tk : ℚ) ≤ T + 1 := by
      rcases le_total ((T : ℚ) + 1) tk with h8 | h8
      · have := mul_le_mul_of_nonneg_right hsτ (sub_nonneg.2 h8)
        exact .inl (by linarith)
      · exact .inr h8
    have h8 : G * u + 2 + G * u + s * (T + 1) + R2 + s * tk ≤ 7 / 2 * M + 3 * (s * T) + δ / 4 := by
      rcases h7 with h7 | h7
      · linarith
      · have := mul_le_mul_of_nonneg_left h7 hs0
        linarith
    exact div_le_div_of_nonneg_right h8 hτ.le
  · -- The reserves are in region `r`, up to rounding.
    have hnear : (r = k ∧ tk = T) ∨ k + 1 = r := by
      rcases h.near with h | h | h
      · exact .inl h
      · exact .inr h
      · exact absurd h hfar
    obtain ⟨q, hq, hx'⟩ := hw.exists_price (G := G) (i := r) (x := x) hK hT hr (by linarith) (fun _ => hxq)
      (fun h0 => by
        have h3 : (tk : ℚ) * K.X (K.price (r - 1)) ≤ x + G := hRk.place_lower (by rw [h.region_k]; omega)
        have h4 := hK.X_pos _ (hK.price_pos (r - 1) (by omega))
        exact (mul_le_mul_of_nonneg_right hle h4.le).trans h3)
      (fun hrn => by
        have h3 := hRT.place_upper (x := x) (by rw [h.region]; omega)
        rw [h.region] at h3
        have h4 : K.X (K.price k) ≤ K.X (K.price r) :=
          hK.X_anti (hK.price_pos r hrn) (hK.price_anti k r (by omega) hrn)
        have := mul_le_mul_of_nonneg_left h4 hT.le
        linarith)
    have hq0 := hq.pos
    obtain ⟨h3, h4⟩ := hX q hq0
    have h5 : |((T : ℚ) + 1) * K.X q - x| * q ≤ G * u + 2 := by
      have e : ((T : ℚ) + 1) * K.X q - x = (T * K.X q - x) + K.X q := by ring
      have h6 := mul_le_mul_of_nonneg_right (abs_add_le (T * K.X q - x) (K.X q)) hq0.le
      rw [abs_of_pos (hK.X_pos q hq0)] at h6
      rw [e]
      linarith
    have h6 := ho.worth_of_near hK hw hr hg hg hA0 hq h5 hshort (by rw [hW]; linarith)
    rw [hW] at h6
    have h15 : 0 ≤ (7 / 2 * M + 3 * (s * T) + δ / 4) / τ := div_nonneg (by linarith) hτ.le
    refine ⟨q, hq0, h6.trans ?_, by linarith⟩
    have h7 : τ * q ≤ K.V q := by
      have h8 := (hf.tail q hq0).2
      have h9 := mul_nonneg (sq_nonneg q) (hK.X_pos q hq0).le
      unfold Shape.V; linarith
    have h8 : 2 * (G * u + 2 + s * (T + 1)) ^ 2 / ((T + 1) * K.c r) + s * (T + 1) ≤
        7 / 2 * M + 3 * (s * T) + δ / 4 := by linarith
    have h9 := mul_le_mul_of_nonneg_right h8 hq0.le
    have h10 := mul_le_mul_of_nonneg_left h7 h15
    have e : (7 / 2 * M + 3 * (s * T) + δ / 4) / τ * (τ * q) = (7 / 2 * M + 3 * (s * T) + δ / 4) * q := by
      field_simp
    linarith

/-- A curve that the same reserves back is at most this much larger than the one fitted to them. -/
theorem Frame.Found.scale_le (hf : f.Fits K a b ε G H l u τ) (h : f.Found x y T r k tk) (hx : 0 < x)
    (hy : 0 < y) (hr : r ≤ K.n) (hk : k ≤ K.n) {B δ : ℚ} (hδ : 0 < δ)
    (hB : claimLoss ε l u T + 3 * (G * u + H / l) + δ ≤ B) (deep : 11 * B ^ 2 ≤ δ * (T * τ)) {t E : ℚ}
    (hE : 0 ≤ E) (hb : K.Backed t E x y) :
    t ≤ T + 1 + (7 / 2 * (G * u + H / l) + 3 * claimLoss ε l u T + δ / 4 + E / 2) / τ := by
  obtain ⟨p, hp, h1, -⟩ := h.worth hf hx hy hr hk hδ hB deep
  have hτ := hf.tail_pos
  have h2 := hb p hp
  have hV := hf.valid.V_pos hp
  have h3 := hf.le_worth hp
  have h4 := mul_le_mul_of_nonneg_left h3 (show 0 ≤ E / 2 / τ by positivity)
  have e : E / 2 / τ * (2 * τ * p) = E * p := by field_simp
  refine le_of_mul_le_mul_right ?_ hV
  rw [add_div, ← add_assoc]
  linarith

/-! ## How large the reserves must be -/

/-- Claims of a region at scale one, against the ends of the price range. -/
theorem Frame.Fits.claims_le (hf : f.Fits K a b ε G H l u τ) {i : ℕ} (hi : i ≤ K.n) :
    a i ≤ 2 / l + ε ∧ b i ≤ 2 * u + ε := by
  have hK := hf.valid
  have hl := hf.within.l_pos
  have hu := hf.within.u_pos
  have hτ := hf.tail_pos
  have ho := hf.claims i hi
  have ha := (abs_le.1 ho.base).2
  have hb := (abs_le.1 ho.quote).2
  have he := hf.errors.1
  have hci := hK.c_pos i hi
  have hXY : ∀ p, 0 < p → K.X p ≤ 2 / p ∧ K.Y p ≤ 2 * p := by
    intro p hp
    have h1 := hf.worth_le hp
    unfold Shape.V at h1
    have h2 := hK.X_pos p hp
    have h3 := hK.Y_pos p hp
    have h4 : 0 < p ^ 2 * K.X p := by positivity
    refine ⟨?_, by linarith⟩
    rw [le_div_iff₀ hp]
    refine le_of_mul_le_mul_right ?_ hp
    linarith
  constructor
  · rcases Nat.eq_zero_or_pos i with h0 | h0
    · rw [ho.first h0]; positivity
    · have hin := hK.in_upper h0 hi
      have h1 := hK.X_eq i hi _ hin
      have h2 := (hXY _ hin.pos).1
      have h3 : 0 < K.c i / K.price (i - 1) := div_pos hci hin.pos
      have h4 : 2 / K.price (i - 1) ≤ 2 / l :=
        div_le_div_of_nonneg_left (by norm_num) hl (hf.within.lower _ (by omega))
      linarith
  · rcases hi.eq_or_lt with h0 | h0
    · rw [ho.last h0]; positivity
    · have hin := hK.in_lower h0
      have h1 := hK.Y_eq i hi _ hin
      have h2 := (hXY _ hin.pos).2
      have h3 : 0 < K.c i * K.price i := mul_pos hci hin.pos
      have h4 := hf.within.upper _ h0
      linarith

/-- Reserves of a few multiples of `F` on both sides put the scale at `F` or more. -/
theorem Frame.Found.deep (hf : f.Fits K a b ε G H l u τ) (h : f.Found x y T r k tk) (hr : r ≤ K.n) {F : ℕ}
    (hF : 0 < F) (hx : F * (3 / l + ε) ≤ x) (hy : F * (3 * u + ε) ≤ y) : F ≤ T := by
  by_contra hcon
  rw [not_le] at hcon
  have hl := hf.within.l_pos
  have hu := hf.within.u_pos
  have he := hf.errors.1
  have hFq : (0 : ℚ) < F := by exact_mod_cast hF
  have hx0 : 0 < x := by
    have : (0 : ℚ) < x := lt_of_lt_of_le (by positivity) hx
    exact_mod_cast this
  have hy0 : 0 < y := by
    have : (0 : ℚ) < y := lt_of_lt_of_le (by positivity) hy
    exact_mod_cast this
  have h1 := h.short hf hx0 hy0 hr hcon
  obtain ⟨h2, h3⟩ := hf.claims_le hr
  have h4 := mul_le_mul_of_nonneg_left h2 hFq.le
  have h5 := mul_le_mul_of_nonneg_left h3 hFq.le
  have e1 : (F : ℚ) * (3 / l + ε) - F * (2 / l + ε) = F / l := by ring
  have e2 : (F : ℚ) * (3 * u + ε) - F * (2 * u + ε) = F * u := by ring
  have h6 : (F : ℚ) / l * (F * u) ≤ ((x : ℚ) - F * a r) * (y - F * b r) :=
    mul_le_mul (by linarith) (by linarith) (by positivity) (le_trans (by positivity) (show F / l ≤ _ by linarith))
  have h7 : ((F : ℚ) * K.c r) ^ 2 ≤ F ^ 2 := by
    rw [mul_pow]
    have hc := hf.valid.c_pos r hr
    have : K.c r ^ 2 ≤ 1 := pow_le_one₀ hc.le (hf.whole r hr)
    exact mul_le_of_le_one_right (by positivity) this
  have h8 : (F : ℚ) ^ 2 ≤ F / l * (F * u) := by
    have : (F : ℚ) / l * (F * u) = F ^ 2 * (u / l) := by ring
    rw [this]
    exact le_mul_of_one_le_right (by positivity) ((one_le_div hl).2 hf.within.l_le)
  linarith

end Native

end Dusk
