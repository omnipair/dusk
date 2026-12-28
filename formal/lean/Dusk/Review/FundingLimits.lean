import Dusk.Accounting.Bucket
import Dusk.Accounting.Lending
import Dusk.Accounting.Observed

/-! Same-slot market readings after a common time update. This connects
Observed, Lending and Bucket. The installed cache and actual reserve are
inputs. Positive readings model initialized sides and successful calls. -/
namespace Dusk.FundingReview
open Observed Lending Bucket Price

def priceOf (s : Side) := (min s.average.1 s.directional.1).toNat

def Ready (s : Side) := s.average.1 ≠ 0 ∧ s.directional.1 ≠ 0 ∧ s.seen ≠ 0

def update (b q : Side) (start final inv other : ℤ) :=
  capStart (b.refresh (10^9) (10^9) (10^9) final)
    (q.refresh (10^9) (10^9) (10^9) other) start final inv

theorem prices {b q : Side} (hb : Ready b) (hq : Ready q) (start final inv other : ℤ) :
    priceOf (update b q start final inv other).1 ≤ priceOf b ∧
    priceOf (update b q start final inv other).2 ≤ priceOf q := by
  obtain ⟨ab, _, db⟩ := Side.refresh_same_slot (N := 10^9) hb.1 hb.2.1 hb.2.2 final
  obtain ⟨aq, _, dq⟩ := Side.refresh_same_slot (N := 10^9) hq.1 hq.2.1 hq.2.2 other
  obtain ⟨cb,cq,eb,eq⟩ := capStart_le (b.refresh (10^9) (10^9) (10^9) final)
    (q.refresh (10^9) (10^9) (10^9) other) start final inv
  unfold priceOf update
  rw [eb, eq, ab, aq]
  exact ⟨Int.toNat_le_toNat (min_le_min le_rfl (cb.trans db)),
    Int.toNat_le_toNat (min_le_min le_rfl (cq.trans dq))⟩

def depth (d : Depths) := depthOf d.observed d.average d.admission

def next (d : Depths) (seen : ℕ) := d.refresh (10^9) (10^9) (10^9) seen

def SetDepth (d : Depths) := 0 < d.observed ∧ 0 < d.average ∧ 0 < d.admission

theorem depth_eq {d : Depths} (h : SetDepth d) :
    depth d = min (min d.observed d.average) d.admission := by
  unfold SetDepth at h
  unfold depth depthOf
  simp only [ite_eq_right h.2.1.ne', ite_eq_right h.1.ne']
  split <;> omega

theorem depth_falls {d : Depths} {seen : ℕ} (h : SetDepth d) (hseen : 0 < seen) :
    0 < depth (next d seen) ∧ depth (next d seen) ≤ depth d := by
  have ha := Depths.refresh_same_slot (N := 10^9) (by norm_num) h.2.1.ne' h.2.2.ne' seen
  have hb : (next d seen).admission ≤ d.observed := by
    have z := (Depths.refresh_le (N := 10^9) d (10^9) (10^9) seen).2
    have hz : d.seen seen = d.observed := by
      unfold Depths.seen
      rw [ite_eq_right h.1.ne']
    exact z.trans_eq hz
  have hp : 0 < (next d seen).admission := Depths.refresh_pos (N := 10^9) (d := d) (w := 10^9) (v := 10^9) le_rfl hseen
  change (next d seen).average = d.average ∧ (next d seen).admission ≤ d.admission at ha
  have hn : SetDepth (next d seen) := ⟨hseen, by rw [ha.1]; exact h.2.1, hp⟩
  rw [depth_eq hn, depth_eq h, ha.1]
  unfold SetDepth at h hn
  omega

/-- Includes both directions and reciprocal ceiling on the quote side. -/
theorem debt_mono {a b x y : ℕ} (ht : b ≤ a) (hp : 0 < y) (hle : y ≤ x) (base : Bool) :
    (atPrice b base y).debt ≤ (atPrice a base x).debt := by
  have hs : 0 < priceScale := by unfold priceScale; norm_num
  cases base
  · have hx := hp.trans_le hle
    have hi : cdiv (priceScale * priceScale) x ≤ cdiv (priceScale * priceScale) y :=
      (cdiv_le_iff hx).2 (((cdiv_le_iff hp).1 le_rfl).trans (Nat.mul_le_mul_left _ hle))
    have hc : 0 < cdiv (priceScale * priceScale) x := by
      have e : priceScale * priceScale ≤ cdiv (priceScale * priceScale) x * x :=
        (cdiv_le_iff hx).1 le_rfl
      by_contra! hz
      rw [Nat.eq_zero_of_le_zero hz, zero_mul] at e
      exact (Nat.mul_pos hs hs).not_ge e
    simp only [atPrice, Bool.false_eq_true, ite_false]
    exact (Nat.div_le_div_right (Nat.mul_le_mul_right _ ht)).trans
      (Nat.div_le_div_left (Nat.sqrt_le_sqrt (Nat.mul_le_mul_right _ hi))
        (Nat.sqrt_pos.2 (Nat.mul_pos hc hs)))
  · simp only [atPrice, ite_true]
    exact Nat.div_le_div_right (Nat.mul_le_mul ht (Nat.sqrt_le_sqrt (Nat.mul_le_mul_right _ hle)))

structure Cache where
  tail : ℕ
  layers : ℕ

def backing (c : Cache) (d : Depths) := tailAt c.tail c.layers (depth d)

def virtual (c : Cache) (d : Depths) (s : Side) (base : Bool) :=
  (atPrice (backing c d) base (priceOf s)).debt

/-- Only the old risk depth and new cache fields are needed for this test.
It permits changed tail shares within a rounding interval. -/
def cacheBound (c k : Cache) (d : Depths) :=
  k.tail * min (depth d) (k.tail + k.layers) < (backing c d + 1) * (k.tail + k.layers)

theorem fixed_cache {c : Cache} {d : Depths} (hc : 0 < c.tail + c.layers)
    (hd : 0 < depth d) : cacheBound c c d := by
  unfold cacheBound backing tailAt
  rw [ite_eq_right hd.ne']
  exact (Nat.div_lt_iff_lt_mul hc).1 (Nat.lt_succ_self _)

theorem next_backing {c k : Cache} {d : Depths} {seen : ℕ} (hd : SetDepth d) (h : 0 < seen)
    (hc : cacheBound c k d) : backing k (next d seen) ≤ backing c d := by
  have hm := depth_falls hd h
  have ht : 0 < k.tail + k.layers := by
    by_contra! hh
    unfold cacheBound at hc
    rw [Nat.eq_zero_of_le_zero hh, mul_zero] at hc
    omega
  unfold backing tailAt
  rw [ite_eq_right hm.1.ne']
  apply Nat.le_of_lt_succ
  apply (Nat.div_lt_iff_lt_mul ht).2
  exact lt_of_le_of_lt (Nat.mul_le_mul_left _ (min_le_min hm.2 le_rfl)) hc

def room (c : Cache) (d : Depths) (s : Side) (base : Bool)
    (atom reserve bps D t : ℕ) (bucket : Bucket.State) :=
  remaining D (sideLimit (virtual c d s base / atom) reserve bps) t bucket

/-- It suffices that actual inventory falls, or that it did not constrain
the old virtual cap. The new cache bound is separate from the risk update. -/
theorem room_le {c k : Cache} {d : Depths} {seen : ℕ} {s u : Side}
    (base : Bool) (atom reserve reserve' bps D t : ℕ) (bucket : Bucket.State)
    (hd : SetDepth d) (h : 0 < seen) (hc : cacheBound c k d)
    (hp : 0 < priceOf u) (hle : priceOf u ≤ priceOf s)
    (hr : reserve' ≤ reserve ∨ virtual c d s base / atom ≤ reserve) :
    room k (next d seen) u base atom reserve' bps D t bucket ≤
    room c d s base atom reserve bps D t bucket := by
  have hv : virtual k (next d seen) u base / atom ≤ virtual c d s base / atom :=
    Nat.div_le_div_right (debt_mono (next_backing hd h hc) hp hle base)
  apply capacity_le_of_depth_le
  omega

/-- Two sides at one shared slot, with both the risk refresh and trade-start cap.
Base collateral sizes quote debt. Quote collateral sizes base debt. -/
theorem both_sides {c k : Cache} {d : Depths} {seen : ℕ} {b q : Side}
    (start final inv other : ℤ) (baseAtom quoteAtom bx by0 ax ay bps D tb tq : ℕ)
    (bs qs : Bucket.State) (hb : Ready b) (hq : Ready q)
    (hd : SetDepth d) (h : 0 < seen) (hc : cacheBound c k d)
    (hp : 0 < priceOf (update b q start final inv other).1)
    (hr : 0 < priceOf (update b q start final inv other).2)
    (hx : ax ≤ bx ∨ virtual c d q false / baseAtom ≤ bx)
    (hy : ay ≤ by0 ∨ virtual c d b true / quoteAtom ≤ by0) :
    let r := update b q start final inv other
    room k (next d seen) r.2 false baseAtom ax bps D tb bs ≤
      room c d q false baseAtom bx bps D tb bs ∧
    room k (next d seen) r.1 true quoteAtom ay bps D tq qs ≤
      room c d b true quoteAtom by0 bps D tq qs := by
  have p := prices hb hq start final inv other
  exact ⟨room_le false _ _ _ _ _ _ _ hd h hc hr p.2 hx,
         room_le true _ _ _ _ _ _ _ hd h hc hp p.1 hy⟩
end Dusk.FundingReview
