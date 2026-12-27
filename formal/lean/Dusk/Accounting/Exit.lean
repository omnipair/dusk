import Dusk.Accounting.HlpDebt
import Dusk.Curve.Backing

/-!
# Leaving a hedged vault

`withdraw_single_sided` burns the holder's part of the vault's pool shares, takes the reserves those
shares stand for, and repays the holder's part of the vault's debt out of the borrowed token. What is
left over of that token is sold on the native curve, and what is missing is bought
(`settled_close_target_amount`). A leftover too small to buy anything sells for nothing: the pool keeps it and
the exit goes through (66c73ccf, the F8 fix; `sell`). `settle_swap` covers that case as an exit with no swap.

* `settle_swap`: for everyone who stays, an exit is a proportional withdrawal followed by at most
  one swap without a fee. Every rounding falls on the holder who leaves.
* `exit_kept`: so at the pool's own price it costs them at most the curve rounding of one swap, however
  much is redeemed and however long ago the program fitted its curve.
* `caps_fair`: on an oracle-guided market the conversion is also never better than the guided price.
* `cohort_kept`: the vault's other holders keep at least their part of its pool shares, and at most
  their part of its debt stays with them.
-/

namespace Dusk

namespace Exit

open Native

/-- What the redeemed part stands for, in atoms: pool shares, reserves of the vault's own and of the
borrowed token, and debt. -/
structure Claim where
  burned : ℕ
  own : ℕ
  borrowed : ℕ
  repaid : ℕ

/-- `shares` and `debt` are the vault's pool and debt shares, `amount` of `supply` is redeemed, and
`own` and `borrowed` are the pool's reserves behind `total` pool shares. -/
def claim (N shares debt index amount supply own borrowed total : ℕ) : Claim :=
  let burned := shares * amount / supply
  ⟨burned, burned * own / total, burned * borrowed / total,
    Debt.reduction N debt index (HlpDebt.exitShares N debt index amount supply)⟩

/-- `Directed.loop` without its last check that the trade pays something. -/
def loopAny (g : Directed) : ℕ → Directed.State → Res Directed.State
  | 0, _ => .err
  | fuel + 1, s =>
    let i := g.region s.input
    match g.bounds[i]? with
    | none => g.trade i s s.remaining
    | some bound =>
      if 0 < bound - s.input ∧ bound - s.input ≤ s.remaining then
        g.trade i s (bound - s.input) >>= fun s =>
        if s.remaining = 0 then .ok s else loopAny g fuel s
      else g.trade i s s.remaining

/-- The output of selling `amount` units at the pricing point `(x, y)`; `base` says what is sold. A sale that
would pay nothing sells for nothing: the pool keeps it, as it keeps the floor of every quote (66c73ccf, F8).
Any other failure refuses. -/
def sell (g : Geometry) (x y : ℕ) (base : Bool) (amount : ℕ) : Option ℕ :=
  match if base then g.baseIn.loop 5 ⟨x, y, amount, 0⟩ else g.quoteIn.loop 5 ⟨y, x, amount, 0⟩ with
  | .ok t => some t.paid
  | _ =>
    match if base then loopAny g.baseIn 5 ⟨x, y, amount, 0⟩ else loopAny g.quoteIn 5 ⟨y, x, amount, 0⟩ with
    | .ok t => if t.paid = 0 then some 0 else none
    | _ => none

/-- The cost of buying `amount` units; `base` says what is paid. -/
def buy (g : Geometry) (x y : ℕ) (base : Bool) (amount : ℕ) : Option ℕ :=
  match if base then g.baseIn.loopOut 5 ⟨x, y, amount, 0⟩ else g.quoteIn.loopOut 5 ⟨y, x, amount, 0⟩ with
  | .ok t => some t.paid
  | _ => none

/-- `settled_close_target_amount` for a vault of the base token when `base`. `atom` and `pay` are the units
in an atom of the vault's own and of the borrowed token. `most` and `least` are the limits (`caps`) that an
oracle-guided market adds. -/
def settle (g : Geometry) (x y : ℕ) (base : Bool) (atom pay : ℕ) (most least : Option ℕ) (c : Claim) : Option ℕ :=
  if c.borrowed = c.repaid then some c.own
  else if c.repaid < c.borrowed then
    (sell g x y (!base) ((c.borrowed - c.repaid) * pay)).map fun out => c.own + min out (most.getD out) / atom
  else
    (buy g x y base ((c.repaid - c.borrowed) * pay)).bind fun cost =>
      if cdiv (max cost (least.getD 0)) atom ≤ c.own then some (c.own - cdiv (max cost (least.getD 0)) atom)
      else none

/-- The value of an amount of the vault's own token and one of the borrowed token, for a price `P` of
the base and `Q` of the quote token. -/
def worth (base : Bool) (P Q own borrowed : ℚ) : ℚ := if base then P * own + Q * borrowed else Q * own + P * borrowed

/-- The limits of an oracle-guided market whose price lies between `low` and `high`, in units of `1 / S`: what
selling the leftover may bring at most, and what buying the missing part costs at least. -/
def caps (S low high : ℕ) (base : Bool) (leftover missing : ℕ) : ℕ × ℕ :=
  if base then (leftover * S / high, cdiv (missing * S) low) else (leftover * low / S, cdiv (missing * high) S)

/-- **No exit converts at a better price than the guided one**, wherever it lies between the bounds. -/
theorem caps_fair {S low high : ℕ} {P : ℚ} (hS : 0 < S) (hl : 0 < low) (h1 : (low : ℚ) ≤ P * S) (h2 : P * S ≤ high)
    (base : Bool) (leftover missing : ℕ) :
    worth base P 1 (caps S low high base leftover missing).1 0 ≤ worth base P 1 0 leftover ∧
      worth base P 1 0 missing ≤ worth base P 1 (caps S low high base leftover missing).2 0 := by
  have hS' : (0 : ℚ) < S := by exact_mod_cast hS
  have down : ∀ {a b : ℕ}, ((a / b : ℕ) : ℚ) * b ≤ a := fun {a b} => by exact_mod_cast Nat.div_mul_le_self a b
  have up : ∀ {a b : ℕ}, 0 < b → (a : ℚ) ≤ (cdiv a b : ℕ) * b := fun {a b} hb => by
    exact_mod_cast (cdiv_le_iff hb).1 le_rfl
  cases base
  · have h3 := down (a := leftover * low) (b := S)
    have h4 := up (a := missing * high) hS
    rw [Nat.cast_mul] at h3 h4
    have h5 := mul_le_mul_of_nonneg_left h1 (Nat.cast_nonneg (α := ℚ) leftover)
    have h6 := mul_le_mul_of_nonneg_left h2 (Nat.cast_nonneg (α := ℚ) missing)
    constructor
    · refine le_of_mul_le_mul_right (a := (S : ℚ)) ?_ hS'
      show (1 * ((leftover * low / S : ℕ) : ℚ) + P * 0) * S ≤ (1 * 0 + P * leftover) * S
      linarith
    · refine le_of_mul_le_mul_right (a := (S : ℚ)) ?_ hS'
      show (1 * 0 + P * (missing : ℚ)) * S ≤ (1 * ((cdiv (missing * high) S : ℕ) : ℚ) + P * 0) * S
      linarith
  · have h3 := down (a := leftover * S) (b := high)
    have h4 := up (a := missing * S) hl
    rw [Nat.cast_mul] at h3 h4
    have h5 := mul_le_mul_of_nonneg_left h2 (Nat.cast_nonneg (α := ℚ) (leftover * S / high))
    have h6 := mul_le_mul_of_nonneg_left h1 (Nat.cast_nonneg (α := ℚ) (cdiv (missing * S) low))
    constructor
    · refine le_of_mul_le_mul_right (a := (S : ℚ)) ?_ hS'
      show (P * ((leftover * S / high : ℕ) : ℚ) + 1 * 0) * S ≤ (P * 0 + 1 * leftover) * S
      linarith
    · refine le_of_mul_le_mul_right (a := (S : ℚ)) ?_ hS'
      show (P * 0 + 1 * (missing : ℚ)) * S ≤ (P * ((cdiv (missing * S) low : ℕ) : ℚ) + 1 * 0) * S
      linarith

variable {g : Geometry} {x y atom pay total gross : ℕ} {base : Bool} {most least : Option ℕ} {c : Claim}
  {own borrowed : ℕ}

/-- **An exit is a proportional withdrawal and at most one swap without a fee.** At every pair of prices,
what stays in the pool is worth at least the part of those who stay, plus what the swap adds. -/
theorem settle_swap (ha : 0 < atom) (h1 : c.own * total ≤ c.burned * own)
    (h2 : c.borrowed * total ≤ c.burned * borrowed) (ht : 0 < total)
    (h : settle g x y base atom pay most least c = some gross) :
    ∃ x' y' : ℕ, (x' = x ∧ y' = y ∨ Quoted g x y x' y') ∧ ∀ P Q : ℚ, 0 ≤ P → 0 ≤ Q →
      ((total : ℚ) - c.burned) / total * worth base P Q (own * atom) (borrowed * pay) +
          (P * x' + Q * y' - (P * x + Q * y)) ≤
        worth base P Q ((own - gross) * atom) ((borrowed - c.repaid) * pay) := by
  have ht' : (0 : ℚ) < total := by exact_mod_cast ht
  -- The proportional part, rounded down in both tokens.
  have part : ∀ {k r : ℕ}, k * total ≤ c.burned * r → ((total : ℚ) - c.burned) / total * r ≤ r - k := by
    intro k r hk
    have hk' : (k : ℚ) * total ≤ c.burned * r := by exact_mod_cast hk
    rw [div_mul_eq_mul_div, div_le_iff₀ ht']
    linarith
  have p1 := part h1
  have p2 := part h2
  -- It is enough to compare the swap with what the exit converts.
  have reduce : ∀ {X Y : ℕ} {dOwn dBorrowed : ℚ},
      (∀ P Q : ℚ, 0 ≤ P → 0 ≤ Q → P * X + Q * Y - (P * x + Q * y) ≤ worth base P Q dOwn dBorrowed) →
      dOwn = (c.own - gross) * atom → dBorrowed = (c.borrowed - c.repaid) * pay →
      ∀ P Q : ℚ, 0 ≤ P → 0 ≤ Q →
        ((total : ℚ) - c.burned) / total * worth base P Q (own * atom) (borrowed * pay) +
            (P * X + Q * Y - (P * x + Q * y)) ≤
          worth base P Q ((own - gross) * atom) ((borrowed - c.repaid) * pay) := by
    intro X Y dOwn dBorrowed hs e1 e2 P Q hP hQ
    have hs := hs P Q hP hQ
    have a1 := mul_le_mul_of_nonneg_right p1 (Nat.cast_nonneg (α := ℚ) atom)
    have a2 := mul_le_mul_of_nonneg_right p2 (Nat.cast_nonneg (α := ℚ) pay)
    subst e1 e2
    generalize ((total : ℚ) - c.burned) / total = f at *
    unfold worth at *
    cases base <;> simp only [Bool.false_eq_true, ite_false, ite_true] at *
    · have b1 := mul_le_mul_of_nonneg_left a1 hQ
      have b2 := mul_le_mul_of_nonneg_left a2 hP
      nlinarith
    · have b1 := mul_le_mul_of_nonneg_left a1 hP
      have b2 := mul_le_mul_of_nonneg_left a2 hQ
      nlinarith
  unfold settle at h
  split at h
  · rename_i he
    cases h
    refine ⟨x, y, .inl ⟨rfl, rfl⟩, reduce (dOwn := 0) (dBorrowed := 0) (fun P Q _ _ => ?_) (by simp) (by simp [he])⟩
    unfold worth; simp
  · rename_i hne
    split at h
    · -- The surplus of the borrowed token is sold.
      rename_i hlt
      obtain ⟨s, hs⟩ := Nat.exists_eq_add_of_lt hlt
      have hs' : c.borrowed - c.repaid = s + 1 := by omega
      rw [hs'] at h
      simp only [Option.map_eq_some_iff] at h
      obtain ⟨out, hout, hg⟩ := h
      have hconv : min out (most.getD out) / atom * atom ≤ out := (Nat.div_mul_le_self _ _).trans (min_le_left _ _)
      generalize min out (most.getD out) / atom = conv at *
      have e1 : ((c.own : ℚ) - gross) * atom = -((conv * atom : ℕ) : ℚ) := by
        rw [← hg]; push_cast; ring
      have e2 : ((c.borrowed : ℚ) - c.repaid) * pay = (((s + 1) * pay : ℕ) : ℚ) := by
        rw [hs]; push_cast; ring
      unfold sell at hout
      cases base
      · -- A quote vault: the surplus is base.
        simp only [Bool.not_false, ite_true] at hout
        split at hout
        · rename_i t htrade
          cases hout
          obtain ⟨-, i1, i2⟩ := Directed.loop_walk _ _ _ htrade
          dsimp only at i1 i2
          refine ⟨x + (s + 1) * pay, y - conv * atom, .inr ⟨_, t, .inl ⟨.inl htrade, by omega, by omega⟩⟩,
            reduce (fun P Q _ _ => ?_) e1.symm e2.symm⟩
          unfold worth
          rw [Nat.cast_sub (by omega)]
          simp only [Bool.false_eq_true, ite_false]
          push_cast
          linarith
        · -- The sale pays nothing: the pool keeps the surplus and no swap happens.
          have hz : out = 0 := by
            split at hout
            · split at hout
              · exact (Option.some.inj hout).symm
              · cases hout
            · cases hout
          subst hz
          have hc0 : conv * atom = 0 := by omega
          refine ⟨x, y, .inl ⟨rfl, rfl⟩, reduce (fun P Q hP hQ => ?_) e1.symm e2.symm⟩
          have hb : (0 : ℚ) ≤ (((s + 1) * pay : ℕ) : ℚ) := Nat.cast_nonneg _
          rw [hc0]
          unfold worth
          simp only [Bool.false_eq_true, ite_false, Nat.cast_zero, neg_zero, mul_zero, sub_self, zero_add]
          exact mul_nonneg hP hb
      · -- A base vault: the surplus is quote.
        simp only [Bool.not_true, Bool.false_eq_true, ite_false] at hout
        split at hout
        · rename_i t htrade
          cases hout
          obtain ⟨-, i1, i2⟩ := Directed.loop_walk _ _ _ htrade
          dsimp only at i1 i2
          refine ⟨x - conv * atom, y + (s + 1) * pay, .inr ⟨_, t, .inr ⟨.inl htrade, by omega, by omega⟩⟩,
            reduce (fun P Q _ _ => ?_) e1.symm e2.symm⟩
          unfold worth
          rw [Nat.cast_sub (by omega)]
          simp only [ite_true]
          push_cast
          linarith
        · -- The sale pays nothing: the pool keeps the surplus and no swap happens.
          have hz : out = 0 := by
            split at hout
            · split at hout
              · exact (Option.some.inj hout).symm
              · cases hout
            · cases hout
          subst hz
          have hc0 : conv * atom = 0 := by omega
          refine ⟨x, y, .inl ⟨rfl, rfl⟩, reduce (fun P Q hP hQ => ?_) e1.symm e2.symm⟩
          have hb : (0 : ℚ) ≤ (((s + 1) * pay : ℕ) : ℚ) := Nat.cast_nonneg _
          rw [hc0]
          unfold worth
          simp only [ite_true, Nat.cast_zero, neg_zero, mul_zero, sub_self, zero_add]
          exact mul_nonneg hQ hb
    · -- The missing part of the debt is bought.
      rename_i hnlt
      obtain ⟨s, hs⟩ := Nat.exists_eq_add_of_lt (show c.borrowed < c.repaid by omega)
      have hs' : c.repaid - c.borrowed = s + 1 := by omega
      rw [hs'] at h
      simp only [Option.bind_eq_some_iff] at h
      obtain ⟨cost, hcost, h⟩ := h
      split at h
      swap
      · cases h
      rename_i hle
      have hg := Option.some.inj h
      have hkept : cost ≤ cdiv (max cost (least.getD 0)) atom * atom :=
        (le_max_left _ _).trans ((cdiv_le_iff ha).1 le_rfl)
      generalize cdiv (max cost (least.getD 0)) atom = kept at *
      have e1 : ((c.own : ℚ) - gross) * atom = ((kept * atom : ℕ) : ℚ) := by
        rw [← hg, Nat.cast_sub hle]; push_cast; ring
      have e2 : ((c.borrowed : ℚ) - c.repaid) * pay = -(((s + 1) * pay : ℕ) : ℚ) := by
        rw [hs]; push_cast; ring
      unfold buy at hcost
      cases base
      · simp only [Bool.false_eq_true, ite_false] at hcost
        split at hcost
        · rename_i t htrade
          cases hcost
          obtain ⟨-, i1, i2⟩ := Directed.loopOut_walk _ _ _ htrade
          dsimp only at i1 i2
          refine ⟨x - (s + 1) * pay, y + kept * atom, .inr ⟨_, t, .inr ⟨.inr htrade, by omega, by omega⟩⟩,
            reduce (fun P Q _ _ => ?_) e1.symm e2.symm⟩
          unfold worth
          rw [Nat.cast_sub (by omega)]
          simp only [Bool.false_eq_true, ite_false]
          push_cast
          linarith
        · cases hcost
      · simp only [ite_true] at hcost
        split at hcost
        · rename_i t htrade
          cases hcost
          obtain ⟨-, i1, i2⟩ := Directed.loopOut_walk _ _ _ htrade
          dsimp only at i1 i2
          refine ⟨x + kept * atom, y - (s + 1) * pay, .inr ⟨_, t, .inl ⟨.inr htrade, by omega, by omega⟩⟩,
            reduce (fun P Q _ _ => ?_) e1.symm e2.symm⟩
          unfold worth
          rw [Nat.cast_sub (by omega)]
          simp only [ite_true]
          push_cast
          linarith
        · cases hcost

/-- **At the pool's own price an exit costs those who stay at most the curve rounding of one swap.** The
program sells and buys on the curve `k` it fitted at the reserves `(xf, yf)`, whose scale may be `e` away
from that of a fit to the present point. The second bound ties the price `q²` to the pool. -/
theorem exit_kept {p : Parameters} {center xf yf : ℕ} {k now : Curve} (hc : rebuild p center xf yf = some k)
    (hnow : rebuild p center x y = some now) (hamp : p.amplification ≠ shareScale) (ha : 0 < atom)
    (h1 : c.own * total ≤ c.burned * own) (h2 : c.borrowed * total ≤ c.burned * borrowed) (ht : 0 < total)
    (h : settle k.geometry x y base atom pay most least c = some gross) {δ F e : ℚ}
    (he : |(now.scale : ℚ) - k.scale| ≤ e) (hF : F ≤ k.scale) (hF' : F ≤ now.scale)
    (hdeep : (p.frame center).Deep δ F
      (6 * (e + (p.frame center).fitLoss δ now.scale) + (p.frame center).swapLoss δ)) :
    ∃ q : ℚ, 0 < q ∧ ((total : ℚ) - c.burned) / total * worth base (q ^ 2) 1 (own * atom) (borrowed * pay) ≤
        worth base (q ^ 2) 1 ((own - gross) * atom) ((borrowed - c.repaid) * pay) +
          ((p.frame center).swapLoss δ + δ / 11) * q ∧
      (y : ℚ) + q ^ 2 * x ≤
        2 * (p.frame center).capital * (now.scale + (p.frame center).fitLoss δ now.scale) * q := by
  obtain ⟨x', y', hs, hv⟩ := settle_swap ha h1 h2 ht h
  obtain ⟨q, hq, h3, h4⟩ : ∃ q : ℚ, 0 < q ∧
      (y : ℚ) + q ^ 2 * x ≤ y' + q ^ 2 * x' + ((p.frame center).swapLoss δ + δ / 11) * q ∧
      (y : ℚ) + q ^ 2 * x ≤
        2 * (p.frame center).capital * (now.scale + (p.frame center).fitLoss δ now.scale) * q := by
    rcases hs with ⟨rfl, rfl⟩ | hq
    · obtain ⟨K, hK⟩ := rebuild_rounds hamp hc
      have hsw := hK.swapLoss_pos hdeep.1
      have hfit := hK.fitLoss_ge hdeep.1 (Nat.cast_nonneg now.scale)
      have hcl := hK.claims_nonneg (Nat.cast_nonneg now.scale)
      have he0 := (abs_nonneg _).trans he
      have h2 := hK.two_le
      obtain ⟨q, hq, h3, h4⟩ := Series.value_kept (n := 0) (x := fun _ => x') (y := fun _ => y') hc hnow hamp
        (fun i hi => absurd hi (Nat.not_lt_zero i)) he hF hF'
        (hK.deep_mono hdeep le_rfl (by push_cast; linarith) (by push_cast; linarith [hdeep.1]))
      refine ⟨q, hq, ?_, h4⟩
      push_cast at h3
      have := mul_nonneg hsw.le hq.le
      linarith
    · exact hq.value_kept hc hnow hamp he hF hF' hdeep
  refine ⟨q, hq, ?_, h4⟩
  have := hv (q ^ 2) 1 (by positivity) (by norm_num)
  linarith


/-- `settled_close_target_amount` where the pool has an ordinary book (2.1.0): the redeemed borrowed token's
surplus over the repaid debt, or its shortfall, is exchanged at the mark, between `low` and `high` in units of
`1 / S` (`caps`, each rounded in the pool's favour), as the next swap's rebuild would exchange it. On a native
market both are the curve's spot; on an oracle-guided one, the lower and the higher of the bounded mark's
bounds and the native spot. -/
def settleMark (S low high : ℕ) (base : Bool) (atom pay : ℕ) (c : Claim) : Option ℕ :=
  let k := caps S low high base ((c.borrowed - c.repaid) * pay) ((c.repaid - c.borrowed) * pay)
  if c.borrowed = c.repaid then some c.own
  else if c.repaid < c.borrowed then some (c.own + k.1 / atom)
  else if cdiv k.2 atom ≤ c.own then some (c.own - cdiv k.2 atom) else none

/-- **An exit at the mark is a proportional withdrawal and an exchange no better than the mark.** At any
price between the bounds, what stays in the pool is worth at least the part of those who stay. -/
theorem settleMark_kept {S low high atom pay total gross own borrowed : ℕ} {base : Bool} {c : Claim} {P : ℚ}
    (hS : 0 < S) (hl : 0 < low) (hP1 : (low : ℚ) ≤ P * S) (hP2 : P * S ≤ high) (ha : 0 < atom)
    (h1 : c.own * total ≤ c.burned * own) (h2 : c.borrowed * total ≤ c.burned * borrowed) (ht : 0 < total)
    (h : settleMark S low high base atom pay c = some gross) :
    ((total : ℚ) - c.burned) / total * worth base P 1 (own * atom) (borrowed * pay) ≤
      worth base P 1 ((own - gross) * atom) ((borrowed - c.repaid) * pay) := by
  have ht' : (0 : ℚ) < total := by exact_mod_cast ht
  have hS' : (0 : ℚ) < S := by exact_mod_cast hS
  have hP : 0 ≤ P := by
    have h0 : (0 : ℚ) < P * S := lt_of_lt_of_le (by exact_mod_cast hl) hP1
    exact le_of_lt (pos_of_mul_pos_left h0 hS'.le)
  have part : ∀ {k r : ℕ}, k * total ≤ c.burned * r → ((total : ℚ) - c.burned) / total * r ≤ r - k := by
    intro k r hk
    have hk' : (k : ℚ) * total ≤ c.burned * r := by exact_mod_cast hk
    rw [div_mul_eq_mul_div, div_le_iff₀ ht']
    linarith
  have p1 := mul_le_mul_of_nonneg_right (part h1) (Nat.cast_nonneg (α := ℚ) atom)
  have p2 := mul_le_mul_of_nonneg_right (part h2) (Nat.cast_nonneg (α := ℚ) pay)
  obtain ⟨f1, f2⟩ := caps_fair (P := P) hS hl hP1 hP2 base ((c.borrowed - c.repaid) * pay)
    ((c.repaid - c.borrowed) * pay)
  generalize hk : caps S low high base ((c.borrowed - c.repaid) * pay) ((c.repaid - c.borrowed) * pay) = k at f1 f2
  -- What the exchange leaves the pool at the price `P`, never negative: `d` of the vault's token and `e` of the
  -- borrowed one.
  obtain ⟨d, e, hd, he, ex⟩ : ∃ d e : ℚ, d = ((c.own : ℚ) - gross) * atom ∧ e = ((c.borrowed : ℚ) - c.repaid) * pay ∧
      0 ≤ worth base P 1 d e := by
    refine ⟨_, _, rfl, rfl, ?_⟩
    unfold settleMark at h
    rw [hk] at h
    dsimp only at h
    split at h
    · rename_i heq
      cases h
      simp [worth, heq]
    · split at h
      · rename_i hne hlt
        cases h
        have hdiv : ((k.1 / atom : ℕ) : ℚ) * atom ≤ k.1 := by exact_mod_cast Nat.div_mul_le_self k.1 atom
        have hb : (((c.borrowed - c.repaid) * pay : ℕ) : ℚ) = ((c.borrowed : ℚ) - c.repaid) * pay := by
          rw [Nat.cast_mul, Nat.cast_sub hlt.le]
        rw [hb] at f1
        unfold worth at f1 ⊢
        push_cast at f1 ⊢
        cases base <;> simp only [Bool.false_eq_true, ite_false, ite_true] at f1 ⊢ <;> nlinarith
      · split at h
        · rename_i hne hlt hc
          cases h
          have hgt : c.borrowed < c.repaid := by omega
          have hup : (k.2 : ℚ) ≤ ((cdiv k.2 atom : ℕ) : ℚ) * atom := by
            exact_mod_cast (cdiv_le_iff ha).1 le_rfl
          have hb : (((c.repaid - c.borrowed) * pay : ℕ) : ℚ) = ((c.repaid : ℚ) - c.borrowed) * pay := by
            rw [Nat.cast_mul, Nat.cast_sub hgt.le]
          rw [hb] at f2
          have hcast : ((c.own - cdiv k.2 atom : ℕ) : ℚ) = (c.own : ℚ) - (cdiv k.2 atom : ℕ) := Nat.cast_sub hc
          rw [hcast]
          unfold worth at f2 ⊢
          push_cast at f2 ⊢
          cases base <;> simp only [Bool.false_eq_true, ite_false, ite_true] at f2 ⊢ <;> nlinarith
        · cases h
  have e1 : ((own : ℚ) - gross) * atom = ((own : ℚ) - c.own) * atom + d := by rw [hd]; ring
  have e2 : ((borrowed : ℚ) - c.repaid) * pay = ((borrowed : ℚ) - c.borrowed) * pay + e := by rw [he]; ring
  rw [e1, e2]
  generalize ((total : ℚ) - c.burned) / total = f at *
  unfold worth at *
  cases base <;> simp only [Bool.false_eq_true, ite_false, ite_true] at * <;> nlinarith

variable {N shares debt index amount supply : ℕ}

/-- The claims of `claim` are rounded down, as the theorems above ask. -/
theorem claim_floor : (claim N shares debt index amount supply own borrowed total).own * total ≤
      (claim N shares debt index amount supply own borrowed total).burned * own ∧
    (claim N shares debt index amount supply own borrowed total).borrowed * total ≤
      (claim N shares debt index amount supply own borrowed total).burned * borrowed :=
  ⟨Nat.div_mul_le_self _ _, Nat.div_mul_le_self _ _⟩

/-- **The vault's other holders keep their part.** Of its pool shares at least theirs stays, and of its
debt at most theirs. -/
theorem cohort_kept (hN : 0 < N) (hs : 0 < supply) (h : amount ≤ supply) :
    shares * (supply - amount) ≤
        (shares - (claim N shares debt index amount supply own borrowed total).burned) * supply ∧
      Debt.ofShares N (debt - HlpDebt.exitShares N debt index amount supply) index * (N * supply) ≤
        debt * index * (supply - amount) := by
  refine ⟨?_, HlpDebt.exit_protects_remaining hN h hs⟩
  have h1 : shares * amount / supply * supply ≤ shares * amount := Nat.div_mul_le_self _ _
  show _ ≤ (shares - shares * amount / supply) * supply
  rw [Nat.sub_mul, Nat.mul_sub]
  omega

end Exit

end Dusk
