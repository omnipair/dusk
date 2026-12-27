import Dusk.Accounting.Margin
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Ring

/-!
# Moving the center of the curve

`advance_one_concentrated_controller_target` in `transitions/amm/mod.rs`, with the budget and the retention
target in `AmmState`. A concentrated pool holds its liquidity around a center. The first operation of a slot
may move that center toward an average of the pool's own prices. The reserves stay as they are, so a move
toward the price costs depth, and a bucket of retained fees has to pay for it.

* `State.advance_between`: a move ends between the old center and the pool's price, and no further than the
  average.
* `State.advance_kept`: a move never lowers the depth behind a share. Either the priced reserves keep it by
  themselves, or the bucket is paid into the pool and makes up for all of it (`State.advance_paid`).
* `State.advance_once`, `State.advance_decided`: a slot gets one decision.
* `Budget.Reached.spent`: the program also keeps a budget of depth above a protected floor. No sequence of
  liquidity changes, losses, moves and reshapings ever puts anything into it. So the bucket is the only thing
  that can pay for a move.
* `toward_eq`, `toward_near`: the length of a move.
* `Target.of_covered`, `Target.of_order`, `syncCap_eq`: the target that decides how long fees are retained.

What keeping the depth means for the value of a share is in `Dusk.Curve.Recenter`.
-/

namespace Dusk

namespace Center

/-! ## Where the center goes -/

/-- `abs_diff`. -/
def gap (a b : ℕ) : ℕ := (a - b) + (b - a)

/-- Distance of a price from the center, in parts of `1/N` of the center. -/
def distance (N center price : ℕ) : ℕ := gap center price * N / center

/-- `concentrated_recenter_target_e18`: the price average, but no further than the pool's own price. -/
def aim (N adjust center average spot : ℕ) : ℕ :=
  if distance N center average ≤ adjust then average else max (min center spot) (min average (max center spot))

/-- A fifth of the distance, or the adjustment step if that is more. -/
def stride (adjust d : ℕ) : ℕ := max adjust (d / 5)

/-- The next center on the way to `target`: the part `s / d` of the way. -/
def toward (center target s d : ℕ) : ℕ :=
  if center ≤ target then center + (target - center) * s / d else center - cdiv ((center - target) * s) d

/-- A deferred center is still on the way to `target`. -/
def reaches (center target c : ℕ) : Bool := if center < c then decide (c ≤ target) else decide (target ≤ c)

/-- `b` lies between `a` and `c`. -/
def Between (a b c : ℕ) : Prop := (a ≤ b ∧ b ≤ c) ∨ (c ≤ b ∧ b ≤ a)

variable {N adjust center average spot target s d : ℕ}

/-- The comment in the program: `floor((center * (distance - step) + target * step) / distance)`. -/
theorem toward_eq (hs : s ≤ d) (hd : 0 < d) : toward center target s d = (center * (d - s) + target * s) / d := by
  obtain ⟨r, rfl⟩ := Nat.exists_eq_add_of_le hs
  rw [Nat.add_sub_cancel_left]
  unfold toward
  split
  · rename_i h
    obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le h
    rw [Nat.add_sub_cancel_left, show center * r + (center + k) * s = k * s + center * (s + r) by ring,
      Nat.add_mul_div_right _ _ hd, Nat.add_comm]
  · rename_i h
    obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le (Nat.le_of_not_le h)
    rw [Nat.add_sub_cancel_left, show (target + k) * r + target * s = k * r + target * (s + r) by ring,
      Nat.add_mul_div_right _ _ hd]
    generalize hq : cdiv (k * s) (s + r) = q
    have h1 : q ≤ k := by
      rw [← hq, cdiv_le_iff hd]; exact Nat.mul_le_mul_left k (Nat.le_add_right s r)
    have h2 : k * s ≤ q * (s + r) := by rw [← hq]; exact Margin.le_cdiv_mul hd
    have h3 : k * s + (s + r) > q * (s + r) := by
      by_contra hc
      rw [not_lt] at hc
      rcases Nat.eq_zero_or_pos q with h0 | h0
      · subst h0; omega
      · obtain ⟨p, rfl⟩ : ∃ p, q = p + 1 := ⟨q - 1, by omega⟩
        have : cdiv (k * s) (s + r) ≤ p := by
          rw [cdiv_le_iff hd]
          have : (p + 1) * (s + r) = p * (s + r) + (s + r) := by ring
          omega
        omega
    obtain ⟨m, rfl⟩ := Nat.exists_eq_add_of_le h1
    have h4 : (q + m) * r / (s + r) = m := by
      refine Nat.div_eq_of_lt_le ?_ ?_
      · have e : (q + m) * r + (q + m) * s = q * (s + r) + m * (s + r) := by ring
        omega
      · have e : (q + m) * r + (q + m) * s = q * (s + r) + m * (s + r) := by ring
        have e' : (m + 1) * (s + r) = m * (s + r) + (s + r) := by ring
        omega
    omega

theorem toward_between (hs : s ≤ d) (hd : 0 < d) : Between center (toward center target s d) target := by
  unfold toward
  split
  · rename_i h
    left
    have : (target - center) * s / d ≤ target - center :=
      Nat.div_le_of_le_mul (by rw [Nat.mul_comm d]; exact Nat.mul_le_mul_left _ hs)
    generalize (target - center) * s / d = q at *
    omega
  · right
    have : cdiv ((center - target) * s) d ≤ center - target := by
      rw [cdiv_le_iff hd]; exact Nat.mul_le_mul_left _ hs
    omega

/-- A move is as long as its stride, up to the rounding of the distance and of the price. -/
theorem toward_near (hs : s ≤ d) (hd : 0 < d) (h : d = distance N center target) (hc : 0 < center) :
    gap center (toward center target s d) * N ≤ (s + 1) * center + N := by
  have h1 : gap center target * N < (d + 1) * center := by
    rw [h]; exact Nat.lt_mul_of_div_lt (Nat.lt_succ_self _) hc
  -- The part of the way, before rounding.
  have h2 : gap center target * s * N ≤ d * ((s + 1) * center) := by
    calc gap center target * s * N = gap center target * N * s := by ring
      _ ≤ (d + 1) * center * s := Nat.mul_le_mul_right s h1.le
      _ = (d * s + s) * center := by ring
      _ ≤ (d * s + d) * center := Nat.mul_le_mul_right _ (Nat.add_le_add_left hs _)
      _ = d * ((s + 1) * center) := by ring
  have key : ∀ m, m * d ≤ gap center target * s + d → m * N ≤ (s + 1) * center + N := by
    intro m hm
    refine Nat.le_of_mul_le_mul_left ?_ hd
    calc d * (m * N) = m * d * N := by ring
      _ ≤ (gap center target * s + d) * N := Nat.mul_le_mul_right N hm
      _ = gap center target * s * N + d * N := by ring
      _ ≤ d * ((s + 1) * center) + d * N := Nat.add_le_add_right h2 _
      _ = d * ((s + 1) * center + N) := by ring
  apply key
  unfold toward gap
  split
  · rename_i h
    have h3 := Nat.div_mul_le_self ((target - center) * s) d
    generalize (target - center) * s / d = q at *
    rw [show center - (center + q) + (center + q - center) = q by omega,
      show center - target + (target - center) = target - center by omega]
    omega
  · rename_i h
    have h3 : cdiv ((center - target) * s) d ≤ center - target := by
      rw [cdiv_le_iff hd]; exact Nat.mul_le_mul_left _ hs
    have h4 : cdiv ((center - target) * s) d * d ≤ (center - target) * s + d := by
      unfold cdiv
      have := Nat.div_mul_le_self ((center - target) * s) d
      split <;> rw [Nat.add_mul] <;> omega
    generalize cdiv ((center - target) * s) d = q at *
    rw [show center - (center - q) + (center - q - center) = q by omega,
      show center - target + (target - center) = center - target by omega]
    exact h4

/-- Whatever is worth a move lies between the center and the pool's price, and between it and the average. -/
theorem aim_between (h : adjust < distance N center (aim N adjust center average spot)) :
    Between center (aim N adjust center average spot) spot ∧
      Between center (aim N adjust center average spot) average := by
  have h0 : aim N adjust center average spot ≠ center := by
    intro hc
    rw [hc] at h
    unfold distance gap at h
    simp at h
  unfold aim at h h0 ⊢
  split at h
  · omega
  rename_i h1
  rw [ite_eq_right h1] at h0 ⊢
  unfold Between
  omega

/-! ## The protected budget -/

/-- Depth behind one srLP share, and the part of it that moves may not spend. -/
structure Budget where
  depth : ℕ
  floor : ℕ
  deriving DecidableEq

/-- `u128::MAX`. -/
def top : ℕ := 340282366920938463463374607431768211455

namespace Budget

variable (b : Budget)

/-- `spendable_protected_profit_nad`. -/
def spendable : ℕ := b.depth - b.floor

/-- `checkpoint_neutral_liquidity`. -/
def neutral (d : ℕ) : Budget := ⟨d, d - b.spendable⟩

/-- `checkpoint_recenter_or_loss`. -/
def moved (d : ℕ) : Budget := ⟨d, if b.depth < d then min (b.floor + (d - b.depth)) top else b.floor⟩

/-- `apply_concentrated_curve_parameter_update`. -/
def reshaped (d : ℕ) : Budget := ⟨d, cdiv (b.floor * d) b.depth⟩

/-- Nothing can be spent. -/
def Spent : Prop := b.depth ≤ b.floor

variable {b}

theorem spent_iff : b.Spent ↔ b.spendable = 0 := Nat.sub_eq_zero_iff_le.symm

/-- Deposits, withdrawals, interest and trades keep the budget, unless the depth falls below it. -/
theorem spendable_neutral (d : ℕ) : (b.neutral d).spendable = min b.spendable d := by
  unfold neutral spendable; dsimp only; omega

/-- A move or a loss never adds to the budget. -/
theorem spendable_moved {d : ℕ} (hd : d ≤ top) : (b.moved d).spendable ≤ b.spendable := by
  unfold moved spendable; dsimp only; split <;> omega

/-- A new shape keeps the budget in proportion to the depth, rounded down. -/
theorem spendable_reshaped {d : ℕ} (h : 0 < b.depth) :
    (b.reshaped d).spendable = b.spendable * d / b.depth := by
  unfold reshaped spendable
  dsimp only
  rcases Nat.le_total b.depth b.floor with h1 | h1
  · rw [Nat.sub_eq_zero_of_le h1, Nat.zero_mul, Nat.zero_div, Nat.sub_eq_zero_iff_le]
    refine Nat.le_of_mul_le_mul_right (le_trans ?_ (Margin.le_cdiv_mul h)) h
    rw [Nat.mul_comm]; exact Nat.mul_le_mul_right d h1
  · obtain ⟨k, hk⟩ := Nat.exists_eq_add_of_le h1
    -- The floor and the budget are the two parts `floor / depth` and `k / depth` of the new depth.
    have h2 := toward_eq (center := d) (target := 0) (s := b.floor) (d := b.depth) h1 h
    rw [Nat.zero_mul, Nat.add_zero] at h2
    unfold toward at h2
    split at h2
    · rename_i h3
      have : d = 0 := by omega
      subst this; simp
    · rw [Nat.sub_zero] at h2
      rw [Nat.mul_comm b.floor d, h2, Nat.mul_comm]

/-- What can happen to a pool from its first deposit on. -/
inductive Reached : Budget → Prop
  | start (d : ℕ) : Reached ⟨d, d⟩
  | neutral {b : Budget} (h : Reached b) (d : ℕ) : Reached (b.neutral d)
  | moved {b : Budget} (h : Reached b) {d : ℕ} (hd : d ≤ top) : Reached (b.moved d)
  | reshaped {b : Budget} (h : Reached b) (h0 : 0 < b.depth) (d : ℕ) : Reached (b.reshaped d)

theorem Spent.neutral (h : b.Spent) (d : ℕ) : (b.neutral d).Spent := by
  rw [spent_iff] at h ⊢; rw [spendable_neutral, h, Nat.zero_min]

theorem Spent.moved (h : b.Spent) {d : ℕ} (hd : d ≤ top) : (b.moved d).Spent := by
  rw [spent_iff] at h ⊢; have := spendable_moved (b := b) hd; omega

theorem Spent.reshaped (h : b.Spent) (h0 : 0 < b.depth) (d : ℕ) : (b.reshaped d).Spent := by
  rw [spent_iff] at h ⊢; rw [spendable_reshaped h0, h, Nat.zero_mul, Nat.zero_div]

/-- **The budget is always empty**, as the comment on `refresh_retention_gate` and `CONCENTRATION.md` say. -/
theorem Reached.spent (h : b.Reached) : b.Spent := by
  induction h with
  | start d => exact le_rfl
  | neutral _ d ih => exact ih.neutral d
  | moved _ hd ih => exact ih.moved hd
  | reshaped _ h0 d ih => exact ih.reshaped h0 d

end Budget

/-! ## How long fees are retained -/

/-- `mul_bps_ceil`. -/
def part (value bps : ℕ) : ℕ := cdiv (value * bps) 10000

/-- `retention_target` and the fields it sets: 125% of the loss of depth and one basis point of the depth, but
at most one percent of it. -/
structure Target where
  required : ℕ
  stop : ℕ
  cap : ℕ
  saturated : Bool
  stale : Bool
  deriving DecidableEq

/-- What a move that loses the depth `loss` has to find in the budget. -/
def covered (depth loss : ℕ) : ℕ := if loss = 0 then 0 else part loss 12500 + part depth 1

def Target.of (depth loss : ℕ) : Target :=
  if depth = 0 ∨ loss = 0 then ⟨0, 0, part depth 100, false, false⟩
  else
    let raw := part loss 12500 + part depth 1
    let required := min raw (part depth 100)
    ⟨required, min (required + max (part required 1000) (part depth 1)) (part depth 100), part depth 100,
      decide (part depth 100 < raw), false⟩

/-- `sync_stale_retention_cap`, which avoids the wide product. -/
def syncCap (depth : ℕ) : ℕ := depth / 10000 * 100 + cdiv (depth % 10000 * 100) 10000

/-- `mark_retention_target_stale`: the reserves changed, so the target waits for the next decision. -/
def Target.outdated (t : Target) (depth : ℕ) : Target :=
  ⟨min t.required (syncCap depth), min t.stop (syncCap depth), syncCap depth,
    t.saturated || decide (syncCap depth < t.required), true⟩

/-- `refresh_retention_gate`. -/
def Target.retains (t : Target) : Bool := t.stale || decide (0 < t.required)

theorem part_pos {value bps : ℕ} (hv : 0 < value) (hb : 0 < bps) : 0 < part value bps := by
  unfold part
  by_contra h
  have h1 := (cdiv_le_iff (p := value * bps) (q := 0) (show 0 < 10000 by norm_num)).1 (by omega)
  have := Nat.mul_pos hv hb
  omega

theorem syncCap_eq (depth : ℕ) : syncCap depth = part depth 100 := by
  unfold syncCap part cdiv
  split <;> split <;> omega

theorem Target.of_order (depth loss : ℕ) :
    (Target.of depth loss).required ≤ (Target.of depth loss).stop ∧
      (Target.of depth loss).stop ≤ (Target.of depth loss).cap := by
  unfold Target.of
  split
  · exact ⟨le_rfl, Nat.zero_le _⟩
  · dsimp only; omega

theorem Target.outdated_order {t : Target} (h : t.required ≤ t.stop) (depth : ℕ) :
    (t.outdated depth).required ≤ (t.outdated depth).stop ∧ (t.outdated depth).stop ≤ (t.outdated depth).cap := by
  unfold Target.outdated; dsimp only; omega

/-- Fees are retained exactly while a move is known that costs depth, or while none has been priced yet. -/
theorem Target.of_retains (depth loss : ℕ) : (Target.of depth loss).retains = true ↔ 0 < depth ∧ 0 < loss := by
  unfold Target.of Target.retains
  split
  · simp; omega
  · rename_i h
    have h1 := part_pos (value := depth) (bps := 1) (by omega) (by norm_num)
    have h2 := part_pos (value := depth) (bps := 100) (by omega) (by norm_num)
    simp only [Bool.false_or, decide_eq_true_eq]
    omega

/-- Unless the cap cuts it, the target is what the move has to find. -/
theorem Target.of_covered {depth loss : ℕ} (hd : 0 < depth) (h : (Target.of depth loss).saturated = false) :
    (Target.of depth loss).required = covered depth loss := by
  unfold Target.of covered at *
  by_cases h0 : loss = 0
  · simp [h0]
  · rw [ite_eq_right (show ¬(depth = 0 ∨ loss = 0) by omega)] at h ⊢
    rw [ite_eq_right h0]
    simp only [decide_eq_false_iff_not] at h
    dsimp only
    omega

/-- It covers the loss with a quarter to spare. -/
theorem le_covered (depth loss : ℕ) : loss * 5 ≤ covered depth loss * 4 := by
  unfold covered
  split
  · rename_i h; omega
  · have h1 : loss * 12500 ≤ part loss 12500 * 10000 := Margin.le_cdiv_mul (by norm_num)
    omega

theorem covered_zero {depth loss : ℕ} (h : covered depth loss = 0) : loss = 0 := by
  have := le_covered depth loss; omega

/-! ## What pays for a move -/

/-- Depth behind a share around the new center: with the priced reserves as they are, and with the bucket paid
in. The second is `none` without a bucket, or when the hedge vaults cannot take their part of it. The first is
`none` when no curve can be fitted, and then the operation fails. -/
structure Offer where
  plain : Option ℕ
  rich : Option ℕ

inductive Funding
  /-- The new curve keeps the reserves. -/
  | free (depth : ℕ)
  /-- The bucket is paid into the pool. -/
  | paid (depth : ℕ)
  /-- Nothing pays for the loss of depth, and the move waits. -/
  | short (loss : ℕ)
  deriving DecidableEq

/-- `recenter_is_funded`. -/
def funded (b : Budget) (cap loss : ℕ) : Bool :=
  decide (covered b.depth loss ≤ cap) && decide (covered b.depth loss ≤ b.spendable)

def Offer.decide (o : Offer) (b : Budget) (cap : ℕ) : Option Funding :=
  match o.rich with
  | some r =>
    if b.depth ≤ r then o.plain.map fun d => if b.depth ≤ d then .free d else .paid r
    else some (if funded b cap (b.depth - r) then .free r else .short (b.depth - r))
  | none => o.plain.map fun d => if funded b cap (b.depth - d) then .free d else .short (b.depth - d)

theorem funded_spent {b : Budget} {cap loss : ℕ} (hb : b.Spent) (h : funded b cap loss = true) : loss = 0 := by
  unfold funded at h
  rw [Bool.and_eq_true, decide_eq_true_eq, decide_eq_true_eq, Budget.spent_iff.1 hb] at h
  exact covered_zero (Nat.le_zero.1 h.2)

/-- With an empty budget, reserves that stay as they are must keep the depth by themselves. -/
theorem Offer.decide_free {o : Offer} {b : Budget} {cap d : ℕ} (hb : b.Spent)
    (h : o.decide b cap = some (.free d)) : o.plain = some d ∧ b.depth ≤ d := by
  unfold Offer.decide at h
  split at h
  · split at h
    · obtain ⟨d', h1, h2⟩ := Option.map_eq_some_iff.1 h
      split at h2
      · cases h2; exact ⟨h1, by assumption⟩
      · cases h2
    · rename_i r _ h1
      split at h
      · rename_i h2
        have := funded_spent hb h2
        omega
      · cases h
  · obtain ⟨d', h1, h2⟩ := Option.map_eq_some_iff.1 h
    split at h2
    · rename_i h3
      cases h2
      have := funded_spent hb h3
      exact ⟨h1, by omega⟩
    · cases h2

/-- The bucket is paid in only for a move that the reserves alone cannot make, and only when it makes up for all
of the loss. -/
theorem Offer.decide_paid {o : Offer} {b : Budget} {cap d : ℕ} (h : o.decide b cap = some (.paid d)) :
    o.rich = some d ∧ b.depth ≤ d ∧ ∃ p, o.plain = some p ∧ p < b.depth := by
  unfold Offer.decide at h
  split at h
  · rename_i r hr
    split at h
    · obtain ⟨d', h1, h2⟩ := Option.map_eq_some_iff.1 h
      split at h2
      · cases h2
      · rename_i h3 h4
        cases h2
        exact ⟨hr, h3, d', h1, Nat.lt_of_not_le h4⟩
    · split at h <;> cases h
  · obtain ⟨d', -, h2⟩ := Option.map_eq_some_iff.1 h
    split at h2 <;> cases h2

/-! ## The controller -/

/-- `DeferredControllerTarget`. -/
structure Pending where
  center : ℕ
  created : ℕ
  required : ℕ
  saturated : Bool
  deriving DecidableEq

structure State where
  center : ℕ
  /-- `last_adjustment_slot`. -/
  decided : ℕ
  budget : Budget
  target : Target
  pending : Option Pending
  /-- Something is in the bucket. -/
  bucket : Bool
  deriving DecidableEq

/-- What an operation finds when it runs the controller. -/
structure View where
  N : ℕ
  /-- `adjustment_step_nad`; zero, or a curve without layers, turns the controller off. -/
  adjust : ℕ
  layered : Bool
  slot : ℕ
  average : ℕ
  spot : ℕ
  offer : ℕ → Offer

namespace State

/-- No move is wanted, so nothing is retained for one. -/
def settled (s : State) : State := { s with target := .of s.budget.depth 0 }

/-- The slot has had its decision. -/
def seen (s : State) (slot : ℕ) : State := { s with decided := slot }

/-- Commit the move to `c`, or defer it. -/
def fund (v : View) (s : State) (c : ℕ) : Option State :=
  ((v.offer c).decide s.budget s.target.cap).map fun
    | .free d => ⟨c, v.slot, s.budget.moved d, s.target.outdated d, none, s.bucket⟩
    | .paid d => ⟨c, v.slot, s.budget.moved d, s.target.outdated d, none, false⟩
    | .short loss =>
      let t := Target.of s.budget.depth loss
      ⟨s.center, v.slot, s.budget, t, some ⟨c, v.slot, t.required, t.saturated⟩, s.bucket⟩

/-- No move is pending: look for one. -/
def fresh (v : View) (s : State) : Option State :=
  let t := aim v.N v.adjust s.center v.average v.spot
  let d := distance v.N s.center t
  if d ≤ stride v.adjust d then some (s.settled.seen v.slot)
  else if v.slot ≤ s.decided then some s
  else if toward s.center t (stride v.adjust d) d = s.center then some (s.settled.seen v.slot)
  else s.fund v (toward s.center t (stride v.adjust d) d)

/-- `advance_one_concentrated_controller_target`. `none` when it fails. -/
def advance (v : View) (s : State) : Option State :=
  if v.layered = false ∨ v.adjust = 0 then some { s.settled with pending := none }
  else
    match s.pending with
    | none => s.fresh v
    | some m =>
      let t := aim v.N v.adjust s.center v.average v.spot
      if v.slot ≤ m.created then some (s.seen v.slot)
      else if v.slot ≤ s.decided then some s
      else if distance v.N s.center t ≤ v.adjust ∨ reaches s.center t m.center = false then
        fresh v { s.settled with pending := none }
      else if m.saturated = true ∧ s.bucket = false then some (s.seen v.slot)
      else s.fund v m.center

variable {v : View} {s s' : State} {c : ℕ}

/-- What a run of the controller can do: leave the curve, or commit a move. -/
inductive Outcome (v : View) (s s' : State) : Prop
  | still (center : s'.center = s.center) (budget : s'.budget = s.budget) (bucket : s'.bucket = s.bucket)
  | moved (first : s.decided < v.slot) (d : ℕ)
      (funding : ∃ cap, (v.offer s'.center).decide s.budget cap = some (.free d) ∧ s'.bucket = s.bucket ∨
        (v.offer s'.center).decide s.budget cap = some (.paid d) ∧ s'.bucket = false)
      (budget : s'.budget = s.budget.moved d) (decided : s'.decided = v.slot)
      (spot : Between s.center s'.center v.spot) (average : Between s.center s'.center v.average)

theorem fund_outcome (h : s.fund v c = some s') (hs : s.decided < v.slot) (h1 : Between s.center c v.spot)
    (h2 : Between s.center c v.average) : Outcome v s s' ∧ s'.decided = v.slot := by
  unfold fund at h
  obtain ⟨f, hf, h⟩ := Option.map_eq_some_iff.1 h
  cases f with
  | free d => cases h; exact ⟨.moved hs d ⟨_, .inl ⟨hf, rfl⟩⟩ rfl rfl h1 h2, rfl⟩
  | paid d => cases h; exact ⟨.moved hs d ⟨_, .inr ⟨hf, rfl⟩⟩ rfl rfl h1 h2, rfl⟩
  | short loss => cases h; exact ⟨.still rfl rfl rfl, rfl⟩

theorem fresh_outcome (h : s.fresh v = some s') : Outcome v s s' ∧ (s.decided < v.slot → s'.decided = v.slot) := by
  unfold fresh at h
  dsimp only at h
  split at h
  · cases h; exact ⟨.still rfl rfl rfl, fun _ => rfl⟩
  rename_i h1
  split at h
  · cases h; exact ⟨.still rfl rfl rfl, fun _ => by omega⟩
  rename_i h2
  split at h
  · cases h; exact ⟨.still rfl rfl rfl, fun _ => rfl⟩
  have h3 : v.adjust < distance v.N s.center (aim v.N v.adjust s.center v.average v.spot) := by
    unfold stride at h1; omega
  obtain ⟨h4, h5⟩ := aim_between h3
  have h6 := toward_between (center := s.center) (target := aim v.N v.adjust s.center v.average v.spot)
    (Nat.le_of_not_le h1) (Nat.zero_lt_of_lt h3)
  obtain ⟨h7, h8⟩ := fund_outcome h (Nat.lt_of_not_le h2) (by unfold Between at *; omega)
    (by unfold Between at *; omega)
  exact ⟨h7, fun _ => h8⟩

theorem advance_outcome (h : s.advance v = some s') : Outcome v s s' := by
  unfold advance at h
  split at h
  · cases h; exact .still rfl rfl rfl
  split at h
  · exact (fresh_outcome h).1
  rename_i m _
  dsimp only at h
  split at h
  · cases h; exact .still rfl rfl rfl
  split at h
  · cases h; exact .still rfl rfl rfl
  rename_i h2
  split at h
  · exact match (fresh_outcome h).1 with
      | .still a b c => .still a b c
      | .moved a d b c e f g => .moved a d b c e f g
  rename_i h3
  split at h
  · cases h; exact .still rfl rfl rfl
  obtain ⟨h4, h5⟩ := not_or.1 h3
  rw [Bool.not_eq_false] at h5
  unfold reaches at h5
  obtain ⟨h6, h7⟩ := aim_between (Nat.lt_of_not_le h4)
  have h8 : aim v.N v.adjust s.center v.average v.spot ≠ s.center := by
    intro hc
    rw [hc] at h4
    exact h4 (by unfold distance gap; simp)
  refine (fund_outcome h (Nat.lt_of_not_le h2) ?_ ?_).1 <;> unfold Between at * <;> split at h5 <;>
    rw [decide_eq_true_eq] at h5 <;> omega

/-- **A move ends between the old center and the pool's price**, and between the center and the price average:
it never passes either, and never leads away from them. -/
theorem advance_between (h : s.advance v = some s') :
    Between s.center s'.center v.spot ∧ Between s.center s'.center v.average := by
  cases advance_outcome h with
  | still h1 => rw [h1]; unfold Between; omega
  | moved _ _ _ _ _ h1 h2 => exact ⟨h1, h2⟩

/-- **A move never lowers the depth behind a share.** The new center either keeps it at the priced reserves, or
with the bucket paid in. -/
theorem advance_kept (hb : s.budget.Spent) (h : s.advance v = some s') :
    s.budget.depth ≤ s'.budget.depth ∧ (s'.center ≠ s.center →
      (v.offer s'.center).plain = some s'.budget.depth ∨ (v.offer s'.center).rich = some s'.budget.depth) := by
  cases advance_outcome h with
  | still h1 h2 => rw [h2]; exact ⟨le_rfl, fun h3 => absurd h1 h3⟩
  | moved _ d hf h2 =>
    obtain ⟨cap, ⟨hf, -⟩ | ⟨hf, -⟩⟩ := hf
    · obtain ⟨h3, h4⟩ := Offer.decide_free hb hf
      rw [h2]; exact ⟨h4, fun _ => .inl h3⟩
    · obtain ⟨h3, h4, -⟩ := Offer.decide_paid hf
      rw [h2]; exact ⟨h4, fun _ => .inr h3⟩

/-- The bucket is only ever spent on a move of the center that would lower the depth without it. -/
theorem advance_paid (hb : s.bucket = true) (h : s.advance v = some s') (hs : s'.bucket = false) :
    (v.offer s'.center).rich = some s'.budget.depth ∧ s.budget.depth ≤ s'.budget.depth ∧
      ∃ d, (v.offer s'.center).plain = some d ∧ d < s.budget.depth := by
  cases advance_outcome h with
  | still _ _ h1 => rw [h1, hb] at hs; cases hs
  | moved _ d hf h2 =>
    obtain ⟨cap, ⟨-, hf⟩ | ⟨hf, -⟩⟩ := hf
    · rw [hf, hb] at hs; cases hs
    · rw [h2]; exact Offer.decide_paid hf

/-- The empty budget stays empty. -/
theorem advance_spent (hb : s.budget.Spent) (h : s.advance v = some s') (hd : s'.budget.depth ≤ top) :
    s'.budget.Spent := by
  cases advance_outcome h with
  | still _ h2 => rw [h2]; exact hb
  | moved _ d _ h2 => rw [h2] at hd ⊢; exact hb.moved hd

/-- **One decision per slot**: after a slot's first operation nothing in it moves the center. -/
theorem advance_once (h : s.advance v = some s') (hs : v.slot ≤ s.decided) :
    s'.center = s.center ∧ s'.budget = s.budget := by
  cases advance_outcome h with
  | still h1 h2 => exact ⟨h1, h2⟩
  | moved h1 => omega

/-- The first operation always takes the slot's decision, whether or not the center moves. -/
theorem advance_decided (h : s.advance v = some s') (hl : v.layered = true) (ha : 0 < v.adjust)
    (hs : s.decided < v.slot) : s'.decided = v.slot := by
  unfold advance at h
  rw [ite_eq_right (by rw [hl]; simp; omega)] at h
  split at h
  · exact (fresh_outcome h).2 hs
  dsimp only at h
  split at h
  · cases h; rfl
  split at h
  · omega
  split at h
  · exact (fresh_outcome h).2 hs
  split at h
  · cases h; rfl
  unfold fund at h
  obtain ⟨f, -, h⟩ := Option.map_eq_some_iff.1 h
  cases f <;> cases h <;> rfl

end State

end Center

end Dusk
