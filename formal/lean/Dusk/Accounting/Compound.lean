import Dusk.Accounting.Revenue
import Mathlib.Algebra.Order.Field.Rat
import Mathlib.Algebra.BigOperators.Group.List.Basic
import Mathlib.Data.Nat.Size
import Mathlib.Tactic.FieldSimp
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.Positivity

/-!
# Compounding a swap fee

A compounded fee stays in the pool. `apply_compounded_tranche_fee` gives it to the owners from
before the swap: each vault takes its part as equity, and junior is paid by a new count of junior
shares, chosen so that a senior share is worth what it was plus its part of the fee.

* `credit_conserved`: the pool gains exactly the fee, in the fee's token.
* `senior_le_after`: the pool after the fee is worth at least what senior owns, so the new count
  covers senior's shares and compounding can't block a swap (`settle_some`).
* `dilute_bounds`: the new count is the exact one to `2^-64` of a share, less what the rounding of
  senior's value adds: two parts in that value, which is kept with up to 64 extra bits.
* `chain_exact`: over any number of swaps the whole shares and the carry add up to those counts, so
  rounding to whole shares moves less than one share in total, in either direction.
-/

namespace Dusk

namespace Compound

/-- Who owns the pool. `base` and `quote` are the shares of the vaults that take part; a frozen vault
counts as an ordinary holder. -/
structure Shares where
  total : ℕ
  junior : ℕ
  base : ℕ
  quote : ℕ

/-- `senior_reserve_shares`. -/
def Shares.senior (s : Shares) : ℕ := s.total - s.junior

/-- Shares outside the vaults, `static_supply`, and senior's part of them, `static_senior`. -/
def Shares.static (s : Shares) : ℕ := s.total - (s.base + s.quote)
def Shares.staticSenior (s : Shares) : ℕ := s.static - s.junior

/-- Ordinary reserves and the vaults' equities at the end of the swap. -/
structure Book where
  base : ℕ
  quote : ℕ
  baseEquity : ℕ
  quoteEquity : ℕ

/-- `apply_compounded_srlp_fee_to_end`. A vault's part of a fee in the other token is exchanged with
the ordinary holders at the end price. `S` is the price scale. -/
def credit (S price : ℕ) (feeIsBase : Bool) (fee seniorFee : ℕ) (s : Shares) (k : Book) : Option Book :=
  let baseFee := seniorFee * s.base / s.senior
  let quoteFee := seniorFee * s.quote / s.senior
  if feeIsBase then
    let gain := quoteFee * price / S
    if gain ≤ k.quote then
      some ⟨k.base + (fee - baseFee), k.quote - gain, k.baseEquity + baseFee, k.quoteEquity + gain⟩
    else none
  else
    let gain := baseFee * S / price
    if gain ≤ k.base then
      some ⟨k.base - gain, k.quote + (fee - quoteFee), k.baseEquity + gain, k.quoteEquity + quoteFee⟩
    else none

/-- Value of the ordinary reserves in the quote token, rounded down. -/
def Book.worth (S price : ℕ) (k : Book) : ℕ := k.base * price / S + k.quote

/-- The fee in the quote token. -/
def feeValue (S price : ℕ) (feeIsBase : Bool) (fee : ℕ) : ℕ := if feeIsBase then fee * price / S else fee

/-- Senior's part of the pool before the fee and of the fee, with `p` extra bits. -/
def seniorValue (p : ℕ) (s : Shares) (before fee : ℕ) : ℕ :=
  before * 2 ^ p * s.staticSenior / s.static + fee * 2 ^ p * s.staticSenior / s.senior

/-- The static supply in units of `2^-64` of a share, rounded down. -/
def exactShares (Q p : ℕ) (s : Shares) (before after fee : ℕ) : ℕ :=
  s.staticSenior * Q * (after * 2 ^ p) / seniorValue p s before fee

/-- Whole shares and the carried fraction. -/
def dilute (Q p : ℕ) (s : Shares) (before after fee carry : ℕ) : ℕ × ℕ :=
  ((exactShares Q p s before after fee + carry) / Q, (exactShares Q p s before after fee + carry) % Q)

/-- `leading_zeros(largest) - 1`, at most 64: the bits a `u128` has to spare. -/
def precision (largest : ℕ) : ℕ := min (127 - Nat.size largest) 64

/-- The new junior shares and the carry, as `apply_compounded_tranche_fee` settles them. -/
def settle (Q S price : ℕ) (feeIsBase : Bool) (fee seniorFee : ℕ) (s : Shares) (carry : ℕ) (k k' : Book) :
    Option (ℕ × ℕ) :=
  if s.staticSenior = 0 ∨ s.junior = 0 ∨ fee = 0 then some (s.static - s.staticSenior, carry)
  else
    let before := k.worth S price
    let after := k'.worth S price
    let value := feeValue S price feeIsBase seniorFee
    let next := dilute Q (precision (max (max before after) value)) s before after value carry
    if s.staticSenior ≤ next.1 then some (next.1 - s.staticSenior, next.2) else none

variable {S price fee seniorFee Q p before after carry : ℕ} {feeIsBase : Bool} {s : Shares} {k k' : Book}

/-- Shares as a market has them: junior and the vaults are parts of the supply that don't overlap. -/
def Shares.Valid (s : Shares) : Prop := s.junior + s.base + s.quote ≤ s.total

theorem Shares.Valid.senior_eq (h : s.Valid) : s.senior = s.staticSenior + s.base + s.quote := by
  unfold Valid at h; unfold senior staticSenior static; omega

theorem Shares.Valid.static_eq (h : s.Valid) : s.static = s.staticSenior + s.junior := by
  unfold Valid at h; unfold staticSenior static; omega

/-! ## Where the fee goes -/

theorem parts_le (h : s.Valid) :
    seniorFee * s.staticSenior ≤
        (seniorFee - (seniorFee * s.base / s.senior + seniorFee * s.quote / s.senior)) * s.senior ∧
      seniorFee * s.base / s.senior + seniorFee * s.quote / s.senior ≤ seniorFee := by
  have h1 := Nat.div_mul_le_self (seniorFee * s.base) s.senior
  have h2 := Nat.div_mul_le_self (seniorFee * s.quote) s.senior
  have hs := h.senior_eq
  rcases Nat.eq_zero_or_pos s.senior with h0 | h0
  · have : s.staticSenior = 0 := by omega
    rw [this, h0]; simp
  generalize seniorFee * s.base / s.senior = b at *
  generalize seniorFee * s.quote / s.senior = q at *
  have h3 : (b + q) * s.senior + seniorFee * s.staticSenior ≤ seniorFee * s.senior := by
    calc (b + q) * s.senior + seniorFee * s.staticSenior
        = b * s.senior + q * s.senior + seniorFee * s.staticSenior := by ring
      _ ≤ seniorFee * s.base + seniorFee * s.quote + seniorFee * s.staticSenior := by omega
      _ = seniorFee * s.senior := by rw [hs]; ring
  constructor
  · rw [Nat.sub_mul]; omega
  · exact Nat.le_of_mul_le_mul_right (by omega) h0

/-- **Compounding adds the fee to the pool and nothing else**: reserves and equities in the fee's token
grow by the fee, those in the other token only change hands. -/
theorem credit_conserved (hs : s.Valid) (hf : seniorFee ≤ fee)
    (h : credit S price feeIsBase fee seniorFee s k = some k') :
    k'.base + k'.baseEquity = k.base + k.baseEquity + (if feeIsBase then fee else 0) ∧
      k'.quote + k'.quoteEquity = k.quote + k.quoteEquity + (if feeIsBase then 0 else fee) := by
  have hle := (parts_le (seniorFee := seniorFee) hs).2
  unfold credit at h
  dsimp only at h
  generalize seniorFee * s.base / s.senior = b at *
  generalize seniorFee * s.quote / s.senior = q at *
  cases feeIsBase
  · simp only [Bool.false_eq_true, ite_false] at h ⊢
    split at h
    · obtain rfl := Option.some.inj h
      dsimp only; omega
    · cases h
  · simp only [ite_true] at h ⊢
    split at h
    · obtain rfl := Option.some.inj h
      dsimp only; omega
    · cases h

/-! ## Senior is covered -/

theorem div_add_div_le {a b d : ℕ} : a / d + b / d ≤ (a + b) / d := by
  rcases Nat.eq_zero_or_pos d with h | h
  · subst h; simp
  · rw [Nat.le_div_iff_mul_le h, Nat.add_mul]
    exact Nat.add_le_add (Nat.div_mul_le_self a d) (Nat.div_mul_le_self b d)

/-- A fee in the quote token raises the ordinary holders' value by at least their part of it. -/
theorem worth_quote (hS : 0 < S) (hs : s.Valid) (hf : seniorFee ≤ fee)
    (h : credit S price false fee seniorFee s k = some k') :
    k.worth S price + (seniorFee - (seniorFee * s.base / s.senior + seniorFee * s.quote / s.senior)) ≤
      k'.worth S price := by
  have hle := (parts_le (seniorFee := seniorFee) hs).2
  unfold credit at h
  dsimp only at h
  generalize seniorFee * s.base / s.senior = b at *
  generalize seniorFee * s.quote / s.senior = q at *
  simp only [Bool.false_eq_true, ite_false] at h
  split at h
  case isFalse => cases h
  case isTrue hg =>
    obtain rfl := Option.some.inj h
    unfold Book.worth
    dsimp only
    -- Handing over `gain` base costs at most `b` of value.
    have h1 : b * S / price * price ≤ b * S := Nat.div_mul_le_self _ _
    have h2 : k.base * price / S ≤ (k.base - b * S / price) * price / S + b := by
      have e : k.base * price = (k.base - b * S / price) * price + b * S / price * price := by
        rw [← Nat.add_mul, Nat.sub_add_cancel hg]
      calc k.base * price / S ≤ ((k.base - b * S / price) * price + b * S) / S := by
            apply Nat.div_le_div_right; omega
        _ = _ := by rw [Nat.add_mul_div_right _ _ hS]
    omega

/-- A fee in the base token does, up to one unit of rounding. -/
theorem worth_base (hs : s.Valid) (hf : seniorFee ≤ fee)
    (h : credit S price true fee seniorFee s k = some k') :
    k.worth S price +
        (seniorFee - (seniorFee * s.base / s.senior + seniorFee * s.quote / s.senior)) * price / S ≤
      k'.worth S price := by
  have hle := (parts_le (seniorFee := seniorFee) hs).2
  unfold credit at h
  dsimp only at h
  generalize seniorFee * s.base / s.senior = b at *
  generalize seniorFee * s.quote / s.senior = q at *
  simp only [ite_true] at h
  split at h
  case isFalse => cases h
  case isTrue hg =>
    obtain rfl := Option.some.inj h
    unfold Book.worth
    dsimp only
    have h1 : k.base * price / S + (seniorFee - (b + q)) * price / S + q * price / S ≤
        (k.base + (fee - b)) * price / S := by
      refine (Nat.add_le_add_right div_add_div_le _).trans (div_add_div_le.trans (Nat.div_le_div_right ?_))
      rw [← Nat.add_mul, ← Nat.add_mul]
      exact Nat.mul_le_mul_right _ (by omega)
    omega

/-- Senior's part of the pool before the fee and of the fee is at most the pool after the fee. With a
fee in the base token junior has to own at least one unit of value, which rounding could take. -/
theorem senior_le_after (hS : 0 < S) (hs : s.Valid) (hf : seniorFee ≤ fee)
    (hj : feeIsBase = true → s.static ≤ k.worth S price * s.junior)
    (h : credit S price feeIsBase fee seniorFee s k = some k') :
    seniorValue p s (k.worth S price) (feeValue S price feeIsBase seniorFee) ≤ k'.worth S price * 2 ^ p := by
  have hpart := (parts_le (seniorFee := seniorFee) hs).1
  have hst := hs.static_eq
  have hP : 0 < 2 ^ p := by positivity
  unfold seniorValue
  cases feeIsBase
  · have hw := worth_quote hS hs hf h
    simp only [feeValue, Bool.false_eq_true, ite_false]
    generalize seniorFee - (seniorFee * s.base / s.senior + seniorFee * s.quote / s.senior) = r at *
    generalize k.worth S price = B at *
    generalize k'.worth S price = A at *
    have h1 : B * 2 ^ p * s.staticSenior / s.static ≤ B * 2 ^ p :=
      Nat.div_le_of_le_mul (by rw [Nat.mul_comm s.static]; exact Nat.mul_le_mul_left _ (by omega))
    have h2 : seniorFee * 2 ^ p * s.staticSenior / s.senior ≤ r * 2 ^ p := by
      apply Nat.div_le_of_le_mul
      calc seniorFee * 2 ^ p * s.staticSenior = seniorFee * s.staticSenior * 2 ^ p := by ring
        _ ≤ r * s.senior * 2 ^ p := Nat.mul_le_mul_right _ hpart
        _ = _ := by ring
    calc _ ≤ B * 2 ^ p + r * 2 ^ p := Nat.add_le_add h1 h2
      _ = (B + r) * 2 ^ p := by ring
      _ ≤ _ := Nat.mul_le_mul_right _ hw
  · have hw := worth_base hs hf h
    have hj' := hj rfl
    simp only [feeValue, ite_true]
    generalize seniorFee - (seniorFee * s.base / s.senior + seniorFee * s.quote / s.senior) = r at *
    generalize k.worth S price = B at *
    generalize k'.worth S price = A at *
    -- Senior leaves at least one unit of the pool to junior.
    rcases Nat.eq_zero_or_pos s.static with h0 | h0
    · have : s.staticSenior = 0 := by omega
      rw [this]; simp
    have h1 : (B * 2 ^ p * s.staticSenior / s.static) + 2 ^ p ≤ B * 2 ^ p := by
      rw [← Nat.add_mul_div_right _ _ h0]
      apply Nat.div_le_of_le_mul
      calc B * 2 ^ p * s.staticSenior + 2 ^ p * s.static
          ≤ B * 2 ^ p * s.staticSenior + 2 ^ p * (B * s.junior) :=
            Nat.add_le_add_left (Nat.mul_le_mul_left _ hj') _
        _ = s.static * (B * 2 ^ p) := by rw [hst]; ring
    have h2 : seniorFee * price / S * 2 ^ p * s.staticSenior / s.senior ≤ r * price / S * 2 ^ p + 2 ^ p := by
      apply Nat.div_le_of_le_mul
      refine Nat.le_of_mul_le_mul_right ?_ hS
      have h3 : seniorFee * price / S * S ≤ seniorFee * price := Nat.div_mul_le_self _ _
      have h4 : r * price ≤ (r * price / S + 1) * S := by
        have := Nat.lt_div_mul_add (a := r * price) hS
        rw [Nat.add_mul, Nat.one_mul]; omega
      calc seniorFee * price / S * 2 ^ p * s.staticSenior * S
          = seniorFee * price / S * S * (2 ^ p * s.staticSenior) := by ring
        _ ≤ seniorFee * price * (2 ^ p * s.staticSenior) := Nat.mul_le_mul_right _ h3
        _ = seniorFee * s.staticSenior * (price * 2 ^ p) := by ring
        _ ≤ r * s.senior * (price * 2 ^ p) := Nat.mul_le_mul_right _ hpart
        _ = r * price * (s.senior * 2 ^ p) := by ring
        _ ≤ (r * price / S + 1) * S * (s.senior * 2 ^ p) := Nat.mul_le_mul_right _ h4
        _ = _ := by ring
    calc _ ≤ B * 2 ^ p * s.staticSenior / s.static + (r * price / S * 2 ^ p + 2 ^ p) := Nat.add_le_add_left h2 _
      _ = (B * 2 ^ p * s.staticSenior / s.static + 2 ^ p) + r * price / S * 2 ^ p := by ring
      _ ≤ B * 2 ^ p + r * price / S * 2 ^ p := Nat.add_le_add_right h1 _
      _ = (B + r * price / S) * 2 ^ p := by ring
      _ ≤ _ := Nat.mul_le_mul_right _ hw

/-- **The new count covers senior's shares**, so what is left for junior is never negative. -/
theorem staticShares_ge (hQ : 0 < Q) (hV : 0 < seniorValue p s before fee)
    (h : seniorValue p s before fee ≤ after * 2 ^ p) : s.staticSenior ≤ (dilute Q p s before after fee carry).1 := by
  unfold dilute
  dsimp only
  rw [Nat.le_div_iff_mul_le hQ]
  refine le_trans ?_ (Nat.le_add_right _ _)
  unfold exactShares
  rw [Nat.le_div_iff_mul_le hV]
  exact Nat.mul_le_mul_left _ h

/-- **Compounding can't block a swap** while senior's and junior's shares are each worth at least one
unit: junior's new count is never negative and nothing is divided by zero. -/
theorem settle_some (hQ : 0 < Q) (hS : 0 < S) (hs : s.Valid) (hf : seniorFee ≤ fee)
    (hsenior : s.static ≤ k.worth S price * s.staticSenior) (hjunior : s.static ≤ k.worth S price * s.junior)
    (h : credit S price feeIsBase fee seniorFee s k = some k') :
    ∃ r, settle Q S price feeIsBase fee seniorFee s carry k k' = some r := by
  unfold settle
  split
  · exact ⟨_, rfl⟩
  · rename_i hne
    simp only [not_or] at hne
    obtain ⟨h1, -, -⟩ := hne
    dsimp only
    generalize precision (max (max (k.worth S price) (k'.worth S price)) (feeValue S price feeIsBase seniorFee)) = p
    have hst : 0 < s.static := by have := hs.static_eq; omega
    have hle := senior_le_after (p := p) hS hs hf (fun _ => hjunior) h
    have hV : 0 < seniorValue p s (k.worth S price) (feeValue S price feeIsBase seniorFee) := by
      unfold seniorValue
      refine Nat.add_pos_left (Nat.div_pos ?_ hst) _
      calc s.static ≤ k.worth S price * s.staticSenior := hsenior
        _ ≤ k.worth S price * s.staticSenior * 2 ^ p := Nat.le_mul_of_pos_right _ (by positivity)
        _ = _ := by ring
    rw [ite_eq_left (staticShares_ge hQ hV hle)]
    exact ⟨_, rfl⟩

/-! ## The rounding of the count -/

/-- The static supply at which a share is worth what a senior share was before the fee, plus its part
of the fee. -/
def fairSupply (s : Shares) (before after fee : ℕ) : ℚ := after / (before / s.static + fee / s.senior)

/-- Senior's value is at most two units low. -/
theorem seniorValue_bounds (hst : 0 < s.static) (hsn : 0 < s.senior) :
    (seniorValue p s before fee : ℚ) ≤ 2 ^ p * (s.staticSenior * (before / s.static + fee / s.senior)) ∧
      2 ^ p * (s.staticSenior * ((before : ℚ) / s.static + fee / s.senior)) < seniorValue p s before fee + 2 := by
  have hst' : (0 : ℚ) < s.static := by exact_mod_cast hst
  have hsn' : (0 : ℚ) < s.senior := by exact_mod_cast hsn
  have key : ∀ a d : ℕ, 0 < d → ((a / d : ℕ) : ℚ) ≤ a / d ∧ (a : ℚ) / d < (a / d : ℕ) + 1 := by
    intro a d hd
    have hd' : (0 : ℚ) < d := by exact_mod_cast hd
    refine ⟨Nat.cast_div_le, ?_⟩
    rw [div_lt_iff₀ hd']
    have := Nat.lt_div_mul_add (a := a) hd
    have h : (a : ℚ) < (a / d : ℕ) * d + d := by exact_mod_cast this
    linarith
  obtain ⟨a1, a2⟩ := key (before * 2 ^ p * s.staticSenior) s.static hst
  obtain ⟨b1, b2⟩ := key (fee * 2 ^ p * s.staticSenior) s.senior hsn
  have e : (2 : ℚ) ^ p * (s.staticSenior * ((before : ℚ) / s.static + fee / s.senior)) =
      ((before * 2 ^ p * s.staticSenior : ℕ) : ℚ) / s.static + ((fee * 2 ^ p * s.staticSenior : ℕ) : ℚ) / s.senior := by
    push_cast; ring
  rw [e]
  unfold seniorValue
  rw [Nat.cast_add]
  constructor <;> linarith

/-- The count with its fraction is the fair one: at most one unit of `1 / Q` low, and high by at most
two parts in senior's value. -/
theorem exactShares_bounds (hQ : 0 < Q) (hst : 0 < s.static) (hsn : 0 < s.senior)
    (hV : 0 < seniorValue p s before fee) :
    fairSupply s before after fee * Q < exactShares Q p s before after fee + 1 ∧
      (exactShares Q p s before after fee : ℚ) ≤
        fairSupply s before after fee * Q * (1 + 2 / seniorValue p s before fee) := by
  obtain ⟨v1, v2⟩ := seniorValue_bounds (p := p) (before := before) (fee := fee) hst hsn
  have hV' : (0 : ℚ) < seniorValue p s before fee := by exact_mod_cast hV
  have hQ' : (0 : ℚ) < Q := by exact_mod_cast hQ
  have hP : (0 : ℚ) < 2 ^ p := by positivity
  have h1 : ((s.staticSenior * Q * (after * 2 ^ p) : ℕ) : ℚ) <
      ((exactShares Q p s before after fee * seniorValue p s before fee + seniorValue p s before fee : ℕ) : ℚ) := by
    exact_mod_cast Nat.lt_div_mul_add hV
  have h2 : ((exactShares Q p s before after fee * seniorValue p s before fee : ℕ) : ℚ) ≤
      ((s.staticSenior * Q * (after * 2 ^ p) : ℕ) : ℚ) := by
    exact_mod_cast Nat.div_mul_le_self _ _
  unfold fairSupply
  generalize exactShares Q p s before after fee = E at *
  generalize seniorValue p s before fee = V at *
  generalize (before : ℚ) / s.static + (fee : ℚ) / s.senior = r at *
  push_cast at h1 h2
  have hss0 : (0 : ℚ) ≤ s.staticSenior := Nat.cast_nonneg _
  have hprod : 0 < (s.staticSenior : ℚ) * r := by
    have : 0 < 2 ^ p * ((s.staticSenior : ℚ) * r) := lt_of_lt_of_le hV' v1
    exact (mul_pos_iff_of_pos_left hP).1 this
  have hss : (0 : ℚ) < s.staticSenior := lt_of_le_of_ne hss0 (by rintro h; rw [← h] at hprod; simp at hprod)
  have hr : 0 < r := (mul_pos_iff_of_pos_left hss).1 hprod
  have hA0 : (0 : ℚ) ≤ after := Nat.cast_nonneg _
  constructor
  · rw [div_mul_eq_mul_div, div_lt_iff₀ hr]
    -- `A Q ss 2^p < (E + 1) V <= (E + 1) 2^p ss r`.
    have h3 : (after : ℚ) * Q * (s.staticSenior * 2 ^ p) < (E + 1) * r * (s.staticSenior * 2 ^ p) := by
      have h4 : ((E : ℚ) + 1) * V ≤ (E + 1) * (2 ^ p * (s.staticSenior * r)) :=
        mul_le_mul_of_nonneg_left v1 (by positivity)
      linarith
    exact lt_of_mul_lt_mul_right h3 (by positivity)
  · have e : (after : ℚ) / r * Q * (1 + 2 / V) = after * Q * (V + 2) / (r * V) := by
      field_simp
    rw [e, le_div_iff₀ (by positivity)]
    have h3 : (E : ℚ) * (r * V) * (s.staticSenior * 2 ^ p) ≤ after * Q * (V + 2) * (s.staticSenior * 2 ^ p) := by
      calc (E : ℚ) * (r * V) * (s.staticSenior * 2 ^ p) = E * V * (2 ^ p * (s.staticSenior * r)) := by ring
        _ ≤ s.staticSenior * Q * (after * 2 ^ p) * (V + 2) :=
          mul_le_mul h2 v2.le (by positivity) (by positivity)
        _ = _ := by ring
    exact le_of_mul_le_mul_right h3 (by positivity)

/-- **One compounding**: shares and carry together change by the fair count, to `1 / Q` of a share and two
parts in senior's value. -/
theorem dilute_bounds (hQ : 0 < Q) (hst : 0 < s.static) (hsn : 0 < s.senior)
    (hV : 0 < seniorValue p s before fee) :
    let r := dilute Q p s before after fee carry
    r.2 < Q ∧ fairSupply s before after fee + carry / Q - 1 / Q < r.1 + r.2 / Q ∧
      (r.1 : ℚ) + r.2 / Q ≤ fairSupply s before after fee * (1 + 2 / seniorValue p s before fee) + carry / Q := by
  dsimp only
  have hQ' : (0 : ℚ) < Q := by exact_mod_cast hQ
  obtain ⟨h1, h2⟩ := exactShares_bounds (after := after) hQ hst hsn hV
  have e : ((dilute Q p s before after fee carry).1 : ℚ) + (dilute Q p s before after fee carry).2 / Q =
      (exactShares Q p s before after fee + carry) / Q := by
    unfold dilute
    dsimp only
    have h3 : ((exactShares Q p s before after fee + carry : ℕ) : ℚ) =
        ((Q * ((exactShares Q p s before after fee + carry) / Q) +
          (exactShares Q p s before after fee + carry) % Q : ℕ) : ℚ) := by rw [Nat.div_add_mod]
    push_cast at h3
    rw [h3]; field_simp
  refine ⟨Nat.mod_lt _ hQ, ?_, ?_⟩
  · rw [e, lt_div_iff₀ hQ', sub_mul, add_mul, div_mul_cancel₀ _ hQ'.ne', div_mul_cancel₀ _ hQ'.ne']
    linarith
  · rw [e, div_le_iff₀ hQ', add_mul, div_mul_cancel₀ _ hQ'.ne']
    have : fairSupply s before after fee * (1 + 2 / seniorValue p s before fee) * Q =
        fairSupply s before after fee * Q * (1 + 2 / seniorValue p s before fee) := by ring
    linarith

/-- The extra bits: 64 of them, or as many as leave the largest value with 127. -/
theorem precision_spec {largest : ℕ} (h : 0 < largest) (h' : largest < 2 ^ 127) :
    largest * 2 ^ precision largest < 2 ^ 127 ∧
      (precision largest = 64 ∨ 2 ^ 126 ≤ largest * 2 ^ precision largest) := by
  have h1 : largest < 2 ^ Nat.size largest := Nat.lt_size_self largest
  have h2 : Nat.size largest ≤ 127 := Nat.size_le.2 h'
  have h3 : 0 < Nat.size largest := Nat.size_pos.2 h
  have h4 : 2 ^ (Nat.size largest - 1) ≤ largest := Nat.lt_size.1 (by omega)
  unfold precision
  generalize Nat.size largest = n at *
  constructor
  · calc largest * 2 ^ min (127 - n) 64 < 2 ^ n * 2 ^ min (127 - n) 64 :=
        Nat.mul_lt_mul_of_pos_right h1 (by positivity)
      _ = 2 ^ (n + min (127 - n) 64) := (pow_add _ _ _).symm
      _ ≤ 2 ^ 127 := Nat.pow_le_pow_right (by norm_num) (by omega)
  · rcases Nat.lt_or_ge (127 - n) 64 with h5 | h5
    · right
      rw [Nat.min_eq_left h5.le]
      calc 2 ^ 126 = 2 ^ (n - 1) * 2 ^ (127 - n) := by rw [← pow_add]; congr 1; omega
        _ ≤ _ := Nat.mul_le_mul_right _ h4
    · left; exact Nat.min_eq_right h5

/-! ## Many swaps -/

/-- What one compounding depends on. Shares and value may change in any way in between. -/
structure Step where
  p : ℕ
  s : Shares
  before : ℕ
  after : ℕ
  fee : ℕ

def Step.exact (Q : ℕ) (x : Step) : ℕ := exactShares Q x.p x.s x.before x.after x.fee

/-- The counts of a series of compoundings, and the carry it ends with. -/
def run (Q : ℕ) : ℕ → List Step → List ℕ × ℕ
  | carry, [] => ([], carry)
  | carry, x :: xs =>
    let r := dilute Q x.p x.s x.before x.after x.fee carry
    (r.1 :: (run Q r.2 xs).1, (run Q r.2 xs).2)

/-- **Nothing is lost between swaps**: whole shares and carry add up to the exact counts. -/
theorem chain_exact (hQ : 0 < Q) : ∀ (xs : List Step) (carry : ℕ), carry < Q →
    Q * (run Q carry xs).1.sum + (run Q carry xs).2 = (xs.map (Step.exact Q)).sum + carry ∧ (run Q carry xs).2 < Q := by
  intro xs
  induction xs with
  | nil => intro carry h; simp [run, h]
  | cons x xs ih =>
    intro carry _
    have hlt : (dilute Q x.p x.s x.before x.after x.fee carry).2 < Q := Nat.mod_lt _ hQ
    obtain ⟨h1, h2⟩ := ih _ hlt
    have h3 : Q * (dilute Q x.p x.s x.before x.after x.fee carry).1 +
        (dilute Q x.p x.s x.before x.after x.fee carry).2 = x.exact Q + carry := Nat.div_add_mod _ _
    unfold run
    dsimp only
    rw [List.sum_cons, List.map_cons, List.sum_cons, Nat.mul_add]
    exact ⟨by omega, h2⟩

/-- **Rounding to whole shares moves less than one share, however many swaps there are.** Neither a bare
floor nor a ceiling would have this: each could cost a share per swap. -/
theorem chain_near (hQ : 0 < Q) {xs : List Step} (h : carry < Q) :
    Q * (run Q carry xs).1.sum < (xs.map (Step.exact Q)).sum + Q ∧
      (xs.map (Step.exact Q)).sum < Q * (run Q carry xs).1.sum + Q := by
  obtain ⟨h1, h2⟩ := chain_exact hQ xs carry h
  omega

end Compound

end Dusk
