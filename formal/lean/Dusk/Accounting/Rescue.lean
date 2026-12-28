import Dusk.Accounting.Recovery
import Dusk.Accounting.Settlement
import Dusk.Curve.Refill

/-!
# Settling a rescue

`settle_hlp_flash_recovery` takes the payment for the collateral that left the vault, gives the vault the
equity its quote judged (`price_hlp_flash_recovery`'s resumed equity: the judged equity, plus what the payment
is worth, less the released collateral, in market units), and rebuilds both hedges from there
(`Settlement.lean`). The ordinary book takes the difference (`formal/SPEC-hlp.md`, *Rescue*).

* `rescue_total`: book plus equity plus the released collateral is conserved exactly, and the whole payment
  stays in the pool.
* `rescue_fair`: at the reference price everyone outside the vault keeps their worth, plus what the vault's
  equity was worth above the judged one, less what it was worth below, as long as the payment is credited
  at no more than its worth at the reference. `Recovery.Rescue.value_le` shows that it is.
* `rescue_settles`: a quote that left the vault positive equity can always be settled.
* `rescue_keeps_point`: the priced point the rescue keeps stays on its price ray to within one unit.

Restated for the redesigned rescue (3445040f, b055dd42): `rescue_fair` took the payment's value as exactly
`payment * S / reference`; the payment now clears a shortfall at the reference and buys collateral at the
higher release price, so its value is at most that. `rescue_settles` took the judged equity in whole atoms;
it is now in market units.
-/

namespace Dusk

namespace Recovery.Rescue

/-- **A payment is credited at no more than its worth at the reference**, since collateral is released at a
price no lower than it. `rescue_fair` asks for this. -/
theorem value_le (r : Rescue) (paid : ℕ) (hp : r.reference ≤ r.price) :
    r.value paid * r.reference ≤ paid * 10 ^ 18 := by
  unfold value amount
  have h : min paid r.shortfall ≤ paid := min_le_left _ _
  generalize min paid r.shortfall = a at *
  have h1 : a * 10 ^ 18 / r.reference * r.reference ≤ a * 10 ^ 18 := Nat.div_mul_le_self _ _
  have h2 : (paid - a) * 10 ^ 18 / r.price * r.reference ≤ (paid - a) * 10 ^ 18 :=
    le_trans (Nat.mul_le_mul_left _ hp) (Nat.div_mul_le_self _ _)
  have e : paid * 10 ^ 18 = a * 10 ^ 18 + (paid - a) * 10 ^ 18 := by rw [← Nat.add_mul, Nat.add_sub_cancel' h]
  rw [Nat.add_mul, e]; omega

end Recovery.Rescue

namespace Hedge

/-- `payment` is in units of the borrowed token. The judged equity, the payment's value and the `removed`
collateral are in units of the vault's own token, base when `ofBase`. -/
def Book.rescue (b : Book) (ofBase : Bool) (judged payment value removed : ℕ) : Option Book :=
  if judged + value ≤ removed then none
  else if ofBase then
    if b.base + b.baseEquity < judged + value then none
    else some ⟨b.base + b.baseEquity - (judged + value), b.quote + payment, judged + value - removed, b.quoteEquity⟩
  else
    if b.quote + b.quoteEquity < judged + value then none
    else some ⟨b.base + payment, b.quote + b.quoteEquity - (judged + value), b.baseEquity, judged + value - removed⟩

variable {b t : Book} {ofBase : Bool} {judged payment value removed : ℕ}

theorem rescue_base (h : b.rescue true judged payment value removed = some t) :
    removed < judged + value ∧ t.base + (judged + value) = b.base + b.baseEquity ∧ t.quote = b.quote + payment ∧
      t.baseEquity + removed = judged + value ∧ t.quoteEquity = b.quoteEquity := by
  unfold Book.rescue at h
  split at h
  · cases h
  · rw [ite_eq_left rfl] at h
    split at h
    · cases h
    · cases h
      dsimp only
      omega

theorem rescue_quote (h : b.rescue false judged payment value removed = some t) :
    removed < judged + value ∧ t.quote + (judged + value) = b.quote + b.quoteEquity ∧ t.base = b.base + payment ∧
      t.quoteEquity + removed = judged + value ∧ t.baseEquity = b.baseEquity := by
  unfold Book.rescue at h
  split at h
  · cases h
  · rw [ite_eq_right (by simp)] at h
    split at h
    · cases h
    · cases h
      dsimp only
      omega

/-- **Only the released collateral leaves, and the whole payment stays.** The vault keeps positive equity. -/
theorem rescue_total (h : b.rescue ofBase judged payment value removed = some t) :
    if ofBase then
      t.base + t.baseEquity + removed = b.base + b.baseEquity ∧
        t.quote + t.quoteEquity = b.quote + b.quoteEquity + payment ∧ 0 < t.baseEquity
    else
      t.quote + t.quoteEquity + removed = b.quote + b.quoteEquity ∧
        t.base + t.baseEquity = b.base + b.baseEquity + payment ∧ 0 < t.quoteEquity := by
  cases ofBase
  · have := rescue_quote h
    simp only [Bool.false_eq_true, ite_false]
    omega
  · have := rescue_base h
    simp only [ite_true]
    omega

/-- **The payment is taken at the reference price**, `reference` units of the borrowed token for `S` of the
vault's own. At that price the ordinary part gains what the vault's live equity was worth above the judged one. -/
theorem rescue_fair {S reference : ℕ} (hv : value * reference ≤ payment * S)
    (h : b.rescue ofBase judged payment value removed = some t) :
    if ofBase then reference * (b.base + b.baseEquity) + S * b.quote ≤ reference * (t.base + judged) + S * t.quote
    else reference * (b.quote + b.quoteEquity) + S * b.base ≤ reference * (t.quote + judged) + S * t.base := by
  have fair := hv
  cases ofBase
  · obtain ⟨-, h1, h2, -, -⟩ := rescue_quote h
    simp only [Bool.false_eq_true, ite_false]
    rw [← h1, h2]
    calc reference * (t.quote + (judged + value)) + S * b.base
        = reference * (t.quote + judged) + value * reference + S * b.base := by ring
      _ ≤ reference * (t.quote + judged) + payment * S + S * b.base := by omega
      _ = reference * (t.quote + judged) + S * (b.base + payment) := by ring
  · obtain ⟨-, h1, h2, -, -⟩ := rescue_base h
    simp only [ite_true]
    rw [← h1, h2]
    calc reference * (t.base + (judged + value)) + S * b.quote
        = reference * (t.base + judged) + value * reference + S * b.quote := by ring
      _ ≤ reference * (t.base + judged) + payment * S + S * b.quote := by omega
      _ = reference * (t.base + judged) + S * (b.quote + payment) := by ring

/-- **A quoted rescue settles** once its quote left the vault positive equity, while the pool holds what the
judged equity and the payment's value take from the ordinary book (`room`). -/
theorem rescue_settles {r : Recovery.Rescue} {paid out : ℕ} (hnav : 0 ≤ r.nav) (hkept : 0 < r.resumed paid out)
    (hroom : r.nav + (r.value paid : ℕ) ≤ if ofBase then b.base + b.baseEquity else b.quote + b.quoteEquity) :
    (b.rescue ofBase r.nav.toNat payment (r.value paid) (out * r.atom)).isSome := by
  obtain ⟨n, hn⟩ : ∃ n : ℕ, r.nav = n := ⟨r.nav.toNat, (Int.toNat_of_nonneg hnav).symm⟩
  unfold Recovery.Rescue.resumed at hkept
  rw [hn] at hkept hroom ⊢
  rw [Int.toNat_natCast]
  generalize r.value paid = value at *
  generalize out * r.atom = removed at *
  unfold Book.rescue
  rw [ite_eq_right (by omega)]
  cases ofBase
  · simp only [Bool.false_eq_true, ite_false] at hroom ⊢
    rw [ite_eq_right (by omega)]
    rfl
  · simp only [ite_true] at hroom ⊢
    rw [ite_eq_right (by omega)]
    rfl

/-- **A rescue keeps its price**: the point it keeps (`preserve_hlp_pricing_point`, `Refill.within`) is the point
before it, scaled down its price ray to fit the inventory, to within one unit: for the point `(x, y)` before and
`(x', y')` after, `x' ≤ x`, `y' ≤ y` and `-y < x' * y - x * y' < x`. The recorder asserts the same. -/
theorem rescue_keeps_point {x y X Y : ℕ} {k : ℕ × ℕ} (hx : 0 < x) (hy : 0 < y) (h : Refill.within x y X Y = some k) :
    k.1 ≤ x ∧ k.2 ≤ y ∧ -(y : ℤ) < k.1 * y - x * k.2 ∧ (k.1 * y - x * k.2 : ℤ) < x := by
  obtain ⟨-, -, h1, h2, h3⟩ := Refill.within_spec h
  refine ⟨h1, h2, ?_⟩
  have hx' : (0 : ℤ) < x := by exact_mod_cast hx
  have hy' : (0 : ℤ) < y := by exact_mod_cast hy
  rcases h3 with rfl | ⟨-, -, a, b⟩ | ⟨-, -, a, b⟩
  · constructor <;> simp <;> omega
  · have a' : (k.2 * x : ℤ) ≤ y * k.1 := by exact_mod_cast a
    have b' : (y * k.1 : ℤ) < (k.2 + 1) * x := by exact_mod_cast b
    have e1 : (k.1 * y : ℤ) = y * k.1 := mul_comm _ _
    have e2 : (x * k.2 : ℤ) = k.2 * x := mul_comm _ _
    rw [add_mul, one_mul] at b'
    constructor <;> linarith
  · have a' : (k.1 * y : ℤ) ≤ x * k.2 := by exact_mod_cast a
    have b' : (x * k.2 : ℤ) < (k.1 + 1) * y := by exact_mod_cast b
    rw [add_mul, one_mul] at b'
    constructor <;> linarith

end Hedge

end Dusk
