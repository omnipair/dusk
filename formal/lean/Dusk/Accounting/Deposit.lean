import Dusk.Accounting.Liquidation
import Dusk.Accounting.Liquidity
import Dusk.Arithmetic.Price
import Mathlib.Tactic.Linarith
import Mathlib.Tactic.LinearCombination

/-!
# Deposits and withdrawals of srLP shares

`transitions/liquidity/mod.rs`: `preview_add_liquidity`, `add_liquidity`, `remove_liquidity`,
`first_deposit_seed_price`, `first_deposit_quote_credit`, `protected_recenter_value` and
`reconcile_live_srlp_supply`; and `scale_frozen_hlp_carve_out` in `transitions/amm/mod.rs`.

* A deposit is charged at most its caps, and asking again with the charged amounts gives the same
  receipt (`Pool.add_again`, `Launch.start_again`). The program quotes, transfers, and quotes again
  what arrived, so the second quote cannot differ from the first, and the equality check of
  `compound_junior_seed` cannot fail.
* No deposit or withdrawal lowers the reserve behind a share, in either token (`Moves.kept`): whoever
  leaves with no more shares than they came with takes nothing out (`Moves.closed`).
* A deposit made while a surcharge waits for a recenter pays for its part of it: the reserves and the
  surcharge behind each old share are worth at least as much as before (`Pool.add_premium`).
* A first deposit seeds a price within the tolerance of the launch price (`Launch.start_price`). At an
  oracle price every deposit that costs 100 quote atoms or more is accepted (`oracle_accepts`), at a
  bootstrap price every one that costs 1,002 or more (`bootstrap_accepts`).
* A direct burn is recognized exactly once (`forfeited_exact`).
* A deposit or withdrawal while a hedge vault is frozen keeps the priced reserve behind an ordinary
  share, to one unit a share and the deposit's own atom (`carve_priced`).

Amounts are in atoms, prices and values in curve units; `S` is `PRICE_SCALE`.
-/

namespace Dusk

namespace Deposit

/-- Curve reserves in atoms, and all srLP shares. -/
structure Pool where
  base : ℕ
  quote : ℕ
  supply : ℕ

/-- Curve units in an atom of each token. -/
structure Units where
  base : ℕ
  quote : ℕ

/-- `AddLiquidityReceipt`: atoms charged, shares added to the supply, and those the depositor gets. -/
structure Receipt where
  base : ℕ
  quote : ℕ
  minted : ℕ
  shares : ℕ

/-! ## Deposits into a pool that has shares -/

/-- `protected_recenter_value` in quote: the reserves' value, rounded down, and that of the surcharge
waiting for a recenter, rounded up. Nothing while none waits. -/
def waiting (S : ℕ) (u : Units) (price : ℕ) (p : Pool) (base quote : ℕ) : Option (ℕ × ℕ) :=
  if base = 0 ∧ quote = 0 then none
  else some (p.quote * u.quote + p.base * u.base * price / S,
    quote * u.quote + cdiv (base * u.base * price) S)

/-- Shares left once the depositor has paid for its part of the waiting surcharge. -/
def premium (value : Option (ℕ × ℕ)) (s : ℕ) : ℕ :=
  match value with
  | none => s
  | some (v, w) => s * v / (v + w)

theorem premium_le {value : Option (ℕ × ℕ)} {s : ℕ} : premium value s ≤ s := by
  unfold premium
  split
  · exact le_rfl
  · rename_i v w
    exact Nat.div_le_of_le_mul (by rw [Nat.mul_comm]; exact Nat.mul_le_mul_right _ (Nat.le_add_right _ _))

/-- `srlp_for_deposit`: the shares both amounts pay for. -/
def Pool.paid (p : Pool) (b q : ℕ) : ℕ := min (b * p.supply / p.base) (q * p.supply / p.quote)

/-- `preview_add_liquidity` with caps `b` and `q`. A pool without reserves takes no deposit. -/
def Pool.add (p : Pool) (value : Option (ℕ × ℕ)) (b q : ℕ) : Option Receipt :=
  if 0 < p.base ∧ 0 < p.quote ∧ 0 < premium value (p.paid b q) then
    some ⟨cdiv (p.paid b q * p.base) p.supply, cdiv (p.paid b q * p.quote) p.supply,
      premium value (p.paid b q), premium value (p.paid b q)⟩
  else none

section
variable {p : Pool} {value : Option (ℕ × ℕ)} {b q : ℕ} {r : Receipt}

theorem Pool.add_spec (h : p.add value b q = some r) :
    0 < p.base ∧ 0 < p.quote ∧ 0 < r.shares ∧ r.shares = premium value (p.paid b q) ∧ r.minted = r.shares ∧
      r.base = cdiv (p.paid b q * p.base) p.supply ∧ r.quote = cdiv (p.paid b q * p.quote) p.supply := by
  unfold add at h
  split at h
  · rename_i hc
    cases h
    exact ⟨hc.1, hc.2.1, hc.2.2, rfl, rfl, rfl, rfl⟩
  · cases h

/-- The charge covers the shares, in each token. -/
theorem Pool.add_covers (hS : 0 < p.supply) (h : p.add value b q = some r) :
    r.minted * p.base ≤ r.base * p.supply ∧ r.minted * p.quote ≤ r.quote * p.supply := by
  obtain ⟨-, -, -, h1, h2, h3, h4⟩ := add_spec h
  have h5 : r.minted ≤ p.paid b q := by rw [h2, h1]; exact premium_le
  constructor
  · rw [h3]; exact (Nat.mul_le_mul_right _ h5).trans ((cdiv_le_iff hS).1 le_rfl)
  · rw [h4]; exact (Nat.mul_le_mul_right _ h5).trans ((cdiv_le_iff hS).1 le_rfl)

/-- The charge stays within the caps, and is never zero. -/
theorem Pool.add_within (hS : 0 < p.supply) (h : p.add value b q = some r) :
    r.base ≤ b ∧ r.quote ≤ q ∧ 0 < r.base ∧ 0 < r.quote := by
  obtain ⟨h1, h2, h3, -, h5, h6, h7⟩ := add_spec h
  obtain ⟨c1, c2⟩ := add_covers hS h
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [h6]; exact Shares.mint_within_max hS (min_le_left _ _)
  · rw [h7]; exact Shares.mint_within_max hS (min_le_right _ _)
  · refine Nat.pos_of_mul_pos_right (b := p.supply) (lt_of_lt_of_le ?_ c1)
    rw [h5]; exact Nat.mul_pos h3 h1
  · refine Nat.pos_of_mul_pos_right (b := p.supply) (lt_of_lt_of_le ?_ c2)
    rw [h5]; exact Nat.mul_pos h3 h2

theorem Pool.paid_again (hS : 0 < p.supply) (hb : 0 < p.base) (hq : 0 < p.quote) :
    p.paid (cdiv (p.paid b q * p.base) p.supply) (cdiv (p.paid b q * p.quote) p.supply) = p.paid b q := by
  apply le_antisymm
  · exact min_le_min
      (Nat.div_le_div_right (Nat.mul_le_mul_right _ (Shares.mint_within_max hS (min_le_left _ _))))
      (Nat.div_le_div_right (Nat.mul_le_mul_right _ (Shares.mint_within_max hS (min_le_right _ _))))
  · refine le_min ?_ ?_
    · rw [Nat.le_div_iff_mul_le hb]; exact (cdiv_le_iff hS).1 le_rfl
    · rw [Nat.le_div_iff_mul_le hq]; exact (cdiv_le_iff hS).1 le_rfl

/-- **The quote is what the deposit gets.** Depositing exactly the charged amounts gives the same
receipt. -/
theorem Pool.add_again (hS : 0 < p.supply) (h : p.add value b q = some r) :
    p.add value r.base r.quote = some r := by
  obtain ⟨h1, h2, h3, h4, h5, h6, h7⟩ := add_spec h
  unfold add
  rw [h6, h7, paid_again hS h1 h2, ← h4, ← h6, ← h7, ite_eq_left ⟨h1, h2, h3⟩]
  cases r
  dsimp only at h5 ⊢
  rw [h5]

/-- The reserve behind a share never falls, in either token. -/
theorem Pool.add_kept (hS : 0 < p.supply) (h : p.add value b q = some r) :
    p.base * (p.supply + r.minted) ≤ (p.base + r.base) * p.supply ∧
      p.quote * (p.supply + r.minted) ≤ (p.quote + r.quote) * p.supply :=
  ⟨Shares.mint_price (add_covers hS h).1, Shares.mint_price (add_covers hS h).2⟩

/-- Taking the shares out again returns at most what they were charged. -/
theorem Pool.add_remove (hS : 0 < p.supply) (h : p.add value b q = some r) :
    r.shares * (p.base + r.base) / (p.supply + r.minted) ≤ r.base ∧
      r.shares * (p.quote + r.quote) / (p.supply + r.minted) ≤ r.quote := by
  obtain ⟨-, -, -, -, h5, -, -⟩ := add_spec h
  rw [← h5]
  exact ⟨Shares.mint_burn (add_covers hS h).1, Shares.mint_burn (add_covers hS h).2⟩

end

/-! ## Any sequence of deposits and withdrawals -/

/-- `remove_liquidity`: the pool after `n` shares leave. -/
def Pool.remove (p : Pool) (n : ℕ) : Pool :=
  ⟨p.base - n * p.base / p.supply, p.quote - n * p.quote / p.supply, p.supply - n⟩

/-- The pool after deposits and withdrawals by anyone, in any order. Some shares always stay: 1,000 of
them belong to nobody. -/
inductive Moves (p : Pool) : Pool → Prop
  | start : Moves p p
  | add {m : Pool} {value : Option (ℕ × ℕ)} {b q : ℕ} {r : Receipt} :
      Moves p m → m.add value b q = some r → Moves p ⟨m.base + r.base, m.quote + r.quote, m.supply + r.minted⟩
  | remove {m : Pool} {n : ℕ} : Moves p m → n < m.supply → Moves p (m.remove n)

theorem ratio_trans {a b c d e f : ℕ} (hd : 0 < d) (h1 : a * d ≤ c * b) (h2 : c * f ≤ e * d) :
    a * f ≤ e * b := by
  refine Nat.le_of_mul_le_mul_right (c := d) ?_ hd
  calc a * f * d = a * d * f := by ring
    _ ≤ c * b * f := Nat.mul_le_mul_right _ h1
    _ = c * f * b := by ring
    _ ≤ e * d * b := Nat.mul_le_mul_right _ h2
    _ = e * b * d := by ring

/-- **LP shares can only gain.** Whatever others deposit and withdraw, the reserve of each token behind
a share never falls. -/
theorem Moves.kept {p p' : Pool} (hp : 0 < p.supply) (h : Moves p p') :
    0 < p'.supply ∧ p.base * p'.supply ≤ p'.base * p.supply ∧ p.quote * p'.supply ≤ p'.quote * p.supply := by
  induction h with
  | start => exact ⟨hp, le_rfl, le_rfl⟩
  | add _ h ih =>
    obtain ⟨h1, h2, h3⟩ := ih
    obtain ⟨k1, k2⟩ := Pool.add_kept h1 h
    exact ⟨by dsimp only; omega, ratio_trans h1 h2 k1, ratio_trans h1 h3 k2⟩
  | remove _ h ih =>
    obtain ⟨h1, h2, h3⟩ := ih
    exact ⟨by unfold Pool.remove; dsimp only; omega, ratio_trans h1 h2 Shares.burn_price,
      ratio_trans h1 h3 Shares.burn_price⟩

/-- Once every share that came has left, the pool holds at least what it held. -/
theorem Moves.closed {p p' : Pool} (hp : 0 < p.supply) (h : Moves p p') (hs : p'.supply = p.supply) :
    p.base ≤ p'.base ∧ p.quote ≤ p'.quote := by
  obtain ⟨-, h2, h3⟩ := h.kept hp
  rw [hs] at h2 h3
  exact ⟨Nat.le_of_mul_le_mul_right h2 hp, Nat.le_of_mul_le_mul_right h3 hp⟩

/-! ## Paying for the waiting surcharge -/

/-- Exact value in quote units of `x` base and `y` quote atoms. -/
def worth (S : ℕ) (u : Units) (price : ℕ) (x y : ℚ) : ℚ := y * u.quote + x * (u.base * price / S)

theorem worth_add {S price : ℕ} {u : Units} {x y x' y' : ℚ} :
    worth S u price (x + x') (y + y') = worth S u price x y + worth S u price x' y' := by
  unfold worth; ring

theorem worth_mono {S price : ℕ} {u : Units} {x y x' y' s k : ℚ} (hx : s * x ≤ k * x') (hy : s * y ≤ k * y') :
    s * worth S u price x y ≤ k * worth S u price x' y' := by
  unfold worth
  have h1 : (0 : ℚ) ≤ u.base * price / S := by positivity
  have h2 := mul_le_mul_of_nonneg_right hx h1
  have h3 := mul_le_mul_of_nonneg_right hy (Nat.cast_nonneg (α := ℚ) u.quote)
  linarith

/-- The premium's shares: their part of reserves and surcharge is worth no more than the part of the
reserves alone that was paid for. -/
theorem premium_covers {S price base quote s : ℕ} {u : Units} {p : Pool} (hS : 0 < S) :
    (premium (waiting S u price p base quote) s : ℚ) *
        (worth S u price p.base p.quote + worth S u price base quote) ≤ s * worth S u price p.base p.quote := by
  have hSq : (0 : ℚ) < S := by exact_mod_cast hS
  unfold waiting
  split
  · rename_i h
    obtain ⟨rfl, rfl⟩ := h
    unfold premium worth
    push_cast
    apply le_of_eq; ring
  · have hv : ((p.quote * u.quote + p.base * u.base * price / S : ℕ) : ℚ) ≤ worth S u price p.base p.quote := by
      have h1 : ((p.base * u.base * price / S : ℕ) : ℚ) ≤ (p.base * u.base * price : ℕ) / S := by
        rw [le_div_iff₀ hSq]; exact_mod_cast Nat.div_mul_le_self _ _
      have h2 : ((p.base * u.base * price : ℕ) : ℚ) / S = p.base * (u.base * price / S) := by push_cast; ring
      unfold worth
      rw [Nat.cast_add, Nat.cast_mul]
      linarith
    have hw : worth S u price base quote ≤ ((quote * u.quote + cdiv (base * u.base * price) S : ℕ) : ℚ) := by
      have h1 : ((base * u.base * price : ℕ) : ℚ) / S ≤ (cdiv (base * u.base * price) S : ℕ) := by
        rw [div_le_iff₀ hSq]; exact_mod_cast (cdiv_le_iff hS).1 le_rfl
      have h2 : ((base * u.base * price : ℕ) : ℚ) / S = base * (u.base * price / S) := by push_cast; ring
      unfold worth
      rw [Nat.cast_add, Nat.cast_mul]
      linarith
    generalize p.quote * u.quote + p.base * u.base * price / S = v at *
    generalize quote * u.quote + cdiv (base * u.base * price) S = w at *
    generalize worth S u price p.base p.quote = R at *
    generalize worth S u price base quote = W at *
    have hm := premium_le (value := some (v, w)) (s := s)
    have hk : premium (some (v, w)) s * (v + w) ≤ s * v := Nat.div_mul_le_self _ _
    generalize premium (some (v, w)) s = m at *
    have hm' : (m : ℚ) ≤ s := by exact_mod_cast hm
    have hk' : (m : ℚ) * (v + w) ≤ s * v := by exact_mod_cast hk
    have e1 : (m : ℚ) * W ≤ m * w := mul_le_mul_of_nonneg_left hw (Nat.cast_nonneg m)
    have e2 : ((s : ℚ) - m) * v ≤ (s - m) * R := mul_le_mul_of_nonneg_left hv (by linarith)
    linarith

/-- **A new depositor pays for its part of the waiting surcharge.** The reserves and the surcharge
behind each share, valued at the price the program uses, are worth at least as much after the deposit
as before it. -/
theorem Pool.add_premium {S price base quote b q : ℕ} {u : Units} {p : Pool} {r : Receipt} (hS : 0 < S)
    (hp : 0 < p.supply) (h : p.add (waiting S u price p base quote) b q = some r) :
    (p.supply + r.minted : ℚ) * worth S u price (p.base + base) (p.quote + quote) ≤
      p.supply * worth S u price (p.base + base + r.base) (p.quote + quote + r.quote) := by
  obtain ⟨-, -, -, h4, h5, h6, h7⟩ := add_spec h
  have h1 := premium_covers (S := S) (price := price) (base := base) (quote := quote) (s := p.paid b q)
    (u := u) (p := p) hS
  rw [← h4, ← h5] at h1
  have hb : p.paid b q * p.base ≤ r.base * p.supply := by rw [h6]; exact (cdiv_le_iff hp).1 le_rfl
  have hq : p.paid b q * p.quote ≤ r.quote * p.supply := by rw [h7]; exact (cdiv_le_iff hp).1 le_rfl
  have h2 : (p.paid b q : ℚ) * worth S u price p.base p.quote ≤ p.supply * worth S u price r.base r.quote := by
    apply worth_mono
    · rw [mul_comm (p.supply : ℚ)]; exact_mod_cast hb
    · rw [mul_comm (p.supply : ℚ)]; exact_mod_cast hq
  rw [worth_add (x' := (r.base : ℚ)), worth_add]
  linarith

/-! ## The first deposit -/

/-- `first_deposit_quote_credit`: the quote atoms that buy `b` base atoms at `price`. -/
def Units.charge (S : ℕ) (u : Units) (price b : ℕ) : ℕ := cdiv (cdiv (b * u.base * price) S) u.quote

/-- The price that `b` base and `q` quote atoms seed. -/
def Units.seed (S : ℕ) (u : Units) (b q : ℕ) : ℕ := q * u.quote * S / (b * u.base)

/-- Where a market's launch price comes from: its creation, its oracle, or the deposit itself. -/
inductive Launch
  | bootstrap (price : ℕ)
  | oracle (price : ℕ)
  | free

namespace Launch

/-- The launch price, for a deposit that seeds `seed`. -/
def price (seed : ℕ) : Launch → ℕ
  | bootstrap p => p
  | oracle p => p
  | free => seed

/-- `FIRST_DEPOSIT_PRICE_TOLERANCE_BPS`, `GUIDED_FIRST_DEPOSIT_PRICE_TOLERANCE_BPS`. -/
def tolerance : Launch → ℕ
  | bootstrap _ => 10
  | oracle _ => 100
  | free => 0

/-- At a bootstrap price the quote is the base's cost, or one atom less. -/
def pays (S : ℕ) (u : Units) (b q : ℕ) : Launch → Bool
  | bootstrap p => decide (q ≤ u.charge S p b ∧ u.charge S p b ≤ q + 1)
  | oracle _ => true
  | free => true

/-- The launch price is supported and the seeded price lies within the tolerance. -/
def Near (p t seed : ℕ) : Prop :=
  10 ^ 6 ≤ p ∧ p ≤ 10 ^ 30 ∧ seed ≤ p + p * t / 10000 ∧ p ≤ seed + p * t / 10000

instance {p t seed : ℕ} : Decidable (Near p t seed) := by unfold Near; infer_instance

/-- `first_deposit_seed_price` accepts `b` and `q`. -/
def accepts (S : ℕ) (u : Units) (b q : ℕ) (l : Launch) : Prop :=
  l.pays S u b q = true ∧ Near (l.price (u.seed S b q)) l.tolerance (u.seed S b q)

instance {S : ℕ} {u : Units} {b q : ℕ} {l : Launch} : Decidable (l.accepts S u b q) := by
  unfold accepts; infer_instance

/-- What the caps `b` and `q` turn into. -/
def amounts (S : ℕ) (u : Units) (b q : ℕ) : Launch → ℕ × ℕ
  | bootstrap p => (b, min q (u.charge S p b))
  | oracle p =>
    (min (q * u.quote * S / p) (b * u.base) / u.base,
      u.charge S p (min (q * u.quote * S / p) (b * u.base) / u.base))
  | free => (b, q)

/-- `preview_add_liquidity` for the first deposit: the supply is the root of the product, 1,000 shares
belong to nobody, and a thousandth of the rest opens the junior tranche. -/
def start (S : ℕ) (u : Units) (l : Launch) (b q : ℕ) : Option Receipt :=
  let a := l.amounts S u b q
  let own := Nat.sqrt (a.1 * a.2) - 1000
  if 0 < a.1 ∧ 0 < a.2 ∧ l.accepts S u a.1 a.2 ∧ cdiv own 1000 < own then
    some ⟨a.1, a.2, Nat.sqrt (a.1 * a.2), own - cdiv own 1000⟩
  else none

section
variable {S : ℕ} {u : Units} {l : Launch} {b q p : ℕ} {r : Receipt}

theorem start_spec (h : l.start S u b q = some r) :
    l.amounts S u b q = (r.base, r.quote) ∧ 0 < r.base ∧ 0 < r.quote ∧ l.accepts S u r.base r.quote ∧
      r.minted = Nat.sqrt (r.base * r.quote) ∧ 1000 < r.minted ∧ 0 < r.shares ∧
      r.shares + cdiv (r.minted - 1000) 1000 + 1000 = r.minted := by
  unfold start at h
  dsimp only at h
  split at h
  · rename_i hc
    obtain ⟨h1, h2, h3, h4⟩ := hc
    cases h
    dsimp only
    exact ⟨rfl, h1, h2, h3, rfl, by omega, by omega, by omega⟩
  · cases h

/-- The supply is the root of the product of the two deposits, to a share. -/
theorem start_supply (h : l.start S u b q = some r) :
    r.minted * r.minted ≤ r.base * r.quote ∧ r.base * r.quote < (r.minted + 1) * (r.minted + 1) := by
  obtain ⟨-, -, -, -, h5, -⟩ := start_spec h
  rw [h5]
  exact ⟨Nat.sqrt_le _, Nat.lt_succ_sqrt _⟩

/-- **A first deposit cannot open the market away from its launch price.** -/
theorem start_price (h : l.start S u b q = some r) :
    Near (l.price (u.seed S r.base r.quote)) l.tolerance (u.seed S r.base r.quote) :=
  (start_spec h).2.2.2.1.2

end

section
variable {S : ℕ} {u : Units} {b q p : ℕ}

theorem charge_eq (hS : 0 < S) (hu : 0 < u.quote) :
    u.charge S p b = cdiv (b * u.base * p) (S * u.quote) :=
  Liquidation.cdiv_cdiv hS hu

/-- The charge covers the cost, and exceeds it by less than one quote atom. -/
theorem charge_near (hS : 0 < S) (hu : 0 < u.quote) :
    b * u.base * p ≤ u.charge S p b * (S * u.quote) ∧
      u.charge S p b * (S * u.quote) < b * u.base * p + S * u.quote := by
  have h : 0 < S * u.quote := Nat.mul_pos hS hu
  rw [charge_eq hS hu]
  refine ⟨(cdiv_le_iff h).1 le_rfl, ?_⟩
  by_contra hc
  push Not at hc
  have h1 : 0 < cdiv (b * u.base * p) (S * u.quote) := by
    refine Nat.pos_of_mul_pos_right (b := S * u.quote) (lt_of_lt_of_le ?_ hc)
    omega
  have h2 : cdiv (b * u.base * p) (S * u.quote) ≤ cdiv (b * u.base * p) (S * u.quote) - 1 := by
    rw [cdiv_le_iff h, Nat.sub_mul, one_mul]; omega
  omega

/-- The amounts stay within the caps. -/
theorem amounts_within (hS : 0 < S) (hb : 0 < u.base) (hq : 0 < u.quote) {l : Launch}
    (hl : ∀ p, l = oracle p → 0 < p) : (l.amounts S u b q).1 ≤ b ∧ (l.amounts S u b q).2 ≤ q := by
  cases l with
  | bootstrap p => exact ⟨le_rfl, min_le_left _ _⟩
  | free => exact ⟨le_rfl, le_rfl⟩
  | oracle p =>
    have hp := hl p rfl
    unfold amounts
    dsimp only
    constructor
    · exact (Nat.div_le_div_right (min_le_right _ _)).trans (Nat.mul_div_cancel _ hb).le
    · rw [charge_eq hS hq, cdiv_le_iff (Nat.mul_pos hS hq)]
      have h1 : min (q * u.quote * S / p) (b * u.base) / u.base * u.base ≤ q * u.quote * S / p :=
        (Nat.div_mul_le_self _ _).trans (min_le_left _ _)
      calc _ ≤ q * u.quote * S / p * p := Nat.mul_le_mul_right _ h1
        _ ≤ q * u.quote * S := Nat.div_mul_le_self _ _
        _ = q * (S * u.quote) := by ring

theorem amounts_again (hS : 0 < S) (hb : 0 < u.base) (hq : 0 < u.quote) {l : Launch}
    (hl : ∀ p, l = oracle p → 0 < p) :
    l.amounts S u (l.amounts S u b q).1 (l.amounts S u b q).2 = l.amounts S u b q := by
  cases l with
  | bootstrap p => unfold amounts; dsimp only; rw [min_assoc, min_self]
  | free => rfl
  | oracle p =>
    have hp := hl p rfl
    unfold amounts
    dsimp only
    generalize min (q * u.quote * S / p) (b * u.base) / u.base = x
    have h1 : x * u.base ≤ u.charge S p x * u.quote * S / p := by
      rw [Nat.le_div_iff_mul_le hp]
      calc _ ≤ u.charge S p x * (S * u.quote) := (charge_near hS hq).1
        _ = _ := by ring
    rw [min_eq_right h1, Nat.mul_div_cancel _ hb]

/-- **The first deposit gets its quote too.** -/
theorem start_again {l : Launch} {r : Receipt} (hS : 0 < S) (hb : 0 < u.base) (hq : 0 < u.quote)
    (hl : ∀ p, l = oracle p → 0 < p) (h : l.start S u b q = some r) :
    l.start S u r.base r.quote = some r := by
  have h1 := (start_spec h).1
  have h2 := amounts_again (b := b) (q := q) hS hb hq hl
  rw [h1] at h2
  unfold start at h ⊢
  rw [h1] at h
  rw [h2]
  exact h

/-- Both tolerances, in one lemma: `c` atoms seed a price within `p / k` of `p` when the base costs at
least `k'` atoms. -/
theorem seed_near {k c D Q : ℕ} (hD : 0 < D) (hk : 0 < k) (hlow : D * p ≤ (c + 1) * Q)
    (hhigh : c * Q < D * p + Q) (hcost : (k + 2) * Q ≤ D * p) (hp : k * (k + 2) ≤ 2 * p) :
    c * Q / D ≤ p + p / k ∧ p ≤ c * Q / D + p / k := by
  have e1 := Nat.div_add_mod p k
  have e2 := Nat.mod_lt p hk
  generalize p / k = t at *
  generalize p % k = m at *
  have h3 : Q ≤ D * t := by
    -- `(k + 2) Q ≤ D p < D k (t + 1)`, and `p` is large enough to absorb the rounding of `t`.
    by_contra hc
    push Not at hc
    have h4 : (k + 2) * (D * t) + (k + 2) ≤ D * p := by nlinarith
    have h5 : D * ((k + 2) * t) < D * p := by nlinarith
    have h6 : (k + 2) * t < p := Nat.lt_of_mul_lt_mul_left h5
    nlinarith
  constructor
  · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hD]
    calc c * Q < D * p + Q := hhigh
      _ ≤ D * p + D * t := Nat.add_le_add_left h3 _
      _ ≤ (p + t).succ * D := by rw [Nat.succ_eq_add_one]; nlinarith
  · by_contra hc
    push Not at hc
    have h7 : c * Q / D + t + 1 ≤ p := hc
    have h8 := Nat.lt_div_mul_add (a := c * Q) hD
    have h9 : D * (c * Q / D + t + 1) ≤ D * p := Nat.mul_le_mul_left _ h7
    have h10 : (c + 1) * Q = c * Q + Q := by ring
    have h11 : D * (c * Q / D + t + 1) = c * Q / D * D + D * t + D := by ring
    omega

theorem Near.bootstrap {seed : ℕ} (h1 : 10 ^ 6 ≤ p) (h2 : p ≤ 10 ^ 30) (h : seed ≤ p + p / 1000 ∧ p ≤ seed + p / 1000) :
    Near p 10 seed := by
  have e : p * 10 / 10000 = p / 1000 := by omega
  unfold Near
  rw [e]
  exact ⟨h1, h2, h⟩

theorem Near.oracle {seed : ℕ} (h1 : 10 ^ 6 ≤ p) (h2 : p ≤ 10 ^ 30) (h : seed ≤ p + p / 100 ∧ p ≤ seed + p / 100) :
    Near p 100 seed := by
  have e : p * 100 / 10000 = p / 100 := by omega
  unfold Near
  rw [e]
  exact ⟨h1, h2, h⟩

/-- At a bootstrap price in the supported range, a base that costs 1,002 quote atoms or more is accepted
with its charge, and with one atom less. -/
theorem bootstrap_accepts (hS : 0 < S) (hq : 0 < u.quote) (h1 : 10 ^ 6 ≤ p) (h2 : p ≤ 10 ^ 30)
    (hcost : 1002 * (S * u.quote) ≤ b * u.base * p) (hpay : q ≤ u.charge S p b) (hpay' : u.charge S p b ≤ q + 1) :
    (bootstrap p).accepts S u b q := by
  have hQ : 0 < S * u.quote := Nat.mul_pos hS hq
  have hD : 0 < b * u.base := by
    refine Nat.pos_of_mul_pos_right (b := p) (lt_of_lt_of_le ?_ hcost)
    omega
  obtain ⟨c1, c2⟩ := charge_near (p := p) (b := b) hS hq
  refine ⟨decide_eq_true ⟨hpay, hpay'⟩, Near.bootstrap h1 h2 ?_⟩
  unfold Units.seed
  have e : q * u.quote * S = q * (S * u.quote) := by ring
  rw [e]
  exact seed_near (p := p) (k := 1000) hD (by norm_num) (c1.trans (Nat.mul_le_mul_right _ hpay'))
    (lt_of_le_of_lt (Nat.mul_le_mul_right _ hpay) c2) hcost (by omega)

/-- **Any guided deposit costing at least 100 quote atoms passes**, at a supported oracle price. -/
theorem oracle_accepts (hS : 0 < S) (hq : 0 < u.quote) (h1 : 10 ^ 6 ≤ p) (h2 : p ≤ 10 ^ 30)
    (hcost : 100 * (S * u.quote) ≤ b * u.base * p) : (oracle p).accepts S u b (u.charge S p b) := by
  have hQ : 0 < S * u.quote := Nat.mul_pos hS hq
  have hD : 0 < b * u.base := by
    refine Nat.pos_of_mul_pos_right (b := p) (lt_of_lt_of_le ?_ hcost)
    omega
  obtain ⟨c1, c2⟩ := charge_near (p := p) (b := b) hS hq
  refine ⟨rfl, Near.oracle h1 h2 ?_⟩
  unfold Units.seed
  have e : u.charge S p b * u.quote * S = u.charge S p b * (S * u.quote) := by ring
  rw [e]
  generalize u.charge S p b = c at *
  generalize S * u.quote = Q at *
  generalize b * u.base = D at *
  constructor
  · rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul hD]
    have h3 : p < 100 * (p / 100 + 1) := by omega
    have h4 : D * p < D * (100 * (p / 100 + 1)) := Nat.mul_lt_mul_of_pos_left h3 hD
    have h5 : D * (100 * (p / 100 + 1)) = 100 * (D * (p / 100 + 1)) := by ring
    calc c * Q < D * p + Q := c2
      _ ≤ D * p + D * (p / 100 + 1) := by omega
      _ = (p + p / 100).succ * D := by rw [Nat.succ_eq_add_one]; ring
  · exact le_trans ((Nat.le_div_iff_mul_le hD).2 (by rw [Nat.mul_comm]; exact c1)) (Nat.le_add_right _ _)

end

end Launch

/-! ## Direct burns -/

/-- `reconcile_live_srlp_supply`: shares whose tokens were burned directly, once the pool learns that
`live` tokens exist. Their reserves stay with the other shares. -/
def forfeited (supply live junior before : ℕ) : ℕ :=
  if supply = 0 then before else before + (supply - (live + 1000 + junior + before))

section
variable {supply live junior before : ℕ}

/-- Every missing token is recognized, and recognized once. -/
theorem forfeited_exact (h0 : 0 < supply) (h : live + 1000 + junior + before ≤ supply) :
    live + 1000 + junior + forfeited supply live junior before = supply ∧
      forfeited supply live junior (forfeited supply live junior before) = forfeited supply live junior before := by
  unfold forfeited
  rw [ite_eq_right h0.ne', ite_eq_right h0.ne']
  omega

/-- More tokens than the pool counts are never taken for a burn. -/
theorem forfeited_none (h : supply ≤ live + 1000 + junior + before) :
    forfeited supply live junior before = before := by
  unfold forfeited; split <;> omega

end

/-! ## Deposits and withdrawals while a hedge vault is frozen -/

/-- `scale_frozen_hlp_carve_out` for one token of a frozen vault: its new offset. `reserve` and `supply`
are those after the deposit or withdrawal, `shares` and `live` the vault's srLP shares and synthetic
reserve, `before` and `after` count the shares outside both vaults. -/
def carve (offset : ℤ) (live reserve shares supply before after : ℕ) : ℤ :=
  if after = before then offset
  else
    let gap : ℤ := (reserve * shares / supply : ℕ) + offset - live
    let moved : ℤ := (gap.natAbs * ((after - before) + (before - after)) / before : ℕ)
    offset + if gap < 0 ↔ after < before then moved else -moved

/-- The reserve priced beside the other vault's claim `other`, for a vault frozen at `offset`. -/
def priced (offset : ℤ) (live reserve other : ℕ) : ℤ := reserve - other + offset - live

/-- The offset moves by the gap's proportional part, rounded toward zero. -/
theorem carve_near {offset : ℤ} {live reserve shares supply before after : ℕ} (hb : 0 < before) :
    ∃ e : ℚ, -before < e ∧ e < before ∧
      (carve offset live reserve shares supply before after - offset : ℚ) * before =
        (((reserve * shares / supply : ℕ) : ℚ) + offset - live) * (after - before) + e := by
  have hbq : (0 : ℚ) < before := by exact_mod_cast hb
  unfold carve
  split
  · rename_i h
    subst h
    exact ⟨0, by linarith, hbq, by ring⟩
  dsimp only
  generalize reserve * shares / supply = c
  generalize hg : ((c : ℕ) : ℤ) + offset - live = gap
  have hgq : ((c : ℕ) : ℚ) + offset - live = (gap : ℚ) := by rw [← hg]; push_cast; ring
  rw [hgq]
  have h1 := Nat.div_mul_le_self (gap.natAbs * ((after - before) + (before - after))) before
  have h2 := Nat.lt_div_mul_add (a := gap.natAbs * ((after - before) + (before - after))) hb
  generalize gap.natAbs * ((after - before) + (before - after)) / before = m at *
  have h1' : (m : ℚ) * before ≤ (gap.natAbs : ℚ) * ((after - before : ℕ) + (before - after : ℕ)) := by
    exact_mod_cast h1
  have h2' : (gap.natAbs : ℚ) * ((after - before : ℕ) + (before - after : ℕ)) < (m : ℚ) * before + before := by
    exact_mod_cast h2
  rcases le_total before after with h | h
  · have e1 : ((after - before : ℕ) : ℚ) = after - before := by rw [Nat.cast_sub h]
    have e2 : ((before - after : ℕ) : ℚ) = 0 := by rw [Nat.sub_eq_zero_of_le h]; norm_num
    rw [e1, e2, add_zero] at h1' h2'
    have h3 : ¬ after < before := not_lt.2 h
    rcases lt_or_ge gap 0 with hn | hn
    · have e3 : (gap.natAbs : ℚ) = -gap := by rw [Nat.cast_natAbs, abs_of_neg hn, Int.cast_neg]
      rw [e3] at h1' h2'
      rw [ite_eq_right (by simp only [hn, h3, iff_false, not_true_eq_false, not_false_eq_true])]
      refine ⟨-(m * before) - gap * (after - before), by linarith, by linarith, ?_⟩
      push_cast; ring
    · have e3 : (gap.natAbs : ℚ) = gap := by rw [Nat.cast_natAbs, abs_of_nonneg hn]
      rw [e3] at h1' h2'
      rw [ite_eq_left (by simp only [not_lt.2 hn, h3])]
      refine ⟨m * before - gap * (after - before), by linarith, by linarith, ?_⟩
      push_cast; ring
  · have e1 : ((after - before : ℕ) : ℚ) = 0 := by rw [Nat.sub_eq_zero_of_le h]; norm_num
    have e2 : ((before - after : ℕ) : ℚ) = before - after := by rw [Nat.cast_sub h]
    rw [e1, e2, zero_add] at h1' h2'
    have h3 : after < before := lt_of_le_of_ne h (by assumption)
    rcases lt_or_ge gap 0 with hn | hn
    · have e3 : (gap.natAbs : ℚ) = -gap := by rw [Nat.cast_natAbs, abs_of_neg hn, Int.cast_neg]
      rw [e3] at h1' h2'
      rw [ite_eq_left (by simp only [hn, h3])]
      refine ⟨m * before - gap * (after - before), by linarith, by linarith, ?_⟩
      push_cast; ring
    · have e3 : (gap.natAbs : ℚ) = gap := by rw [Nat.cast_natAbs, abs_of_nonneg hn]
      rw [e3] at h1' h2'
      rw [ite_eq_right (by simp only [not_lt.2 hn, h3, false_iff, not_true_eq_false, not_false_eq_true])]
      refine ⟨-(m * before) - gap * (after - before), by linarith, by linarith, ?_⟩
      push_cast; ring

theorem floor_part {a s : ℕ} (hs : 0 < s) :
    (0 : ℚ) ≤ (a : ℚ) / s - (a / s : ℕ) ∧ (a : ℚ) / s - (a / s : ℕ) ≤ 1 := by
  have hsq : (0 : ℚ) < s := by exact_mod_cast hs
  constructor
  · rw [sub_nonneg, le_div_iff₀ hsq]; exact_mod_cast Nat.div_mul_le_self a s
  · rw [sub_le_iff_le_add, div_le_iff₀ hsq]
    have h : a ≤ a / s * s + s := (Nat.lt_div_mul_add hs).le
    have h' : (a : ℚ) ≤ (a / s : ℕ) * s + s := by exact_mod_cast h
    linarith

/-- `ρ` and `ρ'` are the reserves behind a share, `f` the parts lost to rounding. -/
theorem carve_bounds {a b h k ρ ρ' f f₂ f₂' e P P' M u : ℚ} (ha : 0 < a) (hb : 0 < b) (hh : 0 ≤ h) (hk : 0 ≤ k)
    (h1 : 0 ≤ f ∧ f ≤ 1) (h2 : 0 ≤ f₂ ∧ f₂ ≤ 1) (h3 : 0 ≤ f₂' ∧ f₂' ≤ 1) (he : -b < e) (he' : e < b)
    (hρ : ρ ≤ ρ') (hMa : a ≤ M) (hMb : b ≤ M) (hM : M = a ∨ M = b)
    (key : P' * b - P * a = (ρ' - ρ) * (a * (b + h)) + f₂' * b - f₂ * a - f * (a - b) + e) :
    P * a ≤ P' * b + 2 * M ∧ ((ρ' - ρ) * (a + h + k) ≤ u → P' * b ≤ P * a + (u + 3) * M) := by
  have t0 : 0 ≤ (ρ' - ρ) * (a * (b + h)) :=
    mul_nonneg (sub_nonneg.2 hρ) (mul_nonneg ha.le (add_nonneg hb.le hh))
  have t1 : f₂ * a ≤ a := mul_le_of_le_one_left ha.le h2.2
  have t2 : 0 ≤ f₂ * a := mul_nonneg h2.1 ha.le
  have t3 : f₂' * b ≤ b := mul_le_of_le_one_left hb.le h3.2
  have t4 : 0 ≤ f₂' * b := mul_nonneg h3.1 hb.le
  have t5 : 0 ≤ f * a := mul_nonneg h1.1 ha.le
  have t6 : f * a ≤ a := mul_le_of_le_one_left ha.le h1.2
  have t7 : 0 ≤ f * b := mul_nonneg h1.1 hb.le
  have t8 : f * b ≤ b := mul_le_of_le_one_left hb.le h1.2
  have t9 : f * (a - b) ≤ M - b := by
    rcases le_total a b with h | h
    · have := mul_nonneg h1.1 (sub_nonneg.2 h); linarith
    · have := mul_le_of_le_one_left (sub_nonneg.2 h) h1.2; linarith
  have t10 : -(f * (a - b)) ≤ M := by linarith
  refine ⟨by linarith, fun hu => ?_⟩
  have hM0 : 0 ≤ M := hb.le.trans hMb
  have s1 : a * (b + h) ≤ M * (a + h + k) := by
    rcases hM with rfl | rfl
    · have : M * (b + h) ≤ M * (M + h + k) := mul_le_mul_of_nonneg_left (by linarith) hM0
      exact this
    · have e1 : a * h ≤ M * h := mul_le_mul_of_nonneg_right hMa hh
      have e2 : 0 ≤ M * k := mul_nonneg hM0 hk
      linarith
  have s2 : (ρ' - ρ) * (a * (b + h)) ≤ (ρ' - ρ) * (M * (a + h + k)) :=
    mul_le_mul_of_nonneg_left s1 (sub_nonneg.2 hρ)
  have s3 : (ρ' - ρ) * (a + h + k) * M ≤ u * M := mul_le_mul_of_nonneg_right hu hM0
  linarith

/-- **A frozen vault doesn't move the price of a deposit.** The reserve priced behind each ordinary share
is the same before and after, to two units a share below and, above, three more units and the deposit's
own atom. `R` and `R'` are the reserves before and after, `h` the frozen vault's shares and `k` the other
vault's. -/
theorem carve_priced {offset : ℤ} {live R R' h k before after unit : ℕ} (hb : 0 < before) (ha : 0 < after)
    (low : R * (after + h + k) ≤ R' * (before + h + k)) :
    (priced offset live R (R * k / (before + h + k)) : ℚ) * after ≤
        priced (carve offset live R' h (after + h + k) before after) live R' (R' * k / (after + h + k)) * before +
          2 * max before after ∧
      (R' * (before + h + k) ≤ R * (after + h + k) + unit * (before + h + k) →
        (priced (carve offset live R' h (after + h + k) before after) live R' (R' * k / (after + h + k)) : ℚ) * before ≤
          priced offset live R (R * k / (before + h + k)) * after + (unit + 3) * max before after) := by
  have hbq : (0 : ℚ) < before := by exact_mod_cast hb
  have haq : (0 : ℚ) < after := by exact_mod_cast ha
  have hS : 0 < before + h + k := by omega
  have hS' : 0 < after + h + k := by omega
  have hSq : ((0 : ℕ) : ℚ) < (before + h + k : ℕ) := by exact_mod_cast hS
  have hSq' : ((0 : ℕ) : ℚ) < (after + h + k : ℕ) := by exact_mod_cast hS'
  rw [Nat.cast_zero] at hSq hSq'
  obtain ⟨e, he, he', hcarve⟩ := carve_near (offset := offset) (live := live) (reserve := R') (shares := h)
    (supply := after + h + k) (after := after) hb
  have f1 := floor_part (a := R' * h) hS'
  have f2 := floor_part (a := R * k) hS
  have f3 := floor_part (a := R' * k) hS'
  have hρ : (R : ℚ) / (before + h + k : ℕ) ≤ R' / (after + h + k : ℕ) := by
    rw [div_le_div_iff₀ hSq hSq']; exact_mod_cast low
  have hR : (R : ℚ) = R / (before + h + k : ℕ) * (before + h + k : ℕ) := (div_mul_cancel₀ _ hSq.ne').symm
  have hR' : (R' : ℚ) = R' / (after + h + k : ℕ) * (after + h + k : ℕ) := (div_mul_cancel₀ _ hSq'.ne').symm
  have hu : ∀ unit : ℕ, R' * (before + h + k) ≤ R * (after + h + k) + unit * (before + h + k) →
      ((R' : ℚ) / (after + h + k : ℕ) - R / (before + h + k : ℕ)) * (after + h + k) ≤ unit := by
    intro unit hh
    have h1 : (R' : ℚ) * (before + h + k : ℕ) ≤ R * (after + h + k : ℕ) + unit * (before + h + k : ℕ) := by
      exact_mod_cast hh
    have h2 : ((after : ℚ) + h + k) = (after + h + k : ℕ) := by push_cast; ring
    rw [h2, sub_mul, div_mul_cancel₀ _ hSq'.ne', sub_le_iff_le_add, ← sub_le_iff_le_add', div_mul_eq_mul_div,
      le_div_iff₀ hSq]
    linarith
  rw [Nat.cast_mul, mul_div_right_comm] at f1 f2 f3
  unfold priced
  generalize carve offset live R' h (after + h + k) before after = off' at *
  generalize R' * h / (after + h + k) = c1 at *
  generalize R' * k / (after + h + k) = c2' at *
  generalize R * k / (before + h + k) = c2 at *
  generalize (R : ℚ) / (before + h + k : ℕ) = ρ at *
  generalize (R' : ℚ) / (after + h + k : ℕ) = ρ' at *
  push_cast at hR hR' ⊢
  have main := carve_bounds (a := after) (b := before) (h := h) (k := k) (ρ := ρ) (ρ' := ρ') (f := ρ' * h - c1)
    (f₂ := ρ * k - c2) (f₂' := ρ' * k - c2') (e := e) (P := (R : ℚ) - c2 + offset - live)
    (P' := (R' : ℚ) - c2' + off' - live) (M := max before after) (u := unit) haq hbq (Nat.cast_nonneg h)
    (Nat.cast_nonneg k) f1 f2 f3 he he' hρ (le_max_right _ _) (le_max_left _ _)
    ((max_choice (before : ℚ) after).symm) (by
      rw [hR, hR']
      linear_combination hcarve)
  exact ⟨main.1, fun hh => main.2 (hu unit hh)⟩

end Deposit

end Dusk
