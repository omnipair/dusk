import Dusk.Arithmetic.Rounding
import Dusk.Curve.Integrity

/-! Arithmetic of a successful srLP move, once the integrated ownership
basis and the authorized mark are available. All coordinates are normalized.
A missing basis or insufficient balance selects the reserve branch. Machine
range checks, mark selection and the actual token transfers are separate. -/
namespace Dusk.Ownership

theorem floor_bounds (a : ℕ) {b : ℕ} (hb : 0 < b) :
    a / b * b ≤ a ∧ a < a / b * b + b := by
  have e := Nat.div_add_mod' a b
  have l := Nat.mod_lt a hb
  omega

theorem ceil_bounds (a : ℕ) {b : ℕ} (hb : 0 < b) :
    a ≤ cdiv a b * b ∧ cdiv a b * b < a + b := by
  rw [← Rounding.add_div_eq a hb]
  have h := floor_bounds (a + (b - 1)) hb
  omega

/-- Active base vault pays quote funding f, active quote vault pays base
funding g. A frozen or absent side supplies zero. Base is adjusted first.
The two subtractions may not be netted before checking the first balance. -/
def adjust (x y f g p s : ℕ) : Option (ℕ × ℕ) :=
  let a := cdiv (f*s) p
  let b := cdiv (g*p) s
  if a ≤ x ∧ b ≤ y + f ∧ 0 < x - a + g ∧ 0 < y + f - b then
    some (x - a + g, y + f - b)
  else none

/-- No gain in book value at the mark. Total rounding is strictly less
than one normalized unit of each asset, regardless of funding size. -/
theorem adjust_value {x y f g p s u v : ℕ} (hp : 0 < p) (hs : 0 < s)
    (h : adjust x y f g p s = some (u,v)) :
    u*p + v*s ≤ x*p + y*s ∧ x*p + y*s < u*p + v*s + p + s := by
  unfold adjust at h
  dsimp only at h
  split at h
  · rename_i good
    obtain ⟨ha,hb,_,_⟩ := good
    cases h
    rw [Nat.add_mul, Nat.sub_mul, Nat.sub_mul, Nat.add_mul]
    have e := ceil_bounds (f*s) hp
    have d := ceil_bounds (g*p) hs
    have ea := Nat.mul_le_mul_right p ha
    have eb := Nat.mul_le_mul_right s hb
    rw [Nat.add_mul] at eb
    omega
  · contradiction

/-- Market preview uses the book when available. On fallback the reserve
is already in atoms. Zero supply has exchange rate zero. -/
def rate (book : Option (ℕ × ℕ)) (reserve supply unit : ℕ) :=
  match book with
  | none => if supply = 0 then 0 else reserve * 10^9 / supply
  | some (owned,owners) => owned * 10^9 / (owners * unit)

theorem rate_bounds (owned reserve supply : ℕ) {owners unit : ℕ} (ho : 0 < owners) (hu : 0 < unit) :
    let r := rate (some (owned,owners)) reserve supply unit
    r * (owners * unit) ≤ owned * 10^9 ∧ owned * 10^9 < (r + 1) * (owners * unit) := by
  have h := floor_bounds (owned * 10^9) (Nat.mul_pos ho hu)
  simpa [rate, Nat.add_mul] using h

theorem reserve_rate (reserve unit : ℕ) {supply : ℕ} (h : 0 < supply) :
    rate none reserve supply unit = reserve * 10^9 / supply := by simp [rate,h.ne']

/-- Match both successive floors of funding on a nonzero basis to a
single exact rational floor in borrowed atoms. -/
def funding (amount unit other target borrowed : ℕ) := amount * unit * borrowed / target / other

theorem funding_bounds (amount unit borrowed : ℕ) {target other : ℕ} (ht : 0 < target) (ho : 0 < other) :
    let f := funding amount unit other target borrowed
    f * (target * other) ≤ amount * unit * borrowed ∧
    amount * unit * borrowed < (f + 1) * (target * other) := by
  simpa [funding, Nat.div_div_eq_div_mul, Nat.add_mul] using
    floor_bounds (amount * unit * borrowed) (Nat.mul_pos ht ho)

/-- Non-reset path with both vault share balances excluded on both sides.
The theorem is about the requested point, before its inventory clip. -/
def scale (x y before after vaults : ℕ) :=
  (x * (after - vaults) / (before - vaults), y * (after - vaults) / (before - vaults))

theorem scale_price (x y after : ℕ) {before vaults : ℕ} (h : vaults < before) :
    let r := scale x y before after vaults
    r.2 * x ≤ y * r.1 + y ∧ r.1 * y ≤ x * r.2 + x := by
  exact ⟨Integrity.scale_cross x y _ (Nat.sub_pos_of_lt h),
         Integrity.scale_cross y x _ (Nat.sub_pos_of_lt h)⟩

/-- Successful fee order. The protocol takes at most the remainder after
the keeper's floor. Transfers and token fees are outside this calculation. -/
def split (claimed bps : ℕ) :=
  let k := claimed * bps / 10000
  let t := min (cdiv (claimed * 10) 10000) (claimed - k)
  (k,t,claimed-k-t)

theorem split_conserves (claimed : ℕ) {bps : ℕ} (h : bps ≤ 10000) :
    let r := split claimed bps
    r.1 + r.2.1 + r.2.2 = claimed ∧ r.1 ≤ claimed ∧ r.2.1 ≤ cdiv (claimed * 10) 10000 := by
  have e := Nat.mul_le_mul_left claimed h
  simp only [split]
  omega

end Dusk.Ownership
