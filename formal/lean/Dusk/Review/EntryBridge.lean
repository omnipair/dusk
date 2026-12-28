import Dusk.Accounting.SettlementComposition
import Dusk.Accounting.Debt

/-! Repeat deposits on a nonempty, non-restarting vault. The common pre-entry
spot and both snapshots are supplied. All successful checked arithmetic here
is interpreted over naturals. The precision lemma proves the word bound for
the reserve multiplication separately. -/
namespace Dusk.EntryReview
open SettlementComposition EntryCheck

structure Currency where
  own : ℕ
  other : ℕ

def scale (c : Currency) := max (max 12 c.own) c.other
def gap (c : Currency) := scale c - min c.own c.other
def parts (c : Currency) : ℕ := if gap c ≤ 12 then 2^20 else 1
def units (c : Currency) (dec : ℕ) := 10 ^ (scale c - dec) * parts c

theorem parts_safe {c : Currency} (hc : gap c ≤ 19)
    {dec a : ℕ} (h : dec = c.own ∨ dec = c.other) (ha : a < 2^64) :
    a * units c dec < 2^128 := by
  have he : scale c - dec ≤ gap c := by unfold gap; omega
  unfold units parts
  split
  · rename_i good
    have hh : 10^(scale c - dec) ≤ (10:ℕ)^12 :=
      Nat.pow_le_pow_right (by norm_num) (he.trans good)
    exact lt_of_le_of_lt (Nat.mul_le_mul ha.le (Nat.mul_le_mul_right (2^20) hh)) (by norm_num)
  · have hh : 10^(scale c - dec) ≤ (10:ℕ)^19 :=
      Nat.pow_le_pow_right (by norm_num) (he.trans hc)
    exact lt_of_le_of_lt (Nat.mul_le_mul ha.le (Nat.mul_le_mul_right 1 hh)) (by norm_num)

structure Ledger where
  live : ℕ
  funding : ℕ
  deficit : ℕ
  credited : ℕ
  unpaid : ℕ

def reserve (l : Ledger) := l.live + l.funding + l.deficit - (l.credited + l.unpaid)

structure Snapshot where
  own : Ledger
  other : Ledger
  shares : ℕ
  supply : ℕ
  debtShares : ℕ
  index : ℕ

def position (c : Currency) (s : Snapshot) : Position :=
  ⟨reserve s.own * units c c.own, reserve s.other * units c c.other,
    s.shares, s.supply, Debt.ofShares (10^9) s.debtShares s.index * units c c.other⟩

/-- Conversion of the opposite leg uses the same base-in-quote mark
on both snapshots. The base target uses its reciprocal. -/
def ratio (base : Bool) (mark : ℕ) : ℕ × ℕ := if base then (10^18, mark) else (mark, 10^18)

theorem ratio_pos {mark : ℕ} (hm : 0 < mark) (base : Bool) :
    0 < (ratio base mark).1 ∧ 0 < (ratio base mark).2 := by
  cases base <;> simp [ratio,hm]

theorem ceil_step (x t : ℕ) : cdiv x t ≤ x/t + 1 := by
  unfold cdiv
  split <;> omega

/-- One upward share rounding followed by upward price conversion,
compared with both conversions rounded down. -/
theorem second_gap (x t n : ℕ) {d : ℕ} (hd : 0 < d) :
    cdiv (cdiv x t * n) d ≤ x / t * n / d + 1 + cdiv n d := by
  apply (cdiv_le_iff hd).2
  have a := Nat.mul_le_mul_right n (ceil_step x t)
  have b := (Ownership.floor_bounds (x/t*n) hd).2
  have c := (Ownership.ceil_bounds n hd).1
  rw [Nat.add_mul, Nat.one_mul] at a
  rw [Nat.add_mul, Nat.add_mul, Nat.one_mul]
  omega

/-- A two-sided integer bound on the uncertainty of the NAV interval.
In units of one precision part, it is at most 3 plus the upward
conversion of one part of the other currency. -/
theorem width {s : Position} {n d v : ℕ} (hd : 0 < d) (ok : lower s n d = some v) :
    upper s n d ≤ v + 3 + cdiv n d := by
  have own := ceil_step (s.own*s.held) s.total
  have other := second_gap (s.other*s.held) s.total n hd
  have debt := ceil_step (s.debt*n) d
  unfold lower VaultRounding.nav at ok
  dsimp only at ok
  unfold upper upperNav
  split at ok
  · simp only [Option.some.injEq] at ok
    omega
  · contradiction

theorem nav_at_mark (c : Currency) (s : Snapshot) (base : Bool)
    {p v : ℕ} (hp : 0 < p) (ht : 0 < s.supply)
    (ok : lower (position c s) (ratio base p).1 (ratio base p).2 = some v) :
    let r := ratio base p
    let pos := position c s
    (v : ℚ) ≤ equity pos r.1 r.2 ∧ equity pos r.1 r.2 ≤ upper pos r.1 r.2 ∧
      upper pos r.1 r.2 ≤ v + 3 + cdiv r.1 r.2 := by
  have a := bracket (position c s) ht (ratio_pos hp base).2 ok
  exact ⟨a.1,a.2,width (ratio_pos hp base).2 ok⟩

/-- The two net claims follow from raw ledger snapshots, a shared scale and
a shared directional mark. Waiting fees accrue to live holders only.
Both protocol deductions precede minting. No identity between the supplied
snapshots and instruction execution is assumed to have been proved here. -/
theorem deposit (c : Currency) (s t : Snapshot) (base : Bool)
    (mark prev post H forfeited feeX feeY rem gross premium charge : ℕ)
    (hm : 0 < mark) (hs : 0 < s.supply) (ht : 0 < t.supply)
    (a : lower (position c s) (ratio base mark).1 (ratio base mark).2 = some prev)
    (b : lower (position c t) (ratio base mark).1 (ratio base mark).2 = some post)
    (live : 0 < H) (cost : premium + charge ≤ gross)
    (growth : upper (position c s) (ratio base mark).1 (ratio base mark).2 ≤
      post + rem * units c c.own) :
    let n := (ratio base mark).1
    let d := (ratio base mark).2
    let P := H + forfeited
    let A := position c s
    let B := position c t
    let L := rem * units c c.own
    let U := units c c.own
    let F := feeX*U
    let G := feeY*units c c.other
    let fees := (F:ℚ) + G * (n:ℚ) / d
    let paid := (gross - premium - charge)*U
    let m : ℚ := repeatMint P H (upper A n d) post (upper B n d) (F+cdiv (G*n) d) L paid
    H * equity A n d / P + fees ≤
      H * equity B n d / (P+m) + H*(fees+L)/(H+m) ∧
    m * equity B n d / (P+m) + m*(fees+L)/(H+m) ≤ (paid:ℚ) ∧
    paid + premium*U + charge*U = gross*U := by
  intro n d P A B L U F G fees paid m
  have z := entry_from_books A B (ownFee := F) (otherFee := G) (paid := paid)
    hs ht (ratio_pos hm base).2 a b live (Nat.le_add_right H forfeited) growth
  refine ⟨z.1,z.2,?_⟩
  unfold paid
  rw [← Nat.add_mul, ← Nat.add_mul, show gross - premium - charge + premium + charge = gross by omega]
end Dusk.EntryReview
