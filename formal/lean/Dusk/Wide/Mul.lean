import Dusk.Arithmetic.Native
import Mathlib.Data.List.GetD
import Mathlib.Data.Nat.Digits.Lemmas

/-!
# `wide_product` and `mul_u512`

A `U512` is modelled by its value. `Nat.digits (2 ^ 64)` lists exactly the
significant limbs that `significant_limbs` counts, least significant first.
-/

namespace Dusk

local notation "W" => (2 ^ 64 : ℕ)

/-- Digits are in range for the base. -/
def InBase (b : ℕ) (l : List ℕ) : Prop := ∀ x ∈ l, x < b

theorem inBase_cons {b x : ℕ} {l : List ℕ} : InBase b (x :: l) ↔ x < b ∧ InBase b l := by
  simp [InBase]

theorem inBase_append {b : ℕ} {l r : List ℕ} : InBase b (l ++ r) ↔ InBase b l ∧ InBase b r := by
  simp only [InBase, List.mem_append]
  constructor
  · exact fun h => ⟨fun x hx => h x (Or.inl hx), fun x hx => h x (Or.inr hx)⟩
  · rintro ⟨h1, h2⟩ x (hx | hx)
    · exact h1 x hx
    · exact h2 x hx

theorem ofDigits_replicate_zero (b k : ℕ) : Nat.ofDigits b (List.replicate k 0) = 0 := by
  induction k with
  | zero => rfl
  | succ k ih => rw [List.replicate_succ, Nat.ofDigits_cons, ih, mul_zero, add_zero]

theorem ofDigits_lt {b : ℕ} {l : List ℕ} (h : InBase b l) :
    Nat.ofDigits b l < b ^ l.length := by
  induction l with
  | nil => simp
  | cons x l ih =>
    obtain ⟨hx, hl⟩ := inBase_cons.1 h
    have := ih hl
    rw [Nat.ofDigits_cons, List.length_cons, pow_succ]
    calc x + b * Nat.ofDigits b l < b + b * Nat.ofDigits b l := by omega
      _ = b * (Nat.ofDigits b l + 1) := by ring
      _ ≤ b * b ^ l.length := Nat.mul_le_mul_left _ this
      _ = b ^ l.length * b := by ring

/-- Carrying `q` from the lowest digit into the rest of a row. -/
theorem carry_assemble {b d out pw c left right rhs old window carry q : ℕ}
    (hrest : out + pw * c = left * rhs + window + q) (hdigit : d + b * q = left * right + old + carry) :
    d + b * out + pw * b * c = left * (right + b * rhs) + (old + b * window) + carry := by
  calc d + b * out + pw * b * c = d + b * (out + pw * c) := by ring
    _ = (d + b * q) + b * (left * rhs + window) := by rw [hrest]; ring
    _ = _ := by rw [hdigit]; ring

/-- One inner pass: `product[i + j] += left * rhs[j] + carry` over a window of
the product, returning the new window and the final carry. -/
def mulRow (left : ℕ) : List ℕ → List ℕ → ℕ → Res (List ℕ × ℕ)
  | right :: rhs, old :: window, carry =>
    wideningMul left right >>= fun wide =>
    let sum := wadd 64 (wide % W) old
    let first := (wide % W + old) / W
    let second := (sum + carry) / W
    padd 64 (wide / W) first >>= fun c =>
    padd 64 c second >>= fun c =>
    mulRow left rhs window c >>= fun rest => .ok (wadd 64 sum carry :: rest.1, rest.2)
  | _, _, carry => .ok ([], carry)

theorem mulRow_eq {left : ℕ} (hl : left < W) : ∀ (rhs window : List ℕ) (carry : ℕ),
    rhs.length = window.length → InBase W rhs → InBase W window → carry < W →
    ∃ out c, mulRow left rhs window carry = .ok (out, c) ∧ InBase W out ∧ c < W ∧
      out.length = rhs.length ∧
      Nat.ofDigits W out + W ^ rhs.length * c
        = left * Nat.ofDigits W rhs + Nat.ofDigits W window + carry := by
  intro rhs
  induction rhs with
  | nil =>
    intro window carry hlen _ _ hc
    have : window = [] := List.length_eq_zero_iff.1 hlen.symm
    subst this
    exact ⟨[], carry, by unfold mulRow; rfl, by simp [InBase], hc, rfl, by simp⟩
  | cons right rhs ih =>
    intro window carry hlen hr hw hc
    cases window with
    | nil => simp at hlen
    | cons old window =>
      obtain ⟨hr0, hr⟩ := inBase_cons.1 hr
      obtain ⟨hw0, hw⟩ := inBase_cons.1 hw
      have hprod : left * right ≤ (W - 1) * (W - 1) := Nat.mul_le_mul (by omega) (by omega)
      have hsq : (W - 1) * (W - 1) + (W - 1) + (W - 1) = W * W - 1 := by norm_num
      have hcarry : (left * right + old + carry) / W < W := by
        rw [Nat.div_lt_iff_lt_mul (by positivity)]
        have : 0 < W * W := by positivity
        omega
      -- The two single-bit carries are the carry of the three-term sum.
      have hsplit : left * right / W + (left * right % W + old) / W
          + ((left * right % W + old) % W + carry) / W = (left * right + old + carry) / W := by
        rw [p64]; omega
      have hdigit : ((left * right % W + old) % W + carry) % W
          = (left * right + old + carry) % W := by
        rw [p64]; omega
      obtain ⟨out, c, hrun, hout, hc', hlen', hval⟩ := ih window _ (by simpa using hlen) hr hw hcarry
      refine ⟨(left * right + old + carry) % W :: out, c, ?_, ?_, hc', by simp [hlen'], ?_⟩
      · unfold mulRow
        rw [wideningMul_eq hl hr0, Res.ok_bind]
        dsimp only [wadd]
        rw [padd_ok (by omega), Res.ok_bind, padd_ok (by omega), Res.ok_bind, hsplit, hrun,
          Res.ok_bind, hdigit]
      · exact inBase_cons.2 ⟨Nat.mod_lt _ (by positivity), hout⟩
      · have hdm := Nat.mod_add_div (left * right + old + carry) W
        generalize (left * right + old + carry) % W = d at *
        generalize (left * right + old + carry) / W = q at *
        rw [Nat.ofDigits_cons, Nat.ofDigits_cons, Nat.ofDigits_cons, List.length_cons, pow_succ]
        exact carry_assemble hval hdm

/-- The outer loop. `window` is `product[i .. i + rhs.len()]`; the lowest limb
of each row is final, and the row's carry is the next window's top limb. -/
def mulRows (rhs : List ℕ) : List ℕ → List ℕ → Res (List ℕ)
  | [], window => .ok window
  | left :: lhs, window =>
    mulRow left rhs window 0 >>= fun row =>
    match row.1 ++ [row.2] with
    | [] => .panic
    | low :: next => mulRows rhs lhs next >>= fun rest => .ok (low :: rest)

theorem mulRows_eq {rhs : List ℕ} (hr : InBase W rhs) : ∀ (lhs window : List ℕ),
    InBase W lhs → InBase W window → rhs.length = window.length →
    ∃ out, mulRows rhs lhs window = .ok out ∧ InBase W out ∧
      out.length = lhs.length + rhs.length ∧
      Nat.ofDigits W out = Nat.ofDigits W lhs * Nat.ofDigits W rhs + Nat.ofDigits W window := by
  intro lhs
  induction lhs with
  | nil =>
    intro window _ hw hlen
    exact ⟨window, by unfold mulRows; rfl, hw, by simp [hlen], by simp⟩
  | cons left lhs ih =>
    intro window hl hw hlen
    obtain ⟨hl0, hl⟩ := inBase_cons.1 hl
    obtain ⟨row, c, hrun, hrow, hc, hlen', hval⟩ :=
      mulRow_eq hl0 rhs window 0 hlen hr hw (by positivity)
    have hbase : InBase W (row ++ [c]) := inBase_append.2 ⟨hrow, by simpa [InBase] using hc⟩
    have hv : Nat.ofDigits W (row ++ [c]) = left * Nat.ofDigits W rhs + Nat.ofDigits W window := by
      rw [Nat.ofDigits_append, Nat.ofDigits_singleton, hlen', hval, add_zero]
    have hln : (row ++ [c]).length = rhs.length + 1 := by simp [hlen']
    unfold mulRows
    rw [hrun, Res.ok_bind]
    dsimp only
    generalize hz : row ++ [c] = z at *
    cases z with
    | nil => simp at hln
    | cons low next =>
      obtain ⟨hlow, hnext⟩ := inBase_cons.1 hbase
      obtain ⟨out, hrun', hout, hlen'', hval'⟩ := ih next hl hnext (by simpa using hln.symm)
      refine ⟨low :: out, by dsimp only; rw [hrun', Res.ok_bind], inBase_cons.2 ⟨hlow, hout⟩, ?_, ?_⟩
      · rw [List.length_cons, hlen'', List.length_cons]; simp only [List.length_cons] at hln; omega
      · rw [Nat.ofDigits_cons] at hv
        simp only [Nat.ofDigits_cons]
        rw [hval', mul_add, ← add_assoc]
        calc low + W * (Nat.ofDigits W lhs * Nat.ofDigits W rhs) + W * Nat.ofDigits W next
            = (low + W * Nat.ofDigits W next) + W * (Nat.ofDigits W lhs * Nat.ofDigits W rhs) := by
              ring
          _ = _ := by rw [hv]; ring

/-! ## `wide_product` -/

/-- `wide_product`, on two limbs per operand. The narrow path is
`widening_mul_u64` alone. -/
def wideProduct (lhs rhs : ℕ) : Res ℕ :=
  if lhs < W ∧ rhs < W then wideningMul lhs rhs
  else mulRows [rhs % W, rhs / W] [lhs % W, lhs / W] [0, 0] >>= fun p => .ok (Nat.ofDigits W p)

/-- `wide_product` is the exact 256-bit product of any two `u128` values. -/
theorem wideProduct_eq {a b : ℕ} (ha : a < 2 ^ 128) (hb : b < 2 ^ 128) :
    wideProduct a b = .ok (a * b) := by
  unfold wideProduct
  by_cases h : a < W ∧ b < W
  · rw [ite_eq_left h, wideningMul_eq h.1 h.2]
  have limbs : ∀ x : ℕ, x < 2 ^ 128 → InBase W [x % W, x / W] := by
    intro x hx
    have h1 : x % W < W := Nat.mod_lt _ (by positivity)
    have h2 : x / W < W := by
      rw [Nat.div_lt_iff_lt_mul (by positivity), ← pow_add]; exact hx
    simp only [InBase, List.mem_cons, List.not_mem_nil, or_false]
    rintro y (rfl | rfl) <;> assumption
  have value : ∀ x : ℕ, Nat.ofDigits W [x % W, x / W] = x := by
    intro x
    rw [Nat.ofDigits_cons, Nat.ofDigits_singleton]; exact Nat.mod_add_div x W
  obtain ⟨out, hrun, -, -, hval⟩ := mulRows_eq (limbs b hb) [a % W, a / W] [0, 0] (limbs a ha)
    (by simp [InBase]) rfl
  have hz : Nat.ofDigits W [0, 0] = 0 := ofDigits_replicate_zero W 2
  rw [ite_eq_right h, hrun, Res.ok_bind, hval, value, value, hz, add_zero]

/-! ## `mul_u512` -/

/-- `mul_u512`. The outer `Res` holds panics, the option is the Rust one. -/
def mulU512 (a b : ℕ) : Res (Option ℕ) :=
  let lhs := Nat.digits W a
  let rhs := Nat.digits W b
  if lhs.length = 0 ∨ rhs.length = 0 then .ok (some 0)
  else if 9 < lhs.length + rhs.length then .ok none
  else mulRows rhs lhs (List.replicate rhs.length 0) >>= fun product =>
    if product.getD 8 0 ≠ 0 then .ok none else .ok (some (Nat.ofDigits W (product.take 8)))

theorem digits_inBase {b : ℕ} (hb : 1 < b) (n : ℕ) : InBase b (Nat.digits b n) :=
  fun _ h => Nat.digits_lt_base hb h

/-- `mul_u512` returns the exact product when it fits 512 bits and `None`
otherwise. It never panics. -/
theorem mulU512_eq (a b : ℕ) :
    mulU512 a b = .ok (if a * b < 2 ^ 512 then some (a * b) else none) := by
  have hW : 1 < W := by norm_num
  have h512 : (2 : ℕ) ^ 512 = W ^ 8 := by rw [← pow_mul]
  unfold mulU512
  dsimp only
  by_cases h0 : (Nat.digits W a).length = 0 ∨ (Nat.digits W b).length = 0
  · rw [ite_eq_left h0]
    have : a = 0 ∨ b = 0 := by
      rcases h0 with h | h
      · exact Or.inl (Nat.digits_eq_nil_iff_eq_zero.1 (List.length_eq_zero_iff.1 h))
      · exact Or.inr (Nat.digits_eq_nil_iff_eq_zero.1 (List.length_eq_zero_iff.1 h))
    have h : a * b = 0 := by rcases this with rfl | rfl <;> simp
    rw [h, ite_eq_left (by positivity)]
  rw [ite_eq_right h0]
  rw [not_or] at h0
  have ha : a ≠ 0 := by rintro rfl; simp at h0
  have hb : b ≠ 0 := by rintro rfl; simp at h0
  have low : ∀ x : ℕ, x ≠ 0 → W ^ ((Nat.digits W x).length - 1) ≤ x := by
    intro x hx
    have := Nat.base_pow_length_digits_le' (W - 2) x hx
    have e : W - 2 + 2 = W := by norm_num
    rw [e] at this
    obtain ⟨k, hk⟩ : ∃ k, (Nat.digits W x).length = k + 1 :=
      ⟨(Nat.digits W x).length - 1, by
        have : (Nat.digits W x).length ≠ 0 := by
          rw [Ne, List.length_eq_zero_iff, Nat.digits_eq_nil_iff_eq_zero]; exact hx
        omega⟩
    rw [hk, pow_succ] at this
    rw [hk, Nat.add_sub_cancel]
    have : W ^ k * W ≤ x * W := by linarith [this, mul_comm W x]
    exact Nat.le_of_mul_le_mul_right this (by positivity)
  by_cases h9 : 9 < (Nat.digits W a).length + (Nat.digits W b).length
  · rw [ite_eq_left h9]
    have hbig : ¬ a * b < 2 ^ 512 := by
      rw [not_lt, h512]
      calc W ^ 8 ≤ W ^ ((Nat.digits W a).length - 1 + ((Nat.digits W b).length - 1)) :=
            Nat.pow_le_pow_right (by positivity) (by omega)
        _ = W ^ ((Nat.digits W a).length - 1) * W ^ ((Nat.digits W b).length - 1) := pow_add _ _ _
        _ ≤ a * b := Nat.mul_le_mul (low a ha) (low b hb)
    rw [ite_eq_right hbig]
  rw [ite_eq_right h9]
  obtain ⟨out, hrun, hout, hlen, hval⟩ := mulRows_eq (digits_inBase hW b) (Nat.digits W a)
    (List.replicate (Nat.digits W b).length 0) (digits_inBase hW a)
    (by intro x hx; rw [List.eq_of_mem_replicate hx]; positivity) (by simp)
  rw [hrun, Res.ok_bind]
  rw [Nat.ofDigits_digits, Nat.ofDigits_digits, ofDigits_replicate_zero, add_zero] at hval
  -- Split off the ninth limb.
  have hsplit : Nat.ofDigits W (out.take 8) + W ^ 8 * out.getD 8 0 = a * b := by
    rw [← hval]
    conv_rhs => rw [← List.take_append_drop 8 out, Nat.ofDigits_append]
    by_cases hl8 : out.length ≤ 8
    · rw [List.drop_eq_nil_of_le hl8, List.getD_eq_default _ _ hl8]; simp
    · have hl9 : out.length = 9 := by omega
      have : out.drop 8 = [out.getD 8 0] := by
        rw [List.drop_eq_getElem_cons (by omega), List.drop_eq_nil_of_le (by omega),
          List.getD_eq_getElem _ _ (by omega)]
      rw [this, Nat.ofDigits_singleton, List.length_take, hl9]; rfl
  have htake : Nat.ofDigits W (out.take 8) < W ^ 8 := by
    refine lt_of_lt_of_le (ofDigits_lt fun x hx => hout x (List.mem_of_mem_take hx)) ?_
    exact Nat.pow_le_pow_right (by positivity) (by rw [List.length_take]; omega)
  rw [h512]
  by_cases h8 : out.getD 8 0 = 0
  · rw [h8, mul_zero, add_zero] at hsplit
    rw [ite_eq_right (not_not.2 h8), hsplit, ite_eq_left (by rw [← hsplit]; exact htake)]
  · have : ¬ a * b < W ^ 8 := by
      rw [not_lt, ← hsplit]
      calc W ^ 8 = W ^ 8 * 1 := (mul_one _).symm
        _ ≤ W ^ 8 * out.getD 8 0 := Nat.mul_le_mul_left _ (Nat.one_le_iff_ne_zero.2 h8)
        _ ≤ _ := Nat.le_add_left _ _
    rw [ite_eq_left h8, ite_eq_right this]

end Dusk
