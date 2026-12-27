import Dusk.Arithmetic.MulDiv

/-!
# Margin of leveraged positions

`LeverageMarginTerms` and `leverage_equity_potential`. Maintenance is progressive: each part
of a position pays the rate of its band, and the bands are sized against the depth stored at
entry. The equity a trader must retain comes from a potential of the total exposure, so
splitting an increase does not change the charge.
-/

namespace Dusk

namespace Margin

/-- What `x` units exceed a bound by grows at least in proportion to `x`. -/
theorem excess_le {A B x y : ℕ} (h : x ≤ y) : (x * B - A) * y ≤ (y * B - A) * x := by
  rw [Nat.sub_mul, Nat.sub_mul, show x * B * y = y * B * x by ring]
  exact Nat.sub_le_sub_left (Nat.mul_le_mul_left _ h) _

theorem le_cdiv_mul {p d : ℕ} (h : 0 < d) : p ≤ cdiv p d * d := (cdiv_le_iff h).1 le_rfl

theorem cdiv_mono {a b c : ℕ} (h : a ≤ b) (hc : 0 < c) : cdiv a c ≤ cdiv b c :=
  (cdiv_le_iff hc).2 (h.trans (le_cdiv_mul hc))

/-- `LeverageMarginTerms` without the retained equity. Bounds, rates and the buffer are in
basis points. -/
structure Terms where
  reference : ℕ
  first : ℕ
  second : ℕ
  low : ℕ
  middle : ℕ
  high : ℕ
  buffer : ℕ

namespace Terms

/-- The guard of `weighted_maintenance`. -/
def Valid (t : Terms) : Prop :=
  0 < t.reference ∧ 0 < t.first ∧ t.first < t.second ∧ 0 < t.low ∧ t.low ≤ t.middle ∧
    t.middle ≤ t.high ∧ t.high + t.buffer < 10000

instance {t : Terms} : Decidable t.Valid := by unfold Valid; infer_instance

/-- `weighted_maintenance`: collateral times basis points, twice. -/
def weighted (t : Terms) (c : ℕ) : ℕ :=
  min (c * 10000) (t.reference * t.first) * t.low +
    min (c * 10000 - t.reference * t.first) (t.reference * t.second - t.reference * t.first) * t.middle +
    (c * 10000 - t.reference * t.second) * t.high

/-- `maintenance_bps`. -/
def maintenance (t : Terms) (c : ℕ) : ℕ := cdiv (t.weighted c) (c * 10000)

/-- `own_initial_equity_nad`. -/
def ownEquity (N : ℕ) (t : Terms) (c : ℕ) : ℕ :=
  cdiv ((t.weighted c + c * 10000 * t.buffer) * N) (10000 * 10000)

/-- `initial_bps`, given the equity retained at entry. -/
def initial (N : ℕ) (t : Terms) (equity c : ℕ) : ℕ :=
  max (t.maintenance c + t.buffer) (cdiv (equity * 10000) (c * N))

variable {t : Terms} {N : ℕ}

/-- Every unit pays the low rate, and what lies beyond each bound pays the step on top. -/
theorem weighted_eq (h : t.Valid) (c : ℕ) :
    t.weighted c = c * 10000 * t.low + (c * 10000 - t.reference * t.first) * (t.middle - t.low) +
      (c * 10000 - t.reference * t.second) * (t.high - t.middle) := by
  obtain ⟨-, -, hb, -, h1, h2, -⟩ := h
  have hA : t.reference * t.first ≤ t.reference * t.second := Nat.mul_le_mul_left _ hb.le
  unfold weighted
  generalize c * 10000 = x
  generalize t.reference * t.first = A at *
  generalize t.reference * t.second = B at *
  obtain ⟨p, hp⟩ := Nat.exists_eq_add_of_le h1
  obtain ⟨q, hq⟩ := Nat.exists_eq_add_of_le h2
  rw [hq, hp, Nat.add_sub_cancel_left, Nat.add_sub_cancel_left]
  rcases le_total x A with hx | hx
  · rw [min_eq_left hx, Nat.sub_eq_zero_of_le hx, Nat.sub_eq_zero_of_le (hx.trans hA)]; simp
  rcases le_total x B with hy | hy
  · obtain ⟨u, rfl⟩ := Nat.exists_eq_add_of_le hx
    rw [min_eq_right hx, Nat.add_sub_cancel_left, min_eq_left (by omega), Nat.sub_eq_zero_of_le hy]
    ring
  · obtain ⟨u, rfl⟩ := Nat.exists_eq_add_of_le hA
    obtain ⟨v, rfl⟩ := Nat.exists_eq_add_of_le hy
    rw [min_eq_right hx, show A + u + v - A = u + v by omega, Nat.add_sub_cancel_left,
      min_eq_right (by omega), Nat.add_sub_cancel_left]
    ring

/-- A larger position never needs less per unit of collateral. -/
theorem weighted_progressive (h : t.Valid) {c d : ℕ} (hcd : c ≤ d) :
    t.weighted c * d ≤ t.weighted d * c := by
  rw [weighted_eq h, weighted_eq h]
  have e1 := Nat.mul_le_mul_right (t.middle - t.low) (excess_le (A := t.reference * t.first) (B := 10000) hcd)
  have e2 := Nat.mul_le_mul_right (t.high - t.middle) (excess_le (A := t.reference * t.second) (B := 10000) hcd)
  generalize 10000 = B at *
  calc _ = c * B * t.low * d + (c * B - t.reference * t.first) * d * (t.middle - t.low) +
        (c * B - t.reference * t.second) * d * (t.high - t.middle) := by ring
    _ ≤ c * B * t.low * d + (d * B - t.reference * t.first) * c * (t.middle - t.low) +
        (d * B - t.reference * t.second) * c * (t.high - t.middle) := by omega
    _ = _ := by ring

theorem maintenance_mono (h : t.Valid) {c d : ℕ} (hc : 0 < c) (hcd : c ≤ d) :
    t.maintenance c ≤ t.maintenance d := by
  have hd : 0 < d := hc.trans_le hcd
  unfold maintenance
  rw [cdiv_le_iff (by omega)]
  have h1 := le_cdiv_mul (p := t.weighted d) (d := d * 10000) (by omega)
  have h2 := weighted_progressive h hcd
  refine Nat.le_of_mul_le_mul_right (c := d) ?_ hd
  calc _ ≤ t.weighted d * c := h2
    _ ≤ cdiv (t.weighted d) (d * 10000) * (d * 10000) * c := Nat.mul_le_mul_right _ h1
    _ = _ := by ring

/-- The requirement stays between the lowest and the highest rate. -/
theorem maintenance_bounds (h : t.Valid) {c : ℕ} (hc : 0 < c) :
    t.low ≤ t.maintenance c ∧ t.maintenance c ≤ t.high := by
  have hw := weighted_eq h c
  obtain ⟨-, -, -, -, h1, h2, -⟩ := h
  constructor
  · have h3 := le_cdiv_mul (p := t.weighted c) (d := c * 10000) (by omega)
    refine Nat.le_of_mul_le_mul_right (c := c * 10000) ?_ (by omega)
    refine le_trans ?_ h3
    rw [hw, mul_comm t.low]; omega
  · unfold maintenance
    rw [cdiv_le_iff (by omega), hw]
    have e1 : (c * 10000 - t.reference * t.first) * (t.middle - t.low) ≤ c * 10000 * (t.middle - t.low) :=
      Nat.mul_le_mul_right _ (Nat.sub_le _ _)
    have e2 : (c * 10000 - t.reference * t.second) * (t.high - t.middle) ≤ c * 10000 * (t.high - t.middle) :=
      Nat.mul_le_mul_right _ (Nat.sub_le _ _)
    calc _ ≤ c * 10000 * t.low + c * 10000 * (t.middle - t.low) + c * 10000 * (t.high - t.middle) := by omega
      _ = c * 10000 * (t.low + (t.middle - t.low) + (t.high - t.middle)) := by ring
      _ = _ := by rw [show t.low + (t.middle - t.low) + (t.high - t.middle) = t.high by omega]; ring

/-- Lowering the stored reference, all a size increase can do to it, only raises the
requirement. -/
theorem weighted_reference (h : t.Valid) {r c : ℕ} (hr : 0 < r) (hle : r ≤ t.reference) :
    t.weighted c ≤ { t with reference := r }.weighted c := by
  have h' : ({ t with reference := r } : Terms).Valid := ⟨hr, h.2⟩
  rw [weighted_eq h, weighted_eq h']
  have e1 : c * 10000 - t.reference * t.first ≤ c * 10000 - r * t.first :=
    Nat.sub_le_sub_left (Nat.mul_le_mul_right _ hle) _
  have e2 : c * 10000 - t.reference * t.second ≤ c * 10000 - r * t.second :=
    Nat.sub_le_sub_left (Nat.mul_le_mul_right _ hle) _
  exact Nat.add_le_add (Nat.add_le_add_left (Nat.mul_le_mul_right _ e1) _) (Nat.mul_le_mul_right _ e2)

theorem weighted_mono (h : t.Valid) {c d : ℕ} (hcd : c ≤ d) : t.weighted c ≤ t.weighted d := by
  rw [weighted_eq h, weighted_eq h]
  have hx : c * 10000 ≤ d * 10000 := Nat.mul_le_mul_right _ hcd
  exact Nat.add_le_add (Nat.add_le_add (Nat.mul_le_mul_right _ hx)
    (Nat.mul_le_mul_right _ (Nat.sub_le_sub_right hx _))) (Nat.mul_le_mul_right _ (Nat.sub_le_sub_right hx _))

/-- The plain `u128` arithmetic of `weighted_maintenance` cannot overflow. -/
theorem weighted_lt (h : t.Valid) {c : ℕ} (hc : c < 2 ^ 64) : t.weighted c < 2 ^ 128 := by
  have hb := (maintenance_bounds h (c := c + 1) (by omega)).2
  have hm := weighted_mono h (c := c) (d := c + 1) (by omega)
  have h1 := le_cdiv_mul (p := t.weighted (c + 1)) (d := (c + 1) * 10000) (by omega)
  have hh : t.high < 10000 := by obtain ⟨-, -, -, -, -, -, h7⟩ := h; omega
  have h2 : cdiv (t.weighted (c + 1)) ((c + 1) * 10000) ≤ 10000 := hb.trans hh.le
  have h3 := Nat.mul_le_mul_right ((c + 1) * 10000) h2
  omega

/-- A position that may open keeps its buffer above maintenance. -/
theorem le_initial (equity c : ℕ) : t.maintenance c + t.buffer ≤ t.initial N equity c := le_max_left _ _

end Terms

/-! ## Equity potential -/

/-- `leverage_crowding_rate_nad`. -/
def crowding (N exposure reference : ℕ) : ℕ := N / 10 + cdiv (cdiv (exposure * N) reference - N / 5) 10

/-- `LeverageMarginTerms::at_entry`. -/
def entry (reference : ℕ) : Terms := ⟨reference, 500, 1500, 700, 1200, 1700, 300⟩

theorem entry_valid {reference : ℕ} (h : 0 < reference) : (entry reference).Valid :=
  ⟨h, by norm_num [entry], by norm_num [entry], by norm_num [entry], by norm_num [entry], by norm_num [entry],
    by norm_num [entry]⟩

/-- `leverage_equity_potential`. -/
def potential (N exposure reference : ℕ) : ℕ :=
  max ((entry reference).ownEquity N exposure) (exposure * crowding N exposure reference)

variable {N : ℕ}

theorem potential_mono {reference x y : ℕ} (hr : 0 < reference) (h : x ≤ y) :
    potential N x reference ≤ potential N y reference := by
  refine max_le_max ?_ ?_
  · refine cdiv_mono (Nat.mul_le_mul_right _ ?_) (by norm_num)
    have := Terms.weighted_mono (entry_valid hr) h
    have h2 := Nat.mul_le_mul_right (entry reference).buffer (Nat.mul_le_mul_right 10000 h)
    omega
  · refine Nat.mul_le_mul h (Nat.add_le_add_left (cdiv_mono (Nat.sub_le_sub_right ?_ _) (by norm_num)) _)
    exact cdiv_mono (Nat.mul_le_mul_right _ h) hr

/-- Opening in parts retains the same equity as opening at once, at one reference depth. -/
theorem potential_split {reference x y z : ℕ} (hr : 0 < reference) (h1 : x ≤ y) (h2 : y ≤ z) :
    (potential N y reference - potential N x reference) + (potential N z reference - potential N y reference) =
      potential N z reference - potential N x reference := by
  have := potential_mono (N := N) hr h1
  have := potential_mono (N := N) hr h2
  omega

/-- `reduce_leverage_collateral` rounds the retained equity up, so equity per unit of the
remaining collateral never falls. -/
theorem reduce_equity {equity remaining before : ℕ} (h : 0 < before) :
    equity * remaining ≤ cdiv (equity * remaining) before * before := le_cdiv_mul h

end Margin

end Dusk
