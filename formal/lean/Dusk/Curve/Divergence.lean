import Dusk.Arithmetic.LimbWide

/-!
# `capped_divergence_outward_raw` (`transitions/amm/fees.rs`, commit `6cca9378`)

The divergence fee's marginal rate at an outward displacement `o` from a center `C` is read
through the Q48 fraction `f = ⌊o · 2^48 / (C + o)⌋`:
`rate = min(⌊shape(f) · 4c / (3 · 2^48)⌋, u64::MAX)` with
`shape(f) = ⌊⌊f² / 2^48⌋ · (3 · 2^48 - f) / (2^48 - f)⌋`
(`uncapped_divergence_marginal_rate_raw_nad`). `capped_divergence_outward_raw` binary-searches
the 48-bit fraction on cross products and returns the displacement in closed form.

* `rate_eq`: the rate function, with its checked operations, is the formula above for every
  `u64` center `C ≥ 1`, displacement and coefficient; it never errs there.
* `within_iff`: the search's test `within_cap(f)` holds exactly when the rate at `f` is at
  most the cap (for a cap below `u64::MAX`), its saturating limit included.
* `within_antitone`: the test only fails further out, because the shape only grows.
* `search_spec`: the search ends within 48 halvings on the least fraction not within the cap.
* **`cappedOutward_spec`**: the result `r` is the largest displacement within the cap: every
  `u64` displacement `o ≤ r` has `rate ≤ cap`, and if `r < u64::MAX` the next one has
  `rate > cap`. It never panics (its `- 1` cannot underflow for `C ≥ 1`).
-/

namespace Dusk

namespace Divergence

/-- `Q48`. -/
abbrev Q : ℕ := 2 ^ 48

/-- The shape of the rate at a Q48 fraction. -/
def shape (f : ℕ) : ℕ := f * f / Q * (3 * Q - f) / (Q - f)

/-- The rate at a Q48 fraction, for a coefficient `c`. -/
def rateOf (c f : ℕ) : ℕ :=
  if shape f * (4 * c) < 2 ^ 128 then min (shape f * (4 * c) / (3 * Q)) (2 ^ 64 - 1)
  else 2 ^ 64 - 1

/-- `uncapped_divergence_marginal_rate_raw_nad(center, outward, coefficient)`.
`div_rem_native(x, y).0` is `x / y` (`Limb.divRemNative_eq`). -/
def rate (center o c : ℕ) : Res ℕ :=
  if o = 0 ∨ c = 0 then .ok 0
  else
    cadd 128 center o >>= fun endpoint =>
    let f := shl 128 o 48 / endpoint
    cmul 128 f f >>= fun ff =>
    csub Q f >>= fun cf =>
    require (0 < cf) >>= fun _ =>
    cmul 128 Q 3 >>= fun q3 =>
    csub q3 f >>= fun slope =>
    cmul 128 (ff / Q) slope >>= fun num =>
    cmul 128 c 4 >>= fun c4 =>
    if num / cf * c4 < 2 ^ 128 then .ok (min (num / cf * c4 / (3 * Q)) (2 ^ 64 - 1))
    else .ok (2 ^ 64 - 1)

/-- The Q48 fraction of a displacement. -/
def fraction (center o : ℕ) : ℕ := o * Q / (center + o)

theorem fraction_lt {center o : ℕ} (hc : 0 < center) : fraction center o < Q := by
  unfold fraction
  rw [Nat.div_lt_iff_lt_mul (by omega)]
  calc o * Q < (center + o) * Q := Nat.mul_lt_mul_of_pos_right (by omega) (by positivity)
    _ = Q * (center + o) := Nat.mul_comm _ _

/-- **The rate function is the formula**, with no error, for `u64` inputs and `C ≥ 1`. -/
theorem rate_eq {center o c : ℕ} (hc : 0 < center) (hC : center < 2 ^ 64) (ho : o < 2 ^ 64)
    (hk : c < 2 ^ 64) :
    rate center o c = .ok (if o = 0 ∨ c = 0 then 0 else rateOf c (fraction center o)) := by
  unfold rate
  by_cases h0 : o = 0 ∨ c = 0
  · rw [ite_eq_left h0, ite_eq_left h0]
  rw [ite_eq_right h0, ite_eq_right h0, cadd_ok (by omega), Res.ok_bind]
  dsimp only
  have hf' : fraction center o < Q := fraction_lt hc
  rw [shl_of_lt (by omega : o * 2 ^ 48 < 2 ^ 128)]
  have e : o * 2 ^ 48 / (center + o) = fraction center o := rfl
  rw [e]
  generalize fraction center o = f at *
  rw [cmul_ok (by nlinarith), Res.ok_bind, csub_ok hf'.le, Res.ok_bind,
    require_of (by omega), Res.ok_bind, cmul_ok (by norm_num), Res.ok_bind,
    csub_ok (by omega), Res.ok_bind]
  have hsq : f * f / Q < Q := by
    rw [Nat.div_lt_iff_lt_mul (by positivity)]; exact Nat.mul_lt_mul'' hf' hf'
  rw [cmul_ok (by
      calc f * f / Q * (Q * 3 - f) ≤ Q * (Q * 3) := Nat.mul_le_mul hsq.le (Nat.sub_le _ _)
        _ < 2 ^ 128 := by norm_num), Res.ok_bind, cmul_ok (by omega), Res.ok_bind]
  unfold rateOf shape
  rw [show Q * 3 = 3 * Q by ring, show c * 4 = 4 * c by ring]
  split <;> rfl

/-! ## The search's test -/

/-- `shape_limit`: `div_rem_native((cap + 1) * 3 * Q48 - 1, 4 * coefficient).0 + 1`. -/
def limit (c cap : ℕ) : ℕ := ((cap + 1) * 3 * Q - 1) / (4 * c) + 1

/-- `within_cap(fraction)`: `squared * (3·Q - f) < limit * (Q - f)`, the right side exact
when the limit fits `u64` and saturating otherwise. -/
def withinCap (lim f : ℕ) : Bool :=
  decide (f * f / Q * (3 * Q - f) <
    (if lim < 2 ^ 64 then lim * (Q - f) else min (lim * (Q - f)) (2 ^ 128 - 1)))

/-- The saturating limit decides like the exact one: the numerator is below `2^98`. -/
theorem withinCap_iff {lim f : ℕ} (hf : f < Q) :
    withinCap lim f = true ↔ shape f < lim := by
  unfold withinCap shape
  rw [decide_eq_true_iff]
  have hnum : f * f / Q * (3 * Q - f) < 2 ^ 128 - 1 := by
    have hsq : f * f / Q < Q := by
      rw [Nat.div_lt_iff_lt_mul (by positivity)]; exact Nat.mul_lt_mul'' hf hf
    calc f * f / Q * (3 * Q - f) ≤ Q * (3 * Q) := Nat.mul_le_mul hsq.le (Nat.sub_le _ _)
      _ < 2 ^ 128 - 1 := by norm_num
  have hexact : (f * f / Q * (3 * Q - f) <
      (if lim < 2 ^ 64 then lim * (Q - f) else min (lim * (Q - f)) (2 ^ 128 - 1))) ↔
      f * f / Q * (3 * Q - f) < lim * (Q - f) := by
    split
    · rfl
    · constructor
      · intro h; exact lt_of_lt_of_le h (min_le_left _ _)
      · intro h; exact lt_min h hnum
  rw [hexact, Nat.div_lt_iff_lt_mul (by omega)]

/-- **The test is the cap.** For a coefficient `c ≥ 1` and a cap below `u64::MAX`,
`within_cap(f)` holds exactly when the rate at `f` is at most the cap. -/
theorem within_iff {c cap f : ℕ} (hc : 0 < c) (hcap : cap < 2 ^ 64 - 1) (hf : f < Q) :
    withinCap (limit c cap) f = true ↔ rateOf c f ≤ cap := by
  rw [withinCap_iff hf]
  unfold limit rateOf
  have h4 : 0 < 4 * c := by omega
  have hpos : 1 ≤ (cap + 1) * 3 * Q := Nat.one_le_iff_ne_zero.2 (by positivity)
  -- `shape < ⌊(M - 1) / 4c⌋ + 1 ↔ shape · 4c < M`, with `M = (cap + 1) · 3Q`.
  have key : shape f < ((cap + 1) * 3 * Q - 1) / (4 * c) + 1 ↔
      shape f * (4 * c) < (cap + 1) * 3 * Q := by
    rw [Nat.lt_succ_iff, Nat.le_div_iff_mul_le h4]
    omega
  rw [key]
  have hdiv : shape f * (4 * c) < (cap + 1) * 3 * Q ↔ shape f * (4 * c) / (3 * Q) ≤ cap := by
    rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul (by positivity)]
    constructor <;> intro h <;> nlinarith
  rw [hdiv]
  by_cases hbig : shape f * (4 * c) < 2 ^ 128
  · rw [ite_eq_left hbig]
    constructor
    · intro h; exact le_trans (min_le_left _ _) h
    · intro h
      rcases le_total (shape f * (4 * c) / (3 * Q)) (2 ^ 64 - 1) with h' | h'
      · rwa [min_eq_left h'] at h
      · rw [min_eq_right h'] at h; omega
  · rw [ite_eq_right hbig]
    constructor
    · intro h
      exfalso
      have : shape f * (4 * c) < (cap + 1) * 3 * Q := by
        rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul (by positivity)] at h; nlinarith
      have : (cap + 1) * 3 * Q < 2 ^ 128 := by
        calc (cap + 1) * 3 * Q ≤ 2 ^ 64 * 3 * Q := by
              apply Nat.mul_le_mul_right; apply Nat.mul_le_mul_right; omega
          _ < 2 ^ 128 := by norm_num
      omega
    · intro h; omega

/-- The shape only grows with the fraction. -/
theorem shape_mono {f g : ℕ} (hfg : f ≤ g) (hg : g < Q) : shape f ≤ shape g := by
  unfold shape
  have hs : f * f / Q ≤ g * g / Q := Nat.div_le_div_right (Nat.mul_le_mul hfg hfg)
  have hcross : (3 * Q - f) * (Q - g) ≤ (3 * Q - g) * (Q - f) := by
    have e1 : ((3 * Q - f) * (Q - g) : ℕ) = (3 * Q - f : ℤ) * (Q - g) := by
      push_cast [show f ≤ 3 * Q by omega, show g ≤ Q by omega]; ring
    have e2 : ((3 * Q - g) * (Q - f) : ℕ) = (3 * Q - g : ℤ) * (Q - f) := by
      push_cast [show g ≤ 3 * Q by omega, show f ≤ Q by omega]; ring
    have : (3 * Q - f : ℤ) * (Q - g) ≤ (3 * Q - g : ℤ) * (Q - f) := by
      have : (0 : ℤ) ≤ 2 * Q * (g - f) := by
        have : (f : ℤ) ≤ g := by exact_mod_cast hfg
        exact mul_nonneg (by norm_num) (by linarith)
      nlinarith
    exact_mod_cast (e1 ▸ e2 ▸ this)
  -- `a / b ≤ a' / b'` from `a · b' ≤ a' · b`.
  apply (Nat.le_div_iff_mul_le (by omega)).2
  have h1 := Nat.div_mul_le_self (f * f / Q * (3 * Q - f)) (Q - f)
  have h2 : f * f / Q * (3 * Q - f) * (Q - g) ≤ g * g / Q * (3 * Q - g) * (Q - f) := by
    calc f * f / Q * (3 * Q - f) * (Q - g) = f * f / Q * ((3 * Q - f) * (Q - g)) := by ring
      _ ≤ g * g / Q * ((3 * Q - g) * (Q - f)) := Nat.mul_le_mul hs hcross
      _ = g * g / Q * (3 * Q - g) * (Q - f) := by ring
  have h3 : f * f / Q * (3 * Q - f) / (Q - f) * (Q - g) * (Q - f) ≤
      g * g / Q * (3 * Q - g) * (Q - f) := by
    calc f * f / Q * (3 * Q - f) / (Q - f) * (Q - g) * (Q - f)
        = f * f / Q * (3 * Q - f) / (Q - f) * (Q - f) * (Q - g) := by ring
      _ ≤ f * f / Q * (3 * Q - f) * (Q - g) := Nat.mul_le_mul_right _ h1
      _ ≤ _ := h2
  exact Nat.le_of_mul_le_mul_right h3 (by omega)

/-- **The test only fails further out.** -/
theorem within_antitone {lim f g : ℕ} (hfg : f ≤ g) (hg : g < Q) (h : withinCap lim g = true) :
    withinCap lim f = true := by
  rw [withinCap_iff (by omega)] at h ⊢
  exact lt_of_le_of_lt (shape_mono hfg hg) h

/-! ## The binary search -/

/-- `while above - within > 1 { middle = within + (above - within) / 2; .. }` on
`(within, above)`, returning `above`. Running out of fuel with the test still true is a
panic, so `.ok` from `search _ 48` means at most 48 passes. -/
def search (lim : ℕ) : ℕ → ℕ → ℕ → Res ℕ
  | 0, w, a => if 1 < a - w then .panic else .ok a
  | fuel + 1, w, a =>
    if 1 < a - w then
      if withinCap lim (w + (a - w) / 2) then search lim fuel (w + (a - w) / 2) a
      else search lim fuel w (w + (a - w) / 2)
    else .ok a

/-- **The search finds the least fraction not within the cap**, or `Q` if every fraction
is within it, in at most `fuel` halvings of an interval of length `2 ^ fuel`. -/
theorem search_spec {lim : ℕ} :
    ∀ fuel w a, w < a → a ≤ Q → a - w ≤ 2 ^ fuel → withinCap lim w = true →
      (a = Q ∨ withinCap lim a = false) →
      ∃ b, search lim fuel w a = .ok b ∧ 0 < b ∧ b ≤ Q ∧ withinCap lim (b - 1) = true ∧
        (b = Q ∨ withinCap lim b = false) := by
  intro fuel
  induction fuel with
  | zero =>
    intro w a hwa haQ hlen hw ha
    have : a = w + 1 := by rw [pow_zero] at hlen; omega
    subst this
    refine ⟨w + 1, by unfold search; rw [ite_eq_right (by omega)], by omega, haQ, ?_, ha⟩
    simpa using hw
  | succ f ih =>
    intro w a hwa haQ hlen hw ha
    unfold search
    by_cases hgap : 1 < a - w
    · rw [ite_eq_left hgap]
      have hm1 : w < w + (a - w) / 2 := by omega
      have hm2 : w + (a - w) / 2 < a := by omega
      by_cases hm : withinCap lim (w + (a - w) / 2) = true
      · rw [ite_eq_left hm]
        exact ih _ _ hm2 haQ (by rw [pow_succ] at hlen; omega) hm ha
      · rw [ite_eq_right hm]
        exact ih _ _ hm1 (by omega) (by rw [pow_succ] at hlen; omega) hw
          (Or.inr (by simpa using hm))
    · rw [ite_eq_right hgap]
      have : a = w + 1 := by omega
      subst this
      exact ⟨w + 1, rfl, by omega, haQ, by simpa using hw, ha⟩

/-! ## The whole function -/

/-- `capped_divergence_outward_raw` with `fuel` passes allowed to the search. -/
def cappedOutwardWith (fuel center c cap : ℕ) : Res ℕ :=
  search (limit c cap) fuel 0 Q >>= fun above =>
  if above = Q then .ok (2 ^ 64 - 1)
  else
    psub (above * center) 1 >>= fun x =>
    .ok (if x / (Q - above) < 2 ^ 64 then x / (Q - above) else 2 ^ 64 - 1)

/-- `capped_divergence_outward_raw(center, coefficient, marginal_cap)`: 48 passes. -/
def cappedOutward (center c cap : ℕ) : Res ℕ := cappedOutwardWith 48 center c cap

/-- The closed form: `⌊o · Q / (C + o)⌋ < b` exactly for `o ≤ ⌊(b·C - 1) / (Q - b)⌋`. -/
theorem fraction_lt_iff {center o b : ℕ} (hc : 0 < center) (hb : 0 < b) (hbQ : b < Q) :
    fraction center o < b ↔ o ≤ (b * center - 1) / (Q - b) := by
  unfold fraction
  rw [Nat.div_lt_iff_lt_mul (by omega), Nat.le_div_iff_mul_le (by omega)]
  have hbc : 1 ≤ b * center := Nat.one_le_iff_ne_zero.2 (by positivity)
  have e : b * (center + o) = b * center + b * o := by ring
  have e2 : o * (Q - b) = o * Q - o * b := Nat.mul_sub _ _ _
  have e3 : o * b ≤ o * Q := Nat.mul_le_mul_left _ hbQ.le
  rw [e, e2, mul_comm b o]
  omega

/-- **`capped_divergence_outward_raw` returns the largest displacement within the cap.**
For a center `C ≥ 1`, a coefficient `c ≥ 1` and a cap below `u64::MAX`: the result `r`
satisfies `rate(C, o, c) ≤ cap` for every `u64` displacement `o ≤ r`, and, unless `r` is
`u64::MAX`, `rate(C, r + 1, c) > cap`. The search ends within 48 passes and nothing panics. -/
theorem cappedOutward_spec {center c cap : ℕ} (hc0 : 0 < center) (hC : center < 2 ^ 64)
    (hk0 : 0 < c) (hk : c < 2 ^ 64) (hcap : cap < 2 ^ 64 - 1) :
    ∃ r, cappedOutward center c cap = .ok r ∧
      (∀ o, o < 2 ^ 64 → o ≤ r → ∃ v, rate center o c = .ok v ∧ v ≤ cap) ∧
      (r < 2 ^ 64 - 1 → ∃ v, rate center (r + 1) c = .ok v ∧ cap < v) := by
  have h0 : withinCap (limit c cap) 0 = true := by
    rw [withinCap_iff (by norm_num), show shape 0 = 0 by simp [shape]]
    exact Nat.succ_pos _
  obtain ⟨b, hs, hb0, hbQ, hbw, hbn⟩ :=
    search_spec (lim := limit c cap) 48 0 Q (by norm_num) le_rfl (by norm_num) h0 (Or.inl rfl)
  -- Every fraction below `b` is within the cap; none from `b` on is.
  have below : ∀ f, f < b → rateOf c f ≤ cap := fun f hf =>
    (within_iff hk0 hcap (by omega)).1 (within_antitone (by omega) (by omega) hbw)
  have above : ∀ f, b ≤ f → f < Q → cap < rateOf c f := by
    intro f hbf hf
    rcases hbn with h | h
    · omega
    · by_contra hcon
      rw [not_lt] at hcon
      have := within_antitone (lim := limit c cap) hbf hf ((within_iff hk0 hcap hf).2 hcon)
      rw [h] at this; cases this
  have rate_of : ∀ o, o < 2 ^ 64 → 0 < o → rate center o c = .ok (rateOf c (fraction center o)) :=
    fun o ho hpos => by rw [rate_eq hc0 hC ho hk, ite_eq_right (by omega)]
  have rate_zero : rate center 0 c = .ok 0 := by
    rw [rate_eq hc0 hC (by norm_num) hk, ite_eq_left (Or.inl rfl)]
  have hdef : cappedOutwardWith 48 center c cap = (if b = Q then .ok (2 ^ 64 - 1) else
      psub (b * center) 1 >>= fun x =>
      .ok (if x / (Q - b) < 2 ^ 64 then x / (Q - b) else 2 ^ 64 - 1)) := by
    rw [cappedOutwardWith, hs, Res.ok_bind]
  unfold cappedOutward
  rw [hdef]
  by_cases hQ : b = Q
  · rw [ite_eq_left hQ]
    refine ⟨_, rfl, fun o ho _ => ?_, fun h => by norm_num at h⟩
    rcases Nat.eq_zero_or_pos o with rfl | hpos
    · exact ⟨0, rate_zero, Nat.zero_le _⟩
    · exact ⟨_, rate_of o ho hpos, below _ (by rw [hQ]; exact fraction_lt hc0)⟩
  rw [ite_eq_right hQ]
  have hbQ' : b < Q := lt_of_le_of_ne hbQ hQ
  have hbc : 1 ≤ b * center := Nat.one_le_iff_ne_zero.2 (by positivity)
  rw [psub_ok hbc, Res.ok_bind]
  by_cases hfit : (b * center - 1) / (Q - b) < 2 ^ 64
  · rw [ite_eq_left hfit]
    refine ⟨_, rfl, fun o ho hle => ?_, fun hr => ?_⟩
    · rcases Nat.eq_zero_or_pos o with rfl | hpos
      · exact ⟨0, rate_zero, Nat.zero_le _⟩
      exact ⟨_, rate_of o ho hpos, below _ ((fraction_lt_iff hc0 hb0 hbQ').2 hle)⟩
    · refine ⟨_, rate_of _ (by omega) (Nat.succ_pos _), above _ ?_ (fraction_lt hc0)⟩
      by_contra hcon
      rw [not_le] at hcon
      have := (fraction_lt_iff hc0 hb0 hbQ').1 hcon
      omega
  · rw [ite_eq_right hfit]
    refine ⟨_, rfl, fun o ho hle => ?_, fun hr => by omega⟩
    rcases Nat.eq_zero_or_pos o with rfl | hpos
    · exact ⟨0, rate_zero, Nat.zero_le _⟩
    exact ⟨_, rate_of o ho hpos,
      below _ ((fraction_lt_iff hc0 hb0 hbQ').2 (le_of_lt (lt_of_lt_of_le ho (not_lt.1 hfit))))⟩

end Divergence

end Dusk
