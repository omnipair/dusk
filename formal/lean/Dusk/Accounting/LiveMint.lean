import Dusk.Accounting.EntryCheck

/-! Whole-receipt bounds for the live and principal cohorts. All inputs are
in parts, at one mark. The bound is independent of convergence. -/
namespace Dusk.EntryCheck
set_option maxHeartbeats 1800000

def SafeMint (P H A B U F L D m : ℕ) : Prop :=
  (H*A+F*P)*(P+m)*(H+m) ≤ P*H*(B*(H+m)+(F+L)*(P+m)) ∧
  m*(U*(H+m)+(F+L)*(P+m)) ≤ D*(P+m)*(H+m)

theorem starts_safe {P H A B U F L D : ℕ} (hp : H ≤ P) (g : A ≤ B+L) :
    SafeMint P H A B U F L D 0 := by
  constructor
  · linarith only [Nat.mul_le_mul_left (P*H*H) g, Nat.mul_le_mul_left (P*H*L) hp]
  · simp

theorem payout_line {H r m R Y X C : ℕ} (h : 0 < H)
    (hx : Y*r*r ≤ X*(H+r)*(H+r)) (hc : Y*R ≤ C*(H+r)) :
    Y*m*R*(H+r) ≤ (X*R*(H+r) + m*C*H)*(H+m) := by
  have sq : 2*r*m ≤ m*m+r*r := by
    rcases le_total m r with a|a
    · obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le a
      linarith only [Nat.zero_le (k*k)]
    · obtain ⟨k, rfl⟩ := Nat.exists_eq_add_of_le a
      linarith only [Nat.zero_le (k*k)]
  apply Nat.le_of_mul_le_mul_right _ (show 0 < H+r by omega)
  linarith only [Nat.mul_le_mul_left (Y*R*H) sq, Nat.mul_le_mul_left (R*(H+m)) hx,
    Nat.mul_le_mul_left (H*m*(H+m)) hc]

theorem credits {H G L X R : ℕ} (h : 0 < H)
    (pos : 0 < G + (L-X)*R/H - cdiv ((X-L)*R) H) :
    (G + (L-X)*R/H - cdiv ((X-L)*R) H)*H + X*R ≤ G*H + L*R := by
  have cancel := congrArg (fun v => v*H) (Nat.sub_add_cancel
    (show cdiv ((X-L)*R) H ≤ G + (L-X)*R/H by omega))
  have bal := congrArg (fun v => v*R) (show (L-X)+X = (X-L)+L by omega)
  linarith only [cancel, bal, (Ownership.floor_bounds ((L-X)*R) h).1,
    (Ownership.ceil_bounds ((X-L)*R) h).1]

theorem line_safe {P H A B U F L D m R T X C : ℕ} (t : 0 < T) (pr : P = H+R)
    (line : (F+L)*m*R*T ≤ (X*R*T + m*C*H)*(H+m))
    (old : m*(A*H+F*P)*T + m*C*P*H + X*R*P*T + A*P*H*T ≤
      (B+L)*P*H*T + L*R*P*T)
    (new : m*(U+F+L)*T + m*C*H + X*R*T ≤ D*(P+m)*T) :
    SafeMint P H A B U F L D m := by
  subst P
  constructor
  · apply Nat.le_of_mul_le_mul_right _ t
    linarith only [Nat.mul_le_mul_left (H+m) old, Nat.mul_le_mul_left (H+R) line]
  · apply Nat.le_of_mul_le_mul_right _ t
    linarith only [Nat.mul_le_mul_left (H+m) new, line]

theorem step_safe {P H A B U F L paid r : ℕ}
    (h : 0 < H) (hp : H ≤ P) (g : A ≤ B+L)
    (prior : SafeMint P H A B U F L (min (B+L-A) paid) r) :
    SafeMint P H A B U F L (min (B+L-A) paid) (refineMint P H A B U F L paid r) := by
  let R := P-H
  let G := B+L-A
  let D := min G paid
  let T := H+r
  let X := cdiv (cdiv ((F+L)*r) T*r) T
  let C := cdiv ((F+L)*R) T
  let a := G + (L-X)*R/H - cdiv ((X-L)*R) H
  let b := D - cdiv (X*R) P
  let u := A + cdiv (F*P) H + cdiv (C*P) T
  let v := U+(F+L)-D + cdiv (C*H) T
  let m := min (a*P/u) (b*P/v)
  change SafeMint P H A B U F L D (max r m)
  rcases le_total m r with le|le
  · rw [max_eq_left le]
    exact prior
  rw [max_eq_right le]
  by_cases zero : m = 0
  · rw [zero]; exact starts_safe hp g
  have p : 0 < P := by omega
  have t : 0 < T := by unfold T; omega
  have m1 : m ≤ a*P/u := min_le_left _ _
  have m2 : m ≤ b*P/v := min_le_right _ _
  have ha : 0 < a := by
    by_contra! hn
    have e : a = 0 := by omega
    simp [e] at m1
    omega
  have hb : 0 < b := by
    by_contra! hn
    have e : b = 0 := by omega
    simp [e] at m2
    omega
  have aa := credits (G := G) (L := L) (X := X) (R := R) h ha
  have bb : b*P + X*R ≤ D*P := by
    have e : b + cdiv (X*R) P = D := by unfold b at *; omega
    linarith only [congrArg (fun v => v*P) e,(Ownership.ceil_bounds (X*R) p).1]
  have cost1 := (Nat.mul_le_mul_right u m1).trans (Nat.div_mul_le_self _ _)
  have cost2 := (Nat.mul_le_mul_right v m2).trans (Nat.div_mul_le_self _ _)
  have hx : (F+L)*r*r ≤ X*T*T := by
    unfold X
    linarith only [Nat.mul_le_mul_right r (Ownership.ceil_bounds ((F+L)*r) t).1,
      Nat.mul_le_mul_right T (Ownership.ceil_bounds (cdiv ((F+L)*r) T*r) t).1]
  have hc : (F+L)*R ≤ C*T := (Ownership.ceil_bounds _ t).1
  have pr : P = H+R := by unfold R; omega
  refine line_safe t pr (payout_line (m:=m) h hx hc) ?_ ?_
  · unfold u at cost1
    have ge : G + A = B+L := Nat.sub_add_cancel g
    change a*H + X*R ≤ G*H + L*R at aa
    linarith only [Nat.mul_le_mul_left (P*T) aa, congrArg (fun n => n*P*H*T) ge,
      Nat.mul_le_mul_left (H*T) cost1, Nat.mul_le_mul_left (m*T) (Ownership.ceil_bounds (F*P) h).1,
      Nat.mul_le_mul_left (m*H) (Ownership.ceil_bounds (C*P) t).1]
  · unfold v at cost2
    have ge : U+(F+L) ≤ U+(F+L)-D+D := by omega
    linarith only [Nat.mul_le_mul_left T bb, Nat.mul_le_mul_left T cost2,
      Nat.mul_le_mul_left m (Ownership.ceil_bounds (C*H) t).1, Nat.mul_le_mul_left (m*T) ge]

theorem repeat_safe {P H A B U F L paid : ℕ}
    (h : 0 < H) (hp : H ≤ P) (g : A ≤ B+L) (bu : B ≤ U) :
    SafeMint P H A B U F L (min (B+L-A) paid) (repeatMint P H A B U F L paid) := by
  let D := min (B+L-A) paid
  let m := D*P/(U+F+L-D)
  unfold repeatMint
  dsimp only
  split
  · rename_i easy
    change SafeMint P H A B U F L D m
    have cost : m*(U+F+L-D) ≤ D*P := Nat.div_mul_le_self _ _
    have c : m*(U+F+L) ≤ D*(P+m) := by
      linarith only [cost,Nat.mul_le_mul_left m (show U+F+L ≤ U+F+L-D+D by omega)]
    have dg : D+A ≤ B+L := by unfold D; omega
    rcases easy with e|e
    · subst P
      constructor
      · linarith only [Nat.mul_le_mul_left (H*(H+m)) c,
          Nat.mul_le_mul_left (H*(H+m)*(H+m)) dg, Nat.mul_le_mul_left (m*H*(H+m)) bu]
      · linarith only [Nat.mul_le_mul_left (H+m) c]
    · obtain ⟨rfl,rfl⟩ := Nat.add_eq_zero_iff.mp e
      constructor
      · linarith only [Nat.mul_le_mul_left (H*(H+m)) c,
          Nat.mul_le_mul_left (H*(H+m)*(P+m)) dg, Nat.mul_le_mul_left (m*H*(H+m)) bu]
      · linarith only [Nat.mul_le_mul_left (H+m) c]
  · exact step_safe h hp g (step_safe h hp g (step_safe h hp g (starts_safe hp g)))

/-- Transfer the integer bounds to the actual fractional principal and fee values.
All three inputs refer to the same mark. This is a receipt valuation result,
independent of any later fee publication or per-wallet token transfer. -/
theorem exact_protection {P H A B U F L paid : ℕ} {a b f : ℚ}
    (h : 0 < H) (hp : H ≤ P) (g : A ≤ B+L) (bu : B ≤ U)
    (ha : a ≤ A) (hb : (B : ℚ) ≤ b) (hu : b ≤ U) (hf : f ≤ F) :
    let m : ℚ := repeatMint P H A B U F L paid
    H*a/P + f ≤ H*b/(P+m) + H*(f+L)/(H+m) ∧
      m*b/(P+m) + m*(f+L)/(H+m) ≤ ((min (B+L-A) paid : ℕ) : ℚ) := by
  let n := repeatMint P H A B U F L paid
  let D := min (B+L-A) paid
  have rights : SafeMint P H A B U F L D n := repeat_safe h hp g bu
  have hh : (0:ℚ) < H := by exact_mod_cast h
  have pp : (0:ℚ) < P := by exact_mod_cast h.trans_le hp
  have z : (0:ℚ) ≤ n := by positivity
  have old : (H:ℚ)*A/P + F ≤ (H:ℚ)*B/(P+(n:ℚ)) + (H:ℚ)*(F+(L:ℚ))/(H+(n:ℚ)) := by
    rw [live_iff pp hh z]
    exact_mod_cast rights.1
  have entrant : (n:ℚ)*U/(P+(n:ℚ)) + (n:ℚ)*(F+(L:ℚ))/(H+(n:ℚ)) ≤ D := by
    rw [new_iff pp hh z]
    exact_mod_cast rights.2
  constructor
  · exact conservative_live pp hh z ha hb hf le_rfl old
  · have main := div_le_div_of_nonneg_right (mul_le_mul_of_nonneg_left hu z)
      (add_nonneg pp.le z)
    have extra := div_le_div_of_nonneg_right
      (mul_le_mul_of_nonneg_left (add_le_add_left hf (L:ℚ)) z) (add_nonneg hh.le z)
    exact (add_le_add main extra).trans entrant

end Dusk.EntryCheck
