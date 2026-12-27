import Dusk.Curve.Root
import Dusk.Curve.Quote
import Dusk.Curve.Geometry

/-!
# The native curve, from configuration to quotes

`prepare_concentrated_cache_and_geometry_at_point` solves the scale of the curve through a
pair of reserves and floors its layers into the integer geometry a quote runs on. This file
is that function as a whole: which region it expects, the order in which it tries the
others, and what it does when rounding puts the point next door.

Regions are numbered from the highest price down, so a curve without layers has region 0,
one band has regions 0 to 2 and a band with a fade 0 to 4.
-/

namespace Dusk

/-- The floor root by the quadratic formula. `rootFloor_sound` and uniqueness make it the
program's result whenever the program returns one. -/
def Quadratic.floorRoot (e : Quadratic) : ℕ :=
  let root := Nat.sqrt (e.linear * e.linear + 4 * (e.q * e.c))
  (if e.negativeLinear then root + e.linear else root - e.linear) / (e.q + e.q)

theorem Quadratic.floorRoot_spec {e : Quadratic} (hq : 0 < e.q) : e.IsFloorRoot e.floorRoot := by
  have hroot : e.linear ≤ Nat.sqrt (e.linear * e.linear + 4 * (e.q * e.c)) := by
    rw [Nat.le_sqrt]; omega
  have hd : ((e.linear * e.linear + 4 * (e.q * e.c) : ℕ) : ℤ) = e.b ^ 2 + 4 * e.q * e.c := by
    have hb : e.b ^ 2 = (e.linear : ℤ) * e.linear := by unfold Quadratic.b; split <;> ring
    rw [hb]; push_cast; ring
  unfold floorRoot
  dsimp only
  refine fallback_isFloorRoot hq hd ?_
  unfold Quadratic.b
  split
  · push_cast; ring
  · push_cast [Nat.cast_sub hroot]; ring

theorem Quadratic.rootFloor_eq {e : Quadratic} {estimate : ℕ → Option ℕ} {r : ℕ} (hq : 0 < e.q)
    (hc : 0 < e.c) (h : e.rootFloor estimate = .ok r) : r = e.floorRoot :=
  (rootFloor_sound hq hc h).unique (floorRoot_spec hq)

/-- `ConcentratedSignedReserve` of an integer claim. -/
def Signed.ofInt (z : ℤ) : Signed := ⟨decide (z < 0), z.natAbs⟩

namespace Native

/-- `ConcentratedCurveParameters`. -/
structure Parameters where
  amplification : ℕ
  core : ℕ
  fade : ℕ

namespace Parameters

variable (p : Parameters)

/-- `sqrt_ratio_nad (width_ratio_nad bps)`. -/
def width (bps : ℕ) : ℕ := Nat.sqrt ((shareScale + shareScale * bps / 10000) * shareScale)
def coreWidth : ℕ := width p.core
def outerWidth : ℕ := width (p.core + p.fade)

def averageInverse : ℕ :=
  if p.fade = 0 then shareScale * shareScale / p.coreWidth
  else (shareScale * shareScale / p.coreWidth + shareScale * shareScale / p.outerWidth) / 2

/-- The concentrated part of `liquidity_shares_nad`. -/
def share : ℕ :=
  if p.amplification = shareScale then 0
  else (shareScale - shareScale * shareScale / p.amplification) * shareScale / p.averageInverse

/-- `validate`, without the caller's limit on the amplification. -/
def Valid : Prop :=
  if p.amplification = shareScale then p.core = 0 ∧ p.fade = 0
  else shareScale < p.amplification ∧ 0 < p.core ∧ p.core + p.fade < 2 ^ 16 ∧
    p.share + shareScale / 10000 ≤ shareScale ∧ 0 < p.share ∧ (0 < p.fade → 2 ≤ p.share)

instance : Decidable p.Valid := by unfold Valid; infer_instance

end Parameters

/-- Integer geometry of any shape. -/
structure Geometry where
  /-- Reserves where two regions meet, from the highest price down. -/
  boundaries : List (ℕ × ℕ)
  /-- What a region takes off both reserves before its constant product. -/
  claims : List (ℤ × ℤ)
  /-- Liquidity of each region's constant product. -/
  active : List ℕ

/-- Reserves a layer holds at the square-root price `q`. -/
def layerAt (k : IntLayer) (q : ℕ) : ℕ × ℕ :=
  if q ≤ k.lower then (k.baseAt k.lower - k.baseAt k.upper, 0)
  else if k.upper ≤ q then (0, k.quoteAt k.upper - k.quoteAt k.lower)
  else (k.baseAt q - k.baseAt k.upper, k.quoteAt q - k.quoteAt k.lower)

namespace Geometry

/-- No layer: one region and no claims. -/
def cpmm (liquidity : ℕ) : Geometry := ⟨[], [(0, 0)], [liquidity]⟩

/-- One band. Its constructor also needs positive offsets and quote inventory. -/
def ofBand (g : OneBand) : Geometry where
  boundaries := [(g.upperBase, g.upperInnerQuote - g.quoteOffset), (g.lowerBase, g.lowerQuote)]
  claims := [(0, g.quoteInventory), (-(g.baseOffset : ℤ), -(g.quoteOffset : ℤ)), (g.baseInventory, 0)]
  active := [g.t, g.t + g.c, g.t]

/-- `nested_point_at_sqrt_price`. -/
def pointIn (tail : ℕ) (core shoulder : IntLayer) (q : ℕ) : ℕ × ℕ :=
  (tail * sqrtScale / q + (layerAt core q).1 + (layerAt shoulder q).1,
    tail * q / sqrtScale + (layerAt core q).2 + (layerAt shoulder q).2)

def ofLayers (tail : ℕ) (core shoulder : IntLayer) : Geometry where
  boundaries := [shoulder.upper, core.upper, core.lower, shoulder.lower].map (pointIn tail core shoulder)
  claims := (List.range 5).map fun i =>
    (core.baseClaim (sides i).1 + shoulder.baseClaim (sides i).2,
      core.quoteClaim (sides i).1 + shoulder.quoteClaim (sides i).2)
  active := [tail, tail + shoulder.L, tail + shoulder.L + core.L, tail + shoulder.L, tail]

variable (g : Geometry)

def claim (i : ℕ) : ℤ × ℤ := g.claims.getD i (0, 0)

/-- `branch`: the region of a point, by its base reserve. -/
def region (x : ℕ) : ℕ :=
  match g.boundaries with
  | [upper, lower] => if lower.1 ≤ x then 2 else if x ≤ upper.1 then 0 else 1
  | boundaries => (boundaries.takeWhile fun b => b.1 < x).length

/-- The region expected from the reserve ratio alone. -/
def preferred (x y : ℕ) : ℕ :=
  match g.boundaries with
  | [upper, lower] => if upper.2 * x ≤ y * upper.1 then 0 else if lower.2 * x < y * lower.1 then 1 else 2
  | boundaries => (boundaries.takeWhile fun b => y * b.1 < b.2 * x).length

/-- The geometry as a swap of base for quote sees it. -/
def baseIn : Directed := ⟨g.boundaries.map Prod.fst, g.claim⟩
/-- And as a swap of quote for base does, with regions counted from the lowest price up. -/
def quoteIn : Directed :=
  ⟨(g.boundaries.map Prod.snd).reverse, fun i => (g.claim (g.boundaries.length - i)).swap⟩

/-- `effective_reserves`. -/
def effective (i x y : ℕ) : Option (ℕ × ℕ) :=
  let a := (x : ℤ) - (g.claim i).1
  let b := (y : ℤ) - (g.claim i).2
  if 0 < a ∧ 0 < b then some (a.toNat, b.toNat) else none

/-- The structural half of `validate`: boundaries in strict order, and positive effective
reserves on both sides of each. The other half compares the prices of the two sides of a
boundary within their rounding. -/
def Ordered : Prop :=
  g.boundaries.Pairwise (fun a b => a.1 < b.1 ∧ b.2 < a.2) ∧
    ∀ e ∈ g.boundaries.zipIdx, g.effective e.2 e.1.1 e.1.2 ≠ none ∧ g.effective (e.2 + 1) e.1.1 e.1.2 ≠ none

instance : Decidable g.Ordered := by unfold Ordered; infer_instance

/-- The region of a price: the first boundary, from the top, whose price is not above it. -/
def regionAt (price : ℕ) : Option ℕ :=
  match g.boundaries with
  | [upper, lower] => do
    let l ← g.effective 1 lower.1 lower.2
    let u ← g.effective 1 upper.1 upper.2
    return if price * l.1 ≤ l.2 * sqrtScale then 2 else if u.2 * sqrtScale ≤ price * u.1 then 0 else 1
  | boundaries => go price 0 boundaries
where
  go (price i : ℕ) : List (ℕ × ℕ) → Option ℕ
    | [] => some i
    | b :: rest => (g.effective i b.1 b.2).bind fun e =>
      if e.2 * sqrtScale ≤ price * e.1 then some i else go price (i + 1) rest

/-- `point_at_price_e18`. -/
def pointAt (price : ℕ) : Option (ℕ × ℕ) :=
  (g.regionAt price).bind fun i =>
  let q := Nat.sqrt (price * sqrtScale)
  let x := (g.active.getD i 0 * sqrtScale / q : ℕ) + (g.claim i).1
  let y := (g.active.getD i 0 * q / sqrtScale : ℕ) + (g.claim i).2
  if 0 < q ∧ 0 ≤ x ∧ 0 ≤ y then some (x.toNat, y.toNat) else none

end Geometry

/-- What the solver keeps between points: the layers' square-root price bounds and their
share of the liquidity. -/
structure Frame where
  coreLower : ℕ
  coreUpper : ℕ
  outerLower : ℕ
  outerUpper : ℕ
  share : ℕ
  nested : Bool

def Parameters.frame (p : Parameters) (center : ℕ) : Frame :=
  let s := Nat.sqrt (center * sqrtScale)
  { coreLower := s * shareScale / p.coreWidth
    coreUpper := s * p.coreWidth / shareScale
    outerLower := s * shareScale / p.outerWidth
    outerUpper := s * p.outerWidth / shareScale
    share := p.share
    nested := decide (0 < p.fade) }

namespace Frame

variable (f : Frame)

/-- Liquidity of the layers at the scale `t`. -/
def layers (t : ℕ) : ℕ := t * f.share / shareScale

/-- `ConcentratedCurveCache::geometry` at the scale `t`. The core takes the larger half. -/
def geometry (t : ℕ) : Geometry :=
  let c := f.layers t
  if f.nested then
    .ofLayers (t - c) ⟨(c + 1) / 2, f.coreLower, f.coreUpper⟩ ⟨c - (c + 1) / 2, f.outerLower, f.outerUpper⟩
  else .ofBand ⟨t - c, c, f.coreLower, f.coreUpper⟩

/-- The equation of region `i` for the scale through `(x, y)`. -/
def equation (x y i : ℕ) : Option Quadratic :=
  if f.nested then
    let shape := f.geometry shapeScale
    nestedCoefficients x y (.ofInt (shape.claim i).1) (.ofInt (shape.claim i).2) (shape.active.getD i 0)
  else
    match i with
    | 0 => upperTailCoefficients x y f.share f.coreLower f.coreUpper
    | 1 => innerCoefficients x y f.share f.coreLower f.coreUpper
    | _ => lowerTailCoefficients x y f.share f.coreLower f.coreUpper

def scale (x y i : ℕ) : Option ℕ :=
  (f.equation x y i).bind fun e =>
  if 0 < e.q ∧ e.floorRoot < 2 ^ 128 then some e.floorRoot else none

/-- The regions in the order they are tried, the expected one first. -/
def order (i : ℕ) : List ℕ :=
  if f.nested then
    [[0, 1, 2, 3, 4], [1, 0, 2, 3, 4], [2, 1, 3, 0, 4], [3, 2, 4, 1, 0], [4, 3, 2, 1, 0]].getD i []
  else [[0, 1, 2], [1, 0, 2], [2, 1, 0]].getD i []

/-- The checks of `ConcentratedCurveCache::geometry`. -/
def Accepts (t : ℕ) : Prop :=
  (f.geometry t).Ordered ∧ if f.nested then
      2 ≤ f.layers t ∧ f.outerLower < f.coreLower ∧ f.coreLower < f.coreUpper ∧ f.coreUpper < f.outerUpper
    else
      let g : OneBand := ⟨t - f.layers t, f.layers t, f.coreLower, f.coreUpper⟩
      f.coreLower < f.coreUpper ∧ 0 < g.baseOffset ∧ 0 < g.quoteOffset ∧ 0 ≤ g.quoteInventory

instance {t : ℕ} : Decidable (f.Accepts t) := by unfold Accepts; split <;> infer_instance

/-- Tries regions until one places the point in itself. Two neighbours can each place it in
the other; the smaller scale is then kept. `misplaced` holds the region, the scale and the
region found for every candidate that missed. -/
def search (x y : ℕ) : List ℕ → List (ℕ × ℕ × ℕ) → Option ℕ
  | [], _ => none
  | i :: rest, misplaced =>
    (f.scale x y i).bind fun t =>
    if f.layers t = 0 ∨ t ≤ f.layers t then search x y rest misplaced
    else if ¬ f.Accepts t then none
    else
      let found := (f.geometry t).region x
      if found = i then some t
      else
        match misplaced.find? fun m => decide (m.1 = found ∧ m.2.2 = i ∧ (found + 1 = i ∨ i + 1 = found)) with
        | some m => some (min t m.2.1)
        | none => search x y rest (misplaced ++ [(i, t, found)])

/-- The scale of the curve through `(x, y)`. -/
def solve (x y : ℕ) : Option ℕ :=
  if f.Accepts shapeScale then f.search x y (f.order ((f.geometry shapeScale).preferred x y)) []
  else none

end Frame

/-- A rebuilt curve. -/
structure Curve where
  frame : Frame
  tail : ℕ
  layers : ℕ
  geometry : Geometry

/-- `prepare_concentrated_cache_and_geometry_at_point`. -/
def rebuild (p : Parameters) (center x y : ℕ) : Option Curve :=
  if ¬ p.Valid ∨ x = 0 ∨ y = 0 then none
  else if p.amplification = shareScale then
    let l := Nat.sqrt (x * y)
    some ⟨⟨0, 0, 0, 0, 0, false⟩, l, 0, .cpmm l⟩
  else
    let f := p.frame center
    (f.solve x y).map fun t => ⟨f, t - f.layers t, f.layers t, f.geometry t⟩

end Native

end Dusk
