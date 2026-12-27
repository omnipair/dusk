import Dusk.Curve.Backing
import Dusk.Accounting.Fees

/-!
# Depth refill

After a loss the pool can hold more than its curve prices: the remainder belongs to LPs but gives
no depth. `Market::refill_depth_from_fee` returns it to the curve in steps, each paid for by the
base fee of a trade: at most half of that fee, and at most the part of it LPs keep claimable.

A step is a gift to the next trader, so the question is whether trades can be built to collect
those gifts. `Traded.lp_kept` and `Traded.trader_pays` answer it for any number of trades of any
size in either direction, at the price the pool started from:

* LPs' inventory together with their claimable fees keeps its value, up to the rounding of the native
  curve (`Frame.loss`);
* whoever trades pays in fees at least twice what the steps return, so on balance loses at least
  the size of every step, up to the same rounding.

`Traded.lp_kept_plain` and `Traded.trader_pays_plain` are the same for a curve without layers,
where nothing is lost to rounding at all.

The second half covers the offsets that keep the remainder out of the curve: how a loss sets them
(`within`, `rests`), bounds them (`boundRest`) and how deposits and withdrawals scale them
(`scaleRest`).
-/

namespace Dusk

namespace Refill

open Native

/-! ## One step -/

/-- The part of a base fee that LPs keep at face value: without the protocol's share and without
the compounded share, which is rounded up here. -/
def kept (fee protocolBps compoundingBps : ℕ) : ℕ :=
  fee - fee * protocolBps / 10000 - cdiv ((fee - fee * protocolBps / 10000) * compoundingBps) 10000

/-- `moved`: what a trade returns of the remainder `rest`. `unit` is the number of curve units in
one atom of the token the fee was paid in. -/
def step (unit fee protocolBps compoundingBps rest : ℕ) : ℕ :=
  min rest (min (fee * unit / 2) (kept fee protocolBps compoundingBps * unit))

section
variable {unit fee p c rest : ℕ}

/-- The priced point never passes the inventory. -/
theorem step_le_rest : step unit fee p c rest ≤ rest := min_le_left _ _

/-- The trade paid at least twice the step. -/
theorem two_step_le : 2 * step unit fee p c rest ≤ fee * unit := by
  have h : step unit fee p c rest ≤ fee * unit / 2 := (min_le_right _ _).trans (min_le_left _ _)
  omega

/-- LPs keep at least the step as claimable fees. -/
theorem step_le_kept : step unit fee p c rest ≤ kept fee p c * unit :=
  (min_le_right _ _).trans (min_le_right _ _)

/-- What the step counts on is really there: the settlement (`split_compounded_swap_fee`) leaves at
least this much of the base fee claimable on top of the protocol's share. -/
theorem kept_claimable {surcharge : ℕ} (hp : p ≤ 10000) (hc : c ≤ 10000) :
    fee * p / 10000 + kept fee p c ≤ (Fees.compounded fee surcharge p c).1 := by
  unfold Fees.compounded kept
  dsimp only
  have h1 : fee * p / 10000 ≤ fee :=
    Nat.div_le_of_le_mul (by rw [Nat.mul_comm]; exact Nat.mul_le_mul_right _ hp)
  generalize fee * p / 10000 = protocol at *
  have h2 : (fee - protocol) * c / 10000 ≤ fee - protocol :=
    Nat.div_le_of_le_mul (by rw [Nat.mul_comm]; exact Nat.mul_le_mul_right _ hc)
  have h3 : (fee - protocol) * c / 10000 ≤ cdiv ((fee - protocol) * c) 10000 := by
    unfold cdiv; exact Nat.le_add_right _ _
  omega

/-- Without compounding LPs keep all but the protocol's share. -/
theorem kept_zero : kept fee p 0 = fee - fee * p / 10000 := by
  unfold kept cdiv; simp

/-- With everything compounded nothing funds a step. -/
theorem kept_all : kept fee p 10000 = 0 := by
  unfold kept
  have h : cdiv ((fee - fee * p / 10000) * 10000) 10000 = fee - fee * p / 10000 := by
    unfold cdiv; simp
  rw [h]; omega

end

/-! ## Any number of trades -/

/-- What a pool holds in curve units: the priced point with its curve, the inventory that curve doesn't
price, and the base fees traders have paid, in total and the part LPs keep at face value. -/
structure Pool where
  priced : State
  baseRest : ℕ
  quoteRest : ℕ
  baseFees : ℕ
  quoteFees : ℕ
  baseKept : ℕ
  quoteKept : ℕ

namespace Pool

/-- Everything LPs own in the pool, priced or not. -/
def baseInventory (s : Pool) : ℕ := s.priced.base + s.baseRest
def quoteInventory (s : Pool) : ℕ := s.priced.quote + s.quoteRest

/-- The books after a trade that paid its fee in base and left the priced point `priced`, step included. -/
def refillBase (s : Pool) (priced : State) (unit fee p c : ℕ) : Pool :=
  ⟨priced, s.baseRest - step unit fee p c s.baseRest, s.quoteRest, s.baseFees + fee * unit, s.quoteFees,
    s.baseKept + kept fee p c * unit, s.quoteKept⟩

/-- The same for a fee paid in quote. -/
def refillQuote (s : Pool) (priced : State) (unit fee p c : ℕ) : Pool :=
  ⟨priced, s.baseRest, s.quoteRest - step unit fee p c s.quoteRest, s.baseFees, s.quoteFees + fee * unit,
    s.baseKept, s.quoteKept + kept fee p c * unit⟩

end Pool

/-- `n` trades with their refill steps. The priced point goes through a history of swaps on kept and fitted
curves, in which a step only adds to what its trade leaves (`refill_step`). -/
structure Traded (p : Parameters) (center : ℕ) (η : ℚ) (n : ℕ) (s : ℕ → Pool) : Prop where
  history : History p center η n fun i => (s i).priced
  books : ∀ i, i < n → ∃ unit fee protocolBps compoundingBps,
    s (i + 1) = (s i).refillBase (s (i + 1)).priced unit fee protocolBps compoundingBps ∨
      s (i + 1) = (s i).refillQuote (s (i + 1)).priced unit fee protocolBps compoundingBps

/-- How the program moves the priced point: a trade ends at `(x, y)`, a compounded fee makes `(xc, yc)` of it, a
step adds `(mb, mq)`, and a new curve is fitted there. With neither it keeps the curve. Both are steps of a
history. -/
theorem refill_step {p : Parameters} {center x y xc yc mb mq : ℕ} {a : State} {c : Curve}
    (hq : Quoted a.curve.geometry a.base a.quote x y)
    (hc : (xc = x ∧ yc = y ∧ mb = 0 ∧ mq = 0 ∧ c = a.curve) ∨
      (Compounded a.curve.geometry (p.frame center).tailShare x y xc yc ∧
        rebuild p center (xc + mb) (yc + mq) = some c)) :
    ∃ b : State, b.base = xc + mb ∧ b.quote = yc + mq ∧ b.curve = c ∧
      (a.Kept 0 b ∨ a.Fitted p center 0 b) := by
  rcases hc with ⟨rfl, rfl, rfl, rfl, rfl⟩ | ⟨hcomp, hc⟩
  · exact ⟨⟨xc, yc, a.curve, a.age + 1, a.fits⟩, rfl, rfl, rfl, .inl ⟨⟨_, _, hq, by rw [sub_zero, one_mul],
      by rw [sub_zero, one_mul]⟩, rfl, rfl, rfl⟩⟩
  · exact ⟨⟨xc + mb, yc + mq, c, 0, a.fits + 1⟩, rfl, rfl, rfl,
      .inr ⟨⟨_, _, _, _, _, _, hq, hcomp, by rw [sub_zero, one_mul]; exact_mod_cast Nat.le_add_right _ _,
        by rw [sub_zero, one_mul]; exact_mod_cast Nat.le_add_right _ _, hc, by rw [sub_zero, one_mul],
        by rw [sub_zero, one_mul]⟩, rfl, rfl⟩⟩

section
variable {p : Parameters} {center n N : ℕ} {η δ F S : ℚ} {s : ℕ → Pool}

theorem Traded.prefix {m : ℕ} (h : Traded p center η n s) (hm : m ≤ n) : Traded p center η m s :=
  ⟨h.history.prefix hm, fun i hi => h.books i (hi.trans_le hm)⟩

/-- What the steps have returned so far, against the fees that funded them. -/
theorem Traded.funded (h : Traded p center η n s) :
    (s n).baseRest ≤ (s 0).baseRest ∧ (s n).quoteRest ≤ (s 0).quoteRest ∧
      2 * ((s 0).baseRest - (s n).baseRest) + (s 0).baseFees ≤ (s n).baseFees ∧
      2 * ((s 0).quoteRest - (s n).quoteRest) + (s 0).quoteFees ≤ (s n).quoteFees ∧
      (s 0).baseRest - (s n).baseRest + (s 0).baseKept ≤ (s n).baseKept ∧
      (s 0).quoteRest - (s n).quoteRest + (s 0).quoteKept ≤ (s n).quoteKept := by
  induction n with
  | zero => simp
  | succ n ih =>
    have h0 := ih (h.prefix (Nat.le_succ n))
    obtain ⟨unit, fee, a, b, he | he⟩ := h.books n (Nat.lt_succ_self n)
    · have h1 := step_le_rest (unit := unit) (fee := fee) (p := a) (c := b) (rest := (s n).baseRest)
      have h2 := two_step_le (unit := unit) (fee := fee) (p := a) (c := b) (rest := (s n).baseRest)
      have h3 := step_le_kept (unit := unit) (fee := fee) (p := a) (c := b) (rest := (s n).baseRest)
      rw [he]
      simp only [Pool.refillBase]
      omega
    · have h1 := step_le_rest (unit := unit) (fee := fee) (p := a) (c := b) (rest := (s n).quoteRest)
      have h2 := two_step_le (unit := unit) (fee := fee) (p := a) (c := b) (rest := (s n).quoteRest)
      have h3 := step_le_kept (unit := unit) (fee := fee) (p := a) (c := b) (rest := (s n).quoteRest)
      rw [he]
      simp only [Pool.refillQuote]
      omega

/-- Two amounts at a price of `P` quote per base. -/
def worth (P : ℚ) (base quote : ℕ) : ℚ := quote + P * base

/-- From the value of the priced points to the value of everything. -/
theorem Traded.value (h : Traded p center η n s) {P D : ℚ} (hP : 0 ≤ P)
    (hv : worth P (s 0).priced.base (s 0).priced.quote ≤
      worth P (s n).priced.base (s n).priced.quote + D) :
    worth P (s 0).baseInventory (s 0).quoteInventory + worth P (s 0).baseKept (s 0).quoteKept ≤
        worth P (s n).baseInventory (s n).quoteInventory + worth P (s n).baseKept (s n).quoteKept + D ∧
      worth P (s 0).baseInventory (s 0).quoteInventory + worth P (s 0).baseFees (s 0).quoteFees +
          worth P ((s 0).baseRest - (s n).baseRest) ((s 0).quoteRest - (s n).quoteRest) ≤
        worth P (s n).baseInventory (s n).quoteInventory + worth P (s n).baseFees (s n).quoteFees + D := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := h.funded
  have e1 := Nat.cast_sub (R := ℚ) h1
  have e2 := Nat.cast_sub (R := ℚ) h2
  generalize (s 0).baseRest - (s n).baseRest = mb at *
  generalize (s 0).quoteRest - (s n).quoteRest = mq at *
  have h3' : 2 * (mb : ℚ) + (s 0).baseFees ≤ (s n).baseFees := by exact_mod_cast h3
  have h4' : 2 * (mq : ℚ) + (s 0).quoteFees ≤ (s n).quoteFees := by exact_mod_cast h4
  have h5' : (mb : ℚ) + (s 0).baseKept ≤ (s n).baseKept := by exact_mod_cast h5
  have h6' : (mq : ℚ) + (s 0).quoteKept ≤ (s n).quoteKept := by exact_mod_cast h6
  have h7 := mul_le_mul_of_nonneg_left h3' hP
  have h8 := mul_le_mul_of_nonneg_left h5' hP
  have e3 : P * (mb : ℚ) = P * (s 0).baseRest - P * (s n).baseRest := by rw [e1]; ring
  unfold worth Pool.baseInventory Pool.quoteInventory at *
  push_cast at *
  constructor <;> nlinarith

/-- **LPs lose nothing to the refill.** At the price `q²` the pool started from, their inventory
and their claimable fees together keep their value over any number of trades, up to the rounding
of the native curve. The last bound ties `q` to the pool. -/
theorem Traded.lp_kept (h : Traded p center η n s)
    (hb : History.Within p center n (fun i => (s i).priced) N δ η F S) (ha : p.amplification ≠ shareScale)
    (hη : 0 ≤ η) (hη1 : η ≤ 1) :
    ∃ q : ℚ, 0 < q ∧
      worth (q ^ 2) (s 0).baseInventory (s 0).quoteInventory + worth (q ^ 2) (s 0).baseKept (s 0).quoteKept ≤
        worth (q ^ 2) (s n).baseInventory (s n).quoteInventory + worth (q ^ 2) (s n).baseKept (s n).quoteKept +
          2 * (p.frame center).capital * (p.frame center).loss δ η S ((s n).priced.fits + 1) n * q ∧
      worth (q ^ 2) (s 0).priced.base (s 0).priced.quote ≤
        2 * (p.frame center).capital * ((s 0).priced.curve.scale + (p.frame center).fitLoss δ S) * q := by
  obtain ⟨q, hq, h1, h2⟩ := h.history.value_kept hb ha hη hη1
  exact ⟨q, hq, (h.value (sq_nonneg q) h1).1, h2⟩

/-- **The refill can't be farmed.** At the price the pool started from, whoever trades pays in at
least what the steps return: the pool with all base fees gains the size of every step, up to the
same rounding. -/
theorem Traded.trader_pays (h : Traded p center η n s)
    (hb : History.Within p center n (fun i => (s i).priced) N δ η F S) (ha : p.amplification ≠ shareScale)
    (hη : 0 ≤ η) (hη1 : η ≤ 1) :
    ∃ q : ℚ, 0 < q ∧
      worth (q ^ 2) (s 0).baseInventory (s 0).quoteInventory + worth (q ^ 2) (s 0).baseFees (s 0).quoteFees +
          worth (q ^ 2) ((s 0).baseRest - (s n).baseRest) ((s 0).quoteRest - (s n).quoteRest) ≤
        worth (q ^ 2) (s n).baseInventory (s n).quoteInventory + worth (q ^ 2) (s n).baseFees (s n).quoteFees +
          2 * (p.frame center).capital * (p.frame center).loss δ η S ((s n).priced.fits + 1) n * q ∧
      worth (q ^ 2) (s 0).priced.base (s 0).priced.quote ≤
        2 * (p.frame center).capital * ((s 0).priced.curve.scale + (p.frame center).fitLoss δ S) * q := by
  obtain ⟨q, hq, h1, h2⟩ := h.history.value_kept hb ha hη hη1
  exact ⟨q, hq, (h.value (sq_nonneg q) h1).2, h2⟩

/-! ## Without layers -/

/-- Reserves with at least the product are worth at least as much at the pool's own price. -/
theorem worth_of_product {x y x' y' : ℕ} (hx : 0 < x) (h : x * y ≤ x' * y') :
    worth (y / x) x y ≤ worth (y / x) x' y' := by
  unfold worth
  have hx' : (0 : ℚ) < x := by exact_mod_cast hx
  have hq : (x : ℚ) * y ≤ x' * y' := by exact_mod_cast h
  have hy : (0 : ℚ) ≤ y := Nat.cast_nonneg _
  have hx1 : (0 : ℚ) ≤ x' := Nat.cast_nonneg _
  have hy1 : (0 : ℚ) ≤ y' := Nat.cast_nonneg _
  have e : (y : ℚ) + y / x * x = 2 * y := by field_simp; ring
  rw [e]
  -- `(2 y)² ≤ 4 (y / x) x' y' ≤ (y' + (y / x) x')²`
  have h1 : (y : ℚ) * y ≤ y / x * (x' * y') := by
    have : (y : ℚ) * y = y / x * (x * y) := by field_simp
    rw [this]
    exact mul_le_mul_of_nonneg_left hq (by positivity)
  have h2 : 0 ≤ (y : ℚ) / x * x' := by positivity
  refine le_of_sq_le_sq ?_ (by positivity)
  nlinarith [sq_nonneg ((y' : ℚ) - y / x * x')]

theorem Traded.value_plain (h : Traded p center 0 n s) (ha : p.amplification = shareScale) :
    worth ((s 0).priced.quote / (s 0).priced.base) (s 0).priced.base (s 0).priced.quote ≤
      worth ((s 0).priced.quote / (s 0).priced.base) (s n).priced.base (s n).priced.quote := by
  obtain ⟨-, hx, -⟩ := rebuild_pos h.history.start
  have h1 := h.history.product_kept ha le_rfl zero_le_one
  rw [sub_zero, one_pow, one_mul] at h1
  exact worth_of_product hx (by exact_mod_cast h1)

/-- LPs lose nothing at all without layers. -/
theorem Traded.lp_kept_plain (h : Traded p center 0 n s) (ha : p.amplification = shareScale) :
    let P : ℚ := (s 0).priced.quote / (s 0).priced.base
    worth P (s 0).baseInventory (s 0).quoteInventory + worth P (s 0).baseKept (s 0).quoteKept ≤
      worth P (s n).baseInventory (s n).quoteInventory + worth P (s n).baseKept (s n).quoteKept := by
  intro P
  have := (h.value (P := P) (D := 0) (by positivity) (by simpa using h.value_plain ha)).1
  simpa using this

/-- And whoever trades pays for every step. -/
theorem Traded.trader_pays_plain (h : Traded p center 0 n s) (ha : p.amplification = shareScale) :
    let P : ℚ := (s 0).priced.quote / (s 0).priced.base
    worth P (s 0).baseInventory (s 0).quoteInventory + worth P (s 0).baseFees (s 0).quoteFees +
        worth P ((s 0).baseRest - (s n).baseRest) ((s 0).quoteRest - (s n).quoteRest) ≤
      worth P (s n).baseInventory (s n).quoteInventory + worth P (s n).baseFees (s n).quoteFees := by
  intro P
  have := (h.value (P := P) (D := 0) (by positivity) (by simpa using h.value_plain ha)).2
  simpa using this

end

/-! ## The remainder -/

/-- `ConcentratedCurvePoint::within_inventory`: the point if the inventory `(X, Y)` covers it, else
the point on its price ray where the inventory runs out. -/
def within (x y X Y : ℕ) : Option (ℕ × ℕ) :=
  if x ≤ X ∧ y ≤ Y then some (x, y)
  else if x = 0 ∨ y = 0 then none
  else
    let r := if y * X / x ≤ Y then (X, y * X / x) else (x * Y / y, Y)
    if r.1 = 0 ∨ r.2 = 0 then none else some r

/-- `pricing_offsets_within`: how far the priced point stays below the inventory. -/
def rests (x y X Y : ℕ) : Option (ℕ × ℕ) := if x ≤ X ∧ y ≤ Y then some (X - x, Y - y) else none

/-- The kept point lies inside the inventory, never above the old point, and on the old price ray up
to one unit: `y'/x'` is `y/x` with one of the coordinates rounded down. Unless it is the old point,
it uses up the inventory of one token. -/
theorem within_spec {x y X Y : ℕ} {r : ℕ × ℕ} (h : within x y X Y = some r) :
    r.1 ≤ X ∧ r.2 ≤ Y ∧ r.1 ≤ x ∧ r.2 ≤ y ∧
      (r = (x, y) ∨
        (r.1 = X ∧ 0 < r.2 ∧ r.2 * x ≤ y * r.1 ∧ y * r.1 < (r.2 + 1) * x) ∨
        (r.2 = Y ∧ 0 < r.1 ∧ r.1 * y ≤ x * r.2 ∧ x * r.2 < (r.1 + 1) * y)) := by
  unfold within at h
  split at h
  · rename_i hle
    cases h
    exact ⟨hle.1, hle.2, le_rfl, le_rfl, .inl rfl⟩
  rename_i hle
  split at h
  · cases h
  rename_i h0
  push Not at h0
  have hx := Nat.pos_of_ne_zero h0.1
  have hy := Nat.pos_of_ne_zero h0.2
  dsimp only at h
  have d1 := Nat.div_mul_le_self (y * X) x
  have d2 := Nat.lt_div_mul_add (a := y * X) hx
  have d3 := Nat.div_mul_le_self (x * Y) y
  have d4 := Nat.lt_div_mul_add (a := x * Y) hy
  by_cases hc : y * X / x ≤ Y
  · rw [ite_eq_left hc] at h
    split at h
    · cases h
    rename_i hr
    push Not at hr
    cases h
    dsimp only at hr ⊢
    -- The base token is the one that ran out.
    have hX : X ≤ x := by
      by_contra hcon
      push Not at hcon hle
      have h1 := hle hcon.le
      have h2 : y ≤ y * X / x := (Nat.le_div_iff_mul_le hx).2 (Nat.mul_le_mul_left _ hcon.le)
      omega
    have hY : y * X / x ≤ y := Nat.div_le_of_le_mul (by rw [Nat.mul_comm]; exact Nat.mul_le_mul_right _ hX)
    refine ⟨le_rfl, hc, hX, hY, .inr (.inl ⟨rfl, Nat.pos_of_ne_zero hr.2, d1, ?_⟩)⟩
    rw [Nat.add_mul, Nat.one_mul]; exact d2
  · rw [ite_eq_right hc] at h
    split at h
    · cases h
    rename_i hr
    push Not at hr hc
    cases h
    dsimp only at hr ⊢
    -- `Y` is below the ray at `X`, so the ray meets `Y` before `X`.
    have h1 : Y * x < y * X := by
      have : Y + 1 ≤ y * X / x := hc
      have h2 := (Nat.le_div_iff_mul_le hx).1 this
      calc Y * x < (Y + 1) * x := Nat.mul_lt_mul_of_pos_right (Nat.lt_succ_self _) hx
        _ ≤ y * X := h2
    have hX : x * Y / y ≤ X := Nat.div_le_of_le_mul (by rw [Nat.mul_comm x]; exact h1.le)
    have hY : Y ≤ y := by
      by_contra hcon
      push Not at hcon hle
      by_cases h2 : x ≤ X
      · exact absurd (hle h2) (by omega)
      · push Not at h2
        have h3 : y * X ≤ Y * x := Nat.mul_le_mul hcon.le h2.le
        omega
    have hx1 : x * Y / y ≤ x := Nat.div_le_of_le_mul (by rw [Nat.mul_comm]; exact Nat.mul_le_mul_right _ hY)
    refine ⟨hX, le_rfl, hx1, hY, .inr (.inr ⟨rfl, Nat.pos_of_ne_zero hr.1, d3, ?_⟩)⟩
    rw [Nat.add_mul, Nat.one_mul]; exact d4

/-- The point fits by construction, so setting the offsets can't fail. -/
theorem rests_within {x y X Y : ℕ} {r : ℕ × ℕ} (h : within x y X Y = some r) :
    rests r.1 r.2 X Y = some (X - r.1, Y - r.2) := by
  have := within_spec h
  unfold rests; rw [ite_eq_left ⟨this.1, this.2.1⟩]

/-- The point is refused only when nothing would be left to price. -/
theorem within_some {x y X Y : ℕ} (hx : 0 < x) (hy : 0 < y) (h1 : x ≤ y * X) (h2 : y ≤ x * Y)
    (hX : 0 < X) (hY : 0 < Y) : (within x y X Y).isSome := by
  unfold within
  split
  · rfl
  rw [ite_eq_right (by omega)]
  dsimp only
  have h3 : 0 < y * X / x := Nat.div_pos h1 hx
  have h4 : 0 < x * Y / y := Nat.div_pos h2 hy
  split <;> rw [ite_eq_right (by dsimp only; omega)] <;> rfl

/-- `bound_unpriced_funding_inventory` on one token: a remainder the inventory no longer covers is
cut to half of it. -/
def boundRest (inventory rest : ℕ) : ℕ := if rest < inventory then rest else inventory / 2

/-- Afterwards the priced reserve is positive, and the remainder has not grown. -/
theorem boundRest_spec {inventory rest : ℕ} :
    (0 < inventory → boundRest inventory rest < inventory) ∧ boundRest inventory rest ≤ rest ∧
      (rest < inventory → boundRest inventory rest = rest) := by
  unfold boundRest
  split <;> omega

/-- `scale_hlp_pricing_offsets`: the remainder follows the ordinary supply. -/
def scaleRest (rest before after : ℕ) : ℕ := rest * after / before

section
variable {rest before after inventory inventory' : ℕ}

/-- The remainder behind one share never grows, and falls by less than one unit in total. -/
theorem scaleRest_bounds (hb : 0 < before) :
    scaleRest rest before after * before ≤ rest * after ∧
      rest * after < (scaleRest rest before after + 1) * before := by
  unfold scaleRest
  refine ⟨Nat.div_mul_le_self _ _, ?_⟩
  rw [Nat.add_mul, Nat.one_mul]; exact Nat.lt_div_mul_add hb

/-- A deposit or withdrawal that leaves the inventory behind a share at least as large also leaves the
priced reserve behind a share at least as large, so it stays positive. -/
theorem scaleRest_priced (hb : 0 < before) (hrest : rest ≤ inventory)
    (h : inventory * after ≤ inventory' * before) :
    scaleRest rest before after ≤ inventory' ∧
      (inventory - rest) * after ≤ (inventory' - scaleRest rest before after) * before := by
  have h1 := (scaleRest_bounds (rest := rest) (after := after) hb).1
  have h2 : rest * after ≤ inventory * after := Nat.mul_le_mul_right _ hrest
  have h3 : scaleRest rest before after ≤ inventory' :=
    Nat.le_of_mul_le_mul_right (h1.trans (h2.trans h)) hb
  refine ⟨h3, ?_⟩
  rw [Nat.sub_mul, Nat.sub_mul]
  omega

/-- Adding liquidity and taking it out again never leaves a larger remainder. -/
theorem scaleRest_round_trip (hb : 0 < before) :
    scaleRest (scaleRest rest before after) after before ≤ rest := by
  have h1 := (scaleRest_bounds (rest := rest) (after := after) hb).1
  unfold scaleRest at *
  exact Nat.div_le_of_le_mul (by rw [Nat.mul_comm after]; exact h1)

end

end Refill

end Dusk
