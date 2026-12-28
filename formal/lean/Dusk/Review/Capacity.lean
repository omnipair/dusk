import Dusk.Accounting.Bucket

/-!
Natural numbers, successful inputs, a shared
stored bucket, duration, elapsed time, asset unit and percentage. Each pair
of depths and reserves is supplied. Nothing here executes a swap.
-/
namespace Dusk.Bucket.Supplement
variable {D t x y : ℕ} {s : State}

/-- At one evaluation time a higher limit can only drain at least as much usage. -/
theorem filled_antitone (h : x ≤ y) :
    (decay D y t s).filled ≤ (decay D x t s).filled := by
  have hq : (x * t + s.remainder) / D ≤ (y * t + s.remainder) / D :=
    Nat.div_le_div_right (Nat.add_le_add_right (Nat.mul_le_mul_right t h) _)
  unfold decay
  split
  · exact le_rfl
  split
  · exact le_rfl
  split <;> split <;> dsimp only <;> omega

/-- Exact comparison, retaining saturation when the post-state has no room. -/
theorem compare_remaining :
    remaining D y t s ≤ remaining D x t s ↔
      y ≤ x ∨ y ≤ (decay D y t s).filled := by
  constructor
  · intro h
    by_cases hxy : y ≤ x
    · exact Or.inl hxy
    have hf := filled_antitone (D := D) (t := t) (s := s) (Nat.le_of_not_ge hxy)
    unfold remaining at h
    omega
  · rintro (h | h)
    · exact remaining_mono h
    · unfold remaining
      omega

/-- Reduce the comparison to an exact integer threshold on inputs, including
the case where clipped depth rises but flooring leaves the limit unchanged. -/
theorem capacity_iff (beforeV beforeC afterV afterC bps : ℕ) (D t : ℕ) (s : State) :
    let pre := sideLimit beforeV beforeC bps
    let post := sideLimit afterV afterC bps
    remaining D post t s ≤ remaining D pre t s ↔
      min afterV afterC * bps < (pre + 1) * 10000 ∨ post ≤ (decay D post t s).filled := by
  dsimp only
  rw [compare_remaining]
  have hb := sideLimit_bounds afterV afterC bps
  dsimp only at hb
  omega

/-- Incorporate conversion to atom units and saturation on each side. -/
theorem raw_capacity_iff {beforeC afterC maxAtoms : ℕ}
    (hb : beforeC ≤ maxAtoms) (ha : afterC ≤ maxAtoms)
    (beforeV afterV atom bps D t : ℕ) (s : State) :
    let pre := sideLimit (min (beforeV / atom) maxAtoms) beforeC bps
    let post := sideLimit (min (afterV / atom) maxAtoms) afterC bps
    remaining D post t s ≤ remaining D pre t s ↔
      min (afterV / atom) afterC * bps < (pre + 1) * 10000 ∨ post ≤ (decay D post t s).filled := by
  dsimp only
  rw [sideLimit_saturation hb, sideLimit_saturation ha]
  exact capacity_iff (beforeV / atom) beforeC (afterV / atom) afterC bps D t s

/-- A statement quantified over every shared bucket, including a fresh one,
is equivalent to ordering the rounded caps. The same capacities observed
for just one bucket cannot generally imply the ordering. -/
theorem for_all_buckets (D t : ℕ) :
    (∀ s, remaining D y t s ≤ remaining D x t s) ↔ y ≤ x := by
  constructor
  · intro h
    simpa [remaining, decay] using h ⟨0,0⟩
  · intro h _
    exact remaining_mono h

end Dusk.Bucket.Supplement
