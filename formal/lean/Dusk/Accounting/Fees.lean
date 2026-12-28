import Dusk.Arithmetic.Risk

/-!
# Swap fees

`transitions/amm/fees.rs` and the fee assembly in `transitions/amm/mod.rs`.
-/

namespace Dusk

namespace Fees

/-! ## The divergence potential `F(u) = 4 c u³ / (3 NAD · q (q + u))` -/

/-- The shape `u³ / (q (q + u))` in units of `1 / Q`, as the code truncates it. -/
def shapeQ (Q u q : ℕ) : ℕ := u * u / q * u * Q / (q + u) + u * u % q * Q / q * u / (q + u)

/-- The potential the code returns when it does not saturate. -/
def potentialValue (Q D k u q : ℕ) : ℕ := shapeQ Q u q * k / (Q * D)

/-- `uncapped_divergence_state_potential_raw_saturating`; `none` is the saturated flag. -/
def potential (D u q c : ℕ) : Res (Option ℕ) :=
  if u = 0 ∨ c = 0 then .ok (some 0)
  else
    require (0 < q) >>= fun _ =>
    cadd 64 q u >>= fun e =>
    cmul 128 u u >>= fun square =>
    if square / q / e * u < 2 ^ 128 then
      pmul 128 (square / q % e) u >>= fun product =>
      if square / q / e * u + product / e < 2 ^ 128 then
        cmul 128 (shl 128 (square % q) 64 / q) u >>= fun carried =>
        cadd 128 (shl 128 (product % e) 64 / e) (carried / e) >>= fun fraction =>
        finish D c (square / q / e * u + product / e) fraction
      else .ok none
    else .ok none
where
  /-- Carry the fraction, then multiply by the coefficient. -/
  finish (D c shape fraction : ℕ) : Res (Option ℕ) :=
    if 2 ^ 64 ≤ fraction then
      if shape + 1 < 2 ^ 128 then scale D c (shape + 1) (fraction - 2 ^ 64) else .ok none
    else scale D c shape fraction
  /-- `shape · 4c / D`, split so that no product overflows. -/
  scale (D c shape fraction : ℕ) : Res (Option ℕ) :=
    cmul 128 c 4 >>= fun k =>
    if shape / D * k < 2 ^ 128 then
      cmul 128 (shape % D) k >>= fun product =>
      if shape / D * k + product / D < 2 ^ 128 then
        if fraction * k < 2 ^ 128 then
          cadd 128 (product % D) (fraction * k / 2 ^ 64) >>= fun total =>
          .ok (if shape / D * k + product / D + total / D < 2 ^ 128
            then some (shape / D * k + product / D + total / D) else none)
        else .ok none
      else .ok none
    else .ok none

theorem scale_value {Q D k shape fraction : ℕ} (hQ : 0 < Q) (hD : 0 < D) :
    shape / D * k + shape % D * k / D + (shape % D * k % D + fraction * k / Q) / D =
      (shape * Q + fraction) * k / (Q * D) := by
  have h1 : (shape * Q + fraction) * k / (Q * D) = (shape * k + fraction * k / Q) / D := by
    rw [← Nat.div_div_eq_div_mul]
    congr 1
    rw [show (shape * Q + fraction) * k = Q * (shape * k) + fraction * k by ring, Nat.mul_add_div hQ]
  have h2 : shape * k = D * (shape / D * k + shape % D * k / D) + shape % D * k % D := by
    have a := Nat.div_add_mod shape D
    have b := Nat.div_add_mod (shape % D * k) D
    calc shape * k = (D * (shape / D) + shape % D) * k := by rw [a]
      _ = D * (shape / D * k) + shape % D * k := by ring
      _ = D * (shape / D * k) + (D * (shape % D * k / D) + shape % D * k % D) := by rw [b]
      _ = _ := by ring
  rw [h1, h2]
  generalize shape / D * k + shape % D * k / D = m
  generalize shape % D * k % D = r
  generalize fraction * k / Q = f
  rw [Nat.add_assoc, Nat.mul_add_div hD]

theorem scale_eq {D c shape fraction : ℕ} (hD : 0 < D) (hD' : D ≤ 2 ^ 32) (hc : c * 4 ≤ 2 ^ 64)
    (hf : fraction < 2 ^ 64) :
    potential.scale D c shape fraction =
      .ok (if (shape * 2 ^ 64 + fraction) * (c * 4) / (2 ^ 64 * D) < 2 ^ 128
        then some ((shape * 2 ^ 64 + fraction) * (c * 4) / (2 ^ 64 * D)) else none) := by
  unfold potential.scale
  have hk : c * 4 < 2 ^ 65 := lt_of_le_of_lt hc (by norm_num)
  rw [cmul_ok (lt_of_lt_of_le hk (by norm_num)), Res.ok_bind]
  rw [← scale_value (Q := 2 ^ 64) (by norm_num) hD]
  have hm := Nat.mod_lt shape hD
  have hp : shape % D * (c * 4) < 2 ^ 128 := by
    calc shape % D * (c * 4) < 2 ^ 32 * 2 ^ 65 := Nat.mul_lt_mul'' (lt_of_lt_of_le hm hD') hk
      _ ≤ 2 ^ 128 := by norm_num
  have hfk : fraction * (c * 4) < 2 ^ 128 := by
    calc fraction * (c * 4) ≤ fraction * 2 ^ 64 := Nat.mul_le_mul_left _ hc
      _ < 2 ^ 64 * 2 ^ 64 := Nat.mul_lt_mul_of_pos_right hf (by norm_num)
      _ = 2 ^ 128 := by norm_num
  have hrem : shape % D * (c * 4) % D + fraction * (c * 4) / 2 ^ 64 < 2 ^ 128 := by
    have h1 : shape % D * (c * 4) % D < 2 ^ 32 := lt_of_lt_of_le (Nat.mod_lt _ hD) hD'
    have h2 : fraction * (c * 4) / 2 ^ 64 < 2 ^ 64 := by
      rw [Nat.div_lt_iff_lt_mul (by norm_num), ← pow_add]; exact hfk
    calc _ < 2 ^ 32 + 2 ^ 64 := Nat.add_lt_add h1 h2
      _ ≤ 2 ^ 128 := by norm_num
  generalize hA : shape / D * (c * 4) = A at *
  split
  · rw [cmul_ok hp, Res.ok_bind]
    split
    · rw [cadd_ok hrem, Res.ok_bind]
    · rename_i h
      rw [ite_eq_right (fun h' => h (lt_of_le_of_lt (Nat.le_add_right _ _) h'))]
  · rename_i h
    rw [ite_eq_right (fun h' => h (lt_of_le_of_lt ((Nat.le_add_right _ _).trans (Nat.le_add_right _ _)) h'))]

theorem finish_eq {D c shape f1 f2 : ℕ} (hD : 0 < D) (hD' : D ≤ 2 ^ 32) (hc : c * 4 ≤ 2 ^ 64)
    (h1 : f1 < 2 ^ 64) (h2 : f2 < 2 ^ 64) (hs : shape + 1 < 2 ^ 128) :
    potential.finish D c shape (f1 + f2) =
      .ok (if (shape * 2 ^ 64 + (f1 + f2)) * (c * 4) / (2 ^ 64 * D) < 2 ^ 128
        then some ((shape * 2 ^ 64 + (f1 + f2)) * (c * 4) / (2 ^ 64 * D)) else none) := by
  unfold potential.finish
  by_cases hcarry : 2 ^ 64 ≤ f1 + f2
  · rw [ite_eq_left hcarry, ite_eq_left hs, scale_eq hD hD' hc (by omega)]
    have : (shape + 1) * 2 ^ 64 + (f1 + f2 - 2 ^ 64) = shape * 2 ^ 64 + (f1 + f2) := by
      rw [Nat.add_mul, Nat.one_mul]; omega
    rw [this]
  · rw [ite_eq_right hcarry, scale_eq hD hD' hc (not_le.1 hcarry)]

/-- **Exact description of the potential.** On every `u64` coordinate inside the reserve
range it never fails, saturates exactly when the value leaves `u128`, and otherwise
equals `potentialValue`. -/
theorem potential_eq {D u q c : ℕ} (hD : 0 < D) (hD' : D ≤ 2 ^ 32) (hc : c * 4 ≤ 2 ^ 64)
    (hq : 0 < q) (hqu : q + u < 2 ^ 64) :
    potential D u q c =
      .ok (if potentialValue (2 ^ 64) D (c * 4) u q < 2 ^ 128
        then some (potentialValue (2 ^ 64) D (c * 4) u q) else none) := by
  unfold potential
  by_cases h0 : u = 0 ∨ c = 0
  · rw [ite_eq_left h0]
    have : potentialValue (2 ^ 64) D (c * 4) u q = 0 := by
      unfold potentialValue shapeQ
      rcases h0 with h | h <;> subst h <;> simp
    rw [this, ite_eq_left (by norm_num)]
  rw [ite_eq_right h0, require_of hq, Res.ok_bind, cadd_ok hqu, Res.ok_bind]
  have hu : u < 2 ^ 64 := lt_of_le_of_lt (Nat.le_add_left _ _) hqu
  have hq64 : q < 2 ^ 64 := lt_of_le_of_lt (Nat.le_add_right _ _) hqu
  have e128 : (2 : ℕ) ^ 64 * 2 ^ 64 = 2 ^ 128 := by rw [← pow_add]
  have huu : u * u < 2 ^ 128 := by rw [← e128]; exact Nat.mul_lt_mul'' hu hu
  rw [cmul_ok huu, Res.ok_bind]
  have he : 0 < q + u := by omega
  unfold potentialValue shapeQ
  have hfr := Nat.mod_lt (u * u) hq
  have hfq : u * u / q ≤ u * u := Nat.div_le_self _ _
  generalize hfqd : u * u / q = fq at *
  generalize hfrd : u * u % q = fr at *
  generalize hed : q + u = e at *
  have hm := Nat.mod_lt fq he
  have hrp : fq % e * u < 2 ^ 128 := by rw [← e128]; exact Nat.mul_lt_mul'' (hm.trans hqu) hu
  -- `shape₀ = fq · u / e` exactly.
  have hdm := Nat.div_add_mod fq e
  have hfqu : fq * u = e * (fq / e * u) + fq % e * u := by
    calc fq * u = (e * (fq / e) + fq % e) * u := by rw [hdm]
      _ = _ := by ring
  have hshape : fq / e * u + fq % e * u / e = fq * u / e := by rw [hfqu, Nat.mul_add_div he]
  have hsr : fq % e * u % e = fq * u % e := by rw [hfqu, Nat.mul_add_mod]
  have hue : u ≤ e := by omega
  have hsle : fq * u / e ≤ fq := Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right _ hue)
  have hslt : fq * u / e < 2 ^ 128 := lt_of_le_of_lt (hsle.trans hfq) huu
  rw [ite_eq_left (lt_of_le_of_lt (Nat.le_add_right _ _) (hshape ▸ hslt)), pmul_ok hrp, Res.ok_bind,
    hshape, hsr, ite_eq_left hslt]
  have hsrl := Nat.mod_lt (fq * u) he
  have s1 : fr * 2 ^ 64 < 2 ^ 128 := by
    rw [← e128]; exact Nat.mul_lt_mul_of_pos_right (hfr.trans hq64) (by norm_num)
  have s2 : fq * u % e * 2 ^ 64 < 2 ^ 128 := by
    rw [← e128]; exact Nat.mul_lt_mul_of_pos_right (hsrl.trans hqu) (by norm_num)
  have c1 : fr * 2 ^ 64 / q < 2 ^ 64 := by
    rw [Nat.div_lt_iff_lt_mul hq, mul_comm]
    exact Nat.mul_lt_mul_of_pos_left hfr (by norm_num)
  have c2 : fr * 2 ^ 64 / q * u < 2 ^ 128 := by rw [← e128]; exact Nat.mul_lt_mul'' c1 hu
  have c3 : fq * u % e * 2 ^ 64 / e < 2 ^ 64 := by
    rw [Nat.div_lt_iff_lt_mul he, mul_comm]
    exact Nat.mul_lt_mul_of_pos_left hsrl (by norm_num)
  have c4 : fr * 2 ^ 64 / q * u / e < 2 ^ 64 := by
    rw [Nat.div_lt_iff_lt_mul he]; exact Nat.mul_lt_mul_of_lt_of_le c1 hue (by omega)
  rw [shl_of_lt s1, shl_of_lt s2, cmul_ok c2, Res.ok_bind,
    cadd_ok (lt_trans (Nat.add_lt_add c3 c4) (by norm_num)), Res.ok_bind]
  -- The Q64 shape is `shape₀ · Q + fraction`.
  have hT : fq * u * 2 ^ 64 / e = fq * u / e * 2 ^ 64 + fq * u % e * 2 ^ 64 / e := by
    have h := Nat.div_add_mod (fq * u) e
    calc fq * u * 2 ^ 64 / e = (e * (fq * u / e) + fq * u % e) * 2 ^ 64 / e := by rw [h]
      _ = (e * (fq * u / e * 2 ^ 64) + fq * u % e * 2 ^ 64) / e := by ring_nf
      _ = _ := by rw [Nat.mul_add_div he]
  rw [hT, Nat.add_assoc]
  have hshape1 : fq * u / e + 1 < 2 ^ 128 := by
    -- `u² + 1 < 2¹²⁸` because `u + 1 ≤ 2⁶⁴`.
    have h3 : (u + 1) * (u + 1) ≤ 2 ^ 128 := by rw [← e128]; exact Nat.mul_le_mul hu hu
    have h4 : (u + 1) * (u + 1) = u * u + 2 * u + 1 := by ring
    have h5 : 0 < u := Nat.pos_of_ne_zero (fun h => h0 (Or.inl h))
    exact lt_of_lt_of_le (by omega) h3
  exact finish_eq hD hD' hc c3 c4 hshape1

/-- The truncated shape is below the exact one by less than three units of `1 / Q`. -/
theorem shapeQ_bounds {Q u q : ℕ} (hq : 0 < q) :
    shapeQ Q u q * (q * (q + u)) ≤ u * u * u * Q ∧
      u * u * u * Q < (shapeQ Q u q + 3) * (q * (q + u)) := by
  unfold shapeQ
  have he : 0 < q + u := by omega
  have h0 := Nat.div_add_mod (u * u) q
  have hr := Nat.mod_lt (u * u) hq
  generalize u * u / q = a at *
  generalize u * u % q = r at *
  have ha1 := Nat.div_mul_le_self (a * u * Q) (q + u)
  have ha2 := Nat.lt_div_mul_add (a := a * u * Q) he
  generalize a * u * Q / (q + u) = x at *
  have hb1 := Nat.div_mul_le_self (r * Q) q
  have hb2 := Nat.lt_div_mul_add (a := r * Q) hq
  generalize r * Q / q = y at *
  have hc1 := Nat.div_mul_le_self (y * u) (q + u)
  have hc2 := Nat.lt_div_mul_add (a := y * u) he
  generalize y * u / (q + u) = z at *
  have hN : u * u * u * Q = q * (a * u * Q) + r * Q * u := by rw [← h0]; ring
  rw [hN]
  constructor
  · calc (x + z) * (q * (q + u)) = q * (x * (q + u)) + q * (z * (q + u)) := by ring
      _ ≤ q * (a * u * Q) + q * (y * u) := by gcongr
      _ = q * (a * u * Q) + y * q * u := by ring
      _ ≤ q * (a * u * Q) + r * Q * u := by gcongr
  · have h1 : q * (a * u * Q) < q * (x * (q + u) + (q + u)) := Nat.mul_lt_mul_of_pos_left ha2 hq
    have h2 : r * Q * u ≤ (y * q + q) * u := Nat.mul_le_mul_right _ hb2.le
    have h3 : q * (y * u) ≤ q * (z * (q + u) + (q + u)) := Nat.mul_le_mul_left _ hc2.le
    calc q * (a * u * Q) + r * Q * u
        < q * (x * (q + u) + (q + u)) + (y * q + q) * u := Nat.add_lt_add_of_lt_of_le h1 h2
      _ = q * (x * (q + u) + (q + u)) + (q * (y * u) + q * u) := by ring
      _ ≤ q * (x * (q + u) + (q + u)) + (q * (z * (q + u) + (q + u)) + q * (q + u)) := by
          gcongr; omega
      _ = (x + z + 3) * (q * (q + u)) := by ring

/-- **The potential never decreases**, so the endpoint difference that is the fee can
never underflow. The hypothesis allows coefficients 3e7 times the configured maximum. -/
theorem potentialValue_mono {Q D k u v q : ℕ} (hQ : 0 < Q) (hD : 0 < D) (hq : 0 < q)
    (hv : q + v ≤ Q) (hk : ∀ w, w * w < Q → k * w ≤ Q * D) (huv : u ≤ v) :
    potentialValue Q D k u q ≤ potentialValue Q D k v q := by
  unfold potentialValue
  rcases Nat.eq_or_lt_of_le huv with rfl | hlt
  · exact le_rfl
  rcases Nat.eq_zero_or_pos (shapeQ Q u q * k / (Q * D)) with h0 | hpos
  · rw [h0]; exact Nat.zero_le _
  apply Nat.div_le_div_right
  apply Nat.mul_le_mul_right
  have hQD : 0 < Q * D := Nat.mul_pos hQ hD
  have hA : Q * D ≤ shapeQ Q u q * k := by
    have := (Nat.le_div_iff_mul_le hQD).1 hpos
    rwa [Nat.succ_eq_add_one, Nat.zero_add, Nat.one_mul] at this
  obtain ⟨lo, -⟩ := shapeQ_bounds (Q := Q) (u := u) hq
  obtain ⟨-, hi⟩ := shapeQ_bounds (Q := Q) (u := v) hq
  generalize shapeQ Q u q = Tu at *
  generalize shapeQ Q v q = Tv at *
  -- A state with a visible fee satisfies `q (q + u) ≤ Q u²`.
  have hkey : q * (q + u) ≤ Q * (u * u) := by
    rcases lt_or_ge (u * u) Q with hs | hs
    · have h1 : Q * D * (q * (q + u)) ≤ k * u * (Q * (u * u)) := by
        calc Q * D * (q * (q + u)) ≤ Tu * k * (q * (q + u)) := Nat.mul_le_mul_right _ hA
          _ = k * (Tu * (q * (q + u))) := by ring
          _ ≤ k * (u * u * u * Q) := Nat.mul_le_mul_left _ lo
          _ = k * u * (Q * (u * u)) := by ring
      have h2 : k * u * (Q * (u * u)) ≤ Q * D * (Q * (u * u)) := Nat.mul_le_mul_right _ (hk u hs)
      exact Nat.le_of_mul_le_mul_left (h1.trans h2) hQD
    · calc q * (q + u) ≤ Q * Q := Nat.mul_le_mul (by omega) (by omega)
        _ ≤ Q * (u * u) := Nat.mul_le_mul_left _ hs
  by_contra hcon
  push Not at hcon
  -- `N(v) / M(v) - N(u) / M(u) ≥ 2`, but the truncations differ by less.
  obtain ⟨d, rfl⟩ : ∃ d, v = u + 1 + d := ⟨v - (u + 1), by omega⟩
  have h1 : (Tv + 3) * (q * (q + (u + 1 + d))) ≤ (Tu + 2) * (q * (q + (u + 1 + d))) :=
    Nat.mul_le_mul_right _ (by omega)
  have h2 : (u + 1 + d) * (u + 1 + d) * (u + 1 + d) * Q * (q + u) <
      (Tu + 2) * (q * (q + (u + 1 + d))) * (q + u) :=
    Nat.mul_lt_mul_of_pos_right (lt_of_lt_of_le hi h1) (by omega)
  have h3 : (Tu + 2) * (q * (q + (u + 1 + d))) * (q + u) ≤
      (u * u * u * Q + 2 * (Q * (u * u))) * (q + (u + 1 + d)) := by
    calc (Tu + 2) * (q * (q + (u + 1 + d))) * (q + u)
        = (Tu * (q * (q + u)) + 2 * (q * (q + u))) * (q + (u + 1 + d)) := by ring
      _ ≤ _ := by gcongr
  have h4 := lt_of_lt_of_le h2 h3
  have h5 : (u * u * u * Q + 2 * (Q * (u * u))) * (q + (u + 1 + d)) ≤
      (u + 1 + d) * (u + 1 + d) * (u + 1 + d) * Q * (q + u) := by
    have : (u * u * u + 2 * (u * u)) * (q + (u + 1 + d)) ≤
        (u + 1 + d) * (u + 1 + d) * (u + 1 + d) * (q + u) := by
      have e1 : (u + 1 + d) * (u + 1 + d) * (u + 1 + d) * (q + u) =
          (u * u * u + 2 * (u * u)) * (q + (u + 1 + d)) +
            (q * (u * u + 3 * u + 1 + d * (3 * u * u + 6 * u + 3 + 3 * u * d + 3 * d + d * d)) +
              (u * u + u + d * (2 * u * u * u + 4 * u * u + 3 * u + 3 * u * u * d + 3 * u * d + u * d * d))) := by
        ring
      rw [e1]; exact Nat.le_add_right _ _
    calc _ = Q * ((u * u * u + 2 * (u * u)) * (q + (u + 1 + d))) := by ring
      _ ≤ Q * ((u + 1 + d) * (u + 1 + d) * (u + 1 + d) * (q + u)) := Nat.mul_le_mul_left _ this
      _ = _ := by ring
  omega

/-- The configured maximum coefficient, `100 · NAD`, satisfies the hypothesis. -/
theorem configured_coefficient {c w : ℕ} (hc : c ≤ 100 * 10 ^ 9) (hw : w * w < 2 ^ 64) :
    c * 4 * w ≤ 2 ^ 64 * (3 * 10 ^ 9) := by
  have h1 : w < 2 ^ 32 := by
    by_contra h
    push Not at h
    have : 2 ^ 32 * 2 ^ 32 ≤ w * w := Nat.mul_le_mul h h
    rw [← pow_add] at this
    omega
  calc c * 4 * w ≤ 100 * 10 ^ 9 * 4 * 2 ^ 32 := Nat.mul_le_mul (Nat.mul_le_mul_right _ hc) h1.le
    _ ≤ 2 ^ 64 * (3 * 10 ^ 9) := by norm_num

/-! ## The capped (Huber) potential -/

/-- `PreparedDivergenceStatePotential::state_potential` where nothing saturates: the
uncapped potential up to a threshold, then a straight line at the capped rate. -/
def huber (p : ℕ → ℕ) (threshold cap nad u : ℕ) : ℕ :=
  if u ≤ threshold then p u else p threshold + (u - threshold) * cap / nad

theorem huber_mono {p : ℕ → ℕ} {limit threshold cap nad u v : ℕ}
    (hp : ∀ a b, a ≤ b → b ≤ limit → p a ≤ p b) (ht : threshold ≤ limit) (huv : u ≤ v) (hv : v ≤ limit) :
    huber p threshold cap nad u ≤ huber p threshold cap nad v := by
  unfold huber
  split <;> split
  · exact hp _ _ huv hv
  · exact (hp _ _ (by omega) ht).trans (Nat.le_add_right _ _)
  · omega
  · exact Nat.add_le_add_left (Nat.div_le_div_right (Nat.mul_le_mul_right _ (by omega))) _

/-- `gross_path_divergence_fee_raw`: the charge for moving from `start` to `stop`. -/
def pathFee (P : ℕ → ℕ) (center start stop : ℕ) : ℕ := P (stop - center) - P (start - center)

/-- **Splitting a trade does not change the divergence charge.** -/
theorem pathFee_split {P : ℕ → ℕ} {center a b c limit : ℕ}
    (hP : ∀ x y, x ≤ y → y ≤ limit → P x ≤ P y) (hab : a ≤ b) (hbc : b ≤ c) (hc : c - center ≤ limit) :
    pathFee P center a b + pathFee P center b c = pathFee P center a c := by
  unfold pathFee
  have h1 := hP (a - center) (b - center) (by omega) (by omega)
  have h2 := hP (b - center) (c - center) (by omega) hc
  omega

/-! ## The threshold search -/

/-- The marginal rate at Q48, from the outward fraction `f` of the endpoint. -/
def marginalShape (q f : ℕ) : ℕ := f * f / q * (3 * q - f) / (q - f)

theorem marginalShape_mono {q f g : ℕ} (hfg : f ≤ g) (hg : g < q) :
    marginalShape q f ≤ marginalShape q g := by
  unfold marginalShape
  obtain ⟨m, rfl⟩ : ∃ m, q = g + m := ⟨q - g, by omega⟩
  obtain ⟨d, rfl⟩ : ∃ d, g = f + d := ⟨g - f, by omega⟩
  have hm : 0 < m := by omega
  have e1 : 3 * (f + d + m) - f = 2 * (f + d + m) + (d + m) := by omega
  have e2 : f + d + m - f = d + m := by omega
  have e3 : 3 * (f + d + m) - (f + d) = 2 * (f + d + m) + m := by omega
  have e4 : f + d + m - (f + d) = m := by omega
  rw [e1, e2, e3, e4]
  have hsq : f * f / (f + d + m) ≤ (f + d) * (f + d) / (f + d + m) :=
    Nat.div_le_div_right (Nat.mul_le_mul (by omega) (by omega))
  generalize f * f / (f + d + m) = s at *
  generalize (f + d) * (f + d) / (f + d + m) = t at *
  rw [Nat.le_div_iff_mul_le hm]
  have h1 := Nat.div_mul_le_self (s * (2 * (f + d + m) + (d + m))) (d + m)
  generalize s * (2 * (f + d + m) + (d + m)) / (d + m) = x at *
  -- Compare after multiplying by `d + m`.
  apply Nat.le_of_mul_le_mul_left (c := d + m) _ (by omega)
  calc (d + m) * (x * m) = x * (d + m) * m := by ring
    _ ≤ s * (2 * (f + d + m) + (d + m)) * m := Nat.mul_le_mul_right _ h1
    _ = s * (2 * (f + d + m) * m + (d + m) * m) := by ring
    _ ≤ t * (2 * (f + d + m) * (d + m) + (d + m) * m) := by gcongr; omega
    _ = (d + m) * (t * (2 * (f + d + m) + m)) := by ring

theorem fraction_mono {q center u v : ℕ} (hc : 0 < center) (huv : u ≤ v) :
    u * q / (center + u) ≤ v * q / (center + v) ∧ (0 < q → v * q / (center + v) < q) := by
  constructor
  · rw [Nat.le_div_iff_mul_le (by omega)]
    have h1 := Nat.div_mul_le_self (u * q) (center + u)
    generalize u * q / (center + u) = x at *
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le huv
    apply Nat.le_of_mul_le_mul_left (c := center + u) _ (by omega)
    calc (center + u) * (x * (center + (u + d))) = x * (center + u) * (center + (u + d)) := by ring
      _ ≤ u * q * (center + (u + d)) := Nat.mul_le_mul_right _ h1
      _ = u * (center + u) * q + u * d * q := by ring
      _ ≤ u * (center + u) * q + (center + u) * d * q := by gcongr; omega
      _ = (center + u) * ((u + d) * q) := by ring
  · intro hq
    rw [Nat.div_lt_iff_lt_mul (by omega), mul_comm q]
    exact Nat.mul_lt_mul_of_pos_right (by omega) hq

/-- `uncapped_divergence_marginal_rate_raw_nad`, before the clamp to `u64`. -/
def marginalRate (q center c u : ℕ) : ℕ := marginalShape q (u * q / (center + u)) * (4 * c) / (q * 3)

theorem marginalRate_mono {q center c u v : ℕ} (hq : 0 < q) (hc : 0 < center) (huv : u ≤ v) :
    marginalRate q center c u ≤ marginalRate q center c v := by
  obtain ⟨h1, h2⟩ := fraction_mono (q := q) hc huv
  unfold marginalRate
  gcongr
  exact marginalShape_mono h1 (h2 hq)

/-- The binary search of `PreparedDivergenceStatePotential::new`. -/
def search (ok : ℕ → Bool) (low high : ℕ) : ℕ :=
  if h : low < high then
    if ok (low + (high - low) / 2 + (high - low) % 2) then
      search ok (low + (high - low) / 2 + (high - low) % 2) high
    else search ok low (low + (high - low) / 2 + (high - low) % 2 - 1)
  else low
termination_by high - low
decreasing_by all_goals omega

/-- For a test that never turns true again once false, the search finds the last point
that passes. -/
theorem search_spec {ok : ℕ → Bool} (hmono : ∀ a b, a ≤ b → ok b = true → ok a = true)
    (low high : ℕ) (hle : low ≤ high) (hlow : ok low = true) :
    low ≤ search ok low high ∧ search ok low high ≤ high ∧ ok (search ok low high) = true ∧
      ∀ x, x ≤ high → ok x = true → x ≤ search ok low high := by
  induction low, high using search.induct ok with
  | case1 low high h hok ih =>
    rw [search, dite_eq_left h, ite_eq_left hok]
    obtain ⟨a, b, c, d⟩ := ih (by omega) hok
    exact ⟨by omega, b, c, d⟩
  | case2 low high h hok ih =>
    rw [search, dite_eq_left h, ite_eq_right hok]
    obtain ⟨a, b, c, d⟩ := ih (by omega) hlow
    refine ⟨a, by omega, c, fun x hx hxok => d x ?_ hxok⟩
    by_contra hcon
    exact hok (hmono _ _ (by omega) hxok)
  | case3 low high h =>
    rw [search, dite_eq_right h]
    exact ⟨le_rfl, hle, hlow, fun x hx _ => by omega⟩

/-! ## The volatility rate `p / (1 + p)` -/

/-- `asymptotic_scaled_rate_nad` for nonzero operands. -/
def asymptotic (W N signal coefficient : ℕ) : ℕ :=
  if signal * coefficient < W ∧ N * N + signal * coefficient < W then
    N - ((N * N * N - 1) / (N * N + signal * coefficient) + 1)
  else N - 1

/-- The rate is exactly `⌊N p / (1 + p)⌋` with `p = signal · coefficient / N²`, also on the
overflow path, and always below one hundred percent. -/
theorem asymptotic_eq {W N s c : ℕ} (hN : 0 < N) (hW : N * N * N + N * N ≤ W) :
    asymptotic W N s c = N * (s * c) / (N * N + s * c) ∧ asymptotic W N s c < N := by
  have hN2 : 0 < N * N := Nat.mul_pos hN hN
  have hN3 : 0 < N * N * N := Nat.mul_pos hN2 hN
  have hNN : N ≤ N * N * N := by nlinarith
  unfold asymptotic
  generalize s * c = p at *
  split
  · have hd : 0 < N * N + p := by omega
    -- `⌈N³ / d⌉` through its characterization.
    have h1 := Nat.div_mul_le_self (N * N * N - 1) (N * N + p)
    have h2 := Nat.lt_div_mul_add (a := N * N * N - 1) hd
    generalize (N * N * N - 1) / (N * N + p) = q at *
    have hqN : q + 1 ≤ N := by
      by_contra hc
      push Not at hc
      have : N * (N * N) ≤ q * (N * N + p) := Nat.mul_le_mul (by omega) (by omega)
      have e : N * (N * N) = N * N * N := by ring
      omega
    refine ⟨?_, by omega⟩
    symm
    obtain ⟨m, hm⟩ : ∃ m, N = q + 1 + m := ⟨N - (q + 1), by omega⟩
    have hmm : N - (q + 1) = m := by omega
    rw [hmm]
    have e : N * p + N * N * N = N * (N * N + p) := by ring
    have e2 : N * (N * N + p) = q * (N * N + p) + (N * N + p) + m * (N * N + p) := by
      calc N * (N * N + p) = (q + 1 + m) * (N * N + p) := by rw [← hm]
        _ = _ := by ring
    rw [Nat.div_eq_iff hd]
    constructor
    · omega
    · omega
  · rename_i h
    refine ⟨?_, by omega⟩
    have hp : N * N * N ≤ N * N + p := by
      by_contra hc
      push Not at hc
      exact h ⟨by omega, by omega⟩
    symm
    have hd : 0 < N * N + p := by omega
    obtain ⟨m, hm⟩ : ∃ m, N = m + 1 := ⟨N - 1, by omega⟩
    have hmm : N - 1 = m := by omega
    rw [hmm, Nat.div_eq_iff hd]
    have e : N * p + N * N * N = N * (N * N + p) := by ring
    have e2 : N * (N * N + p) = m * (N * N + p) + (N * N + p) := by
      calc N * (N * N + p) = (m + 1) * (N * N + p) := by rw [← hm]
        _ = _ := by ring
    constructor
    · omega
    · omega

/-! ## Assembly -/

/-- The three components of one swap fee: base rounded up, surcharges cut to their own
budgets, and everything cut to half of the gross amount. -/
def components (gross base volatility divergence volatilityBudget divergenceBudget : ℕ) : ℕ × ℕ × ℕ :=
  let b := min base (gross / 2)
  let v := min (min volatility volatilityBudget) (gross / 2 - b)
  let d := min (min divergence divergenceBudget) (gross / 2 - (b + v))
  (b, v, d)

/-- **The total fee never exceeds half of the gross amount**, so a trade of any positive
size keeps at least half, rounded up, and each surcharge respects its own cap. -/
theorem components_le {gross base volatility divergence vb db : ℕ} :
    let f := components gross base volatility divergence vb db
    f.1 + f.2.1 + f.2.2 ≤ gross / 2 ∧ (0 < gross → 0 < gross - (f.1 + f.2.1 + f.2.2)) ∧
      f.2.1 ≤ vb ∧ f.2.2 ≤ db := by
  intro f
  simp only [f, components]
  omega

/-- `split_compounded_swap_fee`: the claimable base fee and surcharge, then the parts that
become principal. The protocol's share of the base fee never compounds. -/
def compounded (base surcharge protocolBps compoundingBps : ℕ) : ℕ × ℕ × ℕ × ℕ :=
  let b := (base - base * protocolBps / 10000) * compoundingBps / 10000
  let s := surcharge * compoundingBps / 10000
  (base - b, surcharge - s, b, s)

/-- Compounding creates and destroys nothing, and what stays claimable covers the protocol. -/
theorem compounded_spec {base surcharge p c : ℕ} (hp : p ≤ 10000) (hc : c ≤ 10000) :
    let r := compounded base surcharge p c
    r.1 + r.2.2.1 = base ∧ r.2.1 + r.2.2.2 = surcharge ∧ base * p / 10000 ≤ r.1 := by
  intro r
  simp only [r, compounded]
  have share : ∀ a b, b ≤ 10000 → a * b / 10000 ≤ a := fun a b h =>
    Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right _ h)
  have h1 := share base p hp
  have h2 := share (base - base * p / 10000) c hc
  have h3 := share surcharge c hc
  omega

/-- Splitting a trade never lowers the rounded-up base fee before the half-of-gross cap. -/
theorem base_split {a b bps : ℕ} :
    cdiv ((a + b) * bps) 10000 ≤ cdiv (a * bps) 10000 + cdiv (b * bps) 10000 := by
  rw [cdiv_le_iff (by norm_num), add_mul, add_mul]
  exact Nat.add_le_add ((cdiv_le_iff (by norm_num)).1 le_rfl) ((cdiv_le_iff (by norm_num)).1 le_rfl)

/-- `volatility_after_success_nad`: the accumulator stays within its cap and never falls
because of a trade. -/
def volatilityAfter (N decayed high low shockCap cap : ℕ) : ℕ :=
  min (decayed + min (cdiv (high * N) low - N) shockCap) cap

theorem volatilityAfter_bounds {N decayed high low shockCap cap : ℕ} :
    volatilityAfter N decayed high low shockCap cap ≤ cap ∧
      min decayed cap ≤ volatilityAfter N decayed high low shockCap cap ∧
        volatilityAfter N decayed high low shockCap cap ≤ decayed + shockCap := by
  unfold volatilityAfter; omega

/-- The unchecked-looking `checked_sub(NAD)` cannot fail: the ratio is at least one. -/
theorem move_nonneg {N high low : ℕ} (hl : 0 < low) (h : low ≤ high) : N ≤ cdiv (high * N) low := by
  by_contra hc
  push Not at hc
  obtain ⟨m, rfl⟩ : ∃ m, N = m + 1 := ⟨N - 1, by omega⟩
  have h1 := (cdiv_le_iff hl).1 (Nat.lt_succ_iff.1 hc)
  have h2 : low * (m + 1) ≤ high * (m + 1) := Nat.mul_le_mul_right _ h
  have h3 : low * (m + 1) = m * low + low := by ring
  omega

/-- `split_compounded_swap_fee`: the four parts add up to the two sources, and the
protocol's part always stays claimable. -/
theorem compounded_split {base surcharge protocolBps compoundBps : ℕ} (hc : compoundBps ≤ 10000)
    (hp : protocolBps ≤ 10000) :
    let protocol := base * protocolBps / 10000
    let compoundedBase := (base - protocol) * compoundBps / 10000
    let compoundedSurcharge := surcharge * compoundBps / 10000
    compoundedBase ≤ base - protocol ∧ compoundedSurcharge ≤ surcharge ∧
      protocol ≤ base - compoundedBase ∧
        base - compoundedBase + compoundedBase + (surcharge - compoundedSurcharge + compoundedSurcharge) =
          base + surcharge := by
  intro protocol compoundedBase compoundedSurcharge
  have le : ∀ x y, y ≤ 10000 → x * y / 10000 ≤ x := fun x y hy =>
    Nat.div_le_of_le_mul (by rw [mul_comm 10000]; exact Nat.mul_le_mul_left _ hy)
  have h1 : protocol ≤ base := le _ _ hp
  have h2 : compoundedBase ≤ base - protocol := le _ _ hc
  have h3 : compoundedSurcharge ≤ surcharge := le _ _ hc
  omega

/-- `split_claimable_fee_credit`: a transfer-taxed credit is split without loss, and each
part is at most what was debited for it. -/
theorem claimable_split {credit base surcharge : ℕ} (h : credit ≤ base + surcharge)
    (hpos : 0 < base + surcharge) :
    let b := credit * base / (base + surcharge)
    b + (credit - b) = credit ∧ b ≤ base ∧ credit - b ≤ surcharge := by
  intro b
  have h1 : b ≤ base := Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ h)
  have h2 : b ≤ credit := by
    apply Nat.div_le_of_le_mul; rw [mul_comm (base + surcharge)]
    exact Nat.mul_le_mul_left _ (by omega)
  have h3 : credit - b ≤ surcharge := by
    -- `credit · base < (b + 1)(base + surcharge)`.
    have h4 : credit * base < b * (base + surcharge) + (base + surcharge) := Nat.lt_div_mul_add hpos
    by_contra hc
    push Not at hc
    obtain ⟨x, hx⟩ : ∃ x, credit = b + surcharge + 1 + x := ⟨credit - (b + surcharge + 1), by omega⟩
    have h5 : b + 1 + x ≤ base := by omega
    obtain ⟨y, hy⟩ : ∃ y, base = b + 1 + x + y := ⟨base - (b + 1 + x), by omega⟩
    rw [hx, hy] at h4
    nlinarith [Nat.zero_le (x * surcharge), Nat.zero_le (y * x), Nat.zero_le (y * surcharge)]
  omega

end Fees

end Dusk
