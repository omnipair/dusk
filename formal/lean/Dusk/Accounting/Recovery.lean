import Dusk.Accounting.TransferFee
import Mathlib.Tactic.Positivity

/-!
# Closing a vault's funding gap

When a vault's debt outgrows the claim it hedges, someone who brings the borrowed token earns a
discount on the vault's own token. `hlp/recovery.rs` prices the bonus of an ordinary swap and
`hlp/flash.rs` the rescue outside a swap.

* `bonus_le`, `bonus_fair`: the bonus is at most the vault's equity, and at most 1/19 of what the
  matched input is worth.
* `bonus_mono`, `bonus_split`: more input never pays less, and cutting a swap into pieces never pays more.
* `largest_spec`: the binary search returns the largest discount the vault can afford.
* `rescue_pays`: the payer returns at least the undiscounted share of what was released.
* `rescue_keeps`: the vault keeps positive value.
* `Rescue.quote_spec`: a partial rescue clears the vault's shortfall, leaves it positive equity equal to
  its judged equity plus the payment's value less the released collateral, keeps the discount under the
  ramp, and has the payer cover the rounding of the release. `Rescue.quote_covers`: the whole shortfall is
  cleared at the reference. `Rescue.nav_floor`, `Rescue.clears`: the judged equity rounds against the vault
  by less than a unit, and clearing the shortfall gives back the claim to within that unit.
* `roundingAtoms_covers`: the rounding allowance (`hlp_rounding_atoms`) rounds up, covering a whole debt
  step and a whole share's claim.
* `terminalQuote_pays`: a terminal close pays at least 95% of the received collateral's reference value,
  less a unit. `terminalQuote_within`: a gap within the write-off exemption and the rounding allowance earns
  no discount. `terminalQuote_allowance`: a larger allowance never raises the discount nor lowers the payment.
-/

namespace Dusk

namespace Recovery

/-! ## The bonus of a swap -/

/-- The gap in the borrowed token; `exempt` is debt that an outside write-off left behind. -/
def gap (debt claim exempt : ℕ) : ℕ := debt - exempt - claim

/-- The discount in basis points: 5% from a sixteenth of the claim on. -/
def discount (gap claim : ℕ) : ℕ := min (gap * (16 * 500) / claim) 500

/-- What a discount of `d` adds to a fair output. -/
def extra (fair d : ℕ) : ℕ := fair * d / (10000 - d)

/-- `quote_hlp_recovery`: matched input, bonus and discount. -/
def quote (debt claim exempt input equity num den : ℕ) : ℕ × ℕ × ℕ :=
  let g := gap debt claim exempt
  if claim = 0 ∨ g = 0 ∨ equity = 0 ∨ input = 0 ∨ num = 0 ∨ den = 0 then (0, 0, 0)
  else if g * 10000 < claim * 25 then (0, 0, 0)
  else if discount g claim = 0 then (0, 0, 0)
  else (min g input, min (extra (min g input * num / den) (discount g claim)) equity, discount g claim)

def bonus (debt claim exempt input equity num den : ℕ) : ℕ := (quote debt claim exempt input equity num den).2.1

variable {debt claim exempt input equity num den g d : ℕ}

theorem discount_le : discount g claim ≤ 500 := min_le_right _ _

theorem discount_mono {g' : ℕ} (h : g ≤ g') : discount g claim ≤ discount g' claim :=
  min_le_min_right _ (Nat.div_le_div_right (Nat.mul_le_mul_right _ h))

/-- Without the cap the discount would be sixteen times 5% of the gap's share of the claim. -/
theorem discount_ramp (h : discount g claim < 500) : discount g claim * claim ≤ g * 8000 := by
  unfold discount at *
  have h1 := Nat.div_mul_le_self (g * (16 * 500)) claim
  rw [min_eq_left (by omega)]
  omega

theorem extra_le {fair : ℕ} (hd : d ≤ 500) : 19 * extra fair d ≤ fair := by
  unfold extra
  have h1 := Nat.div_mul_le_self (fair * d) (10000 - d)
  have h2 : fair * d ≤ fair * 500 := Nat.mul_le_mul_left _ hd
  have h3 : fair * d / (10000 - d) * 9500 ≤ fair * d / (10000 - d) * (10000 - d) :=
    Nat.mul_le_mul_left _ (by omega)
  omega

theorem extra_mono {fair fair' d' : ℕ} (hd : d' < 10000) (h : fair ≤ fair') (h' : d ≤ d') :
    extra fair d ≤ extra fair' d' := by
  unfold extra
  exact (Nat.div_le_div_right (Nat.mul_le_mul h h')).trans (Nat.div_le_div_left (by omega) (by omega))

theorem extra_add {a b : ℕ} : extra a d + extra b d ≤ extra (a + b) d := by
  unfold extra
  rw [Nat.add_mul]
  exact Nat.div_add_div_le_add_div

/-- The vault's own value pays the bonus, so it is never more than that. -/
theorem bonus_le : bonus debt claim exempt input equity num den ≤ equity := by
  unfold bonus quote
  dsimp only
  split
  · exact Nat.zero_le _
  · split
    · exact Nat.zero_le _
    · split
      · exact Nat.zero_le _
      · exact min_le_right _ _

/-- No gap, no bonus. -/
theorem bonus_none (h : debt ≤ claim + exempt) : bonus debt claim exempt input equity num den = 0 := by
  unfold bonus quote gap
  rw [show debt - exempt - claim = 0 by omega]
  simp

/-- **The bonus is at most 1/19 of the matched input's value**, that is 5% of all the trader gets for it. -/
theorem bonus_fair :
    19 * bonus debt claim exempt input equity num den ≤ min (gap debt claim exempt) input * num / den := by
  unfold bonus quote
  dsimp only
  split
  · exact Nat.zero_le _
  · split
    · exact Nat.zero_le _
    · split
      · exact Nat.zero_le _
      · exact (Nat.mul_le_mul_left _ (min_le_left _ _)).trans (extra_le discount_le)

/-- The bonus once the vault can pay it, on a gap that counts. -/
theorem bonus_eq (hc : claim ≠ 0) (hq : equity ≠ 0) (hn : num ≠ 0) (hd : den ≠ 0)
    (hg : claim * 25 ≤ gap debt claim exempt * 10000) :
    bonus debt claim exempt input equity num den =
      min (extra (min (gap debt claim exempt) input * num / den) (discount (gap debt claim exempt) claim)) equity := by
  unfold bonus quote
  dsimp only
  generalize gap debt claim exempt = g at *
  have hg0 : g ≠ 0 := by omega
  by_cases hi : input = 0
  · subst hi; simp [extra]
  · rw [ite_eq_right (by simp [hc, hg0, hq, hi, hn, hd]), ite_eq_right (by omega)]
    split
    · rename_i h; rw [h]; simp [extra]
    · rfl

/-- More input never pays a smaller bonus. -/
theorem bonus_mono {input' : ℕ} (hc : claim ≠ 0) (hq : equity ≠ 0) (hn : num ≠ 0) (hd : den ≠ 0)
    (hg : claim * 25 ≤ gap debt claim exempt * 10000) (h : input ≤ input') :
    bonus debt claim exempt input equity num den ≤ bonus debt claim exempt input' equity num den := by
  rw [bonus_eq hc hq hn hd hg, bonus_eq hc hq hn hd hg]
  refine min_le_min_right _ (extra_mono (lt_of_le_of_lt discount_le (by norm_num)) ?_ le_rfl)
  exact Nat.div_le_div_right (Nat.mul_le_mul_right _ (min_le_min_left _ h))

/-- **Cutting a swap in two never pays more.** The second piece meets a gap smaller by at least the
matched part of the first, an equity smaller by the first bonus, and a price that is no better. -/
theorem bonus_split {debt' equity' num' den' a b : ℕ} (hc : claim ≠ 0) (hn : num ≠ 0) (hd : den ≠ 0)
    (hd' : den' ≠ 0) (hg : claim * 25 ≤ gap debt claim exempt * 10000)
    (hgap : gap debt' claim exempt + min (gap debt claim exempt) a ≤ gap debt claim exempt)
    (heq : equity' + bonus debt claim exempt a equity num den ≤ equity) (hprice : num' * den ≤ num * den') :
    bonus debt claim exempt a equity num den + bonus debt' claim exempt b equity' num' den' ≤
      bonus debt claim exempt (a + b) equity num den := by
  by_cases hq : equity = 0
  · have h1 : ∀ i, bonus debt claim exempt i equity num den = 0 := fun i => Nat.le_zero.1 (hq ▸ bonus_le)
    have h2 : bonus debt' claim exempt b equity' num' den' ≤ equity' := bonus_le
    rw [h1, h1]; omega
  have hb : bonus debt' claim exempt b equity' num' den' ≤
      extra (min (gap debt claim exempt - min (gap debt claim exempt) a) b * num / den)
        (discount (gap debt claim exempt) claim) := by
    unfold bonus quote
    dsimp only
    split
    · exact Nat.zero_le _
    · split
      · exact Nat.zero_le _
      · split
        · exact Nat.zero_le _
        · refine (min_le_left _ _).trans (extra_mono (lt_of_le_of_lt discount_le (by norm_num)) ?_
            (discount_mono (by omega)))
          have h1 : min (gap debt' claim exempt) b * num' / den' ≤ min (gap debt' claim exempt) b * num / den := by
            rw [Nat.le_div_iff_mul_le (Nat.pos_of_ne_zero hd)]
            have h2 := Nat.div_mul_le_self (min (gap debt' claim exempt) b * num') den'
            generalize min (gap debt' claim exempt) b * num' / den' = q at *
            generalize min (gap debt' claim exempt) b = m at *
            refine Nat.le_of_mul_le_mul_right ?_ (Nat.pos_of_ne_zero hd')
            calc q * den * den' = q * den' * den := by ring
              _ ≤ m * num' * den := Nat.mul_le_mul_right _ h2
              _ = m * (num' * den) := by ring
              _ ≤ m * (num * den') := Nat.mul_le_mul_left _ hprice
              _ = m * num * den' := by ring
          refine h1.trans (Nat.div_le_div_right (Nat.mul_le_mul_right _ (min_le_min_right _ ?_)))
          omega
  have hb' : bonus debt' claim exempt b equity' num' den' ≤ equity' := bonus_le
  have ha := bonus_eq (input := a) hc hq hn hd hg
  rw [bonus_eq (input := a + b) hc hq hn hd hg]
  have hsum := extra_add (a := min (gap debt claim exempt) a * num / den)
    (b := min (gap debt claim exempt - min (gap debt claim exempt) a) b * num / den)
    (d := discount (gap debt claim exempt) claim)
  have hmono : extra (min (gap debt claim exempt) a * num / den +
      min (gap debt claim exempt - min (gap debt claim exempt) a) b * num / den)
        (discount (gap debt claim exempt) claim) ≤
      extra (min (gap debt claim exempt) (a + b) * num / den) (discount (gap debt claim exempt) claim) := by
    refine extra_mono (lt_of_le_of_lt discount_le (by norm_num)) ?_ le_rfl
    refine Nat.div_add_div_le_add_div.trans (Nat.div_le_div_right ?_)
    rw [← Nat.add_mul]
    exact Nat.mul_le_mul_right _ (by omega)
  omega

/-! ## The rescue outside a swap -/

/-- The search in `quote_hlp_flash_recovery` for the largest value in `low..=high` that passes. -/
def largest (ok : ℕ → Bool) : ℕ → ℕ → ℕ → ℕ
  | 0, low, _ => low
  | n + 1, low, high =>
    if low < high then
      if ok (low + (high - low + 1) / 2) then largest ok n (low + (high - low + 1) / 2) high
      else largest ok n low (low + (high - low + 1) / 2 - 1)
    else low

/-- Nine passes cover the 500 basis points. -/
theorem largest_spec {ok : ℕ → Bool} (down : ∀ a b, a ≤ b → ok b = true → ok a = true) :
    ∀ n low high, low ≤ high → high - low < 2 ^ n → ok low = true →
      low ≤ largest ok n low high ∧ largest ok n low high ≤ high ∧ ok (largest ok n low high) = true ∧
        ∀ d ≤ high, ok d = true → d ≤ largest ok n low high
  | 0, low, high, h, hn, hl => by
    have : high = low := by simp at hn; omega
    subst this
    exact ⟨le_rfl, le_rfl, hl, fun d hd _ => hd⟩
  | n + 1, low, high, h, hn, hl => by
    unfold largest
    rw [pow_succ] at hn
    split
    · split
      · rename_i h1 h2
        obtain ⟨a, b, c, e⟩ := largest_spec down n (low + (high - low + 1) / 2) high (by omega) (by omega) h2
        exact ⟨by omega, b, c, e⟩
      · rename_i h1 h2
        obtain ⟨a, b, c, e⟩ := largest_spec down n low (low + (high - low + 1) / 2 - 1) (by omega) (by omega) hl
        refine ⟨a, by omega, c, fun d hd hok => ?_⟩
        by_cases hm : d ≤ low + (high - low + 1) / 2 - 1
        · exact e d hm hok
        · exact absurd (down _ d (by omega) hok) h2
    · have : high = low := by omega
      subst this
      exact ⟨le_rfl, le_rfl, hl, fun d hd _ => hd⟩

/-- `collateral_at`: what leaves the vault for `fair` units of its token at a discount of `d`
basis points. `atom` is the number of units in an atom. -/
def released (f : Fees) (atom fair d : ℕ) : ℕ := f.effective.gross (cdiv (cdiv (fair * 10000) (10000 - d)) atom)

/-- `affordable`: `room` is the vault's value plus the payment's. -/
def affordable (f : Fees) (atom fair claim : ℕ) (room : ℤ) (d : ℕ) : Bool :=
  decide (released f atom fair d ≤ claim ∧ ((released f atom fair d * atom : ℕ) : ℤ) < room)

theorem cdiv_mono_left {p p' q : ℕ} (h : p ≤ p') : cdiv p q ≤ cdiv p' q := by
  rcases Nat.eq_zero_or_pos q with h0 | h0
  · subst h0; simp only [cdiv, Nat.div_zero, Nat.mod_zero, Nat.zero_add]; split <;> split <;> omega
  · rw [cdiv_le_iff h0]; exact h.trans ((cdiv_le_iff h0).1 le_rfl)

theorem released_mono {f : Fees} {atom fair d' : ℕ} (hf : f.effective.rate ≤ 10000) (hd : d' < 10000) (h : d ≤ d') :
    released f atom fair d ≤ released f atom fair d' := by
  refine Fee.gross_mono hf (cdiv_mono_left ?_)
  rw [cdiv_le_iff (by omega)]
  have h1 := (cdiv_le_iff (p := fair * 10000) (q := cdiv (fair * 10000) (10000 - d')) (d := 10000 - d') (by omega)).1
    le_rfl
  exact h1.trans (Nat.mul_le_mul_left _ (by omega))

/-- The discount the rescue settles on. -/
def settled (f : Fees) (atom fair claim : ℕ) (room : ℤ) (most : ℕ) : ℕ :=
  largest (affordable f atom fair claim room) 9 0 most

/-- **The search finds the largest discount that leaves the vault positive value.** -/
theorem settled_spec {f : Fees} {atom fair : ℕ} {room : ℤ} {most : ℕ} (hf : f.effective.rate ≤ 10000)
    (hm : most ≤ 500) (h0 : affordable f atom fair claim room 0 = true) :
    settled f atom fair claim room most ≤ most ∧
      affordable f atom fair claim room (settled f atom fair claim room most) = true ∧
      ∀ d ≤ most, affordable f atom fair claim room d = true → d ≤ settled f atom fair claim room most := by
  -- Above 9,999 basis points the formula divides by zero, so the search is stated for smaller ones.
  have agree : ∀ n low high, high ≤ 500 → largest (affordable f atom fair claim room) n low high =
      largest (fun d => affordable f atom fair claim room (min d 500)) n low high := by
    intro n
    induction n with
    | zero => intro low high _; rfl
    | succ n ih =>
      intro low high hh
      unfold largest
      split
      · rw [show min (low + (high - low + 1) / 2) 500 = low + (high - low + 1) / 2 by omega,
          ih _ _ hh, ih _ _ (by omega)]
      · rfl
  have down : ∀ a b, a ≤ b → affordable f atom fair claim room (min b 500) = true →
      affordable f atom fair claim room (min a 500) = true := by
    intro a b hab hb
    simp only [affordable, decide_eq_true_eq] at hb ⊢
    have h1 := released_mono (atom := atom) (fair := fair) hf (d := min a 500) (d' := min b 500) (by omega)
      (min_le_min_right _ hab)
    refine ⟨h1.trans hb.1, lt_of_le_of_lt ?_ hb.2⟩
    exact_mod_cast Nat.mul_le_mul_right _ h1
  obtain ⟨-, b, c, e⟩ := largest_spec (ok := fun d => affordable f atom fair claim room (min d 500)) down 9 0 most
    (Nat.zero_le _) (by norm_num; omega) (by simpa using h0)
  unfold settled
  rw [agree 9 0 most hm]
  rw [min_eq_left (b.trans hm)] at c
  exact ⟨b, c, fun d hd hok => e d hd (by rw [min_eq_left (hd.trans hm)]; exact hok)⟩

/-- `value_at` rounded up, for a price in billionths of a billionth. -/
def valueUp (amount price : ℕ) : ℕ := cdiv (amount * price) (10 ^ 18)

/-- The reserve credit in atoms of `pay` units: at least the gap, and at least the discounted value of
the `received` atoms of `atom` units at `price`. -/
def credit (least received atom pay price d : ℕ) : ℕ :=
  max least (cdiv (cdiv (valueUp (received * atom) price * (10000 - d)) 10000) pay)

/-- **The payer covers the rounding of the released amount**: what they return is worth at least the
undiscounted part of what they receive, at the higher of the reference and the live price. -/
theorem rescue_pays {least received atom pay price : ℕ} (hp : 0 < pay) :
    received * atom * price * (10000 - d) ≤ credit least received atom pay price d * pay * 10000 * 10 ^ 18 := by
  have h1 := (cdiv_le_iff (p := received * atom * price) (d := 10 ^ 18) (by norm_num)).1 le_rfl
  have h2 := (cdiv_le_iff (p := valueUp (received * atom) price * (10000 - d)) (d := 10000) (by norm_num)).1 le_rfl
  have h3 := (cdiv_le_iff (p := cdiv (valueUp (received * atom) price * (10000 - d)) 10000) hp).1
    (le_max_right least _ : _ ≤ credit least received atom pay price d)
  rw [show cdiv (received * atom * price) (10 ^ 18) = valueUp (received * atom) price from rfl] at h1
  generalize hv : valueUp (received * atom) price = v at *
  generalize hw : cdiv (v * (10000 - d)) 10000 = w at *
  calc received * atom * price * (10000 - d) ≤ v * 10 ^ 18 * (10000 - d) := Nat.mul_le_mul_right _ h1
    _ = v * (10000 - d) * 10 ^ 18 := by ring
    _ ≤ w * 10000 * 10 ^ 18 := Nat.mul_le_mul_right _ h2
    _ ≤ credit least received atom pay price d * pay * 10000 * 10 ^ 18 := by
        refine Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ ?_)
        refine h3.trans (Nat.mul_le_mul_right _ (le_of_eq ?_))
        subst hw hv
        rfl

/-- **The vault keeps positive value.** `value` is its value before, `paid` that of the smallest payment
the discount was searched for, and `paid'` that of the actual one. -/
theorem rescue_keeps {f : Fees} {atom fair : ℕ} {value : ℤ} {paid paid' : ℕ} (h : paid ≤ paid')
    (ha : affordable f atom fair claim (value + paid) d = true) :
    0 < value + paid' - (released f atom fair d * atom : ℕ) := by
  simp only [affordable, decide_eq_true_eq] at ha
  have : (paid : ℤ) ≤ paid' := by exact_mod_cast h
  linarith [ha.2]

/-- The payment of a terminal close: the value of what arrives less the discount on the part the vault
holds at the reference point. -/
def terminal (fair pointValue pay d : ℕ) : ℕ := cdiv (fair - cdiv (pointValue * d) 10000) pay

/-- A push before the quote can't enlarge the discount past the vault's own part. -/
theorem terminal_pays {fair pointValue pay : ℕ} (hp : 0 < pay) (hv : pointValue ≤ fair) (hd : d ≤ 500) :
    fair * (10000 - d) < terminal fair pointValue pay d * pay * 10000 + 10000 := by
  have h1 := (cdiv_le_iff (p := fair - cdiv (pointValue * d) 10000) hp).1 le_rfl
  rw [show cdiv (fair - cdiv (pointValue * d) 10000) pay = terminal fair pointValue pay d from rfl] at h1
  have h2 : cdiv (pointValue * d) 10000 * 10000 < fair * d + 10000 := by
    have h3 : pointValue * d ≤ fair * d := Nat.mul_le_mul_right _ hv
    unfold cdiv
    split <;> omega
  have h4 : fair * d ≤ fair * 500 := Nat.mul_le_mul_left _ hd
  have h5 : fair * (10000 - d) = fair * 10000 - fair * d := Nat.mul_sub _ _ _
  omega

/-! ## The whole partial rescue

The rules, from the doc comments of `price_hlp_flash_recovery` (`hlp/flash.rs`) and the README's flash
rescue paragraphs. Amounts are in units (`atom` units an atom of the vault's own token, `pay` of the
borrowed one); prices are the borrowed token per vault token, in billionths of a billionth.

1. *Claims.* The vault is judged on `claim` and `borrowed` units of the two tokens (a frozen vault's
   claims at the EMA point, an unfrozen vault's own). Its borrowed claim in atoms is
   `opposite = ⌊borrowed / pay⌋`, its own `⌊claim / atom⌋`, and its gap `debt - opposite`.
2. *Rounding opens nothing.* A rescue needs a frozen vault or a live gap (`debt` less the live borrowed
   claim `live`) above `rounding` atoms (`hlp_rounding_atoms`). Neither the `exempt` part of the gap that
   an outside write-off left nor the `rounding` part earns a discount: the ramp gives
   `most = min 500 ⌊(gap - exempt - rounding) · 16 · 500 / opposite⌋`, and 500 without a claim.
3. *Judged equity.* `nav` is the claim plus the short `borrowed - debt · pay` at the reference, a
   shortfall rounded up and a surplus down, against the vault: `nav = ⌊exact⌋` (`nav_floor`). A
   negative one is refused.
4. *Due.* The payment is at least `due = max gap least`.
5. *What a payment adds.* `paid` units clear the shortfall `S = (debt · pay - borrowed)⁺` at the
   reference and buy back collateral with the rest at the release price `price ≥ reference`:
   `value paid = ⌊min paid S · 10¹⁸ / reference⌋ + ⌊(paid - S)⁺ · 10¹⁸ / price⌋`.
6. *Release.* At a discount of `d` basis points the vault releases
   `released d = gross ⌈⌈⌈due · pay · 10¹⁸ / price⌉ · 10⁴ / (10⁴ - d)⌉ / atom⌉` atoms, rounded up so even a
   one-atom payment can unfreeze a vault; `credit` of them arrive.
7. *Resumed equity.* A payment of `paid` units and a release of `out` atoms leave the vault
   `nav + value paid - out · atom` units, exactly.
8. *Discount.* The largest `d ≤ most` that releases no more than the vault's own claim and leaves it
   positive equity after the due payment; refused when even `d = 0` does not.
9. *The payer covers the release's rounding.* The credit is the larger of `due` and the discounted value
   at `price` of the atoms that arrive: `max due ⌈⌈⌈got · atom · price / 10¹⁸⌉ · (10⁴ - d) / 10⁴⌉ / pay⌉`.
10. *Outputs.* The release, what of it arrives, the payment with its transfer fee, the credit, the
    discount, the judged equity in whole atoms, and the vault's resumed equity (7) for the credit (9),
    which settle gives the vault.

What rounds, and which way. The judged equity is the exact value rounded down to a unit (3). Each part of
the payment's value rounds down, so the vault is credited at most two units less than the payment is
worth. The release rounds up by less than a unit, a unit and an atom before its fee, and (9) charges the
payer for every atom that arrives, at `price`, discounted by `d`. Clearing a shortfall at the price it
was counted at gives the vault back its claim to within the one unit of (3) (`clears`).
-/

/-- What `price_hlp_flash_recovery` reads for a partial rescue: the vault's claims in units, its debt,
the exempt part of it, the rounding allowance and the live borrowed claim in atoms, whether it is
frozen, the units per atom of its own and of the borrowed token, the reference price and the higher of
it and the live one, and the smallest payment besides the gap. -/
structure Rescue where
  claim : ℕ
  borrowed : ℕ
  debt : ℕ
  exempt : ℕ
  rounding : ℕ
  live : ℕ
  frozen : Bool
  atom : ℕ
  pay : ℕ
  reference : ℕ
  price : ℕ
  least : ℕ

/-- `amount_for`, rounded down. -/
def amount (value price : ℕ) : ℕ := value * 10 ^ 18 / price

theorem amount_mono {a b price : ℕ} (h : a ≤ b) : amount a price ≤ amount b price :=
  Nat.div_le_div_right (Nat.mul_le_mul_right _ h)

/-- Rounding up adds less than a whole divisor. -/
theorem cdiv_mul_lt' {p d : ℕ} (hd : 0 < d) : cdiv p d * d < p + d := by
  have hm := Nat.div_add_mod' p d
  have hl := Nat.mod_lt p hd
  unfold cdiv
  split
  · rw [Nat.add_zero]; omega
  · rw [Nat.add_mul, Nat.one_mul]; omega

namespace Rescue

variable (r : Rescue)

/-- Rounding alone opens no rescue. -/
def opens : Bool := r.frozen || decide (r.rounding < r.debt - r.live)
def opposite : ℕ := r.borrowed / r.pay
def gap : ℕ := r.debt - r.opposite
def most : ℕ := if r.opposite = 0 then 500 else discount (r.gap - (r.exempt + r.rounding)) r.opposite

/-- The vault's value at the reference, in units of its own token. -/
def nav : ℤ :=
  if r.debt * r.pay ≤ r.borrowed then r.claim + (amount (r.borrowed - r.debt * r.pay) r.reference : ℕ)
  else r.claim - (cdiv ((r.debt * r.pay - r.borrowed) * 10 ^ 18) r.reference : ℕ)

/-- What the vault owes beyond its borrowed claim, in units. -/
def shortfall : ℕ := r.debt * r.pay - r.borrowed

/-- What a repayment of `paid` units adds to the vault: the shortfall it clears at the reference, and
what it buys back beyond it at the release price. -/
def value (paid : ℕ) : ℕ :=
  amount (min paid r.shortfall) r.reference + amount (paid - min paid r.shortfall) r.price

/-- The vault's equity after a payment of `paid` units and a release of `out` atoms. -/
def resumed (paid out : ℕ) : ℤ := r.nav + (r.value paid : ℕ) - (out * r.atom : ℕ)

/-- The payment the discount is searched for. -/
def due : ℕ := max r.gap r.least
def fair : ℕ := cdiv (r.due * r.pay * 10 ^ 18) r.price
def room : ℤ := r.nav + (r.value (r.due * r.pay) : ℕ)

/-- `price_hlp_flash_recovery` for a partial rescue: collateral out, what of it arrives, the payment, the
reserve credit, the discount, the judged equity in atoms and the equity the vault resumes with. -/
def quote (f g : Fees) : Option (List ℕ) :=
  if r.opens = false ∨ r.reference = 0 ∨ r.nav < 0 ∨
      affordable f r.atom r.fair (r.claim / r.atom) r.room 0 = false then none
  else
    let d := settled f r.atom r.fair (r.claim / r.atom) r.room r.most
    let out := released f r.atom r.fair d
    let c := credit r.due (f.credit out) r.atom r.pay r.price d
    some [out, f.credit out, g.effective.gross c, c, d, r.nav.toNat / r.atom, (r.resumed (c * r.pay) out).toNat]

theorem most_le : r.most ≤ 500 := by
  unfold most
  split
  · exact le_rfl
  · exact discount_le

/-- **The judged equity is the exact value at the reference rounded down to a unit**, whichever side the
short is on: a shortfall rounds up and a surplus down, both against the vault. -/
theorem nav_floor (h : 0 < r.reference) :
    r.nav * r.reference ≤ r.claim * r.reference + ((r.borrowed : ℤ) - r.debt * r.pay) * 10 ^ 18 ∧
      (r.claim : ℤ) * r.reference + ((r.borrowed : ℤ) - r.debt * r.pay) * 10 ^ 18 < (r.nav + 1) * r.reference := by
  unfold nav
  split
  · rename_i hs
    have e : ((r.borrowed : ℤ) - (r.debt : ℤ) * r.pay) = ((r.borrowed - r.debt * r.pay : ℕ) : ℤ) := by
      push_cast [hs]; ring
    rw [e]
    unfold amount
    generalize r.borrowed - r.debt * r.pay = s
    have h1 := Nat.div_mul_le_self (s * 10 ^ 18) r.reference
    have h2 := Nat.lt_div_mul_add (a := s * 10 ^ 18) h
    generalize s * 10 ^ 18 / r.reference = q at h1 h2 ⊢
    have h1' : (q : ℤ) * r.reference ≤ (s : ℤ) * 10 ^ 18 := by exact_mod_cast h1
    have h2' : (s : ℤ) * 10 ^ 18 < q * r.reference + r.reference := by exact_mod_cast h2
    constructor <;> nlinarith
  · rename_i hs
    have e : ((r.borrowed : ℤ) - (r.debt : ℤ) * r.pay) = -((r.debt * r.pay - r.borrowed : ℕ) : ℤ) := by
      push_cast [le_of_lt (not_le.1 hs)]; ring
    rw [e]
    generalize r.debt * r.pay - r.borrowed = s
    have h1 := (cdiv_le_iff (p := s * 10 ^ 18) h).1 le_rfl
    have h2 := cdiv_mul_lt' (p := s * 10 ^ 18) h
    generalize cdiv (s * 10 ^ 18) r.reference = c at h1 h2 ⊢
    have h1' : (s : ℤ) * 10 ^ 18 ≤ c * r.reference := by exact_mod_cast h1
    have h2' : (c : ℤ) * r.reference < s * 10 ^ 18 + r.reference := by exact_mod_cast h2
    constructor <;> nlinarith

/-- The gap in units covers the shortfall: the floor that makes `opposite` only enlarges it. -/
theorem shortfall_le : r.shortfall ≤ r.gap * r.pay := by
  unfold shortfall gap opposite
  rw [Nat.sub_mul]
  have := Nat.div_mul_le_self r.borrowed r.pay
  omega

/-- A payment that covers the shortfall clears all of it at the reference; only the rest is valued at
the release price. -/
theorem value_of_covers {paid : ℕ} (h : r.shortfall ≤ paid) :
    r.value paid = amount r.shortfall r.reference + amount (paid - r.shortfall) r.price := by
  unfold value
  rw [min_eq_right h]

theorem value_mono {a b : ℕ} (h : a ≤ b) : r.value a ≤ r.value b := by
  unfold value
  exact Nat.add_le_add (amount_mono (min_le_min_right _ h)) (amount_mono (by omega))

/-- **Clearing the shortfall at the price it was counted at gives the vault back its claim**, to within
the unit the judged equity rounded against it, and never more than the exact value of its claims. -/
theorem clears :
    (r.claim : ℤ) - 1 ≤ r.nav + (amount r.shortfall r.reference : ℕ) ∧
      r.nav + (amount r.shortfall r.reference : ℕ) ≤ r.claim + (amount (r.borrowed - r.debt * r.pay) r.reference : ℕ) := by
  unfold nav shortfall
  split
  · rename_i hs
    rw [show r.debt * r.pay - r.borrowed = 0 by omega, show amount 0 r.reference = 0 by simp [amount]]
    generalize amount (r.borrowed - r.debt * r.pay) r.reference = A
    constructor <;> omega
  · rename_i hs
    rw [show r.borrowed - r.debt * r.pay = 0 by omega, show amount 0 r.reference = 0 by simp [amount]]
    generalize r.debt * r.pay - r.borrowed = s
    have h2 : cdiv (s * 10 ^ 18) r.reference ≤ amount s r.reference + 1 := by
      unfold cdiv amount; split <;> omega
    have h3 : amount s r.reference ≤ cdiv (s * 10 ^ 18) r.reference := by
      unfold cdiv amount; split <;> omega
    generalize cdiv (s * 10 ^ 18) r.reference = C at h2 h3 ⊢
    generalize amount s r.reference = A at h2 h3 ⊢
    constructor <;> omega

/-- **Every quoted rescue clears the vault's shortfall at the reference, leaves it positive equity, which
is exactly its judged equity plus the payment's value less the released collateral, keeps the discount
under the ramp, and has the payer cover the rounding of the release**: what they return is worth at least
the discounted value of what arrives, at the higher of the reference and the live price. -/
theorem quote_spec {f g : Fees} (hf : f.effective.rate ≤ 10000) (hp : 0 < r.pay)
    {out got paid c d equity resumed : ℕ} (h : r.quote f g = some [out, got, paid, c, d, equity, resumed]) :
    d ≤ r.most ∧ out ≤ r.claim / r.atom ∧ r.due ≤ c ∧ r.shortfall ≤ c * r.pay ∧
      (resumed : ℤ) = r.nav + (r.value (c * r.pay) : ℕ) - (out * r.atom : ℕ) ∧ 0 < (resumed : ℤ) ∧
      got * r.atom * r.price * (10000 - d) ≤ c * r.pay * 10000 * 10 ^ 18 := by
  unfold quote at h
  split at h
  · simp at h
  · rename_i h0
    simp only [Option.some.injEq, List.cons.injEq, and_true] at h
    obtain ⟨h1, h2, -, h3, h4, -, h5⟩ := h
    have ha : affordable f r.atom r.fair (r.claim / r.atom) r.room 0 = true := by
      cases hc : affordable f r.atom r.fair (r.claim / r.atom) r.room 0
      · exact absurd (Or.inr (Or.inr (Or.inr hc))) h0
      · rfl
    obtain ⟨s1, s2, -⟩ := settled_spec hf r.most_le ha
    rw [h4] at s1 s2 h1 h2 h3 h5
    rw [h1] at h2 h3 h5
    rw [h3] at h5
    have hc : r.due ≤ c := by rw [← h3]; exact le_max_left _ _
    have paid : r.value (r.due * r.pay) ≤ r.value (c * r.pay) :=
      r.value_mono (Nat.mul_le_mul_right _ hc)
    have k := rescue_keeps paid s2
    have o := s2
    simp only [affordable, decide_eq_true_eq] at o
    rw [h1] at k o
    have k' : 0 < r.resumed (c * r.pay) out := by unfold Rescue.resumed; exact k
    have hr : (resumed : ℤ) = r.nav + (r.value (c * r.pay) : ℕ) - (out * r.atom : ℕ) := by
      rw [← h5, Int.toNat_of_nonneg k'.le]; rfl
    have hcover : r.shortfall ≤ c * r.pay :=
      r.shortfall_le.trans (Nat.mul_le_mul_right _ ((le_max_left _ _).trans hc))
    refine ⟨s1, o.1, hc, hcover, hr, hr ▸ k, ?_⟩
    rw [← h3, ← h2]
    exact rescue_pays hp

/-- **The payment covers the shortfall at the reference**: all of it is cleared at the price it was
counted at, and only the rest buys collateral back at the release price. -/
theorem quote_covers {f g : Fees} (hf : f.effective.rate ≤ 10000) (hp : 0 < r.pay)
    {out got paid c d equity resumed : ℕ} (h : r.quote f g = some [out, got, paid, c, d, equity, resumed]) :
    r.shortfall ≤ c * r.pay ∧
      r.value (c * r.pay) = amount r.shortfall r.reference + amount (c * r.pay - r.shortfall) r.price := by
  have s := r.quote_spec hf hp h
  exact ⟨s.2.2.2.1, r.value_of_covers s.2.2.2.1⟩

/-- The discount never exceeds the ramp, nor 5%. -/
theorem quote_discount_le {f g : Fees} (hf : f.effective.rate ≤ 10000) (hp : 0 < r.pay)
    {out got paid c d equity resumed : ℕ} (h : r.quote f g = some [out, got, paid, c, d, equity, resumed]) :
    d ≤ r.most ∧ d ≤ 500 :=
  ⟨(r.quote_spec hf hp h).1, (r.quote_spec hf hp h).1.trans r.most_le⟩

end Rescue

/-! ## The rounding allowance -/

/-- `hlp_rounding_atoms`: the gap, in borrowed atoms, that rounding alone can open; it opens no rescue and
earns no discount. One debt step at the borrow index `index` (in billionths), `⌈index / 10⁹⌉` atoms held at
`2⁶⁴ - 1`, plus one srLP share's claim on the borrowed curve reserve, `⌈reserve / max supply 1⌉`, the sum
held at `2⁶⁴ - 1`. Both parts round up. -/
def roundingAtoms (index reserve supply : ℕ) : ℕ :=
  min (min (cdiv index (10 ^ 9)) (2 ^ 64 - 1) + cdiv reserve (max supply 1)) (2 ^ 64 - 1)

/-- **The allowance rounds up**: it covers a whole debt step and a whole share's claim, unless it is held
at `2⁶⁴ - 1`, which no gap in a `u64` exceeds. -/
theorem roundingAtoms_covers {index reserve supply : ℕ} :
    roundingAtoms index reserve supply = 2 ^ 64 - 1 ∨
      (index ≤ roundingAtoms index reserve supply * 10 ^ 9 ∧
        reserve ≤ roundingAtoms index reserve supply * max supply 1) := by
  unfold roundingAtoms
  have h1 := (cdiv_le_iff (p := index) (d := 10 ^ 9) (by norm_num)).1 le_rfl
  have h2 := (cdiv_le_iff (p := reserve) (d := max supply 1) (lt_of_lt_of_le Nat.one_pos (le_max_right _ _))).1
    le_rfl
  generalize cdiv index (10 ^ 9) = s at *
  generalize cdiv reserve (max supply 1) = c at *
  generalize 2 ^ 64 - 1 = M
  by_cases h : min s M + c < M
  · right
    have hs : min s M = s := min_eq_left (by omega)
    rw [hs] at h ⊢
    rw [min_eq_left h.le]
    exact ⟨h1.trans (Nat.mul_le_mul_right _ (Nat.le_add_right _ _)),
      h2.trans (Nat.mul_le_mul_right _ (Nat.le_add_left _ _))⟩
  · left
    exact min_eq_right (by omega)

/-! ## The terminal close -/

/-- The payment and the discount when a vault worth no more than its debt is closed (the `full` quote of
`price_hlp_flash_recovery`). `point` and `opposite` are its claims at the reference price, in units of its
own token and in atoms of the borrowed one, `received` what arrives of its collateral. As in a partial
rescue (`Rescue.most`), neither the `exempt` part of the gap that an outside write-off left nor the
`rounding` allowance (`roundingAtoms`) earns a discount: the ramp runs on `debt - opposite - (exempt +
rounding)`, and gives 500 without a claim. The program holds `exempt + rounding` at `2⁶⁴ - 1`; the gap fits
a `u64`, so that changes nothing. -/
def terminalQuote (received atom pay reference point opposite debt exempt rounding : ℕ) : ℕ × ℕ :=
  let d := if opposite = 0 then 500 else discount (debt - opposite - (exempt + rounding)) opposite
  (terminal (received * atom * reference / 10 ^ 18) (min point (received * atom) * reference / 10 ^ 18) pay d, d)

/-- A larger discount never raises the payment. -/
theorem terminal_anti {fair pointValue pay d' : ℕ} (h : d ≤ d') :
    terminal fair pointValue pay d' ≤ terminal fair pointValue pay d :=
  cdiv_mono_left (Nat.sub_le_sub_left (cdiv_mono_left (Nat.mul_le_mul_left _ h)) _)

/-- The discount of a terminal close never exceeds 5%. -/
theorem terminalQuote_discount_le {received atom pay reference point opposite debt exempt rounding : ℕ} :
    (terminalQuote received atom pay reference point opposite debt exempt rounding).2 ≤ 500 := by
  unfold terminalQuote
  dsimp only
  split
  · exact le_rfl
  · exact discount_le

/-- **A terminal close pays at least 95% of the received collateral's reference value**, less a unit. -/
theorem terminalQuote_pays {received atom pay reference point opposite debt exempt rounding : ℕ} (hp : 0 < pay) :
    received * atom * reference / 10 ^ 18 * 9500 <
      (terminalQuote received atom pay reference point opposite debt exempt rounding).1 * pay * 10000 + 10000 := by
  have hd := terminalQuote_discount_le (received := received) (atom := atom) (pay := pay) (reference := reference)
    (point := point) (opposite := opposite) (debt := debt) (exempt := exempt) (rounding := rounding)
  unfold terminalQuote at hd ⊢
  dsimp only at hd ⊢
  generalize (if opposite = 0 then 500 else discount (debt - opposite - (exempt + rounding)) opposite) = d at *
  have h := terminal_pays (fair := received * atom * reference / 10 ^ 18)
    (pointValue := min point (received * atom) * reference / 10 ^ 18) hp
    (Nat.div_le_div_right (Nat.mul_le_mul_right _ (min_le_right _ _))) hd
  exact lt_of_le_of_lt (Nat.mul_le_mul_left _ (by omega)) h

/-- **Rounding earns no discount**: a vault with a claim whose gap is within the write-off exemption and
the rounding allowance gets none, and the payer pays the received collateral's whole reference value,
rounded up. -/
theorem terminalQuote_within {received atom pay reference point opposite debt exempt rounding : ℕ}
    (ho : 0 < opposite) (h : debt ≤ opposite + exempt + rounding) :
    terminalQuote received atom pay reference point opposite debt exempt rounding =
      (cdiv (received * atom * reference / 10 ^ 18) pay, 0) := by
  have h0 : opposite ≠ 0 := by omega
  have h1 : debt - opposite - (exempt + rounding) = 0 := by omega
  unfold terminalQuote terminal discount
  simp [h0, h1, cdiv]

/-- **A larger allowance never raises the discount, nor lowers the payment**: with `rounding = 0` this is
the close without the allowance. -/
theorem terminalQuote_allowance {received atom pay reference point opposite debt exempt rounding rounding' : ℕ}
    (h : rounding ≤ rounding') :
    (terminalQuote received atom pay reference point opposite debt exempt rounding').2 ≤
        (terminalQuote received atom pay reference point opposite debt exempt rounding).2 ∧
      (terminalQuote received atom pay reference point opposite debt exempt rounding).1 ≤
        (terminalQuote received atom pay reference point opposite debt exempt rounding').1 := by
  unfold terminalQuote
  dsimp only
  have hd : (if opposite = 0 then 500 else discount (debt - opposite - (exempt + rounding')) opposite) ≤
      (if opposite = 0 then 500 else discount (debt - opposite - (exempt + rounding)) opposite) := by
    split
    · exact le_rfl
    · exact discount_mono (by omega)
  exact ⟨hd, terminal_anti hd⟩

end Recovery

end Dusk
