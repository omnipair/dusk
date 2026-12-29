import Dusk.Arithmetic.MulDiv
import Mathlib.Tactic.Ring
import Mathlib.Tactic.Linarith

/-!
# The accrued-interest ledger

`transitions/interest_ledger.rs`. The first half proves the integer splits, the
second that every ledger transition leaves LP principal (`curve_reserve`) where
it was, except for the loss a write-off reports.
-/

namespace Dusk

namespace Interest

/-! ## Splits -/

/-- `split_with_fraction`. -/
def split (amount num den fraction : ℕ) : ℕ × ℕ :=
  let fractional := amount * num % den * 2 ^ 64 / den + fraction
  (amount * num / den + fractional / 2 ^ 64, fractional % 2 ^ 64)

/-- The whole part and the carry are the exact share, floored at `2⁻⁶⁴` of a unit.
The floor does not depend on earlier denominators, so changing the ratio between
splits loses nothing more. -/
theorem split_exact {amount num den fraction : ℕ} (hd : 0 < den) :
    let r := split amount num den fraction
    r.1 * 2 ^ 64 + r.2 = amount * num * 2 ^ 64 / den + fraction := by
  intro r
  simp only [r, split]
  have h1 := Nat.div_add_mod (amount * num) den
  have h2 : amount * num * 2 ^ 64 / den =
      amount * num / den * 2 ^ 64 + amount * num % den * 2 ^ 64 / den := by
    conv_lhs => rw [← h1]
    rw [add_mul, mul_assoc, Nat.mul_add_div hd]
  rw [h2]
  have h3 := Nat.div_add_mod (amount * num % den * 2 ^ 64 / den + fraction) (2 ^ 64)
  rw [add_mul, mul_comm (_ / 2 ^ 64) (2 ^ 64), Nat.add_assoc, h3, Nat.add_assoc]

theorem split_fraction_lt {amount num den fraction : ℕ} :
    (split amount num den fraction).2 < 2 ^ 64 := Nat.mod_lt _ (by positivity)

/-- A split never exceeds its source, so the remainder of the source is never negative. -/
theorem split_le {amount num den fraction : ℕ} (hd : 0 < den) (hn : num ≤ den)
    (hf : fraction < 2 ^ 64) : (split amount num den fraction).1 ≤ amount := by
  have h1 : (split amount num den fraction).1 * 2 ^ 64 + (split amount num den fraction).2 =
      amount * num * 2 ^ 64 / den + fraction := split_exact hd
  have h2 : amount * num * 2 ^ 64 / den ≤ amount * 2 ^ 64 := by
    apply Nat.div_le_of_le_mul
    calc amount * num * 2 ^ 64 = num * (amount * 2 ^ 64) := by ring
      _ ≤ den * (amount * 2 ^ 64) := Nat.mul_le_mul_right _ hn
  have h3 : (split amount num den fraction).1 * 2 ^ 64 < (amount + 1) * 2 ^ 64 := by
    rw [add_mul, one_mul]
    generalize 2 ^ 64 = Q at *
    omega
  exact Nat.lt_succ_iff.1 (Nat.lt_of_mul_lt_mul_right h3)

/-- The shift in the fractional part cannot drop bits for a `u64` denominator. -/
theorem split_fits {amount num den : ℕ} (hd : 0 < den) (hd' : den < 2 ^ 64) :
    amount * num % den * 2 ^ 64 < 2 ^ 128 := by
  calc amount * num % den * 2 ^ 64 < den * 2 ^ 64 :=
        Nat.mul_lt_mul_of_pos_right (Nat.mod_lt _ hd) (by positivity)
    _ ≤ 2 ^ 64 * 2 ^ 64 := Nat.mul_le_mul_right _ hd'.le
    _ = 2 ^ 128 := by norm_num

/-! ## The protocol share of a settlement -/

/-- `InterestLedger::protocol_shares`: the shares `(paid, written off)`. -/
def shares (unpaid interest removed paid : ℕ) : ℕ × ℕ :=
  if removed = 0 ∨ interest = 0 then (0, 0)
  else
    let written := cdiv ((removed - paid) * unpaid) interest
    if removed = interest then (unpaid - written, written)
    else
      let share := paid * unpaid / interest
      let pending := unpaid - share
      let lower := pending - (interest - removed)
      (share, min (max ((removed - paid) * unpaid / interest) lower) pending)

section Shares

variable {unpaid interest removed paid : ℕ}

theorem cdiv_mul_le_self {a u i : ℕ} (hi : 0 < i) (hu : u ≤ i) : cdiv (a * u) i ≤ a :=
  (cdiv_le_iff hi).2 (Nat.mul_le_mul_left _ hu)

/-- `ceil (w·u / I) + floor (p·u / I)` leaves at most `I - p - w` when `u ≤ I`. -/
theorem split_leaves {u i p w : ℕ} (hi : 0 < i) (hu : u ≤ i) (h : p + w ≤ i) :
    u + p + w ≤ p * u / i + cdiv (w * u) i + i := by
  have h1 : w * u ≤ cdiv (w * u) i * i := (cdiv_le_iff hi).1 le_rfl
  have h2 := Nat.lt_div_mul_add (a := p * u) hi
  by_contra hc
  push Not at hc
  -- Multiply the failed bound by `i` and compare with the exact shares.
  have h3 : (p * u / i + cdiv (w * u) i + i + 1) * i ≤ (u + p + w) * i := Nat.mul_le_mul_right _ hc
  have h4 : (u + p + w) * i ≤ p * u + w * u + i * i := by
    obtain ⟨v, rfl⟩ := Nat.exists_eq_add_of_le hu
    obtain ⟨r, hr⟩ := Nat.exists_eq_add_of_le h
    have h5 : (p + w) * v ≤ (u + v) * v := by rw [hr]; exact Nat.mul_le_mul_right _ (Nat.le_add_right _ _)
    nlinarith
  nlinarith

/-- What `settle` relies on: neither share exceeds its source, both fit in the unpaid
bucket, and the bucket stays within the interest still outstanding. -/
theorem shares_spec (hu : unpaid ≤ interest) (hr : removed ≤ interest) (hp : paid ≤ removed) :
    let r := shares unpaid interest removed paid
    r.1 ≤ paid ∧ r.2 ≤ removed - paid ∧ r.1 + r.2 ≤ unpaid ∧
      unpaid - (r.1 + r.2) ≤ interest - removed := by
  intro r
  simp only [r, shares]
  split
  · rename_i h
    refine ⟨Nat.zero_le _, Nat.zero_le _, Nat.zero_le _, ?_⟩
    dsimp only
    omega
  rename_i h0
  rw [not_or] at h0
  have hi : 0 < interest := Nat.pos_of_ne_zero h0.2
  have hw : cdiv ((removed - paid) * unpaid) interest ≤ removed - paid := cdiv_mul_le_self hi hu
  split
  · rename_i he
    subst he
    have hwu : cdiv ((removed - paid) * unpaid) removed ≤ unpaid := by
      rw [cdiv_le_iff hi, mul_comm]
      exact Nat.mul_le_mul_left _ (Nat.sub_le _ _)
    have hleave := split_leaves hi hu (p := 0) (w := removed - paid) (by omega)
    rw [Nat.zero_mul, Nat.zero_div] at hleave
    dsimp only
    omega
  · have hs : paid * unpaid / interest ≤ paid :=
      Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right _ hu)
    have hsu : paid * unpaid / interest ≤ unpaid :=
      Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ (hp.trans hr))
    have hleave := split_leaves hi hu (p := paid) (w := removed - paid) (by omega)
    have hf : (removed - paid) * unpaid / interest ≤ removed - paid :=
      Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right _ hu)
    dsimp only
    omega

/-- The guard adds at most one unit to the partial floor. It chooses the
least write-off at or above the floor that leaves enough interest to cover
the protocol claim, keeping the cash payment rounded down. -/
theorem partial_minimal (hu : unpaid ≤ interest) (hr : removed < interest)
    (hp : paid ≤ removed) (hpos : 0 < removed) :
    let floor := (removed - paid) * unpaid / interest
    let write := (shares unpaid interest removed paid).2
    floor ≤ write ∧ write ≤ floor + 1 ∧
      ∀ other, floor ≤ other → unpaid - (paid * unpaid / interest + other) ≤ interest - removed → write ≤ other := by
  have hi : 0 < interest := hpos.trans hr
  have hsum : paid * unpaid / interest + (removed - paid) * unpaid / interest ≤ unpaid := by
    apply Nat.le_of_mul_le_mul_right _ hi
    rw [Nat.add_mul]
    refine (Nat.add_le_add (Nat.div_mul_le_self _ _) (Nat.div_mul_le_self _ _)).trans ?_
    rw [← Nat.add_mul, Nat.add_sub_of_le hp, Nat.mul_comm unpaid]
    exact Nat.mul_le_mul_right _ hr.le
  have hleave := split_leaves hi hu (p := paid) (w := removed - paid) (by omega)
  dsimp only [shares]
  rw [ite_eq_right (by omega), ite_eq_right hr.ne]
  dsimp only
  unfold cdiv at hleave
  refine ⟨by omega, ?_, ?_⟩
  · refine le_trans (min_le_left _ _) (max_le (Nat.le_succ _) ?_)
    rw [Nat.sub_le_iff_le_add, Nat.sub_le_iff_le_add]
    split at hleave <;> omega
  · intro other hfloor hcover
    omega

/-- When every outstanding unit leaves, the protocol bucket empties exactly. -/
theorem shares_drain (hi : 0 < interest) :
    let r := shares unpaid interest interest paid
    r.1 + r.2 = unpaid := by
  intro r
  simp only [r, shares]
  rw [ite_eq_right (by omega), ite_eq_left trivial]
  have : cdiv ((interest - paid) * unpaid) interest ≤ unpaid := by
    rw [cdiv_le_iff hi, mul_comm]
    exact Nat.mul_le_mul_left _ (Nat.sub_le _ _)
  dsimp only
  omega

/-- `protocol_share_bound`: `ceil (paid · Pu / I)` still bounds the protocol share of a
payment after another payment was settled first. -/
theorem share_bound {first later : ℕ} (hi : 0 < interest) (hl : later ≤ interest - first)
    (hf : first < interest) :
    later * (unpaid - first * unpaid / interest) / (interest - first) ≤ cdiv (later * unpaid) interest := by
  obtain ⟨rest, hrest⟩ : ∃ rest, interest = first + rest := ⟨_, (Nat.add_sub_cancel' hf.le).symm⟩
  have hr0 : 0 < rest := by omega
  have hsub : interest - first = rest := by omega
  rw [hsub] at hl ⊢
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hr0]
  have h1 : later * unpaid ≤ cdiv (later * unpaid) interest * interest := (cdiv_le_iff hi).1 le_rfl
  have h2 := Nat.lt_div_mul_add (a := first * unpaid) hi
  have hle : first * unpaid / interest ≤ unpaid :=
    Nat.div_le_of_le_mul (Nat.mul_le_mul_right _ hf.le)
  obtain ⟨left, hleft⟩ : ∃ left, unpaid = first * unpaid / interest + left :=
    ⟨_, (Nat.add_sub_cancel' hle).symm⟩
  have hls : unpaid - first * unpaid / interest = left := by omega
  rw [hls]
  generalize cdiv (later * unpaid) interest = c at *
  generalize first * unpaid / interest = s at *
  -- `I · left ≤ rest · u + (I - 1)`.
  have h3 : interest * left < rest * unpaid + interest := by
    have : interest * unpaid = interest * s + interest * left := by rw [← Nat.mul_add, ← hleft]
    have h4 : interest * unpaid = first * unpaid + rest * unpaid := by rw [hrest]; ring
    nlinarith
  apply Nat.lt_of_mul_lt_mul_left (a := interest)
  rcases Nat.eq_zero_or_pos later with h0 | hpos
  · subst h0
    rw [Nat.zero_mul, Nat.mul_zero]
    exact Nat.mul_pos hi (Nat.mul_pos (Nat.succ_pos _) hr0)
  · calc interest * (later * left) = later * (interest * left) := by ring
      _ < later * (rest * unpaid + interest) := Nat.mul_lt_mul_of_pos_left h3 hpos
      _ = rest * (later * unpaid) + later * interest := by ring
      _ ≤ rest * (c * interest) + rest * interest :=
          Nat.add_le_add (Nat.mul_le_mul_left _ h1) (Nat.mul_le_mul_right _ hl)
      _ = interest * (c.succ * rest) := by rw [Nat.succ_eq_add_one]; ring

end Shares

/-! ## Ledger transitions -/

/-- One asset's reserve and ledger. `publicDue` and `funding` are the two recognized
interest sources, `unpaid` the protocol's part of them, `pending` protocol cash already
set aside. -/
structure Side where
  live : ℤ
  cash : ℤ
  publicDue : ℤ
  funding : ℤ
  credited : ℤ
  unpaid : ℤ
  deficit : ℤ
  pending : ℤ

namespace Side

variable (s : Side)

/-- `curve_reserve` before the clamp at zero: LP principal. -/
def curve : ℤ := s.live + s.funding + s.deficit - s.credited - s.unpaid

/-- Outstanding interest. -/
def interest : ℤ := s.publicDue + s.funding

/-- Principal owed to the pool: the live reserve that is neither cash nor interest. -/
def principal : ℤ := s.live - s.cash - s.publicDue

/-- `C + D + I + Δ = P + Q + Pu`. -/
theorem identity :
    s.cash + s.principal + s.interest + s.deficit = s.curve + s.credited + s.unpaid := by
  unfold principal interest curve; ring

/-- Interest accrued on public debt, `protocol` of it credited to the protocol. -/
def creditPublic (gross protocol : ℤ) : Side :=
  { s with
    live := s.live + gross, publicDue := s.publicDue + gross,
    credited := s.credited + (gross - protocol), unpaid := s.unpaid + protocol }

/-- Interest accrued on hLP funding debt. -/
def creditFunding (gross protocol : ℤ) : Side :=
  { s with
    funding := s.funding + gross,
    credited := s.credited + (gross - protocol), unpaid := s.unpaid + protocol }

/-- `settle_public_debt`: a public debt reduction of `removedDebt`, `cashIn` of it paid.
`removed` interest leaves with protocol shares `share` and `written`. -/
def settlePublic (cashIn removedDebt removed share written : ℤ) : Side :=
  { s with
    live := s.live + cashIn - removedDebt - share, cash := s.cash + cashIn - share,
    publicDue := s.publicDue - removed, unpaid := s.unpaid - share - written,
    pending := s.pending + share }

/-- `settle_funding_interest`: `paid` cash arrives, `removed` interest leaves. Of the
protocol's `share`, cash pays `taken`: all of it, except under `IfCashAllows`. -/
def settleFunding (paid removed share written taken : ℤ) : Side :=
  { s with
    live := s.live + paid - taken, cash := s.cash + paid - taken,
    funding := s.funding - removed, unpaid := s.unpaid - share - written,
    pending := s.pending + taken }

/-- `net_vault_funding`: a vault's credit pays its own funding interest. -/
def net (netted share : ℤ) : Side :=
  { s with
    live := s.live - share, cash := s.cash - share, funding := s.funding - netted,
    credited := s.credited - netted, unpaid := s.unpaid - share, pending := s.pending + share }

/-- `pay_interest`: a holder's claim paid from cash. -/
def claim (paid : ℤ) : Side :=
  { s with live := s.live - paid, cash := s.cash - paid, credited := s.credited - paid }

/-- `absorb_funded_credit_loss` records the part of a loss that LP capital cannot cover. -/
def recordDeficit : Side := { s with deficit := s.deficit + max 0 (-s.curve) }

/-! ### LP principal -/

theorem creditPublic_curve (gross protocol : ℤ) :
    (s.creditPublic gross protocol).curve = s.curve ∧
      (s.creditPublic gross protocol).principal = s.principal := by
  constructor <;> simp only [creditPublic, curve, principal] <;> ring

theorem creditFunding_curve (gross protocol : ℤ) :
    (s.creditFunding gross protocol).curve = s.curve ∧
      (s.creditFunding gross protocol).principal = s.principal := by
  constructor
  · simp only [creditFunding, curve]; ring
  · simp only [creditFunding, principal]

/-- A public settlement lowers LP principal by exactly the reported loss: the debt not
covered by cash, less the protocol's own written-off share. -/
theorem settlePublic_curve (cashIn removedDebt removed share written : ℤ) :
    (s.settlePublic cashIn removedDebt removed share written).curve =
      s.curve - (removedDebt - cashIn - written) := by
  simp only [settlePublic, curve]; ring

/-- A fully paid repayment leaves LP principal unchanged. -/
theorem settlePublic_paid (paid removed share : ℤ) :
    (s.settlePublic paid paid removed share 0).curve = s.curve := by
  rw [settlePublic_curve]; ring

/-- What cash cannot pay of the protocol's share stays in LP principal. -/
theorem settleFunding_curve (paid removed share written taken : ℤ) :
    (s.settleFunding paid removed share written taken).curve =
      s.curve - (removed - paid - written) + (share - taken) := by
  simp only [settleFunding, curve]; ring

theorem net_curve (netted share : ℤ) :
    (s.net netted share).curve = s.curve ∧ (s.net netted share).principal = s.principal := by
  constructor <;> simp only [net, curve, principal] <;> ring

theorem claim_curve (paid : ℤ) :
    (s.claim paid).curve = s.curve ∧ (s.claim paid).principal = s.principal := by
  constructor <;> simp only [claim, curve, principal] <;> ring

/-- After recording, LP principal is the old value floored at zero, so the identity holds
with the clamped `curve_reserve`. -/
theorem recordDeficit_curve : s.recordDeficit.curve = max 0 s.curve := by
  simp only [recordDeficit, curve]
  rcases le_total 0 (s.live + s.funding + s.deficit - s.credited - s.unpaid) with h | h
  · rw [max_eq_left (by linarith), max_eq_right h]; ring
  · rw [max_eq_right (by linarith), max_eq_left h]; ring

/-! ### The protocol's bucket stays inside outstanding interest -/

/-- `0 ≤ Pu ≤ I`, asserted at the end of every instruction. -/
def Ordered : Prop := 0 ≤ s.unpaid ∧ s.unpaid ≤ s.interest

theorem Ordered.creditPublic {s : Side} (h : s.Ordered) {gross protocol : ℤ}
    (h0 : 0 ≤ protocol) (h1 : protocol ≤ gross) : (s.creditPublic gross protocol).Ordered := by
  simp only [Ordered, Side.creditPublic, interest] at *; constructor <;> linarith [h.1, h.2]

theorem Ordered.creditFunding {s : Side} (h : s.Ordered) {gross protocol : ℤ}
    (h0 : 0 ≤ protocol) (h1 : protocol ≤ gross) : (s.creditFunding gross protocol).Ordered := by
  simp only [Ordered, Side.creditFunding, interest] at *; constructor <;> linarith [h.1, h.2]

/-- Settling with the shares the program computes keeps the order, for either source. -/
theorem Ordered.settle {unpaid interest removed paid : ℕ} (hu : unpaid ≤ interest)
    (hr : removed ≤ interest) (hp : paid ≤ removed) :
    let r := shares unpaid interest removed paid
    (0 : ℤ) ≤ unpaid - r.1 - r.2 ∧ (unpaid : ℤ) - r.1 - r.2 ≤ interest - removed := by
  intro r
  have h := shares_spec hu hr hp
  dsimp only at h
  simp only [r]
  omega

end Side

/-! ## Netting -/

/-- `net_vault_funding`: the funding interest a public credit cancels, the protocol's share
of it, and the debt shares the vault keeps. Without debt or without cash for the share
nothing changes. -/
def netFunding (N shares principal index credit funding unpaid interest cash : ℕ) : ℕ × ℕ × ℕ :=
  let owed := min credit funding
  let debt := shares * index / N
  let kept := cdiv (max (debt - owed) principal * N) index
  let netted := debt - kept * index / N
  let share := netted * unpaid / interest
  if owed = 0 ∨ shares ≤ kept ∨ netted = 0 ∨ owed < netted ∨ cash < share then (0, 0, shares)
  else (netted, share, kept)

/-- The share burn of `net_vault_funding` never cancels more funding than the credit
allows: the smallest share count still covering `target` leaves at least `target`. -/
theorem net_within {N shares index target : ℕ} (hN : 0 < N) (hi : 0 < index) :
    let remaining := cdiv (target * N) index
    shares * index / N - remaining * index / N ≤ shares * index / N - target := by
  intro remaining
  apply Nat.sub_le_sub_left
  rw [Nat.le_div_iff_mul_le hN]
  exact (cdiv_le_iff hi).1 le_rfl

/-! ## The protocol's index -/

/-- The step of `protocol_borrow_index_q64` and `protocol_index_fraction_q64` in
`accrue_side`, for an index growth `d`, a markup `m`, `den = (10000 + m) · NAD` and `Q = 2^64`. -/
def protocolStep (Q den d m index fraction : ℕ) : ℕ × ℕ :=
  let f := d * (m * Q) % den * Q / den + fraction
  (index + d * (m * Q) / den + f / Q, f % Q)

/-- **The protocol index adds exactly `⌊d · m · Q² / den⌋` units of `1 / Q²`** and carries
the rest. No step loses a whole unit. -/
theorem protocolStep_exact {Q den d m index fraction : ℕ} (hden : 0 < den) :
    let next := protocolStep Q den d m index fraction
    next.1 * Q + next.2 = index * Q + fraction + d * m * Q * Q / den := by
  intro next
  simp only [next, protocolStep]
  have h1 := Nat.div_add_mod (d * (m * Q)) den
  have h2 : d * m * Q * Q / den = d * (m * Q) / den * Q + d * (m * Q) % den * Q / den := by
    calc d * m * Q * Q / den = d * (m * Q) * Q / den := by ring_nf
      _ = (den * (d * (m * Q) / den) + d * (m * Q) % den) * Q / den := by rw [h1]
      _ = (den * (d * (m * Q) / den * Q) + d * (m * Q) % den * Q) / den := by ring_nf
      _ = _ := by rw [Nat.mul_add_div hden]
  rw [h2]
  generalize d * (m * Q) / den = a
  generalize d * (m * Q) % den * Q / den = b
  have h3 := Nat.div_add_mod (b + fraction) Q
  calc (index + a + (b + fraction) / Q) * Q + (b + fraction) % Q
      = index * Q + a * Q + (Q * ((b + fraction) / Q) + (b + fraction) % Q) := by ring
    _ = _ := by rw [h3]; ring

/-- Every intermediate of the step fits its word. -/
theorem protocolStep_fits {den d m fraction : ℕ} (hm : m ≤ 10000)
    (hden : den = (10000 + m) * 10 ^ 9) (hf : fraction < 2 ^ 64) :
    m * 2 ^ 64 < 2 ^ 128 ∧ d * (m * 2 ^ 64) % den * 2 ^ 64 < 2 ^ 128 ∧
      d * (m * 2 ^ 64) % den * 2 ^ 64 / den + fraction < 2 ^ 65 := by
  have hd0 : 0 < den := by omega
  have hd1 : den ≤ 2 ^ 45 := by
    have : (2 : ℕ) ^ 45 = 35184372088832 := by norm_num
    omega
  have hr := Nat.mod_lt (d * (m * 2 ^ 64)) hd0
  generalize d * (m * 2 ^ 64) % den = r at *
  refine ⟨?_, ?_, ?_⟩
  · calc m * 2 ^ 64 ≤ 10000 * 2 ^ 64 := Nat.mul_le_mul_right _ hm
      _ < 2 ^ 128 := by norm_num
  · calc r * 2 ^ 64 < 2 ^ 45 * 2 ^ 64 := Nat.mul_lt_mul_of_pos_right (lt_of_lt_of_le hr hd1) (by norm_num)
      _ < 2 ^ 128 := by norm_num
  · have h1 : r * 2 ^ 64 / den < 2 ^ 64 := by
      rw [Nat.div_lt_iff_lt_mul hd0, mul_comm]; exact Nat.mul_lt_mul_of_pos_left hr (by norm_num)
    calc r * 2 ^ 64 / den + fraction < 2 ^ 64 + 2 ^ 64 := Nat.add_lt_add h1 hf
      _ = 2 ^ 65 := by norm_num

/-- Summed over any number of accruals the protocol index is at most the exact share of
the index growth, and short of it by less than one unit of `1 / Q²` per accrual. -/
theorem protocolIndex_sum {den c : ℕ} (hden : 0 < den) (steps : List ℕ) :
    (steps.map fun d => d * c / den).sum ≤ steps.sum * c / den ∧
      steps.sum * c / den ≤ (steps.map fun d => d * c / den).sum + steps.length := by
  induction steps with
  | nil => simp
  | cons d steps ih =>
    simp only [List.map_cons, List.sum_cons, List.length_cons, add_mul]
    have h1 : d * c / den + steps.sum * c / den ≤ (d * c + steps.sum * c) / den := Nat.div_add_div_le_add_div
    have h2 : (d * c + steps.sum * c) / den ≤ d * c / den + steps.sum * c / den + 1 := by
      rw [Nat.add_div hden]; split <;> omega
    omega

end Interest

end Dusk
