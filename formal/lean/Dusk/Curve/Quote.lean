import Dusk.Arithmetic.MulDiv
import Mathlib.Data.List.TakeWhile

/-!
# Quotes

`cpmm_amount_out_nad`, `cpmm_amount_in_nad` and the segment loop of
`quote_exact_in_prevalidated`.

Every segment rounds for the pool, by less than one unit. Reserves are conserved
exactly, whatever the geometry holds. Five passes always suffice.
-/

namespace Dusk

/-! ## One segment -/

/-- `cpmm_amount_out_nad`: `⌊dx · y / (x + dx)⌋`. -/
def cpmmOut (x y dx : ℕ) : Res ℕ :=
  cadd 128 x dx >>= fun denominator =>
  require (0 < denominator) >>= fun _ => mulDiv dx y denominator

/-- `cpmm_amount_in_nad`: `⌈dy · x / (y - dy)⌉`. -/
def cpmmIn (x y dy : ℕ) : Res ℕ :=
  csub y dy >>= fun denominator =>
  require (0 < denominator) >>= fun _ => mulDivCeil dy x denominator

theorem cpmmOut_eq_ok {x y dx out : ℕ} (hy : y < 2 ^ 128) (h : cpmmOut x y dx = .ok out) :
    0 < x + dx ∧ out = dx * y / (x + dx) := by
  unfold cpmmOut at h
  simp only [Res.bind_eq_ok, cadd_eq_ok, require_eq_ok] at h
  obtain ⟨_, ⟨hlt, rfl⟩, _, hpos, h⟩ := h
  rw [mulDiv_eq hy hpos hlt] at h
  split at h
  · cases h; exact ⟨hpos, rfl⟩
  · cases h

/-- The quote always exists when the operands fit. It cannot overflow. -/
theorem cpmmOut_total {x y dx : ℕ} (hy : y < 2 ^ 128) (hpos : 0 < x + dx) (hlt : x + dx < 2 ^ 128) :
    cpmmOut x y dx = .ok (dx * y / (x + dx)) := by
  unfold cpmmOut
  rw [cadd_ok hlt, Res.ok_bind, require_of hpos, Res.ok_bind, mulDiv_eq hy hpos hlt, ite_eq_left]
  have : dx * y / (x + dx) ≤ y := by
    apply Nat.div_le_of_le_mul
    exact Nat.mul_le_mul_right y (Nat.le_add_left _ _)
  omega

/-- Exact-in rounding: the pool's product never falls, and one unit more of
output would make it fall. -/
theorem cpmmOut_rounding {x y dx out : ℕ} (hy : y < 2 ^ 128) (h : cpmmOut x y dx = .ok out) :
    out ≤ y ∧ x * y ≤ (x + dx) * (y - out) ∧ (x + dx) * y < x * y + (x + dx) * (out + 1) := by
  obtain ⟨hpos, rfl⟩ := cpmmOut_eq_ok hy h
  have h1 : dx * y / (x + dx) * (x + dx) ≤ dx * y := Nat.div_mul_le_self _ _
  have h2 : dx * y < (dx * y / (x + dx) + 1) * (x + dx) := (Nat.div_lt_iff_lt_mul hpos).1 (Nat.lt_succ_self _)
  have hle : dx * y / (x + dx) ≤ y := by
    apply Nat.div_le_of_le_mul
    exact Nat.mul_le_mul_right y (Nat.le_add_left _ _)
  generalize dx * y / (x + dx) = out at *
  obtain ⟨r, rfl⟩ := Nat.exists_eq_add_of_le hle
  refine ⟨hle, ?_, ?_⟩
  · rw [Nat.add_sub_cancel_left]; nlinarith
  · nlinarith

/-- Exact-out rounding: the input covers the output, and one unit less would
not. -/
theorem cpmmIn_rounding {x y dy input : ℕ} (hx : x < 2 ^ 128) (hy : y < 2 ^ 128)
    (h : cpmmIn x y dy = .ok input) :
    dy < y ∧ x * y ≤ (x + input) * (y - dy) ∧
      ∀ less, less < input → (x + less) * (y - dy) < x * y := by
  unfold cpmmIn at h
  simp only [Res.bind_eq_ok, csub_eq_ok, require_eq_ok] at h
  obtain ⟨_, ⟨hle, rfl⟩, _, hpos, h⟩ := h
  rw [mulDivCeil_eq hx hpos (by omega)] at h
  split at h
  swap
  · cases h
  cases h
  have key : ∀ q, cdiv (dy * x) (y - dy) ≤ q ↔ dy * x ≤ q * (y - dy) := fun q => cdiv_le_iff hpos
  have hy' : x * y = x * (y - dy) + dy * x := by
    obtain ⟨r, rfl⟩ := Nat.exists_eq_add_of_le hle
    rw [Nat.add_sub_cancel_left]; ring
  refine ⟨by omega, ?_, fun less hless => ?_⟩
  · have := (key _).1 le_rfl
    rw [hy', add_mul]; omega
  · have h2 : ¬ dy * x ≤ less * (y - dy) := fun hcon => absurd ((key less).2 hcon) (by omega)
    rw [hy', add_mul]; omega

/-- Buying `dy` and selling it straight back in the same segment never returns
more than was paid. -/
theorem cpmm_roundTrip {x y dx out back : ℕ} (hx : x + dx < 2 ^ 128) (hy : y < 2 ^ 128)
    (h1 : cpmmOut x y dx = .ok out) (h2 : cpmmOut (y - out) (x + dx) out = .ok back) :
    back ≤ dx := by
  obtain ⟨hle, hprod, -⟩ := cpmmOut_rounding hy h1
  obtain ⟨hpos, rfl⟩ := cpmmOut_eq_ok hx h2
  have hyy : y - out + out = y := Nat.sub_add_cancel hle
  rw [hyy] at hpos ⊢
  rw [Nat.div_le_iff_le_mul_add_pred hpos]
  obtain ⟨r, rfl⟩ := Nat.exists_eq_add_of_le hle
  rw [Nat.add_sub_cancel_left] at hprod
  nlinarith

/-! ## The segment loop -/

/-- A geometry seen from one trade direction. Coordinates are the input and
output reserves, boundaries are input coordinates in ascending order, and
`offsets i` holds the claims subtracted from both reserves in region `i`. -/
structure Directed where
  bounds : List ℕ
  offsets : ℕ → ℤ × ℤ

namespace Directed

/-- `branch_for_direction`: the first boundary still ahead of the point. -/
def region (g : Directed) (input : ℕ) : ℕ := (g.bounds.takeWhile (· ≤ input)).length

/-- `effective_reserves`: both reserves less the region's claims. -/
def effective (g : Directed) (i input output : ℕ) : Res (ℕ × ℕ) :=
  let x := (input : ℤ) - (g.offsets i).1
  let y := (output : ℤ) - (g.offsets i).2
  if 0 < x ∧ 0 < y ∧ x < 2 ^ 128 ∧ y < 2 ^ 128 then .ok (x.toNat, y.toNat) else .err

structure State where
  input : ℕ
  output : ℕ
  remaining : ℕ
  paid : ℕ
  deriving DecidableEq

/-- Trades `amount` inside region `i`. -/
def trade (g : Directed) (i : ℕ) (s : State) (amount : ℕ) : Res State :=
  g.effective i s.input s.output >>= fun e =>
  cpmmOut e.1 e.2 amount >>= fun out =>
  cadd 128 s.input amount >>= fun input =>
  csub s.output out >>= fun output =>
  csub s.remaining amount >>= fun remaining =>
  cadd 128 s.paid out >>= fun paid => .ok ⟨input, output, remaining, paid⟩

/-- The loop of `quote_exact_in_prevalidated`. `fuel` is 5 in the program. -/
def loop (g : Directed) : ℕ → State → Res State
  | 0, _ => .err
  | fuel + 1, s =>
    let i := g.region s.input
    let last := g.trade i s s.remaining >>= fun e => require (0 < e.paid) >>= fun _ => .ok e
    match g.bounds[i]? with
    | none => last
    | some bound =>
      if 0 < bound - s.input ∧ bound - s.input ≤ s.remaining then
        g.trade i s (bound - s.input) >>= fun s =>
        if s.remaining = 0 then .ok s else loop g fuel s
      else last

/-! ## Regions along the way -/

theorem getElem_length_takeWhile {α : Type} (p : α → Bool) :
    ∀ (l : List α) (h : (l.takeWhile p).length < l.length), p l[(l.takeWhile p).length] = false := by
  intro l
  induction l with
  | nil => intro h; simp at h
  | cons a l ih =>
    intro h
    by_cases ha : p a
    · simp only [List.takeWhile_cons, ha, ite_true, List.length_cons] at h ⊢
      simpa using ih (by omega)
    · simp only [List.takeWhile_cons, ha, Bool.false_eq_true, ite_false, List.length_nil] at h ⊢
      simpa using ha

/-- The boundary ahead of a point is strictly ahead. -/
theorem lt_bound {g : Directed} {x b : ℕ} (h : g.bounds[g.region x]? = some b) : x < b := by
  rw [List.getElem?_eq_some_iff] at h
  obtain ⟨hlen, rfl⟩ := h
  exact not_le.1 (of_decide_eq_false (getElem_length_takeWhile (fun b => decide (b ≤ x)) g.bounds hlen))

/-- And the one behind it is not ahead. -/
theorem bound_le {g : Directed} {x i b : ℕ} (hi : i < g.region x) (h : g.bounds[i]? = some b) :
    b ≤ x := by
  rw [List.getElem?_eq_some_iff] at h
  obtain ⟨hlen, rfl⟩ := h
  have h1 := List.mem_takeWhile_imp (List.getElem_mem hi)
  rw [(List.takeWhile_prefix (fun b => decide (b ≤ x))).getElem hi] at h1
  simpa using h1

theorem region_le {g : Directed} (x : ℕ) : g.region x ≤ g.bounds.length :=
  (List.takeWhile_prefix _).length_le

theorem length_takeWhile_le_getElem : ∀ (l : List ℕ), l.Pairwise (· < ·) →
    ∀ (k : ℕ) (h : k < l.length), (l.takeWhile (· ≤ l[k])).length = k + 1 := by
  intro l
  induction l with
  | nil => intro _ k h; simp at h
  | cons a l ih =>
    intro hs k h
    rw [List.pairwise_cons] at hs
    cases k with
    | zero =>
      have : l.takeWhile (· ≤ a) = [] := by
        cases l with
        | nil => rfl
        | cons b l => simp [hs.1 b (by simp)]
      simp [this]
    | succ k =>
      have hk : k < l.length := by simpa using h
      have : a ≤ l[k] := (hs.1 _ (List.getElem_mem hk)).le
      simp [this, ih hs.2 k hk]

/-- Reaching boundary `i` lands in region `i + 1`. -/
theorem region_bound {g : Directed} (hsorted : g.bounds.Pairwise (· < ·)) {i b : ℕ}
    (h : g.bounds[i]? = some b) : g.region b = i + 1 := by
  rw [List.getElem?_eq_some_iff] at h
  obtain ⟨hlen, rfl⟩ := h
  exact length_takeWhile_le_getElem g.bounds hsorted i hlen

/-! ## The path of a quote -/

/-- A trade inside region `i`, from the reserves `(x, y)` to `(x', y')`: the region's product
does not fall, and the input stops at or before the region's end. -/
structure Move (g : Directed) (i x y x' y' : ℕ) : Prop where
  input_le : x ≤ x'
  output_le : y' ≤ y
  /-- The effective reserves stay positive. -/
  base_pos : 0 < (x : ℤ) - (g.offsets i).1
  quote_nonneg : 0 ≤ (y' : ℤ) - (g.offsets i).2
  product : ((x : ℤ) - (g.offsets i).1) * (y - (g.offsets i).2) ≤
    (x' - (g.offsets i).1) * (y' - (g.offsets i).2)
  inside : ∀ b, g.bounds[i]? = some b → x' ≤ b

/-- Moves joined at region boundaries. The last index is the region of the last move. -/
inductive Walk (g : Directed) : ℕ → ℕ → ℕ → ℕ → ℕ → Prop
  | last {x y x' y' : ℕ} : g.Move (g.region x) x y x' y' → Walk g x y x' y' (g.region x)
  | cross {x y xm ym x' y' j : ℕ} : g.Move (g.region x) x y xm ym → g.bounds[g.region x]? = some xm →
      Walk g xm ym x' y' j → Walk g x y x' y' j

theorem effective_eq_ok {g : Directed} {i x y : ℕ} {e : ℕ × ℕ} (h : g.effective i x y = .ok e) :
    0 < e.1 ∧ e.1 < 2 ^ 128 ∧ e.2 < 2 ^ 128 ∧ (e.1 : ℤ) = x - (g.offsets i).1 ∧
      (e.2 : ℤ) = y - (g.offsets i).2 := by
  unfold effective at h
  dsimp only at h
  split at h
  swap
  · cases h
  rename_i hb
  cases h
  dsimp only
  omega

/-- What the pool's product has to be for a move of `d` in and `o` out. -/
theorem Move.of_product {g : Directed} {i x y d o : ℕ} {e : ℕ × ℕ} (he : g.effective i x y = .ok e)
    (ho : o ≤ e.2) (hoy : o ≤ y) (hprod : e.1 * e.2 ≤ (e.1 + d) * (e.2 - o))
    (hin : ∀ b, g.bounds[i]? = some b → x + d ≤ b) : g.Move i x y (x + d) (y - o) := by
  obtain ⟨hpos, -, -, h1, h2⟩ := effective_eq_ok he
  obtain ⟨X, Y⟩ := e
  dsimp only at *
  have e1 : ((x + d : ℕ) : ℤ) - (g.offsets i).1 = ((X + d : ℕ) : ℤ) := by push_cast; omega
  have e2 : ((y - o : ℕ) : ℤ) - (g.offsets i).2 = ((Y - o : ℕ) : ℤ) := by
    push_cast [Nat.cast_sub hoy, Nat.cast_sub ho]; omega
  refine ⟨Nat.le_add_right _ _, Nat.sub_le _ _, by omega, by omega, ?_, hin⟩
  rw [← h1, ← h2, e1, e2]
  exact_mod_cast hprod

theorem trade_move {g : Directed} {i amount : ℕ} {s t : State} (h : g.trade i s amount = .ok t)
    (hin : ∀ b, g.bounds[i]? = some b → s.input + amount ≤ b) :
    g.Move i s.input s.output t.input t.output ∧ t.input = s.input + amount ∧
      s.remaining = t.remaining + amount ∧ t.output + t.paid = s.output + s.paid := by
  unfold trade at h
  simp only [Res.bind_eq_ok, cadd_eq_ok, csub_eq_ok] at h
  obtain ⟨e, he, out, hout, _, ⟨-, rfl⟩, _, ⟨h1, rfl⟩, _, ⟨h2, rfl⟩, _, ⟨-, rfl⟩, h⟩ := h
  cases h
  obtain ⟨hle, hprod, -⟩ := cpmmOut_rounding (effective_eq_ok he).2.2.1 hout
  exact ⟨.of_product he hle h1 hprod hin, rfl, by dsimp only; omega, by dsimp only; omega⟩

/-- Exact input: the path of the quote, and exact conservation. The input reserve grows by
the input, the output reserve falls by what is paid, whatever the geometry holds. -/
theorem loop_walk {g : Directed} : ∀ (fuel : ℕ) (s t : State), g.loop fuel s = .ok t →
    (∃ j, g.Walk s.input s.output t.input t.output j) ∧ t.input = s.input + s.remaining ∧
      t.output + t.paid = s.output + s.paid := by
  intro fuel
  induction fuel with
  | zero => intro s t h; cases h
  | succ fuel ih =>
    intro s t h
    have hlast : ∀ t, (g.trade (g.region s.input) s s.remaining >>= fun e =>
        require (0 < e.paid) >>= fun _ => .ok e) = .ok t →
        (∀ b, g.bounds[g.region s.input]? = some b → s.input + s.remaining ≤ b) →
        (∃ j, g.Walk s.input s.output t.input t.output j) ∧ t.input = s.input + s.remaining ∧
          t.output + t.paid = s.output + s.paid := by
      intro t h hin
      simp only [Res.bind_eq_ok, require_eq_ok] at h
      obtain ⟨e, he, _, -, h⟩ := h
      cases h
      obtain ⟨hmove, h1, -, h2⟩ := trade_move he hin
      exact ⟨⟨_, .last hmove⟩, h1, h2⟩
    unfold loop at h
    dsimp only at h
    split at h
    · rename_i hnone
      exact hlast t h (by intro b hb; rw [hnone] at hb; cases hb)
    · rename_i bound hbound
      have hahead := lt_bound hbound
      split at h
      swap
      · rename_i hb
        refine hlast t h ?_
        intro b hb'
        rw [hbound] at hb'
        cases hb'
        omega
      rename_i hb
      rw [Res.bind_eq_ok] at h
      obtain ⟨m, hm, h⟩ := h
      obtain ⟨hmove, h1, h2, h3⟩ := trade_move hm (by
        intro b hb'; rw [hbound] at hb'; cases hb'; omega)
      split at h
      · cases h
        exact ⟨⟨_, .last hmove⟩, by omega, h3⟩
      · obtain ⟨⟨j, hj⟩, h4, h5⟩ := ih m t h
        have hmb : m.input = bound := by omega
        exact ⟨⟨j, .cross hmove (hmb ▸ hbound) hj⟩, by omega, by omega⟩

/-- One pass more than the number of boundaries is enough: with four
boundaries the fifth pass is always the last, so the loop never runs out. -/
theorem loop_fuel {g : Directed} (hsorted : g.bounds.Pairwise (· < ·)) :
    ∀ (fuel : ℕ) (s : State), g.bounds.length < g.region s.input + fuel →
      ∀ more, g.loop (fuel + more) s = g.loop fuel s := by
  intro fuel
  induction fuel with
  | zero =>
    intro s h
    have : g.region s.input ≤ g.bounds.length := (List.takeWhile_prefix _).length_le
    omega
  | succ fuel ih =>
    intro s h more
    rw [Nat.add_right_comm]
    unfold loop
    dsimp only
    cases hb : g.bounds[g.region s.input]? with
    | none => rfl
    | some bound =>
      dsimp only
      split
      swap
      · rfl
      rename_i hcond
      cases ht : g.trade (g.region s.input) s (bound - s.input) with
      | err => rfl
      | panic => rfl
      | ok m =>
        rw [Res.ok_bind, Res.ok_bind]
        split
        · rfl
        · apply ih
          obtain ⟨-, hin, -, -⟩ := trade_move ht (by
            intro b hb'; rw [hb] at hb'; cases hb'; omega)
          have hmb : m.input = bound := by omega
          have := region_bound hsorted hb
          rw [hmb]
          omega

/-! ## Exact output -/

/-- The loop of `quote_exact_out`. Here `remaining` is the output still wanted and `paid`
the input charged so far. -/
def loopOut (g : Directed) : ℕ → State → Res State
  | 0, _ => .err
  | fuel + 1, s =>
    let i := g.region s.input
    let last :=
      g.effective i s.input s.output >>= fun e =>
      cpmmIn e.1 e.2 s.remaining >>= fun cost =>
      require (0 < cost) >>= fun _ =>
      cadd 128 s.input cost >>= fun input =>
      csub s.output s.remaining >>= fun output =>
      cadd 128 s.paid cost >>= fun paid => .ok ⟨input, output, 0, paid⟩
    match g.bounds[i]? with
    | none => last
    | some bound =>
      if bound - s.input = 0 then last
      else
        g.effective i s.input s.output >>= fun e =>
        cpmmOut e.1 e.2 (bound - s.input) >>= fun out =>
        if out ≤ s.remaining then
          csub s.output out >>= fun output =>
          cadd 128 s.paid (bound - s.input) >>= fun paid =>
          if s.remaining - out = 0 then .ok ⟨bound, output, 0, paid⟩
          else loopOut g fuel ⟨bound, output, s.remaining - out, paid⟩
        else last

/-- Exact output: the same, with the output fixed and the input rounded up. The last segment
stops at or before the boundary because less input would already pay for the output. -/
theorem loopOut_walk {g : Directed} : ∀ (fuel : ℕ) (s t : State), g.loopOut fuel s = .ok t →
    (∃ j, g.Walk s.input s.output t.input t.output j) ∧ t.output + s.remaining = s.output ∧
      t.input + s.paid = s.input + t.paid := by
  intro fuel
  induction fuel with
  | zero => intro s t h; cases h
  | succ fuel ih =>
    intro s t h
    have hlast : ∀ t, (g.effective (g.region s.input) s.input s.output >>= fun e =>
        cpmmIn e.1 e.2 s.remaining >>= fun cost =>
        require (0 < cost) >>= fun _ =>
        cadd 128 s.input cost >>= fun input =>
        csub s.output s.remaining >>= fun output =>
        cadd 128 s.paid cost >>= fun paid => (.ok ⟨input, output, 0, paid⟩ : Res State)) = .ok t →
        (∀ b, g.bounds[g.region s.input]? = some b → ∃ e out,
          g.effective (g.region s.input) s.input s.output = .ok e ∧
          cpmmOut e.1 e.2 (b - s.input) = .ok out ∧ s.remaining < out) →
        (∃ j, g.Walk s.input s.output t.input t.output j) ∧ t.output + s.remaining = s.output ∧
          t.input + s.paid = s.input + t.paid := by
      intro t h hin
      simp only [Res.bind_eq_ok, require_eq_ok, cadd_eq_ok, csub_eq_ok] at h
      obtain ⟨e, he, cost, hcost, _, -, _, ⟨-, rfl⟩, _, ⟨h1, rfl⟩, _, ⟨-, rfl⟩, h⟩ := h
      cases h
      obtain ⟨-, hx, hy, -, -⟩ := effective_eq_ok he
      obtain ⟨hlt, hprod, hmin⟩ := cpmmIn_rounding hx hy hcost
      refine ⟨⟨_, .last (.of_product he hlt.le h1 hprod ?_)⟩, by dsimp only; omega, by dsimp only; omega⟩
      intro b hb
      have hahead := lt_bound hb
      obtain ⟨e', out, he', hout, hgt⟩ := hin b hb
      rw [he] at he'
      cases he'
      obtain ⟨hle, hprod', -⟩ := cpmmOut_rounding hy hout
      by_contra hcon
      have h2 := hmin (b - s.input) (by omega)
      have h3 : (e.1 + (b - s.input)) * (e.2 - out) ≤ (e.1 + (b - s.input)) * (e.2 - s.remaining) :=
        Nat.mul_le_mul_left _ (by omega)
      omega
    unfold loopOut at h
    dsimp only at h
    split at h
    · rename_i hnone
      exact hlast t h (by intro b hb; rw [hnone] at hb; cases hb)
    · rename_i bound hbound
      have hahead := lt_bound hbound
      rw [ite_eq_right (by omega)] at h
      rw [Res.bind_eq_ok] at h
      obtain ⟨e, he, h⟩ := h
      rw [Res.bind_eq_ok] at h
      obtain ⟨out, hout, h⟩ := h
      split at h
      swap
      · rename_i hgt
        refine hlast t h ?_
        intro b hb
        rw [hbound] at hb
        cases hb
        exact ⟨e, out, he, hout, by omega⟩
      rename_i hle
      simp only [Res.bind_eq_ok, cadd_eq_ok, csub_eq_ok] at h
      obtain ⟨_, ⟨h1, rfl⟩, _, ⟨-, rfl⟩, h⟩ := h
      obtain ⟨ho, hprod, -⟩ := cpmmOut_rounding (effective_eq_ok he).2.2.1 hout
      have hmove := Move.of_product he ho h1 hprod (by
        intro b hb; rw [hbound] at hb; cases hb; omega)
      have hsum : s.input + (bound - s.input) = bound := by omega
      rw [hsum] at hmove
      split at h
      · cases h
        exact ⟨⟨_, .last hmove⟩, by dsimp only; omega, by dsimp only; omega⟩
      · obtain ⟨⟨j, hj⟩, h4, h5⟩ := ih _ t h
        dsimp only at h4 h5
        exact ⟨⟨j, .cross hmove hbound hj⟩, by omega, by omega⟩

end Directed

end Dusk
