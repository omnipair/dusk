import Dusk.Curve.Refill
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith

/-! Price integrity for live markets. The model takes only pre-state policy functions.
It does not assert that an arbitrary Rust trace refines this transition system.
Coordinates are normalized token units. A ray means quote/base, not a cached spot. -/

namespace Dusk.Integrity

structure State where
  x : ℕ
  y : ℕ
  center : ℕ
  shape : ℕ × ℕ × ℕ
  oracle : Option (ℕ × ℕ)
  deriving DecidableEq

def State.live (s : State) : Prop := 0 < s.x ∧ 0 < s.y
def State.ray (s : State) : ℚ := (s.y : ℚ) / s.x

/-- Each policy is fixed before the trace. Swaps supply net input and direction,
not output. An unfunded recenter or unscheduled ramp can be refused. -/
structure Policy where
  trade : State → Bool → ℕ → Option (ℕ × ℕ)
  recenter : State → ℕ → Option ℕ
  ramp : State → ℕ → Option (ℕ × ℕ × ℕ)
  bind : State → ℕ → Option (ℕ × ℕ)

inductive Action
  | accounting
  | keep (baseInventory quoteInventory : ℕ)
  | shares (oldOwners newOwners baseInventory quoteInventory : ℕ)
  | swap (sellBase : Bool) (net : ℕ)
  | refill (base : Bool) (unit fee protocol rest : ℕ)
  | recenter (slot : ℕ)
  | ramp (slot : ℕ)
  | report (observation : ℕ)
  deriving Repr

def State.atPoint (s : State) (p : ℕ × ℕ) : State := {s with x := p.1, y := p.2}

def run (m : Policy) (s : State) : Action → Option State
  | .accounting => some s
  | .keep b q => (Refill.within s.x s.y b q).map s.atPoint
  | .shares n k b q =>
    if n = 0 ∨ k = 0 then none
    else (Refill.within (s.x * k / n) (s.y * k / n) b q).map s.atPoint
  | .swap d amount => (m.trade s d amount).map s.atPoint
  | .refill base u fee p rest =>
    let a := Refill.step u fee p 0 rest
    if base then some {s with x := s.x + a} else some {s with y := s.y + a}
  | .recenter t => (m.recenter s t).map fun c => {s with center := c}
  | .ramp t => (m.ramp s t).map fun shape => {s with shape}
  | .report r => (m.bind s r).map fun o => {s with oracle := some o}

variable {m : Policy} {s t u : State} {b q : ℕ}

theorem keep_bounds (h : run m s (.keep b q) = some t) :
    t.x ≤ s.x ∧ t.y ≤ s.y ∧ t.x ≤ b ∧ t.y ≤ q ∧
    t.center = s.center ∧ t.shape = s.shape ∧ t.oracle = s.oracle ∧
    t.y * s.x ≤ s.y * t.x + s.y ∧ s.y * t.x ≤ t.y * s.x + s.x := by
  simp only [run, Option.map_eq_some_iff] at h
  obtain ⟨⟨x,y⟩, hw, rfl⟩ := h
  obtain ⟨hx, hy, hxb, hyb, hr⟩ := Refill.within_spec hw
  refine ⟨hxb, hyb, hx, hy, rfl, rfl, rfl, ?_⟩
  simp only [State.atPoint]
  rcases hr with e | ⟨_, _, a, c⟩ | ⟨_, _, a, c⟩
  · simp only [Prod.mk.injEq] at e
    rw [e.1, e.2]
    omega
  · simp only [Nat.add_mul, one_mul] at a c
    omega
  · simp only [Nat.add_mul, one_mul, Nat.mul_comm x s.y, Nat.mul_comm s.x y] at a c
    omega

/-- Successful loss settlement, including a sale followed by loss accounting. The
bound is relative to the priced endpoint of the authorized sale. -/
theorem liquidation {d : Bool} {amount : ℕ} {p : ℕ × ℕ}
    (sale : m.trade s d amount = some p)
    (hs : run m s (.swap d amount) = some t) (hl : run m t (.keep b q) = some u) :
    u.x ≤ p.1 ∧ u.y ≤ p.2 ∧ u.y * p.1 ≤ p.2 * u.x + p.2 ∧
    p.2 * u.x ≤ u.y * p.1 + p.1 ∧ u.center = s.center ∧ u.shape = s.shape ∧ u.oracle = s.oracle := by
  simp only [run, sale, Option.map_some] at hs
  apply Option.some.inj at hs
  subst t
  obtain ⟨a,c,_,_,e,f,g,i,j⟩ := keep_bounds hl
  exact ⟨a,c,i,j,e,f,g⟩

/-- The rounding charge is exactly zero at unchanged inventory, otherwise
bounded in price units by max(x,y)/(x*x'). No empirical epsilon. -/
def budget (s t : State) : ℚ :=
  if s.x = t.x ∧ s.y = t.y then 0
  else (max s.x s.y : ℕ) / ((s.x : ℚ) * t.x)

theorem cross_bound (hs : s.live) (ht : t.live)
    (h₁ : t.y * s.x ≤ s.y * t.x + s.y) (h₂ : s.y * t.x ≤ t.y * s.x + s.x) :
    |t.ray - s.ray| ≤ budget s t := by
  unfold budget State.ray
  split
  · rename_i e
    simp [e.1, e.2]
  have hx : (0 : ℚ) < s.x := by exact_mod_cast hs.1
  have hy : (0 : ℚ) < t.x := by exact_mod_cast ht.1
  have h₃ : (t.y : ℚ) * s.x ≤ s.y * (t.x : ℚ) + (max s.x s.y : ℕ) := by
    exact_mod_cast h₁.trans (Nat.add_le_add_left (le_max_right _ _) _)
  have h₄ : (s.y : ℚ) * t.x ≤ t.y * (s.x : ℚ) + (max s.x s.y : ℕ) := by
    exact_mod_cast h₂.trans (Nat.add_le_add_left (le_max_left _ _) _)
  apply abs_le.mpr
  constructor <;> field_simp <;> linarith

theorem ray_bound (hs : s.live) (ht : t.live) (h : run m s (.keep b q) = some t) :
    |t.ray - s.ray| ≤ budget s t := by
  obtain ⟨_,_,_,_,_,_,_,h₁,h₂⟩ := keep_bounds h
  exact cross_bound hs ht h₁ h₂

/-- A common ownership scale, floored independently on the two axes. -/
def scaled (s : State) (n k : ℕ) : State := s.atPoint (s.x * k / n, s.y * k / n)

theorem scale_cross (x y k : ℕ) {n : ℕ} (hn : 0 < n) :
    (y * k / n) * x ≤ y * (x * k / n) + y := by
  apply Nat.le_of_mul_le_mul_right _ hn
  calc
    _ = y * k / n * n * x := by ring
    _ ≤ y * k * x := Nat.mul_le_mul_right x (Nat.div_mul_le_self _ _)
    _ = y * (x * k) := by ring
    _ ≤ y * ((x * k / n + 1) * n) :=
      Nat.mul_le_mul_left y (Nat.le_of_lt ((Nat.div_lt_iff_lt_mul hn).mp (Nat.lt_succ_self _)))
    _ = _ := by ring

theorem scale_bound {n k : ℕ} (hn : 0 < n) (hs : s.live) (ht : (scaled s n k).live) :
    |(scaled s n k).ray - s.ray| ≤ budget s (scaled s n k) := by
  apply cross_bound hs ht
  · exact scale_cross s.x s.y k hn
  · simpa only [scaled, State.atPoint, Nat.mul_comm] using scale_cross s.y s.x k hn

/-- A successful share update at a live endpoint factors into a live scaled
point and an ordinary inventory clip. -/
theorem shares_factor {n k : ℕ} (ht : t.live) (h : run m s (.shares n k b q) = some t) :
    0 < n ∧ (scaled s n k).live ∧ run m (scaled s n k) (.keep b q) = some t := by
  simp only [run] at h
  split at h
  · contradiction
  rename_i hn
  have clip : run m (scaled s n k) (.keep b q) = some t := h
  obtain ⟨hx, hy, _⟩ := keep_bounds clip
  exact ⟨by omega, ⟨lt_of_lt_of_le ht.1 hx, lt_of_lt_of_le ht.2 hy⟩, clip⟩

/-- Stronger statement for pure loss/accounting intervals, for either direction.
No increase in either axis over any number of successive losses. -/
inductive Passive (m : Policy) : State → State → Prop
  | refl (s : State) : Passive m s s
  | next {s t u : State} {b q : ℕ} (h : Passive m s t) (step : run m t (.keep b q) = some u) : Passive m s u

theorem no_growth (h : Passive m s t) :
    t.x ≤ s.x ∧ t.y ≤ s.y ∧ t.center = s.center ∧ t.shape = s.shape ∧ t.oracle = s.oracle := by
  induction h with
  | refl => exact ⟨le_rfl, le_rfl, rfl, rfl, rfl⟩
  | next _ step ih =>
    obtain ⟨x,y,_,_,c,f,o,_,_⟩ := keep_bounds step
    obtain ⟨a,d,g,i,j⟩ := ih
    exact ⟨x.trans a, y.trans d, c.trans g, f.trans i, o.trans j⟩

/-- For a finite trade of d input units, the ideal constant-product output
is y*d/(x+d). Even after integer clipping, its increase is bounded by the
single cross-product rounding term. This is before fees and output rounding. -/
def out (x y d : ℕ) : ℚ := (y : ℚ) * d / ((x : ℚ) + d)

theorem quote_bound {x y X Y : ℕ} (hx : 0 < x) (hX : 0 < X) (hy : Y ≤ y)
    (cross : Y * x ≤ y * X + y) (d : ℕ) :
    out X Y d ≤ out x y d + (y : ℚ) * d / (((x : ℚ) + d) * ((X : ℚ) + d)) := by
  have a : (0 : ℚ) < (x : ℚ) + d := by positivity
  have b : (0 : ℚ) < (X : ℚ) + d := by positivity
  have c : (Y : ℚ) * x ≤ (y : ℚ) * X + y := by exact_mod_cast cross
  have e : (Y : ℚ) ≤ y := by exact_mod_cast hy
  have f := mul_le_mul_of_nonneg_right c (Nat.cast_nonneg (α := ℚ) d)
  have g := mul_le_mul_of_nonneg_right e (sq_nonneg (d : ℚ))
  unfold out
  field_simp
  linarith

theorem both_quotes (hs : s.live) (ht : t.live) (h : run m s (.keep b q) = some t) (d : ℕ) :
    out t.x t.y d ≤ out s.x s.y d + (s.y : ℚ) * d / (((s.x : ℚ) + d) * ((t.x : ℚ) + d)) ∧
    out t.y t.x d ≤ out s.y s.x d + (s.x : ℚ) * d / (((s.y : ℚ) + d) * ((t.y : ℚ) + d)) := by
  obtain ⟨a,c,_,_,_,_,_,f,g⟩ := keep_bounds h
  exact ⟨quote_bound hs.1 ht.1 c f d,
    quote_bound hs.2 ht.2 a (by rw [Nat.mul_comm t.x, Nat.mul_comm s.x]; exact g) d⟩

/-- Availability is separate from economic pricing. Any read of this state,
including a deterministic curve-specific quote, is unchanged by exact
accounting. Cash, eligibility, fees and a mutable solver cache are not such reads. -/
theorem accounting_read {α : Type} (read : State → α) (h : run m s .accounting = some t) :
    read t = read s := by
  have e : s = t := Option.some.inj h
  rw [e]

theorem refill_funded (unit fee protocol rest : ℕ) :
    let dx := Refill.step unit fee protocol 0 rest
    dx ≤ rest ∧ 2 * dx ≤ fee * unit ∧ dx ≤ Refill.kept fee protocol 0 * unit :=
  ⟨Refill.step_le_rest, Refill.two_step_le, Refill.step_le_kept⟩

/-- A live execution can be observed through any specified price reader. This is a
separate premise from ray preservation. It must be discharged for a layered or
oracle-specific reader before claiming the executable price theorem there. -/
structure Reader (m : Policy) where
  read : State → ℚ
  error : State → State → ℚ
  stable : ∀ {s t : State} {b q : ℕ}, s.live → t.live → run m s (.keep b q) = some t →
    |read t - read s| ≤ error s t

  scaleStable : ∀ {s : State} {n k : ℕ}, 0 < n → s.live → (scaled s n k).live →
    |read (scaled s n k) - read s| ≤ error s (scaled s n k)

def nativeRatio (m : Policy) : Reader m := ⟨State.ray, budget, ray_bound, scale_bound⟩

/-- The predicted movement is computed from the pre-state and authorized
inputs. Loss, share scaling and accounting have no authorized price movement. -/
def prediction (r : Reader m) (s : State) (event : Action) : ℚ :=
  match event with
  | .keep .. | .accounting | .shares .. => 0
  | event => match run m s event with
    | some endpoint => r.read endpoint - r.read s
    | none => 0

def charge (r : Reader m) (s t : State) : Action → ℚ
  | .keep .. => r.error s t
  | .shares n k _ _ => r.error s (scaled s n k) + r.error (scaled s n k) t
  | _ => 0

theorem single (r : Reader m) {op : Action} (hs : s.live) (ht : t.live)
    (h : run m s op = some t) :
    |r.read t - r.read s - prediction r s op| ≤ charge r s t op := by
  cases op with
  | accounting => simp [prediction, charge, accounting_read r.read h]
  | keep _ _ => simpa [prediction, charge] using r.stable hs ht h
  | shares n k b q =>
    obtain ⟨hn, hl, clip⟩ := shares_factor ht h
    have h₁ := abs_le.mp (r.scaleStable hn hs hl)
    have h₂ := abs_le.mp (r.stable hl ht clip)
    simp only [prediction, charge, sub_zero]
    exact abs_le.mpr ⟨by linarith [h₁.1, h₂.1], by linarith [h₁.2, h₂.2]⟩
  | _ => simp [prediction, charge, h]

/-- The indices sum authorized movement and rounding charges separately.
A refused instruction is the identity at the model boundary. Actual atomic
rollback is also checked on market accounts at the LiteSVM boundary. -/
inductive Observed (r : Reader m) : State → State → ℚ → ℚ → Prop
  | start (s : State) (live : s.live) : Observed r s s 0 0
  | accept {s t u : State} {a e : ℚ} (prev : Observed r s t a e)
      (op : Action) (h : run m t op = some u) (live : u.live) :
      Observed r s u (a + prediction r t op) (e + charge r t u op)
  | refuse {s t : State} {a e : ℚ} (prev : Observed r s t a e)
      (op : Action) (h : run m t op = none) : Observed r s t a e

theorem observed_integrity {r : Reader m} {a e : ℚ} (trace : Observed r s t a e) :
    t.live ∧ |r.read t - r.read s - a| ≤ e := by
  induction trace with
  | start live => exact ⟨live, by simp⟩
  | refuse _ _ _ ih => exact ih
  | accept _ _ step live ih =>
    have h := single r ih.1 live step
    exact ⟨live, abs_le.mpr ⟨by linarith [(abs_le.mp ih.2).1, (abs_le.mp h).1],
      by linarith [(abs_le.mp ih.2).2, (abs_le.mp h).2]⟩⟩

theorem trace_integrity {a e : ℚ} (trace : Observed (nativeRatio m) s t a e) :
    t.live ∧ |t.ray - s.ray - a| ≤ e := by
  have h := observed_integrity (r := nativeRatio m) trace
  simp only [nativeRatio] at h
  exact h

end Dusk.Integrity
