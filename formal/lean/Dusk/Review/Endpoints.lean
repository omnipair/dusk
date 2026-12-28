import Dusk.Accounting.SettlementComposition
import Dusk.Accounting.Hedge
import Dusk.Curve.Integrity

/-! Loss and trade endpoints. The market is live. Terminal accounting inputs,
inventory, quote and side choice are supplied. This file proves exact completion
conditions for the modeled clipping step, not liveness of every instruction. -/
namespace Dusk.EndpointReview

/-- The two frozen-vault adjustments on one axis. The other axis
interchanges own and opposite positions. -/
def adjust (plain offsetA offsetB equity backing live : ℤ) (own peer : Bool) :=
  plain + offsetA + offsetB + (if own then equity else 0) +
    (if peer then backing - live else 0)

theorem freeze_own (p a b e d l : ℤ) (other : Bool) :
    adjust p (a-e) b e d l true other = adjust p a b e d l false other := by
  simp [adjust]
  ring

theorem freeze_opposite (p a b e d l : ℤ) (other : Bool) :
    adjust p a (b-(d-l)) e d l other true = adjust p a b e d l other false := by
  simp [adjust]
  ring

/-- Complete, exact guard in the live case. The branch with less inventory
is chosen by the integer floor, not by a real-valued slope test. -/
def fits (x y X Y : ℕ) : Prop :=
  (x ≤ X ∧ y ≤ Y) ∨
  (if y*X/x ≤ Y then 0 < X ∧ x ≤ y*X else 0 < Y ∧ y ≤ x*Y)

theorem completion {x y X Y : ℕ} (hx : 0 < x) (hy : 0 < y) :
    (Refill.within x y X Y).isSome ↔ fits x y X Y := by
  have lx : 0 < y*X/x ↔ x ≤ y*X := by
    change 1 ≤ y*X/x ↔ _
    rw [Nat.le_div_iff_mul_le hx, one_mul]
  have ly : 0 < x*Y/y ↔ y ≤ x*Y := by
    change 1 ≤ x*Y/y ↔ _
    rw [Nat.le_div_iff_mul_le hy, one_mul]
  unfold Refill.within fits
  by_cases h : x ≤ X ∧ y ≤ Y
  · simp [h]
  rw [ite_eq_right h, or_iff_right h, ite_eq_right (by omega : ¬(x = 0 ∨ y = 0))]
  have guard (p : ℕ × ℕ) :
      (if p.1 = 0 ∨ p.2 = 0 then (none : Option (ℕ × ℕ)) else some p).isSome ↔
        0 < p.1 ∧ 0 < p.2 := by
    split <;> simp <;> omega
  by_cases hyx : y*X/x ≤ Y
  · simp only [ite_eq_left hyx]
    simpa only [lx] using guard (X,y*X/x)
  · simp only [ite_eq_right hyx]
    simpa only [ly,and_comm] using guard (x*Y/y,Y)

theorem point_live {x y X Y : ℕ} {r : ℕ × ℕ}
    (hx : 0 < x) (hy : 0 < y) (hr : Refill.within x y X Y = some r) :
    0 < r.1 ∧ 0 < r.2 := by
  unfold Refill.within at hr
  split at hr
  · cases hr; exact ⟨hx,hy⟩
  split at hr
  · contradiction
  let p := if y*X/x ≤ Y then (X,y*X/x) else (x*Y/y,Y)
  change (if p.1 = 0 ∨ p.2 = 0 then none else some p) = some r at hr
  by_cases hz : p.1 = 0 ∨ p.2 = 0
  · rw [ite_eq_left hz] at hr
    contradiction
  rw [ite_eq_right hz, Option.some.injEq] at hr
  subst r
  omega

/-- The waterfall cap and clipping test at the two supplied positive
post-accounting coordinates X and Y. Covers successful modeled paths to
the new point and exact signed offsets that install it. -/
theorem waterfall (m : Integrity.Policy) (s : Integrity.State) (hs : s.live)
    (principal lp bounty surplus cap X Y : ℕ) :
    let consumed := principal + lp + (bounty - min bounty surplus)
    (principal + lp ≤ cap ∧ principal + lp + bounty ≤ cap + surplus ∧ fits s.x s.y X Y) ↔
      principal ≤ cap ∧ consumed ≤ cap ∧
      ∃ t, Integrity.run m s (.keep X Y) = some t ∧ t.live ∧
        t.x ≤ s.x ∧ t.y ≤ s.y ∧ t.x ≤ X ∧ t.y ≤ Y ∧
        Refill.rests t.x t.y X Y = some (X-t.x,Y-t.y) ∧
        X - (X-t.x) = t.x ∧ Y - (Y-t.y) = t.y ∧
        |t.ray - s.ray| ≤ Integrity.budget s t := by
  intro consumed
  have hc := (SettlementComposition.waterfall_cap principal lp bounty surplus cap).1
  constructor
  · rintro ⟨h1,h2,h3⟩
    obtain ⟨ha,hb⟩ := hc.mpr ⟨h1,h2⟩
    have hw := (completion hs.1 hs.2).2 h3
    obtain ⟨r,hr⟩ := Option.isSome_iff_exists.mp hw
    let t := s.atPoint r
    have run : Integrity.run m s (.keep X Y) = some t := by
      simp only [Integrity.run, hr, Option.map_some]; rfl
    have ht : t.live := point_live hs.1 hs.2 hr
    obtain ⟨ax,ay,bx,by0,_⟩ := Integrity.keep_bounds run
    exact ⟨ha,hb,t,run,ht,ax,ay,bx,by0,Refill.rests_within hr,
      by omega,by omega,Integrity.ray_bound hs ht run⟩
  · rintro ⟨ha,hb,t,run,_⟩
    have he := hc.mp ⟨ha,hb⟩
    refine ⟨he.1,he.2,(completion hs.1 hs.2).1 ?_⟩
    simp only [Integrity.run, Option.map_eq_some_iff] at run
    obtain ⟨p,hp,_⟩ := run
    rw [hp]; rfl

/-- Derive readiness of the quote endpoint from positive translated
coordinates. The frozen and coverage fields stay fixed through a trade. -/
theorem trade_ready {s : Hedge.State} (h : s.Ready) {x y : ℕ}
    (hx : 0 < (x:ℤ) + s.baseBook) (hy : 0 < (y:ℤ) + s.quoteBook) :
    (s.trade x y).Ready := by
  refine ⟨hx.le,hy.le,?_,h.covered,h.baseLeg,h.quoteLeg⟩
  simp only [Hedge.State.book, Hedge.State.ownBase, Hedge.State.ownQuote, Hedge.State.trade]
  omega

/-- Trade and payout on one successful modeled path. The endpoint coordinates
are the executed reserves. Recovery bonus is removed before the cash floor.
The two boolean branches pick the asset actually paid out. -/
theorem execute {s : Hedge.State} (h : s.Ready) {x y : ℕ}
    (hx : 0 < (x:ℤ) + s.baseBook) (hy : 0 < (y:ℤ) + s.quoteBook)
    (fb fq : ℤ) (baseOut : Bool) (out unit gross bonus : ℕ)
    (hu : 0 < unit) (hb : bonus ≤ gross)
    (balance : (if baseOut then x else y) + out = (if baseOut then s.base else s.quote))
    (lo : (gross-bonus)*unit ≤ out) (hi : out - (gross-bonus)*unit < unit) :
    let r := (s.anchor fb fq).trade x y
    let initial := if baseOut then s.base else s.quote
    let final := if baseOut then x else y
    r.pointBase = x ∧ r.pointQuote = y ∧ gross = out/unit + bonus ∧
      initial/unit + bonus = final/unit + gross +
        (if initial % unit < out - (gross-bonus)*unit then 1 else 0) := by
  intro r initial final
  have e := Hedge.State.anchored fb fq h (trade_ready h hx hy)
  change final + out = initial at balance
  exact ⟨e.1,e.2,ExecutionBounds.cash_carry initial final out unit gross bonus hu hb
      (by omega) (by omega) lo hi⟩

end Dusk.EndpointReview
