import Mathlib.Tactic

/-!
# Machine semantics

Rust integers are modelled as natural numbers with an explicit width. The
release profile sets `overflow-checks = true`, so a plain `+`, `-` or `*` that
leaves its width panics. Only `wrapping_*` calls, `<<` and `as` casts drop bits.

`Res` keeps three outcomes apart, because they are different failures: a
returned value, an `Err(..)` the program chose, and a panic nobody chose. Both
of the last two revert the transaction. A wrong value does not.
-/

namespace Dusk

/-- Outcome of a Rust function. -/
inductive Res (α : Type) where
  /-- Returned a value. -/
  | ok : α → Res α
  /-- Returned `Err(..)`. -/
  | err : Res α
  /-- Overflow check, division by zero or index out of bounds. -/
  | panic : Res α
  deriving Repr, DecidableEq, Inhabited

namespace Res

instance : Monad Res where
  pure := .ok
  bind x f := match x with
    | .ok a => f a
    | .err => .err
    | .panic => .panic

@[simp] theorem pure_eq {α : Type} (a : α) : (pure a : Res α) = .ok a := rfl
@[simp] theorem ok_bind {α β : Type} (a : α) (f : α → Res β) : (Res.ok a >>= f) = f a := rfl
@[simp] theorem err_bind {α β : Type} (f : α → Res β) : ((Res.err : Res α) >>= f) = .err := rfl
@[simp] theorem panic_bind {α β : Type} (f : α → Res β) : ((Res.panic : Res α) >>= f) = .panic := rfl

theorem bind_eq_ok {α β : Type} {x : Res α} {f : α → Res β} {b : β} :
    (x >>= f) = .ok b ↔ ∃ a, x = .ok a ∧ f a = .ok b := by
  cases x <;> simp

end Res

/-- `require!(p, ..)`. -/
def require (p : Prop) [Decidable p] : Res Unit := if p then .ok () else .err

@[simp] theorem require_eq_ok {p : Prop} [Decidable p] {u : Unit} : require p = .ok u ↔ p := by
  unfold require; split <;> simp_all

theorem require_of {p : Prop} [Decidable p] (h : p) : require p = .ok () := by simp [require, h]

/-! ## Plain operators: panic on overflow -/

/-- `a + b` at width `w`. -/
def padd (w a b : ℕ) : Res ℕ := if a + b < 2 ^ w then .ok (a + b) else .panic
/-- `a - b` on unsigned integers. -/
def psub (a b : ℕ) : Res ℕ := if b ≤ a then .ok (a - b) else .panic
/-- `a * b` at width `w`. -/
def pmul (w a b : ℕ) : Res ℕ := if a * b < 2 ^ w then .ok (a * b) else .panic
/-- `a / b`. -/
def pdiv (a b : ℕ) : Res ℕ := if b = 0 then .panic else .ok (a / b)
/-- `a % b`. -/
def pmod (a b : ℕ) : Res ℕ := if b = 0 then .panic else .ok (a % b)

theorem padd_ok {w a b : ℕ} (h : a + b < 2 ^ w) : padd w a b = .ok (a + b) := by simp [padd, h]
theorem psub_ok {a b : ℕ} (h : b ≤ a) : psub a b = .ok (a - b) := by simp [psub, h]
theorem pmul_ok {w a b : ℕ} (h : a * b < 2 ^ w) : pmul w a b = .ok (a * b) := by simp [pmul, h]
theorem pdiv_ok {a b : ℕ} (h : b ≠ 0) : pdiv a b = .ok (a / b) := by simp [pdiv, h]
theorem pmod_ok {a b : ℕ} (h : b ≠ 0) : pmod a b = .ok (a % b) := by simp [pmod, h]

/-! ## `checked_*(..).ok_or(..)?`: error on overflow -/

/-- `a.checked_add(b).ok_or(..)?`. -/
def cadd (w a b : ℕ) : Res ℕ := if a + b < 2 ^ w then .ok (a + b) else .err
/-- `a.checked_sub(b).ok_or(..)?`. -/
def csub (a b : ℕ) : Res ℕ := if b ≤ a then .ok (a - b) else .err
/-- `a.checked_mul(b).ok_or(..)?`. -/
def cmul (w a b : ℕ) : Res ℕ := if a * b < 2 ^ w then .ok (a * b) else .err

theorem cadd_ok {w a b : ℕ} (h : a + b < 2 ^ w) : cadd w a b = .ok (a + b) := by simp [cadd, h]
theorem csub_ok {a b : ℕ} (h : b ≤ a) : csub a b = .ok (a - b) := by simp [csub, h]
theorem cmul_ok {w a b : ℕ} (h : a * b < 2 ^ w) : cmul w a b = .ok (a * b) := by simp [cmul, h]

theorem cadd_err {w a b : ℕ} (h : ¬ a + b < 2 ^ w) : cadd w a b = .err := by simp [cadd, h]
theorem csub_err {a b : ℕ} (h : ¬ b ≤ a) : csub a b = .err := by simp [csub, h]
theorem cmul_err {w a b : ℕ} (h : ¬ a * b < 2 ^ w) : cmul w a b = .err := by simp [cmul, h]

theorem cadd_eq_ok {w a b c : ℕ} : cadd w a b = .ok c ↔ a + b < 2 ^ w ∧ c = a + b := by
  unfold cadd; split <;> simp_all [eq_comm]
theorem csub_eq_ok {a b c : ℕ} : csub a b = .ok c ↔ b ≤ a ∧ c = a - b := by
  unfold csub; split <;> simp_all [eq_comm]
theorem cmul_eq_ok {w a b c : ℕ} : cmul w a b = .ok c ↔ a * b < 2 ^ w ∧ c = a * b := by
  unfold cmul; split <;> simp_all [eq_comm]

/-! ## Operators that drop bits silently -/

/-- `a << k`: bits above the width are lost. -/
def shl (w a k : ℕ) : ℕ := a * 2 ^ k % 2 ^ w
/-- `a.wrapping_add(b)`. -/
def wadd (w a b : ℕ) : ℕ := (a + b) % 2 ^ w
/-- `a.wrapping_mul(b)`. -/
def wmul (w a b : ℕ) : ℕ := a * b % 2 ^ w
/-- `a.wrapping_sub(b)` for operands below `2 ^ w`. -/
def wsub (w a b : ℕ) : ℕ := (a + 2 ^ w - b) % 2 ^ w

/-! Powers of two as literals, so that linear arithmetic closes side goals. -/
theorem p32 : (2 : ℕ) ^ 32 = 4294967296 := by norm_num
theorem p64 : (2 : ℕ) ^ 64 = 18446744073709551616 := by norm_num
theorem p128 : (2 : ℕ) ^ 128 = 340282366920938463463374607431768211456 := by norm_num

theorem shl_of_lt {w a k : ℕ} (h : a * 2 ^ k < 2 ^ w) : shl w a k = a * 2 ^ k := Nat.mod_eq_of_lt h

end Dusk
