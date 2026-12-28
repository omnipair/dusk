import Dusk.Accounting.Growth

/-!
# Protocol revenue

`transitions/revenue.rs`, the swap-fee allocation of `transitions/ledger.rs` and
`tranches/tranche_revenue.rs`.
-/

namespace Dusk

namespace Revenue

/-! ## Basis-point shares with a carried remainder -/

/-- `carry_bps_share`, also `TrancheRevenueCarry::allocate` and the buyback split. -/
def bpsShare (amount bps remainder : ℕ) : ℕ × ℕ :=
  ((amount * bps + remainder) / 10000, (amount * bps + remainder) % 10000)

theorem bpsShare_exact {amount bps remainder : ℕ} :
    let r := bpsShare amount bps remainder
    r.1 * 10000 + r.2 = amount * bps + remainder := by
  intro r
  simp only [r, bpsShare]
  rw [mul_comm]; exact Nat.div_add_mod _ _

theorem bpsShare_remainder_lt {amount bps remainder : ℕ} :
    (bpsShare amount bps remainder).2 < 10000 := Nat.mod_lt _ (by norm_num)

/-- The share never exceeds its source. -/
theorem bpsShare_le {amount bps remainder : ℕ} (hb : bps ≤ 10000) (hr : remainder < 10000) :
    (bpsShare amount bps remainder).1 ≤ amount := by
  unfold bpsShare
  dsimp only
  rw [← Nat.lt_succ_iff, Nat.div_lt_iff_lt_mul (by norm_num), Nat.succ_eq_add_one]
  have : amount * bps ≤ amount * 10000 := Nat.mul_le_mul_left _ hb
  omega

/-- The split of a sequence of amounts equals the split of their sum. -/
theorem bpsShare_split {a b bps remainder : ℕ} :
    let first := bpsShare a bps remainder
    let second := bpsShare b bps first.2
    let whole := bpsShare (a + b) bps remainder
    first.1 + second.1 = whole.1 ∧ second.2 = whole.2 := by
  intro first second whole
  have h1 : first.1 * 10000 + first.2 = a * bps + remainder := bpsShare_exact
  have h2 : second.1 * 10000 + second.2 = b * bps + first.2 := bpsShare_exact
  have h3 : whole.1 * 10000 + whole.2 = (a + b) * bps + remainder := bpsShare_exact
  have l2 : second.2 < 10000 := bpsShare_remainder_lt
  have l3 : whole.2 < 10000 := bpsShare_remainder_lt
  rw [add_mul] at h3
  omega

/-! ## Swap-fee allocation -/

/-- `record_swap_fee_allocation`: what custody receives for one swap is exactly what the
three liabilities record, and with the compounded part it is the whole fee. -/
theorem swapFee_conserved {baseFee surcharge compoundedBase compoundedSurcharge protocolBps
    buybackBps remainder : ℕ} (hp : protocolBps ≤ 10000) (hb : buybackBps ≤ 10000)
    (hr : remainder < 10000)
    (hcb : compoundedBase ≤ baseFee - baseFee * protocolBps / 10000)
    (hcs : compoundedSurcharge ≤ surcharge) :
    let protocol := baseFee * protocolBps / 10000
    let lp := (baseFee - protocol - compoundedBase) + (surcharge - compoundedSurcharge)
    let buyback := (bpsShare protocol buybackBps remainder).1
    let custody := protocol + lp
    custody = (protocol - buyback) + buyback + lp ∧
      custody + compoundedBase + compoundedSurcharge = baseFee + surcharge := by
  intro protocol lp buyback custody
  have h1 : protocol ≤ baseFee :=
    Nat.div_le_of_le_mul (by rw [mul_comm]; exact Nat.mul_le_mul_right _ hp)
  have h2 : buyback ≤ protocol := bpsShare_le hb hr
  simp only [custody, lp]
  simp only [protocol] at *
  omega

/-! ## Streaming auctions -/

/-- `quote_protocol_auction_settlement`: the reserves after streaming, the payment and the
reserves after the purchase. -/
structure Sale where
  sold : ℕ
  payment : ℕ
  price : ℕ
  nextSold : ℕ
  nextPayment : ℕ

def sale (soldReserve paymentReserve streamed amount : ℕ) : Sale :=
  let sold := soldReserve + streamed
  let payment := cdiv (paymentReserve * soldReserve) sold
  let price := cdiv (payment * amount) (sold - amount)
  ⟨sold, payment, price, sold - amount, payment + price⟩

theorem le_cdiv_mul {p d : ℕ} (hd : 0 < d) : p ≤ cdiv p d * d := (cdiv_le_iff hd).1 le_rfl

/-- The product of the virtual reserves never decreases, through streaming or a sale. -/
theorem sale_product {soldReserve paymentReserve streamed amount : ℕ} (h0 : 0 < soldReserve)
    (ha : amount < soldReserve + streamed) :
    let s := sale soldReserve paymentReserve streamed amount
    soldReserve * paymentReserve ≤ s.sold * s.payment ∧
      s.sold * s.payment ≤ s.nextSold * s.nextPayment := by
  intro s
  simp only [s, sale]
  have hs : 0 < soldReserve + streamed := by omega
  have hd : 0 < soldReserve + streamed - amount := by omega
  constructor
  · calc soldReserve * paymentReserve = paymentReserve * soldReserve := mul_comm _ _
      _ ≤ cdiv (paymentReserve * soldReserve) (soldReserve + streamed) * (soldReserve + streamed) :=
          le_cdiv_mul hs
      _ = _ := mul_comm _ _
  · generalize cdiv (paymentReserve * soldReserve) (soldReserve + streamed) = y
    have h1 := le_cdiv_mul (p := y * amount) hd
    obtain ⟨rest, hrest⟩ : ∃ rest, soldReserve + streamed = rest + amount :=
      ⟨_, (Nat.sub_add_cancel ha.le).symm⟩
    rw [hrest, Nat.add_sub_cancel] at h1 ⊢
    generalize cdiv (y * amount) rest = z at *
    calc (rest + amount) * y = rest * y + y * amount := by ring
      _ ≤ rest * y + z * rest := Nat.add_le_add_left h1 _
      _ = rest * (y + z) := by ring

/-- A purchase is never free. -/
theorem sale_price_pos {soldReserve paymentReserve streamed amount : ℕ} (h0 : 0 < soldReserve)
    (hp : 0 < paymentReserve) (h : 0 < amount) (ha : amount < soldReserve + streamed) :
    0 < (sale soldReserve paymentReserve streamed amount).price := by
  simp only [sale]
  have hs : 0 < soldReserve + streamed := by omega
  have hd : 0 < soldReserve + streamed - amount := by omega
  have h1 := le_cdiv_mul (p := paymentReserve * soldReserve) hs
  have h2 : 0 < paymentReserve * soldReserve := Nat.mul_pos hp h0
  generalize cdiv (paymentReserve * soldReserve) (soldReserve + streamed) = y at *
  have hy : 0 < y := by
    rcases Nat.eq_zero_or_pos y with h3 | h3
    · subst h3; omega
    · exact h3
  have h4 := le_cdiv_mul (p := y * amount) hd
  have h5 : 0 < y * amount := Nat.mul_pos hy h
  rcases Nat.eq_zero_or_pos (cdiv (y * amount) (soldReserve + streamed - amount)) with h6 | h6
  · rw [h6] at h4; omega
  · exact h6

/-- Splitting a purchase within a slot never makes it cheaper. -/
theorem sale_split {sold payment a b : ℕ} (h : a + b < sold) :
    cdiv (payment * (a + b)) (sold - (a + b)) ≤
      cdiv (payment * a) (sold - a) +
        cdiv ((payment + cdiv (payment * a) (sold - a)) * b) (sold - a - b) := by
  obtain ⟨rest, rfl⟩ : ∃ rest, sold = rest + (a + b) := ⟨_, (Nat.sub_add_cancel h.le).symm⟩
  have hr : 0 < rest := by omega
  have e1 : rest + (a + b) - (a + b) = rest := by omega
  have e2 : rest + (a + b) - a = rest + b := by omega
  have e3 : rest + b - b = rest := by omega
  rw [e1, e2, e3, cdiv_le_iff hr]
  have h1 := le_cdiv_mul (p := payment * a) (d := rest + b) (by omega)
  generalize cdiv (payment * a) (rest + b) = z at *
  have h2 := le_cdiv_mul (p := (payment + z) * b) hr
  generalize cdiv ((payment + z) * b) rest = w at *
  nlinarith

/-- Streaming adds `rate · slots` per day with no unit lost between settlements. -/
theorem stream_exact {rate elapsed remainder day : ℕ} :
    (rate * elapsed + remainder) / day * day + (rate * elapsed + remainder) % day =
      rate * elapsed + remainder := by
  rw [mul_comm]; exact Nat.div_add_mod _ _

end Revenue

end Dusk
