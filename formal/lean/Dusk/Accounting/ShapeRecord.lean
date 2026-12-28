import Dusk.Accounting.Clamps

namespace Dusk.Clamps

/-- The two checked rescalings from an active oracle shape update, followed
    by the neutral checkpoint. Both old and new supplies are ordinary shares. -/
def shapeRecord (tail loss old new current supply previous : ℕ) : Res (ℕ × ℕ) :=
  mulDiv tail new old >>= fun t =>
  mulDiv loss new old >>= fun l =>
  checkpoint false t l current supply previous

theorem shapeRecord_eq {tail loss old new current supply previous : ℕ}
    (ho : 0 < old) (ho' : old < 2 ^ 128) (hn : new < 2 ^ 128)
    (hp : 0 < previous) (hp' : previous < 2 ^ 128) (hs : supply < 2 ^ 128) :
    shapeRecord tail loss old new current supply previous =
      if tail * new / old < 2 ^ 128 ∧ loss * new / old < 2 ^ 128 then
        .ok (scaledOr (tail * new / old) supply previous current,
             scaledOr (loss * new / old) supply previous 0)
      else .err := by
  unfold shapeRecord
  rw [mulDiv_eq hn ho ho']
  split
  next ht =>
    rw [Res.ok_bind, mulDiv_eq hn ho ho']
    split
    next hr =>
      rw [Res.ok_bind, ite_eq_left ⟨ht,hr⟩]
      exact checkpoint_spec ht hr hs hp hp'
    next hr => rw [ite_eq_right (fun h => hr h.2)]; rfl
  next ht => rw [ite_eq_right (fun h => ht h.1)]; rfl

/-- Scaling both quantities down separately can only lose zero or one
    unit relative to a single floor. This is before supply fallback or clipping. -/
theorem shapeRecord_dust (tail loss old new : ℕ) (h : 0 < old) :
    let both := (tail + loss) * new / old
    let separate := tail * new / old + loss * new / old
    separate ≤ both ∧ both ≤ separate + 1 := by
  dsimp only
  have ht := Nat.mod_lt (tail * new) h
  have hl := Nat.mod_lt (loss * new) h
  have et := Nat.mod_add_div (tail * new) old
  have el := Nat.mod_add_div (loss * new) old
  rw [Nat.mul_comm old] at et el
  rw [Nat.add_mul]
  constructor
  · rw [Nat.le_div_iff_mul_le h, Nat.add_mul]
    omega
  · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul h]
    simp only [Nat.succ_eq_add_one, Nat.add_mul, Nat.one_mul]
    omega

end Dusk.Clamps
