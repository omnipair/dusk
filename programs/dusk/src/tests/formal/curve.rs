use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::curve -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn curve() {
    let mut v = Vectors::new("curve");
    for _ in 0..600 * v.scale {
        wide_integers(&mut v);
        roots(&mut v);
        let (x, y) = (v.int(128), v.int(128));
        let near = v.near(x, 0.5);
        for y in [y, near] {
            vector!(v, "geometric_mean", [x, y], geometric_mean_floor(x, y)? => out => [out]);
        }
        let dx = v.int(128);
        vector!(v, "cpmm_out", [x, y, dx], cpmm_amount_out_nad(x, y, dx)? => out => [out]);
        vector!(v, "cpmm_in", [x, y, dx], cpmm_amount_in_nad(x, y, dx)? => out => [out]);
        signed(&mut v);
        swaps(&mut v);
        reference(&mut v);
        for _ in 0..6 {
            ramp(&mut v);
        }
    }
}

/// Base-2^32 digits at the values where a quotient estimate is furthest off.
fn wide(v: &mut Vectors, digits: usize) -> U512 {
    const TOP: u64 = 0xffff_ffff;
    let count = v.rng.gen_range(0..=digits);
    let mut out = U512::zero();
    for _ in 0..count {
        let random = v.small(32);
        let digit = v.pick(&[0, 1, TOP, TOP - 1, TOP / 2, TOP / 2 + 1, random, random, random, random]);
        out = (out << 32) | U512::from(digit);
    }
    out
}

fn wide_integers(v: &mut Vectors) {
    let (a, b) = (wide(v, 9), wide(v, 9));
    v.line("mul_u512", &[a, b], || {
        Ok(vec![mul_u512(&a, &b).map_or("none".into(), |p| p.to_string())])
    });
    let (n, d) = (wide(v, 16), wide(v, 8));
    for (n, d) in [(n, d), (n, a), (a, d)] {
        vector!(v, "div_u512", [n, d], div_floor_u512(n, d)? => out => [out]);
    }
    let square = wide(v, 8);
    let square = square * square;
    for value in [n, square, square.saturating_sub(U512::one())] {
        vector!(v, "sqrt_u512", [value], sqrt_floor_u512(value)? => out => [out]);
    }
    let (x, y) = (v.int(128), v.int(128));
    vector!(v, "wide_product", [x, y], wide_product(x, y) => out => [out]);
}

/// Region constants are a sign and a magnitude. "none" is an error.
fn signed(v: &mut Vectors) {
    let (magnitude, free) = (v.int(128), v.int(128));
    let near = v.near(magnitude, 0.01);
    let value = v.pick(&[free, near, magnitude, 0]);
    let start = ConcentratedSignedReserve {
        negative: magnitude > 0 && v.rng.gen(),
        magnitude,
    };
    let shown = |s: ConcentratedSignedReserve| format!("{}{}", if s.negative { "-" } else { "" }, s.magnitude);
    v.line("signed", &[shown(start), value.to_string()], || {
        let (mut more, mut less) = (start, start);
        let more = more.add_positive(value).map(|()| shown(more));
        let less = less.subtract_positive(value).map(|()| shown(less));
        let [from, to] = [start.subtract_from(value), start.add_to(value)].map(|r| r.map(|x| x.to_string()));
        Ok([more, less, from, to].map(|r| r.unwrap_or("none".into())).to_vec())
    });
}

/// `q t² ± linear t <= c` with `c` at or next to the value at a chosen root.
fn roots(v: &mut Vectors) {
    let (q, linear, t) = (wide(v, 5), wide(v, 8), U512::from(v.int(128)));
    let (q, negative) = (q + U512::one(), v.rng.gen::<bool>());
    let at = |t: U512| {
        let square = q * t * t;
        if negative {
            square.saturating_sub(linear * t)
        } else {
            square + linear * t
        }
    };
    let (exact, free) = (at(t), wide(v, 10));
    for c in [exact, exact.saturating_sub(U512::one()), exact + U512::one(), free] {
        if !c.is_zero() {
            vector!(v, "quadratic_root", [q, linear, U512::from(u8::from(negative)), c],
                quadratic_root_floor(q, linear, negative, c)? => out => [out]);
        }
    }
}

/// Widths of every size, and amplifications up to the largest that leaves a
/// tail for them, some beyond it.
fn parameters(v: &mut Vectors) -> ConcentratedCurveParameters {
    let core = v.rng.gen_range(0.0..65_535_f64.ln()).exp();
    let fade = v.rng.gen_range(0.0..(65_536.0 - core).ln()).exp();
    let fade = v.pick(&[0.0, fade, fade]).floor();
    let inverse = |width: f64| (1.0 + width / 10_000.0).sqrt().recip();
    let average = (inverse(core) + inverse(core + fade)) / 2.0;
    let largest = 1.0 / (1.0 - average * (1.0 - 1e-4));
    let excess = (largest - 1.0) * v.rng.gen_range(-9.0..0.1_f64).exp();
    let (amplification, core) = v.pick(&[
        (1.0, 0.0),
        (1.0 + excess, core),
        (1.0 + excess, core),
        (1.0 + excess, core),
    ]);
    ConcentratedCurveParameters {
        peak_amplification_nad: (amplification * NAD as f64) as u64,
        core_half_width_bps: core as u16,
        fade_width_bps: if core == 0.0 { 0 } else { fade as u16 },
    }
}

/// A step of an announced change from one valid shape to another.
fn ramp(v: &mut Vectors) {
    let (start, target) = (parameters(v), parameters(v));
    if [start, target]
        .iter()
        .any(|shape| shape.validate(crate::state::MAX_AMM_AMPLIFICATION_NAD).is_err())
    {
        return;
    }
    let duration = 1 + v.small(28);
    let free = v.rng.gen_range(0..=duration);
    let elapsed = v.pick(&[0, 1, free, free, free, duration - 1, duration]);
    let ramp = crate::state::ConcentrationRamp {
        active: true,
        start,
        target,
        start_slot: 7,
        end_slot: 7 + duration,
        last_attempt_slot: 7,
    };
    let fields = |shape: ConcentratedCurveParameters| {
        let widths = [shape.core_half_width_bps, shape.fade_width_bps].map(u64::from);
        [shape.peak_amplification_nad, widths[0], widths[1]]
    };
    let input = [&fields(start)[..], &fields(target), &[elapsed, duration]].concat();
    v.line("ramp", &input, || {
        Ok(fields(ramp.candidate(7 + elapsed)?)
            .map(|field| field.to_string())
            .to_vec())
    });
}

fn point_fields(point: ConcentratedCurvePoint) -> [String; 2] {
    [point.base_reserve.to_string(), point.quote_reserve.to_string()]
}

/// Boundaries and region claims from the highest price down, for any shape.
fn described(cache: ConcentratedCurveCache, geometry: ConcentratedCurveGeometry) -> Vec<String> {
    let signed = |s: ConcentratedSignedReserve| {
        if s.negative {
            format!("-{}", s.magnitude)
        } else {
            s.magnitude.to_string()
        }
    };
    let (boundaries, claims) = if geometry.is_cpmm() {
        (vec![], vec![["0".into(), "0".into()]])
    } else if geometry.is_nested() {
        let claims = geometry
            .nested_base_constants
            .iter()
            .zip(geometry.nested_quote_constants);
        (
            geometry.nested_boundaries.to_vec(),
            claims.map(|(b, q)| [signed(*b), signed(q)]).collect(),
        )
    } else {
        let inner = [
            geometry.inner_base_amplification_offset,
            geometry.inner_quote_amplification_offset,
        ];
        let claims = vec![
            ["0".into(), geometry.upper_tail_quote_inventory.to_string()],
            inner.map(|offset| format!("-{offset}")),
            [geometry.lower_tail_base_inventory.to_string(), "0".into()],
        ];
        (vec![geometry.upper_boundary, geometry.lower_boundary], claims)
    };
    let mut out: Vec<String> = [
        cache.tail_liquidity,
        cache.concentrated_liquidity,
        cache.core_lower_sqrt_price_e18,
        cache.core_upper_sqrt_price_e18,
        cache.outer_lower_sqrt_price_e18,
        cache.outer_upper_sqrt_price_e18,
    ]
    .map(|field| field.to_string())
    .to_vec();
    out.extend(boundaries.into_iter().flat_map(point_fields));
    out.extend(claims.into_iter().flatten());
    out
}

fn swaps(v: &mut Vectors) {
    let shape = parameters(v);
    let fields = [
        u128::from(shape.peak_amplification_nad),
        u128::from(shape.core_half_width_bps),
        u128::from(shape.fade_width_bps),
    ];
    let accepted = v.line("shape", &fields, || {
        shape.validate(u64::MAX)?;
        let ((core, outer), (tail, concentrated)) = (shape.sqrt_widths_nad()?, shape.liquidity_shares_nad()?);
        Ok([core, outer, tail, concentrated]
            .map(|field| field.to_string())
            .to_vec())
    });
    if !accepted {
        return;
    }
    let bits = v.pick(&[24, 48, 80, 110]);
    let (x, y) = (1 + v.int(bits), 1 + v.int(bits));
    let spot = Price::from_reserves(y, x, Rounding::Down).unwrap_or(u128::MAX);
    let spread = v.pick(&[0.0, 0.01, 0.3, 2.0, 5.0]);
    let center = v.near(spot, spread).max(1);
    let start = ConcentratedCurvePoint {
        base_reserve: x,
        quote_reserve: y,
    };
    let Some((cache, geometry)) = rebuild(v, shape, center, start) else {
        return;
    };
    checks(v, geometry);
    quotes(v, geometry, start);
    // A start off the curve, as rounding leaves it.
    let moved = ConcentratedCurvePoint {
        base_reserve: v.near(x, 0.3).max(1),
        quote_reserve: v.near(y, 0.3).max(1),
    };
    quotes(v, geometry, moved);
    for point in [start, moved] {
        vector!(v, "spot", [point.base_reserve, point.quote_reserve],
            geometry.spot_prices_e18_prevalidated(point)? => out => [out.base_e18, out.quote_e18]);
    }
    let price = v.near(center, 3.0);
    v.line("point_at", &[price], || {
        Ok(point_fields(geometry.point_at_price_e18(price, cache.tail_liquidity)?).to_vec())
    });
    // Last, because the lines above are read on the curve of the last rebuild.
    regions(v, shape, center, geometry);
}

fn rebuild(
    v: &mut Vectors,
    shape: ConcentratedCurveParameters,
    center: u128,
    at: ConcentratedCurvePoint,
) -> Option<(ConcentratedCurveCache, ConcentratedCurveGeometry)> {
    let widths = [shape.core_half_width_bps, shape.fade_width_bps].map(u128::from);
    let (x, y) = (at.base_reserve, at.quote_reserve);
    let mut built = None;
    v.line(
        "rebuild",
        &[
            u128::from(shape.peak_amplification_nad),
            widths[0],
            widths[1],
            center,
            x,
            y,
        ],
        || {
            let (cache, geometry) = prepare_concentrated_cache_and_geometry_at_point(&mut None, x, y, center, shape)?;
            built = Some((cache, geometry));
            Ok(described(cache, geometry))
        },
    );
    built
}

/// Pools in every region of a curve, on its boundaries and a few units from them, where two
/// neighbouring regions can each place the pool in the other.
fn regions(v: &mut Vectors, shape: ConcentratedCurveParameters, center: u128, geometry: ConcentratedCurveGeometry) {
    let ends = if geometry.is_cpmm() {
        return;
    } else if geometry.is_nested() {
        geometry.nested_boundaries.to_vec()
    } else {
        vec![geometry.upper_boundary, geometry.lower_boundary]
    };
    for pair in ends.windows(2) {
        let middle = |a: u128, b: u128| a / 2 + b / 2;
        rebuild(
            v,
            shape,
            center,
            ConcentratedCurvePoint {
                base_reserve: middle(pair[0].base_reserve, pair[1].base_reserve),
                quote_reserve: middle(pair[0].quote_reserve, pair[1].quote_reserve),
            },
        );
    }
    for end in ends {
        for _ in 0..4 {
            let bits = v.pick(&[0, 1, 2, 4]);
            let mut near = |at: u128| (at + v.int(bits)).saturating_sub(v.int(bits));
            let at = ConcentratedCurvePoint {
                base_reserve: near(end.base_reserve),
                quote_reserve: near(end.quote_reserve),
            };
            rebuild(v, shape, center, at);
        }
    }
}

/// The curve an emergency settlement trades on, where it starts, and sales from there.
fn reference(v: &mut Vectors) {
    let shape = parameters(v);
    if shape.validate(u64::MAX).is_err() {
        return;
    }
    let (scale, bits) = (
        v.pick(&[1 << 20, PRICE_SCALE, PRICE_SCALE, 1 << 100]),
        v.pick(&[24, 48, 64, 80, 110]),
    );
    let (price, depth) = (v.near(scale, 3.0), 1 + v.int(bits));
    let widths = [shape.core_half_width_bps, shape.fade_width_bps].map(u128::from);
    let mut built = None;
    v.line(
        "reference",
        &[
            u128::from(shape.peak_amplification_nad),
            widths[0],
            widths[1],
            price,
            depth,
        ],
        || {
            let (cache, geometry) = prepare_concentrated_cache_and_geometry_at_depth(price, depth, shape)?;
            let start = cache.center_point_with_geometry(price, geometry)?;
            built = Some((geometry, start));
            let all = described(cache, geometry);
            Ok([&all[..2], &all[6..], &point_fields(start)[..]].concat())
        },
    );
    if let Some((geometry, start)) = built {
        quotes(v, geometry, start);
    }
}

/// The curve's own check: on the geometry it built, and with one number moved.
fn checks(v: &mut Vectors, geometry: ConcentratedCurveGeometry) {
    let signed = |s: ConcentratedSignedReserve| {
        if s.negative {
            -(s.magnitude as i128)
        } else {
            s.magnitude as i128
        }
    };
    let set = |s: &mut ConcentratedSignedReserve, value: i128| {
        *s = ConcentratedSignedReserve {
            negative: value < 0,
            magnitude: value.unsigned_abs(),
        };
    };
    let points = |points: &[ConcentratedCurvePoint]| -> Vec<i128> {
        points
            .iter()
            .flat_map(|p| [p.base_reserve as i128, p.quote_reserve as i128])
            .collect()
    };
    let numbers = |g: &ConcentratedCurveGeometry| {
        if g.is_nested() {
            let claims = g.nested_base_constants.iter().zip(g.nested_quote_constants);
            [
                points(&g.nested_boundaries),
                claims.flat_map(|(b, q)| [signed(*b), signed(q)]).collect(),
            ]
            .concat()
        } else {
            let offsets = [g.inner_base_amplification_offset, g.inner_quote_amplification_offset];
            let left = [g.lower_tail_base_inventory, g.upper_tail_quote_inventory];
            [
                points(&[g.upper_boundary, g.lower_boundary]),
                [offsets, left].concat().iter().map(|x| *x as i128).collect(),
            ]
            .concat()
        }
    };
    if geometry.is_cpmm() || numbers(&geometry).iter().any(|x| x.unsigned_abs() >= 1 << 120) {
        return;
    }
    for round in 0..6 {
        let mut moved = geometry;
        let mut all = numbers(&geometry);
        if round > 0 {
            let i = v.rng.gen_range(0..all.len());
            let (near, step) = (v.near(all[i].unsigned_abs(), 0.01) as i128, v.pick(&[1, 1, 2, 4, 30]));
            all[i] = v.pick(&[all[i] + step, all[i] - step, near * all[i].signum()]);
            if i < 8 {
                all[i] = all[i].max(0);
            }
            let point = |i: usize| ConcentratedCurvePoint {
                base_reserve: all[2 * i] as u128,
                quote_reserve: all[2 * i + 1] as u128,
            };
            if geometry.is_nested() {
                moved.nested_boundaries = [0, 1, 2, 3].map(point);
                for region in 0..5 {
                    set(&mut moved.nested_base_constants[region], all[8 + 2 * region]);
                    set(&mut moved.nested_quote_constants[region], all[9 + 2 * region]);
                }
            } else {
                (moved.upper_boundary, moved.lower_boundary) = (point(0), point(1));
                moved.inner_base_amplification_offset = all[4] as u128;
                moved.inner_quote_amplification_offset = all[5] as u128;
                moved.lower_tail_base_inventory = all[6] as u128;
                moved.upper_tail_quote_inventory = all[7] as u128;
            }
        }
        v.line("valid", &all, || {
            Ok(vec![u8::from(moved.validate().is_ok()).to_string()])
        });
    }
    // Two products that agree, or nearly so.
    let (a, b, c) = (v.int(100), v.int(100), v.int(100));
    let exact = mul_div_u128(a, b, c.max(1)).unwrap_or(0).min(1 << 126);
    let (up, down) = (exact + v.int(3), exact.saturating_sub(v.int(3)));
    let d = v.pick(&[exact, up, down]);
    vector!(v, "compatible", [a, b, c, d], products_rounding_compatible(a, b, c, d)? => same => [u8::from(same)]);
}

fn quotes(v: &mut Vectors, geometry: ConcentratedCurveGeometry, start: ConcentratedCurvePoint) {
    use ConcentratedCurveDirection::{BaseToQuote, QuoteToBase};
    let input = [start.base_reserve, start.quote_reserve];
    for (direction, side) in [(BaseToQuote, 0), (QuoteToBase, 1)] {
        // Trades from one unit to many times the reserve, and exactly onto a
        // boundary.
        let (amount, large) = (v.near(input[side] / 20, 8.0), v.near(input[side], 3.0));
        let onto = geometry.nested_boundaries[v.rng.gen_range(0..4)];
        let onto = [onto.base_reserve, onto.quote_reserve][side].saturating_sub(input[side]);
        for amount in [amount, large, onto] {
            v.line("quote_in", &[input[0], input[1], amount, side as u128], || {
                let quote = geometry.quote_exact_in_prevalidated(start, amount, direction)?;
                let mut out = vec![quote.amount_out.to_string()];
                out.extend(point_fields(quote.end));
                Ok(out)
            });
        }
        let wanted = v.near(input[1 - side] / 10, 2.5);
        v.line("quote_out", &[input[0], input[1], wanted, side as u128], || {
            let quote = geometry.quote_exact_out(start, wanted, direction)?;
            let mut out = vec![quote.amount_in.to_string()];
            out.extend(point_fields(quote.end));
            Ok(out)
        });
    }
}
