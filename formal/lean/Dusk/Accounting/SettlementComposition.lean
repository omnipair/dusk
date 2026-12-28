import Dusk.Accounting.ExecutionBounds
import Dusk.Accounting.LiveMint
import Dusk.Accounting.InstalledHedge

/-! Bind the valuation and mint checks at a shared entry mark, then
account for final transfers. The book snapshots and mark are inputs. -/
namespace Dusk.SettlementComposition
open EntryCheck

structure Position where
  own : ℕ
  other : ℕ
  held : ℕ
  total : ℕ
  debt : ℕ

def lower (s : Position) (n d : ℕ) :=
  VaultRounding.nav s.own s.other s.held s.total s.debt n d

def upper (s : Position) (n d : ℕ) :=
  upperNav s.own s.other s.held s.total s.debt n d

/-- Fixed-mark equity in precision parts after the indexed debt has been
converted to a whole obligation. No rounding of either pro-rata reserve. -/
def equity (s : Position) (n d : ℕ) : ℚ :=
  ((s.own:ℚ) * s.held * d + s.other * (s.held:ℚ) * n - s.debt * (n:ℚ) * s.total) /
    ((d:ℚ) * s.total)

theorem bracket (s : Position) {n d amount : ℕ}
    (ht : 0 < s.total) (hd : 0 < d) (ok : lower s n d = some amount) :
    (amount:ℚ) ≤ equity s n d ∧ equity s n d ≤ upper s n d := by
  have low := VaultRounding.nav_conservative ok
  have high := upper_ok (x := s.own) (y := s.other) (h := s.held)
    (debt := s.debt) (n := n) ht hd
  have lowQ : ((amount:ℚ)*d + s.debt*(n:ℚ))*s.total ≤
      s.own * (s.held:ℚ) * d + s.other * (s.held:ℚ) * n := by exact_mod_cast low
  have highQ : s.own * (s.held:ℚ) * d + s.other * (s.held:ℚ) * n ≤
      ((upper s n d:ℚ)*d + s.debt*(n:ℚ))*s.total := by
    unfold upper
    exact_mod_cast high
  have pos : 0 < (d:ℚ) * s.total := by positivity
  unfold equity
  rw [le_div_iff₀ pos, div_le_iff₀ pos]
  constructor <;> linarith only [lowQ, highQ]

/-- The two bounds used by repeatMint now come from the two actual
floor/ceiling formulas. The amount paid excludes any withheld transfer fee,
premium and entry charge. Pending fees have the same directional mark. -/
theorem entry_from_books (s t : Position) {P H n d prev post ownFee otherFee L paid : ℕ}
    (hs : 0 < s.total) (ht : 0 < t.total) (hd : 0 < d)
    (start : lower s n d = some prev) (finish : lower t n d = some post)
    (live : 0 < H) (supply : H ≤ P) (growth : upper s n d ≤ post + L) :
    let fees := ownFee + cdiv (otherFee*n) d
    let exactFees := (ownFee:ℚ) + otherFee * (n:ℚ) / d
    let m : ℚ := repeatMint P H (upper s n d) post (upper t n d) fees L paid
    H * equity s n d / P + exactFees ≤
        H * equity t n d / (P+m) + H*(exactFees+L)/(H+m) ∧
      m * equity t n d / (P+m) + m*(exactFees+L)/(H+m) ≤ (paid:ℚ) := by
  intro fees exactFees m
  have a := bracket s hs hd start
  have b := bracket t ht hd finish
  have bu : post ≤ upper t n d := by exact_mod_cast (b.1.trans b.2)
  have hf : exactFees ≤ fees := by
    dsimp only [fees, exactFees]
    rw [Nat.cast_add]
    apply add_le_add_right
    apply (div_le_iff₀ (by positivity : (0:ℚ) < d)).mpr
    exact_mod_cast (Ownership.ceil_bounds (otherFee*n) hd).1
  have keep := exact_protection (paid := paid) live supply growth bu a.2 b.1 b.2 hf
  exact ⟨keep.1, keep.2.trans (by exact_mod_cast (min_le_right (post+L-upper s n d) paid))⟩

/-- A capped charge covers a realized marked loss if the end quote
times that loss still fits the original normalized budget. The right
side is a measurable postcondition, not a claim about all end marks. -/
theorem end_price_iff (loss n d unit paid earned : ℕ) (hd : 0 < d) (hu : 0 < unit) :
    cdiv (cdiv (loss*n) d) unit ≤ paid + earned ↔
      loss*n ≤ (paid+earned)*unit*d := by
  rw [cdiv_le_iff hu, cdiv_le_iff hd]

/-- Sufficient condition for any number of rebuilds with one shared
directional end rate. Compare the total loss with the amount priced
per rebuild at the larger of the start and EMA rates. -/
theorem end_price_covered {unit inputUnit n d ema count loss p q paid earned : ℕ}
    (hu : 0 < inputUnit) (hd : 0 < d) (hq : 0 < q)
    (budget : loss ≤ (unit+3)*count)
    (rate : p*d ≤ n*q ∨ p*10^18 ≤ ema*q)
    (funded : TradeRounding.atoms true false unit inputUnit n d ema * count ≤ paid + earned) :
    cdiv (cdiv (loss*p) q) inputUnit ≤ paid + earned := by
  rw [end_price_iff _ _ _ _ _ _ hq hu]
  let a := TradeRounding.atoms true false unit inputUnit n d ema
  have conversion (x y : ℕ) (hy : 0 < y)
      (cost : (unit+3)*x ≤ a*inputUnit*y) (price : p*y ≤ x*q) :
      loss*p ≤ (paid+earned)*inputUnit*q := by
    apply Nat.le_of_mul_le_mul_right _ hy
    calc
      loss*p*y = loss*(p*y) := by ring
      _ ≤ (unit+3)*count*(x*q) := Nat.mul_le_mul budget price
      _ = (unit+3)*x*(count*q) := by ring
      _ ≤ a*inputUnit*y*(count*q) := Nat.mul_le_mul_right _ cost
      _ = a*count*(inputUnit*q*y) := by ring
      _ ≤ (paid+earned)*(inputUnit*q*y) := Nat.mul_le_mul_right _ funded
      _ = (paid+earned)*inputUnit*q*y := by ring
  have both := TradeRounding.atoms_both (unit := unit) (n := n) (ema := ema) hu hd
  rcases rate with h|h
  · exact conversion n d hd both.1 h
  · exact conversion ema (10^18) (by decide) both.2 h

/-- One cross-asset and one same-asset rebuild allowance. The order of
the two legs may be swapped. Derive both budgets from the lower fee,
charge split and senior shares, without assuming either paid amount.
The real losses and end rate must still satisfy the three premises. -/
theorem trade_pair_at_end (init : Bool)
    {unit inputUnit n d ema count otherCount loss otherLoss p q : ℕ}
    (bs qs supply gross fee protocol junior carry : ℕ)
    (hu : 0 < inputUnit) (hd : 0 < d) (hq : 0 < q)
    (hp : protocol ≤ 10000) (hj : junior ≤ 10000) (hc : carry < 10000)
    (budget : loss ≤ (unit+3)*count)
    (localBudget : otherLoss ≤ (inputUnit+3)*otherCount)
    (rate : p*d ≤ n*q ∨ p*10^18 ≤ ema*q) :
    let a := TradeRounding.atoms true false unit inputUnit n d ema * count
    let b := TradeRounding.atoms true true inputUnit inputUnit n d ema * otherCount
    let bound := Rounding.sureSenior init (TradeRounding.lower gross (a+b) fee protocol) junior
    let paid := TradeRounding.pair a b bs qs supply bound
    let senior := TradeRounding.actualSenior init
      (TradeRounding.lower gross (paid.1+paid.2) fee protocol) junior carry
    cdiv (cdiv (loss*p) q) inputUnit ≤ paid.1 + senior*bs / max 1 supply ∧
    cdiv otherLoss inputUnit ≤ paid.2 + senior*qs / max 1 supply := by
  intro a b bound paid senior
  have funds := TradeRounding.pair_covered init a b bs qs supply gross fee protocol junior carry hp hj hc
  refine ⟨end_price_covered hu hd hq budget rate funds.1, le_trans ?_ funds.2⟩
  rw [cdiv_le_iff hu]
  apply localBudget.trans
  change (inputUnit+3)*otherCount ≤ cdiv (inputUnit+3) inputUnit * otherCount * inputUnit
  rw [mul_right_comm]
  exact Nat.mul_le_mul_right _ (Ownership.ceil_bounds _ hu).1

/-- The largest integer numerator the actual charge and credit can
cover, at the supplied end denominator and a strictly positive loss.
It may exceed both starting references due to whole-atom rounding. -/
theorem end_rate_limit {loss d unit : ℕ} (paid earned n : ℕ)
    (hl : 0 < loss) (hd : 0 < d) (hu : 0 < unit) :
    cdiv (cdiv (loss*n) d) unit ≤ paid + earned ↔ n ≤ (paid+earned)*unit*d/loss := by
  rw [end_price_iff _ _ _ _ _ _ hd hu, Nat.le_div_iff_mul_le hl, Nat.mul_comm n]

/-- The full waterfall cap subsumes the early principal check.
Holders pay at most their surplus. The rest of the bounty is charged once. -/
theorem waterfall_cap (principal lp bounty surplus cap : ℕ) :
    let fromHolders := min bounty surplus
    let consumed := principal + lp + (bounty - fromHolders)
    (principal ≤ cap ∧ consumed ≤ cap ↔
      principal + lp ≤ cap ∧ principal + lp + bounty ≤ cap + surplus) ∧
    consumed + fromHolders = principal + lp + bounty ∧
    (surplus - fromHolders) + fromHolders = surplus := by dsimp only; omega

/-- When the book exists no swap is needed. On the fallback branch
the returned witness includes the change of the ordinary curve.
Both branches preserve the same remaining-holder inequality at the
supplied mark after accounting for that change. -/
theorem settle_either (hasBook : Bool) {g : Native.Geometry} {x y atom pay total gross : ℕ}
    {base : Bool} {most least : Option ℕ} {c : Exit.Claim} {own borrowed S low high : ℕ} {P : ℚ}
    (hS : 0 < S) (hl : 0 < low) (hP1 : (low:ℚ) ≤ P*S) (hP2 : P*S ≤ high)
    (ha : 0 < atom) (ht : 0 < total)
    (h1 : c.own * total ≤ c.burned * own) (h2 : c.borrowed * total ≤ c.burned * borrowed)
    (ok : (if hasBook then Exit.settleMark S low high base atom pay c
      else Exit.settle g x y base atom pay most least c) = some gross) :
    ∃ x' y' : ℕ, (x' = x ∧ y' = y ∨ (hasBook = false ∧ Native.Quoted g x y x' y')) ∧
      ((total:ℚ) - c.burned) / total * Exit.worth base P 1 (own * atom) (borrowed * pay) +
        (P * x' + 1 * (y':ℚ) - (P * x + 1 * (y:ℚ))) ≤
          Exit.worth base P 1 ((own - gross) * atom) ((borrowed - c.repaid) * pay) := by
  cases hasBook
  · have hp : 0 ≤ P := le_of_lt (pos_of_mul_pos_left
      (lt_of_lt_of_le (by exact_mod_cast hl) hP1) (by positivity))
    obtain ⟨a,b,h,worth⟩ := Exit.settle_swap ha h1 h2 ht ok
    exact ⟨a,b, h.imp_right (fun u => ⟨rfl,u⟩), worth P 1 hp (by norm_num)⟩
  · refine ⟨x,y, Or.inl ⟨rfl,rfl⟩, ?_⟩
    simpa only [sub_self, add_zero] using Exit.settleMark_kept hS hl hP1 hP2 ha h1 h2 ht ok

/-- A raw allowance is computed with a saturating sum before conversion.
Both valuations use the same direction and mark. -/
theorem allowance_recognized {delta : ℤ}
    {reserve supply index unit other n d claim debt navAmount extra : ℕ}
    (hd : 0 < d)
    (within : ((claim : ℤ) - debt).natAbs ≤ ShareMove.allowance reserve supply index) :
    VaultRounding.recognize delta ((↑(claim * other * n / d) : ℤ) - ↑(debt * other * n / d))
      navAmount extra (VaultRounding.tolerance reserve supply index unit other n d) = 0 := by
  rw [ShareMove.allowance_eq, max_comm supply 1] at within
  exact InstalledHedge.recognized_raw hd (le_refl _) (by omega) (by omega)

/-- Test the difference of two floored valuations by a single product
comparison. The remainder of the smaller numerator cannot be dropped. -/
theorem side_limit {x y d : ℕ} (h : y ≤ x) (hd : 0 < d) (k : ℕ) :
    ((x/d : ℕ) - (y/d : ℕ) : ℤ).natAbs ≤ k ↔
      (x-y) + y%d < (k+1)*d := by
  have hq : y / d ≤ x / d := Nat.div_le_div_right h
  have hm := Nat.mod_add_div y d
  rw [Nat.mul_comm d] at hm
  have step : ((x/d : ℕ) - (y/d : ℕ) : ℤ).natAbs ≤ k ↔ x/d < k+1+y/d := by omega
  rw [step, Nat.div_lt_iff_lt_mul hd, Nat.add_mul]
  omega

/-- Exactly when the controller suppresses a residual, including
observations outside the raw allowance. The lower valued leg contributes
its conversion remainder to the comparison. -/
theorem controller_iff (delta : ℤ)
    (reserve supply index unit other n d claim debt navAmount extra : ℕ) (hd : 0 < d) :
    let x := claim * other * n
    let y := debt * other * n
    let k := (ShareMove.allowance reserve supply index * other * n / d) + max (other*n/d) unit + 1
    VaultRounding.recognize delta ((↑(x / d) : ℤ) - ↑(y / d)) navAmount extra
      (VaultRounding.tolerance reserve supply index unit other n d) = 0 ↔
      delta.natAbs ≤ min (min (2^128-1) (10000 * 10^extra)) (navAmount / 1000000) ∨
      (max x y - min x y) + (min x y)%d < (k+1)*d := by
  dsimp only
  rw [VaultRounding.recognized_zero, ShareMove.allowance_eq, max_comm supply 1,
      Nat.add_comm (cdiv index _)]
  unfold VaultRounding.tolerance
  apply or_congr_right
  rcases le_total (debt * other * n) (claim * other * n) with h | h
  · rw [max_eq_left h, min_eq_right h, side_limit h hd]
  · have flip (a b : ℤ) : (a-b).natAbs = (b-a).natAbs := by omega
    rw [max_eq_right h, min_eq_left h, flip, side_limit h hd]

end Dusk.SettlementComposition
